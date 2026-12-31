use super::*;

#[test]
fn wheel_and_rotary_respect_ancestor_input_locks() {
    let (mut world, root) = fallback_scroll_world();
    let owner = world.spawn(crate::input::event::listeners::InputBlocked);
    world.insert(root, crate::ui::Parent(owner));
    for event in [
        InputEvent::Wheel {
            dx: Fixed::ZERO,
            dy: Fixed::from_int(-20),
            x: 20.into(),
            y: 20.into(),
        },
        InputEvent::Rotary { id: 0, delta: -1 },
    ] {
        assert!(!scroll_system_with_target(
            &mut world,
            root,
            &event,
            100,
            100,
            Some(root),
            0
        ));
        assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);
    }
    world.remove::<crate::input::event::listeners::InputBlocked>(owner);
    assert!(scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::Rotary { id: 0, delta: -1 },
        100,
        100,
        None,
        16
    ));
    assert!(world.get::<ScrollOffset>(root).unwrap().y > Fixed::ZERO);
}

fn fallback_scroll_world() -> (World, Entity) {
    use crate::types::{Dimension, Viewport};
    use crate::ui::layout::LayoutStyle;
    use crate::ui::{Style, Widget};

    let mut world = World::new();
    let root = world.spawn(Widget::default());
    world.insert(
        root,
        Style {
            layout: LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(100),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    world.insert(root, ScrollOffset::default());
    world.insert(
        root,
        ScrollConfig {
            content_height: Fixed::from_int(300),
            elastic: false,
            ..ScrollConfig::default()
        },
    );
    world.insert_resource(ScrollDragState {
        last_resolved_target: Some(root),
        ..ScrollDragState::default()
    });
    world.insert_resource(ScrollMotion::default());
    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(100, 100, Fixed::ONE),
    )
    .unwrap();
    world.invalidate_visual(root);
    (world, root)
}

#[test]
fn a_click_without_dragging_preserves_the_released_scroll_motion() {
    let (mut world, root) = fallback_scroll_world();
    world.get_mut::<ScrollConfig>(root).unwrap().elastic = true;
    world.insert_resource(crate::ecs::DeltaTimeMs(8));
    for (event, hit, now) in [
        (
            InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 20.into(),
            },
            Some(root),
            0,
        ),
        (
            InputEvent::PointerMove {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 40.into(),
            },
            None,
            8,
        ),
        (
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 40.into(),
            },
            None,
            8,
        ),
    ] {
        scroll_system_with_target(&mut world, root, &event, 100, 100, hit, now);
    }
    let stretched = world.get::<ScrollOffset>(root).unwrap().y;
    assert!(stretched < Fixed::ZERO);
    assert!(world.resource::<ScrollMotion>().unwrap().y.is_some());

    let button = world.spawn_empty();
    for (event, hit, now) in [
        (
            InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 60.into(),
                y: 60.into(),
            },
            Some(button),
            16,
        ),
        (
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 60.into(),
                y: 60.into(),
            },
            None,
            24,
        ),
    ] {
        scroll_system_with_target(&mut world, root, &event, 100, 100, hit, now);
        let motion = world.resource::<ScrollMotion>().unwrap();
        assert_eq!(motion.target_entity, Some(root));
        assert!(motion.y.is_some());
        assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, stretched);
    }
    for _ in 0..500 {
        scroll_inertia_system(&mut world).unwrap();
    }
    assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);
    assert!(
        world
            .resource::<ScrollMotion>()
            .unwrap()
            .target_entity
            .is_none()
    );
}

#[test]
fn other_pointer_categories_cannot_take_over_or_release_scroll_capture() {
    use crate::surface::PointerKind;
    let (mut world, root) = fallback_scroll_world();
    scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: PointerKind::Mouse,
            id: 0,
            x: 20.into(),
            y: 20.into(),
        },
        100,
        100,
        Some(root),
        0,
    );
    scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: 20.into(),
            y: 5.into(),
        },
        100,
        100,
        None,
        10,
    );
    let offset = world.get::<ScrollOffset>(root).unwrap().y;
    assert!(offset > Fixed::ZERO);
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
        assert!(!scroll_system_with_target(
            &mut world, root, &event, 100, 100, None, 15
        ));
        assert!(world.resource::<ScrollDragState>().unwrap().active);
        assert!(world.resource::<ScrollDragState>().unwrap().resolved);
        assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, offset);
    }
    for kind in [PointerKind::Touch, PointerKind::Pen, PointerKind::Unknown] {
        for event in [
            InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind,
                id: 0,
                x: 90.into(),
                y: 90.into(),
            },
            InputEvent::PointerMove {
                kind,
                id: 0,
                x: 90.into(),
                y: 90.into(),
            },
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind,
                id: 0,
                x: 90.into(),
                y: 90.into(),
            },
            InputEvent::PointerCancel {
                kind,
                id: 0,
                x: 90.into(),
                y: 90.into(),
            },
        ] {
            scroll_system_with_target(&mut world, root, &event, 100, 100, Some(root), 20);
            let state = world.resource::<ScrollDragState>().unwrap();
            assert!(state.active && state.resolved);
            assert_eq!(state.pointer, (PointerKind::Mouse, 0));
            assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, offset);
        }
    }
}

