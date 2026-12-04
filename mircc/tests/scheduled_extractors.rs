use mircc::Compiler;
use mirui::app::App;
use mirui::core::timer::Timer;
use mirui::ecs::{DeltaTimeMs, Entity, MonoClock, SystemSlot};
use mirui::types::Fixed;
use mirui::ui::{Hidden, IdMap};
use mirvm::runtime::VmLocalComponents;
use mirvm::{MirvmAppExt, Module, Val, VmError, VmRuntime};

#[path = "fixtures/scheduled_parity.rs"]
mod native;
#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

#[mirui::component]
struct Driver;

#[mirui::view(component = Driver)]
fn driver() {}

fn compile(src: &str) -> Module {
    Module::from_mrvm(Compiler::new().compile_str(src).unwrap().mrvm_bytes).unwrap()
}

fn entity(world: &mirui::ecs::World, name: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(name).unwrap()
}

#[test]
fn identical_source_runs_in_native_and_dynamic_schedulers() {
    let module = compile(include_str!("fixtures/scheduled_parity.rs"));
    let mut aot = App::headless(40, 28);
    aot.with_default_systems();
    aot.add_resource(MonoClock::manual(0));
    let root = aot.spawn_root().id();
    let clock = aot.add_model(native::Clock::new()).finish();
    aot.compose(root, native::panel(clock.clone()));
    aot.add_system(native::spin::system());
    aot.add_system(native::spin::system());
    aot.add_timer(native::pulse::timer(clock.clone()));

    let mut vm = App::headless(40, 28);
    vm.with_default_systems();
    vm.add_resource(MonoClock::manual(0));
    let root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Clock").unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();
    let system = vm.module_system((id, "spin")).unwrap();
    assert_eq!(system.priority(), SystemSlot::Animation.priority());
    assert_eq!(system.name, "mirvm::system");
    vm.add_system(system);
    let system_in_view = vm.module_system((id, "spin")).unwrap();
    vm.with_widget(driver::view().with_systems([system_in_view]));
    let timer = vm.module_timer((id, "pulse", slot)).unwrap();
    vm.add_timer(timer);

    for (frame, ms) in [0, 32, 64, 96].into_iter().enumerate() {
        aot.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(ms * 1_000_000);
        vm.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(ms * 1_000_000);
        aot.step();
        vm.step();
        let aot_speed = aot
            .world
            .get::<native::Spin>(entity(&aot.world, "moving"))
            .unwrap()
            .speed;
        let vm_speed = vm
            .world
            .get::<VmLocalComponents>(entity(&vm.world, "moving"))
            .unwrap()
            .get(id, 0)
            .unwrap()
            .fields
            .as_slice()[0];
        assert_eq!(aot_speed, Fixed::from_int(3 + 2 * frame as i32));
        assert_eq!(vm_speed, Val::fixed(aot_speed));
        assert_eq!(clock.pulses(), frame as i32);
        assert_eq!(
            vm.read_model_field(slot, "pulses").unwrap(),
            Val::i32(clock.pulses())
        );
        let aot_frame = aot.snapshot().unwrap().unwrap();
        let vm_frame = vm.snapshot().unwrap().unwrap();
        let aot_pixels = aot_frame.read_pixels().unwrap();
        let vm_pixels = vm_frame.read_pixels().unwrap();
        for y in 0..28 {
            for x in 0..40 {
                assert_eq!(
                    aot_pixels.get_pixel(x, y),
                    vm_pixels.get_pixel(x, y),
                    "pixel at ({x}, {y})"
                );
            }
        }
    }
}

const LIFECYCLE: &str = r#"
    #[model(export)]
    struct Count { n: i32 }

    #[model]
    impl Count {
        fn add(&mut self, amount: i32) { self.n += amount; }
    }

    #[component]
    struct Spin { speed: Fixed }

    #[compose(export)]
    fn panel() {
        ui! {
            View (id: "moving") [
                Spin { speed: Fixed::ONE },
            ]
        }
    }

    #[system]
    fn private_system(c: model!(Count)) { c.add(1000); }

    #[timer(every = 1)]
    fn private_timer(c: model!(Count)) { c.add(1000); }

    #[system(export)]
    fn update(c: model!(Count), amount: i32, q: query!(Entity, Spin), cmd: commands!()) {
        for (e, _) in q {
            c.add(amount);
            cmd.insert(e, Hidden);
        }
    }

    #[timer(every = 1, export)]
    fn timer(c: model!(Count), amount: i32, e: entity!()) {
        let timer_entity = e; c.add(amount);
    }
"#;

