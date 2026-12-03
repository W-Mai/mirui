use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::Wake;

use mircc::Compiler;
use mirui::app::App;
use mirui::core::resource::{FormatMatch, LoadContext, LoadError, LoadInput, Loader};
use mirui::core::timer::Timer;
use mirui::ecs::{DeltaTimeMs, Entity, MonoClock, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::prelude::{CommandCapacity, EventCapacity, Fixed, Setup, StyleSheet};
use mirui::ui::IdMap;
use mirvm::{
    MirvmAppExt, Module, ModuleResourcesPlugin, Val, VmError, VmLocalComponents, VmRuntime,
};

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
    let mut aot = App::headless(32, 20);
    aot.with_event_capacity(
        EventCapacity::new().commands(CommandCapacity::new().remove::<native::Mark>(1)),
    );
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
        let id = vm.instantiate_module(&module).unwrap();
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
        let mark = vm
            .world
            .get::<VmLocalComponents>(entity(&vm.world))
            .and_then(|components| components.get(id, 0));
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
    let id = vm.instantiate_module(&module).unwrap();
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
        .with_style_sheet(StyleSheet::default());
    assert!(app.world.resource::<StyleSheet>().is_some());
}

#[test]
fn trapping_installer_leaves_no_system_or_timer_behind() {
    let module = compile(
        r#"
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
    "#,
    );
    let mut app = App::headless(32, 20);
    app.with_default_systems();
    let id = app.instantiate_module(&module).unwrap();
    let slot = app.module_model_slot(id, "Counter").unwrap();
    assert!(app.install_module(id).is_err());
    assert!(!app.world.has_any_by_id(core::any::TypeId::of::<Timer>()));
    app.step();
    assert_eq!(app.read_model_field(slot, "value").unwrap(), Val::i32(0));
}

struct AsyncModule {
    module: Module,
    ready: Rc<Cell<bool>>,
}

impl Loader<Module> for AsyncModule {
    type State = ();

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token("module" | "failed") => FormatMatch::Match,
            _ => FormatMatch::NoMatch,
        }
    }

    fn poll_load(&self, _: &mut (), ctx: &mut LoadContext<'_>) -> Poll<Result<Module, LoadError>> {
        if !self.ready.get() {
            ctx.waker().wake_by_ref();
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
"#;

#[test]
fn futures_wake_all_waiters_and_report_loading_and_export_errors() {
    let ready = Rc::new(Cell::new(false));
    let loader = AsyncModule {
        module: compile(ASYNC_SOURCE),
        ready: ready.clone(),
    };
    let mut app = App::headless(32, 20);
    app.with_default_systems()
        .add_resource(MonoClock::manual(0));
    app.add_plugin(ModuleResourcesPlugin::new().with_loader(|manager| manager.add_loader(loader)));

    let mut first = app.pending_module_system("module::frame");
    let mut second = app.pending_module_system("module::frame");
    let mut timer = app.pending_module_timer("module::period");
    let mut bad_loader = app.pending_module_system("failed::frame");
    let mut bad_export = app.pending_module_system("module::missing");
    let counts: [Arc<WakeCount>; 5] = core::array::from_fn(|_| Arc::default());
    let wakers = counts.clone().map(Waker::from);
    let mut contexts = wakers.each_ref().map(Context::from_waker);
    assert!(Pin::new(&mut first).poll(&mut contexts[0]).is_pending());
    assert!(Pin::new(&mut second).poll(&mut contexts[1]).is_pending());
    assert!(Pin::new(&mut timer).poll(&mut contexts[2]).is_pending());
    assert!(
        Pin::new(&mut bad_loader)
            .poll(&mut contexts[3])
            .is_pending()
    );
    assert!(
        Pin::new(&mut bad_export)
            .poll(&mut contexts[4])
            .is_pending()
    );

    app.step();
    assert!(counts.iter().all(|count| *count.0.lock().unwrap() == 0));
    ready.set(true);
    app.step();
    assert!(counts.iter().all(|count| *count.0.lock().unwrap() == 1));

    let Poll::Ready(Ok(first)) = Pin::new(&mut first).poll(&mut contexts[0]) else {
        panic!("first system")
    };
    let Poll::Ready(Ok(second)) = Pin::new(&mut second).poll(&mut contexts[1]) else {
        panic!("second system")
    };
    let Poll::Ready(Ok(timer)) = Pin::new(&mut timer).poll(&mut contexts[2]) else {
        panic!("timer")
    };
    assert!(matches!(
        Pin::new(&mut bad_loader).poll(&mut contexts[3]),
        Poll::Ready(Err(VmError::ModuleNotFound))
    ));
    assert!(matches!(
        Pin::new(&mut bad_export).poll(&mut contexts[4]),
        Poll::Ready(Err(VmError::FunctionNotFound))
    ));

    app.add_system(first).add_system(second);
    app.add_timer(timer);
    app.step();
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .set_ns(16_000_000);
    app.step();
    let id = app.module_id("module").unwrap();
    let slot = app.module_model_slot(id, "Counter").unwrap();
    assert_eq!(app.read_model_field(slot, "value").unwrap(), Val::i32(14));
}

#[test]
fn poll_ready_advances_loading_without_app_ticks() {
    let ready = Rc::new(Cell::new(false));
    let loader = AsyncModule {
        module: compile(ASYNC_SOURCE),
        ready: ready.clone(),
    };
    let mut app = App::headless(32, 20);
    app.add_plugin(ModuleResourcesPlugin::new().with_loader(|manager| manager.add_loader(loader)));
    let mut pending = app.pending_module_system("module::frame");
    assert!(pending.poll_ready(&mut app).is_pending());
    ready.set(true);
    assert!(matches!(pending.poll_ready(&mut app), Poll::Ready(Ok(_))));
    let mut timer = app.pending_module_timer("module::period");
    assert!(matches!(timer.poll_ready(&mut app), Poll::Ready(Ok(_))));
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
    let mut aot = App::headless(32, 20);
    aot.with_event_capacity(capacity);
    let root = aot.spawn_root().id();
    let counter = aot.add_model(native::Counter::new()).finish();
    aot.compose(root, native::notifications(counter.clone()));
    emit(&mut aot);
    assert_eq!(counter.value(), 5);
    assert!(!aot.world.has::<native::Mark>(entity(&aot.world)));

    let mut vm = App::headless(32, 20);
    vm.with_event_capacity(capacity);
    let root = vm.spawn_root().id();
    let id = vm.instantiate_module(&module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "notifications", &[]).unwrap();
    emit(&mut vm);
    let slot = vm.module_model_slot(id, "Counter").unwrap();
    assert_eq!(vm.read_model_field(slot, "value").unwrap(), Val::i32(5));
    let mark = vm
        .world
        .get::<VmLocalComponents>(entity(&vm.world))
        .and_then(|components| components.get(id, 0));
    assert!(mark.is_none());
}
