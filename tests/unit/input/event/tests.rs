use super::contract::Event;
use super::gesture::GestureEvent;
use super::*;

struct TapCount(u8);

#[crate::event]
fn count_key(count: res!(mut TapCount)) {
    count.0 += 1;
}

#[test]
fn ordered_delivery_reuses_prepared_callback_and_reactive_storage() {
    use crate::input::event::input::Key;
    let mut world = World::new();
    world.insert_resource(TapCount(0));
    runtime::install_app(&mut world, Key::EVENT, count_key::callback()).unwrap();
    let input = InputEvent::Key {
        physical: None,
        code: 42,
        pressed: true,
        modifiers: Some(Default::default()),
        repeat: Some(false),
    };
    deliver_input(&mut world, None, &input, 0, 8, 8);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for time in 1..5 {
                deliver_input(&mut world, None, &input, time, 8, 8);
            }
        }),
        0
    );
    assert_eq!(world.resource::<TapCount>().unwrap().0, 5);
}

#[crate::event]
fn count_tap(count: res!(mut TapCount)) -> bool {
    count.0 += 1;
    true
}

struct ExpectedOwner(crate::ecs::world::WorldId);

#[crate::event]
fn check_owner(expected: res!(ExpectedOwner)) -> bool {
    assert_eq!(crate::core::reactive::current_world_id(), Some(expected.0));
    assert!(crate::core::reactive::with_world(|_| ()).is_none());
    true
}

#[crate::event]
fn panic_handler() -> bool {
    panic!("gesture unwind");
}

struct RouteMarker;
impl crate::ecs::Component for RouteMarker {}
#[derive(Default)]
struct RouteCalls {
    first: u8,
    second: u8,
    user: u8,
}
#[crate::event]
fn route_first(
    node: entity!(),
    _tap: event!(gesture::Tap),
    calls: res!(mut RouteCalls),
    commands: commands!(),
) -> bool {
    commands.remove::<RouteMarker>(node);
    calls.first += 1;
    false
}
#[crate::event]
fn route_second(_tap: event!(gesture::Tap), calls: res!(mut RouteCalls)) -> bool {
    calls.second += 1;
    true
}

#[test]
fn internal_handlers_keep_registration_order_and_skip_removed_components() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, RouteMarker);
    world.insert_resource(RouteCalls::default());
    // SAFETY: this fixture fetches only RouteCalls and captures no Model.
    let user = unsafe {
        callback::event_callback::<
            gesture::Tap,
            callback::NodeContext,
            (crate::__macro_support::ResMut<RouteCalls>,),
            bool,
        >(
            "user",
            const {
                &[crate::__macro_support::SystemAccess::write_resource::<
                    RouteCalls,
                >()]
            },
            |(mut calls,), _, _, _scope| {
                calls.user += 1;
                true
            },
        )
    };
    binding::install_entity_event(&mut world, entity, gesture::Tap::EVENT, user);
    let mut registry = crate::ui::view::ViewRegistry::default();
    registry.insert(
        crate::ui::view::View::systems_only("first", &[])
            .with_filter::<RouteMarker>()
            .with_inputs(&mut world, route_first::callback()),
    );
    registry.insert(
        crate::ui::view::View::systems_only("second", &[])
            .with_filter::<RouteMarker>()
            .with_inputs(&mut world, route_second::callback()),
    );
    world.insert_resource(registry);
    crate::ui::lifecycle::attach_handlers_for(&mut world, entity);
    crate::ui::delivery::dispatch_gesture(
        &mut world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: entity,
        },
        0,
    )
    .unwrap();
    let calls = world.resource::<RouteCalls>().unwrap();
    assert_eq!((calls.first, calls.second, calls.user), (1, 0, 1));
}

#[test]
fn gesture_saved_before_a_branch_switch_cannot_reach_a_hidden_target() {
    let mut world = World::new();
    world.insert_resource(TapCount(0));
    let previous_focus = world.spawn_empty();
    world.insert_resource(focus::FocusState {
        focused: Some(previous_focus),
    });
    let branch = world.spawn_empty();
    let target = world.spawn_empty();
    world.insert(target, Parent(branch));
    world.insert(target, focus::Focusable);
    binding::install_entity_event(
        &mut world,
        target,
        gesture::Tap::EVENT,
        count_tap::callback::<gesture::Tap, callback::NodeContext>(),
    );
    world.insert(
        branch,
        crate::ui::branch::CachedBranchVisibility { selected: false },
    );
    let tap = GestureEvent::Tap {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target,
    };

    crate::ui::delivery::dispatch_gesture(&mut world, &tap, 0).unwrap();
    assert_eq!(world.resource::<TapCount>().unwrap().0, 0);
    assert!(world.resource::<multi_tap::MultiTapTracker>().is_none());
    assert_eq!(
        world.resource::<focus::FocusState>().unwrap().focused,
        Some(previous_focus)
    );

    world
        .get_mut::<crate::ui::branch::CachedBranchVisibility>(branch)
        .unwrap()
        .selected = true;
    crate::ui::delivery::dispatch_gesture(&mut world, &tap, 0).unwrap();
    assert_eq!(world.resource::<TapCount>().unwrap().0, 1);
    let recorded = world
        .resource::<multi_tap::MultiTapTracker>()
        .unwrap()
        .last
        .unwrap();
    assert_eq!(
        (recorded.entity, recorded.time_ms, recorded.count),
        (target, 0, 1)
    );
    assert_eq!(
        world.resource::<focus::FocusState>().unwrap().focused,
        Some(target)
    );

    world.insert(branch, crate::ui::Hidden);
    world.resource_mut::<focus::FocusState>().unwrap().focused = Some(previous_focus);
    crate::ui::delivery::dispatch_gesture(&mut world, &tap, 0).unwrap();
    assert_eq!(world.resource::<TapCount>().unwrap().0, 1);
    let preserved = world
        .resource::<multi_tap::MultiTapTracker>()
        .unwrap()
        .last
        .unwrap();
    assert_eq!(
        (preserved.entity, preserved.time_ms, preserved.count),
        (recorded.entity, recorded.time_ms, recorded.count)
    );
    assert_eq!(
        world.resource::<focus::FocusState>().unwrap().focused,
        Some(previous_focus)
    );
}