#[test]
fn target_handoff_and_cancellation_leave_no_abandoned_stretch() {
    let (mut world, root) = fallback_scroll_world();
    world.get_mut::<ScrollConfig>(root).unwrap().elastic = true;
    let other = world.spawn(ScrollOffset::default());
    world.insert(
        other,
        crate::ui::ComputedRect(crate::types::Rect::new(0, 0, 100, 100)),
    );
    world.insert(
        other,
        ScrollConfig {
            content_height: 300.into(),
            ..ScrollConfig::default()
        },
    );
    for (target, now) in [(root, 0), (other, 16)] {
        scroll_system_with_target(
            &mut world,
            root,
            &InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 20.into(),
            },
            100,
            100,
            Some(target),
            now,
        );
        scroll_system_with_target(
            &mut world,
            root,
            &InputEvent::PointerMove {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 40.into(),
            },
            100,
            100,
            None,
            now + 8,
        );
        assert!(world.get::<ScrollOffset>(target).unwrap().y < Fixed::ZERO);
        assert_eq!(
            world.resource::<ScrollMotion>().unwrap().target_entity,
            Some(target)
        );
    }
    assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);
    scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::PointerCancel {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: 20.into(),
            y: 40.into(),
        },
        100,
        100,
        None,
        32,
    );
    assert_eq!(world.get::<ScrollOffset>(other).unwrap().y, Fixed::ZERO);
    assert!(
        world
            .resource::<ScrollMotion>()
            .unwrap()
            .target_entity
            .is_none()
    );
    assert!(!world.resource::<ScrollDragState>().unwrap().active);
}

#[test]
fn pointer_release_cannot_end_another_targets_wheel_stream() {
    let (mut world, root) = fallback_scroll_world();
    world.insert_resource(crate::ecs::MonoClock::manual(0));
    world.get_mut::<ScrollConfig>(root).unwrap().elastic = true;
    let pointer_target = world.spawn(ScrollOffset {
        x: Fixed::ZERO,
        y: 70.into(),
    });
    world.insert(
        pointer_target,
        crate::ui::ComputedRect(crate::types::Rect::new(0, 0, 100, 100)),
    );
    world.insert(
        pointer_target,
        ScrollConfig {
            content_height: 300.into(),
            ..ScrollConfig::default()
        },
    );
    scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: 20.into(),
            y: 70.into(),
        },
        100,
        100,
        Some(pointer_target),
        0,
    );
    scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: 20.into(),
            y: 60.into(),
        },
        100,
        100,
        None,
        8,
    );
    assert!(scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::Wheel {
            dx: Fixed::ZERO,
            dy: 8.into(),
            x: 20.into(),
            y: 20.into(),
        },
        100,
        100,
        None,
        16,
    ));
    let stretched = world.get::<ScrollOffset>(root).unwrap().y;
    assert!(stretched < Fixed::ZERO);
    scroll_system_with_target(
        &mut world,
        root,
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: 20.into(),
            y: 60.into(),
        },
        100,
        100,
        None,
        24,
    );
    let motion = world.resource::<ScrollMotion>().unwrap();
    assert_eq!(motion.target_entity, Some(root));
    assert!(motion.has_stream());
    assert!(motion.x.is_none() && motion.y.is_none());
    world
        .resource_mut::<crate::ecs::MonoClock>()
        .unwrap()
        .set_ms(32);
    scroll_inertia_system(&mut world).unwrap();
    assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, stretched);
    assert_eq!(world.get::<ScrollOffset>(pointer_target).unwrap().y, 80);
}

#[test]
fn wheel_acceptance_tracks_scroll_handling_not_offset_changes() {
    let (mut world, root) = fallback_scroll_world();
    let event = InputEvent::Wheel {
        dx: Fixed::ZERO,
        dy: Fixed::from_int(-20),
        x: 20.into(),
        y: 20.into(),
    };
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert!(scroll_system_with_target(
                &mut world, root, &event, 100, 100, None, 0
            ));
        }),
        0
    );
    assert_eq!(
        world.get::<ScrollOffset>(root).unwrap().y,
        Fixed::from_int(20)
    );
    assert!(world.resource::<ScrollMotion>().unwrap().y.is_none());

    world.get_mut::<ScrollOffset>(root).unwrap().y = Fixed::from_int(200);
    world.insert_resource(ScrollMotion::default());
    assert!(scroll_system_with_target(
        &mut world, root, &event, 100, 100, None, 0
    ));
    assert_eq!(
        world.get::<ScrollOffset>(root).unwrap().y,
        Fixed::from_int(200)
    );
    assert!(world.resource::<ScrollMotion>().unwrap().y.is_none());
}

