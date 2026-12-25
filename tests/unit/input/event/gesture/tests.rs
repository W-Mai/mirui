use crate::ecs::Entity;
use crate::input::event::input::InputEvent;
use crate::types::Fixed;

use super::recognizer::GestureState;
use super::*;

fn entity(id: u32) -> Entity {
    Entity { id, generation: 0 }
}

#[test]
fn pointer_category_is_part_of_capture_identity() {
    use crate::surface::PointerKind;
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: PointerKind::Mouse,
            id: 0,
            x: 10.into(),
            y: 10.into(),
        },
        0,
        Some(entity(1)),
        &mut events,
    );
    for event in [
        InputEvent::PointerLeave {
            kind: PointerKind::Mouse,
            id: 0,
        },
        InputEvent::PointerEnter {
            kind: PointerKind::Mouse,
            id: 0,
        },
    ] {
        rec.update(&event, 5, None, &mut events);
        assert_eq!(rec.state, GestureState::Pending);
        assert_eq!(rec.captured_target(), Some(entity(1)));
        assert!(events.buffer.is_empty());
    }
    for kind in [PointerKind::Touch, PointerKind::Pen, PointerKind::Unknown] {
        for event in [
            InputEvent::PointerMove {
                kind,
                id: 0,
                x: 100.into(),
                y: 100.into(),
            },
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind,
                id: 0,
                x: 100.into(),
                y: 100.into(),
            },
            InputEvent::PointerCancel {
                kind,
                id: 0,
                x: 100.into(),
                y: 100.into(),
            },
        ] {
            rec.update(&event, 10, None, &mut events);
            assert_eq!(rec.state, GestureState::Pending);
            assert!(events.buffer.is_empty());
        }
    }
    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: PointerKind::Touch,
            id: 0,
            x: 20.into(),
            y: 10.into(),
        },
        20,
        Some(entity(1)),
        &mut events,
    );
    assert_eq!(rec.state, GestureState::MultiPending);
    rec.update(
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: PointerKind::Unknown,
            id: 0,
            x: 20.into(),
            y: 10.into(),
        },
        30,
        None,
        &mut events,
    );
    assert_eq!(rec.state, GestureState::MultiPending);
    rec.update(
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: PointerKind::Touch,
            id: 0,
            x: 20.into(),
            y: 10.into(),
        },
        40,
        None,
        &mut events,
    );
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn tap_on_quick_release() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(1);

    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        },
        0,
        Some(target),
        &mut events,
    );
    assert!(events.buffer.is_empty());

    rec.update(
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        },
        100,
        None,
        &mut events,
    );
    assert_eq!(events.buffer.len(), 1);
    assert!(matches!(events.buffer[0], GestureEvent::Tap { .. }));
}

#[test]
fn drag_after_threshold() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(2);

    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(10),
            y: Fixed::from_int(10),
        },
        0,
        Some(target),
        &mut events,
    );

    rec.update(
        &InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(25),
            y: Fixed::from_int(10),
        },
        50,
        None,
        &mut events,
    );
    assert_eq!(events.buffer.len(), 2);
    assert!(matches!(events.buffer[0], GestureEvent::DragStart { .. }));
    assert!(matches!(events.buffer[1], GestureEvent::DragMove { .. }));

    events.clear();
    rec.update(
        &InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(30),
            y: Fixed::from_int(10),
        },
        80,
        None,
        &mut events,
    );
    assert_eq!(events.buffer.len(), 1);
    assert!(matches!(events.buffer[0], GestureEvent::DragMove { .. }));

    events.clear();
    rec.update(
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(30),
            y: Fixed::from_int(10),
        },
        100,
        None,
        &mut events,
    );
    assert_eq!(events.buffer.len(), 1);
    assert!(matches!(events.buffer[0], GestureEvent::DragEnd { .. }));
}

#[test]
fn diagonal_touch_jitter_stays_a_tap() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(20);

    down(&mut rec, 0, 50, 50, 0, Some(target), &mut events);
    motion(&mut rec, 0, 57, 57, 40, &mut events);
    assert!(events.buffer.is_empty());
    up(&mut rec, 0, 57, 57, 80, &mut events);

    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { .. }]
    ));
}

