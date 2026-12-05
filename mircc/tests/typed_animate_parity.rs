//! `#[animate]` compiled by the typed pipeline: the motion component holds
//! its `Motion` as a plain value, attached by typed `[..]` lists, and an
//! `Animation`-order system steps each one in place, runs the body and
//! removes the component when the motion is done. Widths, presence and
//! pixels match native every frame; a VM frame that only steps motions
//! allocates nothing.

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock};
use mirui::ui::{Children, Style, WidgetRoot};
use mirvm::runtime::VmLocalComponents;
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[path = "fixtures/typed_animate.rs"]
mod native;
#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

fn compile() -> Module {
    let source = include_str!("fixtures/typed_animate.rs");
    let compiled = Compiler::new()
        .with_new_pipeline()
        .compile_str(source)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let view = module.view().unwrap();
    for name in [
        "__mirui_animate_system_apply_pulse",
        "__mirui_animate_system_grow",
        "panel#component",
    ] {
        assert!(
            view.find_function(name).is_some(),
            "the typed pipeline owns `{name}`"
        );
    }
    module
}

/// The widgets the test follows, by their place in the tree: the three of
/// `panel`'s row, then the `spring` and `spring_preset` roots once mounted.
// Module-local component ids: the declared `Reached`, then the motion
// components in declaration order.
const REACHED: u16 = 0;
const PULSE: u16 = 1;
const GROW: u16 = 2;

fn named(world: &mirui::ecs::World, name: &str) -> Entity {
    let root = world.resource::<WidgetRoot>().unwrap().0;
    let children = |e| world.get::<Children>(e).unwrap().0.clone();
    let top = children(root);
    match name {
        "grow" => children(top[0])[0],
        "finite" => children(top[0])[1],
        "ping" => children(top[0])[2],
        "loop" => children(top[0])[3],
        "spring" => top[1],
        "preset" => top[2],
        _ => unreachable!(),
    }
}

#[test]
fn typed_animations_advance_render_and_retire_like_native() {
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
            aot.add_system(native::GrowY::system());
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
            for name in ["PulseX", "GrowY"] {
                let sys = vm.module_system((id, name)).unwrap();
                vm.add_system(sys);
            }
        }

        let names = ["finite", "ping", "loop"];
        let mut had = [true; 3];
        let mut stepped_frames = 0;
        for ms in (10..=160).step_by(10) {
            for world in [&mut aot.world, &mut vm.world] {
                world
                    .resource_mut::<MonoClock>()
                    .unwrap()
                    .set_ns(ms * 1_000_000);
            }
            aot.step();
            let allocations = tracking_allocator::tracked_allocations(|| {
                vm.step();
            });
            let has = names.map(|name| aot.world.has::<native::PulseX>(named(&aot.world, name)));
            // After the first two frames (which warm the frame's own
            // buffers), a frame that only steps motions allocates nothing;
            // one that retires one stages its removal, as native does.
            if ms > 20 && has == had {
                assert_eq!(allocations, 0, "VM frame at {ms} allocates");
                stepped_frames += 1;
            }
            had = has;
            for name in names {
                let native = named(&aot.world, name);
                let dynamic = named(&vm.world, name);
                assert_eq!(
                    aot.world.get::<Style>(native).unwrap().layout.width,
                    vm.world.get::<Style>(dynamic).unwrap().layout.width,
                    "{name} at {ms}"
                );
                assert_eq!(
                    aot.world.has::<native::PulseX>(native),
                    vm.world
                        .get::<VmLocalComponents>(dynamic)
                        .is_some_and(|l| l.get(id, PULSE).is_some()),
                    "{name} at {ms}"
                );
            }
            // The second animation binds the entity and the commands.
            let (native_grow, vm_grow) = (named(&aot.world, "grow"), named(&vm.world, "grow"));
            assert_eq!(
                aot.world.get::<Style>(native_grow).unwrap().layout.height,
                vm.world.get::<Style>(vm_grow).unwrap().layout.height,
                "grow at {ms}"
            );
            let vm_local = vm.world.get::<VmLocalComponents>(vm_grow);
            assert_eq!(
                aot.world.has::<native::GrowY>(native_grow),
                vm_local.is_some_and(|l| l.get(id, GROW).is_some()),
                "grow at {ms}"
            );
            assert_eq!(
                aot.world.get::<native::Reached>(native_grow).map(|r| r.0),
                vm_local
                    .and_then(|l| l.get(id, REACHED))
                    .map(|r| r.fields.as_slice()[0].data as i32),
                "reached at {ms}"
            );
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

        let root_native = aot.world.resource::<WidgetRoot>().unwrap().0;
        aot.compose(root_native, native::spring());
        aot.compose(root_native, native::spring_preset());
        for compose in ["spring", "spring_preset"] {
            VmRuntime::mount(&mut vm.world, root, id, compose, &[]).unwrap();
        }
        let mut had = [true; 2];
        for frame in 0..120 {
            for world in [&mut aot.world, &mut vm.world] {
                world.resource_mut::<MonoClock>().unwrap().advance_ms(10);
            }
            aot.step();
            let allocations = tracking_allocator::tracked_allocations(|| {
                vm.step();
            });
            let has = ["spring", "preset"]
                .map(|name| aot.world.has::<native::PulseX>(named(&aot.world, name)));
            if frame > 1 && has == had {
                assert_eq!(allocations, 0, "VM spring frame {frame} allocates");
                stepped_frames += 1;
            }
            had = has;
            for name in ["spring", "preset"] {
                let width = |world: &mirui::ecs::World| {
                    world.get::<Style>(named(world, name)).unwrap().layout.width
                };
                assert_eq!(width(&aot.world), width(&vm.world), "{name}");
                assert_eq!(
                    aot.world.has::<native::PulseX>(named(&aot.world, name)),
                    vm.world
                        .get::<VmLocalComponents>(named(&vm.world, name))
                        .is_some_and(|l| l.get(id, PULSE).is_some()),
                    "{name}"
                );
            }
        }
        assert_eq!(had, [false, false], "the springs settle and retire");
        assert!(stepped_frames > 30, "{stepped_frames} frames only step");
    }
}

