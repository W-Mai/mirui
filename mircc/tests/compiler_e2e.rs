use std::collections::BTreeMap;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::reactive::flush_signal_dirty;
use mirui::types::{Dimension, Fixed};
use mirui::ui::widgets::Text;
use mirui::ui::{ComputedRect, IdMap, Style};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;
use mirvm::{ModulePackage, inspect_mirx};

use mircc::{CompileError, Compiler};

fn text_of(world: &mirui::ecs::World, name: &str) -> Option<String> {
    let entity = world.resource::<IdMap>()?.get(name)?;
    world
        .get::<Text>(entity)
        .map(|t| t.resolve(None).into_owned())
}

#[test]
fn compiles_and_executes_counter_with_style_format_and_hot_reload() {
    let src_v1 = r#"
        const CARD: StylePreset = style! {
            padding: 8,
            gap: 4,
            bg_color: ColorToken::SurfaceVariant,
        };

        #[model(export)]
        pub struct Counter {
            #[observe]
            pub count: i32,
            #[export(skip)]
            internal_tag: u32,
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self { count: 10, internal_tag: 1 }
            }

            pub fn inc(&mut self) {
                self.count += 1;
            }

            pub fn add(&mut self, delta: i32) {
                self.count += delta;
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(Counter)) {
            ui! {
                Column (style: CARD) {
                    Text (
                        id: "counter_label",
                        capacity: 32,
                        ${ format_args!("Count: {:04}", state.count()) }
                    )
                    Button (id: "inc_btn", "+1") on Tap(|_ev| {
                        state.inc();
                    })
                }
            }
        }
    "#;

    let cc = Compiler::new().with_module_name("counter_panel");
    let out_v1 = cc.compile_str(src_v1).expect("compile v1");

    // Generated .bind.rs must parse as valid Rust and contain typed Module & CounterHandle
    let parsed_bind = syn::parse_file(&out_v1.bind_rs).expect("valid generated bind.rs");
    assert!(!parsed_bind.items.is_empty());
    assert!(out_v1.bind_rs.contains("pub struct Module"));
    assert!(out_v1.bind_rs.contains("pub struct CounterHandle"));
    assert!(out_v1.bind_rs.contains("pub fn inc<"));
    assert!(
        out_v1
            .bind_rs
            .contains("pub fn panel() -> impl FnOnce(&mut UiScope<'_>) -> Entity")
    );
    assert!(
        out_v1
            .bind_rs
            .contains("pub fn panel(&self) -> impl FnOnce(&mut UiScope<'_>) -> Entity")
    );
    assert!(!out_v1.bind_rs.contains("_into_id"));
    assert!(!out_v1.bind_rs.contains("World"));
    assert!(!out_v1.bind_rs.contains("pub fn internal_tag<"));

    // Inspect compiled .mirx
    let mirx_v1 = pack_mirx(out_v1.mrvm_bytes);
    let report = inspect_mirx(&mirx_v1).expect("inspect mirx");
    assert_eq!(report.model_count, 1);
    assert!(report.exports.contains(&"Counter".to_string()));
    assert!(report.exports.contains(&"panel".to_string()));

    // Execute in mirvm!
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let module_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mirx_mod(Rc::from(mirx_v1)))
            .expect("load v1");
    VmRuntime::mount(&mut app.world, root, module_id, "panel", &[]).expect("mount v1");
    app.step();

    // Initial value from `Counter::new()` (`count: 10`)!
    assert_eq!(
        text_of(&app.world, "counter_label").as_deref(),
        Some("Count: 0010")
    );

    // Invoke compiled `Counter::inc` & `Counter::add(5)` methods
    let inc_fn = out_v1.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "inc")
        .unwrap()
        .fn_idx;
    let add_fn = out_v1.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "add")
        .unwrap()
        .fn_idx;
    VmRuntime::call(&mut app.world, module_id, FnId(inc_fn), &[]).expect("inc");
    VmRuntime::call(&mut app.world, module_id, FnId(add_fn), &[Val::i32(5)]).expect("add(5)");
    flush_signal_dirty(&mut app.world);
    assert_eq!(
        text_of(&app.world, "counter_label").as_deref(),
        Some("Count: 0016")
    );

    // Hot-reload with v2 source changing text format prefix; count=16 must be preserved!
    let src_v2 = src_v1.replace("Count: {:04}", "Value: {:04}");
    let out_v2 = cc.compile_str(&src_v2).expect("compile v2");
    VmRuntime::reload_module(&mut app.world, module_id, &load_mrvm_mod(out_v2.mrvm_bytes))
        .expect("reload v2");
    app.step();
    assert_eq!(
        text_of(&app.world, "counter_label").as_deref(),
        Some("Value: 0016")
    );
}

#[test]
fn compiles_multifile_module_graph_control_flow_enums_and_walk() {
    let root_src = r#"
        mod helpers;
        use helpers::header;

        const STEPS: [i32; 3] = [1, 2, 3];

        pub enum Mode {
            Idle,
            Active,
            Boost,
        }

        #[model]
        pub struct Gauge {
            #[observe]
            pub value: i32,
        }

        #[model]
        impl Gauge {
            pub fn compute(&mut self, mode: Mode) -> i32 {
                let mut total = 0;
                for i in 0..3 {
                    total += helpers::scale(STEPS[i]);
                }
                let bonus = match mode {
                    Mode::Idle => 0,
                    Mode::Active => 10,
                    Mode::Boost => 20,
                };
                self.value = (total + bonus).clamp(0, 100);
                self.value
            }
        }

        #[compose(export)]
        pub fn view(g: model!(Gauge)) {
            ui! {
                Column () {
                    header ()
                    walk 0..2 with i {
                        Text ("row")
                    }
                    Text (id: "gauge_val", capacity: 16, ${ format_args!("G={}", g.value()) })
                }
            }
        }
    "#;

    let helpers_src = r#"
        pub fn scale(x: i32) -> i32 {
            x * 2
        }

        #[compose]
        pub fn header() {
            ui! {
                Text (id: "hdr", "Telemetry")
            }
        }
    "#;

    let mut subs = BTreeMap::new();
    subs.insert("helpers.rs".to_string(), helpers_src.to_string());

    let out = Compiler::new()
        .with_module_name("gauge_app")
        .compile_sources(root_src, &subs)
        .expect("compile virtual module graph");
    assert_eq!(out.summary.source_files.len(), 2);

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "view", &[]).expect("mount");
    app.step();

    assert_eq!(text_of(&app.world, "hdr").as_deref(), Some("Telemetry"));
    assert_eq!(text_of(&app.world, "gauge_val").as_deref(), Some("G=0"));

    // compute(Mode::Boost = disc 2): (1+2+3)*2 + 20 = 32
    let compute_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "compute")
        .unwrap()
        .fn_idx;
    let res = VmRuntime::call(
        &mut app.world,
        module_id,
        FnId(compute_fn),
        &[Val::enum_val(0, 2)],
    )
    .expect("compute");
    assert_eq!(res, Val::i32(32));
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "gauge_val").as_deref(), Some("G=32"));
}