#[test]
fn long_press_fires() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(3);

    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        },
        1000,
        Some(target),
        &mut events,
    );

    rec.check_long_press(1400, &mut events);
    assert!(events.buffer.is_empty());

    rec.check_long_press(1501, &mut events);
    assert_eq!(events.buffer.len(), 1);
    assert!(matches!(events.buffer[0], GestureEvent::LongPress { .. }));
}

fn down(
    rec: &mut GestureRecognizer,
    id: u8,
    x: i32,
    y: i32,
    t: u32,
    target: Option<Entity>,
    ev: &mut GestureEvents,
) {
    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        },
        t,
        target,
        ev,
    );
}

fn motion(rec: &mut GestureRecognizer, id: u8, x: i32, y: i32, t: u32, ev: &mut GestureEvents) {
    rec.update(
        &InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        },
        t,
        None,
        ev,
    );
}

fn up(rec: &mut GestureRecognizer, id: u8, x: i32, y: i32, t: u32, ev: &mut GestureEvents) {
    rec.update(
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        },
        t,
        None,
        ev,
    );
}

fn cancel(rec: &mut GestureRecognizer, id: u8, x: i32, y: i32, t: u32, ev: &mut GestureEvents) {
    rec.update(
        &InputEvent::PointerCancel {
            kind: crate::input::event::input::PointerKind::Mouse,
            id,
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        },
        t,
        None,
        ev,
    );
}

#[test]
fn pending_cancel_never_becomes_a_tap_and_resets_the_recognizer() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(21);

    down(&mut rec, 0, 10, 10, 0, Some(target), &mut events);
    cancel(&mut rec, 0, 10, 10, 20, &mut events);
    assert!(events.buffer.is_empty());
    assert_eq!(rec.state, GestureState::Idle);

    down(&mut rec, 0, 10, 10, 30, Some(target), &mut events);
    up(&mut rec, 0, 10, 10, 40, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { .. }]
    ));
}

#[test]
fn active_drag_cancel_emits_cancel_without_end() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(22);

    down(&mut rec, 0, 10, 10, 0, Some(target), &mut events);
    motion(&mut rec, 0, 30, 10, 10, &mut events);
    events.clear();
    cancel(&mut rec, 0, 34, 12, 20, &mut events);

    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::DragCancel { target: actual, .. }] if *actual == target
    ));
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn suspend_cancels_active_drag_at_last_position() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(23);

    down(&mut rec, 0, 5, 7, 0, Some(target), &mut events);
    motion(&mut rec, 0, 25, 27, 10, &mut events);
    events.clear();
    rec.update(&InputEvent::AppSuspend, 20, None, &mut events);

    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::DragCancel { x, y, .. }]
            if *x == Fixed::from_int(25) && *y == Fixed::from_int(27)
    ));
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn pinch_recognised_when_distance_grows() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(10);

    // f0 at (100, 100), f1 at (200, 100) → initial dist 100.
    down(&mut rec, 0, 100, 100, 0, Some(target), &mut events);
    down(&mut rec, 1, 200, 100, 5, Some(target), &mut events);
    events.clear();

    // Pull f1 to (300, 100) → dist 200, scale 2.0, well over threshold.
    motion(&mut rec, 1, 300, 100, 20, &mut events);

    let pinch = events
        .buffer
        .iter()
        .find(|e| matches!(e, GestureEvent::Pinch { .. }));
    assert!(pinch.is_some(), "expected Pinch, got {:?}", events.buffer);
    if let Some(GestureEvent::Pinch {
        scale_delta,
        target: t,
        ..
    }) = pinch
    {
        // scale ≈ 2.0
        assert!(
            scale_delta.to_int() == 2 || scale_delta.to_int() == 1,
            "scale not ~2: {:?}",
            scale_delta
        );
        assert_eq!(*t, target);
    }
}

