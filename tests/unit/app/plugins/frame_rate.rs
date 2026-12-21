use super::*;
use core::cell::Cell;
std::thread_local! {
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static SLEPT: Cell<u64> = const { Cell::new(0) };
}

#[test]
fn blocking_and_host_scheduling_share_deadlines_and_reanchor_after_stalls() {
    let mut pacing = FramePacing {
        period_ns: 10,
        next_tick_ns: None,
        sleep_ns: |ns| SLEPT.set(SLEPT.get() + ns),
    };
    assert_eq!(pacing.remaining(100), 0);
    pacing.complete(100, true);
    assert_eq!(SLEPT.get(), 0);
    assert_eq!(pacing.remaining(104), 6);
    pacing.complete(104, true);
    assert_eq!(SLEPT.get(), 6);
    assert_eq!(pacing.remaining(112), 8);
    pacing.complete(500, false);
    assert_eq!(pacing.remaining(500), 10);
    assert_eq!(SLEPT.get(), 6);
    pacing.complete(510, false);
    assert_eq!(pacing.remaining(511), 9);
}

#[test]
fn dynamic_frame_rate_limit_updates_deadlines_and_web_frame_skipping() {
    use crate::app::App;

    let mut app = App::headless(16, 16);
    app.world.insert_resource(MonoClock::manual(0));
    app.add_plugin(FrameRateCapPlugin::with_sleep_fn(30, |ns| {
        SLEPT.set(SLEPT.get() + ns);
    }));
    SLEPT.set(0);

    // 30 FPS ≈ 33.33 ms period.
    assert_eq!(
        app.world.resource::<FrameRateLimit>().copied(),
        Some(FrameRateLimit::capped(30))
    );
    assert!(!should_skip_frame(&mut app.world));
    complete(&mut app.world, false);
    // At t = 16 ms (60Hz RAF next callback), 30 FPS cap must skip this frame.
    app.advance_clock_ns(16_000_000);
    assert!(should_skip_frame(&mut app.world));
    // At t = 33.4 ms, deadline is reached -> do not skip.
    app.advance_clock_ns(17_400_000);
    assert!(!should_skip_frame(&mut app.world));
    complete(&mut app.world, false);

    // Dynamically switching to 120 FPS (~8.33 ms) rebases the pending 33 ms deadline immediately.
    app.set_frame_rate_limit(FrameRateLimit::capped(120));
    assert_eq!(
        app.world.resource::<FrameRateLimit>().unwrap().fps(),
        Some(120)
    );
    assert!(remaining(&app.world).unwrap() <= 8_400_000);

    // Switching to unlimited disables skipping and sleeping immediately.
    app.set_frame_rate_limit(FrameRateLimit::unlimited());
    assert_eq!(app.world.resource::<FrameRateLimit>().unwrap().fps(), None);
    assert_eq!(
        app.world
            .resource::<FrameRateLimit>()
            .unwrap()
            .frame_interval_ns(),
        None
    );
    assert!(!should_skip_frame(&mut app.world));
    assert_eq!(remaining(&app.world), Some(0));
    let before = SLEPT.get();
    complete(&mut app.world, true);
    assert_eq!(SLEPT.get(), before);
}

#[test]
fn zero_fps_constructors_yield_unlimited_without_panicking_and_pace_with_zero_allocs() {
    use crate::app::App;

    assert_eq!(FrameRateLimit::capped(0), FrameRateLimit::unlimited());
    assert_eq!(FrameRateLimit::capped(0).fps(), None);
    assert_eq!(FrameRateLimit::capped(0).frame_interval_ns(), None);

    let mut app = App::headless(16, 16);
    app.world.insert_resource(MonoClock::manual(0));
    app.add_plugin(FrameRateCapPlugin::with_sleep_fn(0, |_| {}));
    assert_eq!(
        app.world.resource::<FrameRateLimit>().copied(),
        Some(FrameRateLimit::unlimited())
    );
    assert_eq!(remaining(&app.world), Some(0));

    let allocs = crate::test_support::tracked_allocations(|| {
        app.set_frame_rate_limit(FrameRateLimit::capped(60));
        assert_eq!(
            app.world
                .resource::<FrameRateLimit>()
                .unwrap()
                .frame_interval_ns(),
            Some(16_666_666)
        );
        complete(&mut app.world, false);
        app.advance_clock_ns(8_000_000);
        assert!(should_skip_frame(&mut app.world));
        assert!(remaining(&app.world).unwrap() > 0);
        app.advance_clock_ns(10_000_000);
        assert!(!should_skip_frame(&mut app.world));
        complete(&mut app.world, false);
        app.set_frame_rate_limit(FrameRateLimit::unlimited());
        complete(&mut app.world, false);
    });
    assert_eq!(
        allocs, 0,
        "FrameRateLimit pacing and updates must allocate 0 bytes"
    );
}

#[derive(Default)]
struct QuitPluginTrace {
    quits: u32,
}

