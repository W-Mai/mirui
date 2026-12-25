use super::*;
use crate::anim::{MotionPolicy, SNAPPY, ease, with_transition, without_animation};
use crate::types::Rect;
use crate::ui::property::{Property, prop::Visible};
use crate::ui::{Children, NodeOpacity};

const TWEEN: Transition = Transition::tween(80, &ease::LINEAR);
const ENTER: Presence = TWEEN.slide_px(0, 12);
const EXIT: Presence = TWEEN.slide_px(20, 0);

fn declare(world: &mut World, entity: Entity, enter: Option<Presence>, exit: Presence) {
    let mut layers = EntityPresence::default();
    if let Some(enter) = enter {
        layers.upsert_ui(PresencePhase::Enter, enter);
    }
    layers.upsert_ui(PresencePhase::Exit, exit);
    world.insert(entity, layers);
}

fn node(world: &mut World) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, ComputedRect(Rect::new(0, 0, 20, 20)));
    entity
}

fn state(world: &World, entity: Entity) -> TransformState {
    world
        .get::<TransformState>(entity)
        .copied()
        .unwrap_or_default()
}

fn finish(world: &mut World) {
    for _ in 0..36 {
        PropertyAnimationPool::advance(world);
    }
}

#[test]
fn wire_round_trip_and_layer_precedence() {
    const POSE: Presence = SNAPPY
        .slide_px(0, 12)
        .scale(Fixed::from_ratio(7, 8))
        .rotate_deg(15)
        .fade();
    let mut wire = PresenceSpec::try_from(POSE).unwrap();
    assert!(wire.is_valid());
    assert_eq!(wire.mask, PresenceSpec::ALL_MASK);
    assert_eq!(Presence::try_from(wire), Ok(POSE));
    assert_eq!(POSE.translate_y(), Some(12.into()));
    assert_eq!(POSE.rotation_degrees(), Some(15.into()));
    assert_eq!(POSE.opacity_value(), Some(0));
    assert_eq!(ENTER.scale_x(), None);
    assert!(core::mem::size_of::<Presence>() <= 40);
    assert_eq!(
        core::mem::size_of::<EntityPresence>(),
        3 * core::mem::size_of::<Layer>() + core::mem::size_of::<&'static StyleAnimDriver>()
    );
    assert_eq!(PresencePhase::from_u8(0), Some(PresencePhase::Enter));
    assert_eq!(PresencePhase::from_u8(1), Some(PresencePhase::Exit));
    assert_eq!(PresencePhase::from_u8(2), None);

    wire.mask &= !PresenceSpec::TY;
    assert_eq!(Presence::try_from(wire), Err(()));
    wire.translate_y_raw = 0;
    wire.mask |= PresenceSpec::IS_EXIT;
    assert!(!wire.is_valid());
    wire.mask &= !PresenceSpec::IS_EXIT;
    wire.transition.pad = 1;
    assert!(!wire.is_valid());

    let mut layers = EntityPresence::default();
    assert!(layers.is_empty());
    layers.set_class(Cow::Borrowed(&[
        (PresencePhase::Enter, POSE),
        (PresencePhase::Enter, ENTER),
    ]));
    assert_eq!(layers.get(PresencePhase::Enter), Some(ENTER));
    layers.upsert_inline(PresencePhase::Enter, EXIT);
    assert_eq!(layers.get(PresencePhase::Enter), Some(EXIT));
    layers.upsert_ui(PresencePhase::Enter, POSE);
    assert_eq!(layers.get(PresencePhase::Enter), Some(POSE));
    layers.set_ui(Cow::Borrowed(&[]));
    layers.set_inline(Cow::Borrowed(&[]));
    assert_eq!(layers.get(PresencePhase::Enter), Some(ENTER));
}

