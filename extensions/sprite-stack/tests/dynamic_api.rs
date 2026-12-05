//! The authoring API a game drives from a dynamic module: each module under
//! `tests/dynamic/` is compiled by rustc into this test and by `mircc` into
//! VM bytecode, and `probe()` must return the same value both ways.

use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirui_sprite_stack::SpriteStackApi;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

#[path = "dynamic/camera.rs"]
mod camera;

/// Compile `file` (under `tests/dynamic/`) and run its `probe` in the VM.
fn run_probe(file: &str) -> i32 {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/dynamic")
        .join(file);
    let apis = new_pipeline::catalog_apis(&[SpriteStackApi::description()]);
    let program =
        new_pipeline::program(&Input::File(&path), &apis).unwrap_or_else(|e| panic!("{file}: {e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{file}: {e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .expect("probe");
    let mut builder = ModuleBuilder::new().with_module_name("dynamic");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    let runtime = VmRuntime::new()
        .with_native_api::<SpriteStackApi>()
        .unwrap();
    app.world.insert_resource(runtime);
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).unwrap();
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out)
        .unwrap_or_else(|e| panic!("{file}: trap {e:?}"));
    out[0].data as i32
}

#[test]
fn camera_and_resolution_values() {
    assert_eq!(run_probe("camera.rs"), camera::probe());
}
