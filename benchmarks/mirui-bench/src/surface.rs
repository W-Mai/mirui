//! Zero-allocation instrumented surface wrapping [`FramebufSurface`].
//!
//! Captures exact flushed dirty rectangles, dirty pixel counts, and `FNV-1a 64-bit`
//! framebuffer hashes through the public [`Surface`] / [`FramebufferAccess`] traits
//! without ever reaching into `App::world`.

use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;

use mirui::render::backends::sw::SwBandRenderer;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::factory::{
    ActiveFlush, BandRendererMaker, DefaultRenderer, FramePaintContext, FullFrameFactory,
    PresentError, PresentTimings, RendererFactory, SwBandRendererFactory, SwRendererFactory,
    present_band_frame, present_full_frame, snapshot_full_frame,
};
use mirui::render::renderer::{DrawRequest, RenderRoute, Renderer};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::{PreparedDraw, RenderEngine, RenderError, SwQuality, SwRenderer};
use mirui::surface::band::{BandSurface, DmaBand};
use mirui::surface::framebuf::{FlushHandler, FramebufSurface, NoInput, TransportFlush};
use mirui::surface::transport::{PixelTransport, TransferFrame};
use mirui::surface::{
    BackbufferPersistence, BandAccess, BandBuffer, DisplayInfo, FramebufferAccess,
    HostCapabilities, InputEvent, RedrawStrategy, Surface,
};
use mirui::types::{Fixed, PhysicalRect, Rect, Viewport};
use mirui_macros::compose_backend;

use crate::metrics::Fnv64;
use crate::profile::BenchProfile;
use crate::runner::PixelKernelAccelerator;

/// Maximum per-frame flushed dirty rectangles retained for SVG overlay export.
pub const MAX_RECORDED_DIRTY_RECTS: usize = 32;

/// Recorded flush activity for a single frame.
#[derive(Clone, Copy, Debug)]
pub struct FrameFlushRecord {
    pub rects: [PhysicalRect; MAX_RECORDED_DIRTY_RECTS],
    pub rect_count: usize,
    pub dirty_pixels: u64,
    pub flush_calls: u32,
}

