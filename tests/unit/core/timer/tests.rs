use super::generated::{TimerSchedule, static_timer};
use super::*;
use crate::test_support::tracked_allocations;
use core::sync::atomic::{AtomicU32, Ordering};

static FIRE_COUNT: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "std")]
static COUNTER_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_counter() -> impl Drop {
    #[cfg(feature = "std")]
    {
        COUNTER_SERIAL.lock().unwrap_or_else(|p| p.into_inner())
    }
    #[cfg(not(feature = "std"))]
    {
        ()
    }
}

fn count_cb(_entity: Entity, _commands: DeferredCommands<'_>) {
    FIRE_COUNT.fetch_add(1, Ordering::SeqCst);
}

fn cancel_cb(entity: Entity, mut commands: DeferredCommands<'_>) {
    FIRE_COUNT.fetch_add(1, Ordering::SeqCst);
    commands.remove::<Timer>(entity);
}

#[derive(Debug, PartialEq, Eq)]
struct Fired(u32);

impl crate::ecs::Component for Fired {}

fn mark_cb(entity: Entity, mut commands: DeferredCommands<'_>) {
    let next = FIRE_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    commands.insert(entity, Fired(next));
}

fn ordered_cb(entity: Entity, mut commands: DeferredCommands<'_>) {
    commands.insert(entity, Fired(1));
    commands.insert(entity, Fired(2));
}

fn panic_cb(entity: Entity, mut commands: DeferredCommands<'_>) {
    commands.insert(entity, Fired(99));
    panic!("timer callback failed");
}

struct Pulse;

impl crate::input::event::contract::Event for Pulse {
    type Route = crate::input::event::contract::EntityNotification;
    type Source = crate::input::event::contract::WidgetSource<Fired>;
    type Options = ();
}

fn submit_cb(entity: Entity, mut commands: DeferredCommands<'_>) {
    let next = FIRE_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    commands.insert(entity, Fired(next));
    commands.emit_always(entity, Pulse);
    commands.insert(entity, Fired(99));
}

fn remove_then_submit_cb(entity: Entity, mut commands: DeferredCommands<'_>) {
    commands.insert(entity, Fired(1));
    commands.remove::<Timer>(entity);
    commands.emit_always(entity, Pulse);
}

fn submission_failed(result: Result<(), CommandError>) {
    assert!(matches!(
        result,
        Err(CommandError::Commit(
            crate::ecs::CommandCommitError::MissingService { .. }
        ))
    ));
}

fn reset_count() {
    FIRE_COUNT.store(0, Ordering::SeqCst);
}

fn fresh_world() -> World {
    let mut world = World::new();
    world.insert_resource(MonoClock::manual(0));
    world
}

fn set_ms(world: &mut World, now_ms: u64) {
    world.resource_mut::<MonoClock>().unwrap().set_ms(now_ms);
}

fn add(world: &mut World, schedule: TimerSchedule, callback: StaticTimerCallback) -> Entity {
    install(world, static_timer(schedule, callback))
}

fn tick(world: &mut World, now_ms: u32) {
    set_ms(world, u64::from(now_ms));
    timer_system(world).unwrap();
}

#[test]
fn scheduler_stops_after_the_last_timer_and_resumes_on_installation() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let mut scheduler = crate::ecs::SystemScheduler::new();
    scheduler.add(timer_system::system());
    scheduler.run_all(&mut world).unwrap();
    assert_eq!(scheduler.iter().next().unwrap().call_count, 0);
    assert!(world.resource::<TimerRuntime>().is_none());

    for cycle in 0..2 {
        let now = cycle * 100;
        set_ms(&mut world, now);
        let entity = add(&mut world, TimerSchedule::after(10), count_cb);
        scheduler.run_all(&mut world).unwrap();
        assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), cycle as u32);
        set_ms(&mut world, now + 10);
        scheduler.run_all(&mut world).unwrap();
        assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), cycle as u32 + 1);
        assert!(!world.has::<Timer>(entity));
        let calls = scheduler.iter().next().unwrap().call_count;
        assert_eq!(calls, (cycle + 1) as u32 * 2);
        let allocations = tracked_allocations(|| {
            scheduler.run_all(&mut world).unwrap();
        });
        assert_eq!(allocations, 0);
        assert_eq!(scheduler.iter().next().unwrap().call_count, calls);
        assert_eq!(scheduler.iter().next().unwrap().last_us, 0);
    }
}

