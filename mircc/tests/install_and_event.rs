use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::Wake;

use mircc::Compiler;
use mirui::app::{App, AppConfig};
use mirui::core::resource::{FormatMatch, LoadContext, LoadError, LoadInput, Loader};
use mirui::core::timer::Timer;
use mirui::ecs::{DeltaTimeMs, Entity, MonoClock, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::prelude::{CommandCapacity, EventCapacity, Fixed, Setup, StyleSheet};
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::IdMap;
use mirvm::runtime::local_component;
use mirvm::{MirvmAppExt, Module, ModuleResourcesPlugin, Val, VmError, VmRuntime};

#[path = "fixtures/install_and_event.rs"]
mod native;

fn compile(source: &str) -> Module {
    let output = Compiler::new().compile_str(source).expect("compile module");
    Module::from_mrvm(output.mrvm_bytes).expect("verify module")
}

fn entity(world: &World) -> Entity {
    world.resource::<IdMap>().unwrap().get("tap").unwrap()
}

fn tap(world: &mut World) {
    mirui::__macro_support::dispatch_entity_gesture(
        world,
        &GestureEvent::Tap {
            x: Fixed::ONE,
            y: Fixed::ONE,
            target: entity(world),
        },
        1,
    )
    .unwrap();
}

#[test]
fn named_tap_matches_native_and_discards_commands_on_trap() {
    let module = compile(include_str!("fixtures/install_and_event.rs"));
    // The typed pipeline holds the handler's body under its own name.
    assert!(module.view().unwrap().find_function("tapped").is_some());
    let mut aot = App::builder(FramebufSurface::headless(32, 20))
        .with_config(AppConfig::default().with_event_capacity(
            EventCapacity::new().commands(CommandCapacity::new().remove::<native::Mark>(1)),
        ))
        .build();
    aot.add_resource(DeltaTimeMs(3));
    let root = aot.spawn_root().id();
    let counter = aot.add_model(native::Counter::new()).finish();
    aot.compose(root, native::panel(counter.clone(), 8, 2));
    counter.add(10);
    tap(&mut aot.world);
    assert_eq!(counter.value(), 17);
    assert!(!aot.world.has::<native::Mark>(entity(&aot.world)));

    for divisor in [2, 0] {
        let mut vm = App::headless(32, 20);
        vm.add_resource(DeltaTimeMs(3));
        let root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let slot = vm.module_model_slot(id, "Counter").unwrap();
        VmRuntime::mount(
            &mut vm.world,
            root,
            id,
            "panel",
            &[Val::i32(8), Val::i32(divisor)],
        )
        .unwrap();
        vm.call_model_method(id, slot, "add", &[Val::i32(10)])
            .unwrap();
        tap(&mut vm.world);
        let expected = if divisor == 0 { 10 } else { counter.value() };
        assert_eq!(
            vm.read_model_field(slot, "value").unwrap(),
            Val::i32(expected)
        );
        let mark = local_component(&vm.world, entity(&vm.world), id, 0);
        assert_eq!(mark.is_some(), divisor == 0);
    }
}

#[test]
fn installers_register_private_system_and_timer_with_native_timing() {
    let module = compile(include_str!("fixtures/install_and_event.rs"));
    assert_eq!(module.meta().installs, ["setup"]);
    let mut aot = App::headless(32, 20);
    aot.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let counter = aot.add_model(native::Counter::new()).finish();
    aot.install(native::setup(counter.clone(), 4));

    let mut vm = App::headless(32, 20);
    vm.with_default_systems().add_resource(MonoClock::manual(0));
    let id = vm.load_module(&module).unwrap().id();
    assert!(vm.module_system((id, "add_frame")).is_err());
    assert!(vm.module_timer((id, "add_period")).is_err());
    vm.install_module((id, 4)).unwrap();
    let slot = vm.module_model_slot(id, "Counter").unwrap();

    for (ms, expected) in [(0, 4), (16, 19), (32, 34)] {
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
        assert_eq!(counter.value(), expected);
        assert_eq!(
            vm.read_model_field(slot, "value").unwrap(),
            Val::i32(expected)
        );
    }
}

#[mirui::install]
fn native_sheet(setup: &mut Setup<'_>) {
    setup.with_style_sheet(StyleSheet::default());
}

#[test]
fn native_install_scope_accepts_plain_function_and_style_sheet() {
    let mut app = App::headless(32, 20);
    app.install(native_sheet)
        .install(|setup| {
            setup.with_style_sheet(StyleSheet::default());
        })
        .with_style_sheet(StyleSheet::default());
    assert!(app.world.resource::<StyleSheet>().is_some());
}

#[test]
fn trapping_installer_leaves_no_system_or_timer_behind() {
    let source = r#"
        #[model(export)]
        struct Counter { value: i32 }

        #[model]
        impl Counter {
            fn add(&mut self, n: i32) { self.value += n; }
        }

        #[system(export)]
        fn frame(counter: model!(Counter)) { counter.add(1); }

        #[timer(every = 16, export)]
        fn timer(counter: model!(Counter)) { counter.add(100); }

        #[install(export)]
        fn setup(app: &mut Setup<'_>, counter: model!(Counter)) {
            app.add_system(frame::system(counter.clone()));
            app.add_timer(timer::timer(counter.clone()));
            let zero = counter.value;
            let trap = 5 / zero;
        }
    "#;
    let module = compile(source);
    let mut app = App::headless(32, 20);
    app.with_default_systems();
    let id = app.load_module(&module).unwrap().id();
    let slot = app.module_model_slot(id, "Counter").unwrap();
    assert!(app.install_module(id).is_err());
    assert!(!app.world.has_any_by_id(core::any::TypeId::of::<Timer>()));
    app.step();
    assert_eq!(app.read_model_field(slot, "value").unwrap(), Val::i32(0));
    let fixed = compile(&source.replace("let trap = 5 / zero;", ""));
    app.reload_module(id, &fixed).unwrap();
    app.install_module(id).unwrap();
    assert!(app.world.has_any_by_id(core::any::TypeId::of::<Timer>()));
    app.step();
    assert_eq!(app.read_model_field(slot, "value").unwrap(), Val::i32(1));
}

struct AsyncModule {
    module: Module,
    ready: Rc<Cell<bool>>,
    loader_wakers: Rc<RefCell<[Option<Waker>; 2]>>,
}

impl Loader<Module> for AsyncModule {
    type State = ();

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token("module" | "hud" | "failed") => FormatMatch::Match,
            _ => FormatMatch::NoMatch,
        }
    }

    fn poll_load(&self, _: &mut (), ctx: &mut LoadContext<'_>) -> Poll<Result<Module, LoadError>> {
        if !self.ready.get() {
            let index = usize::from(ctx.token() == "failed");
            self.loader_wakers.borrow_mut()[index] = Some(ctx.waker().clone());
            return Poll::Pending;
        }
        Poll::Ready(if ctx.token() == "failed" {
            Err(LoadError::Failed("intentional module load failure"))
        } else {
            Ok(self.module.clone())
        })
    }
}