impl Default for FrameFlushRecord {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameFlushRecord {
    pub const fn new() -> Self {
        Self {
            rects: [PhysicalRect::EMPTY; MAX_RECORDED_DIRTY_RECTS],
            rect_count: 0,
            dirty_pixels: 0,
            flush_calls: 0,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.rect_count = 0;
        self.dirty_pixels = 0;
        self.flush_calls = 0;
    }

    #[inline]
    pub fn record(&mut self, area: PhysicalRect) {
        self.flush_calls = self.flush_calls.saturating_add(1);
        let px = u64::from(area.width()).saturating_mul(u64::from(area.height()));
        self.dirty_pixels = self.dirty_pixels.saturating_add(px);
        if self.rect_count < MAX_RECORDED_DIRTY_RECTS {
            self.rects[self.rect_count] = area;
            self.rect_count += 1;
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[PhysicalRect] {
        &self.rects[..self.rect_count]
    }
}

/// Default headless no-op flush function pointer matching [`FramebufSurface::builder`].
pub type NoopBenchFlush = fn(&[u8], PhysicalRect);

fn noop_bench_flush(_buf: &[u8], _area: PhysicalRect) {}

#[derive(Clone, Copy, Default)]
struct BandHashState {
    capture: bool,
    hasher: Fnv64,
}

struct BandBenchTransport {
    state: Rc<Cell<BandHashState>>,
}

impl PixelTransport<Vec<u8>> for BandBenchTransport {
    type Transfer = Vec<u8>;

    #[inline]
    fn buffer_slice(buf: &Vec<u8>) -> &[u8] {
        buf.as_slice()
    }

    #[inline]
    fn buffer_slice_mut(buf: &mut Vec<u8>) -> &mut [u8] {
        buf.as_mut_slice()
    }

    #[inline]
    fn start(
        &mut self,
        buf: Vec<u8>,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (Vec<u8>, RenderError)> {
        let mut st = self.state.get();
        if st.capture {
            if let Some(range) = frame.contiguous_range(frame.buffer_rect) {
                st.hasher.update(&buf[range]);
            }
            self.state.set(st);
        }
        Ok(buf)
    }

    #[inline]
    fn wait(&mut self, transfer: Self::Transfer) -> Result<Vec<u8>, (Vec<u8>, RenderError)> {
        Ok(transfer)
    }
}

enum BenchSurfaceInner<F, S> {
    Full(FramebufSurface<F, NoInput, S>),
    Band {
        surface: BandSurface<TransportFlush, NoInput, DmaBand<Vec<u8>, BandBenchTransport, 1>>,
        hash_state: Rc<Cell<BandHashState>>,
    },
}

/// CPU framebuffer or strip-band surface with zero-alloc dirty-rect accounting and pixel hashing.
pub struct BenchSurface<F = NoopBenchFlush, S = Vec<u8>> {
    inner: BenchSurfaceInner<F, S>,
    current: FrameFlushRecord,
    last_completed: FrameFlushRecord,
    total_dirty_pixels: u64,
    total_flushed_frames: u32,
    use_projective: bool,
    suppress_stats: bool,
}

impl BenchSurface<NoopBenchFlush, Vec<u8>> {
    /// Allocate an owned full-screen framebuffer matching `profile` (`Compact` / `Embedded` / `Rich`).
    pub fn for_profile(profile: BenchProfile) -> Self {
        let inner = FramebufSurface::builder(
            profile.width(),
            profile.height(),
            noop_bench_flush as NoopBenchFlush,
        )
        .format(profile.format())
        .headless(true)
        .build();
        Self::wrap(inner, profile.use_projective())
    }

    /// Allocate a bounded strip-band surface (`width * band_height * bpp` bytes) matching `profile`.
    pub fn for_profile_banded(profile: BenchProfile, band_height: u16) -> Self {
        let w = profile.width();
        let h = profile.height();
        let format = profile.format();
        let lines = band_height.max(1).min(h);
        let bytes = usize::from(w) * usize::from(lines) * format.bytes_per_pixel();
        let buf = vec![0u8; bytes];
        let hash_state = Rc::new(Cell::new(BandHashState::default()));
        let transport = BandBenchTransport {
            state: Rc::clone(&hash_state),
        };
        let surface = BandSurface::with_transport(buf, w, h, format, transport)
            .headless(true)
            .build()
            .expect("valid benchmark band surface");
        Self {
            inner: BenchSurfaceInner::Band {
                surface,
                hash_state,
            },
            current: FrameFlushRecord::new(),
            last_completed: FrameFlushRecord::new(),
            total_dirty_pixels: 0,
            total_flushed_frames: 0,
            use_projective: profile.use_projective(),
            suppress_stats: false,
        }
    }
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> BenchSurface<F, S> {
    /// Wrap a caller-supplied [`FramebufSurface`] (for example backed by static PSRAM or
    /// SRAM storage on an MCU, or forwarding flushes to a live display).
    pub fn wrap(inner: FramebufSurface<F, NoInput, S>, use_projective: bool) -> Self {
        Self {
            inner: BenchSurfaceInner::Full(inner),
            current: FrameFlushRecord::new(),
            last_completed: FrameFlushRecord::new(),
            total_dirty_pixels: 0,
            total_flushed_frames: 0,
            use_projective,
            suppress_stats: false,
        }
    }

    /// Whether this surface renders through bounded strips rather than a full framebuffer.
    #[inline]
    pub fn is_banded(&self) -> bool {
        matches!(self.inner, BenchSurfaceInner::Band { .. })
    }

    /// Enable or disable full-frame streaming strip hash capture (band mode only).
    ///
    /// While enabled, flush stats are suppressed so a post-timing full-screen `app.render()`
    /// sweep hashes every pixel in row-major order (producing the exact same 64-bit `FNV-1a`
    /// hash as a full framebuffer) without perturbing measured dirty-rect statistics.
    #[inline]
    pub(crate) fn set_band_hash_capture(&mut self, enabled: bool) {
        self.suppress_stats = enabled;
        if let BenchSurfaceInner::Band { hash_state, .. } = &self.inner {
            hash_state.set(BandHashState {
                capture: enabled,
                hasher: Fnv64::new(),
            });
        }
    }

    /// Borrow the underlying physical pixel slice (`width * height * bytes_per_pixel`).
    #[inline]
    pub fn pixels(&self) -> &[u8] {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => fb.pixels(),
            BenchSurfaceInner::Band { .. } => &[],
        }
    }

    /// Active physical pixel format.
    #[inline]
    pub fn format(&self) -> ColorFormat {
        self.display_info().format
    }

    /// Reset cumulative dirty counters before starting a timed measurement pass.
    #[inline]
    pub fn reset_stats(&mut self) {
        self.current.reset();
        self.last_completed.reset();
        self.total_dirty_pixels = 0;
        self.total_flushed_frames = 0;
    }

    /// Flush record from the most recently completed frame.
    #[inline]
    pub fn last_frame(&self) -> &FrameFlushRecord {
        &self.last_completed
    }

    /// Cumulative dirty pixels flushed since the last [`Self::reset_stats`].
    #[inline]
    pub fn total_dirty_pixels(&self) -> u64 {
        self.total_dirty_pixels
    }

    /// Number of frames that emitted at least one flush since the last [`Self::reset_stats`].
    #[inline]
    pub fn total_flushed_frames(&self) -> u32 {
        self.total_flushed_frames
    }

    /// Compute a deterministic `FNV-1a 64-bit` hash of the full physical framebuffer
    /// (or the captured strip stream in band mode).
    pub fn hash_framebuffer(&self) -> u64 {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => Fnv64::hash_bytes(fb.pixels()),
            BenchSurfaceInner::Band { hash_state, .. } => hash_state.get().hasher.finish(),
        }
    }

    /// Convert the current framebuffer to tightly packed `RGBA8888` bytes for PNG export.
    pub fn copy_rgba8888(&self) -> Vec<u8> {
        let BenchSurfaceInner::Full(fb) = &self.inner else {
            return Vec::new();
        };
        let info = fb.display_info();
        let (pw, ph) = fb.physical_size();
        let count = (pw as usize) * (ph as usize);
        let src = fb.pixels();
        let mut out = Vec::with_capacity(count * 4);
        match info.format {
            ColorFormat::RGBA8888 => out.extend_from_slice(src),
            ColorFormat::RGB565Swapped => {
                for chunk in src.chunks_exact(2) {
                    let raw = u16::from_be_bytes([chunk[0], chunk[1]]);
                    let r5 = ((raw >> 11) & 0x1F) as u8;
                    let g6 = ((raw >> 5) & 0x3F) as u8;
                    let b5 = (raw & 0x1F) as u8;
                    out.push((r5 << 3) | (r5 >> 2));
                    out.push((g6 << 2) | (g6 >> 4));
                    out.push((b5 << 3) | (b5 >> 2));
                    out.push(255);
                }
            }
            ColorFormat::RGB565 => {
                for chunk in src.chunks_exact(2) {
                    let raw = u16::from_le_bytes([chunk[0], chunk[1]]);
                    let r5 = ((raw >> 11) & 0x1F) as u8;
                    let g6 = ((raw >> 5) & 0x3F) as u8;
                    let b5 = (raw & 0x1F) as u8;
                    out.push((r5 << 3) | (r5 >> 2));
                    out.push((g6 << 2) | (g6 >> 4));
                    out.push((b5 << 3) | (b5 >> 2));
                    out.push(255);
                }
            }
            _ => {
                for _ in 0..count {
                    out.extend_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        out
    }
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> DefaultRenderer for BenchSurface<F, S> {
    type Factory = SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        if self.use_projective {
            SwRendererFactory::projective()
        } else {
            SwRendererFactory::affine()
        }
    }
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> Surface for BenchSurface<F, S> {
    fn display_info(&self) -> DisplayInfo {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => fb.display_info(),
            BenchSurfaceInner::Band { surface, .. } => surface.display_info(),
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => fb.physical_size(),
            BenchSurfaceInner::Band { surface, .. } => surface.physical_size(),
        }
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        if !self.suppress_stats {
            self.current.reset();
        }
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.begin_flush(),
            BenchSurfaceInner::Band { surface, .. } => surface.begin_flush(),
        }
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        if !self.suppress_stats {
            self.current.record(area);
        }
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.flush(area),
            BenchSurfaceInner::Band { surface, .. } => surface.flush(area),
        }
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.end_flush()?,
            BenchSurfaceInner::Band { surface, .. } => surface.end_flush()?,
        }
        if !self.suppress_stats {
            self.last_completed = self.current;
            self.total_dirty_pixels = self
                .total_dirty_pixels
                .saturating_add(self.current.dirty_pixels);
            if self.current.flush_calls > 0 {
                self.total_flushed_frames = self.total_flushed_frames.saturating_add(1);
            }
        }
        Ok(())
    }

    fn abort_flush(&mut self) {
        if !self.suppress_stats {
            self.current.reset();
        }
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.abort_flush(),
            BenchSurfaceInner::Band { surface, .. } => surface.abort_flush(),
        }
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        // When a frame produced zero dirty damage (`end_flush` was not called),
        // reflect zero dirty pixels in `last_completed`.
        if !self.suppress_stats {
            if self.current.flush_calls == 0 {
                self.last_completed.reset();
            }
            self.current.reset();
        }
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.frame_end(),
            BenchSurfaceInner::Band { surface, .. } => surface.frame_end(),
        }
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.poll_event(),
            BenchSurfaceInner::Band { surface, .. } => surface.poll_event(),
        }
    }

