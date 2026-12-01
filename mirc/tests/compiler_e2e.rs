use std::collections::BTreeMap;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::reactive::flush_signal_dirty;
use mirui::types::{Dimension, Fixed};
use mirui::ui::widgets::Text;
use mirui::ui::{ComputedRect, IdMap, Style};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

use mirc::{CompileError, CompileOptions, check_str, compile_str, compile_virtual, inspect_mirx};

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
            bg: ColorToken::SurfaceVariant,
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

    let out_v1 = compile_str(
        src_v1,
        &CompileOptions {
            module_name: Some("counter_panel".into()),
            ..Default::default()
        },
    )
    .expect("compile v1");

    // Generated .bind.rs must parse as valid Rust and contain typed Module & CounterHandle
    let parsed_bind = syn::parse_file(&out_v1.bind_rs).expect("valid generated bind.rs");
    assert!(!parsed_bind.items.is_empty());
    assert!(out_v1.bind_rs.contains("pub struct Module"));
    assert!(out_v1.bind_rs.contains("pub struct CounterHandle"));
    assert!(out_v1.bind_rs.contains("pub fn inc("));
    assert!(out_v1.bind_rs.contains("pub fn panel("));
    assert!(!out_v1.bind_rs.contains("pub fn internal_tag("));

    // Inspect compiled .mirx
    let report = inspect_mirx(&out_v1.mirx_bytes).expect("inspect mirx");
    assert_eq!(report.model_count, 1);
    assert!(report.exports.contains(&"Counter".to_string()));
    assert!(report.exports.contains(&"panel".to_string()));

    // Execute in mirvm!
    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let module_id =
        VmRuntime::load_mirx(&mut app.world, Rc::from(out_v1.mirx_bytes)).expect("load v1");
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
    let out_v2 = compile_str(
        &src_v2,
        &CompileOptions {
            module_name: Some("counter_panel".into()),
            ..Default::default()
        },
    )
    .expect("compile v2");
    VmRuntime::reload_mirx(&mut app.world, module_id, Rc::from(out_v2.mirx_bytes))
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
                Column {
                    header()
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

    let out = compile_virtual("gauge_app", root_src, &subs, &CompileOptions::default())
        .expect("compile virtual module graph");
    assert_eq!(out.summary.source_files.len(), 2);

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::load_mirx(&mut app.world, Rc::from(out.mirx_bytes)).expect("load");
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

    let out = compile_str(src, &CompileOptions::default()).expect("compile responsive ui");
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::load_mirx(&mut app.world, Rc::from(out.mirx_bytes)).expect("load");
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
        let err = check_str(code).expect_err(&format!("expected denylist error for {label}"));
        assert!(
            matches!(err, CompileError::Denylist { .. }),
            "expected Denylist for {label}, got: {err}"
        );
    }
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
                Column {
                    Text (id: "alpha_lbl", capacity: 16, ${ format_args!("A={}", a.value()) })
                    Text (id: "beta_lbl", capacity: 16, ${ format_args!("B={}", b.value()) })
                }
            }
        }
    "#;

    let out = compile_str(src, &CompileOptions::default()).expect("compile multi-model");
    let alpha_add = out.summary.models[0].methods[0].fn_idx;
    let beta_add = out.summary.models[1].methods[0].fn_idx;

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::load_mirx(&mut app.world, Rc::from(out.mirx_bytes)).expect("load");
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
fn for_loop_continue_and_left_int_fixed_arithmetic() {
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
                let prod: Fixed = 2 * f;
                self.scaled = prod.to_int();
                let rem: Fixed = 100 - Fixed::from_int(35);
                self.diff = rem.to_int();
            }
        }
    "#;

    let out = compile_str(src, &CompileOptions::default()).expect("compile calc");
    let run_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(120, 60);
    let module_id = VmRuntime::load_mirx(&mut app.world, Rc::from(out.mirx_bytes)).expect("load");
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

    let out = compile_str(src, &CompileOptions::default()).expect("compile multi-dep layout");
    let mut app = App::headless(320, 200);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::load_mirx(&mut app.world, Rc::from(out.mirx_bytes)).expect("load");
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
                Column {
                    if ${ r.mode() == 0 } {
                        Text (id: "if_zero", "IF_0")
                    } elif ${ r.mode() == 1 } {
                        Text (id: "if_one", "IF_1")
                    } else {
                        Text (id: "if_else", "IF_ELSE")
                    }
                    match ${ r.mode() } {
                        0 => { Text (id: "m_zero", "M_0") }
                        1 | 2 => { Text (id: "m_one_two", "M_12") }
                        _ => { Text (id: "m_other", "M_OTHER") }
                    }
                }
            }
        }
    "#;

    let out = compile_str(src, &CompileOptions::default()).expect("compile reactive branches");
    let set_mode_fn = out.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(240, 160);
    let root = app.spawn_root().id();
    let module_id = VmRuntime::load_mirx(&mut app.world, Rc::from(out.mirx_bytes)).expect("load");
    VmRuntime::mount(&mut app.world, root, module_id, "branch_view", &[]).expect("mount");
    app.step();

    let is_visible = |world: &mirui::ecs::World, name: &str| {
        let e = world.resource::<IdMap>().unwrap().get(name).unwrap();
        !world.has::<mirui::ui::Hidden>(e)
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
