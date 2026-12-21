use super::*;
use crate::types::Fixed;

fn tap(entity: Entity) -> GestureEvent {
    GestureEvent::Tap {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target: entity,
    }
}

#[test]
fn first_tap_records_count_one() {
    let mut world = World::default();
    assert!(world.resource::<MultiTapTracker>().is_none());
    let e = world.spawn_empty();
    observe_gesture(&mut world, &tap(e), 100);
    assert!(world.resource::<MultiTapTracker>().is_some());
    assert_eq!(current_count(&world, e), 1);
}

#[test]
fn within_window_increments() {
    let mut world = World::default();
    world.insert_resource(MultiTapTracker::new());
    let e = world.spawn_empty();
    observe_gesture(&mut world, &tap(e), 100);
    observe_gesture(&mut world, &tap(e), 200);
    observe_gesture(&mut world, &tap(e), 350);
    assert_eq!(current_count(&world, e), 3);
}

#[test]
fn outside_window_resets() {
    let mut world = World::default();
    world.insert_resource(MultiTapTracker::new());
    let e = world.spawn_empty();
    observe_gesture(&mut world, &tap(e), 100);
    observe_gesture(&mut world, &tap(e), 500);
    assert_eq!(current_count(&world, e), 1);
}

#[test]
fn different_target_resets() {
    let mut world = World::default();
    world.insert_resource(MultiTapTracker::new());
    let a = world.spawn_empty();
    let b = world.spawn_empty();
    observe_gesture(&mut world, &tap(a), 100);
    observe_gesture(&mut world, &tap(b), 200);
    assert_eq!(current_count(&world, a), 1);
    assert_eq!(current_count(&world, b), 1);
}

#[test]
fn current_count_unrelated_entity_defaults_one() {
    let mut world = World::default();
    world.insert_resource(MultiTapTracker::new());
    let a = world.spawn_empty();
    let b = world.spawn_empty();
    observe_gesture(&mut world, &tap(a), 100);
    assert_eq!(current_count(&world, b), 1);
}

#[test]
fn current_count_missing_resource_returns_one() {
    let world = World::default();
    let e = Entity {
        id: 0,
        generation: 0,
    };
    assert_eq!(current_count(&world, e), 1);
}

#[test]
fn now_ms_zero_never_accumulates() {
    let mut world = World::default();
    world.insert_resource(MultiTapTracker::new());
    let e = world.spawn_empty();
    observe_gesture(&mut world, &tap(e), 0);
    observe_gesture(&mut world, &tap(e), 0);
    observe_gesture(&mut world, &tap(e), 0);
    assert_eq!(current_count(&world, e), 1);
}

#[test]
fn non_tap_event_ignored() {
    let mut world = World::default();
    world.insert_resource(MultiTapTracker::new());
    let e = world.spawn_empty();
    let drag = GestureEvent::DragStart {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target: e,
    };
    observe_gesture(&mut world, &drag, 100);
    assert!(world.resource::<MultiTapTracker>().unwrap().last.is_none());
}