    fn persistence(&self) -> BackbufferPersistence {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => fb.persistence(),
            BenchSurfaceInner::Band { surface, .. } => surface.persistence(),
        }
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => fb.redraw_strategy(),
            BenchSurfaceInner::Band { surface, .. } => surface.redraw_strategy(),
        }
    }

    fn host_capabilities(&self) -> HostCapabilities {
        match &self.inner {
            BenchSurfaceInner::Full(fb) => fb.host_capabilities(),
            BenchSurfaceInner::Band { surface, .. } => surface.host_capabilities(),
        }
    }
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> FramebufferAccess for BenchSurface<F, S> {
    fn framebuffer(&mut self) -> Texture<'_> {
        match &mut self.inner {
            BenchSurfaceInner::Full(fb) => fb.framebuffer(),
            BenchSurfaceInner::Band { .. } => {
                panic!("framebuffer() called on banded BenchSurface")
            }
        }
    }
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> BandAccess for BenchSurface<F, S> {
    fn band_capacity_pixels(&self) -> usize {
        match &self.inner {
            BenchSurfaceInner::Band { surface, .. } => surface.band_capacity_pixels(),
            BenchSurfaceInner::Full(_) => 0,
        }
    }

    fn acquire_band(&mut self, area: PhysicalRect) -> Result<BandBuffer<'_>, RenderError> {
        match &mut self.inner {
            BenchSurfaceInner::Band { surface, .. } => surface.acquire_band(area),
            BenchSurfaceInner::Full(_) => Err(RenderError::InvalidScope),
        }
    }

    fn submit_band(&mut self, slot: usize, area: PhysicalRect) -> Result<(), RenderError> {
        match &mut self.inner {
            BenchSurfaceInner::Band { surface, .. } => {
                surface.submit_band(slot, area)?;
                self.current.record(area);
                Ok(())
            }
            BenchSurfaceInner::Full(_) => Err(RenderError::InvalidScope),
        }
    }
}

