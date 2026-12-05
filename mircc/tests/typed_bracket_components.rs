//! A typed `#[compose]` whose widgets carry `[..]` component lists: the
//! module's own components (one-value, unit, struct and multi-slot plain
//! fields) attached by the blueprint and written by a typed init
//! function, and a described component through its attach callable. The
//! systems reading them give the tree native gives, frame by frame.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::DeltaTimeMs;
use mirui::ui::{Children, IgnoreHitTest};
use mirvm::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

#[path = "fixtures/typed_bracket_components.rs"]
mod native;

const SOURCE: &str = include_str!("fixtures/typed_bracket_components.rs");

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#component")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

#[test]
fn bracket_components_attach_like_native() {
    let module = typed_module();
    for k in [0, 3] {
        let mut aot: Headless = App::headless(80, 40);
        aot.with_default_widgets().with_default_systems();
        let aot_root = aot.spawn_root().id();
        aot.compose(aot_root, native::panel(k));
        aot.add_system(native::seeded::system());
        aot.add_system(native::marked::system());
        aot.add_system(native::spanned::system());
        aot.add_system(native::step::system());

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(k)]).unwrap();
        for name in ["seeded", "marked", "spanned", "step"] {
            let system = vm.module_system((id, name)).unwrap();
            vm.add_system(system);
        }

        for frame in 0..12 {
            aot.world.insert_resource(DeltaTimeMs(10));
            vm.world.insert_resource(DeltaTimeMs(10));
            aot.step();
            vm.step();
            assert_eq!(
                dump_tree(&aot.world, aot_root),
                dump_tree(&vm.world, vm_root),
                "k {k}, frame {frame}"
            );
        }
        let ignored = |world: &mirui::ecs::World, root| {
            let row = world.get::<Children>(root).unwrap().0[0];
            world
                .get::<Children>(row)
                .unwrap()
                .0
                .iter()
                .map(|&e| world.has::<IgnoreHitTest>(e))
                .collect::<Vec<_>>()
        };
        assert_eq!(ignored(&vm.world, vm_root), [false, true, false]);
        assert_eq!(ignored(&aot.world, aot_root), ignored(&vm.world, vm_root));
    }
}