#[test]
fn definitions_require_installation_and_extraction_validates_arguments() {
    let module = compile(LIFECYCLE);
    let mut app = App::headless(20, 20);
    app.with_default_systems();
    app.add_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    let slot = app.module_model_slot(id, "Count").unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    assert!(matches!(
        app.module_system((id, "private_system")),
        Err(VmError::FunctionNotFound)
    ));
    assert!(matches!(
        app.module_timer((id, "private_timer")),
        Err(VmError::FunctionNotFound)
    ));
    assert!(matches!(
        app.module_system((id, "timer")),
        Err(VmError::FunctionNotFound)
    ));
    assert!(matches!(
        app.module_timer((id, "update")),
        Err(VmError::FunctionNotFound)
    ));
    assert!(matches!(
        app.module_system((id, "update")),
        Err(VmError::TypeMismatch)
    ));
    assert!(matches!(
        app.module_system((id, "update", true)),
        Err(VmError::TypeMismatch)
    ));
    assert!(matches!(
        app.module_system((id, "update", mirvm::ModelSlotId(u32::MAX), 3)),
        Err(VmError::ModelSlotNotFound)
    ));
    let args = [Val::i32(3)];
    let system = app
        .module_system(((id, "update"), args.as_slice()))
        .unwrap();
    let timer = app.module_timer((id, "timer", 4)).unwrap();
    for ms in 0..3 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(ms * 1_000_000);
        app.step();
    }
    assert_eq!(module.meta().system_count, 2);
    assert_eq!(module.meta().timer_count, 2);
    assert!(!app.world.has_any_by_id(core::any::TypeId::of::<Timer>()));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(0));

    app.add_system(system);
    let timer_entity = app.add_timer(timer);
    for ms in 3..5 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(ms * 1_000_000);
        app.step();
    }
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(10));
    assert!(app.unload_module(id));
    assert!(!app.world.is_alive(timer_entity));
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .set_ns(5_000_000);
    app.step();
    assert!(!app.world.is_alive(timer_entity));
}

#[test]
fn reload_rebinds_and_recovers_after_a_trap_or_incompatible_export() {
    let mut app = App::headless(20, 20);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&compile(LIFECYCLE)).unwrap().id();
    let slot = app.module_model_slot(id, "Count").unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    let sys = app.module_system((id, "update", 2)).unwrap();
    app.add_system(sys);
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(2));

    let broken = LIFECYCLE.replace(
        "cmd.insert(e, Hidden);",
        "cmd.insert(e, Hidden); let result = 1 / (amount - amount);",
    );
    app.reload_module(id, &compile(&broken)).unwrap();
    let moving = entity(&app.world, "moving");
    app.systems.run_all(&mut app.world).unwrap();
    assert!(!app.world.has::<Hidden>(moving));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(4));
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(4));

    for source in [
        LIFECYCLE.replace("#[system(export)]", "#[system]"),
        LIFECYCLE
            .replace("amount: i32, q: query!", "amount: Fixed, q: query!")
            .replace("c.add(amount);", "c.add(1);"),
    ] {
        app.reload_module(id, &compile(&source)).unwrap();
        app.systems.run_all(&mut app.world).unwrap();
        assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(4));
    }
    let updated = LIFECYCLE
        .replace("#[system(export)]", "#[system(export, order = PreRender)]")
        .replace("c.add(amount);", "c.add(amount * 3);");
    app.reload_module(id, &compile(&updated)).unwrap();
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.module_model_slot(id, "Count"), Some(slot));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(10));
}

#[test]
fn token_extraction_and_timer_reload_update_the_installed_period() {
    let mut app = App::headless(20, 20);
    app.add_plugin(mirvm::ModuleResourcesPlugin::new().with_static("clock", compile(LIFECYCLE)));
    app.add_resource(MonoClock::manual(0));
    app.add_system(mirui::core::timer::timer_system::system());
    assert!(matches!(
        app.module_timer("missing::timer"),
        Err(VmError::ModuleNotFound)
    ));
    let timer = app.module_timer(("clock::timer", 1)).unwrap();
    app.add_timer(timer);
    let id = app.module("clock").unwrap().id();
    let slot = app.module_model_slot(id, "Count").unwrap();

    let step = |app: &mut App<_>, ms: u64| {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(ms * 1_000_000);
        app.systems.run_all(&mut app.world).unwrap();
    };
    step(&mut app, 0);
    step(&mut app, 1);
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(1));

    let broken = LIFECYCLE.replace(
        "let timer_entity = e; c.add(amount);",
        "let timer_entity = e; c.add(amount); let fail = 1 / (amount - amount);",
    );
    app.reload_module(id, &compile(&broken)).unwrap();
    step(&mut app, 2);
    step(&mut app, 3);
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(2));

    let updated = LIFECYCLE
        .replace("every = 1, export", "every = 9, export")
        .replace("c.add(amount);", "c.add(amount * 3);");
    app.reload_module(id, &compile(&updated)).unwrap();
    step(&mut app, 4);
    step(&mut app, 11);
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(2));
    step(&mut app, 12);
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(5));
    step(&mut app, 21);
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(8));
}

