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
    app.world
        .resource_mut::<FrameRateLimit>()
        .unwrap()
        .set_fps(Some(120));
    assert!(remaining(&app.world).unwrap() <= 8_400_000);

    // Switching to uncapped disables skipping and sleeping immediately.
    app.world
        .resource_mut::<FrameRateLimit>()
        .unwrap()
        .set_fps(None);
    assert!(!should_skip_frame(&mut app.world));
    assert_eq!(remaining(&app.world), Some(0));
    let before = SLEPT.get();
    complete(&mut app.world, true);
    assert_eq!(SLEPT.get(), before);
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
        commands.exit_app();
    }
}

#[test]
fn commands_exit_app_triggers_clean_quit_and_plugin_hooks() {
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