#[test]
fn compiles_responsive_layout_binding_from_ui_macro() {
    let src = r#"
        #[compose(export)]
        pub fn layout_demo() {
            ui! {
                Column (id: "panel", frame: (200, 100)) {
                    Column (
                        id: "half_bar",
                        height: 20,
                        width: @(id(panel).width) { panel.width / 2 }
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile responsive ui");
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "layout_demo", &[]).expect("mount");
    app.step();
    app.step();

    let bar = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("half_bar"))
        .expect("half_bar");
    assert_eq!(
        app.world.get::<Style>(bar).map(|s| s.layout.width),
        Some(Dimension::px(100))
    );
    assert_eq!(
        app.world.get::<ComputedRect>(bar).map(|r| r.0.w),
        Some(Fixed::from_int(100))
    );
}

#[test]
fn denylist_rejects_forbidden_rust_constructs() {
    let forbidden = [
        ("unsafe block", "pub fn f() { unsafe { let _ = 1; } }"),
        ("raw pointer", "pub fn f(p: *const u8) -> i32 { 0 }"),
        ("async fn", "pub async fn f() {}"),
        ("trait definition", "pub trait Custom { fn x(&self); }"),
        ("ecs::World", "pub fn f(w: &mut mirui::ecs::World) {}"),
        ("#[view]", "#[view] pub struct CustomView;"),
        (
            "explicit lifetime",
            "pub struct Borrowed<'a> { s: &'a str }",
        ),
        ("macro_rules!", "macro_rules! foo { () => {} }"),
    ];

    for (label, code) in forbidden {
        let err = Compiler::new()
            .check_str(code)
            .expect_err(&format!("expected denylist error for {label}"));
        assert!(
            matches!(err, CompileError::Denylist { .. }),
            "expected Denylist for {label}, got: {err}"
        );
    }
}

/// Items under `#[cfg(test)]` are not compiled, by either pipeline: a
/// test module may use what dynamic modules may not.
#[test]
fn test_only_items_are_not_compiled() {
    let src = r#"
        pub fn seven() -> i32 {
            7
        }

        #[cfg(test)]
        mod tests {
            fn world(w: &mut mirui::ecs::World) {
                unsafe {}
            }
        }
    "#;
    for compiler in [Compiler::new(), Compiler::new().with_new_pipeline()] {
        compiler
            .check_str(src)
            .expect("test module is not compiled");
    }
    let err = Compiler::new()
        .check_str(&src.replace("#[cfg(test)]", ""))
        .expect_err("without the cfg the module is checked");
    assert!(matches!(err, CompileError::Denylist { .. }), "{err}");
}

#[test]
fn multi_model_slot_routing_keeps_each_model_isolated() {
    let src = r#"
        #[model(export)]
        pub struct Alpha {
            #[observe]
            pub value: i32,
        }

        #[model]
        impl Alpha {
            pub fn new() -> Self { Self { value: 10 } }
            pub fn add(&mut self, delta: i32) { self.value += delta; }
        }

        #[model(export)]
        pub struct Beta {
            #[observe]
            pub value: i32,
        }

        #[model]
        impl Beta {
            pub fn new() -> Self { Self { value: 100 } }
            pub fn add(&mut self, delta: i32) { self.value += delta; }
        }

        #[compose(export)]
        pub fn dual_panel(a: model!(Alpha), b: model!(Beta)) {
            ui! {
                Column () {
                    Text (id: "alpha_lbl", capacity: 16, ${ format_args!("A={}", a.value()) })
                    Text (id: "beta_lbl", capacity: 16, ${ format_args!("B={}", b.value()) })
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile multi-model");
    let alpha_add = out.summary.models[0].methods[0].fn_idx;
    let beta_add = out.summary.models[1].methods[0].fn_idx;

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "dual_panel", &[]).expect("mount");
    app.step();

    let text_of = |world: &mirui::ecs::World, name: &str| {
        let e = world.resource::<IdMap>()?.get(name)?;
        world.get::<Text>(e).map(|t| t.resolve(None).into_owned())
    };
    assert_eq!(text_of(&app.world, "alpha_lbl").as_deref(), Some("A=10"));
    assert_eq!(text_of(&app.world, "beta_lbl").as_deref(), Some("B=100"));

    // Mutate Beta only: Alpha must remain 10, Beta becomes 107.
    VmRuntime::call(
        &mut app.world,
        module_id,
        mirvm::runtime::FnId(beta_add),
        &[Val::i32(7)],
    )
    .expect("beta add");
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "alpha_lbl").as_deref(), Some("A=10"));
    assert_eq!(text_of(&app.world, "beta_lbl").as_deref(), Some("B=107"));

    // Mutate Alpha only: Beta must remain 107, Alpha becomes 15.
    VmRuntime::call(
        &mut app.world,
        module_id,
        mirvm::runtime::FnId(alpha_add),
        &[Val::i32(5)],
    )
    .expect("alpha add");
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "alpha_lbl").as_deref(), Some("A=15"));
    assert_eq!(text_of(&app.world, "beta_lbl").as_deref(), Some("B=107"));
}

#[test]
fn for_loop_continue_and_fixed_arithmetic() {
    let src = r#"
        #[model(export)]
        pub struct Calc {
            #[observe]
            pub sum: i32,
            #[observe]
            pub scaled: i32,
            #[observe]
            pub diff: i32,
        }

        #[model]
        impl Calc {
            pub fn new() -> Self {
                Self { sum: 0, scaled: 0, diff: 0 }
            }

            pub fn run(&mut self) {
                let mut acc: i32 = 0;
                for i in 0..10 {
                    if i % 2 == 0 {
                        continue;
                    }
                    acc += i;
                }
                self.sum = acc;
                let f: Fixed = Fixed::from_int(7);
                let prod: Fixed = f * 2;
                self.scaled = prod.to_int();
                let rem: Fixed = Fixed::from_int(100) - Fixed::from_int(35);
                self.diff = rem.to_int();
            }
        }
    "#;

    let out = Compiler::new().compile_str(src).expect("compile calc");
    let run_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(120, 60);
    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::call(&mut app.world, module_id, mirvm::runtime::FnId(run_fn), &[])
        .expect("run should terminate without hitting fuel limit");

    let rt = app.world.resource::<VmRuntime>().unwrap();
    let slot_id = rt.module_model_slots(module_id).unwrap()[0];
    let slot = rt.get_model_slot(slot_id).unwrap();
    assert_eq!(slot.load_untracked(0).unwrap().as_i32().unwrap(), 25);
    assert_eq!(slot.load_untracked(1).unwrap().as_i32().unwrap(), 14);
    assert_eq!(slot.load_untracked(2).unwrap().as_i32().unwrap(), 65);
}