#[test]
fn enum_arguments_rebind_when_the_enum_id_moves_and_reject_changed_variants() {
    let source = r#"
        enum Mode { Idle, Active }
        #[model]
        struct Count { n: i32 }
        #[model]
        impl Count {
            fn add(&mut self, amount: i32) { self.n += amount; }
        }
        #[system(export)]
        fn count(c: model!(Count), mode: Mode, enabled: bool, amount: i32) {
            if enabled && mode == Mode::Active { c.add(amount); }
        }
    "#;
    let mut app = App::headless(20, 20);
    let id = app.load_module(&compile(source)).unwrap().id();
    let slot = app.module_model_slot(id, "Count").unwrap();
    let system = app
        .module_system((id, "count", slot, Val::enum_val(0, 1), true, 2))
        .unwrap();
    app.add_system(system);
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(2));

    let shifted = compile(&format!("enum Unrelated {{ Value }}\n{source}"));
    app.reload_module(id, &shifted).unwrap();
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(4));

    let changed = compile(&source.replace("Idle, Active", "Active, Idle"));
    app.reload_module(id, &changed).unwrap();
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(4));
}

#[test]
fn warmed_active_system_and_timer_and_idle_system_allocate_nothing() {
    let module = compile(
        r#"
        #[component]
        struct Spin { speed: Fixed }
        #[component]
        struct Mark;
        #[component]
        struct Absent;
        #[compose(export)]
        fn panel() {
            ui! {
                View () [
                    Spin { speed: Fixed::ONE },
                    Mark,
                ]
            }
        }
        #[system(export)]
        fn update(q: query!(Entity, mut Spin), c: commands!(), dt: res!(DeltaTimeMs)) {
            for (e, mut row) in q.iter_mut() {
                row.speed += Fixed::from_int(dt.0 as i32);
                c.insert(e, Mark);
            }
        }
        #[system(export)]
        fn idle(q: query!(Absent)) {
            for _ in q {
                let impossible = 1 / 0;
            }
        }
        #[system(export)]
        fn bump(q: query!(Entity, mut Spin), c: commands!()) {
            for (e, mut row) in q.iter_mut() {
                row.speed += Fixed::ONE;
                c.insert(e, Mark);
            }
        }
        #[model(export)]
        struct Beat { n: i32 }
        #[model]
        impl Beat {
            fn tick(&mut self) { self.n += 1; }
        }
        #[timer(every = 1, export)]
        fn repeat(beat: model!(Beat)) {
            beat.tick();
        }
    "#,
    );
    let mut app = App::headless(20, 20);
    app.with_default_widgets();
    app.add_resource(MonoClock::manual(0));
    app.add_resource(DeltaTimeMs(1));
    let root = app.spawn_root().id();
    let hud = app.load_module(&module).unwrap();
    let id = hud.id();
    app.compose(root, hud.mount("panel"));
    app.add_system(hud.system("update").unwrap());
    app.add_system(hud.system("bump").unwrap());
    let mut idle_scheduler = mirui::ecs::SystemScheduler::new();
    idle_scheduler.add(hud.system("idle").unwrap());
    app.add_system(mirui::core::timer::timer_system::system());
    let timer = hud.timer("repeat").unwrap();
    app.add_timer(timer);
    let mut tick = |ms| {
        app.world.resource_mut::<MonoClock>().unwrap().set_ns(ms);
        app.systems.run_all(&mut app.world).unwrap();
    };
    for i in 0..4 {
        tick(i * 1_000_000);
    }
    assert_eq!(
        tracking_allocator::tracked_allocations(|| {
            for i in 4..24 {
                tick(i * 1_000_000);
            }
        }),
        0
    );
    let index = app
        .world
        .resource::<mirvm::runtime::VmComponentIndex>()
        .unwrap();
    let active = index.entities(id, 0)[0];
    let spin = app.world.get::<VmLocalComponents>(active).unwrap();
    assert_eq!(
        spin.get(id, 0).unwrap().fields.as_slice(),
        &[Val::fixed(Fixed::from_int(49))]
    );
    assert_eq!(
        tracking_allocator::tracked_allocations(|| {
            for _ in 0..20 {
                idle_scheduler.run_all(&mut app.world).unwrap();
            }
        }),
        0
    );
}

