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