#[test]
fn wheel_requires_a_matching_target_but_not_inertia_storage() {
    let (mut world, root) = fallback_scroll_world();
    for event in [
        InputEvent::Wheel {
            dx: Fixed::ONE,
            dy: Fixed::ZERO,
            x: 20.into(),
            y: 20.into(),
        },
        InputEvent::Wheel {
            dx: Fixed::ZERO,
            dy: Fixed::ONE,
            x: 120.into(),
            y: 20.into(),
        },
    ] {
        assert!(!scroll_system_with_target(
            &mut world, root, &event, 100, 100, None, 0
        ));
    }
    assert!(
        world
            .resource::<ScrollMotion>()
            .unwrap()
            .target_entity
            .is_none()
    );
    world.remove_resource::<ScrollMotion>();
    let event = InputEvent::Wheel {
        dx: Fixed::ZERO,
        dy: Fixed::from_int(-20),
        x: 20.into(),
        y: 20.into(),
    };
    assert!(scroll_system_with_target(
        &mut world, root, &event, 100, 100, None, 0
    ));
    assert_eq!(
        world.get::<ScrollOffset>(root).unwrap().y,
        Fixed::from_int(20)
    );
}

#[test]
fn drag_release_after_stopping_has_no_snap_but_a_flick_has_inertia() {
    for pause in [0, 100] {
        let (mut world, root) = fallback_scroll_world();
        world.get_mut::<ScrollOffset>(root).unwrap().y = 50.into();
        scroll_system_with_target(
            &mut world,
            root,
            &InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 70.into(),
            },
            100,
            100,
            Some(root),
            0,
        );
        for step in 1..=3 {
            scroll_system_with_target(
                &mut world,
                root,
                &InputEvent::PointerMove {
                    kind: crate::input::event::input::PointerKind::Mouse,
                    id: 0,
                    x: 20.into(),
                    y: (70 - step * 10).into(),
                },
                100,
                100,
                None,
                (step * 10) as u32,
            );
        }
        let offset = world.get::<ScrollOffset>(root).unwrap().y;
        scroll_system_with_target(
            &mut world,
            root,
            &InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 40.into(),
            },
            100,
            100,
            None,
            30 + pause,
        );
        assert_eq!(
            world.resource::<ScrollMotion>().unwrap().y.is_some(),
            pause == 0
        );
        world.insert_resource(crate::ecs::DeltaTimeMs(16));
        scroll_inertia_system(&mut world).unwrap();
        let next = world.get::<ScrollOffset>(root).unwrap().y;
        if pause == 0 {
            assert!(next > offset);
        } else {
            assert_eq!(next, offset);
        }
    }
}

#[test]
fn fractional_wheel_moves_immediately_without_a_second_inertia_curve() {
    let (mut world, root) = fallback_scroll_world();
    world.get_mut::<ScrollConfig>(root).unwrap().direction = ScrollAxis::Horizontal;
    world.get_mut::<ScrollConfig>(root).unwrap().content_width = 300.into();
    let event = InputEvent::Wheel {
        dx: Fixed::from_ratio(1, 4),
        dy: Fixed::from_ratio(1, 8),
        x: 20.into(),
        y: 20.into(),
    };
    for i in 1..=4 {
        assert!(scroll_system_with_target(
            &mut world, root, &event, 100, 100, None, i
        ));
        assert_eq!(
            world.get::<ScrollOffset>(root).unwrap().x,
            Fixed::from_ratio(i as i32, 4)
        );
    }
    world.insert_resource(crate::ecs::DeltaTimeMs(16));
    for _ in 0..30 {
        scroll_inertia_system(&mut world).unwrap();
    }
    assert_eq!(world.get::<ScrollOffset>(root).unwrap().x, Fixed::ONE);
}

#[test]
fn rubber_band_preserves_in_bounds_distance_and_event_batching() {
    let max = Fixed::from_int(200);
    let viewport = Fixed::from_int(240);
    assert_eq!(elastic_resist(50.into(), 30.into(), max, viewport), 30);
    assert_eq!(elastic_resist((-20).into(), 5.into(), max, viewport), 5);
    let single = elastic_resist(Fixed::ZERO, (-120).into(), max, viewport);
    for step in [1, 4, 30] {
        let mut top = Fixed::ZERO;
        let mut bottom = max;
        for _ in 0..120 / step {
            top += elastic_resist(top, Fixed::from_int(-step), max, viewport);
            bottom += elastic_resist(bottom, Fixed::from_int(step), max, viewport);
        }
        assert!((top - single).abs() < Fixed::ONE);
        assert_eq!(top, max - bottom);
    }
}

