use super::*;
use crate::app::plugin::{Plugin, PluginContext};
use core::cell::Cell;

std::thread_local! {
    #[cfg_attr(target_os = "android", expect(clippy::missing_const_for_thread_local, reason = "Rust 1.97 Android TLS expansion flags an explicit const initializer"))]
    static SLEPT: Cell<u64> = const { Cell::new(0) };
}

#[test]
fn fps_limit_conversions_and_intervals() {
    assert_eq!(FpsLimit::default(), FpsLimit::unlimited());
    assert_eq!(FpsLimit::capped(0), FpsLimit::unlimited());
    assert_eq!(FpsLimit::capped(0).fps(), None);
    assert_eq!(FpsLimit::capped(0).frame_interval_ns(), None);

    assert_eq!(FpsLimit::from(0u32), FpsLimit::unlimited());
    assert_eq!(FpsLimit::from(60u32), FpsLimit::capped(60));
    assert_eq!(FpsLimit::from(None), FpsLimit::unlimited());
    assert_eq!(FpsLimit::from(Some(0)), FpsLimit::unlimited());
    assert_eq!(FpsLimit::from(Some(60)), FpsLimit::capped(60));
    let nz = core::num::NonZeroU32::new(90).unwrap();
    assert_eq!(FpsLimit::from(nz), FpsLimit::capped(90));
    assert_eq!(FpsLimit::capped(60).frame_interval_ns(), Some(16_666_666));

    let mut cap = FpsLimit::unlimited();
    cap.set(60);
    assert_eq!(cap.fps(), Some(60));
    cap.set(Some(30));
    assert_eq!(cap.fps(), Some(30));
    cap.set(None);
    assert_eq!(cap.fps(), None);
    cap.set(120);
    assert_eq!(cap.fps(), Some(120));
    cap.set(0);
    assert_eq!(cap.fps(), None);
    cap.set(nz);
    assert_eq!(cap.fps(), Some(90));
    cap.set(FpsLimit::unlimited());
    assert_eq!(cap.fps(), None);
}

#[test]
fn blocking_and_host_scheduling_share_deadlines_and_reanchor_after_stalls() {
    let mut pacing = FramePacing::new(|ns| SLEPT.set(SLEPT.get() + ns));
    SLEPT.set(0);
    assert_eq!(pacing.remaining_for(100, 10), 0);
    pacing.complete_for(100, Some(10), true);
    assert_eq!(SLEPT.get(), 0);
    assert_eq!(pacing.remaining_for(104, 10), 6);
    pacing.complete_for(104, Some(10), true);
    assert_eq!(SLEPT.get(), 6);
    assert_eq!(pacing.remaining_for(112, 10), 8);
    pacing.complete_for(500, Some(10), false);
    assert_eq!(pacing.remaining_for(500, 10), 10);
    assert_eq!(SLEPT.get(), 6);
    pacing.complete_for(510, Some(10), false);
    assert_eq!(pacing.remaining_for(511, 10), 9);
}

#[test]
fn dynamic_fps_limit_updates_deadlines_and_web_frame_skipping() {
    use crate::app::App;
    use crate::surface::framebuf::FramebufSurface;

    SLEPT.set(0);
    let mut app = App::builder(FramebufSurface::headless(16, 16))
        .manual_clock()
        .max_fps(30)
        .sleep(|ns| {
            SLEPT.set(SLEPT.get() + ns);
        })
        .build();

    // 30 FPS ≈ 33.33 ms period.
    assert_eq!(app.max_fps(), Some(30));
    assert_eq!(
        app.world.resource::<FpsLimit>().copied(),
        Some(FpsLimit::capped(30))
    );
    assert_eq!(remaining(&app.world), Some(0));
    assert!(!should_skip_frame(&mut app.world));
    complete(&mut app.world, false);
    // At t = 16 ms (60Hz RAF next callback), 30 FPS cap must skip this frame.
    app.advance_clock_ns(16_000_000);
    assert!(should_skip_frame(&mut app.world));
    // At t = 33.4 ms, deadline is reached -> do not skip.
    app.advance_clock_ns(17_400_000);
    assert!(!should_skip_frame(&mut app.world));
    complete(&mut app.world, false);

    // Dynamically switching to 120 FPS (~8.33 ms) rebases from the last anchor immediately:
    // advancing past 8.33 ms must reach 0 remaining (no sliding-horizon stall) and must not skip.
    app.set_max_fps(120);
    assert_eq!(app.max_fps(), Some(120));
    assert_eq!(app.world.resource::<FpsLimit>().unwrap().fps(), Some(120));
    assert!(remaining(&app.world).unwrap() <= 8_400_000);
    app.advance_clock_ns(8_400_000);
    assert_eq!(remaining(&app.world), Some(0));
    assert!(!should_skip_frame(&mut app.world));
    let slept_before_120 = SLEPT.get();
    complete(&mut app.world, true);
    assert_eq!(SLEPT.get(), slept_before_120);

    // Increasing FPS after elapsed time (10 -> 120 FPS after 16 ms) via direct FpsLimit
    // mutation must neither skip RAF nor sleep in blocking complete().
    app.world.resource_mut::<FpsLimit>().unwrap().set(10);
    app.advance_clock_ns(16_000_000);
    app.world.resource_mut::<FpsLimit>().unwrap().set(120);
    assert_eq!(remaining(&app.world), Some(0));
    assert!(!should_skip_frame(&mut app.world));
    let slept_before_raise = SLEPT.get();
    complete(&mut app.world, true);
    assert_eq!(SLEPT.get(), slept_before_raise);

    // Switching capped -> unlimited -> capped without an intervening tick resets the anchor cleanly.
    app.set_max_fps(10);
    complete(&mut app.world, false);
    app.advance_clock_ns(2_000_000);
    app.set_max_fps(None);
    assert_eq!(remaining(&app.world), None);
    app.set_max_fps(5);
    assert_eq!(remaining(&app.world), Some(0));

    // Switching to unlimited disables skipping and sleeping immediately,
    // and remaining() returns None so host loops fall back to native refresh pacing.
    app.set_max_fps(None);
    assert_eq!(app.max_fps(), None);
    assert_eq!(app.world.resource::<FpsLimit>().unwrap().fps(), None);
    assert_eq!(
        app.world
            .resource::<FpsLimit>()
            .unwrap()
            .frame_interval_ns(),
        None
    );
    assert!(!should_skip_frame(&mut app.world));
    assert_eq!(remaining(&app.world), None);
    let before = SLEPT.get();
    complete(&mut app.world, true);
    assert_eq!(SLEPT.get(), before);
}