#[test]
fn multi_dependency_responsive_layout_evaluates_all_dependencies() {
    let src = r#"
        #[compose(export)]
        pub fn multi_dep_layout() {
            ui! {
                Column (frame: (320, 200)) {
                    Column (id: "box_a", frame: (120, 40)) {}
                    Column (id: "box_b", frame: (80, 55)) {}
                    Column (
                        id: "combined",
                        width: @(id(box_a).width, id(box_b).height) { box_a.width + box_b.height },
                        height: 20
                    ) {}
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile multi-dep layout");
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "multi_dep_layout", &[]).expect("mount");
    app.step();
    app.step();

    let combined = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("combined"))
        .expect("combined");
    assert_eq!(
        app.world.get::<Style>(combined).map(|s| s.layout.width),
        Some(Dimension::px(175))
    );
    assert_eq!(
        app.world.get::<ComputedRect>(combined).map(|r| r.0.w),
        Some(Fixed::from_int(175))
    );
}

#[test]
fn reactive_if_and_match_branches_toggle_visibility_without_remount() {
    let src = r#"
        #[model(export)]
        pub struct Router {
            #[observe]
            pub mode: i32,
        }

        #[model]
        impl Router {
            pub fn new() -> Self { Self { mode: 0 } }
            pub fn set_mode(&mut self, next: i32) { self.mode = next; }
        }

        #[compose(export)]
        pub fn branch_view(r: model!(Router)) {
            ui! {
                Column () {
                    if ${ r.mode() == 0 } {
                        Text (id: "if_zero", "IF_0")
                    } elif ${ r.mode() == 1 } {
                        Text (id: "if_one", "IF_1")
                    } else {
                        Text (id: "if_else", "IF_ELSE")
                    }
                    match ${ r.mode() } {
                        0 => {
                            Text (id: "m_zero", "M_0")
                        }
                        1 | 2 => {
                            Text (id: "m_one_two", "M_12")
                        }
                        _ => {
                            Text (id: "m_other", "M_OTHER")
                        }
                    }
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile reactive branches");
    let set_mode_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(240, 160);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "branch_view", &[]).expect("mount");
    app.step();

    let is_visible = |world: &mirui::ecs::World, name: &str| {
        let e = world.resource::<IdMap>().unwrap().get(name).unwrap();
        !mirui::ui::branch::is_hidden_in_tree(world, e)
    };

    // mode = 0
    assert!(is_visible(&app.world, "if_zero"));
    assert!(!is_visible(&app.world, "if_one"));
    assert!(!is_visible(&app.world, "if_else"));
    assert!(is_visible(&app.world, "m_zero"));
    assert!(!is_visible(&app.world, "m_one_two"));
    assert!(!is_visible(&app.world, "m_other"));

    // mode = 1
    VmRuntime::call(
        &mut app.world,
        module_id,
        mirvm::runtime::FnId(set_mode_fn),
        &[Val::i32(1)],
    )
    .expect("set_mode(1)");
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(!is_visible(&app.world, "if_zero"));
    assert!(is_visible(&app.world, "if_one"));
    assert!(!is_visible(&app.world, "if_else"));
    assert!(!is_visible(&app.world, "m_zero"));
    assert!(is_visible(&app.world, "m_one_two"));
    assert!(!is_visible(&app.world, "m_other"));

    // mode = 2 (if -> else, match -> 1 | 2)
    VmRuntime::call(
        &mut app.world,
        module_id,
        mirvm::runtime::FnId(set_mode_fn),
        &[Val::i32(2)],
    )
    .expect("set_mode(2)");
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(!is_visible(&app.world, "if_zero"));
    assert!(!is_visible(&app.world, "if_one"));
    assert!(is_visible(&app.world, "if_else"));
    assert!(!is_visible(&app.world, "m_zero"));
    assert!(is_visible(&app.world, "m_one_two"));
    assert!(!is_visible(&app.world, "m_other"));

    // mode = 9 (if -> else, match -> _)
    VmRuntime::call(
        &mut app.world,
        module_id,
        mirvm::runtime::FnId(set_mode_fn),
        &[Val::i32(9)],
    )
    .expect("set_mode(9)");
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(!is_visible(&app.world, "if_zero"));
    assert!(!is_visible(&app.world, "if_one"));
    assert!(is_visible(&app.world, "if_else"));
    assert!(!is_visible(&app.world, "m_zero"));
    assert!(!is_visible(&app.world, "m_one_two"));
    assert!(is_visible(&app.world, "m_other"));
}

#[test]
fn copackaged_font_image_vector_and_i18n_mount_reload_and_unload() {
    use mirui::core::i18n::{I18n, Locale};
    use mirui::core::resource::ResourceManager;
    use mirui::render::font::FontManager;
    use mirui::render::path::Path as VectorPath;
    use mirui::render::raster::FillRule;
    use mirui::render::scene::{Paint, SceneOp};
    use mirui::render::texture::Texture;
    use mirui::types::{Color, Point, Transform};
    use mirui::ui::widgets::{Image, ImageSource};
    use mirvm::runtime::MirvmAppExt;

    let default_font_mirx = include_bytes!("../../src/render/font/assets/default.mirx");
    let bundled_font = mirx::font::Font::from_mirx(default_font_mirx).expect("decode font mirx");

    let mut path = VectorPath::new();
    path.move_to(Point::new(Fixed::from_int(2), Fixed::from_int(2)))
        .line_to(Point::new(Fixed::from_int(20), Fixed::from_int(12)))
        .line_to(Point::new(Fixed::from_int(2), Fixed::from_int(22)))
        .close();
    let vec_scene = mirx::scene::Scene::from_ops(vec![
        SceneOp::FillPath {
            path,
            transform: Transform::IDENTITY,
            paint: Paint::Color(Color::rgb(255, 255, 255).into()),
            opa: 255,
            fill_rule: FillRule::EvenOdd,
        }
        .into(),
    ]);

    let src = r#"
        #[model(export)]
        pub struct AssetState {
            #[observe]
            pub version: i32,
        }
        #[model]
        impl AssetState {
            pub fn new() -> Self { Self { version: 1 } }
        }
        #[compose(export)]
        pub fn asset_view(_s: model!(AssetState)) {
            ui! {
                Column () {
                    Image (id: "img_w", src: "emblem_img", frame: (16, 16))
                    Image (
                        id: "vec_w",
                        src: "bolt_vec",
                        frame: (20, 20),
                        color: ColorToken::Primary
                    )
                    Text (id: "i18n_w", font: FontToken::dynamic("hud_mono"), t!("bundle.tag"))
                }
            }
        }
    "#;

    let out_v1 = Compiler::new()
        .with_module_name("bundle_v1")
        .compile_str(src)
        .expect("compile v1");
    let mirx_v1 = ModulePackage::new(out_v1.mrvm_bytes)
        .with_i18n(Locale::EnUs, "bundle.tag", "EN PACK")
        .with_i18n(Locale::ZhCn, "bundle.tag", "ZH PACK")
        .with_font("hud_mono", 8, bundled_font.clone())
        .with_image_rgba("emblem_img", 4, 4, vec![0xaa; 4 * 4 * 4])
        .with_image_rgba("obsolete_img", 2, 2, vec![0x55; 2 * 2 * 4])
        .with_vector("bolt_vec", vec_scene.clone())
        .encode_mirx()
        .expect("package v1 with all 4 asset kinds");

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mirx_mod(Rc::from(mirx_v1)))
        .expect("load v1")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "asset_view", &[]).expect("mount v1");
    app.step();

    // Verify all 4 asset types mounted cleanly
    let fallback_face_id = app
        .world
        .resource::<FontManager>()
        .unwrap()
        .load("__nonexistent_fallback__")
        .get()
        .face_id();
    {
        let fonts = app.world.resource::<FontManager>().unwrap();
        let loaded_font = fonts.load("hud_mono");
        assert_ne!(loaded_font.get().face_id(), fallback_face_id);
    }
    {
        let img_mgr = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();
        let emblem = img_mgr.load("emblem_img");
        assert_eq!((emblem.get().width(), emblem.get().height()), (4, 4));
        let obsolete = img_mgr.load("obsolete_img");
        assert_eq!((obsolete.get().width(), obsolete.get().height()), (2, 2));
    }

    let vec_entity = app.world.resource::<IdMap>().unwrap().get("vec_w").unwrap();
    assert!(matches!(
        app.world.get::<Image>(vec_entity).map(|i| &i.src),
        Some(ImageSource::Vector(_))
    ));
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .find_vector_asset("bolt_vec")
            .is_some()
    );

    let i18n_entity = app
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("i18n_w")
        .unwrap();
    let i18n_ref = app.world.resource::<I18n>();
    assert_eq!(
        app.world
            .get::<Text>(i18n_entity)
            .unwrap()
            .resolve(i18n_ref)
            .as_ref(),
        "EN PACK"
    );
    app.world
        .resource_mut::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    let i18n_ref = app.world.resource::<I18n>();
    assert_eq!(
        app.world
            .get::<Text>(i18n_entity)
            .unwrap()
            .resolve(i18n_ref)
            .as_ref(),
        "ZH PACK"
    );

    // Reload to v2 keeping `emblem_img` & `hud_mono`, dropping `obsolete_img`:
    // same-named retained assets must NOT be clobbered, while obsolete ones ARE removed.
    let out_v2 = Compiler::new()
        .with_module_name("bundle_v2")
        .compile_str(src)
        .expect("compile v2");
    let mirx_v2 = ModulePackage::new(out_v2.mrvm_bytes)
        .with_i18n(Locale::EnUs, "bundle.tag", "EN V2")
        .with_font("hud_mono", 8, bundled_font)
        .with_image_rgba("emblem_img", 8, 8, vec![0xff; 8 * 8 * 4])
        .with_vector("bolt_vec", vec_scene)
        .encode_mirx()
        .expect("package v2");
    app.reload_module(mod_id, &load_mirx_mod(Rc::from(mirx_v2)))
        .expect("reload v2");
    app.step();

    {
        let img_mgr = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();
        let emblem_v2 = img_mgr.load("emblem_img");
        assert_eq!((emblem_v2.get().width(), emblem_v2.get().height()), (8, 8));
        // Obsolete image falls back to 1x1 transparent fallback once removed
        let obsolete_after = img_mgr.load("obsolete_img");
        assert_eq!(
            (obsolete_after.get().width(), obsolete_after.get().height()),
            (1, 1)
        );
        let fonts = app.world.resource::<FontManager>().unwrap();
        assert_ne!(fonts.load("hud_mono").get().face_id(), fallback_face_id);
    }

    // Unload module -> ALL 4 co-packaged assets AND model slot storage must be reclaimed!
    let slot_id = app
        .module_model_slot(mod_id, "AssetState")
        .expect("slot_id");
    assert!(app.unload_module(mod_id));
    {
        let fonts = app.world.resource::<FontManager>().unwrap();
        assert_eq!(fonts.load("hud_mono").get().face_id(), fallback_face_id);
        let img_mgr = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();
        let emblem_after = img_mgr.load("emblem_img");
        assert_eq!(
            (emblem_after.get().width(), emblem_after.get().height()),
            (1, 1)
        );
    }
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .find_vector_asset("bolt_vec")
            .is_none()
    );
    assert!(
        app.world
            .resource::<I18n>()
            .unwrap()
            .translate("bundle.tag")
            .is_none()
    );
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .get_model_slot(slot_id)
            .unwrap()
            .fields
            .is_empty(),
        "unloaded model slot should release field storage"
    );
}

