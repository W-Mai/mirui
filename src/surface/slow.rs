//! Wraps another `Surface` and sleeps inside `flush` to approximate
//! slow embedded displays (SPI / parallel RGB) when profiling on
//! host. `std` only — bare metal has no `thread::sleep`.

use super::{
    BackbufferPersistence, BandAccess, BandBuffer, DisplayInfo, FramebufferAccess,
    HostCapabilities, InputEvent, SafeAreaInsets, Surface,
};
use crate::render::texture::Texture;
use crate::types::{PhysicalRect, Rect, Viewport};
use core::time::Duration;

/// Approximate cost of a 16-bit pixel pushed over 80 MHz SPI:
/// ~200 ns/px ≈ 32 ms for a 240×240 frame. Pick a smaller value for
/// faster wall-clock iteration when profiling.
pub const NS_PER_PIXEL_SPI_80MHZ_RGB565: u32 = 200;

pub struct SlowSurface<S: Surface> {
    inner: S,
    ns_per_pixel: u32,
}

impl<S: Surface> SlowSurface<S> {
    pub fn new(inner: S, ns_per_pixel: u32) -> Self {
        Self {
            inner,
            ns_per_pixel,
        }
    }

    pub fn ns_per_pixel(&self) -> u32 {
        self.ns_per_pixel
    }

    pub fn set_ns_per_pixel(&mut self, ns: u32) {
        self.ns_per_pixel = ns;
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    fn sleep_for_area(&self, area: PhysicalRect) {
        let w = u64::from(area.width());
        let h = u64::from(area.height());
        let pixel_count = w.saturating_mul(h);
        let sleep_ns = pixel_count.saturating_mul(self.ns_per_pixel as u64);
        if sleep_ns > 0 {
            std::thread::sleep(Duration::from_nanos(sleep_ns));
        }
    }
}

impl<S> crate::render::factory::DefaultRenderer for SlowSurface<S>
where
    S: crate::render::factory::DefaultRenderer,
    S::Factory: crate::render::factory::RendererFactory<Self>,
{
    type Factory = S::Factory;

    fn default_renderer(&self) -> Self::Factory {
        self.inner.default_renderer()
    }
}

impl<S: Surface> Surface for SlowSurface<S> {
    fn visit_caches(
        &self,
        visit: &mut dyn FnMut(&'static str, &dyn crate::core::cache::CacheInspect),
    ) {
        self.inner.visit_caches(visit);
    }

    fn size_control(&mut self) -> Option<super::SurfaceSizeControl> {
        self.inner.size_control()
    }

    fn window_mode_control(&mut self) -> Option<super::WindowModeControl> {
        self.inner.window_mode_control()
    }

    fn window_control(&mut self) -> Option<super::WindowControl> {
        self.inner.window_control()
    }

    fn window_chrome_insets(&self) -> super::WindowChromeInsets {
        self.inner.window_chrome_insets()
    }

    fn service_user_gesture(&mut self) {
        self.inner.service_user_gesture();
    }
    fn display_info(&self) -> DisplayInfo {
        self.inner.display_info()
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.inner.safe_area_insets()
    }

    fn screen_radius(&self) -> crate::types::Fixed {
        self.inner.screen_radius()
    }

    fn screen_insets(&self) -> SafeAreaInsets {
        self.inner.screen_insets()
    }

    fn host_capabilities(&self) -> HostCapabilities {
        self.inner.host_capabilities()
    }

    fn viewport(&self) -> Viewport {
        self.inner.viewport()
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        // `area` is in physical pixels (`App::render_dirty` did the
        // logical→physical conversion), so w*h matches the byte
        // stream size the real backend would push.
        self.sleep_for_area(area);
        self.inner.flush(area)
    }

    fn begin_flush(&mut self) -> Result<(), crate::render::RenderError> {
        self.inner.begin_flush()
    }

    fn end_flush(&mut self) -> Result<(), crate::render::RenderError> {
        self.inner.end_flush()
    }

    fn abort_flush(&mut self) {
        self.inner.abort_flush();
    }

    fn frame_end(&mut self) -> Result<(), crate::render::RenderError> {
        self.inner.frame_end()
    }

    fn buffer_count(&self) -> usize {
        self.inner.buffer_count()
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.inner.poll_event()
    }

    fn set_text_input(&mut self, state: Option<crate::ui::text_input::TextInputState>) {
        self.inner.set_text_input(state);
    }

    fn set_cursor(&mut self, cursor: super::CursorIcon) {
        self.inner.set_cursor(cursor);
    }

    fn write_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardWrite,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        self.inner.write_clipboard(request)
    }

    fn read_clipboard(
        &mut self,
        request: crate::ui::clipboard::ClipboardRead,
    ) -> crate::ui::clipboard::ClipboardDispatch {
        self.inner.read_clipboard(request)
    }

    fn screen_rect(&self) -> Rect {
        self.inner.screen_rect()
    }

    fn physical_size(&self) -> (u32, u32) {
        self.inner.physical_size()
    }

    fn persistence(&self) -> BackbufferPersistence {
        self.inner.persistence()
    }

    fn redraw_strategy(&self) -> super::RedrawStrategy {
        self.inner.redraw_strategy()
    }

    fn needs_redraw(&self) -> bool {
        self.inner.needs_redraw()
    }
}

impl<S: FramebufferAccess> FramebufferAccess for SlowSurface<S> {
    fn framebuffer(&mut self) -> Texture<'_> {
        self.inner.framebuffer()
    }

    fn try_framebuffer(&mut self) -> Result<Texture<'_>, crate::render::RenderError> {
        self.inner.try_framebuffer()
    }

    fn all_buffers(&mut self) -> alloc::vec::Vec<Texture<'_>> {
        self.inner.all_buffers()
    }
}

impl<S: BandAccess> BandAccess for SlowSurface<S> {
    fn band_capacity_pixels(&self) -> usize {
        self.inner.band_capacity_pixels()
    }

    fn acquire_band(
        &mut self,
        area: PhysicalRect,
    ) -> Result<BandBuffer<'_>, crate::render::RenderError> {
        self.inner.acquire_band(area)
    }

    fn submit_band(
        &mut self,
        slot: usize,
        area: PhysicalRect,
    ) -> Result<(), crate::render::RenderError> {
        self.sleep_for_area(area);
        self.inner.submit_band(slot, area)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/slow.rs"]
mod tests;
