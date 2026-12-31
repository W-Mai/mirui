use super::*;
use crate::app::App;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::prelude::*;
use crate::render::RenderError;
use crate::render::factory::{DefaultRenderer, SwRendererFactory};
use crate::render::texture::{ColorFormat, Texture};
use crate::surface::{DisplayInfo, FramebufferAccess, Surface};
use crate::types::{Fixed, PhysicalRect};
use crate::ui::UserState;
use alloc::vec;
use alloc::vec::Vec;

struct RecordingCursorSurface {
    width: u16,
    height: u16,
    buf: Vec<u8>,
    cursors: Vec<CursorIcon>,
}

impl RecordingCursorSurface {
    fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            buf: vec![0u8; usize::from(width) * usize::from(height) * 4],
            cursors: Vec::new(),
        }
    }
}

impl DefaultRenderer for RecordingCursorSurface {
    type Factory = SwRendererFactory;
    fn default_renderer(&self) -> Self::Factory {
        SwRendererFactory::platform_default()
    }
}

impl Surface for RecordingCursorSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(self.width, self.height, Fixed::ONE, ColorFormat::RGBA8888)
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.cursors.push(cursor);
    }
}

impl FramebufferAccess for RecordingCursorSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        Texture::new(
            &mut self.buf,
            self.width,
            self.height,
            ColorFormat::RGBA8888,
        )
        .unwrap()
    }
}

#[crate::compose]
fn cursor_scene() -> Entity {
    ui! {
        View (width: 240, height: 120) {
            Button (
                id: "btn",
                position: Position::Absolute,
                left: 10,
                top: 10,
                width: 60,
                height: 30
            ) {
                Text ("OK")
            }
            Button (
                id: "disabled_btn",
                position: Position::Absolute,
                left: 80,
                top: 10,
                width: 60,
                height: 30
            ) [UserState::Disabled] {
                Text ("Off")
            }
            TextInput (
                id: "input",
                position: Position::Absolute,
                left: 150,
                top: 10,
                width: 70,
                height: 30
            )
            Button (
                id: "custom_btn",
                position: Position::Absolute,
                left: 10,
                top: 56,
                width: 60,
                height: 30
            ) [HoverCursor(CursorIcon::Grab)] {
                Text ("Grab")
            }
            View (
                id: "plain_canvas",
                position: Position::Absolute,
                left: 10,
                top: 90,
                width: 60,
                height: 24
            ) [HoverCursor(CursorIcon::Crosshair)] {}
            SplitPane (
                id: "split",
                position: Position::Absolute,
                left: 80,
                top: 56,
                width: 140,
                height: 44,
                ratio: Fixed::from_f32(0.5),
                handle_size: Fixed::from_int(8)
            ) {
                View (width: Dimension::FULL, height: Dimension::FULL) {}
                View (width: Dimension::FULL, height: Dimension::FULL) {}
            }
        }
    }
}

fn move_mouse(app: &mut App<RecordingCursorSurface, SwRendererFactory>, x: i32, y: i32) {
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    });
    app.step();
}

#[test]
fn cursor_resolves_widget_hooks_explicit_override_and_disabled_state() {
    let mut app = App::builder(RecordingCursorSurface::new(240, 120)).build();
    let root = app.spawn_root().ignore_safe_area().id();
    app.compose(root, cursor_scene());
    app.step();

    // Hover enabled Button -> Pointer
    move_mouse(&mut app, 30, 22);
    assert_eq!(
        app.backend.cursors.last().copied(),
        Some(CursorIcon::Pointer)
    );

    // Hover disabled Button -> Default
    move_mouse(&mut app, 100, 22);
    assert_eq!(
        app.backend.cursors.last().copied(),
        Some(CursorIcon::Default)
    );

    // Hover TextInput -> Text
    move_mouse(&mut app, 175, 22);
    assert_eq!(app.backend.cursors.last().copied(), Some(CursorIcon::Text));

    // Hover Button with explicit HoverCursor(Grab) -> Grab overrides Pointer
    move_mouse(&mut app, 30, 70);
    assert_eq!(app.backend.cursors.last().copied(), Some(CursorIcon::Grab));

    // Hover plain non-Button View with HoverCursor(Crosshair) -> hit-tested automatically
    move_mouse(&mut app, 30, 100);
    assert_eq!(
        app.backend.cursors.last().copied(),
        Some(CursorIcon::Crosshair)
    );

    // Idle step with unchanged pointer does not re-send set_cursor and allocates 0 bytes
    let count_before = app.backend.cursors.len();
    let allocs = crate::test_support::tracked_allocations(|| {
        cursor_system(&mut app.world).unwrap();
    });
    assert_eq!(allocs, 0);
    app.step();
    assert_eq!(app.backend.cursors.len(), count_before);

    // Hover SplitPane horizontal divider (x = 80 + (140 - 8)/2 + 4 = 150, y = 78) -> ColResize
    move_mouse(&mut app, 150, 78);
    assert_eq!(
        app.backend.cursors.last().copied(),
        Some(CursorIcon::ColResize)
    );

    // Active drag on SplitPane divider keeps ColResize even when dragging over Button!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(78),
    });
    app.step();
    move_mouse(&mut app, 30, 22);
    assert_eq!(
        app.backend.cursors.last().copied(),
        Some(CursorIcon::ColResize)
    );

    // Releasing the drag restores the hovered Button's Pointer cursor.
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(22),
    });
    app.step();
    assert_eq!(
        app.backend.cursors.last().copied(),
        Some(CursorIcon::Pointer)
    );
}