/// Optional hardware pixel accelerator engine plugged into `SwRenderer` via `compose_backend!`.
///
/// Accelerates 100% bit-exact opaque axis-aligned `Fill` (`radius == 0, opa == 255`) and 1:1
/// opaque `RGB565Swapped` `Blit` commands through a board-supplied [`PixelKernelAccelerator`]
/// (e.g., ESP32-S3 PIE 128-bit SIMD or STM32 DMA2D), falling back to `SwRenderer` for all
/// rounded, translucent, transformed, or clip-masked draws.
pub struct BenchPixelEngine {
    accel: Option<&'static dyn PixelKernelAccelerator>,
}

impl BenchPixelEngine {
    pub const fn new(accel: Option<&'static dyn PixelKernelAccelerator>) -> Self {
        Self { accel }
    }
}

#[inline]
fn is_translation_only(tf: &mirui::types::Transform) -> bool {
    tf.m00 == Fixed::ONE && tf.m11 == Fixed::ONE && tf.m01 == Fixed::ZERO && tf.m10 == Fixed::ZERO
}

#[inline]
fn effective_physical_clip(target: &SwRenderer<'_>, clip: Rect) -> Rect {
    let base = target.viewport.rect_to_physical(clip);
    match target.physical_clip() {
        Some(pc) => {
            let bound = Rect::new(
                i32::from(pc.x()),
                i32::from(pc.y()),
                i32::from(pc.width()),
                i32::from(pc.height()),
            );
            base.intersect(&bound)
                .unwrap_or_else(|| Rect::new(0, 0, 0, 0))
        }
        None => base,
    }
}