#[test]
fn rotate_recognised_when_angle_changes() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(11);

    // Two fingers on horizontal axis, separated by 100 px.
    down(&mut rec, 0, 100, 100, 0, Some(target), &mut events);
    down(&mut rec, 1, 200, 100, 5, Some(target), &mut events);
    events.clear();

    // Rotate the pair 90° — f1 moves to (150, 50), f0 to (150, 150).
    motion(&mut rec, 0, 150, 150, 20, &mut events);
    motion(&mut rec, 1, 150, 50, 25, &mut events);

    let rotate = events
        .buffer
        .iter()
        .find(|e| matches!(e, GestureEvent::Rotate { .. }));
    assert!(rotate.is_some(), "expected Rotate, got {:?}", events.buffer);
}

#[test]
fn second_finger_during_drag_is_ignored() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(12);

    // Single-finger drag.
    down(&mut rec, 0, 0, 0, 0, Some(target), &mut events);
    motion(&mut rec, 0, 50, 0, 10, &mut events);
    assert!(matches!(
        events.buffer.first(),
        Some(GestureEvent::DragStart { .. })
    ));
    events.clear();

    // Second finger arrives mid-drag — must NOT promote to MultiPending.
    down(&mut rec, 1, 100, 0, 15, None, &mut events);
    motion(&mut rec, 0, 75, 0, 20, &mut events);

    // Drag continues on f0; no Pinch / Rotate emitted.
    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::DragMove { .. }))
    );
    assert!(
        !events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::Pinch { .. }))
    );
    assert!(
        !events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::Rotate { .. }))
    );
}

#[test]
fn lift_one_of_two_fingers_ends_multi_touch() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(13);

    down(&mut rec, 0, 100, 100, 0, Some(target), &mut events);
    down(&mut rec, 1, 200, 100, 5, Some(target), &mut events);
    motion(&mut rec, 1, 300, 100, 20, &mut events); // pinch active
    events.clear();

    // Lift f1 → multi-touch ends, recogniser back to Idle.
    up(&mut rec, 1, 300, 100, 30, &mut events);
    assert_eq!(rec.state, GestureState::Idle);

    // f0 still moving must NOT produce DragMove (recogniser fully reset).
    motion(&mut rec, 0, 200, 200, 50, &mut events);
    assert!(
        !events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::DragMove { .. }))
    );
}