#[test]
fn ancestor_disabled_propagates() {
    let mut world = World::new();
    let parent = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(child, Parent(parent));
    world.insert(parent, UserState::Disabled);
    assert!(entity_or_ancestor_disabled(&world, child));
}

#[test]
fn gesture_callback_runs_with_its_world_scope() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert_resource(ExpectedOwner(world.id()));
    binding::install_entity_event(
        &mut world,
        entity,
        gesture::Tap::EVENT,
        check_owner::callback::<gesture::Tap, callback::NodeContext>(),
    );
    crate::ui::delivery::dispatch_gesture(
        &mut world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target: entity,
        },
        0,
    )
    .unwrap();
    assert_eq!(crate::core::reactive::current_world_id(), None);
}

#[test]
fn gesture_owner_scope_restores_after_callback_unwinds() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    binding::install_entity_event(
        &mut world,
        entity,
        gesture::Tap::EVENT,
        panic_handler::callback::<gesture::Tap, callback::NodeContext>(),
    );
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::ui::delivery::dispatch_gesture(
            &mut world,
            &GestureEvent::Tap {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                target: entity,
            },
            0,
        )
        .unwrap();
    }));
    assert!(failed.is_err());
    assert_eq!(crate::core::reactive::current_world_id(), None);
}

#[test]
fn entity_self_disabled() {
    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, UserState::Disabled);
    assert!(entity_or_ancestor_disabled(&world, e));
}

#[test]
fn unrelated_entity_not_disabled() {
    let mut world = World::new();
    let a = world.spawn_empty();
    let b = world.spawn_empty();
    world.insert(a, UserState::Disabled);
    assert!(!entity_or_ancestor_disabled(&world, b));
}

#[test]
fn errored_does_not_propagate_via_disabled_walk() {
    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, UserState::Errored);
    assert!(!entity_or_ancestor_disabled(&world, e));
}

#[test]
fn pointer_cancel_releases_cursor_and_advances_sequence() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert_resource(PointerCursor {
        kind: crate::surface::PointerKind::Mouse,
        id: 0,
        present: true,
        hover_capable: true,
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        down: true,
        event_seq: 7,
    });

    dispatch_input(
        &mut world,
        Some(root),
        &InputEvent::PointerCancel {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(12),
            y: Fixed::from_int(18),
        },
        10,
        64,
        64,
    );

    let cursor = world.resource::<PointerCursor>().unwrap();
    assert_eq!(cursor.x, Fixed::from_int(12));
    assert_eq!(cursor.y, Fixed::from_int(18));
    assert!(!cursor.down);
    assert_eq!(cursor.event_seq, 8);
}

#[test]
fn pointer_boundaries_preserve_capture_and_require_a_current_position() {
    let mut cursor = PointerCursor::default();
    let kind = PointerKind::Mouse;
    let down = InputEvent::PointerDown {
        kind,
        id: 0,
        button: PointerButton::Primary,
        x: 12.into(),
        y: 18.into(),
    };
    cursor.update(&down, 64, 64);
    assert!(cursor.present && cursor.down);
    let sequence = cursor.event_seq;
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            cursor.update(&InputEvent::PointerLeave { kind, id: 0 }, 64, 64);
            assert!(!cursor.present && cursor.down);
            assert_eq!((cursor.x, cursor.y), (12.into(), 18.into()));
            cursor.update(&InputEvent::PointerEnter { kind, id: 0 }, 64, 64);
            assert!(!cursor.present && cursor.down);
            cursor.update(
                &InputEvent::PointerMove {
                    kind,
                    id: 0,
                    x: 20.into(),
                    y: 30.into(),
                },
                64,
                64,
            );
            assert!(cursor.present && cursor.down);
            cursor.update(
                &InputEvent::PointerMove {
                    kind,
                    id: 0,
                    x: 65.into(),
                    y: 30.into(),
                },
                64,
                64,
            );
            assert!(!cursor.present && cursor.down);
        }),
        0
    );
    assert_eq!(cursor.event_seq, sequence);
    cursor.update(
        &InputEvent::PointerUp {
            kind,
            id: 0,
            button: PointerButton::Primary,
            x: 20.into(),
            y: 30.into(),
        },
        64,
        64,
    );
    assert!(!cursor.present && !cursor.down);
    assert_eq!(cursor.event_seq, sequence + 1);
}

