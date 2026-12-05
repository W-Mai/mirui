//! `Vec::try_reserve` and `try_reserve_exact` fail where a module's heap
//! budget cannot hold the reservation, as a native reservation fails when
//! memory runs out, and leave the vector as it was.

use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmLimits, VmRuntime};
use mirvm::val::Val;

const SOURCE: &str = r#"
fn probe() -> i32 {
    let mut v: Vec<u8> = Vec::new();
    let mut r = 0;
    if v.try_reserve_exact(1_000_000).is_err() {
        r += 1;
    }
    if v.capacity() == 0 && v.is_empty() {
        r += 10;
    }
    if v.try_reserve(4).is_ok() {
        r += 100;
    }
    if v.capacity() >= 4 {
        r += 1000;
    }
    v.resize(4, 7);
    if v.len() == 4 && v[3] == 7 && v.capacity() == 4 {
        r += 10000;
    }
    r
}
"#;

#[test]
fn a_reservation_past_the_heap_budget_fails() {
    let apis = new_pipeline::catalog_apis(&[]);
    let input = Input::Text {
        path: std::path::Path::new("vec_reserve.rs"),
        text: SOURCE,
    };
    let program = new_pipeline::program(&input, &apis).unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name.ends_with("probe"))
        .expect("probe");
    let mut builder = ModuleBuilder::new().with_module_name("vec_reserve");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            heap_bytes: 1024,
            ..VmLimits::default()
        }));
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out).expect("call");
    assert_eq!(out[0].data as i32, 11111);
}
