use super::*;
use crate::app::App;
use crate::app::plugin::{Plugin, PluginContext};
use crate::surface::{InputEvent, PointerButton, PointerKind};
use crate::types::Fixed;
use crate::ui::Hidden;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

#[test]
fn power_level_ordering_and_policy_idle_ladder() {
    assert!(PowerLevel::Active < PowerLevel::Dimmed);
    assert!(PowerLevel::Dimmed < PowerLevel::Ambient);
    assert!(PowerLevel::Ambient < PowerLevel::Standby);
    assert!(PowerLevel::Standby < PowerLevel::DeepSleep);

    assert!(!PowerLevel::Active.is_suspended());
    assert!(!PowerLevel::Dimmed.is_suspended());
    assert!(!PowerLevel::Ambient.is_suspended());
    assert!(PowerLevel::Standby.is_suspended());
    assert!(PowerLevel::DeepSleep.is_suspended());
    assert!(!PowerLevel::Dimmed.pauses_animations());
    assert!(PowerLevel::Ambient.pauses_animations());

    let policy = PowerPolicy::manual()
        .dim_after_ms(Some(1_000))
        .ambient_after_ms(Some(2_000))
        .standby_after_ms(Some(5_000))
        .deep_sleep_after_ms(Some(10_000));

    assert_eq!(
        policy.target_level_for(500, PowerLevel::DeepSleep),
        PowerLevel::Active
    );
    assert_eq!(
        policy.target_level_for(1_000, PowerLevel::DeepSleep),
        PowerLevel::Dimmed
    );
    assert_eq!(
        policy.target_level_for(2_500, PowerLevel::DeepSleep),
        PowerLevel::Ambient
    );
    assert_eq!(
        policy.target_level_for(5_000, PowerLevel::DeepSleep),
        PowerLevel::Standby
    );
    assert_eq!(
        policy.target_level_for(10_000, PowerLevel::DeepSleep),
        PowerLevel::DeepSleep
    );
    assert_eq!(
        policy.target_level_for(10_000, PowerLevel::Dimmed),
        PowerLevel::Dimmed
    );
    assert_eq!(
        policy
            .inhibit_deep_sleep(true)
            .target_level_for(60_000, PowerLevel::DeepSleep),
        PowerLevel::Standby
    );
}

#[test]
fn keep_awake_honors_mounted_visibility_and_excludes_hidden_or_detached_entities() {
    let mut app = App::headless(128, 128);
    let root = app.spawn_root().id();
    let policy = PowerPolicy::manual()
        .dim_after_ms(Some(1_000))
        .ambient_after_ms(Some(2_000))
        .standby_after_ms(Some(3_000));
    app.set_power_policy(policy);
    app.advance_ms(0);

    // 1. Detached entity (e.g. pooled LazyList row) with KeepAwake MUST NOT block idle sleep!
    let detached = app.world.spawn((KeepAwake::active(),));
    app.advance_clock_ns(3_100_000_000);
    app.step();
    assert_eq!(app.power_level(), PowerLevel::Standby);
    assert!(app.is_suspended());
    app.wake();
    assert_eq!(app.power_level(), PowerLevel::Active);
    let _ = detached;

    // 2. Mounted visible child with KeepAwake::at_least(Dimmed) clamps escalation at Dimmed.
    let parent_branch = app.world.spawn((crate::ui::Style::default(),));
    let child = app.world.spawn((KeepAwake::at_least(PowerLevel::Dimmed),));
    app.world.insert(parent_branch, crate::ui::Parent(root));
    app.world.insert(child, crate::ui::Parent(parent_branch));
    app.advance_clock_ns(5_000_000_000);
    app.step();
    assert_eq!(app.power_level(), PowerLevel::Dimmed);

    // 3. Hiding an ancestor (e.g. inactive TabContent) releases the wake lock immediately!
    app.world.insert(parent_branch, Hidden);
    app.step();
    assert_eq!(app.power_level(), PowerLevel::Standby);

    // 4. Unhiding parent and hiding child directly still releases wake lock.
    let _ = app.world.remove::<Hidden>(parent_branch);
    app.world.insert(child, Hidden);
    app.wake();
    app.advance_clock_ns(5_000_000_000);
    app.step();
    assert_eq!(app.power_level(), PowerLevel::Standby);
}

