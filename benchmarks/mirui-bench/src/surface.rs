//! Zero-allocation instrumented surface wrapping [`FramebufSurface`].
//!
//! Captures exact flushed dirty rectangles, dirty pixel counts, and `FNV-1a 64-bit`
//! framebuffer hashes through the public [`Surface`] / [`FramebufferAccess`] traits
//! without ever reaching into `App::world`.

use alloc::vec::Vec;

use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::factory::{
    ActiveFlush, DefaultRenderer, FramePaintContext, FullFrameFactory, PresentError,
    PresentTimings, RendererFactory, SwRendererFactory, present_full_frame, snapshot_full_frame,
};
use mirui::render::renderer::{DrawRequest, RenderRoute, Renderer};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::{PreparedDraw, RenderEngine, RenderError, SwQuality, SwRenderer};
use mirui::surface::framebuf::{FlushHandler, FramebufSurface, NoInput};
use mirui::surface::{
    BackbufferPersistence, DisplayInfo, FramebufferAccess, HostCapabilities, InputEvent,
    RedrawStrategy, Surface,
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

/// CPU framebuffer surface with zero-alloc dirty-rect accounting and pixel hashing.
pub struct BenchSurface<F = NoopBenchFlush, S = Vec<u8>> {
    inner: FramebufSurface<F, NoInput, S>,
    current: FrameFlushRecord,
    last_completed: FrameFlushRecord,
    total_dirty_pixels: u64,
    total_flushed_frames: u32,
    use_projective: bool,
}

impl BenchSurface<NoopBenchFlush, Vec<u8>> {
    /// Allocate an owned framebuffer matching `profile` (`Compact` / `Embedded` / `Rich`).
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
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> BenchSurface<F, S> {
    /// Wrap a caller-supplied [`FramebufSurface`] (for example backed by static PSRAM or
    /// SRAM storage on an MCU, or forwarding flushes to a live display).
    pub fn wrap(inner: FramebufSurface<F, NoInput, S>, use_projective: bool) -> Self {
        Self {
            inner,
            current: FrameFlushRecord::new(),
            last_completed: FrameFlushRecord::new(),
            total_dirty_pixels: 0,
            total_flushed_frames: 0,
            use_projective,
        }
    }

    /// Borrow the underlying physical pixel slice (`width * height * bytes_per_pixel`).
    #[inline]
    pub fn pixels(&self) -> &[u8] {
        self.inner.pixels()
    }

    /// Active physical pixel format.
    #[inline]
    pub fn format(&self) -> ColorFormat {
        self.inner.display_info().format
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

    /// Compute a deterministic `FNV-1a 64-bit` hash of the full physical framebuffer.
    pub fn hash_framebuffer(&self) -> u64 {
        Fnv64::hash_bytes(self.inner.pixels())
    }

    /// Convert the current framebuffer to tightly packed `RGBA8888` bytes for PNG export.
    pub fn copy_rgba8888(&self) -> Vec<u8> {
        let info = self.inner.display_info();
        let (pw, ph) = self.inner.physical_size();
        let count = (pw as usize) * (ph as usize);
        let src = self.inner.pixels();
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
        self.inner.display_info()
    }

    fn physical_size(&self) -> (u32, u32) {
        self.inner.physical_size()
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        self.current.reset();
        self.inner.begin_flush()
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        self.current.record(area);
        self.inner.flush(area)
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        self.inner.end_flush()?;
        self.last_completed = self.current;
        self.total_dirty_pixels = self
            .total_dirty_pixels
            .saturating_add(self.current.dirty_pixels);
        if self.current.flush_calls > 0 {
            self.total_flushed_frames = self.total_flushed_frames.saturating_add(1);
        }
        Ok(())
    }

    fn abort_flush(&mut self) {
        self.current.reset();
        self.inner.abort_flush();
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        // When a frame produced zero dirty damage (`end_flush` was not called),
        // reflect zero dirty pixels in `last_completed`.
        if self.current.flush_calls == 0 {
            self.last_completed.reset();
        }
        self.current.reset();
        self.inner.frame_end()
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.inner.poll_event()
    }

    fn persistence(&self) -> BackbufferPersistence {
        self.inner.persistence()
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.inner.redraw_strategy()
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.inner.host_capabilities()
    }
}

impl<F: FlushHandler, S: AsRef<[u8]> + AsMut<[u8]>> FramebufferAccess for BenchSurface<F, S> {
    fn framebuffer(&mut self) -> Texture<'_> {
        self.inner.framebuffer()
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
            || target.target_origin() != (0, 0)
            || target.target.format() != ColorFormat::RGB565Swapped
            || target.target.alpha_mode != mirui::render::texture::AlphaMode::Opaque
        {
            return target.submit(draw);
        }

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
                let screen = Rect::new(0, 0, target.target.width(), target.target.height());
                let Some(clipped) = phys_area
                    .intersect(&phys_clip)
                    .and_then(|r| r.intersect(&screen))
                else {
                    return Ok(());
                };
                let (x0, y0, x1, y1) = clipped.pixel_bounds();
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
                        let (_, mid, _) = unsafe { row.align_to_mut::<u16>() };
                        let _ = accel.blend_solid_rgb565(mid, pixel, effective_opa);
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
                let clip_x0 = cx0.max(0);
                let clip_y0 = cy0.max(0);
                let clip_x1 = cx1.min(i32::from(target.target.width()));
                let clip_y1 = cy1.min(i32::from(target.target.height()));
                let draw_x0 = dx0.max(clip_x0);
                let draw_y0 = dy0.max(clip_y0);
                let draw_x1 = (dx0 + dw).min(clip_x1);
                let draw_y1 = (dy0 + dh).min(clip_y1);
                if draw_x1 <= draw_x0 || draw_y1 <= draw_y0 {
                    return Ok(());
                }
                let src_start_x = sx0 + (draw_x0 - dx0);
                let src_start_y = sy0 + (draw_y0 - dy0);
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
                let dst_b0 = (draw_x0 as usize) * 2;
                let dst_b1 = dst_b0 + copy_w * 2;
                let src_b0 = (src_start_x as usize) * 2;
                let src_b1 = src_b0 + copy_w * 2;
                for row_idx in 0..copy_h {
                    let s_base = (src_start_y as usize + row_idx) * src_stride;
                    let d_base = (draw_y0 as usize + row_idx) * dst_stride;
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

/// Renderer factory for `mirui-bench` supporting both pure `SwRenderer` and `compose_backend!`
/// board-accelerated `RGB565Swapped` fill/blit paths.
pub struct BenchRendererFactory {
    sw: SwRendererFactory,
    accel: Option<&'static dyn PixelKernelAccelerator>,
}

impl BenchRendererFactory {
    pub fn affine(accel: Option<&'static dyn PixelKernelAccelerator>) -> Self {
        Self {
            sw: SwRendererFactory::affine(),
            accel,
        }
    }

    #[cfg(feature = "tier-projective")]
    pub fn projective(accel: Option<&'static dyn PixelKernelAccelerator>) -> Self {
        Self {
            sw: SwRendererFactory::projective(),
            accel,
        }
    }

    pub fn with_quality(mut self, quality: SwQuality) -> Self {
        self.sw = self.sw.with_quality(quality);
        self
    }
}

impl<B: FramebufferAccess> FullFrameFactory<B> for BenchRendererFactory {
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

impl<B: FramebufferAccess> RendererFactory<B> for BenchRendererFactory {
    fn supports_projective(&self) -> Option<bool> {
        <SwRendererFactory as RendererFactory<B>>::supports_projective(&self.sw)
    }

    fn supports_scroll_blit(&self) -> bool {
        true
    }

    fn mirror_buffers(
        &mut self,
        backend: &mut B,
        plan: &mirui::ui::dirty::DirtyRegions,
        redraw: &[PhysicalRect],
        transform: &Viewport,
    ) -> Result<(), RenderError> {
        self.sw.mirror_buffers(backend, plan, redraw, transform)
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
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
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
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }

    fn trim_memory(&mut self) {
        <SwRendererFactory as RendererFactory<B>>::trim_memory(&mut self.sw);
    }
}

#[cfg(test)]
#[path = "../tests/unit/surface.rs"]
mod tests;
