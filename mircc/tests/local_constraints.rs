//! A widget implemented inside the module has no native property thunk.
use mircc::Compiler;
use mirui::core::reactive::flush_signal_dirty;
use mirui::prelude::*;
use mirvm::{Module, ModulePackage, Val, VmRuntime, runtime::MirvmAppExt};

const SOURCE: &str = r#"
use mirui::prelude::*;

#[component]
#[derive(Clone, Copy, Default)]
pub struct Meter {
    #[property(layout, constrain = Self::limit(cap, level))]
    pub level: i32,
    #[property]
    pub cap: i32,
    #[property(constrain = Self::limit(cap, other))]
    pub other: i32,
}

impl Meter {
    fn limit(cap: i32, request: i32) -> i32 {
        if request < cap { request } else { cap }
    }
}

#[model] pub struct Mode {
    #[observe] pub cap: i32,
    #[observe] pub level: i32,
}
#[model] impl Mode {
    pub fn new() -> Self {Self {cap: 50, level: 80}}
    pub fn widen(&mut self) {self.cap = 100;}
    pub fn narrow(&mut self) {self.level = 70; self.cap = 30;}
}
#[compose(export)] pub fn panel(m: model!(Mode)) {
    ui! {Column{
        Meter(id:"a",level:$ m.level(), cap:$ m.cap(),other:90)
        Meter(id:"b",cap:$ m.cap(),level:$ m.level(),other:90)
        Meter(id:"c",level:80,cap:$ m.cap(),other:$ m.level())
        Meter(id:"d",level:80,cap:60,other:25)
        View(id:"attachment")[Meter {level: 40, cap: 15, other: 3}]
    }}
}
"#;

#[test]
fn local_widget_uses_each_requested_value_and_the_same_final_cap() {
    let output = Compiler::new().compile_str(SOURCE).unwrap();
    let bytes = ModulePackage::new(output.mrvm_bytes).encode_mirx().unwrap();
    let module = Module::from_mirx(bytes).unwrap();
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let mid = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, mid, "panel", &[]).unwrap();
    let slot = app.module_model_slot(mid, "Mode").unwrap();
    for (action, cap, bound, initial) in [
        ("", 50, 50, 50),
        ("widen", 100, 80, 50),
        ("narrow", 30, 30, 30),
        ("widen", 100, 70, 30),
    ] {
        if !action.is_empty() {
            app.call_model_method(mid, slot, action, &[]).unwrap();
            flush_signal_dirty(&mut app.world);
        }
        for (id, expected) in [
            ("a", [bound, cap, initial]),
            ("b", [bound, cap, initial]),
            ("c", [initial, cap, bound]),
            ("d", [60, 60, 25]),
            ("attachment", [15, 15, 3]),
        ] {
            let entity = app.find_by_id(id).unwrap();
            let fields = VmRuntime::local_component_fields(&app.world, entity, mid, 0).unwrap();
            assert_eq!(fields, expected.map(Val::i32), "{id} after {action}");
        }
    }
}

#[test]
fn invalid_local_constraints_are_diagnosed() {
    let source = SOURCE.replace("Self::limit(cap, level)", "Self::limit(typo, level)");
    let error = Compiler::new()
        .compile_str(&source)
        .expect_err("unknown constraint input");
    assert!(error.to_string().contains("typo"), "{error}");
}

#[test]
fn chained_fields_read_effective_values_before_publishing_the_row() {
    // Declaration and authored order both put the final consumer first.
    let source = SOURCE
        .replace("Self::limit(cap, level)", "Self::limit(other, level)")
        .replace("other:90", "other:$ m.level()")
        .replace("level:$ m.level()", "level:$ m.level()+10");
    let output = Compiler::new().compile_str(&source).unwrap();
    let module =
        Module::from_mirx(ModulePackage::new(output.mrvm_bytes).encode_mirx().unwrap()).unwrap();
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let mid = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, mid, "panel", &[]).unwrap();
    let slot = app.module_model_slot(mid, "Mode").unwrap();
    for (action, expected) in [
        ("", [50, 50, 50]),
        ("widen", [80, 100, 80]),
        ("narrow", [30, 30, 30]),
        ("widen", [70, 100, 70]),
    ] {
        if !action.is_empty() {
            app.call_model_method(mid, slot, action, &[]).unwrap();
            flush_signal_dirty(&mut app.world);
        }
        for id in ["a", "b"] {
            let entity = app.find_by_id(id).unwrap();
            let row = VmRuntime::local_component_fields(&app.world, entity, mid, 0).unwrap();
            assert_eq!(row, expected.map(Val::i32), "{id} after {action}");
        }
    }
    let cycle = source.replace("Self::limit(cap, other)", "Self::limit(level, other)");
    let error = Compiler::new().compile_str(&cycle).expect_err("cycle");
    assert!(
        error.to_string().contains("level -> other -> level"),
        "{error}"
    );
}