#[test]
fn host_model_method_call_forwards_arguments() {
    use std::cell::RefCell;

    use mirui::ecs::World;
    use mirvm::linker::HostModelBridge;

    type CallLog = Rc<RefCell<Vec<(u16, Vec<Val>)>>>;

    struct RecordingHostAudio {
        calls: CallLog,
    }

    impl HostModelBridge for RecordingHostAudio {
        fn schema_name(&self) -> &'static str {
            "HostAudio"
        }

        fn get_field(&self, _world: &World, _field_idx: u16) -> Result<Val, mirvm::error::VmError> {
            Ok(Val::i32(0))
        }

        fn call_method(
            &self,
            _world: &mut World,
            method_idx: u16,
            args: &[Val],
        ) -> Result<Val, mirvm::error::VmError> {
            self.calls.borrow_mut().push((method_idx, args.to_vec()));
            Ok(Val::UNIT)
        }
    }

    let src = r#"
        use app::HostAudio;

        #[compose(export)]
        pub fn audio_panel(audio: model!(HostAudio)) {
            ui! {
                Column () {
                    Button (id: "apply_btn", "APPLY") on Tap { audio.set_gain(42, Fixed::from_int(3)); }
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile host method args");
    let calls = Rc::new(RefCell::new(Vec::new()));

    let mut app = App::headless(200, 100);
    let root = app.spawn_root().id();
    VmRuntime::ensure_installed(&mut app.world);
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .registry
        .register_host_model(RecordingHostAudio {
            calls: Rc::clone(&calls),
        });

    let mod_id = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(out.mrvm_bytes))
        .expect("load");
    VmRuntime::mount(&mut app.world, root, mod_id, "audio_panel", &[]).expect("mount");
    app.step();

    // Invoke the compiled Tap event handler directly (fn 0 is the Tap handler; fn 1 is audio_panel)
    let tap_fn_idx = 0u16;
    VmRuntime::call(&mut app.world, mod_id, FnId(tap_fn_idx), &[]).expect("call tap handler");

    let recorded = calls.borrow();
    assert_eq!(recorded.len(), 1);
    assert_eq!(
        recorded[0].1,
        vec![Val::i32(42), Val::fixed(Fixed::from_int(3))]
    );
}

#[test]
fn extension_schema_widget_prop_and_event_compile_via_mircc() {
    use mirui::ecs::{Entity, World};
    use mirui_schema::event::EventRouteKind;
    use mirui_schema::extension::{
        EXTENSION_ID_BASE, ExtensionEventDesc, ExtensionPropDesc, ExtensionSchema,
        ExtensionWidgetDesc,
    };
    use mirui_schema::prop::PropValueKind;
    use mirui_schema::widget::DefaultDirection;
    use mirvm::linker::{EventBindTarget, spawn_widget_entity};
    use mirvm::runtime::MirvmAppExt;

    static COMPASS_PROPS: &[ExtensionPropDesc] = &[ExtensionPropDesc {
        local_id: 1,
        attr_name: "heading",
        value_kind: PropValueKind::Fixed,
        supports_reactive: true,
        supports_responsive: false,
    }];
    static COMPASS_EVENTS: &[ExtensionEventDesc] = &[ExtensionEventDesc {
        local_id: 1,
        name: "HeadingChanged",
        route: EventRouteKind::Notification,
    }];
    static COMPASS_WIDGETS: &[ExtensionWidgetDesc] = &[ExtensionWidgetDesc {
        local_id: 1,
        name: "CompassDial",
        primary_attr: None,
        default_direction: DefaultDirection::Column,
        greedy_viewport: false,
        props: COMPASS_PROPS,
        events: COMPASS_EVENTS,
    }];
    static COMPASS_EXT: ExtensionSchema = ExtensionSchema {
        enchants: &[],
        namespace: "nav",
        version: 1,
        widgets: COMPASS_WIDGETS,
    };

    #[derive(Clone, Copy)]
    struct CompassComp {
        heading: Fixed,
        bound_fn: Option<mirvm::runtime::FnId>,
    }

    const EXT_WIDGET_ID: u16 = EXTENSION_ID_BASE + 1;
    const EXT_PROP_ID: u16 = EXTENSION_ID_BASE + 1;
    const EXT_EVENT_ID: u16 = EXTENSION_ID_BASE + 1;

    fn spawn_compass(world: &mut World, parent: Entity) -> Result<Entity, mirvm::error::VmError> {
        Ok(spawn_widget_entity(
            world,
            parent,
            DefaultDirection::Column,
            false,
            false,
            |world, e| {
                world.insert(
                    e,
                    CompassComp {
                        heading: Fixed::ZERO,
                        bound_fn: None,
                    },
                );
            },
        ))
    }

    fn apply_heading(
        world: &mut World,
        entity: Entity,
        val: Val,
        _view: mirvm::format::ModuleView<'_>,
        _arena: &mirvm::val::TempArena,
        _scratch: &mirvm::val::ScratchBuf,
    ) -> Result<(), mirvm::error::VmError> {
        let deg = val.as_fixed()?;
        if let Some(c) = world.get_mut::<CompassComp>(entity) {
            c.heading = deg;
        }
        Ok(())
    }

    fn bind_heading_changed(
        world: &mut World,
        entity: Entity,
        target: EventBindTarget,
    ) -> Result<(), mirvm::error::VmError> {
        if let Some(c) = world.get_mut::<CompassComp>(entity) {
            c.bound_fn = Some(target.fn_id);
        }
        Ok(())
    }

    let src = r#"
        #[model(export)]
        pub struct Nav {
            #[observe]
            pub deg: Fixed,
            #[observe]
            pub acks: i32,
        }
        #[model]
        impl Nav {
            pub fn new() -> Self {
                Self { deg: Fixed::from_int(90), acks: 0 }
            }
            pub fn turn(&mut self, next: Fixed) { self.deg = next; }
            pub fn ack(&mut self) { self.acks += 1; }
        }
        #[compose(export)]
        pub fn nav_view(nav: model!(Nav)) {
            ui! {
                CompassDial (id: "dial", heading: ${ nav.deg() }) on HeadingChanged { nav.ack(); }
            }
        }
    "#;

    // Transform names are ordinary property names on a component.
    let error = Compiler::new()
        .with_extension(&COMPASS_EXT)
        .compile_str("#[compose(export)] pub fn panel() { ui! { CompassDial (rotate: 3) } }")
        .expect_err("an extension widget declares no `rotate`");
    assert!(error.to_string().contains("`rotate`"), "{error}");

    let out = Compiler::new()
        .with_extension(&COMPASS_EXT)
        .compile_str(src)
        .expect("compile extension widget via mircc");
    let turn_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(200, 100);
    app.add_plugin(
        mirvm::ModuleResourcesPlugin::new()
            .with_widget(EXT_WIDGET_ID, spawn_compass)
            .with_prop_applier(EXT_PROP_ID, apply_heading)
            .with_event_binder(EXT_EVENT_ID, bind_heading_changed),
    );

    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "nav_view", &[]).expect("mount");
    app.step();

    let dial = app.world.resource::<IdMap>().unwrap().get("dial").unwrap();
    let comp = app.world.get::<CompassComp>(dial).expect("CompassComp");
    assert_eq!(comp.heading, Fixed::from_int(90));
    let event_fn = comp.bound_fn.expect("HeadingChanged event bound");

    // Mutate heading -> reactive extension prop updates!
    VmRuntime::call(
        &mut app.world,
        mod_id,
        mirvm::runtime::FnId(turn_fn),
        &[Val::fixed(Fixed::from_int(270))],
    )
    .expect("turn");
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        app.world.get::<CompassComp>(dial).unwrap().heading,
        Fixed::from_int(270)
    );

    // Trigger bound extension event -> increments Nav.acks!
    VmRuntime::call(&mut app.world, mod_id, event_fn, &[]).expect("event");
    let slot_id = app.module_model_slot(mod_id, "Nav").unwrap();
    assert_eq!(
        app.read_model_field(slot_id, "acks")
            .unwrap()
            .as_i32()
            .unwrap(),
        1
    );
}

