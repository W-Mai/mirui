//! Wraps another `Surface` and sleeps inside `flush` to approximate
//! slow embedded displays (SPI / parallel RGB) when profiling on
//! host. `std` only — bare metal has no `thread::sleep`.

use super::{
    BackbufferPersistence, DisplayInfo, FramebufferAccess, InputEvent, SafeAreaInsets, Surface,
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
}

impl<S: FramebufferAccess> crate::render::factory::DefaultRenderer for SlowSurface<S> {
    type Factory = crate::render::factory::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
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
    fn display_info(&self) -> DisplayInfo {
        self.inner.display_info()
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.inner.safe_area_insets()
    }

    fn viewport(&self) -> Viewport {
        self.inner.viewport()
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        // `area` is in physical pixels (`App::render_dirty` did the
        // logical→physical conversion), so w*h matches the byte
        // stream size the real backend would push.
        let w = u64::from(area.width());
        let h = u64::from(area.height());
        let pixel_count = w.saturating_mul(h);
        let sleep_ns = pixel_count.saturating_mul(self.ns_per_pixel as u64);
        if sleep_ns > 0 {
            std::thread::sleep(Duration::from_nanos(sleep_ns));
        }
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

    fn all_buffers(&mut self) -> alloc::vec::Vec<Texture<'_>> {
        self.inner.all_buffers()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::render::texture::ColorFormat;
    use crate::surface::framebuf::FramebufSurface;
    use crate::types::Fixed;
    use crate::ui::clipboard::{ClipboardDispatch, ClipboardError, ClipboardRead, ClipboardWrite};
    use crate::ui::text_input::TextInputState;
    use crate::ui::widgets::TextInput;

    struct SpySurface {
        pixels: FramebufSurface<fn(&[u8], PhysicalRect)>,
        insets: SafeAreaInsets,
        viewport: Viewport,
        text_input_calls: usize,
        write_calls: usize,
        read_calls: usize,
    }

    impl Surface for SpySurface {
        fn display_info(&self) -> DisplayInfo {
            DisplayInfo {
                width: 100,
                height: 80,
                scale: Fixed::from_int(2),
                format: ColorFormat::RGBA8888,
            }
        }

        fn safe_area_insets(&self) -> SafeAreaInsets {
            self.insets
        }

        fn viewport(&self) -> Viewport {
            self.viewport
        }

        fn flush(&mut self, area: PhysicalRect) -> Result<(), crate::render::RenderError> {
            self.pixels.flush(area)
        }

        fn poll_event(&mut self) -> Option<InputEvent> {
            None
        }

        fn set_text_input(&mut self, _state: Option<TextInputState>) {
            self.text_input_calls += 1;
        }

        fn write_clipboard(&mut self, request: ClipboardWrite) -> ClipboardDispatch {
            self.write_calls += 1;
            ClipboardDispatch::Complete(request.complete(Ok(())))
        }

        fn read_clipboard(&mut self, request: ClipboardRead) -> ClipboardDispatch {
            self.read_calls += 1;
            ClipboardDispatch::Complete(request.complete(Err(ClipboardError::Unavailable)))
        }
    }

    impl FramebufferAccess for SpySurface {
        fn framebuffer(&mut self) -> Texture<'_> {
            self.pixels.framebuffer()
        }
    }

    #[test]
    fn slow_surface_forwards_insets_viewport_text_input_and_clipboard() {
        let insets = SafeAreaInsets {
            top: Fixed::from_int(12),
            right: Fixed::from_int(4),
            bottom: Fixed::from_int(8),
            left: Fixed::from_int(4),
        };
        let viewport = Viewport::new(200, 160, Fixed::from_int(2)).with_logical_size(100, 80);
        let spy = SpySurface {
            pixels: FramebufSurface::headless(200, 160),
            insets,
            viewport,
            text_input_calls: 0,
            write_calls: 0,
            read_calls: 0,
        };
        let slow = SlowSurface::new(spy, 0);
        assert_eq!(slow.safe_area_insets(), insets);
        assert_eq!(slow.viewport(), viewport);

        let mut app = App::new(slow);
        let root = app.spawn_root().id();
        let input = app.compose(root, |ui| ui.spawn(TextInput::build()));
        app.world
            .get_mut::<crate::ui::widgets::TextEditing>(input)
            .unwrap()
            .set_text("hello")
            .unwrap();
        crate::ui::selection::select_all(&mut app.world, input);
        crate::ui::clipboard::copy(&mut app.world, input);
        let _ = app.poll_event();
        assert!(app.backend.inner().text_input_calls >= 1);
        assert_eq!(app.backend.inner().write_calls, 1);

        crate::ui::clipboard::paste(&mut app.world, input);
        let _ = app.poll_event();
        assert_eq!(app.backend.inner().read_calls, 1);
    }
}
