use super::*;
use crate::anim::{
    BOUNCY, INTERACTIVE, SMOOTH, SNAPPY, TransformState, ease, with_transition, without_animation,
};
use crate::test_support::tracked_allocations;
use crate::types::{Color, Dimension};
use crate::ui::dirty::{Dirty, VisualDirty};
use crate::ui::offscreen::{OffscreenGeneration, OffscreenRender};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::{FontSize, Parent, Style};
use alloc::borrow::Cow;
use core::any::TypeId;

#[test]
fn interpolation_respects_domains_and_integer_limits() {
    assert_eq!(u8::lerp(20, 255, Fixed::from_int(2)), 255);
    assert_eq!(u8::lerp(2, 1, Fixed::HALF), 2);
    assert_eq!(i32::lerp(i32::MIN, i32::MAX, Fixed::HALF), 0);
    assert_eq!(i32::lerp(i32::MAX, i32::MIN, Fixed::from_int(2)), i32::MIN);
    assert_eq!(i32::lerp(i32::MIN, i32::MAX, Fixed::MIN), i32::MIN);
    assert!(!Dimension::can_interpolate(
        Dimension::Auto,
        Dimension::FULL
    ));
    assert!(!Dimension::can_interpolate(
        Dimension::ZERO,
        Dimension::FULL
    ));
    assert!(!FontSize::can_interpolate(
        FontSize::Native,
        FontSize::pixels(12)
    ));
    assert_eq!(
        FontSize::lerp(FontSize::Pixels(2), FontSize::Pixels(1), Fixed::from_int(2)),
        FontSize::Pixels(1)
    );
}

#[test]
fn style_target_and_first_tick_respect_precedence_and_immediate_cancellation() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Style::default());
    let ui = Transition::tween(100, &ease::LINEAR);
    let mut layers = EntityTransitions {
        ui_layer: Cow::Owned(alloc::vec![(AnimSlot::BorderRadius, ui)]),
        inline_layer: Cow::Borrowed(&[(AnimSlot::BorderRadius, SMOOTH)]),
        class_layer: Cow::Borrowed(&[(AnimSlot::BorderRadius, BOUNCY)]),
    };
    assert_eq!(layers.get(AnimSlot::BorderRadius), Some(ui));
    let saved_ui = core::mem::take(&mut layers.ui_layer);
    assert_eq!(layers.get(AnimSlot::BorderRadius), Some(SMOOTH));
    layers.ui_layer = saved_ui;
    world.insert(entity, layers);
    world.insert_resource(DeltaTimeMs(100));
    let set = PropertyAnimationPool::set_style_slot;
    let target = AnimValue::Fixed(100.into());
    set(&mut world, entity, AnimSlot::BorderRadius, target);
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&world, entity, AnimSlot::BorderRadius),
        Some(target)
    );
    PropertyAnimationPool::advance(&mut world);
    let mut expected_tick = ui.motion(Fixed::ZERO, 100.into());
    expected_tick.tick(16);
    assert_eq!(
        world.get::<Style>(entity).unwrap().border_radius,
        expected_tick.value()
    );
    assert!(!world.has::<Dirty>(entity));
    with_transition(INTERACTIVE, || {
        set(
            &mut world,
            entity,
            AnimSlot::BorderRadius,
            AnimValue::Fixed(50.into()),
        )
    });
    assert_eq!(
        world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .style_tracks[0]
            .transition,
        INTERACTIVE
    );
    without_animation(|| {
        set(
            &mut world,
            entity,
            AnimSlot::BorderRadius,
            AnimValue::Fixed((-4).into()),
        )
    });
    assert_eq!(
        world.get::<Style>(entity).unwrap().border_radius,
        Fixed::ZERO
    );
    assert!(
        !world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );
    world.insert_resource(MotionPolicy::Reduced);
    with_transition(BOUNCY, || {
        set(&mut world, entity, AnimSlot::BorderRadius, target)
    });
    assert_eq!(
        world.get::<Style>(entity).unwrap().border_radius,
        Fixed::from_int(100)
    );
    assert!(world.resource::<PropertyAnimationPool>().unwrap().is_idle());
}