struct TapSpyPlugin {
    seen_downs: Rc<RefCell<usize>>,
    seen_moves: Rc<RefCell<usize>>,
    seen_ups: Rc<RefCell<usize>>,
    power_log: Rc<RefCell<Vec<(PowerLevel, PowerLevel)>>>,
}

impl Plugin for TapSpyPlugin {
    fn build(&mut self, _app: &mut PluginContext<'_>) {}

    fn on_power_level(&mut self, _world: &mut World, old: PowerLevel, new: PowerLevel) {
        self.power_log.borrow_mut().push((old, new));
    }

    fn on_event(&mut self, _world: &mut World, event: &InputEvent) -> bool {
        match event {
            InputEvent::PointerDown { .. } => *self.seen_downs.borrow_mut() += 1,
            InputEvent::PointerMove { .. } => *self.seen_moves.borrow_mut() += 1,
            InputEvent::PointerUp { .. } => *self.seen_ups.borrow_mut() += 1,
            _ => {}
        }
        false
    }
}

#[test]
fn wake_tap_absorbs_entire_pointer_gesture_without_leaking_orphan_move_or_up() {
    let mut app = App::headless(128, 128);
    let _root = app.spawn_root().id();
    let seen_downs = Rc::new(RefCell::new(0usize));
    let seen_moves = Rc::new(RefCell::new(0usize));
    let seen_ups = Rc::new(RefCell::new(0usize));
    let power_log = Rc::new(RefCell::new(Vec::new()));
    app.add_plugin(TapSpyPlugin {
        seen_downs: Rc::clone(&seen_downs),
        seen_moves: Rc::clone(&seen_moves),
        seen_ups: Rc::clone(&seen_ups),
        power_log: Rc::clone(&power_log),
    });
    app.set_power_policy(
        PowerPolicy::manual()
            .wake_on_input(true)
            .absorb_wake_tap(true),
    );
    app.step();
    app.render().unwrap();

    // Enter Ambient (AOD), then tap pointer id 7: entire Down -> Move -> Up gesture must be absorbed!
    app.set_power_level(PowerLevel::Ambient);
    assert_eq!(app.power_level(), PowerLevel::Ambient);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(32),
        y: Fixed::from_int(32),
        button: PointerButton::Primary,
    });
    assert_eq!(app.power_level(), PowerLevel::Active);
    assert_eq!(*seen_downs.borrow(), 0);

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(36),
        y: Fixed::from_int(36),
    });
    assert_eq!(*seen_moves.borrow(), 0);

    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(36),
        y: Fixed::from_int(36),
        button: PointerButton::Primary,
    });
    assert_eq!(*seen_ups.borrow(), 0);

    // Subsequent tap while Active MUST reach the application normally!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(32),
        y: Fixed::from_int(32),
        button: PointerButton::Primary,
    });
    assert_eq!(*seen_downs.borrow(), 1);

    // Regression: if PointerUp is dropped before re-entering Standby, waking via wake()
    // must NOT swallow the next tap's Move/Up.
    app.set_power_level(PowerLevel::Ambient);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
        button: PointerButton::Primary,
    });
    assert_eq!(*seen_downs.borrow(), 1);
    app.set_power_level(PowerLevel::Standby);
    app.wake();
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(20),
        y: Fixed::from_int(20),
        button: PointerButton::Primary,
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(24),
        y: Fixed::from_int(24),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(24),
        y: Fixed::from_int(24),
        button: PointerButton::Primary,
    });
    assert_eq!(*seen_downs.borrow(), 2);
    assert_eq!(*seen_moves.borrow(), 1);
    assert_eq!(*seen_ups.borrow(), 1);

    // Regression: focus loss also clears stale suppressed pointer before a fresh tap.
    app.set_power_level(PowerLevel::Ambient);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
        button: PointerButton::Primary,
    });
    app.send_input(InputEvent::HostFocus { focused: false });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 7,
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
        button: PointerButton::Primary,
    });
    assert_eq!(*seen_ups.borrow(), 2);

    assert_eq!(
        *power_log.borrow(),
        alloc::vec![
            (PowerLevel::Active, PowerLevel::Ambient),
            (PowerLevel::Ambient, PowerLevel::Active),
            (PowerLevel::Active, PowerLevel::Ambient),
            (PowerLevel::Ambient, PowerLevel::Active),
            (PowerLevel::Active, PowerLevel::Standby),
            (PowerLevel::Standby, PowerLevel::Active),
            (PowerLevel::Active, PowerLevel::Ambient),
            (PowerLevel::Ambient, PowerLevel::Active),
        ]
    );
}