#[test]
fn continuous_wheel_input_owns_position_until_the_stream_ends_without_allocating() {
    for interval in [8, 16, 32] {
        for start in [0, 24] {
            let (mut world, root) = fallback_scroll_world();
            world.insert_resource(crate::ecs::MonoClock::manual(0));
            world.get_mut::<ScrollConfig>(root).unwrap().elastic = true;
            world.get_mut::<ScrollOffset>(root).unwrap().y = Fixed::from_int(start);
            world.insert_resource(crate::ecs::DeltaTimeMs(interval as u16));
            let event = InputEvent::Wheel {
                dx: Fixed::ZERO,
                dy: Fixed::from_int(8),
                x: 20.into(),
                y: 20.into(),
            };
            assert_eq!(
                crate::test_support::tracked_allocations(|| {
                    for frame in 0..16 {
                        world
                            .resource_mut::<crate::ecs::MonoClock>()
                            .unwrap()
                            .set_ms(frame * interval);
                        let before = world.get::<ScrollOffset>(root).unwrap().y;
                        scroll_system(&mut world, root, &event, 100, 100);
                        let after = world.get::<ScrollOffset>(root).unwrap().y;
                        assert!(after < before);
                        scroll_inertia_system(&mut world).unwrap();
                        assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, after);
                    }
                    assert!(world.get::<ScrollOffset>(root).unwrap().y < Fixed::ZERO);
                    for frame in 16..400 {
                        world
                            .resource_mut::<crate::ecs::MonoClock>()
                            .unwrap()
                            .set_ms(frame * interval);
                        scroll_inertia_system(&mut world).unwrap();
                        assert!(world.get::<ScrollOffset>(root).unwrap().y <= Fixed::ZERO);
                    }
                }),
                0
            );
            assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);
            assert!(
                world
                    .resource::<ScrollMotion>()
                    .unwrap()
                    .target_entity
                    .is_none()
            );
            world
                .resource_mut::<crate::ecs::MonoClock>()
                .unwrap()
                .set_ms(50000);
            scroll_system(&mut world, root, &event, 100, 100);
            assert!(world.get::<ScrollOffset>(root).unwrap().y < Fixed::ZERO);
            world.get_mut::<ScrollConfig>(root).unwrap().elastic = false;
            scroll_inertia_system(&mut world).unwrap();
            assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);
        }
    }
}

#[test]
fn rotary_acceptance_uses_live_last_target_and_retained_offset() {
    let (mut world, root) = fallback_scroll_world();
    let other = world.spawn(ScrollOffset::default());
    world.insert(
        other,
        ScrollConfig {
            direction: ScrollAxis::Horizontal,
            ..ScrollConfig::default()
        },
    );
    world.invalidate_visual(other);
    world
        .resource_mut::<ScrollDragState>()
        .unwrap()
        .last_resolved_target = Some(other);
    let event = InputEvent::Rotary { id: 3, delta: -2 };
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert!(scroll_system_with_target(
                &mut world, root, &event, 100, 100, None, 0
            ));
        }),
        0
    );
    assert_eq!(
        world.get::<ScrollOffset>(other).unwrap().x,
        Fixed::from_int(40)
    );
    assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);

    world.remove::<ScrollOffset>(other);
    world.remove::<crate::ui::dirty::Dirty>(other);
    assert!(!scroll_system_with_target(
        &mut world, root, &event, 100, 100, None, 0
    ));
    assert!(!world.has::<crate::ui::dirty::Dirty>(other));
    assert!(world.despawn(other));
    let replacement = world.spawn(ScrollOffset::default());
    assert_eq!(replacement.id, other.id);
    assert_ne!(replacement.generation, other.generation);
    assert!(!scroll_system_with_target(
        &mut world, root, &event, 100, 100, None, 0
    ));
    assert_eq!(
        world.get::<ScrollOffset>(replacement).unwrap().x,
        Fixed::ZERO
    );
    assert!(!world.has::<crate::ui::dirty::Dirty>(replacement));
}

#[test]
fn zero_extent_tracks_visible_descendants_without_allocation() {
    use crate::ui::{Children, ComputedRect, Style};

    let mut world = World::new();
    let viewport = world.spawn(Style {
        clip_children: true,
        ..Style::default()
    });
    let content = world.spawn(Style::default());
    let overflow = world.spawn(Style::default());
    let clipped = world.spawn(Style {
        clip_children: true,
        ..Style::default()
    });
    let hidden_overflow = world.spawn(Style::default());
    world.insert(
        viewport,
        ComputedRect(crate::types::Rect::new(10, 20, 120, 80)),
    );
    world.insert(
        content,
        ComputedRect(crate::types::Rect::new(10, 20, 120, 100)),
    );
    world.insert(
        overflow,
        ComputedRect(crate::types::Rect::new(10, 200, 120, 40)),
    );
    world.insert(
        clipped,
        ComputedRect(crate::types::Rect::new(10, 140, 120, 30)),
    );
    world.insert(
        hidden_overflow,
        ComputedRect(crate::types::Rect::new(10, 500, 120, 40)),
    );
    world.insert(viewport, Children(alloc::vec![content]));
    world.insert(content, Children(alloc::vec![overflow, clipped]));
    world.insert(clipped, Children(alloc::vec![hidden_overflow]));
    world.insert(viewport, ScrollConfig::default());

    let bounds = scroll_bounds(&world, viewport).unwrap();

    assert_eq!(bounds.viewport_height, Fixed::from_int(80));
    assert_eq!(bounds.content_height, Fixed::from_int(220));
    assert_eq!(bounds.max_y, Fixed::from_int(140));
}

#[test]
fn explicit_extent_overrides_retained_descendants() {
    use crate::ui::{Children, ComputedRect, Style};

    let mut world = World::new();
    let viewport = world.spawn(Style::default());
    let child = world.spawn(Style::default());
    world.insert(
        viewport,
        ComputedRect(crate::types::Rect::new(0, 0, 100, 80)),
    );
    world.insert(child, ComputedRect(crate::types::Rect::new(0, 0, 100, 200)));
    world.insert(viewport, Children(alloc::vec![child]));
    world.insert(
        viewport,
        ScrollConfig {
            content_height: Fixed::from_int(480),
            ..ScrollConfig::default()
        },
    );

    let bounds = scroll_bounds(&world, viewport).unwrap();

    assert_eq!(bounds.content_height, Fixed::from_int(480));
    assert_eq!(bounds.max_y, Fixed::from_int(400));
}