#[test]
fn display_capture_ignores_other_pointers_and_touch_does_not_hover() {
    let mut cursor = PointerCursor::default();
    cursor.update(
        &InputEvent::PointerDown {
            kind: PointerKind::Touch,
            id: 2,
            button: PointerButton::Primary,
            x: 10.into(),
            y: 12.into(),
        },
        64,
        64,
    );
    for event in [
        InputEvent::PointerLeave {
            kind: PointerKind::Mouse,
            id: 0,
        },
        InputEvent::PointerDown {
            kind: PointerKind::Touch,
            id: 3,
            button: PointerButton::Primary,
            x: 40.into(),
            y: 40.into(),
        },
        InputEvent::PointerUp {
            kind: PointerKind::Touch,
            id: 3,
            button: PointerButton::Primary,
            x: 40.into(),
            y: 40.into(),
        },
        InputEvent::PointerCancel {
            kind: PointerKind::Pen,
            id: 2,
            x: 40.into(),
            y: 40.into(),
        },
    ] {
        cursor.update(&event, 64, 64);
    }
    assert!(cursor.present && cursor.down && !cursor.hover_capable);
    assert_eq!(
        (cursor.kind, cursor.id, cursor.x, cursor.y, cursor.event_seq),
        (PointerKind::Touch, 2, 10.into(), 12.into(), 1)
    );
    cursor.update(
        &InputEvent::PointerUp {
            kind: PointerKind::Touch,
            id: 2,
            button: PointerButton::Primary,
            x: 10.into(),
            y: 12.into(),
        },
        64,
        64,
    );
    assert!(!cursor.present && !cursor.down);
    cursor.update(
        &InputEvent::PointerDown {
            kind: PointerKind::Pen,
            id: 1,
            button: PointerButton::Primary,
            x: 10.into(),
            y: 12.into(),
        },
        64,
        64,
    );
    assert!(!cursor.hover_capable);
    cursor.update(
        &InputEvent::PointerUp {
            kind: PointerKind::Pen,
            id: 1,
            button: PointerButton::Primary,
            x: 10.into(),
            y: 12.into(),
        },
        64,
        64,
    );
    assert!(!cursor.present);
    cursor.update(
        &InputEvent::PointerMove {
            kind: PointerKind::Pen,
            id: 1,
            x: 10.into(),
            y: 12.into(),
        },
        64,
        64,
    );
    assert!(cursor.present && cursor.hover_capable);
}

#[test]
fn pointer_cursor_updates_existing_resource_across_events() {
    let mut world = World::new();
    let root = world.spawn_empty();
    world.insert_resource(PointerCursor::default());
    let address = world.resource::<PointerCursor>().unwrap() as *const PointerCursor;

    for event in [
        InputEvent::PointerDown {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(4),
            y: Fixed::from_int(5),
        },
        InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(6),
            y: Fixed::from_int(7),
        },
        InputEvent::PointerUp {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            button: PointerButton::Primary,
            x: Fixed::from_int(8),
            y: Fixed::from_int(9),
        },
    ] {
        dispatch_input(&mut world, Some(root), &event, 0, 64, 64);
        assert_eq!(
            world.resource::<PointerCursor>().unwrap() as *const _,
            address
        );
    }

    let cursor = world.resource::<PointerCursor>().unwrap();
    assert_eq!(
        (cursor.x, cursor.y),
        (Fixed::from_int(8), Fixed::from_int(9))
    );
    assert!(!cursor.down);
    assert_eq!(cursor.event_seq, 2);
}

#[test]
fn suspend_cancellation_clears_active_input_without_a_root() {
    use crate::input::event::scroll::{ScrollMotion, ScrollOffset};
    use crate::ui::{InteractionState, dirty::Dirty};

    let mut world = World::new();
    let node = world.spawn_empty();
    world.insert(node, InteractionState::Pressed);
    world.insert(node, UserState::Errored);
    world.insert(node, Dirty);
    world.insert(
        node,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::from_int(-8),
        },
    );
    world.insert_resource(PointerCursor {
        down: true,
        event_seq: 7,
        ..PointerCursor::default()
    });
    world.insert_resource(ScrollDragState {
        active: true,
        resolved: true,
        target: node,
        ..ScrollDragState::default()
    });
    world.insert_resource(ScrollMotion::default());
    world.insert_resource(GestureSystem::default());

    dispatch_input(&mut world, None, &InputEvent::AppSuspend, 10, 64, 64);

    let cursor = world.resource::<PointerCursor>().unwrap();
    assert!(!cursor.down);
    assert_eq!(cursor.event_seq, 8);
    let scroll = world.resource::<ScrollDragState>().unwrap();
    assert!(!scroll.active);
    assert!(!scroll.resolved);
    assert!(
        world
            .resource::<ScrollMotion>()
            .unwrap()
            .target_entity
            .is_none()
    );
    assert_eq!(world.get::<ScrollOffset>(node).unwrap().y, Fixed::ZERO);
    assert!(!world.has::<InteractionState>(node));
    assert!(world.has::<Dirty>(node));
    assert!(matches!(
        world.get::<UserState>(node),
        Some(UserState::Errored)
    ));
}