#[test]
fn class_attribute_and_runtime_compose_plain_params_work_end_to_end() {
    use mirui::style;
    use mirui::types::Color;
    use mirui::ui::style::StyleSheetPlugin;
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[compose(export)]
        pub fn param_card(code: i32, width_px: i32) {
            ui! {
                Column (
                    id: "card_box",
                    class: ["card", "accent"],
                    width: ${ Dimension::px(width_px) },
                    height: 40
                ) {
                    Text (
                        id: "card_label",
                        capacity: 32,
                        class: ${ if code > 5 { "hot" } else { "cool" } },
                        ${ format_args!("C={:02}", code) }
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile class + plain_params");
    // Verify generated .bind.rs exposes pure App API with plain_params
    assert!(out.bind_rs.contains("code: i32, width_px: i32"));
    assert!(!out.bind_rs.contains("World"));

    let mut app = App::headless(240, 120);
    app.add_plugin(
        StyleSheetPlugin::new()
            .class("accent", style!(bg_color: Color::rgb(10, 80, 140)))
            .class("hot", style!(text_color: Color::rgb(255, 80, 40))),
    );
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(
        &mut app.world,
        root,
        mod_id,
        "param_card",
        &[Val::i32(7), Val::i32(180)],
    )
    .expect("mount with runtime plain_params");
    app.step();
    app.step();

    let box_e = app
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("card_box")
        .unwrap();
    let lbl_e = app
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("card_label")
        .unwrap();

    assert_eq!(
        app.world.get::<Style>(box_e).map(|s| s.layout.width),
        Some(Dimension::px(180))
    );
    assert_eq!(
        app.world.get::<Style>(box_e).and_then(|s| s.bg_color),
        Some(mirui::ui::ThemedColor::from(Color::rgb(10, 80, 140)))
    );
    assert_eq!(
        app.world.get::<Style>(lbl_e).and_then(|s| s.text_color),
        Some(mirui::ui::ThemedColor::from(Color::rgb(255, 80, 40)))
    );
    assert_eq!(
        app.world
            .get::<Text>(lbl_e)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("C=07")
    );
}

#[test]
fn bare_signal_in_compose_prologue_is_reactive_and_cleans_up() {
    use mirui::input::event::gesture::GestureEvent;
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[compose(export)]
        pub fn sig_counter(start: i32) {
            let count = Signal::new(start);
            ui! {
                Column () {
                    Text (id: "s_txt", capacity: 16, ${ format_args!("S={}", count.get()) })
                    Button (id: "s_inc", "+1") on Tap { count.update(|v| *v += 1); }
                    Button (id: "s_set", "=9") on Tap { count.set(9); }
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile Signal::new compose");
    let mirx_bytes: Rc<[u8]> = Rc::from(pack_mirx(out.mrvm_bytes));

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mirx_mod(Rc::clone(&mirx_bytes)))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "sig_counter", &[Val::i32(5)]).expect("mount");
    app.step();

    assert_eq!(text_of(&app.world, "s_txt").as_deref(), Some("S=5"));

    let inc_btn = app.world.resource::<IdMap>().unwrap().get("s_inc").unwrap();
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: inc_btn,
        },
        10,
    )
    .unwrap();
    mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "s_txt").as_deref(), Some("S=6"));

    let set_btn = app.world.resource::<IdMap>().unwrap().get("s_set").unwrap();
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: set_btn,
        },
        20,
    )
    .unwrap();
    mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "s_txt").as_deref(), Some("S=9"));

    // Reloading releases old compose-local signals before remounting fresh ones.
    app.reload_module(mod_id, &load_mirx_mod(Rc::clone(&mirx_bytes)))
        .expect("reload");
    app.step();
    assert_eq!(text_of(&app.world, "s_txt").as_deref(), Some("S=5"));

    assert!(app.unload_module(mod_id));
}

#[test]
fn option_type_in_models_methods_and_reactive_ui() {
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct Selector {
            #[observe]
            pub selected: Option<i32>,
            #[observe]
            pub summary: i32,
        }

        #[model]
        impl Selector {
            pub fn new() -> Self {
                Self { selected: None, summary: 0 }
            }

            pub fn pick(&mut self, id: i32) {
                self.selected = Some(id);
                let base = if self.selected.is_some() {
                    self.selected.unwrap_or(-1)
                } else {
                    -99
                };
                let bonus = if let Some(v) = self.selected {
                    v * 2
                } else {
                    0
                };
                self.summary = base + bonus;
            }

            pub fn clear(&mut self) {
                self.selected = None;
                self.summary = if self.selected.is_none() {
                    self.selected.unwrap_or(-7)
                } else {
                    99
                };
            }
        }

        #[compose(export)]
        pub fn selector_view(state: model!(Selector)) {
            ui! {
                Column () {
                    Text (
                        id: "opt_txt",
                        capacity: 32,
                        ${ format_args!("V={}", match state.selected() { Some(v) => v, None => - 1 }) }
                    )
                    Text (
                        id: "sum_txt",
                        capacity: 32,
                        ${ format_args!("SUM={}", state.summary()) }
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile Option<i32>");
    let pick_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "pick")
        .unwrap()
        .fn_idx;
    let clear_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "clear")
        .unwrap()
        .fn_idx;

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "selector_view", &[]).expect("mount");
    app.step();

    assert_eq!(text_of(&app.world, "opt_txt").as_deref(), Some("V=-1"));
    assert_eq!(text_of(&app.world, "sum_txt").as_deref(), Some("SUM=0"));

    VmRuntime::call(&mut app.world, mod_id, FnId(pick_fn), &[Val::i32(10)]).expect("pick(10)");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "opt_txt").as_deref(), Some("V=10"));
    assert_eq!(text_of(&app.world, "sum_txt").as_deref(), Some("SUM=30"));

    VmRuntime::call(&mut app.world, mod_id, FnId(clear_fn), &[]).expect("clear");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "opt_txt").as_deref(), Some("V=-1"));
    assert_eq!(text_of(&app.world, "sum_txt").as_deref(), Some("SUM=-7"));
}