#[test]
fn pointer_down_reuses_the_pipeline_hit_target() {
    let mut world = World::new();
    world.insert_resource(ScrollDragState::default());
    let root = world.spawn_empty();
    let target = world.spawn_empty();
    let event = InputEvent::PointerDown {
        button: crate::surface::PointerButton::Primary,
        kind: crate::input::event::input::PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(12),
        y: Fixed::from_int(18),
    };

    assert!(!scroll_system_with_target(
        &mut world,
        root,
        &event,
        64,
        64,
        Some(target),
        0
    ));

    let state = world.resource::<ScrollDragState>().unwrap();
    assert!(state.active);
    assert_eq!(state.hit_entity, target);
}

fn run_drag(elastic: bool, init_y: i32, dy_per_frame: i32, frames: usize) -> Fixed {
    use crate::ecs::World;
    use crate::input::event::input::InputEvent;
    use crate::input::event::scroll::components::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::ui::{ComputedRect, Widget};
    let mut world = World::new();
    world.insert_resource(ScrollDragState::default());
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(
        target,
        ComputedRect(crate::types::Rect::new(0, 0, 128, 114)),
    );
    world.insert(
        target,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::from_int(init_y),
        },
    );
    world.insert(
        target,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            elastic,
            content_height: Fixed::from_int(600),
            content_width: Fixed::ZERO,
            transition: None,
            ..Default::default()
        },
    );
    // Simulate PointerDown at (64, 50) hitting target.
    if let Some(state) = world.resource_mut::<ScrollDragState>() {
        state.pointer = (crate::surface::PointerKind::Mouse, 0);
        state.active = true;
        state.resolved = true;
        state.target = target;
        state.last_resolved_target = Some(target);
        state.last_x = Fixed::from_int(64);
        state.last_y = Fixed::from_int(50);
        state.start_x = Fixed::from_int(64);
        state.start_y = Fixed::from_int(50);
    }
    let mut y = 50;
    for _ in 0..frames {
        y += dy_per_frame;
        let event = InputEvent::PointerMove {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(64),
            y: Fixed::from_int(y),
        };
        scroll_system(&mut world, target, &event, 128, 128);
    }
    world
        .get::<ScrollOffset>(target)
        .map(|s| s.y)
        .unwrap_or(Fixed::ZERO)
}

#[test]
fn elastic_false_at_top_drag_down_does_not_go_negative() {
    // init at top (y=0), drag finger down +5 px each of 10 frames.
    // Expected: scroll.y stays at 0, never goes negative.
    let final_y = run_drag(false, 0, 5, 10);
    assert!(
        final_y >= Fixed::ZERO,
        "scroll.y went negative: {:?}",
        final_y
    );
}

#[test]
fn elastic_false_pointer_up_clamps_inertia_projection() {
    use crate::ecs::World;
    use crate::input::event::input::InputEvent;
    use crate::input::event::scroll::components::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::ui::{ComputedRect, Widget};
    let mut world = World::new();
    world.insert_resource(ScrollDragState::default());
    world.insert_resource(ScrollMotion::default());
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(
        target,
        ComputedRect(crate::types::Rect::new(0, 0, 128, 114)),
    );
    world.insert(
        target,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
    );
    world.insert(
        target,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            elastic: false,
            content_height: Fixed::from_int(600),
            content_width: Fixed::ZERO,
            transition: None,
            ..Default::default()
        },
    );
    if let Some(state) = world.resource_mut::<ScrollDragState>() {
        state.pointer = (crate::surface::PointerKind::Mouse, 0);
        state.active = true;
        state.resolved = true;
        state.target = target;
        state.last_resolved_target = Some(target);
    }
    let motion = world.resource_mut::<ScrollMotion>().unwrap();
    motion.begin_pointer(target, 0);
    motion.record(target, (Fixed::ZERO, (-10).into()), Driver::Pointer, 10);
    let event = InputEvent::PointerUp {
        button: crate::surface::PointerButton::Primary,
        kind: crate::input::event::input::PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(64),
        y: Fixed::from_int(50),
    };
    scroll_system_with_target(&mut world, target, &event, 128, 128, None, 10);
    assert!(world.resource::<ScrollMotion>().unwrap().y.is_some());
    // Tick the spring forward and assert offset never goes negative.
    world.insert_resource(crate::ecs::DeltaTimeMs(16));
    for _ in 0..30 {
        scroll_inertia_system(&mut world).unwrap();
        let off = world
            .get::<ScrollOffset>(target)
            .map(|s| s.y)
            .unwrap_or(Fixed::ZERO);
        assert!(
            off >= Fixed::ZERO,
            "spring drove offset negative: {:?}",
            off
        );
    }
}

