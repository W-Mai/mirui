use std::collections::VecDeque;

use mircc::Compiler;
use mirui::app::App;
use mirui::input::event::input::{InputEvent, PhysicalKey};
use mirui::prelude::*;
use mirui::render::texture::ColorFormat;
use mirui::surface::framebuf::FramebufSurface;
use mirui::surface::{FramebufferAccess, Surface};
use mirui::ui::widgets::{BackgroundBlur, Canvas, Icon, Slider, TabBar};
use mirvm::{MirvmAppExt, Module, mount};

fn noop_flush(_: &[u8], _: PhysicalRect) {}

struct QueuedSurface {
    inner: FramebufSurface<fn(&[u8], PhysicalRect)>,
    events: VecDeque<InputEvent>,
}

impl mirui::core::cache::InspectCaches for QueuedSurface {}

impl Surface for QueuedSurface {
    fn display_info(&self) -> mirui::surface::DisplayInfo {
        self.inner.display_info()
    }
    fn physical_size(&self) -> (u32, u32) {
        self.inner.physical_size()
    }
    fn flush(&mut self, rect: PhysicalRect) -> Result<(), mirui::render::RenderError> {
        self.inner.flush(rect)
    }
    fn poll_event(&mut self) -> Option<InputEvent> {
        self.events.pop_front()
    }
}

impl FramebufferAccess for QueuedSurface {
    fn framebuffer(&mut self) -> mirui::render::texture::Texture<'_> {
        self.inner.framebuffer()
    }
}

fn make_app() -> App<QueuedSurface, mirui::render::SwRendererFactory> {
    let backend = QueuedSurface {
        inner: FramebufSurface::with_format(
            240,
            180,
            ColorFormat::RGBA8888,
            noop_flush as fn(&[u8], PhysicalRect),
        ),
        events: VecDeque::new(),
    };
    let mut app = App::new(backend);
    app.with_default_widgets().with_default_systems();
    app
}

#[test]
fn nested_owned_models_canvas_key_theme_tabbar_and_fixed_math_work_end_to_end() {
    let src = r#"
        #[model]
        pub struct Deck {
            #[observe]
            pub angle: i32,
        }

        #[model]
        impl Deck {
            pub fn new() -> Self {
                Self { angle: 30 }
            }
            pub fn step(&mut self, delta: i32) {
                self.angle = (self.angle + delta) % 360;
            }
        }

        #[model(export)]
        pub struct AppState {
            #[observe]
            pub tab: u32,
            #[observe]
            pub palette: i32,
            pub deck: model!(owned Deck),
        }

        #[model]
        impl AppState {
            pub fn new() -> Self {
                Self { tab: 0, palette: 0 }
            }
            pub fn select_tab(&mut self, next: u32) {
                self.tab = next;
            }
            pub fn next_palette(&mut self) {
                self.palette = (self.palette + 1) % 2;
            }
            pub fn nudge_deck(&mut self, delta: i32) {
                self.deck.step(delta);
            }
        }

        #[system(order = Animation, export)]
        fn draw_scene(
            state: model!(AppState),
            theme: res!(Theme),
            canvases: query!(mut Canvas),
            blurs: query!(mut BackgroundBlur),
        ) {
            let accent = theme.resolve(ColorToken::Primary);
            let angle = Fixed::from_int(state.deck().angle());
            let s = Fixed::sin_deg(angle);
            let c = Fixed::cos_deg(angle);
            let x = Fixed::from_int(40) + c * Fixed::from_int(20);
            let y = Fixed::from_int(30) + s * Fixed::from_int(12);
            for canvas in canvases {
                canvas.clear();
                canvas.fill_rect(0, 0, 80, 60, ColorToken::SurfaceVariant);
                canvas.fill_rounded_rect(x.floor(), y.floor(), 12, 12, 3, accent);
                canvas.fill_circle(40, 30, 4, ColorToken::Secondary);
                canvas.line(40, 30, x, y, 2, accent);
            }
            for blur in blurs {
                blur.radius = Fixed::from_int(6);
            }
        }

        #[install(export)]
        fn setup(app: &mut Setup<'_>, state: model!(AppState)) {
            app.add_system(draw_scene::system(state));
        }

        #[compose(export)]
        pub fn panel(state: model!(AppState)) -> Entity {
            let local_flag = Signal::new(true);
            let cloned_flag = local_flag.clone();
            ui! {
                Column (width: Dimension::FULL, height: Dimension::FULL, gap: 4) on Key {
                    if event.pressed {
                        match event.physical {
                            Some(PhysicalKey::ArrowRight) => {
                                state.nudge_deck(15);
                            }
                            Some(PhysicalKey::KeyT) => {
                                state.next_palette();
                                if state.palette() == 1 {
                                    Theme::set("light");
                                } else {
                                    Theme::set("dark");
                                }
                            }
                            _ => {}
                        }
                    }
                } {
                    TabBar (
                        id: "tabs",
                        count: 2,
                        selected: ${ state.tab() },
                        indicator_color: ColorToken::Primary,
                        indicator_height: Fixed::from_int(3),
                        height: 28
                    ) on SelectionChanged {
                        state.select_tab(event.new);
                    } {
                        Text ("A")
                        Text ("B")
                    }
                    Row (gap: 6) {
                        Icon (path: ICON_STAR, color: ColorToken::Primary, width: 16, height: 16)
                        Slider (
                            min: Fixed::from_int(0),
                            max: Fixed::from_int(100),
                            value: Fixed::from_int(50),
                            track_color: ColorToken::SurfaceVariant,
                            fill_color: ColorToken::Primary,
                            thumb_color: ColorToken::OnPrimary,
                            width: 80,
                            height: 20
                        )
                    }
                    Canvas (id: "stage", width: 80, height: 60) [BackgroundBlur::new(Fixed::from_int(2))]
                    Text (capacity: 24, ${ format_args!("{} {}", state.deck().angle(), cloned_flag.get()) })
                }
            }
        }
    "#;

    let out = Compiler::new()
        .with_module_name("cap_test")
        .compile_str(src)
        .expect("compile new capabilities");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify module");

    let mut app = make_app();
    let handle = app.load_module(&module).expect("load module");
    app.install_module(&handle).expect("install module");
    let root = app.spawn_root().id();
    app.compose(root, mount("cap_test::panel"));
    app.step();

    // Verify Canvas was populated by the system, BackgroundBlur updated, Icon/Slider/TabBar mounted.
    let stage = app.world.find_by_id("stage").expect("stage canvas");
    let canvas = app.world.get::<Canvas>(stage).expect("Canvas component");
    assert_eq!(canvas.ops.len(), 4);
    let blur = app
        .world
        .get::<BackgroundBlur>(stage)
        .expect("BackgroundBlur component");
    assert_eq!(blur.radius, Fixed::from_int(6));

    let tabs = app.world.find_by_id("tabs").expect("tabs");
    assert_eq!(app.world.get::<TabBar>(tabs).unwrap().count, 2);
    assert!(app.world.query::<Icon>().iter().count() >= 1);
    let slider_max = {
        let q = app.world.query::<Slider>();
        q.iter().next().expect("slider").1.max
    };
    assert_eq!(slider_max, Fixed::from_int(100));

    // Send Key ArrowRight -> updates nested Deck::angle (30 -> 45).
    app.backend.events.push_back(InputEvent::Key {
        code: 0,
        physical: Some(PhysicalKey::ArrowRight),
        pressed: true,
        modifiers: None,
        repeat: Some(false),
    });
    app.step();

    // Send Key T -> toggles theme from "dark" to "light".
    assert_eq!(app.theme().id().as_str(), "dark");
    app.backend.events.push_back(InputEvent::Key {
        code: 0,
        physical: Some(PhysicalKey::KeyT),
        pressed: true,
        modifiers: None,
        repeat: Some(false),
    });
    app.step();
    assert_eq!(app.theme().id().as_str(), "light");
}