#[derive(Default)]
struct WakeCount(Mutex<usize>);

impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        *self.0.lock().unwrap() += 1;
    }
}

const ASYNC_SOURCE: &str = r#"
    #[model(export)]
    struct Counter { value: i32 }
    #[model]
    impl Counter {
        fn add(&mut self, n: i32) { self.value += n; }
    }
    #[system(export)]
    fn frame(c: model!(Counter)) { c.add(1); }
    #[timer(every = 16, export)]
    fn period(c: model!(Counter)) { c.add(10); }
    #[compose(export)]
    fn panel() { ui! {
        View (id: "async_panel")
    } }
    #[install(export)]
    fn setup(app: &mut Setup<'_>) {}
"#;

#[test]
fn module_future_wakes_concurrent_waiters_and_reports_loader_failure() {
    use mirui::core::resource::ResourceManager;

    let ready = Rc::new(Cell::new(false));
    let loader_wakers = Rc::new(RefCell::new([None, None]));
    let loader = AsyncModule {
        module: compile(ASYNC_SOURCE),
        ready: ready.clone(),
        loader_wakers: loader_wakers.clone(),
    };
    let mut app = App::headless(32, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    app.add_plugin(ModuleResourcesPlugin::new().with_loader(|manager| manager.add_loader(loader)));
    let root = app.spawn_root().id();

    let mut first = app.pending_module("module");
    let mut second = app.pending_module(String::from("module"));
    let mut failed = app.pending_module("failed");
    let counts: [Arc<WakeCount>; 3] = core::array::from_fn(|_| Arc::default());
    let wakers = counts.clone().map(Waker::from);
    let mut contexts = wakers.each_ref().map(Context::from_waker);

    // The application resource driver has its own wake channel.
    let host_count = Arc::new(WakeCount::default());
    let host = Waker::from(host_count.clone());
    let manager = app.world.resource::<ResourceManager<Module>>().unwrap();
    manager.poll_pending(&mut Context::from_waker(&host));
    assert!(Pin::new(&mut first).poll(&mut contexts[0]).is_pending());
    assert!(Pin::new(&mut second).poll(&mut contexts[1]).is_pending());
    assert!(Pin::new(&mut failed).poll(&mut contexts[2]).is_pending());
    let before = *host_count.0.lock().unwrap();
    for waker in loader_wakers.borrow().iter().flatten() {
        waker.wake_by_ref();
    }
    assert!(*host_count.0.lock().unwrap() > before);
    assert!(counts.iter().all(|count| *count.0.lock().unwrap() == 0));

    ready.set(true);
    app.step();
    assert!(counts.iter().all(|count| *count.0.lock().unwrap() == 1));

    let Poll::Ready(Ok(first)) = Pin::new(&mut first).poll(&mut contexts[0]) else {
        panic!("first module waiter")
    };
    let Poll::Ready(Ok(second)) = Pin::new(&mut second).poll(&mut contexts[1]) else {
        panic!("second module waiter")
    };
    assert!(matches!(
        Pin::new(&mut failed).poll(&mut contexts[2]),
        Poll::Ready(Err(VmError::ModuleNotFound))
    ));
    assert_eq!(first.id(), second.id());
    let module = app.module("module").unwrap();
    assert_eq!(first.id(), module.id());
    assert!(matches!(
        first.system("missing"),
        Err(VmError::FunctionNotFound)
    ));

    app.compose(root, first.mount("panel"));
    assert!(
        app.world
            .resource::<IdMap>()
            .unwrap()
            .get("async_panel")
            .is_some()
    );
    app.add_system(first.system("frame").unwrap());
    app.add_timer(second.timer("period").unwrap());
    app.install_module(&first).unwrap();
    app.step();
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .set_ns(16_000_000);
    app.step();
    let slot = app.module_model_slot(&module, "Counter").unwrap();
    assert_eq!(app.read_model_field(slot, "value").unwrap(), Val::i32(12));
}

#[test]
fn poll_ready_advances_loading_without_app_ticks() {
    let ready = Rc::new(Cell::new(false));
    let loader_wakers = Rc::new(RefCell::new([None, None]));
    let loader = AsyncModule {
        module: compile(ASYNC_SOURCE),
        ready: ready.clone(),
        loader_wakers: loader_wakers.clone(),
    };
    let mut app = App::headless(32, 20);
    app.add_plugin(ModuleResourcesPlugin::new().with_loader(|manager| manager.add_loader(loader)));
    let root = app.spawn_root().id();
    let mut pending = app.pending_module("module");
    let mut failed = app.pending_module("failed");
    assert!(pending.poll_ready(&mut app).is_pending());
    assert!(failed.poll_ready(&mut app).is_pending());
    ready.set(true);
    for waker in loader_wakers.borrow().iter().flatten() {
        waker.wake_by_ref();
    }
    let Poll::Ready(Ok(module)) = pending.poll_ready(&mut app) else {
        panic!("module should be available");
    };
    assert!(matches!(
        failed.poll_ready(&mut app),
        Poll::Ready(Err(VmError::ModuleNotFound))
    ));
    app.compose(root, module.mount("panel"));
    assert!(
        app.world
            .resource::<IdMap>()
            .unwrap()
            .get("async_panel")
            .is_some()
    );
    app.add_system(module.system("frame").unwrap());
    app.add_timer(module.timer("period").unwrap());
    app.install_module(&module).unwrap();
}

#[test]
fn named_value_and_hover_callbacks_receive_notification_payloads() {
    use mirui::input::event::hover::HoverChanged;
    use mirui::ui::widgets::slider::ValueChanged;

    fn emit<B: mirui::surface::Surface, F: mirui::app::RendererFactory<B>>(app: &mut App<B, F>) {
        let target = entity(&app.world);
        let system = mirui::__macro_support::dynamic_deferred_system(
            "test notifications",
            mirui::ecs::SystemSlot::Normal,
            &app.world,
            Rc::new(move |_, mut commands| {
                commands.emit(
                    target,
                    ValueChanged {
                        new: Fixed::ONE,
                        old: Fixed::ZERO,
                    },
                );
                commands.emit(
                    target,
                    HoverChanged {
                        hovered: true,
                        x: Fixed::ONE,
                        y: Fixed::ZERO,
                    },
                );
                Ok(())
            }),
        );
        app.add_system(system);
        app.step();
    }

    let module = compile(include_str!("fixtures/install_and_event.rs"));
    let capacity = EventCapacity::new()
        .commands(CommandCapacity::new().remove::<native::Mark>(1))
        .notifications::<ValueChanged>(1)
        .notifications::<HoverChanged>(1)
        .flush_limit(16);
    let mut aot = App::builder(FramebufSurface::headless(32, 20))
        .with_config(AppConfig::default().with_event_capacity(capacity))
        .build();
    let root = aot.spawn_root().id();
    let counter = aot.add_model(native::Counter::new()).finish();
    aot.compose(root, native::notifications(counter.clone()));
    emit(&mut aot);
    assert_eq!(counter.value(), 5);
    assert!(!aot.world.has::<native::Mark>(entity(&aot.world)));

    let mut vm = App::builder(FramebufSurface::headless(32, 20))
        .with_config(AppConfig::default().with_event_capacity(capacity))
        .build();
    let root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, root, id, "notifications", &[]).unwrap();
    emit(&mut vm);
    let slot = vm.module_model_slot(id, "Counter").unwrap();
    assert_eq!(vm.read_model_field(slot, "value").unwrap(), Val::i32(5));
    let mark = local_component(&vm.world, entity(&vm.world), id, 0);
    assert!(mark.is_none());
}

const RELOAD_INSTALL: &str = r#"
    #[model(export)]
    struct Count { n: i32 }
    #[model]
    impl Count {
        fn add(&mut self, amount: i32) { self.n += amount; }
    }
    #[compose(export)]
    fn panel() {
        ui! {
            View (id: "styled", class: "accent")
        }
    }
    #[system(export)]
    fn One(c: model!(Count)) { c.add(1); }
    #[system(export)]
    fn Two(c: model!(Count)) { c.add(2); }
    #[timer(every = 1, export)]
    fn tick(c: model!(Count)) { c.add(100); }
    #[install(export)]
    fn setup(app: &mut Setup<'_>, c: model!(Count)) {
        app.with_style_sheet(StyleSheet::new().class("accent", style!(border_radius: 4)));
        app.add_system(One::system(c.clone()));
        app.add_system(One::system(c.clone()));
        app.add_system(Two::system(c.clone()));
        app.add_timer(tick::timer(c.clone()));
    }
"#;

#[test]
fn installer_reapplies_styles_and_adds_only_new_captures_after_reload() {
    let mut app = App::headless(32, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let hud = app.load_module(&compile(RELOAD_INSTALL)).unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    app.compose(root, hud.mount("panel"));
    app.install_module(&hud).unwrap();
    app.install_module(hud.clone()).unwrap();
    app.step();
    let radius = |world: &World| {
        world
            .get::<mirui::ui::Style>(world.find_by_id("styled").unwrap())
            .unwrap()
            .border_radius
    };
    assert_eq!(radius(&app.world), Fixed::from_int(4));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(3));

    let next = RELOAD_INSTALL
        .replace("border_radius: 4", "border_radius: 9")
        .replace(
            "app.add_timer(tick::timer(c.clone()));",
            "app.add_timer(tick::timer(c.clone())); app.add_system(extra::system(c.clone()));",
        );
    let next = format!(
        "{next}\n{}",
        r#"
        #[system(export)]
        fn extra(c: model!(Count)) { c.add(10); }
    "#
    );
    app.reload_module(&hud, &compile(&next)).unwrap();
    app.install_module(&hud).unwrap();
    app.world.resource_mut::<MonoClock>().unwrap().advance_ms(1);
    app.step();
    assert_eq!(radius(&app.world), Fixed::from_int(9));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(116));
}

