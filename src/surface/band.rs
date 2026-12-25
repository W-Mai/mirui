//! Bounded-buffer band/strip surfaces for displays driven without a full-screen
//! CPU framebuffer.

use super::framebuf::TransportFlush;
pub use super::framebuf::{FallibleFlush, FlushHandler, FramebufError, InputSource, NoInput};
use super::transport::{PixelTransport, TransferFrame, TransportRing};
use super::{
    BackbufferPersistence, BandAccess, BandBuffer, DisplayInfo, HostCapabilities, InputEvent,
    RedrawStrategy, Surface, SurfaceMeta,
};
use crate::render::RenderError;
use crate::render::factory::{DefaultRenderer, SwBandRendererFactory};
use crate::render::texture::ColorFormat;
use crate::types::{Fixed, PhysicalRect};

/// Internal storage wrapper for a synchronous single-strip [`BandSurface`].
#[doc(hidden)]
pub struct SingleBand<S> {
    buf: S,
    checked_out: Option<PhysicalRect>,
}

/// Internal storage wrapper for a 1- or 2-slot DMA [`BandSurface`].
#[doc(hidden)]
pub struct DmaBand<B, T: PixelTransport<B>, const N: usize> {
    ring: TransportRing<B, T, N>,
    next_slot: usize,
}

/// Chainable builder for [`BandSurface`].
///
/// - Created via [`BandSurface::single`] for a synchronous single-strip
///   callback surface.
/// - Created via [`BandSurface::with_transport`] or [`BandSurface::ping_pong`]
///   for single- or double-buffered zero-copy [`PixelTransport`] DMA strips.
#[must_use = "call build() to construct the BandSurface"]
pub struct BandSurfaceBuilder<F, I, S> {
    storage: S,
    meta: SurfaceMeta,
    flush: F,
    input: I,
}

impl<F, I, S> BandSurfaceBuilder<F, I, S> {
    /// Set the physical pixel format.
    pub fn format(mut self, format: ColorFormat) -> Self {
        self.meta.format = format;
        self
    }

    /// Set the HiDPI scale factor. `width` / `height` remain the **physical**
    /// display dimensions; logical dimensions reported by `display_info()`
    /// become `(physical / scale)`.
    pub fn scale(mut self, scale: Fixed) -> Self {
        self.meta.scale = scale;
        self
    }

    /// Select how dirty regions are grouped before strip partitioning.
    pub fn redraw_strategy(mut self, strategy: RedrawStrategy) -> Self {
        self.meta.redraw_strategy = strategy;
        self
    }

    /// Mark whether this surface runs without a live user-facing display (`HostCapabilities.headless`).
    pub const fn headless(mut self, headless: bool) -> Self {
        self.meta.headless = headless;
        self
    }

    /// Attach an input polling callback or [`InputSource`].
    pub fn input<J: InputSource>(self, input: J) -> BandSurfaceBuilder<F, J, S> {
        BandSurfaceBuilder {
            storage: self.storage,
            meta: self.meta,
            flush: self.flush,
            input,
        }
    }
}