mod dual_channel {
    use super::*;
    use crate::types::Fixed;
    use crate::ui::view::{View, ViewRegistry};
    use core::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Mutex;

    struct ChannelMarker;
    impl crate::ecs::Component for ChannelMarker {}

    static INTERNAL_FIRES: AtomicU8 = AtomicU8::new(0);
    static USER_FIRES: AtomicU8 = AtomicU8::new(0);
    static SERIAL: Mutex<()> = Mutex::new(());

    fn reset() {
        INTERNAL_FIRES.store(0, Ordering::SeqCst);
        USER_FIRES.store(0, Ordering::SeqCst);
    }

    #[crate::event]
    fn internal_consume(_tap: event!(gesture::Tap)) -> bool {
        INTERNAL_FIRES.fetch_add(1, Ordering::SeqCst);
        true
    }

    #[crate::event]
    fn internal_passthrough(_tap: event!(gesture::Tap)) -> bool {
        INTERNAL_FIRES.fetch_add(1, Ordering::SeqCst);
        false
    }

    #[crate::event]
    fn user_handler() -> bool {
        USER_FIRES.fetch_add(1, Ordering::SeqCst);
        true
    }

    fn registry_with(
        world: &mut World,
        internal: callback::EventCallback<gesture::Tap, callback::NodeContext>,
    ) -> ViewRegistry {
        fn dummy_render(_w: &World, _e: Entity, _paint: &mut crate::ui::view::PaintCtx<'_>) {}
        let mut reg = ViewRegistry::default();
        reg.insert(
            View::new("ChannelMarker", 60, dummy_render)
                .with_filter::<ChannelMarker>()
                .with_inputs(world, internal),
        );
        reg
    }

    fn tap_event(target: Entity) -> GestureEvent {
        GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target,
        }
    }

    #[test]
    fn user_only_runs_when_no_internal() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut world = World::new();
        world.insert_resource(ViewRegistry::default());
        let e = world.spawn_empty();
        binding::install_entity_event(
            &mut world,
            e,
            gesture::Tap::EVENT,
            user_handler::callback::<gesture::Tap, callback::NodeContext>(),
        );
        crate::ui::delivery::dispatch_gesture(&mut world, &tap_event(e), 0).unwrap();
        assert_eq!(INTERNAL_FIRES.load(Ordering::SeqCst), 0);
        assert_eq!(USER_FIRES.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn internal_only_runs_when_no_user() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut world = World::new();
        let registry = registry_with(&mut world, internal_consume::callback());
        world.insert_resource(registry);
        let e = world.spawn_empty();
        world.insert(e, ChannelMarker);
        crate::ui::lifecycle::attach_handlers_for(&mut world, e);
        crate::ui::delivery::dispatch_gesture(&mut world, &tap_event(e), 0).unwrap();
        assert_eq!(INTERNAL_FIRES.load(Ordering::SeqCst), 1);
        assert_eq!(USER_FIRES.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn internal_consumes_blocks_user() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut world = World::new();
        let registry = registry_with(&mut world, internal_consume::callback());
        world.insert_resource(registry);
        let e = world.spawn_empty();
        world.insert(e, ChannelMarker);
        crate::ui::lifecycle::attach_handlers_for(&mut world, e);
        binding::install_entity_event(
            &mut world,
            e,
            gesture::Tap::EVENT,
            user_handler::callback::<gesture::Tap, callback::NodeContext>(),
        );
        crate::ui::delivery::dispatch_gesture(&mut world, &tap_event(e), 0).unwrap();
        assert_eq!(INTERNAL_FIRES.load(Ordering::SeqCst), 1);
        assert_eq!(
            USER_FIRES.load(Ordering::SeqCst),
            0,
            "internal returned true, user must not fire",
        );
    }

    #[test]
    fn internal_passthrough_lets_user_run() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut world = World::new();
        let registry = registry_with(&mut world, internal_passthrough::callback());
        world.insert_resource(registry);
        let e = world.spawn_empty();
        world.insert(e, ChannelMarker);
        crate::ui::lifecycle::attach_handlers_for(&mut world, e);
        binding::install_entity_event(
            &mut world,
            e,
            gesture::Tap::EVENT,
            user_handler::callback::<gesture::Tap, callback::NodeContext>(),
        );
        crate::ui::delivery::dispatch_gesture(&mut world, &tap_event(e), 0).unwrap();
        assert_eq!(INTERNAL_FIRES.load(Ordering::SeqCst), 1);
        assert_eq!(
            USER_FIRES.load(Ordering::SeqCst),
            1,
            "internal returned false, user must fire on the same entity",
        );
    }
}

#[derive(Default)]
struct CancelTrace {
    down: u32,
    cancel: u32,
    drag_cancel: u32,
}