struct TraceQuitPlugin(alloc::rc::Rc<core::cell::Cell<u32>>);
impl Plugin for TraceQuitPlugin {
    fn build(&mut self, _app: &mut PluginContext<'_>) {}
    fn on_quit(&mut self, _world: &mut crate::ecs::World) {
        self.0.set(self.0.get() + 1);
    }
}

#[crate::system]
fn exit_after_two_ticks(trace: res!(mut QuitPluginTrace), commands: commands!()) {
    trace.quits += 1;
    if trace.quits >= 2 {
        commands.request_exit();
    }
}

#[test]
fn commands_request_exit_triggers_clean_quit_and_plugin_hooks() {
    use crate::app::{App, StepOutcome};

    let hook_quits = alloc::rc::Rc::new(core::cell::Cell::new(0));
    let mut app = App::headless(16, 16);
    app.add_resource(QuitPluginTrace::default());
    app.add_plugin(TraceQuitPlugin(hook_quits.clone()));
    app.add_system(exit_after_two_ticks::system());
    app.spawn_root().id();

    assert_ne!(app.try_step().unwrap(), StepOutcome::Quit);
    assert_eq!(hook_quits.get(), 0);
    assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    assert_eq!(hook_quits.get(), 1);
    // Subsequent steps remain Quit without re-firing on_quit.
    assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    assert_eq!(hook_quits.get(), 1);
}

#[crate::system]
fn suspend_from_system(commands: commands!()) {
    commands.suspend();
}

#[crate::event]
fn resume_on_focus(
    event: event!(crate::input::event::lifecycle::HostFocusChanged),
    commands: commands!(),
) {
    if event.focused {
        commands.resume();
    }
}

#[test]
fn commands_suspend_and_resume_mirror_app_lifecycle_methods() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::lifecycle::HostFocusChanged;
    use crate::surface::InputEvent;

    let mut app = App::headless(16, 16);
    app.add_system(suspend_from_system::system());
    app.on_event(HostFocusChanged::EVENT, resume_on_focus::callback());
    app.spawn_root().id();

    assert!(!app.is_suspended());
    app.step();
    assert!(
        app.is_suspended(),
        "commands.suspend() must suspend app on the same tick"
    );

    app.send_input(InputEvent::HostFocus { focused: true });
    assert!(
        !app.is_suspended(),
        "commands.resume() from lifecycle callback must resume app"
    );
}

#[test]
fn app_request_exit_terminates_next_step() {
    use crate::app::{App, StepOutcome};

    let hook_quits = alloc::rc::Rc::new(core::cell::Cell::new(0));
    let mut app = App::headless(16, 16);
    app.add_plugin(TraceQuitPlugin(hook_quits.clone()));
    app.request_exit();
    assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    assert_eq!(hook_quits.get(), 1);
}

#[cfg(feature = "std")]
#[test]
fn set_frame_rate_limit_installs_default_pacing_without_plugin_on_std() {
    use crate::app::App;

    let mut app = App::headless(16, 16);
    app.world.insert_resource(MonoClock::manual(0));

    // Works out of the box without adding FrameRateCapPlugin.
    app.set_frame_rate_limit(FrameRateLimit::capped(30));
    assert_eq!(
        app.world.resource::<FrameRateLimit>().copied(),
        Some(FrameRateLimit::capped(30))
    );
    assert!(!should_skip_frame(&mut app.world));
    complete(&mut app.world, false);
    app.advance_clock_ns(16_000_000);
    assert!(should_skip_frame(&mut app.world));
    assert!(remaining(&app.world).unwrap() > 16_000_000);

    // Subsequent updates and pacing ticks allocate 0 bytes.
    let allocs = crate::test_support::tracked_allocations(|| {
        app.set_frame_rate_limit(FrameRateLimit::capped(60));
        complete(&mut app.world, false);
        app.set_frame_rate_limit(FrameRateLimit::unlimited());
        complete(&mut app.world, false);
    });
    assert_eq!(allocs, 0);
}

#[crate::event]
fn exit_on_focus_lost(
    event: event!(crate::input::event::lifecycle::HostFocusChanged),
    commands: commands!(),
) {
    if !event.focused {
        commands.request_exit();
    }
}

#[crate::event]
fn suspend_on_tap(commands: commands!()) -> bool {
    commands.suspend();
    true
}

#[derive(Default)]
struct TickCounter(u32);

#[crate::system]
fn count_ticks(counter: res!(mut TickCounter)) {
    counter.0 += 1;
}