#[test]
fn colors_use_live_base_theme_and_preserve_spring_velocity_only_on_reversal() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    let from = AnimValue::Color(None);
    let primary = ThemedColor::Token(ColorToken::Primary);
    let to = AnimValue::Color(Some(primary));
    world.insert(entity, Style::default());
    world.insert_resource(Theme::default());
    world.insert_resource(DeltaTimeMs(16));
    let set = PropertyAnimationPool::set_style_slot;
    let slot = AnimSlot::BgColor;
    with_transition(BOUNCY, || set(&mut world, entity, slot, to));
    PropertyAnimationPool::advance(&mut world);
    let Some(ThemedColor::Raw(first)) = world.get::<Style>(entity).unwrap().bg_color else {
        panic!("raw color sample");
    };
    assert!(first.a > 0 && first.a < 255);
    let red = Color::rgb(255, 0, 0);
    world
        .resource_mut::<Theme>()
        .unwrap()
        .set(ColorToken::Primary, red);
    PropertyAnimationPool::advance(&mut world);
    let Some(ThemedColor::Raw(before)) = world.get::<Style>(entity).unwrap().bg_color else {
        panic!("raw color sample");
    };
    assert_eq!(before, Color::rgba(255, 0, 0, before.a));

    let spring = |world: &World| {
        let Motion::Spring(spring) = world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .style_tracks[0]
            .driver
            .motion
        else {
            panic!("spring track");
        };
        spring
    };
    let old = spring(&world);
    with_transition(SNAPPY, || set(&mut world, entity, slot, from));
    let reversed = spring(&world);
    assert_eq!(
        reversed.precise_position(),
        Fixed64::from_fixed(PROGRESS_END) - old.precise_position()
    );
    assert_eq!(
        reversed.precise_velocity(),
        Fixed64::ZERO - old.precise_velocity()
    );
    assert_eq!(
        world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .style_tracks[0]
            .from,
        to
    );
    PropertyAnimationPool::advance(&mut world);

    let snapshot = world.get::<Style>(entity).unwrap().bg_color;
    let third = ThemedColor::Token(ColorToken::Secondary);
    with_transition(BOUNCY, || {
        set(&mut world, entity, slot, AnimValue::Color(Some(third)))
    });
    assert_eq!(spring(&world).velocity, Fixed::ZERO);
    assert_eq!(
        world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .style_tracks[0]
            .from,
        AnimValue::Color(snapshot)
    );
    for _ in 0..120 {
        PropertyAnimationPool::advance(&mut world);
    }
    assert_eq!(world.get::<Style>(entity).unwrap().bg_color, Some(third));
}

#[test]
fn slots_record_the_correct_dirty_kind() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Style::default());
    world.insert(entity, OffscreenRender::new());
    world.insert(entity, OffscreenGeneration(11));
    world.watch_component_type(TypeId::of::<Style>());
    world.drain_component_changes(|_, _| {});
    let check = |world: &mut World, slot, target, expected| {
        PropertyAnimationPool::set_style_slot(world, entity, slot, target);
        let mut observed = None;
        world.drain_component_changes(|_, change| observed = Some(change.kind));
        assert_eq!(observed, Some(expected));
    };
    check(
        &mut world,
        AnimSlot::BorderRadius,
        AnimValue::Fixed(5.into()),
        ComponentChangeKind::Visual,
    );
    check(
        &mut world,
        AnimSlot::TextColor,
        AnimValue::Color(Some(Color::rgb(10, 20, 30).into())),
        ComponentChangeKind::InheritedStyle(crate::ui::style::TEXT_COLOR),
    );
    assert!(!world.has::<Dirty>(entity));
    check(
        &mut world,
        AnimSlot::Width,
        AnimValue::Dimension(Dimension::px(45)),
        ComponentChangeKind::Layout,
    );
    check(
        &mut world,
        AnimSlot::FontSize,
        AnimValue::FontSize(FontSize::Pixels(0)),
        ComponentChangeKind::InheritedStyle(crate::ui::style::FONT_SIZE),
    );
    assert_eq!(
        world.get::<Style>(entity).unwrap().font_size,
        FontSize::Pixels(1)
    );
    world.remove::<VisualDirty>(entity);
    PropertyAnimationPool::set_style_slot(
        &mut world,
        entity,
        AnimSlot::Opacity,
        AnimValue::Opacity(91),
    );
    assert!(
        world
            .get::<VisualDirty>(entity)
            .is_some_and(|dirty| *dirty == VisualDirty::Transform)
    );
    assert_eq!(world.get::<OffscreenGeneration>(entity).unwrap().0, 11);

    without_animation(|| {
        PropertyAnimationPool::set_style_slot(
            &mut world,
            entity,
            AnimSlot::Width,
            AnimValue::Dimension(Dimension::FULL),
        )
    });
    with_transition(BOUNCY, || {
        PropertyAnimationPool::set_style_slot(
            &mut world,
            entity,
            AnimSlot::Width,
            AnimValue::Dimension(Dimension::px(16)),
        )
    });
    assert_eq!(
        world.get::<Style>(entity).unwrap().layout.width,
        Dimension::px(16)
    );
    assert!(world.resource::<PropertyAnimationPool>().is_none());
}