#[crate::event]
fn on_raw_down(trace: res!(mut CancelTrace)) -> bool {
    trace.down += 1;
    true
}

#[crate::event]
fn on_raw_cancel(trace: res!(mut CancelTrace)) -> bool {
    trace.cancel += 1;
    true
}

#[crate::event]
fn on_raw_drag_cancel(trace: res!(mut CancelTrace)) -> bool {
    trace.drag_cancel += 1;
    true
}

#[test]
fn raw_pointer_capture_cancel_does_not_leak_into_recognizers() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{PointerButton, PointerCancel, PointerDown, PointerKind};
    use crate::prelude::*;

    let mut app = App::headless(64, 64);
    app.add_resource(CancelTrace::default());
    let root = app.spawn_root().id();
    let pad = app.compose(root, |cx| {
        crate::ui! {
            View (id: "pad", frame: (64, 64)) [HitTarget]
        }
    });
    binding::install_entity_event(
        &mut app.world,
        pad,
        PointerDown::EVENT,
        on_raw_down::callback::<PointerDown, callback::NodeContext>(),
    );
    binding::install_entity_event(
        &mut app.world,
        pad,
        PointerCancel::EVENT,
        on_raw_cancel::callback::<PointerCancel, callback::NodeContext>(),
    );
    binding::install_entity_event(
        &mut app.world,
        pad,
        gesture::DragCancel::EVENT,
        on_raw_drag_cancel::callback::<gesture::DragCancel, callback::NodeContext>(),
    );
    app.step();

    // Seed an active gesture press on a DIFFERENT entity (or verify recognizer stays untouched
    // when a captured pointer cancels).
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
    });
    assert!(has_active_raw_pointer_capture(&app.world));

    app.send_input(InputEvent::PointerCancel {
        kind: PointerKind::Touch,
        id: 1,
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
    });
    assert!(!has_active_raw_pointer_capture(&app.world));
    assert!(
        app.world
            .resource::<GestureSystem>()
            .unwrap()
            .events
            .buffer
            .is_empty(),
        "captured PointerCancel must not feed gesture recognizers"
    );
    let trace = app.world.resource::<CancelTrace>().unwrap();
    assert_eq!((trace.down, trace.cancel, trace.drag_cancel), (1, 1, 0));
}

#[derive(Default)]
struct MultiGestureTrace {
    taps_a: u32,
    taps_b: u32,
    drag_moves: u32,
    pinches: u32,
}

#[crate::event]
fn on_tap_a(trace: res!(mut MultiGestureTrace)) -> bool {
    trace.taps_a += 1;
    true
}

#[crate::event]
fn on_tap_b(trace: res!(mut MultiGestureTrace)) -> bool {
    trace.taps_b += 1;
    true
}

#[crate::event]
fn on_drag_move(trace: res!(mut MultiGestureTrace)) -> bool {
    trace.drag_moves += 1;
    true
}

#[crate::event]
fn on_pinch(trace: res!(mut MultiGestureTrace)) -> bool {
    trace.pinches += 1;
    true
}

#[test]
fn concurrent_app_widgets_tap_and_drag_independently_while_pinch_ancestor_still_pairs() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{PointerButton, PointerKind};
    use crate::prelude::*;

    let mut app = App::headless(200, 100);
    app.add_resource(MultiGestureTrace::default());
    let root = app.spawn_root().id();
    let row = app.compose(root, |cx| {
        crate::ui! {
            Row (frame: (200, 100)) {
                View (id: "pad", frame: (100, 100)) [HitTarget]
                View (id: "btn", frame: (100, 100)) [HitTarget]
            }
        }
    });
    let children = app.world.get::<crate::ui::Children>(row).unwrap().0.clone();
    let (pad, btn) = (children[0], children[1]);

    binding::install_entity_event(
        &mut app.world,
        pad,
        gesture::DragMove::EVENT,
        on_drag_move::callback::<gesture::DragMove, callback::NodeContext>(),
    );
    binding::install_entity_event(
        &mut app.world,
        pad,
        gesture::Tap::EVENT,
        on_tap_a::callback::<gesture::Tap, callback::NodeContext>(),
    );
    binding::install_entity_event(
        &mut app.world,
        btn,
        gesture::Tap::EVENT,
        on_tap_b::callback::<gesture::Tap, callback::NodeContext>(),
    );
    app.step();

    // 1. Hold finger 0 on pad and drag; simultaneously tap btn with finger 1.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(50),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(70),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(70),
        y: Fixed::from_int(50),
    });
    {
        let trace = app.world.resource::<MultiGestureTrace>().unwrap();
        assert_eq!(
            trace.taps_b, 1,
            "button tap must fire while pad is dragging"
        );
        assert!(
            trace.drag_moves >= 2,
            "pad drag must continue uninterrupted"
        );
        assert_eq!(trace.taps_a, 0);
    }

    // 2. Simultaneous pending presses on two buttons both fire Tap.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 2,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 3,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 2,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 3,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    {
        let trace = app.world.resource::<MultiGestureTrace>().unwrap();
        assert_eq!((trace.taps_a, trace.taps_b), (1, 2));
    }

    // 3. Two fingers on passive children inside a Pinch ancestor still emit Pinch.
    let mut app2 = App::headless(200, 100);
    app2.add_resource(MultiGestureTrace::default());
    let root2 = app2.spawn_root().id();
    let canvas = app2.compose(root2, |cx| {
        crate::ui! {
            Row (frame: (200, 100)) {
                View (frame: (100, 100)) [HitTarget]
                View (frame: (100, 100)) [HitTarget]
            }
        }
    });
    binding::install_entity_event(
        &mut app2.world,
        canvas,
        gesture::Pinch::EVENT,
        on_pinch::callback::<gesture::Pinch, callback::NodeContext>(),
    );
    app2.step();
    app2.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(50),
    });
    app2.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    app2.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 1,
        x: Fixed::from_int(195),
        y: Fixed::from_int(50),
    });
    let trace2 = app2.world.resource::<MultiGestureTrace>().unwrap();
    assert!(
        trace2.pinches >= 1,
        "passive children inside Pinch container must still pair for Pinch"
    );
}

