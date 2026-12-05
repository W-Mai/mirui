//! The same `#[system]` source run as native Rust and, compiled by the
//! typed pipeline, in the VM: query loops over local components, a
//! `model!` parameter.

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::Entity;
use mirui::ui::IdMap;
use mirvm::runtime::VmLocalComponents;
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};

#[path = "fixtures/typed_system_parity.rs"]
mod native;

const SOURCE: &str = include_str!("fixtures/typed_system_parity.rs");

fn entity(world: &mirui::ecs::World, name: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(name).unwrap()
}

#[test]
fn systems_run_alike_natively_and_in_the_vm() {
    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();

    let mut aot = App::headless(40, 28);
    aot.with_default_widgets();
    let root = aot.spawn_root().id();
    let tally = aot.add_model(native::Tally::new()).finish();
    aot.compose(root, native::panel());
    aot.add_system(native::step::system());
    aot.add_system(native::feed::system(tally.clone()));
    aot.add_system(native::mark::system());

    let mut vm = App::headless(40, 28);
    vm.with_default_widgets();
    let root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Tally").unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
    for spec in [
        vm.module_system((id, "step")),
        vm.module_system((id, "feed", slot)),
        vm.module_system((id, "mark")),
    ] {
        let system = spec.unwrap();
        vm.add_system(system);
    }

    for frame in 0..8 {
        aot.step();
        vm.step();
        for name in ["a", "b", "c"] {
            let spin = aot
                .world
                .get::<native::Spin>(entity(&aot.world, name))
                .unwrap();
            let expected = [
                Val::i32(spin.turns),
                Val::fixed(spin.rate),
                Val::bool(spin.active),
            ];
            let fields = vm
                .world
                .get::<VmLocalComponents>(entity(&vm.world, name))
                .unwrap()
                .get(id, 0)
                .unwrap()
                .fields
                .as_slice()
                .to_vec();
            assert_eq!(fields, expected, "frame {frame}, {name}");
        }
        assert_eq!(
            vm.read_model_field(slot, "total").unwrap(),
            Val::i32(tally.total()),
            "frame {frame}"
        );
        assert_eq!(
            vm.read_model_field(slot, "calls").unwrap(),
            Val::u32(tally.calls()),
            "frame {frame}"
        );
    }
    assert!(tally.high(), "the run reaches the early return");
    assert_eq!(tally.calls(), 5, "the run reaches the guard");
}