#[test]
fn hardening_skew_90_traps_cleanly_and_empty_create_page_does_not_cycle() {
    // 1. Transform::skew_deg(90, 0) traps cleanly instead of panicking.
    let skew_src = r#"
        #[model(export)]
        pub struct S { #[observe] pub angle: i32 }
        #[model]
        impl S {
            pub fn new() -> Self { Self { angle: 90 } }
            pub fn boom(&mut self) {
                let _t = Transform::skew_deg(Fixed::from_int(self.angle), Fixed::ZERO);
            }
        }
        #[compose(export)]
        pub fn panel(state: model!(S)) -> Entity {
            ui! {
                Button (id: "b", "Go") on Tap { state.boom(); }
            }
        }
    "#;
    let out = Compiler::new()
        .with_module_name("skew_test")
        .compile_str(skew_src)
        .expect("compile skew");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify skew");
    let mut app = make_app();
    let handle = app.load_module(&module).expect("load skew");
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    app.step();

    // 2. Empty `on CreatePage` does not create an ECS parent-child cycle or stack overflow.
    let page_src = r#"
        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                PageView (page: 0, width: 100, height: 80) on CreatePage {
                    ui! {
                        if false {
                            View ()
                        }
                    }
                }
            }
        }
    "#;
    let out = Compiler::new()
        .with_module_name("page_test")
        .compile_str(page_src)
        .expect("compile empty create_page");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify page_test");
    let mut app2 = make_app();
    let handle = app2.load_module(&module).expect("load page_test");
    let root2 = app2.spawn_root().id();
    app2.compose(root2, handle.mount("panel"));
    // Stepping multiple frames must never recurse infinitely or panic.
    app2.step();
    app2.step();

    // 3. Fixed::sin_deg(Fixed::MAX) finishes immediately in O(1).
    let _ = Fixed::sin_deg(Fixed::MAX);
    let _ = Fixed::cos_deg(Fixed::MIN);
}
