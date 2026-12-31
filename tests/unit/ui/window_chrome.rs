use super::*;
use crate::input::event::focus::Focusable;
use crate::input::event::gesture::Tap;
use crate::input::event::scroll::ScrollConfig;
use crate::surface::{MaximizeRequest, WindowControlHost, WindowState};
use crate::types::Fixed;
use crate::ui::{Parent, UserState};

#[crate::event]
fn noop_tap(_event: event!(Tap)) {}

#[test]
fn drag_region_handles_empty_space_and_double_click_maximize() {
    let mut world = World::new();
    let host = WindowControlHost::new(WindowState::default());
    world.insert_resource(host.control());

    let titlebar = world.spawn(WindowDragRegion::new());
    let title_text = world.spawn(Parent(titlebar));

    // Clicking a plain non-interactive label child inside the titlebar drags the window.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(120),
        Fixed::from_int(18),
        100
    ));
    assert!(host.take_drag());
    assert_eq!(host.take_maximize(), None);

    // Second click within 400 ms and 6 lpx dispatches native titlebar double-click.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(123),
        Fixed::from_int(20),
        350
    ));
    assert!(!host.take_drag());
    assert_eq!(
        host.take_maximize(),
        Some(MaximizeRequest::TitlebarDoubleClick)
    );

    // Third click starts a fresh drag because the double-click reset the tracker.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(123),
        Fixed::from_int(20),
        500
    ));
    assert!(host.take_drag());
    assert_eq!(host.take_maximize(), None);

    // Click far away (> 6 lpx) starts a fresh drag rather than double-click maximize.
    assert!(try_handle_window_drag(
        &mut world,
        title_text,
        Fixed::from_int(160),
        Fixed::from_int(20),
        600
    ));
    assert!(host.take_drag());
    assert_eq!(host.take_maximize(), None);
}

#[test]
fn interactive_descendants_and_disabled_regions_suppress_window_drag() {
    let mut world = World::new();
    crate::input::event::runtime::initialize(&mut world);
    let host = WindowControlHost::new(WindowState::default());
    world.insert_resource(host.control());

    let titlebar = world.spawn(WindowDragRegion::new());
    let focusable_btn = world.spawn((Focusable, Parent(titlebar)));
    let btn_icon = world.spawn(Parent(focusable_btn));
    let scroll_strip = world.spawn((ScrollConfig::default(), Parent(titlebar)));
    let custom_clickable = world.spawn(Parent(titlebar));
    crate::input::event::runtime::install_entity(
        &mut world,
        custom_clickable,
        crate::input::event::contract::EventKey::<Tap>::new(),
        noop_tap::callback::<crate::input::event::callback::NodeContext>(),
    )
    .unwrap();

    assert_eq!(resolve_drag_region(&world, focusable_btn), None);
    assert_eq!(resolve_drag_region(&world, btn_icon), None);
    assert_eq!(resolve_drag_region(&world, scroll_strip), None);
    assert_eq!(resolve_drag_region(&world, custom_clickable), None);
    assert!(!try_handle_window_drag(
        &mut world,
        btn_icon,
        Fixed::from_int(20),
        Fixed::from_int(18),
        10
    ));
    assert!(!host.has_pending());

    // Disabled drag region must not initiate window dragging.
    world.insert(titlebar, UserState::Disabled);
    assert_eq!(resolve_drag_region(&world, titlebar), None);
}

#[cfg(feature = "std")]
mod app_integration {
    use super::*;
    use crate::app::{App, StepOutcome};
    use crate::input::event::PointerCursor;
    use crate::input::event::focus::{FocusScope, FocusState};
    use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
    use crate::prelude::*;
    use crate::render::RenderError;
    use crate::render::factory::{DefaultRenderer, SwRendererFactory};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::surface::{
        DisplayInfo, FramebufferAccess, Surface, WindowChrome, WindowChromeInsets,
        WindowChromeInsetsSignal, WindowControl, WindowControlHost, WindowState,
    };
    use crate::types::{Fixed, PhysicalRect};
    use alloc::vec;
    use alloc::vec::Vec;

    struct ChromeTestSurface {
        width: u16,
        height: u16,
        buf: Vec<u8>,
        host: WindowControlHost,
        insets: WindowChromeInsets,
        close_requested: bool,
    }

    impl ChromeTestSurface {
        fn new(width: u16, height: u16, insets: WindowChromeInsets) -> Self {
            Self {
                width,
                height,
                buf: vec![0u8; usize::from(width) * usize::from(height) * 4],
                host: WindowControlHost::new(WindowState {
                    focused: true,
                    chrome: WindowChrome::integrated(),
                    chrome_insets: insets,
                    available: true,
                    ..WindowState::default()
                }),
                insets,
                close_requested: false,
            }
        }
    }

    impl DefaultRenderer for ChromeTestSurface {
        type Factory = SwRendererFactory;
        fn default_renderer(&self) -> Self::Factory {
            SwRendererFactory::platform_default()
        }
    }

    impl Surface for ChromeTestSurface {
        fn display_info(&self) -> DisplayInfo {
            DisplayInfo::new(self.width, self.height, Fixed::ONE, ColorFormat::RGBA8888)
        }

        fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
            Ok(())
        }

        fn poll_event(&mut self) -> Option<InputEvent> {
            if self.host.take_close() {
                self.close_requested = true;
            }
            if core::mem::take(&mut self.close_requested) {
                return Some(InputEvent::Quit);
            }
            None
        }

        fn window_control(&mut self) -> Option<WindowControl> {
            Some(self.host.control())
        }