#[test]
fn next_wake_ns_tracks_dirty_timers_and_idle_deadlines_and_returns_none_when_idle() {
    let mut app = App::headless(64, 64);
    let _root = app.spawn_root().id();
    app.advance_ms(0);
    app.render().unwrap();

    // Completely idle with manual policy -> None (MCU may sleep indefinitely until IRQ).
    assert_eq!(app.next_wake_ns(), None);

    // Dirty redraw pending -> immediate Some(0).
    app.request_redraw();
    assert_eq!(app.next_wake_ns(), Some(0));
    app.render().unwrap();
    assert_eq!(app.next_wake_ns(), None);

    // Idle policy with 2000ms dim timeout -> next_wake_ns reports remaining ~2s.
    app.set_power_policy(PowerPolicy::manual().dim_after_ms(Some(2_000)));
    assert_eq!(app.next_wake_ns(), Some(2_000_000_000));
    app.advance_clock_ns(500_000_000);
    assert_eq!(app.next_wake_ns(), Some(1_500_000_000));

    // A newly added timer needs one tick to arm (`Some(0)`), then reports remaining 300ms!
    let timer = crate::core::timer::generated::static_timer(
        crate::core::timer::generated::TimerSchedule::every(300),
        |_, _| {},
    );
    let timer_ent = app.add_timer(timer);
    assert_eq!(app.next_wake_ns(), Some(0));
    app.step();
    assert_eq!(app.next_wake_ns(), Some(300_000_000));
    let _ = app.world.despawn(timer_ent);

    // Transition to DeepSleep -> None.
    app.set_power_level(PowerLevel::DeepSleep);
    assert_eq!(app.next_wake_ns(), None);
}

#[test]
fn suspend_resume_and_while_suspended_unify_cleanly_onto_power_level() {
    let mut app = App::headless(64, 64);
    assert_eq!(app.power_level(), PowerLevel::Active);
    assert!(!app.is_suspended());

    app.suspend();
    assert_eq!(app.power_level(), PowerLevel::Standby);
    assert!(app.is_suspended());

    app.resume();
    assert_eq!(app.power_level(), PowerLevel::Active);
    assert!(!app.is_suspended());

    // while_suspended preserves prior Dimmed level on exit!
    app.set_power_level(PowerLevel::Dimmed);
    let called = app.while_suspended(|| 42u32);
    assert_eq!(called, 42);
    assert_eq!(app.power_level(), PowerLevel::Dimmed);
}

#[cfg(feature = "persistence")]
#[test]
fn persistence_plugin_flushes_on_both_standby_and_deep_sleep() {
    use crate::core::persistence::PersistencePlugin;
    use crate::core::reactive::Signal;
    use crate::core::storage::{MemoryStorage, SharedStorage, Storage};

    let storage = SharedStorage::new(MemoryStorage::new());
    let mut app = App::headless(64, 64);
    app.add_plugin(PersistencePlugin::new(storage.clone()));
    let sig = Signal::new(10u32);
    app.persistence()
        .register_signal("k1", sig.clone())
        .unwrap();
    app.step();

    // Mutating signal marks persistence dirty; Standby must flush it to storage.
    sig.set(11u32);
    assert_eq!(storage.read("k1").unwrap(), None);
    app.set_power_level(PowerLevel::Standby);
    let after_standby = storage.read("k1").unwrap().expect("flushed on Standby");

    // Mutating again while Standby then entering DeepSleep must also flush!
    sig.set(22u32);
    app.set_power_level(PowerLevel::DeepSleep);
    let after_deep = storage.read("k1").unwrap().expect("flushed on DeepSleep");
    assert_ne!(after_standby, after_deep);
}
