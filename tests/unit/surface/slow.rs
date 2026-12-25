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

impl crate::render::factory::DefaultRenderer for SpySurface {
    type Factory = crate::render::factory::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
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

#[test]
fn slow_surface_supports_band_access_and_default_renderer() {
    let mut strip = [0u8; 16 * 4 * 4];
    let mut flushed = 0usize;
    let band = crate::surface::band::BandSurface::single(
        &mut strip[..],
        16,
        8,
        ColorFormat::RGBA8888,
        |_bytes, _area| {
            flushed += 1;
        },
    )
    .build()
    .unwrap();
    let slow = SlowSurface::new(band, 0);
    assert_eq!(slow.band_capacity_pixels(), 64);
    let mut app = App::new(slow);
    app.spawn_root()
        .bg_color(crate::types::Color::rgb(20, 30, 40))
        .id();
    app.render().unwrap();
    assert_eq!(flushed, 2);
}