#[test]
fn pointer_cancel_stops_drag_without_inertia() {
    use crate::ui::{ComputedRect, Widget};

    let mut world = World::new();
    world.insert_resource(ScrollDragState::default());
    world.insert_resource(ScrollMotion::default());
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(
        target,
        ComputedRect(crate::types::Rect::new(0, 0, 128, 100)),
    );
    world.insert(
        target,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::from_int(40),
        },
    );
    world.insert(
        target,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            elastic: true,
            content_height: Fixed::from_int(500),
            content_width: Fixed::ZERO,
            transition: None,
            ..Default::default()
        },
    );
    if let Some(state) = world.resource_mut::<ScrollDragState>() {
        state.pointer = (crate::surface::PointerKind::Mouse, 0);
        state.active = true;
        state.resolved = true;
        state.target = target;
    }

    scroll_system(
        &mut world,
        target,
        &InputEvent::PointerCancel {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(64),
            y: Fixed::from_int(50),
        },
        128,
        100,
    );

    let state = world.resource::<ScrollDragState>().unwrap();
    assert!(!state.active);
    assert!(!state.resolved);
    let spring = world.resource::<ScrollMotion>().unwrap();
    assert!(spring.x.is_none());
    assert!(spring.y.is_none());
    assert!(spring.target_entity.is_none());
    assert_eq!(
        world.get::<ScrollOffset>(target).unwrap().y,
        Fixed::from_int(40)
    );
}

#[test]
fn elastic_false_inertia_never_paints_beyond_the_bottom_edge() {
    use crate::ecs::World;
    use crate::input::event::input::InputEvent;
    use crate::input::event::scroll::components::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::ui::{ComputedRect, Widget};

    let mut world = World::new();
    world.insert_resource(ScrollDragState::default());
    world.insert_resource(ScrollMotion::default());
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(
        target,
        ComputedRect(crate::types::Rect::new(0, 0, 128, 100)),
    );
    world.insert(
        target,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::from_int(380),
        },
    );
    world.insert(
        target,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            elastic: false,
            content_height: Fixed::from_int(500),
            content_width: Fixed::ZERO,
            transition: None,
            ..Default::default()
        },
    );
    if let Some(state) = world.resource_mut::<ScrollDragState>() {
        state.pointer = (crate::surface::PointerKind::Mouse, 0);
        state.active = true;
        state.resolved = true;
        state.target = target;
        state.last_resolved_target = Some(target);
    }
    let motion = world.resource_mut::<ScrollMotion>().unwrap();
    motion.begin_pointer(target, 0);
    motion.record(target, (Fixed::ZERO, 10.into()), Driver::Pointer, 10);
    scroll_system_with_target(
        &mut world,
        target,
        &InputEvent::PointerUp {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(64),
            y: Fixed::from_int(50),
        },
        128,
        100,
        None,
        10,
    );
    assert!(world.resource::<ScrollMotion>().unwrap().y.is_some());
    world.insert_resource(crate::ecs::DeltaTimeMs(16));

    for _ in 0..30 {
        scroll_inertia_system(&mut world).unwrap();
        let offset = world.get::<ScrollOffset>(target).unwrap().y;
        assert!(
            offset <= Fixed::from_int(400),
            "spring drove offset beyond the bottom edge: {offset:?}",
        );
    }
}

#[test]
fn fitting_ancestors_do_not_take_edge_gestures_from_a_nested_list() {
    use crate::ui::{ComputedRect, Parent};
    let (mut world, root) = fallback_scroll_world();
    let config = world.get_mut::<ScrollConfig>(root).unwrap();
    config.content_height = 100.into();
    config.direction = ScrollAxis::Both;
    let child = world.spawn_empty();
    world.insert(child, Parent(root));
    world.insert(child, ComputedRect(crate::types::Rect::new(0, 0, 80, 80)));
    world.insert(child, ScrollOffset::default());
    world.insert(
        child,
        ScrollConfig {
            content_height: 180.into(),
            ..Default::default()
        },
    );

    let target = |start, axis, dx: i32, dy: i32| {
        find_scroll_target_for_direction(&world, start, axis, dx.into(), dy.into())
    };
    assert_eq!(target(child, ScrollAxis::Vertical, 0, -10), Some(child));
    assert_eq!(target(child, ScrollAxis::Horizontal, 10, 0), None);
    assert_eq!(target(root, ScrollAxis::Vertical, 0, 10), None);
}

#[test]
fn find_scroll_target_walks_to_matching_axis() {
    use crate::ecs::World;
    use crate::input::event::scroll::components::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::ui::{ComputedRect, Widget};
    let mut world = World::new();
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(
        target,
        ComputedRect(crate::types::Rect::new(0, 0, 128, 114)),
    );
    world.insert(
        target,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::from_int(100),
        },
    );
    world.insert(
        target,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            elastic: false,
            content_height: Fixed::from_int(600),
            content_width: Fixed::ZERO,
            transition: None,
            ..Default::default()
        },
    );

    let found = find_scroll_target_for_direction(
        &world,
        target,
        ScrollAxis::Vertical,
        Fixed::ZERO,
        Fixed::from_int(40),
    );
    assert_eq!(
        found,
        Some(target),
        "wheel scroll target lookup must resolve a vertical scroller from the hit entity",
    );
}