#[test]
fn installer_cannot_publish_model_writes_during_preparation() {
    let source = RELOAD_INSTALL.replace(
        "app.add_timer(tick::timer(c.clone()));",
        "app.add_timer(tick::timer(c.clone())); c.add(500);",
    );
    let mut app = App::headless(32, 20);
    let hud = app.load_module(&compile(&source)).unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    assert!(matches!(
        app.install_module(&hud),
        Err(VmError::PermissionDenied)
    ));
    assert!(!app.world.has_any_by_id(core::any::TypeId::of::<Timer>()));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(0));
    app.systems.run_all(&mut app.world).unwrap();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(0));
}

#[test]
fn timer_hot_reload_updates_schedule_for_installed_and_manual_timers() {
    let source = |timer_attr: &str| {
        format!(
            r#"
            #[model(export)]
            struct Count {{ #[observe] n: i32 }}
            #[model]
            impl Count {{
                fn new() -> Self {{ Self {{ n: 0 }} }}
                fn add(&mut self, delta: i32) {{ self.n += delta; }}
            }}
            #[timer({timer_attr}, export)]
            fn tick(c: model!(Count)) {{ c.add(1); }}
            #[install(export)]
            fn setup(app: &mut Setup<'_>, c: model!(Count)) {{
                app.add_timer(tick::timer(c.clone()));
            }}
        "#
        )
    };

    // 1. Installer-registered timer updates immediately from `every = 500` -> `every = 25` -> `repeat = (2, 20)`.
    let mut app = App::headless(32, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let hud = app.load_module(&compile(&source("every = 500"))).unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    app.install_module(&hud).unwrap();
    app.step(); // arm at t=0, next=500
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(100);
    app.step();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(0));

    app.reload_module(&hud, &compile(&source("every = 25")))
        .unwrap();
    app.install_module(&hud).unwrap();
    for _ in 0..3 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(25);
        app.step();
    }
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(3));

    app.reload_module(&hud, &compile(&source("repeat = (2, 20)")))
        .unwrap();
    for _ in 0..4 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(20);
        app.step();
    }
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(5));

    // 2. Manually extracted `hud.timer("tick")` also reschedules after hot reload.
    let mut manual = App::headless(32, 20);
    manual
        .with_default_systems()
        .add_resource(MonoClock::manual(0));
    let hud = manual.load_module(&compile(&source("every = 50"))).unwrap();
    let slot = manual.module_model_slot(&hud, "Count").unwrap();
    let timer = hud.timer("tick").unwrap();
    manual.add_timer(timer);
    manual.step(); // arm at t=0, next=50
    manual
        .world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(50);
    manual.step(); // first tick registers entity with module
    assert_eq!(manual.read_model_field(slot, "n").unwrap(), Val::i32(1));

    manual
        .reload_module(&hud, &compile(&source("every = 10")))
        .unwrap();
    for _ in 0..3 {
        manual
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(10);
        manual.step();
    }
    assert_eq!(manual.read_model_field(slot, "n").unwrap(), Val::i32(4));
}