#[test]
fn warmed_managed_module_polling_allocates_nothing() {
    use mirui::app::{RendererFactory, plugin::Plugin};
    use mirui::surface::Surface;
    use mirvm::ModuleResourcesPlugin;

    fn tick<B: Surface, F: RendererFactory<B>>(
        plugin: &mut ModuleResourcesPlugin,
        app: &mut App<B, F>,
    ) {
        Plugin::<B, F>::on_tick(plugin, &mut app.world);
    }

    let module = compile("#[system(export)] fn frame() {}");
    let mut app = App::headless(20, 20);
    let mut plugin = ModuleResourcesPlugin::new()
        .with_static("hud", module)
        .on_sync(|_| {});
    plugin.build(&mut app);
    let hud = app.module("hud").unwrap();
    app.add_system(hud.system("frame").unwrap());
    tick(&mut plugin, &mut app);
    let allocated = tracking_allocator::tracked_allocations(|| {
        for _ in 0..20 {
            tick(&mut plugin, &mut app);
        }
    });
    assert_eq!(allocated, 0);
}

#[test]
fn install_handle_tuples_capture_install_arguments() {
    let module = compile(
        r#"
        #[model(export)]
        struct Count { n: i32 }
        #[model]
        impl Count {
            fn add(&mut self, value: i32) { self.n += value; }
        }
        #[system]
        fn add(count: model!(Count), amount: i32) { count.add(amount); }
        #[install(export)]
        fn setup(app: &mut Setup<'_>, count: model!(Count), amount: i32) {
            app.add_system(add::system(count.clone(), amount));
        }
        #[install(export)]
        fn custom(app: &mut Setup<'_>, count: model!(Count), amount: i32) {
            app.add_system(add::system(count.clone(), amount));
        }
    "#,
    );
    let mut app = App::headless(20, 20);
    let hud = app.load_module(&module).unwrap();
    app.install_module((&hud, 4)).unwrap();
    app.install_module((&hud, "custom", 6)).unwrap();
    app.systems.run_all(&mut app.world).unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(10));
}

#[test]
fn module_handle_binds_live_exports_mounts_and_widgets() {
    let source = format!(
        "{}\n{}",
        LIFECYCLE.replace("fn panel()", "fn panel(_unused: i32)"),
        r#"
        #[install(export)]
        fn custom(app: &mut Setup<'_>, c: model!(Count)) {
            app.add_system(private_system::system(c.clone()));
        }
    "#
    );
    let mut app = App::headless(20, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let hud = app.load_module(&compile(&source)).unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    app.compose(root, hud.mount_with("panel", &[Val::i32(1)]));
    assert!(matches!(hud.system("update"), Err(VmError::TypeMismatch)));
    assert!(matches!(
        hud.timer_with("timer", &[Val::UNIT]),
        Err(VmError::TypeMismatch)
    ));
    assert!(matches!(
        hud.system("new_export"),
        Err(VmError::FunctionNotFound)
    ));
    app.add_system(hud.system_with("update", &[Val::i32(2)]).unwrap());
    app.add_timer(hud.timer_with("timer", &[Val::i32(3)]).unwrap());
    app.with_widget(
        driver::view().with_systems([hud.system_with("update", &[Val::i32(4)]).unwrap()]),
    );
    app.install_module((&hud, "custom")).unwrap();
    app.install_module((&hud, String::from("custom"))).unwrap();
    app.step();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(1006));
    let source = source.replace("c.add(amount);", "c.add(amount * 2);");
    let source = format!(
        "{source}\n{}",
        r#"
        #[system(export)]
        fn new_export(c: model!(Count)) { c.add(50); }
    "#
    );
    app.reload_module(&hud, &compile(&source)).unwrap();
    app.add_system(hud.system("new_export").unwrap());
    app.world.resource_mut::<MonoClock>().unwrap().advance_ms(1);
    app.step();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(2074));
    assert!(app.unload_module(&hud));
    assert!(matches!(hud.system("update"), Err(VmError::ModuleNotFound)));
    assert!(matches!(hud.timer("timer"), Err(VmError::ModuleNotFound)));
}

#[test]
#[should_panic(expected = "different App")]
fn module_handle_system_rejects_a_different_application() {
    let mut app = App::headless(20, 20);
    let hud = app.load_module(&compile(LIFECYCLE)).unwrap();
    let mut other = App::headless(20, 20);
    other.add_system(hud.system_with("update", &[Val::i32(1)]).unwrap());
}

#[test]
fn module_handle_validates_host_model_capture_before_first_bind() {
    use mirvm::val::HandleKind;

    let module = compile(
        r#"
        #[system(export)]
        fn track(host: model!(HostAudio), gain: i32) {
            host.set_gain(gain);
        }
    "#,
    );
    let mut app = App::headless(20, 20);
    let hud = app.load_module(&module).unwrap();
    assert!(matches!(
        hud.system_with("track", &[Val::i32(0), Val::i32(5)]),
        Err(VmError::TypeMismatch)
    ));
    let captures = [Val::handle(HandleKind::HostModel, 0), Val::i32(5)];
    // No host bridge is linked. Extracting still succeeds because linking is deferred.
    app.add_system(hud.system_with("track", &captures).unwrap());
    app.systems.run_all(&mut app.world).unwrap();
}