#[test]
fn resolve_multi_gesture_target_checks_lca_single_and_multi_listeners() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::prelude::*;

    let mut app = App::headless(200, 100);
    app.add_resource(MultiGestureTrace::default());
    let root = app.spawn_root().id();
    let outer_pinch = app.compose(root, |cx| {
        crate::ui! {
            View (id: "outer", frame: (200, 100)) {
                Row (id: "lca_tap", frame: (200, 100)) {
                    View (id: "child_a", frame: (100, 100)) [HitTarget]
                    View (id: "child_b", frame: (100, 100)) [HitTarget]
                }
            }
        }
    });
    let lca_tap = app.find_by_id("lca_tap").unwrap();
    let child_a = app.find_by_id("child_a").unwrap();
    let child_b = app.find_by_id("child_b").unwrap();

    // Outer listens to Pinch, while `lca_tap` itself listens to Tap.
    binding::install_entity_event(
        &mut app.world,
        outer_pinch,
        gesture::Pinch::EVENT,
        on_pinch::callback::<gesture::Pinch, callback::NodeContext>(),
    );
    binding::install_entity_event(
        &mut app.world,
        lca_tap,
        gesture::Tap::EVENT,
        on_tap_a::callback::<gesture::Tap, callback::NodeContext>(),
    );
    app.step();

    // Single-gesture listener on `lca_tap` must NOT be skipped when climbing to `outer_pinch`.
    assert_eq!(
        resolve_multi_gesture_target(&app.world, child_a, child_b),
        None
    );

    // If `lca_tap` itself also listens to Pinch, `lca_tap` receives the multi-gesture target.
    binding::install_entity_event(
        &mut app.world,
        lca_tap,
        gesture::Pinch::EVENT,
        on_pinch::callback::<gesture::Pinch, callback::NodeContext>(),
    );
    assert_eq!(
        resolve_multi_gesture_target(&app.world, child_a, child_b),
        Some(lca_tap)
    );
}

#[test]
fn two_sliders_inside_pinch_container_drag_independently_without_pinch_hijack() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{PointerButton, PointerKind};
    use crate::ui::widgets::Slider;

    let mut app = App::headless(240, 120);
    app.add_resource(MultiGestureTrace::default());
    let root = app.spawn_root().id();
    let container = app.compose(root, |cx| {
        crate::ui! {
            Column (id: "pinch_wrap", width: 240, height: 120, gap: 20) {
                Slider (id: "s1", min: 0, max: 100, value: 10, width: 200, height: 40)
                Slider (id: "s2", min: 0, max: 100, value: 10, width: 200, height: 40)
            }
        }
    });
    let s1 = app.find_by_id("s1").unwrap();
    let s2 = app.find_by_id("s2").unwrap();
    binding::install_entity_event(
        &mut app.world,
        container,
        gesture::Pinch::EVENT,
        on_pinch::callback::<gesture::Pinch, callback::NodeContext>(),
    );
    app.step();

    // ViewRegistry hooks on Slider must prevent pairing into container's Pinch.
    assert_eq!(resolve_multi_gesture_target(&app.world, s1, s2), None);

    let r1 = app.rect_of(s1).unwrap();
    let r2 = app.rect_of(s2).unwrap();
    let y1 = r1.y + r1.h / Fixed::from_int(2);
    let y2 = r2.y + r2.h / Fixed::from_int(2);

    // Put both fingers down on the two sliders and drag them simultaneously.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: r1.x + Fixed::from_int(20),
        y: y1,
    });
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: r2.x + Fixed::from_int(20),
        y: y2,
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: r1.x + Fixed::from_int(140),
        y: y1,
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 1,
        x: r2.x + Fixed::from_int(160),
        y: y2,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: r1.x + Fixed::from_int(140),
        y: y1,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: r2.x + Fixed::from_int(160),
        y: y2,
    });

    assert_eq!(
        app.world.resource::<MultiGestureTrace>().unwrap().pinches,
        0,
        "built-in Sliders inside Pinch container must not be hijacked into Pinch"
    );
    assert!(
        app.world.get::<Slider>(s1).unwrap().value > Fixed::from_int(30),
        "first slider must drag cleanly"
    );
    assert!(
        app.world.get::<Slider>(s2).unwrap().value > Fixed::from_int(30),
        "second slider must drag cleanly"
    );
}