impl<'a> RenderEngine<SwRenderer<'a>> for BenchPixelEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        target.route(request)
    }

    fn begin(&mut self, _target: &mut SwRenderer<'a>) -> Result<(), RenderError> {
        Ok(())
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        let Some(accel) = self.accel else {
            return target.submit(draw);
        };
        let req = draw.request();
        if !req.projective.is_identity()
            || target.has_clip_mask()
            || target.target.format() != ColorFormat::RGB565Swapped
            || target.target.alpha_mode != mirui::render::texture::AlphaMode::Opaque
        {
            return target.submit(draw);
        }
        let (origin_x, origin_y) = target.target_origin();
        let ox = i32::from(origin_x);
        let oy = i32::from(origin_y);

        match req.command {
            DrawCommand::Fill {
                area,
                transform,
                quad: None,
                color,
                radius,
                opa,
            } if is_translation_only(transform) && *radius == Fixed::ZERO => {
                let effective_opa = ((u16::from(color.a) * u16::from(*opa)) / 255) as u8;
                if effective_opa == 0 {
                    return Ok(());
                }
                let is_translucent = effective_opa != 255;
                if is_translucent && !target.quality().fast_blend_565 {
                    return target.submit(draw);
                }
                let shifted_area = Rect {
                    x: area.x + transform.tx,
                    y: area.y + transform.ty,
                    w: area.w,
                    h: area.h,
                };
                let mut phys_area = target.viewport.rect_to_physical(shifted_area);
                if target.quality().snap_pixels {
                    phys_area = Rect::new(
                        phys_area.x.round(),
                        phys_area.y.round(),
                        phys_area.w.round(),
                        phys_area.h.round(),
                    );
                }
                if !phys_area.is_aligned() {
                    return target.submit(draw);
                }
                let phys_clip = effective_physical_clip(target, req.clip);
                let screen = Rect::new(
                    ox,
                    oy,
                    i32::from(target.target.width()),
                    i32::from(target.target.height()),
                );
                let Some(clipped) = phys_area
                    .intersect(&phys_clip)
                    .and_then(|r| r.intersect(&screen))
                else {
                    return Ok(());
                };
                let (gx0, gy0, gx1, gy1) = clipped.pixel_bounds();
                let (x0, y0, x1, y1) = (gx0 - ox, gy0 - oy, gx1 - ox, gy1 - oy);
                if x1 <= x0 || y1 <= y0 {
                    return Ok(());
                }
                let packed = ColorFormat::RGB565Swapped.pack(color).to_le_bytes();
                let pair = [packed[0], packed[1]];
                let pixel = u16::from_ne_bytes(pair);
                let Ok(mut pixels) = target.target.pixels_mut() else {
                    return target.submit(draw);
                };
                let stride = pixels.stride();
                let buf = pixels.bytes_mut();
                let x0_b = (x0 as usize) * 2;
                let x1_b = (x1 as usize) * 2;
                if is_translucent {
                    // Upfront 2-byte alignment check before touching any row so
                    // fallback to `target.submit(draw)` never double-blends.
                    if ((buf.as_ptr() as usize) & 1) != 0 || (stride & 1) != 0 {
                        return target.submit(draw);
                    }
                    let first_base = (y0 as usize) * stride;
                    let first_row = &mut buf[first_base + x0_b..first_base + x1_b];
                    // SAFETY: `u16` has no invalid bit patterns and `first_row` is
                    // exclusively borrowed; non-empty `head`/`tail` bail before any write.
                    let (head, mid, tail) = unsafe { first_row.align_to_mut::<u16>() };
                    if !head.is_empty()
                        || !tail.is_empty()
                        || !accel.blend_solid_rgb565(mid, pixel, effective_opa)
                    {
                        return target.submit(draw);
                    }
                    for y in (y0 + 1)..y1 {
                        let row_base = (y as usize) * stride;
                        let row = &mut buf[row_base + x0_b..row_base + x1_b];
                        // SAFETY: `u16` has no invalid bit patterns and `row` is
                        // exclusively borrowed; any non-empty edge or declined call
                        // falls back to byte-pair RGB565Swapped blending.
                        let (head, mid, tail) = unsafe { row.align_to_mut::<u16>() };
                        if !head.is_empty()
                            || !tail.is_empty()
                            || !accel.blend_solid_rgb565(mid, pixel, effective_opa)
                        {
                            blend_solid_rgb565_swapped_bytes(row, color, effective_opa);
                        }
                    }
                    return Ok(());
                }
                for y in y0..y1 {
                    let row_base = (y as usize) * stride;
                    let row = &mut buf[row_base + x0_b..row_base + x1_b];
                    // SAFETY: RGB565Swapped pixel buffers are 2-byte aligned; unaligned
                    // edge slices fall back cleanly to byte-pair writes.
                    let (head, mid, tail) = unsafe { row.align_to_mut::<u16>() };
                    if head.is_empty() && tail.is_empty() {
                        accel.fill_solid_rgb565(mid, pixel);
                    } else {
                        for chunk in row.chunks_exact_mut(2) {
                            chunk.copy_from_slice(&pair);
                        }
                    }
                }
                Ok(())
            }
            DrawCommand::Blit {
                texture,
                src_rect,
                pos,
                size,
                transform,
                quad: None,
                opa: 255,
                radius,
                composite: CompositeMode::SourceOver,
            } if is_translation_only(transform)
                && *radius == Fixed::ZERO
                && texture.format() == ColorFormat::RGB565Swapped =>
            {
                let shifted_pos = mirui::types::Point {
                    x: pos.x + transform.tx,
                    y: pos.y + transform.ty,
                };
                let mut phys_dst = target.viewport.point_to_physical(shifted_pos);
                let mut phys_size = target.viewport.point_to_physical(*size);
                if target.quality().snap_pixels {
                    phys_dst = mirui::types::Point::new(phys_dst.x.round(), phys_dst.y.round());
                    phys_size = mirui::types::Point::new(
                        phys_size.x.round().max(Fixed::ONE),
                        phys_size.y.round().max(Fixed::ONE),
                    );
                }
                if phys_dst.x != Fixed::from_int(phys_dst.x.to_int())
                    || phys_dst.y != Fixed::from_int(phys_dst.y.to_int())
                    || phys_size.x != Fixed::from_int(phys_size.x.to_int())
                    || phys_size.y != Fixed::from_int(phys_size.y.to_int())
                {
                    return target.submit(draw);
                }
                let (sx0, sy0, sx1, sy1) = match src_rect {
                    Some(r) => {
                        if !r.is_aligned() {
                            return target.submit(draw);
                        }
                        r.pixel_bounds()
                    }
                    None => (
                        0,
                        0,
                        i32::from(texture.width()),
                        i32::from(texture.height()),
                    ),
                };
                let sw = sx1 - sx0;
                let sh = sy1 - sy0;
                let dw = phys_size.x.to_int();
                let dh = phys_size.y.to_int();
                if sw <= 0 || sh <= 0 || dw != sw || dh != sh {
                    return target.submit(draw);
                }
                let dx0 = phys_dst.x.to_int();
                let dy0 = phys_dst.y.to_int();
                let phys_clip = effective_physical_clip(target, req.clip);
                let (cx0, cy0, cx1, cy1) = phys_clip.pixel_bounds();
                let clip_x0 = cx0.max(ox);
                let clip_y0 = cy0.max(oy);
                let clip_x1 = cx1.min(ox + i32::from(target.target.width()));
                let clip_y1 = cy1.min(oy + i32::from(target.target.height()));
                let draw_x0 = dx0.max(clip_x0);
                let draw_y0 = dy0.max(clip_y0);
                let draw_x1 = (dx0 + dw).min(clip_x1);
                let draw_y1 = (dy0 + dh).min(clip_y1);
                if draw_x1 <= draw_x0 || draw_y1 <= draw_y0 {
                    return Ok(());
                }
                let src_start_x = sx0 + (draw_x0 - dx0);
                let src_start_y = sy0 + (draw_y0 - dy0);
                let dst_local_x0 = (draw_x0 - ox) as usize;
                let dst_local_y0 = (draw_y0 - oy) as usize;
                let copy_w = (draw_x1 - draw_x0) as usize;
                let copy_h = (draw_y1 - draw_y0) as usize;
                if src_start_x < 0
                    || src_start_y < 0
                    || (src_start_x as usize + copy_w) > usize::from(texture.width())
                    || (src_start_y as usize + copy_h) > usize::from(texture.height())
                {
                    return target.submit(draw);
                }
                let Ok(src_pixels) = texture.read_pixels() else {
                    return target.submit(draw);
                };
                let Ok(mut dst_pixels) = target.target.pixels_mut() else {
                    return target.submit(draw);
                };
                let src_stride = src_pixels.stride();
                let dst_stride = dst_pixels.stride();
                let src_buf = src_pixels.bytes();
                let dst_buf = dst_pixels.bytes_mut();
                let dst_b0 = dst_local_x0 * 2;
                let dst_b1 = dst_b0 + copy_w * 2;
                let src_b0 = (src_start_x as usize) * 2;
                let src_b1 = src_b0 + copy_w * 2;
                for row_idx in 0..copy_h {
                    let s_base = (src_start_y as usize + row_idx) * src_stride;
                    let d_base = (dst_local_y0 + row_idx) * dst_stride;
                    let srow = &src_buf[s_base + src_b0..s_base + src_b1];
                    let drow = &mut dst_buf[d_base + dst_b0..d_base + dst_b1];
                    // SAFETY: Both slices are RGB565Swapped byte buffers; unaligned fallback
                    // uses `copy_from_slice` when pointer alignment is odd.
                    let (sh, sm, st) = unsafe { srow.align_to::<u16>() };
                    let (dh, dm, dt) = unsafe { drow.align_to_mut::<u16>() };
                    if sh.is_empty() && st.is_empty() && dh.is_empty() && dt.is_empty() {
                        accel.copy_blit_rgb565(dm, sm);
                    } else {
                        drow.copy_from_slice(srow);
                    }
                }
                Ok(())
            }
            _ => target.submit(draw),
        }
    }

    fn end(&mut self, _target: &mut SwRenderer<'a>) {}
}

