//! The same `#[system]` source run as native Rust and, compiled by the
//! typed pipeline, in the VM: query loops over local components, a
//! `model!` parameter, a described resource and commands on local
//! components.

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::ui::IdMap;
use mirvm::format::{Inst, Op};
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
    // The typed pipeline compiled the bodies: the resource is read through
    // its described callable, not the role lowering's built-in read.
    let view = module.view().unwrap();
    let ops = |name: &str| -> Vec<Op> {
        let header = view
            .get_function(view.find_function(name).unwrap())
            .unwrap();
        view.function_code(header)
            .unwrap()
            .chunks_exact(4)
            .filter_map(|bytes| Inst::from_bytes(bytes.try_into().unwrap()))
            .map(|inst| inst.op)
            .collect()
    };
    assert!(ops("age").contains(&Op::NativeCall));
    assert!(!ops("age").contains(&Op::ReadBuiltinRes));
    assert!(ops("tag").contains(&Op::CmdInsertLocalComp));

    let mut aot = App::headless(40, 28);
    aot.with_default_widgets();
    let root = aot.spawn_root().id();
    let tally = aot.add_model(native::Tally::new()).finish();
    aot.compose(root, native::panel());
    aot.add_system(native::step::system());
    aot.add_system(native::feed::system(tally.clone()));
    aot.add_system(native::mark::system());
    aot.add_system(native::age::system());
    aot.add_system(native::tag::system());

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
        vm.module_system((id, "age")),
        vm.module_system((id, "tag")),
    ] {
        let system = spec.unwrap();
        vm.add_system(system);
    }

    let names = ["a", "b", "c"];
    let aot_rows = names.map(|n| entity(&aot.world, n));
    let vm_rows = names.map(|n| entity(&vm.world, n));
    let mut despawned = false;
    for frame in 0..12 {
        aot.world.insert_resource(DeltaTimeMs(frame + 4));
        vm.world.insert_resource(DeltaTimeMs(frame + 4));
        aot.step();
        vm.step();
        for (i, name) in names.into_iter().enumerate() {
            let (aot_row, vm_row) = (aot_rows[i], vm_rows[i]);
            assert_eq!(
                aot.world.is_alive(aot_row),
                vm.world.is_alive(vm_row),
                "frame {frame}, {name}"
            );
            if !aot.world.is_alive(aot_row) {
                despawned = true;
                continue;
            }
            let local = |type_id: u16| {
                vm.world
                    .get::<VmLocalComponents>(vm_row)
                    .and_then(|l| l.get(id, type_id).map(|c| c.fields.as_slice().to_vec()))
            };
            assert_eq!(
                (
                    aot.world
                        .get::<native::Speed>(aot_row)
                        .map(|s| vec![Val::i32(s.0)]),
                    aot.world.has::<native::Mark>(aot_row),
                    aot.world
                        .get::<native::Age>(aot_row)
                        .map(|a| vec![Val::u32(a.0)]),
                ),
                (local(1), local(2).is_some(), local(3)),
                "frame {frame}, {name}"
            );
            let spin = aot.world.get::<native::Spin>(aot_row).unwrap();
            let expected = [
                Val::i32(spin.turns),
                Val::fixed(spin.rate),
                Val::bool(spin.active),
            ];
            assert_eq!(local(0), Some(expected.to_vec()), "frame {frame}, {name}");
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
    assert!(despawned, "the run reaches the despawn");
}