impl<F: FlushHandler, I, S> BandSurfaceBuilder<F, I, SingleBand<S>> {
    /// Replace the synchronous strip callback with a fallible handler returning
    /// `Result<(), RenderError>`.
    ///
    /// As with [`BandSurface::single`], the slice passed to `flush` is tightly
    /// packed for `area` only (`area.width() * area.height() * format.bytes_per_pixel()`
    /// bytes, starting at `(area.x(), area.y())`).
    pub fn try_flush<G>(self, flush: G) -> BandSurfaceBuilder<FallibleFlush<G>, I, SingleBand<S>>
    where
        G: FnMut(&[u8], PhysicalRect) -> Result<(), RenderError>,
    {
        BandSurfaceBuilder {
            storage: self.storage,
            meta: self.meta,
            flush: FallibleFlush(flush),
            input: self.input,
        }
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>>
    BandSurfaceBuilder<F, I, SingleBand<S>>
{
    /// Validate display dimensions and strip capacity (at least 1 pixel) and
    /// construct the surface without heap allocation.
    pub fn build(self) -> Result<BandSurface<F, I, SingleBand<S>>, FramebufError> {
        if self.meta.width == 0 || self.meta.height == 0 {
            return Err(FramebufError::ZeroDimensions);
        }
        let bpp = self.meta.format.bytes_per_pixel();
        let actual = self.storage.buf.as_ref().len();
        if actual < bpp {
            return Err(FramebufError::BufferTooSmall {
                required: bpp,
                actual,
            });
        }
        Ok(BandSurface {
            storage: self.storage,
            meta: self.meta.normalized(),
            capacity_pixels: actual / bpp,
            flush_cb: self.flush,
            input: self.input,
        })
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize>
    BandSurfaceBuilder<TransportFlush, I, DmaBand<B, T, N>>
{
    /// Validate display dimensions and transport strip capacity (at least 1
    /// pixel) and construct the surface without heap allocation.
    pub fn build(self) -> Result<BandSurface<TransportFlush, I, DmaBand<B, T, N>>, FramebufError> {
        if self.meta.width == 0 || self.meta.height == 0 {
            return Err(FramebufError::ZeroDimensions);
        }
        let bpp = self.meta.format.bytes_per_pixel();
        let actual = self.storage.ring.capacity_bytes();
        if actual < bpp {
            return Err(FramebufError::BufferTooSmall {
                required: bpp,
                actual,
            });
        }
        Ok(BandSurface {
            storage: self.storage,
            meta: self.meta.normalized(),
            capacity_pixels: actual / bpp,
            flush_cb: self.flush,
            input: self.input,
        })
    }
}

/// Bounded-buffer display surface that renders dirty regions in disjoint
/// physical strips without allocating a full-screen CPU framebuffer.
///
/// The connected panel retains previous pixels in display GRAM, so
/// [`Surface::persistence`] reports [`BackbufferPersistence::Persistent`] and
/// only dirty regions are partitioned into strips and transmitted.
pub struct BandSurface<F, I, S> {
    storage: S,
    meta: SurfaceMeta,
    capacity_pixels: usize,
    flush_cb: F,
    input: I,
}

impl<F: FnMut(&[u8], PhysicalRect), S: AsRef<[u8]> + AsMut<[u8]>>
    BandSurface<F, NoInput, SingleBand<S>>
{
    /// Start configuring a synchronous single-strip band surface backed by
    /// caller-owned storage (such as `&mut [u8]` or `[u8; N]`).
    ///
    /// # Tightly Packed Strip Callback Contract
    ///
    /// Unlike [`super::framebuf::FramebufSurface`], whose flush callback
    /// receives the **entire screen framebuffer** and must slice out `area`
    /// using the full display stride, `BandSurface::single` passes `bytes`
    /// **tightly packed for `area` only**:
    /// - `bytes.len() == usize::from(area.width()) * usize::from(area.height()) * format.bytes_per_pixel()`
    /// - Byte `0` is physical pixel `(area.x(), area.y())`
    /// - Row stride is `usize::from(area.width()) * format.bytes_per_pixel()`
    ///
    /// Set the panel address window (`CASET`/`RASET`) to `area` and transmit
    /// the entire `bytes` slice in one contiguous write.
    pub fn single(
        storage: S,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        flush_cb: F,
    ) -> BandSurfaceBuilder<F, NoInput, SingleBand<S>> {
        BandSurfaceBuilder {
            storage: SingleBand {
                buf: storage,
                checked_out: None,
            },
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                format,
                BackbufferPersistence::Persistent,
            ),
            flush: flush_cb,
            input: NoInput,
        }
    }
}

impl<B, T: PixelTransport<B>> BandSurface<TransportFlush, NoInput, DmaBand<B, T, 1>> {
    /// Start configuring a single-strip zero-copy DMA band surface backed by a
    /// [`PixelTransport`].
    pub fn with_transport(
        buf: B,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        transport: T,
    ) -> BandSurfaceBuilder<TransportFlush, NoInput, DmaBand<B, T, 1>> {
        BandSurfaceBuilder {
            storage: DmaBand {
                ring: TransportRing::new([buf], transport),
                next_slot: 0,
            },
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                format,
                BackbufferPersistence::Persistent,
            ),
            flush: TransportFlush,
            input: NoInput,
        }
    }
}

impl<B, T: PixelTransport<B>> BandSurface<TransportFlush, NoInput, DmaBand<B, T, 2>> {
    /// Start configuring a double-buffered ping-pong zero-copy DMA band surface
    /// backed by a [`PixelTransport`].
    ///
    /// Overlaps CPU rasterization of strip `k` into one buffer with hardware
    /// DMA transmission of strip `k - 1` from the other buffer.
    pub fn ping_pong(
        buf_a: B,
        buf_b: B,
        physical_w: u16,
        physical_h: u16,
        format: ColorFormat,
        transport: T,
    ) -> BandSurfaceBuilder<TransportFlush, NoInput, DmaBand<B, T, 2>> {
        BandSurfaceBuilder {
            storage: DmaBand {
                ring: TransportRing::new([buf_a, buf_b], transport),
                next_slot: 0,
            },
            meta: SurfaceMeta::new(
                physical_w,
                physical_h,
                format,
                BackbufferPersistence::Persistent,
            ),
            flush: TransportFlush,
            input: NoInput,
        }
    }
}

impl<I, B, T: PixelTransport<B>, const N: usize> BandSurface<TransportFlush, I, DmaBand<B, T, N>> {
    /// Wait for any in-flight strip transfer to complete so hardware and bus
    /// lines are idle.
    pub fn wait_idle(&mut self) -> Result<(), RenderError> {
        self.storage.ring.drain_active()
    }

    /// Borrow the underlying [`PixelTransport`].
    #[inline]
    pub const fn transport(&self) -> &T {
        self.storage.ring.transport()
    }
}

fn validate_band_area(meta: &SurfaceMeta, area: PhysicalRect) -> Result<usize, RenderError> {
    if area.is_empty() || area.right() > meta.width || area.bottom() > meta.height {
        return Err(RenderError::InvalidGeometry);
    }
    usize::from(area.width())
        .checked_mul(usize::from(area.height()))
        .and_then(|px| px.checked_mul(meta.format.bytes_per_pixel()))
        .ok_or(RenderError::InvalidGeometry)
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> DefaultRenderer
    for BandSurface<F, I, SingleBand<S>>
{
    type Factory = SwBandRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        SwBandRendererFactory::platform_default()
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize> DefaultRenderer
    for BandSurface<TransportFlush, I, DmaBand<B, T, N>>
{
    type Factory = SwBandRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        SwBandRendererFactory::platform_default()
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> Surface
    for BandSurface<F, I, SingleBand<S>>
{
    fn display_info(&self) -> DisplayInfo {
        self.meta.display_info()
    }

    fn physical_size(&self) -> (u32, u32) {
        self.meta.physical_size()
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Err(RenderError::InvalidScope)
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        if self.storage.checked_out.is_some() {
            return Err(RenderError::InvalidScope);
        }
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        if self.storage.checked_out.is_some() {
            return Err(RenderError::InvalidScope);
        }
        Ok(())
    }

    fn abort_flush(&mut self) {
        self.storage.checked_out = None;
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll()
    }

    fn persistence(&self) -> BackbufferPersistence {
        self.meta.persistence
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.meta.redraw_strategy
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.meta.host_capabilities()
    }
}

impl<F: FlushHandler, I: InputSource, S: AsRef<[u8]> + AsMut<[u8]>> BandAccess
    for BandSurface<F, I, SingleBand<S>>
{
    fn band_capacity_pixels(&self) -> usize {
        self.capacity_pixels
    }

    fn acquire_band(&mut self, area: PhysicalRect) -> Result<BandBuffer<'_>, RenderError> {
        if self.storage.checked_out.is_some() {
            return Err(RenderError::InvalidScope);
        }
        let req = validate_band_area(&self.meta, area)?;
        let slice = self.storage.buf.as_mut();
        if req > slice.len() {
            return Err(RenderError::InvalidGeometry);
        }
        self.storage.checked_out = Some(area);
        Ok(BandBuffer::new(
            0,
            area,
            self.meta.format,
            &mut slice[..req],
        ))
    }

    fn submit_band(&mut self, slot: usize, area: PhysicalRect) -> Result<(), RenderError> {
        if slot != 0 || self.storage.checked_out != Some(area) {
            return Err(RenderError::InvalidScope);
        }
        let req = validate_band_area(&self.meta, area)?;
        self.storage.checked_out = None;
        let slice = self.storage.buf.as_ref();
        if req > slice.len() {
            return Err(RenderError::InvalidGeometry);
        }
        self.flush_cb.flush(&slice[..req], area)
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize> Surface
    for BandSurface<TransportFlush, I, DmaBand<B, T, N>>
{
    fn display_info(&self) -> DisplayInfo {
        self.meta.display_info()
    }

    fn physical_size(&self) -> (u32, u32) {
        self.meta.physical_size()
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Err(RenderError::InvalidScope)
    }

    fn begin_flush(&mut self) -> Result<(), RenderError> {
        if self.storage.ring.has_checked_out() {
            return Err(RenderError::InvalidScope);
        }
        self.storage.ring.drain_active()
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        if self.storage.ring.has_checked_out() {
            return Err(RenderError::InvalidScope);
        }
        self.storage.ring.drain_active()
    }

    fn abort_flush(&mut self) {
        let _ = self.storage.ring.abort_and_drain();
        self.storage.next_slot = 0;
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll()
    }

    fn persistence(&self) -> BackbufferPersistence {
        self.meta.persistence
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        self.meta.redraw_strategy
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.meta.host_capabilities()
    }
}

impl<I: InputSource, B, T: PixelTransport<B>, const N: usize> BandAccess
    for BandSurface<TransportFlush, I, DmaBand<B, T, N>>
{
    fn band_capacity_pixels(&self) -> usize {
        self.capacity_pixels
    }

    fn acquire_band(&mut self, area: PhysicalRect) -> Result<BandBuffer<'_>, RenderError> {
        if self.storage.ring.has_checked_out() {
            return Err(RenderError::InvalidScope);
        }
        let req = validate_band_area(&self.meta, area)?;
        let slot = self.storage.next_slot;
        let pixels = self.storage.ring.acquire_band(slot, area, req)?;
        Ok(BandBuffer::new(slot, area, self.meta.format, pixels))
    }

    fn submit_band(&mut self, slot: usize, area: PhysicalRect) -> Result<(), RenderError> {
        let stride_bytes = usize::from(area.width())
            .checked_mul(self.meta.format.bytes_per_pixel())
            .ok_or(RenderError::InvalidGeometry)?;
        let regions = [area];
        let frame = TransferFrame::new(self.meta.format, area, stride_bytes, &regions);
        self.storage.ring.submit(slot, Some(area), frame)?;
        self.storage.next_slot = (slot + 1) % N;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/band.rs"]
mod tests;