// Hybrid benchmark renderer composing `SwRenderer` with an optional board pixel accelerator.
compose_backend! {
    pub struct BenchHybridRenderer {
        sw: SwRenderer,
        accel: BenchPixelEngine,
    }
    route {
        default => sw,
        fill_rect => accel,
        blit => accel,
    }
}

/// Renderer factory for `mirui-bench` supporting both full-screen and strip-band
/// software rendering with optional `compose_backend!` board-accelerated `RGB565Swapped` paths.
pub struct BenchRendererFactory {
    sw: SwRendererFactory,
    sw_band: SwBandRendererFactory,
    accel: Option<&'static dyn PixelKernelAccelerator>,
    band_mode: bool,
}

impl BenchRendererFactory {
    pub fn affine(accel: Option<&'static dyn PixelKernelAccelerator>) -> Self {
        Self {
            sw: SwRendererFactory::affine(),
            sw_band: SwBandRendererFactory::affine(),
            accel,
            band_mode: false,
        }
    }

    #[cfg(feature = "tier-projective")]
    pub fn projective(accel: Option<&'static dyn PixelKernelAccelerator>) -> Self {
        Self {
            sw: SwRendererFactory::projective(),
            sw_band: SwBandRendererFactory::projective(),
            accel,
            band_mode: false,
        }
    }

