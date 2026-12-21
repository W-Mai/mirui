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

impl mirui::render::DefaultRenderer for QueuedSurface {
    type Factory = mirui::render::SwRendererFactory;
    fn default_renderer(&self) -> Self::Factory {
        mirui::render::SwRendererFactory::platform_default()
    }
}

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
    app.with_default_systems();
    app
}

#[test]
fn nested_owned_models_canvas_key_theme_tabbar_and_fixed_math_work_end_to_end() {
    let src = r#"
        use mirui::ui::icons::ICON_STAR;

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
            pub tab: u8,
            #[observe]
            pub palette: i32,
            pub deck: model!(owned Deck),
        }

        #[model]
        impl AppState {
            pub fn new() -> Self {
                Self {
                    tab: 0,
                    palette: 0,
                    deck: Deck::new().into(),
                }
            }
            pub fn select_tab(&mut self, next: u8) {
                self.tab = next;
            }
            pub fn next_palette(&mut self) {
                self.palette = (self.palette + 1) % 2;
            }
            pub fn nudge_deck(&mut self, delta: i32) {
                self.deck.step(delta);
            }
            pub fn reset_deck(&mut self) {
                self.deck.angle = 0;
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

        #[event]
        fn handle_key(
            key: event!(Key),
            state: model!(AppState),
            commands: commands!(),
        ) {
            if key.pressed {
                match key.physical {
                    Some(PhysicalKey::ArrowRight) => {
                        state.nudge_deck(15);
                    }
                    Some(PhysicalKey::KeyT) => {
                        state.next_palette();
                        if state.palette() == 1 {
                            commands.set_theme("light");
                        } else {
                            commands.set_theme("dark");
                        }
                    }
                    _ => {}
                }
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
                Column (id: "root_col", width: Dimension::FULL, height: Dimension::FULL, gap: 4) {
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
                            value: Fixed::from_int(50),
                            min: Fixed::from_int(0),
                            max: Fixed::from_int(100),
                            track_color: ColorToken::SurfaceVariant,
                            fill_color: ColorToken::Primary,
                            thumb_color: ColorToken::OnPrimary,
                            width: 80,
                            height: 20
                        )
                    }
                    Canvas (id: "stage", width: 80, height: 60) [BackgroundBlur::new(Fixed::from_int(2))]
                    Text (capacity: 24, ${ format_args!("{} {}", state.deck().angle(), cloned_flag.get()) })
                } on Key(handle_key::callback(state))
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
    let (slider_val, slider_max) = {
        let q = app.world.query::<Slider>();
        let s = q.iter().next().expect("slider").1;
        (s.value, s.max)
    };
    assert_eq!(slider_max, Fixed::from_int(100));
    assert_eq!(
        slider_val,
        Fixed::from_int(50),
        "Slider value listed before min/max must not clamp to default 0..=1"
    );

    // Focus root_col so InputFallback Key events route to its `on Key` listener like native ui!.
    let root_col = app.world.find_by_id("root_col").expect("root_col");
    app.world
        .insert_resource(mirui::input::event::focus::FocusState {
            focused: Some(root_col),
        });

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

#[test]
fn set_theme_value_registers_in_the_catalog_under_its_own_id() {
    let src = r#"
        #[model(export)]
        pub struct ThemeProbe {
            #[observe]
            pub request: i32,
            #[observe]
            pub handled: i32,
            #[observe]
            pub saw_forest: bool,
            #[observe]
            pub early_change: bool,
        }
        #[model]
        impl ThemeProbe {
            pub fn new() -> Self {
                Self {
                    request: 0,
                    handled: 0,
                    saw_forest: false,
                    early_change: false,
                }
            }
            pub fn ask(&mut self, request: i32) {
                self.request = request;
            }
            pub fn done(&mut self) {
                self.handled = self.request;
            }
            pub fn saw(&mut self, forest: bool) {
                if forest {
                    self.saw_forest = true;
                }
            }
            pub fn changed_before_commit(&mut self) {
                self.early_change = true;
            }
        }
        #[system(order = Animation, export)]
        fn drive(state: model!(ThemeProbe), theme: res!(Theme), commands: commands!()) {
            let forest = theme.id().as_str() == "forest";
            state.saw(forest);
            if state.request() != state.handled() {
                if state.request() == 1 {
                    commands.set_theme(
                        Theme::dark()
                            .with(ColorToken::Surface, Color::rgb(20, 32, 26))
                            .with_info(ThemeInfo::new("forest", "Forest", "Green palette")),
                    );
                    if theme.id().as_str() == "forest" {
                        state.changed_before_commit();
                    }
                }
                if state.request() == 2 {
                    commands.set_theme("light");
                }
                if state.request() == 3 {
                    commands.set_theme("forest");
                }
                if state.request() == 4 {
                    commands.set_theme(Theme::light().with(ColorToken::Surface, Color::rgb(1, 2, 3)));
                }
                if state.request() == 5 {
                    commands.set_theme("missing");
                }
                state.done();
            }
        }
        #[install(export)]
        fn setup(app: &mut Setup<'_>, state: model!(ThemeProbe)) {
            app.add_system(drive::system(state));
        }
        #[compose(export)]
        pub fn panel(state: model!(ThemeProbe)) -> Entity {
            ui! { View () }
        }
    "#;
    let out = Compiler::new()
        .with_module_name("theme_probe")
        .compile_str(src)
        .expect("compile theme_probe");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify theme_probe");
    let mut app = make_app();
    let default_dark_surface = app.theme().resolve(ColorToken::Surface);
    let handle = app.load_module(&module).expect("load theme_probe");
    app.install_module(&handle).expect("install theme_probe");
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    app.step();

    let slot = app
        .module_model_slot(handle.id(), "ThemeProbe")
        .expect("slot");
    let ask = |app: &mut App<QueuedSurface, mirui::render::SwRendererFactory>, request: i32| {
        app.call_model_method(handle.id(), slot, "ask", &[mirvm::val::Val::i32(request)])
            .expect("ask");
        app.step();
        app.step();
    };
    let forest_surface = Color::rgb(20, 32, 26);

    ask(&mut app, 1);
    assert_eq!(app.theme().resolve(ColorToken::Surface), forest_surface);
    assert_eq!(app.theme().id().as_str(), "forest");
    assert_eq!(app.theme().name(), "Forest");
    assert_eq!(app.theme().description(), "Green palette");
    assert_eq!(
        app.themes()
            .get("forest")
            .map(|t| t.resolve(ColorToken::Surface)),
        Some(forest_surface)
    );
    assert_eq!(
        app.themes()
            .get("dark")
            .map(|t| t.resolve(ColorToken::Surface)),
        Some(default_dark_surface)
    );

    ask(&mut app, 2);
    assert_eq!(app.theme().id().as_str(), "light");
    ask(&mut app, 3);
    assert_eq!(app.theme().id().as_str(), "forest");
    assert_eq!(app.theme().resolve(ColorToken::Surface), forest_surface);

    // Without `with_info` the value keeps the base id and replaces that entry.
    ask(&mut app, 4);
    assert_eq!(app.theme().id().as_str(), "light");
    assert_eq!(
        app.themes()
            .get("light")
            .map(|t| t.resolve(ColorToken::Surface)),
        Some(Color::rgb(1, 2, 3))
    );
    ask(&mut app, 5);
    assert_eq!(
        app.theme().id().as_str(),
        "light",
        "unknown ids are ignored"
    );

    let flag = |name: &str| app.read_model_field(slot, name).unwrap().as_bool();
    assert_eq!(flag("saw_forest"), Ok(true));
    assert_eq!(flag("early_change"), Ok(false), "set_theme is deferred");
}

#[test]
fn fixed_math_extremes_and_canvas_op_cap_do_not_panic() {
    let src = r#"
        #[model(export)]
        pub struct MathState {
            #[observe]
            pub ok: bool,
        }
        #[model]
        impl MathState {
            pub fn new() -> Self { Self { ok: false } }
            pub fn run_extremes(&mut self) {
                let min_f = Fixed::from_bits(-2147483648);
                let near_min_f = Fixed::from_bits(-2147483647);
                let max_f = Fixed::from_bits(2147483647);
                let _a = near_min_f.abs();
                let _f = min_f.floor();
                let _s = max_f.sqrt();
                self.ok = true;
            }
        }
        #[system(order = Animation, export)]
        fn overflow_canvas(canvases: query!(mut Canvas)) {
            for canvas in canvases {
                let mut i = 0;
                while i < 150 {
                    canvas.fill_rect(0, 0, 2, 2, ColorToken::Primary);
                    i = i + 1;
                }
            }
        }
        #[install(export)]
        fn setup(app: &mut Setup<'_>) {
            app.add_system(overflow_canvas::system());
        }
        #[compose(export)]
        pub fn panel(state: model!(MathState)) -> Entity {
            ui! { Canvas (id: "c", width: 40, height: 40) }
        }
    "#;
    let out = Compiler::new()
        .with_module_name("math_cap")
        .compile_str(src)
        .expect("compile math_cap");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify math_cap");
    let mut app = make_app();
    let handle = app.load_module(&module).expect("load math_cap");
    app.install_module(&handle).expect("install math_cap");
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    // Step 15 frames without calling `canvas.clear()` (15 * 150 = 2250 > 2048 cap).
    for _ in 0..15 {
        app.step();
    }

    let slot = app
        .module_model_slot(handle.id(), "MathState")
        .expect("slot");
    app.call_model_method(handle.id(), slot, "run_extremes", &[])
        .expect("extremes must not panic");
    assert_eq!(
        app.read_model_field(slot, "ok").unwrap().as_bool(),
        Ok(true)
    );
    let c = app.world.find_by_id("c").expect("canvas entity");
    assert_eq!(
        app.world.get::<Canvas>(c).unwrap().ops.len(),
        2250,
        "typed Canvas calls native fill_rect directly across all 15 frames"
    );
}

/// Typed code calls the native `Fixed` methods: inputs that overflow (which
/// panic natively in debug builds) always trap with `TrapCode::Overflow` in
/// both debug and release builds, and in-range extremes return the native
/// value.
#[test]
fn typed_fixed_extremes_trap_where_native_panics() {
    type Case = (&'static str, fn(Fixed) -> Fixed, i32, bool);
    let cases: [Case; 6] = [
        ("abs", Fixed::abs, i32::MIN, true),
        ("abs", Fixed::abs, i32::MIN + 1, false),
        ("ceil", Fixed::ceil, i32::MAX, true),
        ("round", Fixed::round, i32::MAX, true),
        ("floor", Fixed::floor, i32::MIN, false),
        ("sqrt", Fixed::sqrt, i32::MAX, false),
    ];
    for (name, native, bits, overflows) in cases {
        let src = format!(
            r#"
            #[model(export)]
            pub struct MathState {{
                #[observe]
                pub bits: i32,
            }}
            #[model]
            impl MathState {{
                pub fn new() -> Self {{ Self {{ bits: 0 }} }}
                pub fn run(&mut self) {{
                    self.bits = Fixed::from_bits({bits}).{name}().to_bits();
                }}
            }}
            #[compose(export)]
            pub fn panel(state: model!(MathState)) -> Entity {{
                ui! {{ View () }}
            }}
            "#
        );
        let out = Compiler::new().compile_str(&src).expect(name);
        let module = Module::from_mrvm(out.mrvm_bytes).expect("verify");
        let mut app = make_app();
        let handle = app.load_module(&module).expect("load");
        let root = app.spawn_root().id();
        app.compose(root, handle.mount("panel"));
        app.step();
        let slot = app
            .module_model_slot(handle.id(), "MathState")
            .expect("slot");
        let result = app.call_model_method(handle.id(), slot, "run", &[]);
        if overflows {
            match result {
                Err(mirvm::VmError::Trap(info)) => {
                    assert_eq!(
                        info.code,
                        mirvm::TrapCode::Native(mirvm::native::Trap::Overflow),
                        "{name}({bits})"
                    );
                }
                other => panic!("{name}({bits}) expected Native(Overflow) trap, got {other:?}"),
            }
            if cfg!(debug_assertions) {
                assert!(
                    std::panic::catch_unwind(|| native(Fixed::from_bits(bits))).is_err(),
                    "{name}({bits}) should panic natively in debug builds"
                );
            }
        } else {
            result.unwrap_or_else(|e| panic!("{name}({bits}) unexpected trap: {e:?}"));
            let vm_bits = app
                .read_model_field(slot, "bits")
                .unwrap()
                .as_i32()
                .unwrap();
            assert_eq!(
                vm_bits,
                native(Fixed::from_bits(bits)).to_bits(),
                "{name}({bits})"
            );
        }
    }
}

#[test]
fn owned_model_rejects_duplicates_and_cycles() {
    let dup_src = r#"
        #[model]
        pub struct Child { #[observe] pub v: i32 }
        #[model]
        impl Child { pub fn new() -> Self { Self { v: 1 } } }
        #[model(export)]
        pub struct Parent {
            pub a: model!(owned Child),
            pub b: model!(owned Child),
        }
        #[compose(export)]
        pub fn panel(_state: model!(Parent)) -> Entity { ui! { View () } }
    "#;
    assert!(
        Compiler::new().compile_str(dup_src).is_err(),
        "duplicate owned child model type must be rejected"
    );

    let cycle_src = r#"
        #[model(export)]
        pub struct A { pub b: model!(owned B) }
        #[model]
        pub struct B { pub a: model!(owned A) }
        #[compose(export)]
        pub fn panel(_state: model!(A)) -> Entity { ui! { View () } }
    "#;
    assert!(
        Compiler::new().compile_str(cycle_src).is_err(),
        "cyclic owned model graph must be rejected"
    );
}

#[test]
fn hot_reload_rollback_restores_surviving_local_components() {
    let v1 = r#"
        #[component]
        struct Counter {
            val: i32,
        }
        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column () {
                    View () [Counter { val: 7 }]
                }
            }
        }
    "#;
    // v2 drops `Counter` and fails during remount via division by zero so reload rolls back.
    let v2 = r#"
        #[component]
        struct Other {
            flag: bool,
        }
        fn explode(x: i32) -> i32 {
            10 / x
        }
        #[compose(export)]
        pub fn panel() -> Entity {
            let _boom = explode(0);
            ui! { View (id: "child") [Other { flag: true }] }
        }
    "#;
    let out1 = Compiler::new()
        .with_module_name("rb_comp")
        .compile_str(v1)
        .expect("compile v1");
    let mod1 = Module::from_mrvm(out1.mrvm_bytes).expect("verify v1");
    let out2 = Compiler::new()
        .with_module_name("rb_comp")
        .compile_str(v2)
        .expect("compile v2");
    let mod2 = Module::from_mrvm(out2.mrvm_bytes).expect("verify v2");

    let mut app = make_app();
    let handle = app.load_module(&mod1).expect("load v1");
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    app.step();

    // Reparent the inner View directly under host `root` so it survives Step 6 mount despawn
    // while keeping its module component's row and its place among the type's entities.
    let mount_col = app.world.get::<mirui::ui::Children>(root).unwrap().0[0];
    let survivor = app.world.get::<mirui::ui::Children>(mount_col).unwrap().0[0];
    app.world
        .get_mut::<mirui::ui::Children>(mount_col)
        .unwrap()
        .0
        .retain(|&e| e != survivor);
    app.world
        .get_mut::<mirui::ui::Children>(root)
        .unwrap()
        .0
        .push(survivor);
    app.world.get_mut::<mirui::ui::Parent>(survivor).unwrap().0 = root;

    let original_type_id = mirvm::runtime::local_components_of(&app.world, survivor, handle.id())
        .next()
        .expect("survivor local comp")
        .type_id;

    // Reloading v2 fails during remount and must roll back `survivor`'s local component & index!
    assert!(app.reload_module(&handle, &mod2).is_err());
    let restored =
        mirvm::runtime::local_components_of(&app.world, survivor, handle.id()).collect::<Vec<_>>();
    assert_eq!(
        restored.len(),
        1,
        "surviving local component must be restored on rollback"
    );
    assert_eq!(restored[0].type_id, original_type_id);
    assert_eq!(
        restored[0].fields.as_slice()[0].as_i32(),
        Ok(7),
        "restored field value must match pre-reload snapshot"
    );
    let indexed =
        mirvm::runtime::local_component_entities(&app.world, handle.id(), original_type_id);
    assert!(
        indexed.contains(&survivor),
        "the type's entities must include the surviving entity after rollback"
    );
}