#[test]
fn pause_freezes_then_resume_restores_remaining_period() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let entity = add(&mut world, TimerSchedule::every(100), count_cb);
    tick(&mut world, 0);

    world.get_mut::<Timer>(entity).unwrap().pause(60);
    for step in [100, 200, 300] {
        tick(&mut world, step);
    }
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 0);

    world.get_mut::<Timer>(entity).unwrap().resume(300);
    tick(&mut world, 339);
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 0);
    tick(&mut world, 340);
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 1);
}

#[test]
fn pause_and_resume_are_idempotent() {
    let mut world = fresh_world();
    let entity = add(&mut world, TimerSchedule::every(100), count_cb);
    tick(&mut world, 0);

    let timer = world.get_mut::<Timer>(entity).unwrap();
    timer.pause(50);
    timer.pause(70);
    timer.resume(200);
    assert_eq!(timer.next_at_ms, 250);

    timer.resume(300);
    assert_eq!(timer.next_at_ms, 250);
}

#[test]
fn wrap_boundary_does_not_lose_a_fire() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let pre_wrap = u32::MAX - 50;
    let entity = add(&mut world, TimerSchedule::every(100), count_cb);

    tick(&mut world, pre_wrap);
    assert_eq!(world.get::<Timer>(entity).unwrap().next_at_ms, 49);
    tick(&mut world, 48);
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 0);
    tick(&mut world, 49);
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 1);
}

#[test]
fn schedules_fire_with_reset_drift_and_remove_at_their_bounds() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();

    let after = add(&mut world, TimerSchedule::after(50), count_cb);
    tick(&mut world, 0);
    tick(&mut world, 50);
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 1);
    assert!(world.get::<Timer>(after).is_none());

    reset_count();
    let repeat = add(&mut world, TimerSchedule::repeat(3, 100), count_cb);
    tick(&mut world, 0);
    for step in [100, 200, 300] {
        tick(&mut world, step);
    }
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 3);
    assert!(world.get::<Timer>(repeat).is_none());

    reset_count();
    let until = add(&mut world, TimerSchedule::until(250, 100), count_cb);
    tick(&mut world, 0);
    for step in [100, 200, 300] {
        tick(&mut world, step);
    }
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 2);
    assert!(world.get::<Timer>(until).is_none());

    reset_count();
    let every = add(&mut world, TimerSchedule::every(100), count_cb);
    tick(&mut world, 0);
    tick(&mut world, 100);
    tick(&mut world, 250);
    tick(&mut world, 349);
    tick(&mut world, 350);
    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 3);
    assert!(world.get::<Timer>(every).is_some());
}

#[test]
fn callback_commands_apply_before_lifecycle_update() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let entity = add(&mut world, TimerSchedule::every(10), cancel_cb);
    struct CompletionCount(usize);
    world.insert_resource(CompletionCount(0));
    world.set_callback_observer(|world| {
        assert!(world.query::<Timer>().iter().next().is_none());
        world.resource_mut::<CompletionCount>().unwrap().0 += 1;
    });

    tick(&mut world, 0);
    tick(&mut world, 10);

    assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 1);
    assert!(world.get::<Timer>(entity).is_none());
    assert_eq!(world.resource::<CompletionCount>().unwrap().0, 1);
}

#[test]
fn callback_commands_apply_in_source_order() {
    let mut world = fresh_world();
    let entity = add(&mut world, TimerSchedule::after(10), ordered_cb);

    tick(&mut world, 0);
    tick(&mut world, 10);

    assert_eq!(world.get::<Fired>(entity), Some(&Fired(2)));
}