    pub fn with_quality(mut self, quality: SwQuality) -> Self {
        self.sw = self.sw.with_quality(quality);
        self.sw_band = self.sw_band.with_quality(quality);
        self
    }

    pub fn with_band_mode(mut self, enabled: bool) -> Self {
        self.band_mode = enabled;
        self
    }
}

impl BandRendererMaker for BenchRendererFactory {
    type Renderer<'a>
        = SwBandRenderer<BenchHybridRenderer<SwRenderer<'a>, BenchPixelEngine>>
    where
        Self: 'a;

    fn prepare_band_frame(&mut self, viewport: &Viewport, band_capacity_pixels: usize) {
        self.sw_band
            .prepare_band_frame(viewport, band_capacity_pixels);
    }

    fn make_band<'a>(
        &'a mut self,
        pixels: &'a mut [u8],
        band_area: PhysicalRect,
        format: ColorFormat,
        viewport: &Viewport,
    ) -> Result<Self::Renderer<'a>, RenderError> {
        let sw = self
            .sw_band
            .make_band(pixels, band_area, format, viewport)?
            .into_inner();
        Ok(SwBandRenderer::new(
            BenchHybridRenderer::new(sw, BenchPixelEngine::new(self.accel)),
            band_area,
            *viewport,
        ))
    }
}

