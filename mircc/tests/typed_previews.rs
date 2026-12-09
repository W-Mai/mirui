use mircc::Compiler;
use mirui::prelude::*;
use mirvm::format::{ExportKind, VerifyLimits, verify_module};
use mirvm::{MirvmAppExt, Module, ModuleMeta, ModulePackage, VmRuntime};

const PREVIEW_SRC: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model(export)]
pub struct Counter {
    #[observe]
    pub count: i32,
}

#[model]
impl Counter {
    pub fn new() -> Self {
        Self { count: 10 }
    }

    pub fn inc(&mut self) {
        self.count += 1;
    }
}

#[compose(export)]
pub fn panel(counter: model!(Counter)) -> Entity {
    ui! {
        Column (id: "root", width: Dimension::FULL, height: Dimension::FULL, padding: Padding::all(10), gap: 8) {
            Text (id: "label", capacity: 32, ${ format_args!("Count: {}", counter.count()) })
            Button (id: "inc_btn", width: 100, height: 32, text: "+1") on Tap {
                counter.inc();
            }
        }
    }
}

#[preview(name = "Counter · Light", size = (240, 160), theme = "light")]
#[preview(name = "Counter · Dark Wide", size = (420, 160), theme = "dark", locale = "zh-CN")]
pub fn counter_preview(counter: model!(Counter)) -> Entity {
    ui! { panel(counter) }
}
"#;

#[test]
fn compiles_stacked_previews_sharing_one_function_and_mounts_in_vm() {
    let compiled = Compiler::new()
        .with_module_name("demo")
        .compile_str(PREVIEW_SRC)
        .expect("compile preview module");

    assert_eq!(compiled.summary.previews.len(), 2);
    assert_eq!(compiled.summary.previews[0].name, "Counter · Light");
    assert_eq!(compiled.summary.previews[0].fn_name, "counter_preview");
    assert_eq!(
        (
            compiled.summary.previews[0].width,
            compiled.summary.previews[0].height
        ),
        (240, 160)
    );
    assert_eq!(compiled.summary.previews[0].theme.as_deref(), Some("light"));
    assert_eq!(compiled.summary.previews[1].name, "Counter · Dark Wide");
    assert_eq!(
        compiled.summary.previews[1].locale.as_deref(),
        Some("zh-CN")
    );
    // Stacked variants share one compiled function index (zero bytecode duplication).
    assert_eq!(
        compiled.summary.previews[0].fn_idx,
        compiled.summary.previews[1].fn_idx
    );

    let view = verify_module(&compiled.mrvm_bytes, &VerifyLimits::default()).expect("verify mrvm");
    assert_eq!(view.preview_count(), 2);
    let preview_exports: Vec<_> = (0..view.export_count())
        .filter_map(|i| view.get_export(i))
        .filter(|e| e.kind == ExportKind::Preview)
        .collect();
    assert_eq!(preview_exports.len(), 1);

    let meta = ModuleMeta::from_view(view);
    assert!(meta.has_ui());
    assert_eq!(meta.previews.len(), 2);
    assert_eq!(meta.previews[0].name, "Counter · Light");

    let disasm = view.disassemble();
    assert!(disasm.contains("counter_preview"));

    // Package into .mirx, load into live VmRuntime, mount the #[preview], and interact!
    let mirx_bytes = ModulePackage::new(compiled.mrvm_bytes)
        .encode_mirx()
        .expect("encode mirx");
    let mut app = App::headless(240, 160);
    app.add_resource(MonoClock::manual(0));
    app.with_default_widgets().with_default_systems();
    let module = Module::from_mirx(mirx_bytes).expect("parse mirx module");
    let handle = app.load_module(&module).expect("load module");

    let previews = handle.previews();
    assert_eq!(previews.len(), 2);
    assert_eq!(previews[0].fn_name, "counter_preview");

    let root = app.spawn_root().id();
    app.compose(root, handle.mount("counter_preview"));
    app.step();

    let label = app.find_by_id("label").expect("mounted label");
    assert_eq!(app.text_of(label).as_deref(), Some("Count: 10"));

    app.run_timeline(SimTimeline::new(vec![
        SimAction::tap_center().on("inc_btn"),
    ]));
    assert_eq!(app.text_of(label).as_deref(), Some("Count: 11"));

    let rt_previews = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_previews(handle.id());
    assert_eq!(rt_previews.len(), 2);
}

#[test]
fn strip_previews_removes_preview_functions_and_metadata() {
    let with_previews = Compiler::new()
        .with_module_name("demo")
        .compile_str(PREVIEW_SRC)
        .expect("compile with previews");
    let stripped = Compiler::new()
        .with_module_name("demo")
        .with_strip_previews(true)
        .compile_str(PREVIEW_SRC)
        .expect("compile stripped");

    assert_eq!(stripped.summary.previews.len(), 0);
    let view = verify_module(&stripped.mrvm_bytes, &VerifyLimits::default()).expect("verify");
    assert_eq!(view.preview_count(), 0);
    assert!(
        stripped.mrvm_bytes.len() < with_previews.mrvm_bytes.len(),
        "stripped ({}) should be smaller than with_previews ({})",
        stripped.mrvm_bytes.len(),
        with_previews.mrvm_bytes.len()
    );
}

#[test]
fn discover_previews_handles_valid_and_mid_edit_broken_syntax() {
    let found = mircc::discover_previews_in_str("demo.rs", PREVIEW_SRC);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].fn_name, "counter_preview");
    assert_eq!(found[0].name, "Counter · Light");
    assert_eq!((found[0].width, found[0].height), (240, 160));
    assert_eq!(found[1].locale.as_deref(), Some("zh-CN"));

    // Mid-edit broken syntax later in the file should still discover previews cleanly!
    let broken = format!("{PREVIEW_SRC}\nfn unfinished(x: ");
    let fallback = mircc::discover_previews_in_str("demo.rs", &broken);
    assert_eq!(fallback.len(), 2);
    assert_eq!(fallback[0].name, "Counter · Light");
    assert_eq!(fallback[1].name, "Counter · Dark Wide");
}

#[test]
fn structured_diagnostics_reports_line_col_and_code() {
    let bad_src = r#"
use mirui::prelude::*;

#[compose(export)]
pub fn panel() -> Entity {
    let x: i32 = "not_an_int";
    ui! { Column() {} }
}
"#;
    let err = Compiler::new()
        .compile_str(bad_src)
        .expect_err("type mismatch must fail");
    let diags = err.structured_diagnostics();
    assert!(!diags.is_empty());
    assert!(diags[0].line >= 5, "unexpected line: {:?}", diags[0]);
    assert!(!diags[0].message.is_empty());
}