#[test]
fn suspended_app_honors_request_exit_from_app_and_lifecycle_callback() {
    use crate::app::{App, StepOutcome};
    use crate::input::event::contract::Event;
    use crate::input::event::lifecycle::HostFocusChanged;
    use crate::surface::InputEvent;
    use crate::surface::framebuf::FramebufSurface;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use core::cell::RefCell;

    // 1. Direct app.request_exit() while suspended must quit on try_step().
    let hook_quits = Rc::new(Cell::new(0));
    let mut app = App::headless(16, 16);
    app.add_plugin(TraceQuitPlugin(hook_quits.clone()));
    app.spawn_root().id();
    app.suspend();
    assert!(app.is_suspended());
    app.request_exit();
    assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    assert_eq!(hook_quits.get(), 1);

    // 2. commands.request_exit() emitted from a lifecycle callback while suspended must quit.
    let queue: Rc<RefCell<VecDeque<InputEvent>>> = Rc::new(RefCell::new(VecDeque::new()));
    let poll_queue = queue.clone();
    let surface = FramebufSurface::builder(16, 16, |_, _| {})
        .input(move || poll_queue.borrow_mut().pop_front())
        .build();
    let hook_quits = Rc::new(Cell::new(0));
    let mut app = App::builder(surface).manual_clock().build();
    app.add_plugin(TraceQuitPlugin(hook_quits.clone()));
    app.on_event(HostFocusChanged::EVENT, exit_on_focus_lost::callback());
    app.spawn_root().id();
    app.suspend();
    assert!(app.is_suspended());

    queue
        .borrow_mut()
        .push_back(InputEvent::HostFocus { focused: false });
    assert_eq!(app.try_step().unwrap(), StepOutcome::Quit);
    assert_eq!(hook_quits.get(), 1);
}

#[test]
fn suspended_app_resumes_from_lifecycle_notification_during_try_step() {
    use crate::app::{App, StepOutcome};
    use crate::input::event::contract::Event;
    use crate::input::event::lifecycle::HostFocusChanged;
    use crate::surface::InputEvent;
    use crate::surface::framebuf::FramebufSurface;
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use core::cell::RefCell;

    let queue: Rc<RefCell<VecDeque<InputEvent>>> = Rc::new(RefCell::new(VecDeque::new()));
    let poll_queue = queue.clone();
    let surface = FramebufSurface::builder(16, 16, |_, _| {})
        .input(move || poll_queue.borrow_mut().pop_front())
        .build();
    let mut app = App::builder(surface).manual_clock().build();
    app.add_resource(TickCounter::default());
    app.add_system(count_ticks::system());
    app.on_event(HostFocusChanged::EVENT, resume_on_focus::callback());
    app.spawn_root().id();

    app.suspend();
    assert!(app.is_suspended());
    assert_eq!(app.try_step().unwrap(), StepOutcome::Idle);
    assert_eq!(app.world.resource::<TickCounter>().unwrap().0, 0);

    queue
        .borrow_mut()
        .push_back(InputEvent::HostFocus { focused: true });
    let outcome = app.try_step().unwrap();
    assert_ne!(outcome, StepOutcome::Quit);
    assert!(!app.is_suspended());
    assert_eq!(app.world.resource::<TickCounter>().unwrap().0, 1);
}

#[test]
fn tap_callback_suspending_app_skips_same_frame_system_tick() {
    use crate::app::{App, StepOutcome};
    use crate::input::event::contract::Event;
    use crate::input::event::gesture::Tap;
    use crate::input::event::input::PointerKind;
    use crate::surface::framebuf::FramebufSurface;
    use crate::surface::{InputEvent, PointerButton};
    use crate::types::{Dimension, Fixed};
    use crate::ui::builder::WidgetBuilder;
    use crate::ui::layout::LayoutStyle;
    use crate::ui::{Children, HitTarget, Parent};
    use alloc::collections::VecDeque;
    use alloc::rc::Rc;
    use core::cell::RefCell;

    let queue: Rc<RefCell<VecDeque<InputEvent>>> = Rc::new(RefCell::new(VecDeque::new()));
    let poll_queue = queue.clone();
    let surface = FramebufSurface::builder(32, 32, |_, _| {})
        .input(move || poll_queue.borrow_mut().pop_front())
        .build();
    let mut app = App::builder(surface).manual_clock().build();
    app.add_resource(TickCounter::default());
    app.add_system(count_ticks::system());
    let root = app.spawn_root().id();
    let target = WidgetBuilder::new(&mut app.world)
        .layout(LayoutStyle {
            width: Dimension::px(32),
            height: Dimension::px(32),
            ..LayoutStyle::default()
        })
        .id();
    app.world.insert(target, HitTarget);
    crate::input::event::binding::install_entity_event(
        &mut app.world,
        target,
        Tap::EVENT,
        suspend_on_tap::callback::<Tap, crate::input::event::callback::NodeContext>(),
    );
    app.world.insert(target, Parent(root));
    app.world.get_mut::<Children>(root).unwrap().0.push(target);

    // First step lays out root and runs the system once.
    app.try_step().unwrap();
    assert_eq!(app.world.resource::<TickCounter>().unwrap().0, 1);
    assert!(!app.is_suspended());

    // Tap suspends the app during input/gesture dispatch; systems must not run an extra tick.
    queue.borrow_mut().extend([
        InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        },
        InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        },
    ]);
    assert_eq!(app.try_step().unwrap(), StepOutcome::Idle);
    assert!(app.is_suspended());
    assert_eq!(app.world.resource::<TickCounter>().unwrap().0, 1);
}