#[test]
fn scroll_claimed_suppresses_gesture() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let target = entity(4);

    rec.update(
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(10),
            y: Fixed::from_int(10),
        },
        0,
        Some(target),
        &mut events,
    );
    rec.scroll_claimed = true;

    rec.update(
        &InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        },
        50,
        None,
        &mut events,
    );
    assert!(events.buffer.is_empty());

    rec.update(
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(50),
            y: Fixed::from_int(50),
        },
        100,
        None,
        &mut events,
    );
    assert!(events.buffer.is_empty());
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn simultaneous_taps_on_distinct_widgets_both_fire() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let btn_a = entity(30);
    let btn_b = entity(31);

    down(&mut rec, 0, 20, 20, 0, Some(btn_a), &mut events);
    down(&mut rec, 1, 200, 20, 5, Some(btn_b), &mut events);
    assert_eq!(rec.state, GestureState::Pending);
    assert!(events.buffer.is_empty());

    up(&mut rec, 1, 200, 20, 25, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { target, .. }] if *target == btn_b
    ));
    events.clear();

    up(&mut rec, 0, 20, 20, 40, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { target, .. }] if *target == btn_a
    ));
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn tap_on_button_succeeds_while_another_pointer_is_dragging() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let stick = entity(32);
    let fire = entity(33);

    down(&mut rec, 0, 30, 30, 0, Some(stick), &mut events);
    motion(&mut rec, 0, 60, 30, 10, &mut events);
    assert!(matches!(
        events.buffer.first(),
        Some(GestureEvent::DragStart { target, .. }) if *target == stick
    ));
    events.clear();

    // Tap fire button while still holding and moving stick.
    down(&mut rec, 1, 240, 30, 15, Some(fire), &mut events);
    motion(&mut rec, 0, 75, 30, 20, &mut events);
    up(&mut rec, 1, 240, 30, 30, &mut events);

    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::DragMove { target, .. } if *target == stick))
    );
    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::Tap { target, .. } if *target == fire))
    );
    events.clear();

    // Stick drag continues and ends cleanly.
    motion(&mut rec, 0, 90, 30, 40, &mut events);
    up(&mut rec, 0, 90, 30, 50, &mut events);
    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::DragEnd { target, .. } if *target == stick))
    );
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn cancel_or_scroll_claim_only_affects_the_matching_pointer() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let list = entity(34);
    let action = entity(35);

    down(&mut rec, 0, 20, 20, 0, Some(list), &mut events);
    rec.claim_scroll((crate::input::event::input::PointerKind::Mouse, 0));
    down(&mut rec, 1, 180, 20, 10, Some(action), &mut events);
    motion(&mut rec, 0, 20, 80, 20, &mut events);
    up(&mut rec, 1, 180, 20, 30, &mut events);

    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { target, .. }] if *target == action
    ));
    events.clear();

    // Cancelling one dragging pointer leaves a second dragging pointer alive.
    up(&mut rec, 0, 20, 80, 40, &mut events);
    down(&mut rec, 0, 10, 10, 50, Some(list), &mut events);
    motion(&mut rec, 0, 40, 10, 60, &mut events);
    down(&mut rec, 1, 100, 10, 65, Some(action), &mut events);
    motion(&mut rec, 1, 130, 10, 70, &mut events);
    events.clear();

    cancel(&mut rec, 0, 40, 10, 80, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::DragCancel { target, .. }] if *target == list
    ));
    events.clear();

    up(&mut rec, 1, 130, 10, 90, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::DragEnd { target, .. }] if *target == action
    ));
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn second_finger_on_empty_background_does_not_hijack_button_tap_or_drag() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let btn = entity(40);

    // 1. Tap on btn while second finger touches empty background (None).
    down(&mut rec, 0, 20, 20, 0, Some(btn), &mut events);
    down(&mut rec, 1, 200, 200, 5, None, &mut events);
    assert_eq!(
        rec.state,
        GestureState::Pending,
        "targetless second finger must not promote button press into MultiPending"
    );
    motion(&mut rec, 1, 250, 200, 10, &mut events);
    up(&mut rec, 1, 250, 200, 15, &mut events);
    assert!(events.buffer.is_empty());

    up(&mut rec, 0, 20, 20, 25, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { target, .. }] if *target == btn
    ));
    assert_eq!(rec.state, GestureState::Idle);
    events.clear();

    // 2. Drag on btn starting after second finger landed on empty background.
    down(&mut rec, 0, 20, 20, 40, Some(btn), &mut events);
    down(&mut rec, 1, 200, 200, 45, None, &mut events);
    motion(&mut rec, 0, 50, 20, 55, &mut events);
    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::DragStart { target, .. } if *target == btn))
    );
    events.clear();
    up(&mut rec, 0, 50, 20, 70, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::DragEnd { target, .. }] if *target == btn
    ));
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn release_finger_under_external_scroll_claimed_clears_multi_state() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    let canvas = entity(41);
    let side_btn = entity(42);

    // Pair fingers 0 and 1 into MultiPending, plus an independent finger 2 on side_btn.
    down(&mut rec, 0, 100, 100, 0, Some(canvas), &mut events);
    down(&mut rec, 1, 200, 100, 5, Some(canvas), &mut events);
    down(&mut rec, 2, 10, 10, 8, Some(side_btn), &mut events);
    assert_eq!(rec.state, GestureState::MultiPending);

    // External scroll claim while Multi pair is active; releasing finger 0 must clear `multi`.
    rec.scroll_claimed = true;
    up(&mut rec, 0, 100, 100, 20, &mut events);
    assert_eq!(
        rec.state,
        GestureState::Pending,
        "releasing a multi finger under scroll_claimed must clear self.multi"
    );
    assert_eq!(rec.captured_target(), Some(side_btn));

    // Releasing the remaining finger resets scroll_claimed and returns to Idle.
    up(&mut rec, 2, 10, 10, 30, &mut events);
    assert_eq!(rec.state, GestureState::Idle);
    assert!(!rec.scroll_claimed);
}