#[derive(Default)]
struct ModelField(Fixed);
impl Component for ModelField {}

fn animate_test_field(world: &mut World, entity: Entity, target: Fixed) {
    animate_test_field_with(world, entity, target, SNAPPY);
}

fn animate_test_field_with(
    world: &mut World,
    entity: Entity,
    target: Fixed,
    transition: Transition,
) {
    PropertyAnimationPool::animate_field::<ModelField, Fixed>(
        world,
        entity,
        0,
        (|field| &field.0, |field| &mut field.0),
        target,
        transition,
        PropertyChange::Visual,
    );
}

#[test]
fn first_scale_animation_creates_transform_state_only_when_it_writes() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Style::default());
    let slot = AnimSlot::ScaleX;
    let transition = Transition::tween(100, &ease::LINEAR);
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&world, entity, slot),
        Some(AnimValue::Fixed(Fixed::ONE))
    );
    with_transition(transition, || {
        PropertyAnimationPool::set_style_slot(&mut world, entity, slot, AnimValue::Fixed(2.into()))
    });
    assert!(!world.has::<TransformState>(entity));
    PropertyAnimationPool::advance(&mut world);
    let scale = world.get::<TransformState>(entity).unwrap().sx;
    assert!(scale > Fixed::ONE && scale < Fixed::from_int(2));
    assert_eq!(
        world
            .get::<crate::ui::widgets::transform::WidgetTransform>(entity)
            .unwrap()
            .0
            .m00,
        scale
    );

    world.despawn(entity);
    PropertyAnimationPool::advance(&mut world);
    assert!(
        !world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&world, entity, slot),
        None
    );
}

#[test]
fn custom_field_records_changes_only_when_its_value_moves() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, ModelField::default());
    world.watch_component_type(TypeId::of::<ModelField>());
    world.drain_component_changes(|_, _| {});
    let transition = Transition::tween(100, &ease::LINEAR);
    let check_unchanged = |world: &mut World| {
        world.drain_component_changes(|_, change| {
            panic!("unexpected component notification: {change:?}")
        });
    };
    animate_test_field_with(&mut world, entity, Fixed::ZERO, transition);
    check_unchanged(&mut world);
    animate_test_field_with(&mut world, entity, Fixed::ONE, transition);
    check_unchanged(&mut world);

    world.insert_resource(DeltaTimeMs(0));
    PropertyAnimationPool::advance(&mut world);
    check_unchanged(&mut world);

    world.resource_mut::<DeltaTimeMs>().unwrap().0 = 16;
    PropertyAnimationPool::advance(&mut world);
    let mut kind = None;
    world.drain_component_changes(|_, change| {
        assert_eq!(change.key, TypeId::of::<ModelField>().into());
        kind = Some(change.kind);
    });
    assert_eq!(kind, Some(ComponentChangeKind::Visual));
}

#[test]
fn same_tick_tween_reverts_cancel_both_style_and_custom_tracks() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    let initial = ThemedColor::Token(ColorToken::Primary);
    world.insert(
        entity,
        Style {
            bg_color: Some(initial),
            ..Style::default()
        },
    );
    world.insert(entity, ModelField::default());
    let transition = Transition::tween(150, &ease::LINEAR);
    let set_style = |world: &mut World, color| {
        with_transition(transition, || {
            PropertyAnimationPool::set_style_slot(
                world,
                entity,
                AnimSlot::BgColor,
                AnimValue::Color(Some(color)),
            );
        })
    };
    set_style(&mut world, ThemedColor::Token(ColorToken::Secondary));
    animate_test_field_with(&mut world, entity, Fixed::ONE, transition);
    assert!(
        world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );

    set_style(&mut world, initial);
    animate_test_field_with(&mut world, entity, Fixed::ZERO, transition);
    assert!(
        !world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );
    assert_eq!(world.get::<Style>(entity).unwrap().bg_color, Some(initial));
    assert_eq!(world.get::<ModelField>(entity).unwrap().0, Fixed::ZERO);
}