#[test]
fn background_finger_first_keeps_second_finger_widget_wants_pointer_and_tap() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{PointerButton, PointerKind};
    use crate::prelude::*;

    let mut app = App::headless(200, 100);
    app.add_resource(MultiGestureTrace::default());
    let root = app.spawn_root().id();
    let btn = app.compose(root, |cx| {
        crate::ui! {
            View (position: Position::Absolute, left: 100, top: 20, width: 60, height: 60)
                [HitTarget]
        }
    });
    binding::install_entity_event(
        &mut app.world,
        btn,
        gesture::Tap::EVENT,
        on_tap_a::callback::<gesture::Tap, callback::NodeContext>(),
    );
    app.step();

    // Finger 0 touches empty background (left side); Finger 1 touches btn (right side).
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(50),
    });
    assert!(!app.wants_pointer());

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(120),
        y: Fixed::from_int(50),
    });
    assert!(
        app.wants_pointer(),
        "App::wants_pointer must be true when finger 2 captures a widget while finger 1 is on empty background"
    );

    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(120),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(50),
    });
    assert_eq!(app.world.resource::<MultiGestureTrace>().unwrap().taps_a, 1);
    assert!(!app.wants_pointer());
}

#[derive(Default)]
struct ExtendedGestureTrace {
    long_presses: u32,
    pinches: u32,
    rotates: u32,
}

#[crate::event]
fn on_extended_long_press(trace: res!(mut ExtendedGestureTrace)) -> bool {
    trace.long_presses += 1;
    true
}

#[crate::event]
fn on_extended_pinch(trace: res!(mut ExtendedGestureTrace)) -> bool {
    trace.pinches += 1;
    true
}

#[crate::event]
fn on_extended_rotate(
    _rotate: event!(gesture::Rotate),
    trace: res!(mut ExtendedGestureTrace),
) -> bool {
    trace.rotates += 1;
    true
}

#[test]
fn core_only_gesture_system_upgrades_only_when_extended_listeners_bind() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{PointerButton, PointerKind};
    use crate::prelude::*;

    // Binding Tap leaves a core-only GestureSystem un-upgraded.
    let mut app = App::headless(160, 80);
    app.world.insert_resource(GestureSystem::core_only());
    app.add_resource(MultiGestureTrace::default());
    let root = app.spawn_root().id();
    let box_node = app.compose(root, |cx| {
        crate::ui! {
            View (frame: (160, 80)) [HitTarget]
        }
    });
    binding::install_entity_event(
        &mut app.world,
        box_node,
        gesture::Tap::EVENT,
        on_tap_a::callback::<gesture::Tap, callback::NodeContext>(),
    );
    assert!(
        app.world
            .resource::<GestureSystem>()
            .unwrap()
            .recognizer
            .extended_ops()
            .is_none()
    );

    // Binding LongPress upgrades GestureSystem and fires via App::advance_ms.
    app.add_resource(ExtendedGestureTrace::default());
    binding::install_entity_event(
        &mut app.world,
        box_node,
        gesture::LongPress::EVENT,
        on_extended_long_press::callback::<gesture::LongPress, callback::NodeContext>(),
    );
    assert!(
        app.world
            .resource::<GestureSystem>()
            .unwrap()
            .recognizer
            .extended_ops()
            .is_some()
    );
    app.step();
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(40),
        y: Fixed::from_int(40),
    });
    app.advance_ms(550);
    assert_eq!(
        app.world
            .resource::<ExtendedGestureTrace>()
            .unwrap()
            .long_presses,
        1
    );

    // Binding Pinch on a fresh core-only GestureSystem upgrades and pairs passive children.
    let mut pinch_app = App::headless(200, 100);
    pinch_app.world.insert_resource(GestureSystem::core_only());
    pinch_app.add_resource(ExtendedGestureTrace::default());
    let root2 = pinch_app.spawn_root().id();
    let canvas = pinch_app.compose(root2, |cx| {
        crate::ui! {
            Row (frame: (200, 100)) {
                View (frame: (100, 100)) [HitTarget]
                View (frame: (100, 100)) [HitTarget]
            }
        }
    });
    binding::install_entity_event(
        &mut pinch_app.world,
        canvas,
        gesture::Pinch::EVENT,
        on_extended_pinch::callback::<gesture::Pinch, callback::NodeContext>(),
    );
    assert!(
        pinch_app
            .world
            .resource::<GestureSystem>()
            .unwrap()
            .recognizer
            .extended_ops()
            .is_some()
    );
    pinch_app.step();
    pinch_app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(50),
    });
    pinch_app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(150),
        y: Fixed::from_int(50),
    });
    pinch_app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 1,
        x: Fixed::from_int(195),
        y: Fixed::from_int(50),
    });
    assert!(
        pinch_app
            .world
            .resource::<ExtendedGestureTrace>()
            .unwrap()
            .pinches
            >= 1
    );

    // ViewInput bindings for Rotate also upgrade a core-only GestureSystem.
    let mut view_world = World::new();
    view_world.insert_resource(GestureSystem::core_only());
    view_world.insert_resource(ExtendedGestureTrace::default());
    view_input::prepare_inputs(&mut view_world, on_extended_rotate::callback()).unwrap();
    assert!(
        view_world
            .resource::<GestureSystem>()
            .unwrap()
            .recognizer
            .extended_ops()
            .is_some()
    );
}