#[test]
fn nearest_touch_action_arbitrates_pointer_drag_axes() {
    use crate::ecs::World;
    use crate::input::event::scroll::TouchAction;
    use crate::ui::Parent;

    let mut world = World::new();
    let root = world.spawn_empty();
    let parent = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(parent, Parent(root));
    world.insert(child, Parent(parent));
    world.insert(root, TouchAction::PanY);

    assert!(pointer_scroll_allowed(&world, child, ScrollAxis::Vertical));
    assert!(!pointer_scroll_allowed(
        &world,
        child,
        ScrollAxis::Horizontal
    ));

    world.insert(parent, TouchAction::None);
    assert!(!pointer_scroll_allowed(&world, child, ScrollAxis::Vertical));
    assert!(!pointer_scroll_allowed(
        &world,
        child,
        ScrollAxis::Horizontal
    ));

    world.insert(child, TouchAction::PanX);
    assert!(pointer_scroll_allowed(
        &world,
        child,
        ScrollAxis::Horizontal
    ));
    assert!(!pointer_scroll_allowed(&world, child, ScrollAxis::Vertical));
}

#[test]
fn auto_touch_action_preserves_ancestor_scroll_lookup() {
    use crate::ecs::World;
    use crate::input::event::scroll::TouchAction;
    use crate::ui::Parent;

    let mut world = World::new();
    let parent = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(child, Parent(parent));
    world.insert(child, TouchAction::Auto);

    assert!(pointer_scroll_allowed(&world, child, ScrollAxis::Vertical));
    assert!(pointer_scroll_allowed(
        &world,
        child,
        ScrollAxis::Horizontal
    ));
}

#[test]
fn drag_updates_scroll_offset_across_frames() {
    use crate::ecs::World;
    use crate::input::event::input::InputEvent;
    use crate::input::event::scroll::components::{ScrollAxis, ScrollConfig, ScrollOffset};
    use crate::ui::{ComputedRect, Widget};
    let mut world = World::new();
    world.insert_resource(ScrollDragState::default());
    let target = world.spawn_empty();
    world.insert(target, Widget::default());
    world.insert(
        target,
        ComputedRect(crate::types::Rect::new(0, 0, 128, 100)),
    );
    world.insert(
        target,
        ScrollOffset {
            x: Fixed::ZERO,
            y: Fixed::from_int(50),
        },
    );
    world.insert(
        target,
        ScrollConfig {
            direction: ScrollAxis::Vertical,
            elastic: false,
            content_height: Fixed::from_int(500),
            content_width: Fixed::ZERO,
            transition: None,
            ..Default::default()
        },
    );
    scroll_system(
        &mut world,
        target,
        &InputEvent::PointerDown {
            button: crate::surface::PointerButton::Primary,
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(64),
            y: Fixed::from_int(50),
        },
        128,
        100,
    );
    let mut y = 50;
    for _ in 0..4 {
        y += 5;
        scroll_system(
            &mut world,
            target,
            &InputEvent::PointerMove {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: Fixed::from_int(64),
                y: Fixed::from_int(y),
            },
            128,
            100,
        );
    }
    let offset = world.get::<ScrollOffset>(target).unwrap();
    let delta = offset.y - Fixed::from_int(50);
    assert_eq!(offset.x, Fixed::ZERO);
    assert!(
        delta.to_int().abs() >= 19,
        "expected |dy| ≈ 20, got {:?}",
        delta
    );
}

#[test]
fn fractional_wheel_snaps_to_physical_grid_with_subpixel_accumulator_and_hits_scroll_blit() {
    use crate::app::RenderViewport;
    use crate::types::{Point, Rect, Transform, Transform3D, Viewport};
    use crate::ui::render_system::PaintedScroll;

    for scale in [
        Fixed::ONE,
        Fixed::from_ratio(3, 2),
        Fixed::from_int(2),
        Fixed::from_int(3),
    ] {
        let (mut world, root) = fallback_scroll_world();
        world.insert_resource(ScrollPixelSnap(true));
        world.insert_resource(RenderViewport(Viewport::new(100, 100, scale)));
        world.get_mut::<ScrollConfig>(root).unwrap().elastic = false;
        world.get_mut::<ScrollConfig>(root).unwrap().content_height = Fixed::from_int(600);

        let rect = Rect::new(0, 0, 100, 100);
        let mut prev = PaintedScroll::capture(
            &world,
            root,
            rect,
            None,
            Transform::IDENTITY,
            Transform3D::IDENTITY,
            None,
        )
        .unwrap();

        let delta = Fixed::from_f32(-11.33);
        let event = InputEvent::Wheel {
            dx: Fixed::ZERO,
            dy: delta,
            x: 20.into(),
            y: 20.into(),
        };
        let mut blit_hits = 0usize;
        let allocs = crate::test_support::tracked_allocations(|| {
            for frame in 1..=8 {
                assert!(scroll_system_with_target(
                    &mut world,
                    root,
                    &event,
                    100,
                    100,
                    None,
                    frame * 16
                ));
                let cur = PaintedScroll::capture(
                    &world,
                    root,
                    rect,
                    None,
                    Transform::IDENTITY,
                    Transform3D::IDENTITY,
                    None,
                )
                .unwrap();
                let y = world.get::<ScrollOffset>(root).unwrap().y;
                assert_eq!(
                    (y * scale).fract(),
                    Fixed::ZERO,
                    "scale {scale:?}: scroll offset {y:?} must land on exact physical pixel"
                );
                assert!(
                    cur.shift_from(prev, Some(Point::ZERO), scale).is_some(),
                    "scale {scale:?}: frame {frame} must hit PaintedScroll::shift_from"
                );
                blit_hits += 1;
                prev = cur;
            }
        });
        assert_eq!(allocs, 0);
        assert_eq!(blit_hits, 8);
        // Total displacement ~ 8 * 11.33 = 90.64 (within 1 logical step, zero drift).
        let final_y = world.get::<ScrollOffset>(root).unwrap().y;
        assert!((final_y - Fixed::from_f32(90.64)).abs() <= Fixed::from_int(2));
    }

    // Slow subpixel trackpad stream at 2x Retina (step = 0.5 logical px) accumulates smoothly.
    let (mut world, root) = fallback_scroll_world();
    world.insert_resource(ScrollPixelSnap(true));
    world.insert_resource(RenderViewport(Viewport::new(100, 100, Fixed::from_int(2))));
    world.get_mut::<ScrollConfig>(root).unwrap().elastic = false;
    let tiny = InputEvent::Wheel {
        dx: Fixed::ZERO,
        dy: Fixed::from_f32(-0.2),
        x: 20.into(),
        y: 20.into(),
    };
    scroll_system_with_target(&mut world, root, &tiny, 100, 100, None, 16);
    assert_eq!(world.get::<ScrollOffset>(root).unwrap().y, Fixed::ZERO);
    scroll_system_with_target(&mut world, root, &tiny, 100, 100, None, 32);
    assert_eq!(
        world.get::<ScrollOffset>(root).unwrap().y,
        Fixed::from_ratio(1, 2)
    );
    // Programmatic jump resets the wheel accumulator.
    world.get_mut::<ScrollOffset>(root).unwrap().y = Fixed::from_int(40);
    scroll_system_with_target(&mut world, root, &tiny, 100, 100, None, 48);
    assert_eq!(
        world.get::<ScrollOffset>(root).unwrap().y,
        Fixed::from_int(40)
    );
}