#[test]
fn zero_and_none_builder_limits_yield_unlimited_and_pace_with_zero_allocs() {
    use crate::app::App;
    use crate::surface::framebuf::FramebufSurface;

    let app_none = App::builder(FramebufSurface::headless(16, 16))
        .manual_clock()
        .max_fps(None)
        .sleep(|_| {})
        .build();
    assert_eq!(app_none.max_fps(), None);
    assert_eq!(remaining(&app_none.world), None);

    let mut app = App::builder(FramebufSurface::headless(16, 16))
        .manual_clock()
        .max_fps(0)
        .sleep(|_| {})
        .build();
    assert_eq!(app.max_fps(), None);
    assert_eq!(
        app.world.resource::<FpsLimit>().copied(),
        Some(FpsLimit::unlimited())
    );
    assert_eq!(remaining(&app.world), None);

    let allocs = crate::test_support::tracked_allocations(|| {
        app.set_max_fps(60);
        assert_eq!(app.max_fps(), Some(60));
        assert_eq!(
            app.world
                .resource::<FpsLimit>()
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
        app.set_max_fps(None);
        assert_eq!(remaining(&app.world), None);
        complete(&mut app.world, false);
    });
    assert_eq!(
        allocs, 0,
        "FpsLimit pacing and updates must allocate 0 bytes"
    );
}

#[cfg(feature = "std")]
#[derive(Default)]
struct CapSchedule {
    step: u32,
}

#[cfg(feature = "std")]
#[crate::system]
fn mutate_fps_limit_from_system(schedule: res!(mut CapSchedule), cap: res!(mut FpsLimit)) {
    schedule.step += 1;
    match schedule.step {
        1 => cap.set(30),
        2 => cap.set(None),
        3 => cap.set(0),
        4 => cap.set(FpsLimit::capped(60)),
        _ => cap.set(FpsLimit::unlimited()),
    }
}

#[cfg(feature = "std")]
#[test]
fn system_can_mutate_fps_limit_resource_without_upfront_configuration() {
    use crate::app::App;
    use crate::surface::framebuf::FramebufSurface;

    let mut app = App::builder(FramebufSurface::headless(16, 16))
        .manual_clock()
        .build();
    app.add_resource(CapSchedule::default());
    app.add_system(mutate_fps_limit_from_system::system());
    app.spawn_root().id();

    // Default std app has FramePacing installed, yet remaining() is None while unlimited.
    assert_eq!(app.max_fps(), None);
    assert_eq!(remaining(&app.world), None);

    // Tick 1: system sets cap to 30 FPS.
    app.try_step().unwrap();
    assert_eq!(app.max_fps(), Some(30));
    assert!(remaining(&app.world).unwrap() > 30_000_000);

    // Tick 2: system clears cap with None -> remaining() immediately returns None.
    app.try_step().unwrap();
    assert_eq!(app.max_fps(), None);
    assert_eq!(remaining(&app.world), None);

    // Tick 3: system clears cap with 0 -> still unlimited.
    app.try_step().unwrap();
    assert_eq!(app.max_fps(), None);
    assert_eq!(remaining(&app.world), None);

    // Tick 4: system sets cap to 60 FPS -> remaining() reports active ~16.6 ms deadline.
    app.try_step().unwrap();
    assert_eq!(app.max_fps(), Some(60));
    assert!(remaining(&app.world).unwrap() > 15_000_000);

    // Tick 5: system resets with FpsLimit::unlimited().
    app.try_step().unwrap();
    assert_eq!(app.max_fps(), None);
    assert_eq!(remaining(&app.world), None);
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
fn set_max_fps_uses_default_pacing_with_zero_allocs_on_std() {
    use crate::app::App;

    let mut app = App::headless(16, 16);
    app.world.insert_resource(MonoClock::manual(0));

    // Unlimited by default even though FramePacing is installed on std.
    assert_eq!(app.max_fps(), None);
    assert_eq!(remaining(&app.world), None);

    app.set_max_fps(30);
    assert_eq!(app.max_fps(), Some(30));
    assert_eq!(
        app.world.resource::<FpsLimit>().copied(),
        Some(FpsLimit::capped(30))
    );
    assert!(!should_skip_frame(&mut app.world));
    complete(&mut app.world, false);
    app.advance_clock_ns(16_000_000);
    assert!(should_skip_frame(&mut app.world));
    assert!(remaining(&app.world).unwrap() > 16_000_000);

    // Subsequent updates and pacing ticks allocate 0 bytes.
    let allocs = crate::test_support::tracked_allocations(|| {
        app.set_max_fps(60);
        complete(&mut app.world, false);
        app.set_max_fps(None);
        assert_eq!(remaining(&app.world), None);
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
