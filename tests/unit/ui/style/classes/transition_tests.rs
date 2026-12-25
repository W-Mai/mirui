use super::*;
use crate::anim::{BOUNCY, SNAPPY, with_transition, without_animation};
use crate::core::reactive::{Signal, flush_signal_dirty};
use crate::types::Fixed;
use crate::ui::Style;

fn radius(value: i32) -> ClassRule {
    ClassRule {
        common: StyleFields {
            border_radius: Some(Fixed::from_int(value)),
            ..StyleFields::EMPTY
        },
        widget: RuleWidget::Any,
        transitions: Cow::Borrowed(&[]),
        presence: Cow::Borrowed(&[]),
    }
}

#[test]
fn class_changes_wait_for_exit_and_keep_their_transition_scope() {
    use crate::anim::{EntityPresence, ExitCompletion, PresencePhase, begin_enter, begin_exit};
    use crate::ui::ComputedRect;

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Style::default());
    world.insert(entity, ComputedRect(crate::types::Rect::new(0, 0, 24, 24)));
    install_classes(&mut world, entity, "card", 0);
    world
        .resource_mut::<StyleSheet>()
        .unwrap()
        .set("card", radius(3));
    reconcile_classes(&mut world);

    let mut presence = EntityPresence::default();
    presence.upsert_ui(PresencePhase::Exit, SNAPPY.slide_px(20, 0));
    world.insert(entity, presence);
    assert!(begin_exit(&mut world, entity, ExitCompletion::HideVisible));
    with_transition(SNAPPY, || {
        world
            .resource_mut::<StyleSheet>()
            .unwrap()
            .set("card", radius(8))
    });
    reconcile_classes(&mut world);
    assert_eq!(world.get::<Style>(entity).unwrap().border_radius, 3);

    begin_enter(&mut world, entity);
    reconcile_classes(&mut world);
    assert_eq!(world.get::<Style>(entity).unwrap().border_radius, 3);
    assert_eq!(
        PropertyAnimationPool::effective_target_for(
            &world,
            entity,
            crate::anim::AnimSlot::BorderRadius
        ),
        Some(crate::anim::AnimValue::Fixed(8.into()))
    );
}

#[test]
fn deferred_members_and_rules_keep_their_latest_scope_until_reconcile() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Style::default());
    install_classes(&mut world, entity, "first", 0);
    let source = Signal::new(3);
    let read = source.clone();
    with_transition(SNAPPY, || {
        world
            .resource_mut::<StyleSheet>()
            .unwrap()
            .bind_class("first", move || radius(read.get()));
    });
    assert!(world.get::<Membership>(entity).unwrap().initial_reconcile);
    prepare_rules(&mut world);
    assert_eq!(
        world.resource::<StyleSheet>().unwrap().rules[0].pending_override,
        TransitionOverride::override_with(SNAPPY)
    );
    reconcile_classes(&mut world);
    assert!(!world.get::<Membership>(entity).unwrap().initial_reconcile);

    with_transition(BOUNCY, || source.set(4));
    without_animation(|| source.set(5));
    flush_signal_dirty(&mut world);
    assert_eq!(
        world.resource::<StyleSheet>().unwrap().rules[0].pending_override,
        TransitionOverride::Suppress
    );
    reconcile_classes(&mut world);
    assert_eq!(
        world.get::<Style>(entity).unwrap().border_radius,
        Fixed::from_int(5)
    );
    assert_eq!(
        world.resource::<StyleSheet>().unwrap().rules[0].pending_override,
        TransitionOverride::Inherit
    );

    with_transition(SNAPPY, || {
        replace_classes(&mut world, entity, "other".into())
    });
    without_animation(|| replace_classes(&mut world, entity, "first".into()));
    assert_eq!(
        world.get::<Membership>(entity).unwrap().pending_override,
        TransitionOverride::Suppress
    );
    let sheet = world.resource_mut::<StyleSheet>().unwrap();
    with_transition(BOUNCY, || sheet.set("first", radius(6)));
    assert_eq!(
        sheet.rules[0].pending_override,
        TransitionOverride::override_with(BOUNCY)
    );
    without_animation(|| assert!(sheet.remove("first")));
    assert_eq!(
        sheet.rules[0].pending_override,
        TransitionOverride::Suppress
    );
    reconcile_classes(&mut world);
    assert_eq!(
        world.get::<Membership>(entity).unwrap().pending_override,
        TransitionOverride::Inherit
    );
    assert!(world.resource::<StyleSheet>().unwrap().rules.is_empty());
}
#[test]
fn class_reverts_to_presented_value_and_warm_reconciliation_reuses_layers() {
    use crate::anim::{AnimSlot, AnimValue, Transition, ease};
    use crate::prelude::*;
    use crate::test_support::tracked_allocations;

    const TWEEN: Transition = Transition::tween(300, &ease::LINEAR);
    const INLINE: StylePreset = style!(animate: (rotate = TWEEN));
    let mut app = App::headless(40, 40);
    app.add_plugin(
        StyleSheetPlugin::new()
            .class(
                "base",
                style!(
                    border_radius: 4,
                    animate: (border_radius = TWEEN),
                ),
            )
            .class(
                "lifted",
                style!(
                    border_radius: 12,
                    translate: (0, -4),
                    animate: (translate = TWEEN),
                ),
            ),
    );
    let root = app.spawn_root().id();
    let on = Signal::new(false);
    let read_classes = on.clone();
    let read_style = on.clone();
    let read_rotate = on.clone();
    app.compose(root, move |cx| {
        ui! {
            View (
                id: "animated",
                class: ${ ("base", read_classes.get().then_some("lifted")) },
                style: ${
                    (
                        INLINE,
                        style!(
                            scale : if read_style.get() { 0.95 } else { 1.0 }, animate : (scale = TWEEN)
                        ),
                    )
                },
                rotate: ${ if read_rotate.get() { 15 } else { 0 } },
                animate: (rotate = TWEEN)
            )
        }
    });
    let entity = app.world.find_by_id("animated").unwrap();
    reconcile_classes(&mut app.world);
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().border_radius,
        Fixed::from_int(4)
    );

    let reconcile = |world: &mut World, value| {
        on.set(value);
        flush_signal_dirty(world);
        reconcile_classes(world);
    };
    reconcile(&mut app.world, true);
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().border_radius,
        Fixed::from_int(4)
    );
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&app.world, entity, AnimSlot::BorderRadius),
        Some(AnimValue::Fixed(Fixed::from_int(12))),
    );
    reconcile(&mut app.world, false);
    assert!(
        !app.world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );
    let mut scheduler = crate::ecs::system::SystemScheduler::new();
    scheduler.add(PropertyAnimationPool::system());
    let frame = |scheduler: &mut crate::ecs::system::SystemScheduler, world: &mut World, value| {
        reconcile(world, value);
        assert!(scheduler.run_all(world).is_ok());
    };
    for _ in 0..8 {
        frame(&mut scheduler, &mut app.world, true);
        frame(&mut scheduler, &mut app.world, false);
    }
    assert_eq!(
        tracked_allocations(|| {
            for _ in 0..8 {
                frame(&mut scheduler, &mut app.world, true);
                frame(&mut scheduler, &mut app.world, false);
            }
        }),
        0,
    );
}