#[cfg(feature = "std")]
#[test]
fn concurrent_multi_pointer_pinch_rotate_and_drag_zero_alloc() {
    let mut rec = GestureRecognizer::new();
    let mut events = GestureEvents::new();
    events.buffer.reserve(8);
    let canvas = entity(50);
    let stick = entity(51);

    // Warm up slots before measuring steady-state multi-pointer allocations.
    down(&mut rec, 0, 100, 100, 0, Some(canvas), &mut events);
    down(&mut rec, 1, 200, 100, 5, Some(canvas), &mut events);
    down(&mut rec, 2, 20, 20, 8, Some(stick), &mut events);
    motion(&mut rec, 2, 50, 20, 12, &mut events);
    events.clear();

    let allocs = crate::test_support::tracked_allocations(|| {
        for step in 0..8 {
            let t = 20 + step * 16;
            motion(
                &mut rec,
                0,
                90 - step as i32 * 4,
                100 + step as i32 * 5,
                t,
                &mut events,
            );
            motion(
                &mut rec,
                1,
                210 + step as i32 * 4,
                100 - step as i32 * 5,
                t + 4,
                &mut events,
            );
            motion(&mut rec, 2, 55 + step as i32 * 3, 20, t + 8, &mut events);
            events.clear();
        }
        up(&mut rec, 0, 60, 140, 200, &mut events);
        up(&mut rec, 2, 80, 20, 210, &mut events);
        events.clear();
    });
    assert_eq!(
        allocs, 0,
        "concurrent multi-pointer pinch/rotate/drag recognition must not allocate"
    );
    assert_eq!(rec.state, GestureState::Idle);
}

#[test]
fn core_only_recognizer_handles_tap_and_drag_without_extended_gestures_until_enabled() {
    let mut rec = GestureRecognizer::core_only();
    let mut events = GestureEvents::new();
    let target = entity(60);

    // Core tap works normally.
    down(&mut rec, 0, 20, 20, 0, Some(target), &mut events);
    up(&mut rec, 0, 20, 20, 50, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::Tap { target: t, .. }] if *t == target
    ));
    events.clear();

    // Long press is inactive in core-only mode.
    down(&mut rec, 0, 20, 20, 100, Some(target), &mut events);
    rec.check_long_press(700, &mut events);
    assert!(events.buffer.is_empty());
    assert_eq!(rec.state, GestureState::Pending);

    // Second finger on the same target does not pair into MultiPending while core-only.
    down(&mut rec, 1, 120, 20, 710, Some(target), &mut events);
    assert_eq!(rec.state, GestureState::Pending);
    motion(&mut rec, 1, 220, 20, 720, &mut events);
    assert!(
        !events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::Pinch { .. } | GestureEvent::Rotate { .. }))
    );
    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::DragStart { .. }))
    );
    up(&mut rec, 1, 220, 20, 730, &mut events);
    up(&mut rec, 0, 20, 20, 740, &mut events);
    events.clear();

    // Enabling extended gestures activates both long-press and pinch/rotate pairing.
    rec.enable_extended();
    down(&mut rec, 0, 100, 100, 1000, Some(target), &mut events);
    rec.check_long_press(1501, &mut events);
    assert!(matches!(
        events.buffer.as_slice(),
        [GestureEvent::LongPress { target: t, .. }] if *t == target
    ));
    up(&mut rec, 0, 100, 100, 1510, &mut events);
    events.clear();

    down(&mut rec, 0, 100, 100, 2000, Some(target), &mut events);
    down(&mut rec, 1, 200, 100, 2005, Some(target), &mut events);
    assert_eq!(rec.state, GestureState::MultiPending);
    motion(&mut rec, 1, 300, 100, 2020, &mut events);
    assert!(
        events
            .buffer
            .iter()
            .any(|e| matches!(e, GestureEvent::Pinch { target: t, .. } if *t == target))
    );
}