#[test]
fn visible_mount_snaps_and_reentry_without_enter_animates_from_displayed_pose() {
    let mut world = World::new();
    let entity = node(&mut world);
    declare(&mut world, entity, None, SNAPPY.slide_px(20, 0));
    Visible::apply_binding(&mut world, entity, false, true);
    assert!(world.has::<Hidden>(entity));
    assert!(!is_exiting(&world, entity));
    Visible::apply_binding(&mut world, entity, true, false);
    Visible::apply_binding(&mut world, entity, false, false);
    assert!(is_exiting(&world, entity));
    assert!(!world.has::<Hidden>(entity));
    PropertyAnimationPool::advance(&mut world);
    let before = state(&world, entity);
    assert!(before.tx > Fixed::ZERO);
    Visible::apply_binding(&mut world, entity, true, false);
    assert!(!is_exiting(&world, entity));
    assert_eq!(state(&world, entity), before);
    finish(&mut world);
    assert!(!world.has::<Hidden>(entity));
    assert_eq!(state(&world, entity), TransformState::default());
}

#[test]
fn presence_effective_transition_and_missing_channels_leave_no_exit() {
    let mut world = World::new();
    let entity = node(&mut world);
    declare(&mut world, entity, Some(ENTER), EXIT);
    world.insert_resource(MotionPolicy::Reduced);
    Visible::apply_binding(&mut world, entity, false, false);
    assert!(world.has::<Hidden>(entity));
    assert!(!is_exiting(&world, entity));
    Visible::apply_binding(&mut world, entity, true, false);
    assert!(!world.has::<TransformState>(entity));
    world.insert_resource(MotionPolicy::Normal);

    without_animation(|| Visible::apply_binding(&mut world, entity, false, false));
    assert!(world.has::<Hidden>(entity));
    assert!(!is_exiting(&world, entity));
    with_transition(Transition::immediate(), || {
        Visible::apply_binding(&mut world, entity, true, false)
    });
    assert!(!world.has::<TransformState>(entity));

    for exit in [
        TWEEN.slide_px(0, 0),
        TWEEN.scale(Fixed::ONE),
        TWEEN.opacity(255),
    ] {
        declare(&mut world, entity, None, exit);
        Visible::apply_binding(&mut world, entity, false, false);
        assert!(world.has::<Hidden>(entity));
        assert!(!is_exiting(&world, entity));
        assert!(!world.has::<NodeOpacity>(entity));
        Visible::apply_binding(&mut world, entity, true, false);
    }

    declare(
        &mut world,
        entity,
        None,
        Transition::immediate().slide_px(20, 0),
    );
    with_transition(TWEEN, || {
        Visible::apply_binding(&mut world, entity, false, false)
    });
    assert!(is_exiting(&world, entity));
    PropertyAnimationPool::advance(&mut world);
    without_animation(|| {
        Visible::apply(&mut world, entity, true);
    });
    assert!(!is_exiting(&world, entity));
    assert!(!world.has::<TransformState>(entity));
    assert!(!world.has::<WidgetTransform>(entity));
}

#[test]
fn exit_waits_for_all_channels_and_fades_without_offscreen() {
    let mut world = World::new();
    let entity = node(&mut world);
    declare(&mut world, entity, None, TWEEN.slide_px(20, 0).fade());
    world.insert(entity, NodeOpacity(192));
    Visible::apply_binding(&mut world, entity, false, false);
    PropertyAnimationPool::advance(&mut world);
    assert!(world.get::<NodeOpacity>(entity).unwrap().0 < 192);
    assert!(is_exiting(&world, entity));
    finish(&mut world);
    assert!(world.has::<Hidden>(entity));
    assert!(!world.has::<Exiting>(entity));
    assert!(!world.has::<TransformState>(entity));
    assert!(!world.has::<WidgetTransform>(entity));
    assert_eq!(world.get::<NodeOpacity>(entity).unwrap().0, 192);

    Visible::apply_binding(&mut world, entity, true, false);
    world.remove::<NodeOpacity>(entity);
    declare(&mut world, entity, None, TWEEN.fade());
    Visible::apply_binding(&mut world, entity, false, false);
    PropertyAnimationPool::advance(&mut world);
    assert!(is_exiting(&world, entity));
    assert!(world.get::<NodeOpacity>(entity).unwrap().0 < 255);
    finish(&mut world);
    assert!(!is_exiting(&world, entity));
    assert!(world.has::<Hidden>(entity));
    assert_eq!(world.get::<NodeOpacity>(entity).map_or(255, |o| o.0), 255);
}

