use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock};
use mirui::ui::{IdMap, Style};
use mirvm::runtime::VmLocalComponents;
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[path = "fixtures/animate_parity.rs"]
mod native;
#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

fn compile() -> Module {
    let source = include_str!("fixtures/animate_parity.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    Module::from_mrvm(compiled.mrvm_bytes).unwrap()
}

fn named(world: &mirui::ecs::World, name: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(name).unwrap()
}

#[test]
fn native_and_vm_advance_render_and_retire_together() {
    let module = compile();
    for install in [false, true] {
        let mut aot = App::headless(48, 16);
        aot.with_default_systems();
        aot.add_resource(MonoClock::manual(0));
        let root = aot.spawn_root().id();
        aot.compose(root, native::panel());
        if install {
            aot.install(native::setup);
        } else {
            aot.add_system(native::PulseX::system());
        }

        let mut vm = App::headless(48, 16);
        vm.with_default_systems();
        vm.add_resource(MonoClock::manual(0));
        let root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
        if install {
            vm.install_module(id).unwrap();
        } else {
            let sys = vm.module_system((id, "PulseX")).unwrap();
            vm.add_system(sys);
        }

        let vm_finite = named(&vm.world, "finite");
        let slot = vm
            .world
            .get::<VmLocalComponents>(vm_finite)
            .unwrap()
            .get(id, 0)
            .unwrap()
            .fields
            .as_slice()[0]
            .data;
        for ms in (10..=160).step_by(10) {
            for world in [&mut aot.world, &mut vm.world] {
                world
                    .resource_mut::<MonoClock>()
                    .unwrap()
                    .set_ns(ms * 1_000_000);
            }
            aot.step();
            vm.step();
            for name in ["finite", "ping", "loop"] {
                let native = named(&aot.world, name);
                let dynamic = named(&vm.world, name);
                let aot_style = aot.world.get::<Style>(native).unwrap();
                let vm_style = vm.world.get::<Style>(dynamic).unwrap();
                assert_eq!(
                    aot_style.layout.width, vm_style.layout.width,
                    "{name} at {ms}"
                );
                assert_eq!(
                    aot.world.has::<native::PulseX>(native),
                    vm.world
                        .get::<VmLocalComponents>(dynamic)
                        .unwrap()
                        .get(id, 0)
                        .is_some()
                );
            }

            let aot_snapshot = aot.snapshot().unwrap().unwrap();
            let vm_snapshot = vm.snapshot().unwrap().unwrap();
            let aot_frame = aot_snapshot.read_pixels().unwrap();
            let vm_frame = vm_snapshot.read_pixels().unwrap();
            for y in 0..16 {
                for x in 0..48 {
                    assert_eq!(
                        aot_frame.get_pixel(x, y),
                        vm_frame.get_pixel(x, y),
                        "pixel ({x}, {y}) at {ms}"
                    );
                }
            }
        }

        assert!(!aot.world.has::<native::PulseX>(named(&aot.world, "finite")));
        VmRuntime::mount(&mut vm.world, root, id, "spring", &[]).unwrap();
        let spring = named(&vm.world, "spring");
        let motion_index = |world: &mirui::ecs::World, entity| {
            world
                .get::<VmLocalComponents>(entity)
                .unwrap()
                .get(id, 0)
                .unwrap()
                .fields
                .as_slice()[0]
                .data
        };
        assert_eq!(motion_index(&vm.world, spring), slot);
        mirui::ui::despawn_subtree(&mut vm.world, spring);
        VmRuntime::mount(&mut vm.world, root, id, "spring", &[]).unwrap();
        assert_eq!(motion_index(&vm.world, named(&vm.world, "spring")), slot);

        let root_native = aot.world.resource::<mirui::ui::WidgetRoot>().unwrap().0;
        aot.compose(root_native, native::spring_preset());
        VmRuntime::mount(&mut vm.world, root, id, "spring_preset", &[]).unwrap();
        for _ in 0..16 {
            for world in [&mut aot.world, &mut vm.world] {
                world.resource_mut::<MonoClock>().unwrap().advance_ms(10);
            }
            aot.step();
            vm.step();
            let width = |world: &mirui::ecs::World| {
                world
                    .get::<Style>(named(world, "preset"))
                    .unwrap()
                    .layout
                    .width
            };
            assert_eq!(width(&aot.world), width(&vm.world));
        }

        let allocations = tracking_allocator::tracked_allocations(|| {
            for _ in 0..20 {
                vm.systems.run_all(&mut vm.world).unwrap();
            }
        });
        assert_eq!(allocations, 0);
        assert!(vm.unload_module(id));

        let next = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, root, next, "spring", &[]).unwrap();
        assert!(
            vm.world
                .get::<VmLocalComponents>(named(&vm.world, "spring"))
                .unwrap()
                .get(next, 0)
                .unwrap()
                .fields
                .as_slice()[0]
                .data
                <= 3
        );
    }
}

#[test]
fn compiler_rejects_vm_only_animation_syntax() {
    for (role, expected) in [
        (
            "res!(DeltaTimeMs)",
            "`res!` is not available in `#[animate]`",
        ),
        ("query!(Style)", "`query!` is not available in `#[animate]`"),
        ("i32", "animate parameters must use"),
    ] {
        let source = format!(
            "#[animate(component = Pulse, export)] fn pulse(value: motion!(), other: {role}) {{}}"
        );
        let Err(error) = Compiler::new().compile_str(&source) else {
            panic!("accepted animate parameter {role}");
        };
        assert!(error.to_string().contains(expected), "{error}");
    }

    let source = include_str!("fixtures/animate_parity.rs").replace("PlayMode::Once,", "");
    let Err(error) = Compiler::new().compile_str(&source) else {
        panic!("accepted four-argument Tween::new");
    };
    assert!(
        error
            .to_string()
            .contains("Tween::new requires five arguments"),
        "{error}"
    );
}