#[test]
fn steady_state_and_retargets_reuse_all_track_storage() {
    let mut world = World::new();
    let parent = world.spawn_empty();
    let entity = world.spawn_empty();
    world.insert(entity, Parent(parent));
    world.insert(parent, crate::ui::Children(alloc::vec![entity]));
    world.insert(entity, ModelField::default());
    world.insert_resource(DeltaTimeMs(16));
    let start = Fixed::from_ratio(95, 100);
    TransformState {
        sx: start,
        ..TransformState::default()
    }
    .apply(&mut world, entity);
    let set = |world: &mut World, v| {
        with_transition(SMOOTH, || {
            PropertyAnimationPool::set_style_slot(
                world,
                entity,
                AnimSlot::ScaleX,
                AnimValue::Fixed(v),
            )
        });
    };
    set(&mut world, Fixed::ONE);
    animate_test_field(&mut world, entity, Fixed::ONE);

    let target = crate::core::reactive::Signal::new(Fixed::ZERO);
    let input = target.clone();
    let projected =
        crate::ui::UiScope::new(&mut world, entity).animated_value(SMOOTH, move || input.get());
    let read =
        |world: &mut World| crate::core::reactive::with_world_scope(world, || projected.get());
    target.set(Fixed::ONE);
    crate::ui::flush_bindings(&mut world);
    PropertyAnimationPool::advance(&mut world);
    assert_ne!(world.get::<TransformState>(entity).unwrap().sx, Fixed::ONE);
    assert_ne!(read(&mut world), Fixed::ONE);

    assert_eq!(
        tracked_allocations(|| {
            for i in 0..48 {
                set(&mut world, if i % 2 == 0 { start } else { Fixed::ONE });
                animate_test_field(
                    &mut world,
                    entity,
                    if i % 2 == 0 { Fixed::ZERO } else { Fixed::ONE },
                );
                PropertyAnimationPool::advance(&mut world);
            }
            PropertyAnimationPool::snap_subtree(&mut world, parent);
            PropertyAnimationPool::advance(&mut world);
        }),
        0
    );
    assert_eq!(world.get::<TransformState>(entity).unwrap().sx, Fixed::ONE);
    assert_eq!(world.get::<ModelField>(entity).unwrap().0, Fixed::ONE);
    assert_eq!(read(&mut world), Fixed::ONE);
    assert!(
        !world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );

    set(&mut world, start);
    animate_test_field(&mut world, entity, Fixed::ZERO);
    target.set(Fixed::ZERO);
    crate::ui::flush_bindings(&mut world);
    crate::ui::retirement::despawn_subtree(&mut world, entity);
    assert!(world.resource::<PropertyAnimationPool>().unwrap().is_idle());
    assert_eq!(
        tracked_allocations(|| PropertyAnimationPool::advance(&mut world)),
        0
    );
}

#[test]
fn app_registers_one_property_system_and_completes_tracks_when_motion_is_reduced() {
    let mut app = crate::app::App::headless(10, 10);
    app.enable_default_systems().enable_default_systems();
    let entity = app.world.spawn_empty();
    app.world.insert(entity, Style::default());
    let transition = Transition::tween(100, &ease::LINEAR);
    with_transition(transition, || {
        PropertyAnimationPool::set_style_slot(
            &mut app.world,
            entity,
            AnimSlot::BorderRadius,
            AnimValue::Fixed(100.into()),
        )
    });
    app.tick();
    let mut expected = transition.motion(Fixed::ZERO, 100.into());
    expected.tick(16);
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().border_radius,
        expected.value()
    );
    assert_eq!(app.motion_policy(), MotionPolicy::Normal);
    app.set_motion_policy(MotionPolicy::Reduced);
    assert_eq!(app.motion_policy(), MotionPolicy::Reduced);
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().border_radius,
        Fixed::from_int(100)
    );
    assert!(
        !app.world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );
}

#[test]
fn app_defers_animation_pool_and_pending_enters_install_no_drivers() {
    let mut app = crate::app::App::headless(16, 16);
    assert!(app.world.resource::<PropertyAnimationPool>().is_none());
    assert!(
        !app.systems
            .iter()
            .any(|system| system.name == "property_animation")
    );

    let entity = app.world.spawn_empty();
    app.world.insert(entity, Style::default());
    PropertyAnimationPool::queue_pending_enter(&mut app.world, entity);
    let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
    assert!(pool.field.is_none());
    assert!(pool.style.is_none());

    // Plain slot reconciliation without style transitions or overrides writes directly
    // and leaves both animation drivers uninstalled.
    PropertyAnimationPool::reconcile_slot(
        &mut app.world,
        entity,
        AnimSlot::BorderRadius,
        AnimValue::Fixed(12.into()),
        false,
    );
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().border_radius,
        Fixed::from_int(12)
    );
    app.step();
    let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
    assert!(pool.field.is_none());
    assert!(pool.style.is_none());
    assert!(
        !app.systems
            .iter()
            .any(|system| system.name == "property_animation")
    );
    app.set_motion_policy(MotionPolicy::Reduced);
}