#[test]
fn warmed_presence_cycles_reuse_allocation_capacity() {
    let mut world = World::new();
    let entity = node(&mut world);
    declare(&mut world, entity, Some(ENTER.fade()), EXIT.fade());
    let cycle = |world: &mut World| {
        Visible::apply_binding(world, entity, false, false);
        assert!(is_exiting(world, entity));
        PropertyAnimationPool::advance(world);
        Visible::apply_binding(world, entity, true, false);
        assert!(!is_exiting(world, entity));
        finish(world);
        Visible::apply_binding(world, entity, false, false);
        finish(world);
        assert!(world.has::<Hidden>(entity));
        assert_eq!(world.get::<NodeOpacity>(entity).map_or(255, |o| o.0), 255);
        Visible::apply_binding(world, entity, true, false);
        finish(world);
        PropertyAnimationPool::queue_pending_enter(world, entity);
        PropertyAnimationPool::flush_pending_enters(world);
        finish(world);
    };
    for _ in 0..3 {
        cycle(&mut world);
    }
    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..16 {
            cycle(&mut world);
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn exiting_descendants_are_excluded_from_input_and_scroll_bounds() {
    use crate::input::event::{
        focus::{FocusState, Focusable},
        hit_test,
        listeners::InputBranch,
        scroll::bounds::scroll_bounds,
    };
    use crate::prelude::App;
    use crate::types::Viewport;
    use crate::ui::{HitTarget, UiScope, render_system::try_update_layout};

    let mut app = App::headless(100, 80);
    app.with_widget(crate::input::event::scroll::view());
    let root = app.spawn_root().id();
    let world = &mut app.world;
    world.insert(root, crate::input::event::scroll::ScrollOffset::default());
    fn absolute(width: i32, height: i32) -> Style {
        Style {
            layout: LayoutStyle {
                position: Position::Absolute,
                left: Dimension::ZERO,
                top: Dimension::ZERO,
                width: Dimension::px(width),
                height: Dimension::px(height),
                ..LayoutStyle::default()
            },
            ..Style::default()
        }
    }
    let below = UiScope::new(world, root).spawn((absolute(80, 80), HitTarget));
    let top = UiScope::new(world, root).spawn(absolute(90, 120));
    let target = UiScope::new(world, top).spawn((absolute(80, 80), HitTarget, Focusable));
    declare(world, top, None, EXIT);
    let viewport = Viewport::new(100, 80, Fixed::ONE);
    try_update_layout(world, root, &viewport).unwrap();
    assert_eq!(
        hit_test::hit_test(world, root, 10.into(), 10.into(), 100, 80),
        Some(target)
    );
    assert_eq!(scroll_bounds(world, root).unwrap().max_y, 40);
    world.insert_resource(FocusState {
        focused: Some(target),
    });
    Visible::apply_binding(world, top, false, false);
    assert!(is_exiting_in_tree(world, target));
    assert!(!crate::ui::retained::display_enabled(world, target));
    assert!(crate::ui::retained::enabled(world, target));
    assert!(crate::input::event::entity_or_ancestor_disabled(
        world, target
    ));
    assert!(!InputBranch::scan(world, target).unwrap().allowed());
    assert!(world.resource::<FocusState>().unwrap().focused.is_none());
    assert_eq!(scroll_bounds(world, root).unwrap().max_y, Fixed::ZERO);
    crate::ui::render_system::prepare_input_geometry(world, root, &viewport).unwrap();
    assert_eq!(
        world
            .get::<crate::input::event::scroll::ScrollBounds>(root)
            .unwrap()
            .max_y,
        0
    );
    assert_eq!(
        hit_test::hit_test(world, root, 10.into(), 10.into(), 100, 80),
        Some(below)
    );
    assert_eq!(world.get::<Children>(top).unwrap().0, [target]);
}

#[test]
fn exit_pose_uses_authored_transform_targets_and_restores_them_when_reduced() {
    let mut world = World::new();
    let entity = node(&mut world);
    let resting = TransformState {
        tx: 10.into(),
        ty: 16.into(),
        sx: 2.into(),
        sy: 3.into(),
        rotate_deg: 20.into(),
    };
    resting.apply(&mut world, entity);
    world.insert(entity, NodeOpacity(190));
    let exit = TWEEN
        .slide_px(15, -7)
        .scale_xy(Fixed::HALF, Fixed::ONE)
        .rotate_deg(45)
        .fade();
    declare(&mut world, entity, None, exit);
    with_transition(TWEEN, || {
        PropertyAnimationPool::set_style_slot(
            &mut world,
            entity,
            AnimSlot::TranslateX,
            AnimValue::Fixed(30.into()),
        );
        PropertyAnimationPool::set_style_slot(
            &mut world,
            entity,
            AnimSlot::Opacity,
            AnimValue::Opacity(220),
        );
    });
    Visible::apply_binding(&mut world, entity, false, false);
    assert!(is_exiting(&world, entity));
    for (slot, target) in [
        (AnimSlot::TranslateX, 45),
        (AnimSlot::TranslateY, 9),
        (AnimSlot::ScaleX, 1),
        (AnimSlot::ScaleY, 3),
        (AnimSlot::RotateDeg, 65),
    ] {
        assert_eq!(
            PropertyAnimationPool::effective_target_for(&world, entity, slot),
            Some(AnimValue::Fixed(target.into()))
        );
    }
    PropertyAnimationPool::advance(&mut world);
    world.insert_resource(MotionPolicy::Reduced);
    PropertyAnimationPool::advance(&mut world);
    assert!(world.has::<Hidden>(entity));
    assert!(!is_exiting(&world, entity));
    assert_eq!(
        state(&world, entity),
        TransformState {
            tx: 30.into(),
            ..resting
        }
    );
    assert_eq!(world.get::<NodeOpacity>(entity).unwrap().0, 220);
}

#[test]
fn snapping_an_ancestor_finalizes_nested_hides() {
    let mut world = World::new();
    let root = node(&mut world);
    let parent = node(&mut world);
    let leaf = node(&mut world);
    world.insert(root, Children(alloc::vec![parent]));
    world.insert(parent, Parent(root));
    world.insert(parent, Children(alloc::vec![leaf]));
    world.insert(leaf, Parent(parent));
    declare(&mut world, parent, Some(ENTER), EXIT);
    declare(&mut world, leaf, Some(ENTER), EXIT);
    for entity in [leaf, parent] {
        Visible::apply_binding(&mut world, entity, false, false);
        assert!(is_exiting(&world, entity));
    }
    PropertyAnimationPool::advance(&mut world);
    PropertyAnimationPool::snap_subtree(&mut world, root);
    for entity in [leaf, parent] {
        assert!(world.has::<Hidden>(entity));
        assert!(!world.has::<Exiting>(entity));
        assert!(!world.has::<TransformState>(entity));
    }
}

#[test]
fn guarded_retirement_restores_pose_when_completion_is_denied() {
    let mut world = World::new();
    let entity = node(&mut world);
    declare(&mut world, entity, None, EXIT);
    TransformState::default().apply(&mut world, entity);
    crate::ui::retire_or_despawn_subtree_if(&mut world, entity, |world, target| {
        world
            .get::<Children>(target)
            .is_none_or(|children| children.0.is_empty())
    });
    assert!(is_exiting(&world, entity));
    let child = node(&mut world);
    world.insert(entity, Children(alloc::vec![child]));
    world.insert(child, crate::ui::Parent(entity));
    finish(&mut world);
    assert!(!is_exiting(&world, entity));
    assert!(world.is_alive(entity));
    assert!(world.is_alive(child));
    assert_eq!(state(&world, entity), TransformState::default());
}
