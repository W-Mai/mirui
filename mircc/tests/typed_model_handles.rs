//! Model handles held as values in typed code: a module component holding
//! a `model!(Board)`, a `&BoardHandle` parameter and result, and an owned
//! child's handle bound to a local, with mutating methods called through
//! each, as native code calls them on its handles.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

#[path = "fixtures/typed_model_handles.rs"]
mod native;

const SOURCE: &str = include_str!("fixtures/typed_model_handles.rs");

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let view = module.view().unwrap();
    assert!(
        view.find_function("panel#component").is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

#[test]
fn handles_held_as_values_reach_the_model_like_native() {
    let module = typed_module();
    for k in [0, 4] {
        let mut aot: Headless = App::headless(80, 40);
        aot.with_default_widgets().with_default_systems();
        let aot_root = aot.spawn_root().id();
        let board = aot.add_model(native::Board::new()).finish();
        aot.compose(aot_root, native::panel(board.clone(), k));
        aot.add_system(native::taps::system(board.clone()));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let slot = vm.module_model_slot(id, "Board").unwrap();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(k)]).unwrap();
        let system = vm.module_system((id, "taps", slot)).unwrap();
        vm.add_system(system);

        for frame in 0..10 {
            aot.step();
            vm.step();
            assert_eq!(
                dump_tree(&aot.world, aot_root),
                dump_tree(&vm.world, vm_root),
                "k {k}, frame {frame}"
            );
        }
    }
}