/// An animation body that returns early keeps the animation with the role
/// lowering, compose and all; the original fixture, `id:`s included, is
/// typed.
#[test]
fn early_returns_keep_the_animation_role_lowered() {
    let source = include_str!("fixtures/animate_parity.rs");
    let early = source.replace(
        "    style.layout.width = Dimension::Px(value);",
        "    if value < Fixed::ZERO {\n        return;\n    }\n    style.layout.width = Dimension::Px(value);",
    );
    assert_ne!(source, early);
    for (source, typed) in [(source, true), (early.as_str(), false)] {
        let compiled = Compiler::new()
            .with_new_pipeline()
            .compile_str(source)
            .unwrap_or_else(|e| panic!("{e}"));
        let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
        let view = module.view().unwrap();
        assert!(view.find_function("PulseX").is_some() != typed);
        assert_eq!(
            view.find_function("__mirui_animate_system_apply_pulse")
                .is_some(),
            typed
        );
    }
}

#[path = "fixtures/typed_animate_modules.rs"]
mod modules;

/// An animation declared in one module and attached by a compose of
/// another: both typed, stepping like native.
#[test]
fn an_animation_used_from_another_module_is_typed() {
    let compiled = Compiler::new()
        .with_new_pipeline()
        .compile_str(include_str!("fixtures/typed_animate_modules.rs"))
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let view = module.view().unwrap();
    assert!(
        view.find_function("motion::__mirui_animate_system_slide")
            .is_some()
    );

    let mut aot = App::headless(48, 16);
    aot.with_default_systems();
    aot.add_resource(MonoClock::manual(0));
    let root = aot.spawn_root().id();
    aot.compose(root, modules::view::panel());
    aot.install(modules::setup);

    let mut vm = App::headless(48, 16);
    vm.with_default_systems();
    vm.add_resource(MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "view::panel", &[]).unwrap();
    vm.install_module(id).unwrap();

    let slide = |world: &mirui::ecs::World| {
        world
            .resource::<mirui::ui::IdMap>()
            .unwrap()
            .get("slide")
            .unwrap()
    };
    for ms in (10..=140).step_by(10) {
        for world in [&mut aot.world, &mut vm.world] {
            world
                .resource_mut::<MonoClock>()
                .unwrap()
                .set_ns(ms * 1_000_000);
        }
        aot.step();
        vm.step();
        let (a, v) = (slide(&aot.world), slide(&vm.world));
        assert_eq!(
            aot.world.get::<Style>(a).unwrap().layout.width,
            vm.world.get::<Style>(v).unwrap().layout.width,
            "at {ms}"
        );
        assert_eq!(
            aot.world.has::<modules::motion::SlideX>(a),
            vm.world
                .get::<VmLocalComponents>(v)
                .is_some_and(|l| l.get(id, 0).is_some()),
            "at {ms}"
        );
    }
    assert!(!aot.world.has::<modules::motion::SlideX>(slide(&aot.world)));
}