#[test]
fn dual_drivers_stay_orthogonal_and_share_one_system_in_either_order() {
    let transition = Transition::tween(100, &ease::LINEAR);
    let count_anim_systems = |app: &crate::app::App<_, _>| {
        app.systems
            .iter()
            .filter(|system| system.name == "property_animation")
            .count()
    };

    // Order 1: field driver activates first, then style driver activates later.
    {
        let mut app = crate::app::App::headless(16, 16);
        let entity = app.world.spawn_empty();
        app.world.insert(entity, Style::default());
        app.world.insert(entity, ModelField::default());

        animate_test_field_with(&mut app.world, entity, Fixed::from_int(100), transition);
        let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
        assert!(pool.field.is_some());
        assert!(pool.style.is_none());

        app.step();
        assert_eq!(count_anim_systems(&app), 1);
        let field_after_step_1 = app.world.get::<ModelField>(entity).unwrap().0;
        assert!(field_after_step_1 > Fixed::ZERO && field_after_step_1 < Fixed::from_int(100));

        with_transition(transition, || {
            PropertyAnimationPool::reconcile_slot(
                &mut app.world,
                entity,
                AnimSlot::BorderRadius,
                AnimValue::Fixed(100.into()),
                false,
            );
        });
        let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
        assert!(pool.field.is_some());
        assert!(pool.style.is_some());

        app.step();
        assert_eq!(count_anim_systems(&app), 1);
        let field_after_step_2 = app.world.get::<ModelField>(entity).unwrap().0;
        let radius_after_step_2 = app.world.get::<Style>(entity).unwrap().border_radius;
        assert!(field_after_step_2 > field_after_step_1);
        assert!(radius_after_step_2 > Fixed::ZERO && radius_after_step_2 < Fixed::from_int(100));
    }

    // Order 2: style driver activates first, then field driver activates later.
    {
        let mut app = crate::app::App::headless(16, 16);
        let entity = app.world.spawn_empty();
        app.world.insert(entity, Style::default());
        app.world.insert(entity, ModelField::default());

        crate::ui::style::install_ui_transitions(
            &mut app.world,
            entity,
            &[(AnimSlot::BorderRadius, transition)],
        );
        let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
        assert!(pool.style.is_some());
        assert!(pool.field.is_none());

        PropertyAnimationPool::reconcile_slot(
            &mut app.world,
            entity,
            AnimSlot::BorderRadius,
            AnimValue::Fixed(100.into()),
            false,
        );
        app.step();
        assert_eq!(count_anim_systems(&app), 1);
        let radius_after_step_1 = app.world.get::<Style>(entity).unwrap().border_radius;
        assert!(radius_after_step_1 > Fixed::ZERO && radius_after_step_1 < Fixed::from_int(100));

        animate_test_field_with(&mut app.world, entity, Fixed::from_int(100), transition);
        let pool = app.world.resource::<PropertyAnimationPool>().unwrap();
        assert!(pool.style.is_some());
        assert!(pool.field.is_some());

        app.step();
        assert_eq!(count_anim_systems(&app), 1);
        let radius_after_step_2 = app.world.get::<Style>(entity).unwrap().border_radius;
        let field_after_step_2 = app.world.get::<ModelField>(entity).unwrap().0;
        assert!(radius_after_step_2 > radius_after_step_1);
        assert!(field_after_step_2 > Fixed::ZERO && field_after_step_2 < Fixed::from_int(100));
    }
}

#[test]
fn enable_default_systems_attaches_existing_animation_driver() {
    let mut app =
        crate::app::App::builder(crate::surface::framebuf::FramebufSurface::headless(16, 16))
            .without_clock()
            .without_default_systems()
            .build();
    let entity = app.world.spawn_empty();
    app.world.insert(entity, Style::default());
    let transition = Transition::tween(100, &ease::LINEAR);
    with_transition(transition, || {
        PropertyAnimationPool::set_style_slot(
            &mut app.world,
            entity,
            AnimSlot::BorderRadius,
            AnimValue::Fixed(100.into()),
        )
    });
    app.step();
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().border_radius,
        Fixed::ZERO
    );
    app.enable_default_systems();
    app.step();
    assert!(app.world.get::<Style>(entity).unwrap().border_radius > Fixed::ZERO);
}
