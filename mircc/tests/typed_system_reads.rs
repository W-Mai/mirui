//! Reads the typed pipeline compiles as native code does: `com!` in the
//! `let` statements of a `#[compose]` (matched with `if let`, `let .. else`
//! and `.is_some()`), `res!(T)` read through a reference (`*r` is the
//! resource) and `res!(optional T)` as an option of one, and `&_` in a
//! query row. Rejections carry the meaning
//! native code gives them.

mod support;

use mircc::Compiler;
use mirui::anim::MotionPolicy;
use mirui::app::App;
use mirui::ecs::{DeltaTimeMs, Entity, World};
use mirui::input::event::focus::FocusState;
use mirui::ui::IdMap;
use mirvm::runtime::VmLocalComponents;
use mirvm::{MirvmAppExt, Val, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ecs::DeltaTimeMs;
    use mirui::input::event::focus::FocusState;

    #[component]
    pub struct Speed(pub Fixed);
    #[component]
    pub struct Mark;
    #[component]
    pub struct Out {
        pub count: u32,
        pub flag: bool,
    }

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column (id: "group") [Out { count: 0, flag: false }] {
                View (id: "fast", width: 4, height: 4) [Speed(Fixed::from_int(3)), Mark]
                View (id: "plain", width: 4, height: 4)
            }
        }
    }

    #[compose(export)]
    pub fn probe(target: Entity) -> Entity {
        let width = if let Some(speed) = com!(target, Speed) {
            speed.0 * Fixed::from_int(2)
        } else {
            Fixed::ONE
        };
        let marked = com!(target, Mark).is_some();
        let unmarked = com!(target, Mark).is_none();
        ui! {
            Column () {
                View (id: "probe", width: Dimension::Px(width), height: 2)
                Text (id: "marks", capacity: 16, "{} {}", marked, unmarked)
            }
        }
    }

    #[system(export)]
    pub fn read(
        dt: res!(DeltaTimeMs),
        motion: res!(MotionPolicy),
        focus: res!(optional FocusState),
        speeds: query!(Entity, Speed),
        out: query!(mut Out),
    ) {
        let mut count = 0u32;
        for (_, &_) in speeds {
            count += 1;
        }
        if *motion == MotionPolicy::Reduced {
            count += 10 * dt.0 as u32;
        }
        let mut flag = false;
        if let Some(state) = focus {
            flag = state.focused.is_some();
        }
        for o in out {
            o.count = count;
            o.flag = flag;
        }
    }
});

fn entity(world: &World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

#[test]
fn compose_component_reads_run_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    for target in ["fast", "plain"] {
        let mut native: Headless = App::headless(40, 20);
        native.with_default_widgets();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::panel());
        let native_target = entity(&native.world, target);
        native.compose(native_root, module::probe(native_target));

        let mut vm: Headless = App::headless(40, 20);
        vm.with_default_widgets();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
        let vm_target = entity(&vm.world, target);
        VmRuntime::mount(
            &mut vm.world,
            vm_root,
            id,
            "probe",
            &[Val::from_entity(vm_target)],
        )
        .unwrap();

        native.step();
        vm.step();
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{target}"
        );
    }
}

#[test]
fn resource_references_and_row_patterns_run_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    for (motion, focused) in [(MotionPolicy::Reduced, true), (MotionPolicy::Normal, false)] {
        let mut native: Headless = App::headless(40, 20);
        native.with_default_widgets();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::panel());

        let mut vm: Headless = App::headless(40, 20);
        vm.with_default_widgets();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

        for (app, root) in [(&mut native, native_root), (&mut vm, vm_root)] {
            app.world.insert_resource(DeltaTimeMs(3));
            app.world.insert_resource(motion);
            if focused {
                app.world.insert_resource(FocusState {
                    focused: Some(root),
                });
            }
        }
        native.add_system(module::read::system());
        native.step();
        VmRuntime::call_named(&mut vm.world, id, "read", &[]).unwrap();

        let out = native
            .world
            .get::<module::Out>(entity(&native.world, "group"))
            .unwrap();
        let (count, flag) = (out.count, out.flag);
        let group = entity(&vm.world, "group");
        let fields = vm
            .world
            .get::<VmLocalComponents>(group)
            .unwrap()
            .get(id, 2)
            .unwrap()
            .fields
            .as_slice()
            .to_vec();
        assert_eq!(fields[0], Val::u32(count), "{motion:?}");
        assert_eq!(fields[1], Val::bool(flag), "{motion:?}");
    }
}

#[test]
fn misplaced_reads_and_conflicting_access_are_rejected() {
    for (source, expected) in [
        (
            "fn read(e: Entity) -> bool { com!(e, Style).is_some() }",
            "help: match it there with `if let Some(c) = com!(entity, T)`",
        ),
        (
            "#[system] fn bad(a: query!(mut Style), b: query!(Style)) {}",
            "conflicting access to `Style`",
        ),
        (
            "#[system] fn bad(a: query!(Entity, mut Style)) { for (_, &_) in a {} }",
            "mismatched types: expected `&mut Style`, found `&_`",
        ),
        (
            "#[system] fn bad(m: res!(MotionPolicy)) { if m == MotionPolicy::Reduced {} }",
            "&MotionPolicy",
        ),
    ] {
        let Err(error) = Compiler::new().with_new_pipeline().compile_str(source) else {
            panic!("accepted {source}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{source}: {error}");
    }
}