#[test]
fn installer_reconciles_edited_removed_reordered_systems_timers_and_classes() {
    let build = |system: Option<&str>,
                 order: &str,
                 timer_attr: Option<&str>,
                 include_class: bool| {
        let mut setup_body = String::new();
        if include_class {
            setup_body.push_str(
                r#"app.with_style_sheet(StyleSheet::new().class("accent", style!(border_radius: 12)));"#,
            );
        } else {
            setup_body.push_str(r#"app.with_style_sheet(StyleSheet::new());"#);
        }
        if let Some(name) = system {
            setup_body.push_str(&format!("app.add_system({name}::system(c.clone()));"));
        }
        if timer_attr.is_some() {
            setup_body.push_str("app.add_timer(ping::timer(c.clone()));");
        }
        let timer_def = timer_attr
            .map(|attr| {
                format!(
                    r#"
                    #[timer({attr}, export)]
                    fn ping(c: model!(Count)) {{ c.add(100); }}
                "#
                )
            })
            .unwrap_or_default();
        let src = format!(
            r#"
            #[model(export)]
            struct Count {{ #[observe] n: i32 }}
            #[model]
            impl Count {{
                fn new() -> Self {{ Self {{ n: 0 }} }}
                fn add(&mut self, delta: i32) {{ self.n += delta; }}
            }}
            #[compose(export)]
            fn panel() -> Entity {{
                ui! {{ View (id: "box", class: "accent") }}
            }}
            #[system(export, {order})]
            fn Pulse(c: model!(Count)) {{ c.add(1); }}
            #[system(export, {order})]
            fn Boost(c: model!(Count)) {{ c.add(5); }}
            {timer_def}
            #[install(export)]
            fn setup(app: &mut Setup<'_>, c: model!(Count)) {{
                {setup_body}
            }}
        "#
        );
        compile(&src)
    };

    let mut app = App::headless(32, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let hud = app
        .load_module(&build(
            Some("Pulse"),
            "order = Normal",
            Some("after = 10"),
            true,
        ))
        .unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    app.compose(root, hud.mount("panel"));
    app.install_module(&hud).unwrap();
    app.step(); // Pulse(+1), arms `after = 10`
    let box_radius = |app: &App<_>| {
        let e = app.world.find_by_id("box").unwrap();
        app.world.get::<mirui::ui::Style>(e).unwrap().border_radius
    };
    assert_eq!(box_radius(&app), Fixed::from_int(12));
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(1));

    // Fire and finish `after = 10`.
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(10);
    app.step(); // Pulse(+1) + ping(+100) = 102
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(102));

    // 1. Replace the installed system (must NOT stack 1 + 5!), change order, revive finished timer as `every = 10`, remove class.
    app.reload_module(
        &hud,
        &build(
            Some("Boost"),
            "order = PreRender",
            Some("every = 10"),
            false,
        ),
    )
    .unwrap();
    app.install_module(&hud).unwrap();
    app.step(); // Boost(+5 only!), arms new `every = 10`, removes class "accent"
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(107));
    assert_eq!(box_radius(&app), Fixed::ZERO);

    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(10);
    app.step(); // Boost(+5) + ping(+100) = 212
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(212));

    // 2. Remove system and timer from `setup` -> both must retire completely.
    app.reload_module(&hud, &build(None, "order = PreRender", None, false))
        .unwrap();
    app.install_module(&hud).unwrap();
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(50);
    app.step();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(212));
    assert!(!app.world.has_any_by_id(core::any::TypeId::of::<Timer>()));
}