#[test]
fn submission_failures_advance_each_schedule_without_repeating_the_same_call() {
    let _guard = lock_counter();
    for (schedule, remaining, ends_at_second_call) in [
        (TimerSchedule::after(10), None, true),
        (TimerSchedule::every(10), Some(TimerMode::Every), false),
        (
            TimerSchedule::repeat(2, 10),
            Some(TimerMode::Repeat { remaining: 1 }),
            true,
        ),
        (TimerSchedule::until(10, 10), None, true),
        (
            TimerSchedule::until(25, 10),
            Some(TimerMode::Until { deadline_ms: 25 }),
            true,
        ),
    ] {
        reset_count();
        let mut world = fresh_world();
        let entity = add(&mut world, schedule, submit_cb);
        tick(&mut world, 0);
        set_ms(&mut world, 10);
        submission_failed(timer_system(&mut world));
        assert_eq!(world.get::<Fired>(entity), Some(&Fired(1)));
        assert_eq!(world.get::<Timer>(entity).map(Timer::mode), remaining);
        if let Some(timer) = world.get::<Timer>(entity) {
            assert_eq!(timer.next_at_ms, 20);
        }
        assert!(world.resource::<TimerRuntime>().is_some());
        assert_eq!(tracked_allocations(|| tick(&mut world, 10)), 0);
        assert_eq!(FIRE_COUNT.load(Ordering::SeqCst), 1);
        set_ms(&mut world, 20);
        let allocations = tracked_allocations(|| {
            if remaining.is_some() {
                submission_failed(timer_system(&mut world));
            } else {
                timer_system(&mut world).unwrap();
            }
        });
        assert_eq!(allocations, 0);
        assert_eq!(world.get::<Timer>(entity).is_none(), ends_at_second_call);
        assert_eq!(
            FIRE_COUNT.load(Ordering::SeqCst),
            if remaining.is_some() { 2 } else { 1 }
        );
    }
}

#[test]
fn submission_error_survives_timer_removal_and_stops_remaining_timers() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let first = add(&mut world, TimerSchedule::every(10), remove_then_submit_cb);
    let second = add(&mut world, TimerSchedule::after(10), mark_cb);
    tick(&mut world, 0);
    set_ms(&mut world, 10);
    submission_failed(timer_system(&mut world));
    assert!(world.get::<Timer>(first).is_none());
    assert_eq!(world.get::<Fired>(first), Some(&Fired(1)));
    assert!(world.get::<Fired>(second).is_none());
    assert_eq!(tracked_allocations(|| tick(&mut world, 10)), 0);
    assert_eq!(world.get::<Fired>(second), Some(&Fired(1)));
    assert!(world.get::<Timer>(second).is_none());
}

#[test]
fn callback_panic_discards_commands_and_restores_runtime() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let panicking = add(&mut world, TimerSchedule::every(10), panic_cb);
    tick(&mut world, 0);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tick(&mut world, 10);
    }));
    assert!(result.is_err());
    assert!(world.get::<Fired>(panicking).is_none());

    let _ = world.remove::<Timer>(panicking);
    let healthy = add(&mut world, TimerSchedule::after(1), mark_cb);
    tick(&mut world, 10);
    tick(&mut world, 11);
    assert_eq!(world.get::<Fired>(healthy), Some(&Fired(1)));
}

#[test]
fn bound_timer_cannot_move_between_worlds_after_installation() {
    let first = fresh_world();
    let timer = Timer::new(
        TimerSchedule::every(10),
        TimerCallback::Static(count_cb),
        Some(first.id()),
    );

    let mut second = fresh_world();
    let seed = add(&mut second, TimerSchedule::after(1), count_cb);
    let _ = second.remove::<Timer>(seed);
    let entity = second.spawn_empty();
    second.insert(entity, timer);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tick(&mut second, 0);
    }));
    assert!(result.is_err());
}

#[test]
fn warmed_tick_reuses_entity_and_command_buffers() {
    let _guard = lock_counter();
    reset_count();
    let mut world = fresh_world();
    let entity = add(&mut world, TimerSchedule::every(1), mark_cb);
    world.insert(entity, Fired(0));

    tick(&mut world, 0);
    tick(&mut world, 1);
    let allocations = tracked_allocations(|| tick(&mut world, 2));

    assert_eq!(allocations, 0);
    assert_eq!(world.get::<Fired>(entity), Some(&Fired(2)));
}

#[test]
#[should_panic(expected = "timer repeat count must be greater than zero")]
fn repeat_zero_panics() {
    let _ = TimerSchedule::repeat(0, 100);
}
