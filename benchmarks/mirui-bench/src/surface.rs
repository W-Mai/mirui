//! Zero-allocation instrumented surface wrapping [`FramebufSurface`].
//!
//! Captures exact flushed dirty rectangles, dirty pixel counts, and `FNV-1a 64-bit`
//! framebuffer hashes through the public [`Surface`] / [`FramebufferAccess`] traits
//! without ever reaching into `App::world`.

use alloc::vec::Vec;

use mirui::render::RenderError;
use mirui::render::factory::{DefaultRenderer, SwRendererFactory};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::framebuf::{FlushHandler, FramebufSurface, NoInput};
use mirui::surface::{
    BackbufferPersistence, DisplayInfo, FramebufferAccess, HostCapabilities, InputEvent,
    RedrawStrategy, Surface,
};
use mirui::types::PhysicalRect;

use crate::metrics::Fnv64;
use crate::profile::BenchProfile;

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

#[cfg(test)]
#[path = "../tests/unit/surface.rs"]
mod tests;