#[crate::event]
fn on_raw_move(_move: event!(PointerMove)) -> bool {
    false
}

#[test]
fn active_touch_scroll_drag_skips_redundant_geometry_prep_but_respects_guards() {
    use crate::app::App;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{PointerButton, PointerKind};
    use crate::input::event::scroll::{ScrollConfig, ScrollOffset};
    use crate::prelude::*;

    mod demand {
        use crate::ui::LayoutGeometry;

        #[crate::component]
        #[depends_on(LayoutGeometry)]
        pub(super) struct LayoutDemand;

        #[crate::view(component = LayoutDemand, name = "LayoutDemand")]
        pub(super) fn layout_demand() {}
    }

    let mut app = App::headless(120, 120);
    app.with_widget(demand::layout_demand::view());
    let root = app.spawn_root().id();
    let scroller = app.compose(root, |cx| {
        crate::ui! {
            Column (id: "scroll_box", width: 120, height: 120, clip_children: true) [
                ScrollConfig::default(),
                ScrollOffset::default(),
            ] {
                View (width: 120, height: 100, shrink: 0, bg_color: Color::rgb(40, 80, 120)) [HitTarget]
                View (width: 120, height: 100, shrink: 0, bg_color: Color::rgb(80, 120, 160))
                View (width: 120, height: 100, shrink: 0, bg_color: Color::rgb(120, 160, 200))
            }
        }
    });
    app.step();

    // Begin touch scroll drag and move past threshold so `ScrollDragState::resolved` is true.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(60),
        y: Fixed::from_int(100),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(70),
    });
    app.step();
    assert!(
        app.world
            .resource::<ScrollDragState>()
            .is_some_and(|s| s.active && s.resolved)
    );

    // Move 1 and Move 2 during active touch scroll drag must skip prepare_input_geometry
    // (leaving `hit_test::geometry_revision` untouched while updating `ScrollOffset`).
    let rev_before = hit_test::geometry_revision(&app.world);
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(60),
    });
    let scroll_after_1 = app.world.get::<ScrollOffset>(scroller).unwrap().y;
    assert!(scroll_after_1 > Fixed::from_int(30));
    assert_eq!(
        hit_test::geometry_revision(&app.world),
        rev_before,
        "active touch scroll PointerMove 1 must skip prepare_input_geometry"
    );

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(50),
    });
    assert!(app.world.get::<ScrollOffset>(scroller).unwrap().y > scroll_after_1);
    assert_eq!(
        hit_test::geometry_revision(&app.world),
        rev_before,
        "active touch scroll PointerMove 2 must skip prepare_input_geometry"
    );

    // Guard 1: Mouse PointerMove still runs prepare_input_geometry.
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(20),
        y: Fixed::from_int(20),
    });
    assert!(
        hit_test::geometry_revision(&app.world) > rev_before,
        "Mouse PointerMove must not skip prepare_input_geometry"
    );

    // Scroll again with a touch move, then verify Guard 2: structural layout dirty.
    let rev_before_struct = hit_test::geometry_revision(&app.world);
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(40),
    });
    assert_eq!(hit_test::geometry_revision(&app.world), rev_before_struct);
    app.world.invalidate(scroller);
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(35),
    });
    assert!(
        hit_test::geometry_revision(&app.world) > rev_before_struct,
        "structural layout invalidation must force prepare_input_geometry"
    );

    // Guard 3: Requested Outputs<LayoutGeometry> forces prepare_input_geometry.
    app.world.insert(scroller, demand::LayoutDemand);
    app.step();
    let rev_before_out = hit_test::geometry_revision(&app.world);
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(30),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(25),
    });
    assert!(
        hit_test::geometry_revision(&app.world) > rev_before_out,
        "active LayoutGeometry output request must disable scroll-drag geometry skip"
    );
    app.world.remove::<demand::LayoutDemand>(scroller);
    app.step();

    // Guard 4: Raw PointerMove listener forces prepare_input_geometry.
    let rev_before_raw = hit_test::geometry_revision(&app.world);
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(20),
    });
    assert_eq!(hit_test::geometry_revision(&app.world), rev_before_raw);
    binding::install_entity_event(
        &mut app.world,
        scroller,
        PointerMove::EVENT,
        on_raw_move::callback::<callback::NodeContext>(),
    );
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Touch,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(15),
    });
    assert!(
        hit_test::geometry_revision(&app.world) > rev_before_raw,
        "raw PointerMove listener must disable scroll-drag geometry skip"
    );

    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Touch,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(60),
        y: Fixed::from_int(15),
    });
}