        fn window_chrome_insets(&self) -> WindowChromeInsets {
            self.insets
        }

        fn service_user_gesture(&mut self) {
            if self.host.take_close() {
                self.close_requested = true;
            }
        }
    }

    impl FramebufferAccess for ChromeTestSurface {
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
    fn chrome_scene(taps: Signal<u32>) -> Entity {
        ui! {
            View (width: 320, height: 200) {
                Row (
                    id: "titlebar",
                    position: Position::Absolute,
                    left: 0,
                    top: 0,
                    width: 320,
                    height: 38
                ) [WindowDragRegion::new()] {
                    Text ("Title")
                }
                TextInput (
                    id: "editor",
                    position: Position::Absolute,
                    left: 16,
                    top: 60,
                    width: 140,
                    height: 32
                )
                Button (
                    id: "action_btn",
                    position: Position::Absolute,
                    left: 180,
                    top: 60,
                    width: 80,
                    height: 32
                ) on Tap {
                    taps.update(|n| *n += 1);
                } {
                    Text ("Hit")
                }
            }
        }
    }

    #[crate::compose]
    fn modal_chrome_scene() -> Entity {
        ui! {
            View (width: 320, height: 200) {
                Row (
                    id: "titlebar",
                    position: Position::Absolute,
                    left: 0,
                    top: 0,
                    width: 320,
                    height: 38
                ) [WindowDragRegion::new()] {
                    Text ("Title")
                }
                View (
                    id: "modal",
                    position: Position::Absolute,
                    left: 20,
                    top: 56,
                    width: 200,
                    height: 100
                ) [FocusScope::modal()] {
                    TextInput (
                        id: "modal_input",
                        width: 160,
                        height: 32
                    )
                }
            }
        }
    }

    fn pointer_click(
        app: &mut App<ChromeTestSurface, SwRendererFactory>,
        x: i32,
        y: i32,
        send_up: bool,
    ) {
        let fx = Fixed::from_int(x);
        let fy = Fixed::from_int(y);
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: fx,
            y: fy,
        });
        if send_up {
            app.send_input(InputEvent::PointerUp {
                kind: PointerKind::Mouse,
                id: 0,
                button: PointerButton::Primary,
                x: fx,
                y: fy,
            });
        }
        app.step();
    }

    #[test]
    fn drag_region_never_sticks_pointer_down_blurs_input_and_updates_chrome_signal() {
        let initial_insets = WindowChromeInsets {
            titlebar_height: Fixed::from_int(38),
            leading: Fixed::from_int(78),
            trailing: Fixed::ZERO,
        };
        let mut app = App::builder(ChromeTestSurface::new(320, 200, initial_insets)).build();
        let taps = Signal::new(0u32);
        let root = app.spawn_root().ignore_safe_area().id();
        app.compose(root, chrome_scene(taps.clone()));
        app.step();

        // Initial chrome insets signal reflects surface geometry.
        let sig = app
            .world
            .resource::<WindowChromeInsetsSignal>()
            .expect("WindowChromeInsetsSignal installed")
            .get();
        assert_eq!(sig, initial_insets);

        // Focus the TextInput.
        pointer_click(&mut app, 40, 72, true);
        let editor = app.find_by_id("editor").expect("editor exists");
        assert_eq!(
            app.world.resource::<FocusState>().and_then(|f| f.focused),
            Some(editor)
        );

        // Click the titlebar drag region WITHOUT sending PointerUp (modal OS drag eats it).
        pointer_click(&mut app, 160, 18, false);
        assert!(app.backend.host.take_drag());

        // PointerCursor.down MUST stay false (never stuck down) and focus MUST blur cleanly.
        assert!(!app.world.resource::<PointerCursor>().unwrap().down);
        assert_eq!(
            app.world.resource::<FocusState>().and_then(|f| f.focused),
            None
        );

        // Subsequent normal Button click works immediately without a stray release cycle.
        pointer_click(&mut app, 210, 72, true);
        assert_eq!(taps.get(), 1);

        // Dynamic insets change (e.g. entering fullscreen) updates WindowChromeInsetsSignal.
        let fs_insets = WindowChromeInsets {
            titlebar_height: Fixed::from_int(38),
            leading: Fixed::ZERO,
            trailing: Fixed::ZERO,
        };
        app.backend.insets = fs_insets;
        app.step();
        let updated = app
            .world
            .resource::<WindowChromeInsetsSignal>()
            .unwrap()
            .get();
        assert_eq!(updated, fs_insets);

        // WindowControl::request_close() exits App::try_step() cleanly with Quit.
        app.world
            .resource::<WindowControl>()
            .expect("WindowControl installed")
            .request_close();
        assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    }

    #[test]
    fn drag_region_preserves_trapped_modal_focus_scope() {
        let mut app =
            App::builder(ChromeTestSurface::new(320, 200, WindowChromeInsets::ZERO)).build();
        let root = app.spawn_root().ignore_safe_area().id();
        app.compose(root, modal_chrome_scene());
        app.step();

        let modal_input = app.find_by_id("modal_input").expect("modal_input exists");
        pointer_click(&mut app, 60, 70, true);
        assert_eq!(
            app.world.resource::<FocusState>().and_then(|f| f.focused),
            Some(modal_input)
        );

        // Dragging the titlebar while a trapped modal FocusScope is open must not drop modal focus.
        pointer_click(&mut app, 160, 18, false);
        assert!(app.backend.host.take_drag());
        assert_eq!(
            app.world.resource::<FocusState>().and_then(|f| f.focused),
            Some(modal_input)
        );
    }
}
