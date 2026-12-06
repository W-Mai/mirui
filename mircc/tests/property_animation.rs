use mirui::anim::{AnimSlot, AnimValue, PropertyAnimationPool};
use mirui::ecs::MonoClock;
use mirui::prelude::*;
use mirui::ui::widgets::Text;
use mirvm::{Module, Val, VmRuntime};

macro_rules! fixture {
    ($($item:tt)*) => {
        #[mirui::module]
        mod native {
            $($item)*
        }
        const SOURCE: &str = stringify!($($item)*);
    };
}

fixture! {
    use mirui::prelude::*;
    use mirui::ui::widgets::{Button, Text, TransformOrigin};

    const CARD: StylePreset = style! {
        frame: (64, 40),
        border_radius: 4,
        scale: 1.0,
        animate: (bg_color = SNAPPY, border_radius = INTERACTIVE, scale = BOUNCY),
    };

    #[model(export)]
    pub struct State {
        #[observe]
        pub value: i32,
    }

    #[model]
    impl State {
        pub fn new() -> Self {
            Self { value: 0 }
        }

        pub fn set(&mut self, value: i32) {
            self.value = value;
        }
    }

    #[compose(export)]
    pub fn scene(state: model!(State)) -> Entity {
        let translation = Transition::spring(300, Fixed::from_ratio(38, 256));
        let smooth = animated!(SNAPPY, state.value());
        ui! {
            Column (frame: (180, 150), padding: 12, gap: 8) {
                View (
                    id: "card",
                    style: CARD,
                    bg_color: ${ if state.value() > 0 { ColorToken::Primary } else { ColorToken::Surface } },
                    border_radius: ${ if state.value() > 0 { 16 } else { 4 } },
                    translate: ${ if state.value() > 0 { (10, 3) } else { (0, 0) } },
                    scale: ${ if state.value() > 0 { 1.2 } else { 1.0 } },
                    rotate: ${ if state.value() > 0 { 15 } else { 0 } },
                    origin: TransformOrigin::CENTRE,
                    animate: (translate = translation, rotate = SNAPPY)
                )
                Text ("{:04}", id: "readout", capacity: 8, smooth.get())
                Text ("{:04}", id: "sibling", capacity: 8, smooth.get())
                Button (id: "snap", "Snap") on Tap(|_| {
                    without_animation(|| {
                        state.set(80);
                    });
                })
                Button (id: "animate", "Animate") on Tap(|_| {
                    with_transition(
                        Transition::tween(100, &mirui::anim::ease::LINEAR),
                        || {
                            state.set(50);
                        },
                    );
                })
            }
        }
    }
    #[compose(export)]
    pub fn retained(state: model!(State)) -> Entity {
        ui! {
            Column () {
                if ${ state.value() > 0 } {
                    scene (state)
                }
            }
        }
    }

}

fn pixels<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> Vec<u8> {
    app.snapshot()
        .unwrap()
        .unwrap()
        .pixels()
        .unwrap()
        .unwrap()
        .bytes()
        .to_vec()
}

fn readout(world: &mirui::ecs::World) -> i32 {
    let ids = world.resource::<mirui::ui::IdMap>().unwrap();
    let text = |name| {
        world
            .get::<Text>(ids.get(name).unwrap())
            .unwrap()
            .resolve(None)
            .parse::<i32>()
            .unwrap()
    };
    let displayed = text("readout");
    assert_eq!(displayed, text("sibling"));
    displayed
}

fn tick<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) {
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(16);
    app.step();
}

fn tap(world: &mut mirui::ecs::World, name: &str) {
    let target = world
        .resource::<mirui::ui::IdMap>()
        .unwrap()
        .get(name)
        .unwrap();
    let gesture = mirui::input::event::gesture::GestureEvent::Tap {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target,
    };
    mirui::__macro_support::dispatch_entity_gesture(world, &gesture, 0).unwrap();
}

/// The role lowering and the typed pipeline, which binds the
/// `animated!` signal in the value's own layout.
fn compilers() -> [mircc::Compiler; 2] {
    [
        mircc::Compiler::new(),
        mircc::Compiler::new().with_new_pipeline(),
    ]
}

#[test]
fn aot_and_vm_match_at_mount_midflight_and_settle() {
    for compiler in compilers() {
        aot_and_vm_match_at_mount_midflight_and_settle_with(&compiler);
    }
}