impl<B: FramebufferAccess + BandAccess> FullFrameFactory<B> for BenchRendererFactory {
    type Renderer<'a>
        = BenchHybridRenderer<SwRenderer<'a>, BenchPixelEngine>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a> {
        let sw = self.sw.make(backend, transform);
        BenchHybridRenderer::new(sw, BenchPixelEngine::new(self.accel))
    }

    fn try_make<'a>(
        &'a mut self,
        backend: &'a mut B,
        transform: &Viewport,
    ) -> Result<Self::Renderer<'a>, RenderError> {
        let sw = self.sw.try_make(backend, transform)?;
        Ok(BenchHybridRenderer::new(
            sw,
            BenchPixelEngine::new(self.accel),
        ))
    }
}

impl<B: FramebufferAccess + BandAccess> RendererFactory<B> for BenchRendererFactory {
    fn supports_projective(&self) -> Option<bool> {
        <SwRendererFactory as RendererFactory<B>>::supports_projective(&self.sw)
    }

    fn supports_scroll_blit(&self) -> bool {
        !self.band_mode
    }

    fn supports_snapshot(&self) -> bool {
        !self.band_mode
    }

    fn mirror_buffers(
        &mut self,
        backend: &mut B,
        plan: &mirui::ui::dirty::DirtyRegions,
        redraw: &[PhysicalRect],
        transform: &Viewport,
    ) -> Result<(), RenderError> {
        if self.band_mode {
            Ok(())
        } else {
            self.sw.mirror_buffers(backend, plan, redraw, transform)
        }
    }

    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        if self.band_mode {
            present_band_frame(self, flush, viewport, physical, clock_ns, paint)
        } else {
            present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
        }
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        if self.band_mode {
            Err(PresentError::render(
                RenderError::Unsupported(mirui::render::RenderFeature::Readback),
                clock_ns.map(|f| f()),
            ))
        } else {
            snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
        }
    }

    fn trim_memory(&mut self) {
        <SwRendererFactory as RendererFactory<B>>::trim_memory(&mut self.sw);
        <SwBandRendererFactory as RendererFactory<B>>::trim_memory(&mut self.sw_band);
    }
}

fn blend_solid_rgb565_swapped_bytes(row: &mut [u8], color: &mirui::types::Color, alpha: u8) {
    for px in row.chunks_exact_mut(2) {
        let raw = u16::from_be_bytes([px[0], px[1]]);
        let r5 = (raw >> 11) as u8;
        let g6 = ((raw >> 5) & 0x3F) as u8;
        let b5 = (raw & 0x1F) as u8;
        let dst = mirui::types::Color::rgb(
            (r5 << 3) | (r5 >> 2),
            (g6 << 2) | (g6 >> 4),
            (b5 << 3) | (b5 >> 2),
        );
        let blended = mirui::render::texture::blend_straight_source_over(color, &dst, alpha);
        let packed = ColorFormat::RGB565Swapped.pack(&blended).to_le_bytes();
        px[0] = packed[0];
        px[1] = packed[1];
    }
}

#[cfg(test)]
#[path = "../tests/unit/surface.rs"]
mod tests;
