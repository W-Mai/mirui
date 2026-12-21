//! A module-local component holding a described `Motion`: inserted by a
//! typed system, stepped in place every frame with `step_motion` and
//! removed when done, as native code does, with the frame time read through
//! `res!(optional ..)`; a VM frame that only steps the motions allocates
//! nothing.

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::ui::{IdMap, Style};
use mirvm::format::{Inst, Op};
use mirvm::runtime::local_component;
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[path = "../fixtures/typed_motion_component.rs"]
mod native;
use mirui_test_support::alloc_track as tracking_allocator;

const SOURCE: &str = include_str!("../fixtures/typed_motion_component.rs");

fn entity(world: &mirui::ecs::World, name: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(name).unwrap()
}

#[test]
fn motions_in_components_step_and_retire_like_native() {
    let out = Compiler::new()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    // The typed pipeline compiled `pulse`: the frame time is read through
    // the resource's described optional read, not the built-in read.
    let view = module.view().unwrap();
    let header = view
        .get_function(view.find_function("pulse").unwrap())
        .unwrap();
    let ops: Vec<Op> = view
        .function_code(header)
        .unwrap()
        .chunks_exact(4)
        .filter_map(|bytes| Inst::from_bytes(bytes.try_into().unwrap()))
        .map(|inst| inst.op)
        .collect();
    assert!(ops.contains(&Op::NativeCall));
    // `panel`, `id:`s included, is typed too: its rows are found by name.
    assert!(view.find_function("panel#spawn").is_some());

    let mut aot = App::builder(mirui::surface::framebuf::FramebufSurface::headless(40, 16))
        .without_default_systems()
        .without_clock()
        .build();
    let root = aot.spawn_root().id();
    aot.compose(root, native::panel());
    aot.add_system(native::start::system());
    aot.add_system(native::pulse::system());

    let mut vm = App::builder(mirui::surface::framebuf::FramebufSurface::headless(40, 16))
        .without_default_systems()
        .without_clock()
        .build();
    let root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
    for name in ["start", "pulse"] {
        let system = vm.module_system((id, name)).unwrap();
        vm.add_system(system);
    }
    // Local component ids follow declaration order: Seed, Started, Pulse.
    let pulse_id = 2;

    let names = ["tween", "spring"];
    let aot_rows = names.map(|n| entity(&aot.world, n));
    let vm_rows = names.map(|n| entity(&vm.world, n));
    let mut retired = [false; 2];
    let mut stepped_frames = 0;
    let mut had = [false; 2];
    for frame in 0..40u32 {
        // Every third frame runs without the resource: the optional read
        // gives `None` and the system falls back to 16 ms.
        for world in [&mut aot.world, &mut vm.world] {
            if frame % 3 == 2 {
                world.remove_resource::<DeltaTimeMs>();
            } else {
                world.insert_resource(DeltaTimeMs(10));
            }
        }
        aot.step();
        let allocations = tracking_allocator::tracked_allocations(|| {
            vm.step();
        });
        let has = aot_rows.map(|e| aot.world.has::<native::Pulse>(e));
        // A frame that inserts or retires a motion changes the world; one
        // that only steps them allocates nothing.
        if frame > 1 && has == had && has.contains(&true) {
            assert_eq!(allocations, 0, "VM frame {frame} allocates");
            stepped_frames += 1;
        }
        had = has;
        for (i, name) in names.into_iter().enumerate() {
            let width = |world: &mirui::ecs::World, e| world.get::<Style>(e).unwrap().layout.width;
            assert_eq!(
                width(&aot.world, aot_rows[i]),
                width(&vm.world, vm_rows[i]),
                "frame {frame}, {name}"
            );
            let native_has = aot.world.has::<native::Pulse>(aot_rows[i]);
            let vm_has = local_component(&vm.world, vm_rows[i], id, pulse_id).is_some();
            assert_eq!(native_has, vm_has, "frame {frame}, {name}");
            retired[i] |= frame > 0 && !native_has;
        }
    }
    assert_eq!(retired, [true, true], "both motions finish and retire");
    assert!(stepped_frames > 10, "{stepped_frames} frames only step");
}