fn aot_and_vm_match_at_mount_midflight_and_settle_with(compiler: &mircc::Compiler) {
    let mut aot = App::headless(180, 150);
    aot.with_default_widgets().with_default_systems();
    aot.world.insert_resource(MonoClock::manual(0));
    let root = aot.spawn_root().id();
    let state = aot.add_model(native::State::new()).finish();
    aot.compose(root, native::scene(state.clone()));

    let mut vm = App::headless(180, 150);
    vm.with_default_widgets().with_default_systems();
    vm.world.insert_resource(MonoClock::manual(0));
    let root = vm.spawn_root().id();
    let compiled = compiler
        .compile_str(SOURCE)
        .expect("compile animated scene");
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let module_id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, module_id, "scene", &[]).unwrap();

    tick(&mut aot);
    tick(&mut vm);
    assert_eq!(pixels(&mut aot), pixels(&mut vm));
    assert_eq!(readout(&vm.world), 0);

    state.set(100);
    let state_slot = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(module_id, "State")
        .unwrap();
    VmRuntime::call_model_method(
        &mut vm.world,
        module_id,
        state_slot,
        "set",
        &[Val::i32(100)],
    )
    .unwrap();
    for frame in 1..=90 {
        tick(&mut aot);
        tick(&mut vm);
        if [3, 12, 90].contains(&frame) {
            assert_eq!(pixels(&mut aot), pixels(&mut vm), "frame {frame}");
            let shown = readout(&vm.world);
            if frame == 3 {
                assert!((1..100).contains(&shown), "frame {frame} displayed {shown}");
            }
        }
    }
    assert_eq!(readout(&vm.world), 100);

    let card = vm
        .world
        .resource::<mirui::ui::IdMap>()
        .unwrap()
        .get("card")
        .unwrap();
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&vm.world, card, AnimSlot::BorderRadius),
        Some(AnimValue::Fixed(Fixed::from_int(16))),
    );
    tap(&mut aot.world, "snap");
    tap(&mut vm.world, "snap");
    tick(&mut aot);
    tick(&mut vm);
    assert_eq!(readout(&aot.world), 80);
    assert_eq!(readout(&vm.world), 80);
    assert_eq!(pixels(&mut aot), pixels(&mut vm));

    tap(&mut aot.world, "animate");
    tap(&mut vm.world, "animate");
    for _ in 0..3 {
        tick(&mut aot);
        tick(&mut vm);
    }
    assert!((51..80).contains(&readout(&vm.world)));
    assert_eq!(pixels(&mut aot), pixels(&mut vm));

    aot.set_motion_policy(MotionPolicy::Reduced);
    vm.set_motion_policy(MotionPolicy::Reduced);
    tap(&mut aot.world, "snap");
    tap(&mut vm.world, "snap");
    tick(&mut aot);
    tick(&mut vm);
    tap(&mut aot.world, "animate");
    tap(&mut vm.world, "animate");
    tick(&mut aot);
    tick(&mut vm);
    assert_eq!(readout(&vm.world), 50);
    assert_eq!(pixels(&mut aot), pixels(&mut vm));

    VmRuntime::reload_module(&mut vm.world, module_id, &module).unwrap();
    tick(&mut vm);
    assert!(!vm.world.is_alive(card));
    assert_eq!(readout(&vm.world), 50);
    assert!(VmRuntime::unload(&mut vm.world, module_id));
    assert!(
        vm.world
            .get::<mirui::ui::Children>(root)
            .unwrap()
            .0
            .is_empty()
    );
}

#[test]
fn retained_vm_compose_snaps_projection_on_show_and_retires_on_unload() {
    for compiler in compilers() {
        retained_vm_compose_snaps_projection_on_show_and_retires_on_unload_with(&compiler);
    }
}

fn retained_vm_compose_snaps_projection_on_show_and_retires_on_unload_with(
    compiler: &mircc::Compiler,
) {
    let mut app = App::headless(180, 150);
    app.with_default_widgets().with_default_systems();
    app.world.insert_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let compiled = compiler.compile_str(SOURCE).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let module_id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, module_id, "retained", &[]).unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(module_id, "State")
        .unwrap();
    let target = |world: &mut mirui::ecs::World, value| {
        VmRuntime::call_model_method(world, module_id, slot, "set", &[Val::i32(value)]).unwrap();
    };

    tick(&mut app);
    assert_eq!(readout(&app.world), 0);
    target(&mut app.world, 100);
    tick(&mut app);
    assert_eq!(readout(&app.world), 100);

    target(&mut app.world, 60);
    for _ in 0..3 {
        tick(&mut app);
    }
    assert!((61..100).contains(&readout(&app.world)));

    target(&mut app.world, -1);
    tick(&mut app);
    target(&mut app.world, 40);
    tick(&mut app);
    assert_eq!(readout(&app.world), 40);

    target(&mut app.world, 90);
    tick(&mut app);
    let readout_entity = app
        .world
        .resource::<mirui::ui::IdMap>()
        .unwrap()
        .get("readout")
        .unwrap();
    let owner = app
        .world
        .get::<mirui::ui::Parent>(readout_entity)
        .unwrap()
        .0;
    assert!(
        app.world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(owner)
    );
    assert!(VmRuntime::unload(&mut app.world, module_id));
    assert!(!app.world.is_alive(owner));
    assert!(
        !app.world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(owner)
    );
}