#[test]
fn snap_scroll_preserves_fractional_max_skips_coarse_scales_and_clamps_elastic_settle() {
    // 1. Quarter-step / non-dyadic scales (1.25x, 1.33x, 1.75x) skip coarse >=4 lpx snapping.
    assert_eq!(scroll_snap_shift(Fixed::from_ratio(5, 4)), None);
    assert_eq!(scroll_snap_shift(Fixed::from_f32(1.33)), None);
    assert_eq!(scroll_snap_shift(Fixed::from_ratio(7, 4)), None);
    // 1x, 1.5x, 2x, 3x, 4x remain quantized with step <= 2 lpx.
    assert_eq!(scroll_snap_shift(Fixed::ONE), Some(8));
    assert_eq!(scroll_snap_shift(Fixed::from_ratio(3, 2)), Some(9));
    assert_eq!(scroll_snap_shift(Fixed::from_int(2)), Some(7));
    assert_eq!(scroll_snap_shift(Fixed::from_int(3)), Some(8));
    assert_eq!(scroll_snap_shift(Fixed::from_int(4)), Some(6));

    // 2. Non-elastic snapping never cuts off fractional bottom range (`max = 101.5` at 1.5x).
    let max_15 = Fixed::from_f32(101.5);
    assert_eq!(
        snap_scroll_axis(max_15, max_15, false, Fixed::from_ratio(3, 2)),
        max_15
    );
    assert_eq!(
        snap_scroll_axis(
            Fixed::from_f32(101.2),
            max_15,
            false,
            Fixed::from_ratio(3, 2)
        ),
        max_15
    );

    // 3. Elastic settle on fractional `max = 100.5` at 1x must never permanently overshoot `max`.
    use crate::surface::RenderViewport;
    use crate::types::Viewport;
    let (mut world, root) = fallback_scroll_world();
    world.insert_resource(ScrollPixelSnap(true));
    world.insert_resource(RenderViewport(Viewport::new(100, 100, Fixed::ONE)));
    world.get_mut::<ScrollConfig>(root).unwrap().elastic = true;
    world.get_mut::<ScrollConfig>(root).unwrap().content_height = Fixed::from_f32(200.5);
    world.get_mut::<ScrollOffset>(root).unwrap().y = Fixed::from_f32(100.5);
    for (event, hit, now) in [
        (
            InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 80.into(),
            },
            Some(root),
            0,
        ),
        (
            InputEvent::PointerMove {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 40.into(),
            },
            None,
            8,
        ),
        (
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                x: 20.into(),
                y: 40.into(),
            },
            None,
            8,
        ),
    ] {
        scroll_system_with_target(&mut world, root, &event, 100, 100, hit, now);
    }
    assert!(
        world.get::<ScrollOffset>(root).unwrap().y > Fixed::from_f32(100.5),
        "expected elastic overscroll past fractional max"
    );
    world.insert_resource(crate::ecs::DeltaTimeMs(16));
    for _ in 0..160 {
        scroll_inertia_system(&mut world).unwrap();
        if world.resource::<ScrollMotion>().unwrap().y.is_none() {
            break;
        }
    }
    assert!(world.resource::<ScrollMotion>().unwrap().y.is_none());
    let settled_y = world.get::<ScrollOffset>(root).unwrap().y;
    assert_eq!(settled_y, Fixed::from_f32(100.5));
}