#[test]
fn manual_timer_reloaded_before_first_fire_updates_immediately() {
    let make = |period: u32| {
        compile(&format!(
            r#"
            #[model(export)]
            struct Count {{ n: i32 }}
            #[model]
            impl Count {{
                fn new() -> Self {{ Self {{ n: 0 }} }}
                fn inc(&mut self) {{ self.n += 1; }}
            }}
            #[timer(every = {period}, export)]
            fn slow(c: model!(Count)) {{ c.inc(); }}
        "#
        ))
    };
    let mut app = App::headless(20, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let hud = app.load_module(&make(5000)).unwrap();
    let slot = app.module_model_slot(&hud, "Count").unwrap();
    let timer = hud.timer("slow").unwrap();
    app.add_timer(timer);
    app.step(); // arms at t=0, next=5000 (has never fired!)

    app.reload_module(&hud, &make(15)).unwrap();
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(15);
    app.step();
    assert_eq!(app.read_model_field(slot, "n").unwrap(), Val::i32(1));
}

#[test]
fn reload_retires_managed_callbacks_but_reports_missing_manual_bindings() {
    struct Warnings(Arc<Mutex<Vec<String>>>);
    impl mirui::core::log::Sink for Warnings {
        fn emit(&self, event: &mirui::core::log::Event<'_>) {
            if event.meta.target == "mirvm::scheduler" {
                let message = event.args.to_string();
                if message.contains("retired_") {
                    self.0.lock().unwrap().push(message);
                }
            }
        }
    }
    let warnings = Arc::new(Mutex::new(Vec::new()));
    let _subscription = mirui::core::log::subscribe(Warnings(warnings.clone()));
    let source = compile(
        r#"
        #[timer(every = 50, export)]
        fn retired_tick() {}
        #[system(export)]
        fn retired_frame() {}
        "#,
    );
    let replacement = compile("#[system(export)] fn next_frame() {}");
    let mut app = App::headless(32, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    let module = app.load_module(&source).unwrap();
    VmRuntime::install_scheduler_exports(&mut app, module.id()).unwrap();
    // Same symbol, separate owner. Only the manual binding needs a diagnostic.
    app.add_timer(module.timer("retired_tick").unwrap());
    app.step();
    app.reload_module(&module, &replacement).unwrap();
    app.step();
    VmRuntime::install_scheduler_exports(&mut app, module.id()).unwrap();
    app.step();
    let warnings = warnings.lock().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("retired_tick could not rebind"));
}