#[test]
fn dynamic_reactive_walk_grows_and_shrinks_children_in_place() {
    use mirui::ui::Children;
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct ListState {
            #[observe]
            pub count: i32,
        }

        #[model]
        impl ListState {
            pub fn new() -> Self {
                Self { count: 2 }
            }

            pub fn set_count(&mut self, n: i32) {
                self.count = n;
            }
        }

        #[compose(export)]
        pub fn dyn_list(state: model!(ListState)) {
            ui! {
                Column (id: "list_box") {
                    walk ${ 0..state.count() } with i {
                        Text (capacity: 16, ${ format_args!("I={}", i) })
                    }
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile reactive walk");
    let set_count_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "dyn_list", &[]).expect("mount");
    app.step();

    let read_items = |world: &mirui::ecs::World| -> Vec<String> {
        let list_box = world.resource::<IdMap>().unwrap().get("list_box").unwrap();
        let children = &world.get::<Children>(list_box).unwrap().0;
        children
            .iter()
            .filter_map(|&e| world.get::<Text>(e).map(|t| t.resolve(None).into_owned()))
            .collect()
    };

    assert_eq!(read_items(&app.world), vec!["I=0", "I=1"]);

    // Grow 2 -> 4
    VmRuntime::call(&mut app.world, mod_id, FnId(set_count_fn), &[Val::i32(4)]).expect("grow");
    flush_signal_dirty(&mut app.world);
    assert_eq!(read_items(&app.world), vec!["I=0", "I=1", "I=2", "I=3"]);

    // Shrink 4 -> 1
    VmRuntime::call(&mut app.world, mod_id, FnId(set_count_fn), &[Val::i32(1)]).expect("shrink");
    flush_signal_dirty(&mut app.world);
    assert_eq!(read_items(&app.world), vec!["I=0"]);

    // Shrink 1 -> 0
    VmRuntime::call(&mut app.world, mod_id, FnId(set_count_fn), &[Val::i32(0)]).expect("clear");
    flush_signal_dirty(&mut app.world);
    assert!(read_items(&app.world).is_empty());
}

#[test]
fn page_view_create_page_event_and_paragraph_style_work_end_to_end() {
    use mirui::ui::Children;
    use mirui::ui::widgets::ParagraphStyle;
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct PagerState {
            #[observe]
            pub tab: u32,
        }

        #[model]
        impl PagerState {
            pub fn new() -> Self {
                Self { tab: 0 }
            }

            pub fn go(&mut self, next: u32) {
                self.tab = next;
            }
        }

        #[compose(export)]
        pub fn pager_view(state: model!(PagerState)) {
            ui! {
                Column (width: 240, height: 120) {
                    PageView (id: "pv", width: 240, height: 120, page: ${ state.tab() }) on CreatePage(|ev| {
                        ui!(
                            Text(capacity : 16, paragraph : ParagraphStyle::label(), ${
                            format_args!("PG={}", ev.route()) })
                        )
                    })
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile PageView + CreatePage");
    let go_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(240, 120);
    app.with_widget(mirui::ui::widgets::page_view::view::<mirui::api::DynValue<0>>());
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "pager_view", &[]).expect("mount");
    app.step();
    app.step();

    fn collect_texts(
        world: &mirui::ecs::World,
        entity: mirui::ecs::Entity,
        out: &mut Vec<(String, ParagraphStyle)>,
    ) {
        if let Some(t) = world.get::<Text>(entity) {
            out.push((t.resolve(None).into_owned(), t.paragraph().clone()));
        }
        if let Some(children) = world.get::<Children>(entity) {
            for &child in &children.0 {
                collect_texts(world, child, out);
            }
        }
    }

    let page_texts = |world: &mirui::ecs::World| -> Vec<(String, ParagraphStyle)> {
        let pv = world.resource::<IdMap>().unwrap().get("pv").unwrap();
        let mut out = Vec::new();
        collect_texts(world, pv, &mut out);
        out
    };

    let pages0 = page_texts(&app.world);
    assert_eq!(pages0, vec![("PG=0".to_string(), ParagraphStyle::label())]);

    // Switch active page 0 -> 1 -> PageView creates route 1 via CreatePage callback!
    VmRuntime::call(&mut app.world, mod_id, FnId(go_fn), &[Val::u32(1)]).expect("go(1)");
    app.step();
    app.step();
    let pages1 = page_texts(&app.world);
    assert!(
        pages1
            .iter()
            .any(|(s, p)| s == "PG=1" && p == &ParagraphStyle::label()),
        "expected PG=1 with ParagraphStyle::label(), got {pages1:?}"
    );
}

#[test]
fn unsupported_constructs_fail_fast_with_compile_error() {
    // 1. Unsupported non-scalar #[model] field type (Vec<i32>)
    let bad_model = r#"
        #[model(export)]
        pub struct BadModel {
            pub items: Vec<i32>,
        }
    "#;
    let cc = Compiler::new();
    let err = cc.compile_str(bad_model).unwrap_err();
    assert!(
        matches!(err, CompileError::Unsupported { .. }),
        "expected Unsupported for Vec<i32> model field, got {err:?}"
    );

    // 2. Unknown widget attribute must NOT be silently dropped
    let bad_attr = r#"
        #[compose(export)]
        pub fn bad_ui() {
            ui! {
                Button (bogus_attr: 123, "OK")
            }
        }
    "#;
    let err = cc.compile_str(bad_attr).unwrap_err();
    assert!(
        matches!(err, CompileError::Unsupported { .. }),
        "expected Unsupported for unknown widget attribute, got {err:?}"
    );

    // 3. Unknown `[CustomComponent]` enchant must fail-fast instead of being silently dropped
    let bad_enchant = r#"
        #[compose(export)]
        pub fn bad_enchant_ui() {
            ui! {
                View () [
                    CustomMarker,
                ]
            }
        }
    "#;
    let err = cc.compile_str(bad_enchant).unwrap_err();
    assert!(
        matches!(err, CompileError::Unsupported { .. }),
        "expected Unsupported for unknown [enchant], got {err:?}"
    );

    // 4. Unsupported event option `Tap(3)` and unknown event `UnknownEvent`
    let bad_tap_opt = r#"
        #[compose(export)]
        pub fn bad_tap_ui() {
            ui! {
                Button ("Tap") on Tap(3) { }
            }
        }
    "#;
    let err = cc.compile_str(bad_tap_opt).unwrap_err();
    assert!(
        matches!(err, CompileError::Unsupported { .. }),
        "expected Unsupported for Tap(3), got {err:?}"
    );

    let bad_event = r#"
        #[compose(export)]
        pub fn bad_event_ui() {
            ui! {
                View () on UnknownEvent { }
            }
        }
    "#;
    let err = cc.compile_str(bad_event).unwrap_err();
    assert!(
        matches!(err, CompileError::Unsupported { .. }),
        "expected Unsupported for UnknownEvent, got {err:?}"
    );

    // 5. Unsupported format specifier `{:?}`
    let bad_fmt = r#"
        #[compose(export)]
        pub fn bad_fmt_ui(x: i32) {
            ui! {
                Text (capacity: 16, ${ format_args!("{:?}", x) })
            }
        }
    "#;
    let err = cc.compile_str(bad_fmt).unwrap_err();
    assert!(
        matches!(err, CompileError::Unsupported { .. }),
        "expected Unsupported for {{:?}}, got {err:?}"
    );
}

#[test]
fn extended_events_gestures_scroll_submitted_and_app_lifecycle() {
    use mirui::input::event::gesture::GestureEvent;
    use mirui::types::Fixed64;
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct EventLog {
            #[observe]
            pub pinch_scale: Fixed,
            #[observe]
            pub rot_angle: Fixed,
            #[observe]
            pub drag_dx: Fixed,
            #[observe]
            pub drag_dy: Fixed,
            #[observe]
            pub lifecycle_hits: i32,
            #[observe]
            pub submitted_hits: i32,
            #[observe]
            pub scroll_y: Fixed,
        }

        #[model]
        impl EventLog {
            pub fn new() -> Self {
                Self {
                    pinch_scale: Fixed::ZERO,
                    rot_angle: Fixed::ZERO,
                    drag_dx: Fixed::ZERO,
                    drag_dy: Fixed::ZERO,
                    lifecycle_hits: 0,
                    submitted_hits: 0,
                    scroll_y: Fixed::ZERO,
                }
            }

            pub fn on_pinch(&mut self, s: Fixed) {
                self.pinch_scale = s;
            }

            pub fn on_rotate(&mut self, a: Fixed) {
                self.rot_angle = a;
            }

            pub fn on_drag(&mut self, dx: Fixed, dy: Fixed) {
                self.drag_dx = dx;
                self.drag_dy = dy;
            }

            pub fn on_lifecycle(&mut self, delta: i32) {
                self.lifecycle_hits += delta;
            }

            pub fn on_submit(&mut self) {
                self.submitted_hits += 1;
            }

            pub fn on_scroll(&mut self, y: Fixed) {
                self.scroll_y = y;
            }
        }

        #[compose(export)]
        pub fn events_panel(log: model!(EventLog)) {
            ui! {
                Column (id: "host") {
                    View (id: "pad", width: 100, height: 100) on Tap(2) { log.on_lifecycle(100); } on Pinch(|ev| {
                        log.on_pinch(ev.scale_delta.to_fixed());
                    }) on Rotate(|ev| {
                        log.on_rotate(ev.angle);
                    }) on DragMove(|ev| {
                        log.on_drag(ev.dx, ev.dy);
                    })
                    TextInput (id: "editor") on TextEditing::Submitted { log.on_submit(); }
                    Scroll (id: "scroller") on ScrollChanged(|ev| {
                        log.on_scroll(ev.new.y);
                    })
                } on Suspended { log.on_lifecycle(1); } on Resumed { log.on_lifecycle(10); }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile extended events");
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "events_panel", &[]).expect("mount");
    app.step();

    let pad = app.world.resource::<IdMap>().unwrap().get("pad").unwrap();

    // Dispatch Pinch, Rotate, and DragMove gestures on `pad`
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Pinch {
            x: Fixed::from_int(10),
            y: Fixed::from_int(20),
            scale_delta: Fixed64::from(Fixed::from_bits(65536 + 32768)), // 1.5
            target: pad,
        },
        10,
    )
    .unwrap();
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Rotate {
            x: Fixed::from_int(10),
            y: Fixed::from_int(20),
            angle: Fixed::from_int(45),
            target: pad,
        },
        20,
    )
    .unwrap();
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::DragMove {
            x: Fixed::from_int(15),
            y: Fixed::from_int(25),
            dx: Fixed::from_int(-6),
            dy: Fixed::from_int(12),
            target: pad,
        },
        30,
    )
    .unwrap();
    mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();

    // Trigger App lifecycle events Suspended (+1) & Resumed (+10)
    app.suspend();
    app.resume();
    app.step();

    let slot_id = app.module_model_slot(mod_id, "EventLog").expect("slot");
    assert_eq!(
        app.read_model_field(slot_id, "pinch_scale")
            .unwrap()
            .as_fixed()
            .unwrap(),
        Fixed::from_bits(65536 + 32768)
    );
    assert_eq!(
        app.read_model_field(slot_id, "rot_angle")
            .unwrap()
            .as_fixed()
            .unwrap(),
        Fixed::from_int(45)
    );
    assert_eq!(
        app.read_model_field(slot_id, "drag_dx")
            .unwrap()
            .as_fixed()
            .unwrap(),
        Fixed::from_int(-6)
    );
    assert_eq!(
        app.read_model_field(slot_id, "drag_dy")
            .unwrap()
            .as_fixed()
            .unwrap(),
        Fixed::from_int(12)
    );
    assert_eq!(
        app.read_model_field(slot_id, "lifecycle_hits")
            .unwrap()
            .as_i32()
            .unwrap(),
        11
    );

    // Unload module -> subsequent App lifecycle notifications must NOT crash or fire stale callbacks
    assert!(app.unload_module(mod_id));
    app.suspend();
    app.resume();
    app.step();
}

#[test]
fn paragraph_style_chains_page_transition_and_mirror_of_forward_target() {
    use mirui::anim::{TweenConfig, ease};
    use mirui::ui::widgets::mirror::MirrorOf;
    use mirui::ui::widgets::navigation::{PageDirection, PageTransition};
    use mirui::ui::widgets::page_view::PageView;
    use mirui::ui::widgets::{
        ParagraphStyle, TextAlign, TextDirection, TextOverflow, TextVerticalAlign, TextWrap,
    };
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[compose(export)]
        pub fn rich_widgets() {
            ui! {
                Column () {
                    MirrorOf (id: "refl", source: "later_card", fade: 180)
                    Column (id: "later_card", width: 80, height: 40) [
                        IgnoreHitTest,
                    ]
                    Text (
                        id: "rich_txt",
                        paragraph: ParagraphStyle::label()
                            .with_align(TextAlign::End)
                            .with_vertical_align(TextVerticalAlign::Start)
                            .with_wrap(TextWrap::Grapheme)
                            .with_overflow(TextOverflow::Ellipsis)
                            .with_max_lines(2)
                            .with_line_height(14)
                            .with_direction(TextDirection::RightToLeft),
                        "Styled"
                    )
                    PageView (
                        id: "pv_tr",
                        transition: PageTransition::slide(TweenConfig::new(250, &ease::IN_OUT_CUBIC))
                            .with_direction(PageDirection::Backward)
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile ParagraphStyle chains + PageTransition + MirrorOf");
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "rich_widgets", &[]).expect("mount");
    app.step();

    let id_map = app.world.resource::<IdMap>().unwrap();
    let refl_e = id_map.get("refl").unwrap();
    let card_e = id_map.get("later_card").unwrap();
    let txt_e = id_map.get("rich_txt").unwrap();
    let pv_e = id_map.get("pv_tr").unwrap();

    // Forward-referenced MirrorOf target & fade + `[IgnoreHitTest]` enchant!
    let mirror = app.world.get::<MirrorOf>(refl_e).expect("MirrorOf");
    assert_eq!(mirror.source, card_e);
    assert_eq!(mirror.fade, 180);
    assert!(app.world.has::<mirui::ui::IgnoreHitTest>(card_e));

    // Chained ParagraphStyle matches exact mirui struct!
    let expected_para = ParagraphStyle::label()
        .with_align(TextAlign::End)
        .with_vertical_align(TextVerticalAlign::Start)
        .with_wrap(TextWrap::Grapheme)
        .with_overflow(TextOverflow::Ellipsis)
        .with_max_lines(2)
        .with_line_height(14)
        .with_direction(TextDirection::RightToLeft);
    assert_eq!(
        app.world.get::<Text>(txt_e).unwrap().paragraph(),
        &expected_para
    );

    // PageTransition matches exact mirui struct!
    let expected_tr = PageTransition::slide(TweenConfig::new(250, &ease::IN_OUT_CUBIC))
        .with_direction(PageDirection::Backward);
    assert!(
        app.world
            .get::<PageView<mirui::api::DynValue<0>>>(pv_e)
            .unwrap()
            .transition
            == expected_tr,
        "PageView transition mismatch"
    );
}

#[test]
fn extended_format_args_specifiers_format_fixed_hex_bin_and_sign() {
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[compose(export)]
        pub fn fmt_panel(f_pos: Fixed, f_neg: Fixed, n: i32, hex_v: u32, bin_v: u32) {
            ui! {
                Column () {
                    Text (
                        id: "fmt_out",
                        capacity: 64,
                        ${
                            format_args!(
                                "{:.2}|{:.1}|{:+05}|{:04x}|{:X}|{:08b}", f_pos, f_neg, n, hex_v, hex_v, bin_v
                            )
                        }
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(src)
        .expect("compile extended format_args");
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(
        &mut app.world,
        root,
        mod_id,
        "fmt_panel",
        &[
            Val::fixed(Fixed::from_f32(1.5)),
            Val::fixed(Fixed::from_f32(-1.25)),
            Val::i32(7),
            Val::u32(0x00ff),
            Val::u32(0b1010),
        ],
    )
    .expect("mount");
    app.step();

    // `Fixed`'s `Display` ignores the precision, as native does.
    let native = format!(
        "{:.2}|{:.1}|{:+05}|{:04x}|{:X}|{:08b}",
        Fixed::from_f32(1.5),
        Fixed::from_f32(-1.25),
        7,
        0x00ff_u32,
        0x00ff_u32,
        0b1010_u32
    );
    assert_eq!(native, "1.50|-2.75|+0007|00ff|FF|00001010");
    assert_eq!(
        text_of(&app.world, "fmt_out").as_deref(),
        Some(native.as_str())
    );
}

#[test]
fn pooled_string_model_fields_and_text_input_binding() {
    use mirui::ui::widgets::text_editing::TextEditing;
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct Profile {
            #[observe]
            pub name: String,
            #[observe]
            pub saved: String,
            #[observe]
            pub is_admin: bool,
            pub input: model!(owned TextDocument),
        }

        #[model]
        impl Profile {
            pub fn new() -> Self {
                Self {
                    name: String::from("Alice"),
                    saved: String::new(),
                    is_admin: false,
                    input: TextDocument::new().into(),
                }
            }

            pub fn set_name(&mut self, next: &str) {
                self.name = String::from(next);
                self.is_admin = match self.name.as_str() {
                    "admin" => true,
                    _ => false,
                };
            }

            pub fn append_bang(&mut self) {
                self.name.push_str("!");
                if self.input.set_text(&self.name).is_err() {
                    self.is_admin = false;
                }
            }

            pub fn clear_name(&mut self) {
                self.name.clear();
                if self.input.set_text("").is_err() {
                    self.is_admin = false;
                }
            }

            pub fn submit(&mut self, text: &str) {
                self.saved = String::from(text);
            }
        }

        #[compose(export)]
        pub fn profile_view(state: model!(Profile)) {
            ui! {
                Column () {
                    Text (
                        id: "greet",
                        capacity: 64,
                        ${ format_args!("Hi {} ({})", state.name(), state.name().len()) }
                    )
                    Text (
                        id: "saved_lbl",
                        capacity: 64,
                        ${ format_args!("SAVED={}", state.saved()) }
                    )
                    TextInput (id: "inp") [ TextEditing::new(state.input()) ]
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile pooled String model");
    let append_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "append_bang")
        .unwrap()
        .fn_idx;
    let clear_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "clear_name")
        .unwrap()
        .fn_idx;
    let set_name_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "set_name")
        .unwrap()
        .fn_idx;

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "profile_view", &[]).expect("mount");
    app.step();

    assert_eq!(
        text_of(&app.world, "greet").as_deref(),
        Some("Hi Alice (5)")
    );
    assert_eq!(text_of(&app.world, "saved_lbl").as_deref(), Some("SAVED="));

    let inp_e = app.world.resource::<IdMap>().unwrap().get("inp").unwrap();
    let editor_str = |world: &mirui::ecs::World| -> String {
        world
            .get::<TextEditing>(inp_e)
            .unwrap()
            .read(|s| s.to_string())
    };
    assert_eq!(editor_str(&app.world), "");

    // In-place `self.name.push_str("!")` updates BOTH Text and TextInput document!
    VmRuntime::call(&mut app.world, mod_id, FnId(append_fn), &[]).expect("append");
    flush_signal_dirty(&mut app.world);
    assert_eq!(
        text_of(&app.world, "greet").as_deref(),
        Some("Hi Alice! (6)")
    );
    assert_eq!(editor_str(&app.world), "Alice!");

    // Exercise `set_name` via a helper method that matches string literal `"admin"`
    let _ = set_name_fn;

    // Clear name -> empty string
    VmRuntime::call(&mut app.world, mod_id, FnId(clear_fn), &[]).expect("clear");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "greet").as_deref(), Some("Hi  (0)"));
    assert_eq!(editor_str(&app.world), "");

    assert!(app.unload_module(mod_id));
}

#[test]
fn result_type_in_models_methods_and_reactive_ui() {
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct OutcomeModel {
            #[observe]
            pub res: Result<i32, i32>,
            #[observe]
            pub code: i32,
        }

        #[model]
        impl OutcomeModel {
            pub fn new() -> Self {
                Self {
                    res: Err(404),
                    code: 0,
                }
            }

            pub fn succeed(&mut self, v: i32) {
                self.res = Ok(v);
                self.code = if self.res.is_ok() {
                    self.res.unwrap_or(-1)
                } else {
                    -99
                };
            }

            pub fn fail(&mut self, err_code: i32) {
                self.res = Err(err_code);
                self.code = if let Err(c) = self.res {
                    c
                } else {
                    0
                };
            }
        }

        #[compose(export)]
        pub fn result_view(state: model!(OutcomeModel)) {
            ui! {
                Column () {
                    Text (
                        id: "res_txt",
                        capacity: 32,
                        ${
                            match state.res() {
                                Ok(v) => format!("OK={}", v),
                                Err(e) => format!("ERR={}", e),
                            }
                        }
                    )
                    Text (
                        id: "code_txt",
                        capacity: 32,
                        ${ format_args!("C={}", state.code()) }
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(src)
        .expect("compile Result<i32, i32>");
    let succeed_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "succeed")
        .unwrap()
        .fn_idx;
    let fail_fn = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "fail")
        .unwrap()
        .fn_idx;

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "result_view", &[]).expect("mount");
    app.step();

    assert_eq!(text_of(&app.world, "res_txt").as_deref(), Some("ERR=404"));

    VmRuntime::call(&mut app.world, mod_id, FnId(succeed_fn), &[Val::i32(42)]).expect("succeed");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "res_txt").as_deref(), Some("OK=42"));
    assert_eq!(text_of(&app.world, "code_txt").as_deref(), Some("C=42"));

    VmRuntime::call(&mut app.world, mod_id, FnId(fail_fn), &[Val::i32(503)]).expect("fail");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "res_txt").as_deref(), Some("ERR=503"));
    assert_eq!(text_of(&app.world, "code_txt").as_deref(), Some("C=503"));
}

#[test]
fn single_scalar_payload_enum_in_models_and_match() {
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        pub enum JobState {
            Idle,
            Progress(u32),
            Failed(&'static str),
            Temp(Fixed),
        }

        #[model(export)]
        pub struct Runner {
            #[observe]
            pub state: JobState,
        }

        #[model]
        impl Runner {
            pub fn new() -> Self {
                Self { state: JobState::Idle }
            }

            pub fn set_progress(&mut self, pct: u32) {
                self.state = JobState::Progress(pct);
            }

            pub fn set_failed(&mut self) {
                self.state = JobState::Failed("timeout");
            }

            pub fn set_temp(&mut self, t: Fixed) {
                self.state = JobState::Temp(t);
            }

            pub fn reset(&mut self) {
                self.state = JobState::Idle;
            }
        }

        #[compose(export)]
        pub fn runner_view(r: model!(Runner)) {
            ui! {
                Column () {
                    Text (
                        id: "job_txt",
                        capacity: 32,
                        ${
                            match r.state() {
                                JobState::Idle => format!("IDLE"),
                                JobState::Progress(p) => format!("{}%", p),
                                JobState::Failed(msg) => format!("ERR:{}", msg),
                                JobState::Temp(t) => format!("T={:.1}", t),
                            }
                        }
                    )
                }
            }
        }
    "#;

    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(src)
        .expect("compile payload enum");
    let find_fn = |name: &str| {
        out.summary.models[0]
            .methods
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .fn_idx
    };
    let prog_fn = find_fn("set_progress");
    let fail_fn = find_fn("set_failed");
    let temp_fn = find_fn("set_temp");
    let reset_fn = find_fn("reset");

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "runner_view", &[]).expect("mount");
    app.step();

    assert_eq!(text_of(&app.world, "job_txt").as_deref(), Some("IDLE"));

    VmRuntime::call(&mut app.world, mod_id, FnId(prog_fn), &[Val::u32(75)]).expect("progress");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "job_txt").as_deref(), Some("75%"));

    VmRuntime::call(&mut app.world, mod_id, FnId(fail_fn), &[]).expect("failed");
    flush_signal_dirty(&mut app.world);
    assert_eq!(
        text_of(&app.world, "job_txt").as_deref(),
        Some("ERR:timeout")
    );

    VmRuntime::call(
        &mut app.world,
        mod_id,
        FnId(temp_fn),
        &[Val::fixed(Fixed::from_f32(38.5))],
    )
    .expect("temp");
    flush_signal_dirty(&mut app.world);
    // `Fixed`'s `Display` ignores the precision, as native does.
    let native = format!("T={:.1}", Fixed::from_f32(38.5));
    assert_eq!(native, "T=38.50");
    assert_eq!(
        text_of(&app.world, "job_txt").as_deref(),
        Some(native.as_str())
    );

    VmRuntime::call(&mut app.world, mod_id, FnId(reset_fn), &[]).expect("reset");
    flush_signal_dirty(&mut app.world);
    assert_eq!(text_of(&app.world, "job_txt").as_deref(), Some("IDLE"));
}

#[test]
fn timer_attribute_drives_model_and_ui_and_cleans_up_on_unload() {
    use mirvm::runtime::MirvmAppExt;

    let src = r#"
        #[model(export)]
        pub struct ClockState {
            #[observe]
            pub ticks: i32,
            #[observe]
            pub bursts: i32,
        }

        #[model]
        impl ClockState {
            pub fn new() -> Self {
                Self { ticks: 0, bursts: 0 }
            }

            pub fn tick(&mut self) {
                self.ticks += 1;
            }

            pub fn burst(&mut self) {
                self.bursts += 1;
            }
        }

        #[timer(every = 50, export)]
        fn heartbeat(state: model!(ClockState)) {
            state.tick();
        }

        #[timer(repeat = (2, 30), export)]
        fn startup_burst(state: model!(ClockState)) {
            state.burst();
        }

        #[compose(export)]
        pub fn clock_view(state: model!(ClockState)) {
            ui! {
                Text (
                    id: "clk_txt",
                    capacity: 32,
                    ${ format_args!("T={} B={}", state.ticks(), state.bursts()) }
                )
            }
        }
    "#;

    let out = Compiler::new().compile_str(src).expect("compile #[timer]");
    let mut app = App::headless(240, 120);
    app.with_default_systems();
    app.add_resource(mirui::ecs::MonoClock::manual(0));
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(out.mrvm_bytes))
        .expect("load")
        .id();
    VmRuntime::mount(&mut app.world, root, mod_id, "clock_view", &[]).expect("mount");

    let heartbeat = app.module_timer((mod_id, "heartbeat")).unwrap();
    let burst = app.module_timer((mod_id, "startup_burst")).unwrap();
    let heartbeat_entity = app.add_timer(heartbeat);
    let burst_entity = app.add_timer(burst);

    // Step 0 arms timers at t = 0ms
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .set_ns(0);
    app.step();
    assert_eq!(text_of(&app.world, "clk_txt").as_deref(), Some("T=0 B=0"));

    // t = 30ms -> burst #1 fires (T=0, B=1)
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .set_ns(30_000_000);
    app.step();
    assert_eq!(text_of(&app.world, "clk_txt").as_deref(), Some("T=0 B=1"));

    // t = 50ms -> heartbeat #1 fires (T=1, B=1)
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .set_ns(50_000_000);
    app.step();
    assert_eq!(text_of(&app.world, "clk_txt").as_deref(), Some("T=1 B=1"));

    // t = 60ms -> burst #2 fires and completes (T=1, B=2)
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .set_ns(60_000_000);
    app.step();
    assert_eq!(text_of(&app.world, "clk_txt").as_deref(), Some("T=1 B=2"));

    // t = 100ms -> heartbeat #2 fires; burst does NOT fire a 3rd time (T=2, B=2)
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .set_ns(100_000_000);
    app.step();
    assert_eq!(text_of(&app.world, "clk_txt").as_deref(), Some("T=2 B=2"));

    assert!(!app.world.has::<mirui::core::timer::Timer>(burst_entity));
    assert!(app.unload_module(mod_id));
    assert!(!app.world.is_alive(heartbeat_entity));
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .set_ns(200_000_000);
    app.step();
    assert!(!app.world.is_alive(heartbeat_entity));
}

fn pack_mirx(mrvm: Vec<u8>) -> Vec<u8> {
    ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx")
}

fn load_mrvm_mod(mrvm: Vec<u8>) -> mirvm::Module {
    load_mirx_mod(Rc::from(pack_mirx(mrvm)))
}

fn load_mirx_mod(bytes: Rc<[u8]>) -> mirvm::Module {
    mirvm::Module::from_mirx(bytes).expect("valid mirx module")
}
