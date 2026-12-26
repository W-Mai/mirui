use mirui::anim::{
    AnimSlot, AnimValue, BOUNCY, EntityTransitions, MotionPolicy, PropertyAnimationPool, SMOOTH,
    SNAPPY, TransformState, Transition, with_transition, without_animation,
};
use mirui::core::reactive::Signal;
use mirui::prelude::*;
use mirui::ui::Style;
use mirui::ui::widgets::TransformOrigin;

const CARD: StylePreset = style! {
    border_radius: 7,
    scale: (1.0, 0.9),
    translate: (0, -6),
    rotate: 15,
    origin: TransformOrigin::TOP_LEFT,
    animate: (border_radius = BOUNCY, scale = BOUNCY),
};

#[test]
fn direct_and_preset_transitions_snap_mount_and_follow_precedence() {
    let mut app = App::headless(64, 64);
    app.add_plugin(
        StyleSheetPlugin::new().class("base", style!(animate: (border_radius = SMOOTH))),
    );
    let root = app.spawn_root().id();
    let radius = Signal::new(12);
    let scale = Signal::new(false);
    let read_radius = radius.clone();
    let read_scale = scale.clone();
    app.compose(root, move |cx| {
        ui! {
            Column () {
                View (
                    id: "card",
                    class: "base",
                    style: CARD,
                    border_radius: ${ read_radius.get() },
                    scale: ${ if read_scale.get() { 0.95 } else { 1.0 } },
                    animate: (border_radius = SNAPPY)
                )
                View (id: "plain")
            }
        }
    });
    app.render().unwrap();

    let card = app.world.find_by_id("card").unwrap();
    let plain = app.world.find_by_id("plain").unwrap();
    let layers = app.world.get::<EntityTransitions>(card).unwrap();
    assert_eq!(layers.get(AnimSlot::BorderRadius), Some(SNAPPY));
    assert_eq!(layers.inline_layer[0], (AnimSlot::BorderRadius, BOUNCY));
    assert_eq!(layers.class_layer[0], (AnimSlot::BorderRadius, SMOOTH));
    assert!(!app.world.has::<EntityTransitions>(plain));
    assert_eq!(
        app.world.get::<Style>(card).unwrap().border_radius,
        Fixed::from_int(12)
    );
    let state = app.world.get::<TransformState>(card).unwrap();
    assert_eq!(state.ty, Fixed::from_int(-6));
    assert_eq!(state.sx, Fixed::ONE);
    assert_eq!(state.sy, Fixed::ONE);
    assert_eq!(state.rotate_deg, Fixed::from_int(15));
    assert_eq!(
        app.world.get::<TransformOrigin>(card),
        Some(&TransformOrigin::TOP_LEFT)
    );

    radius.set(18);
    scale.set(true);
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        app.world.get::<Style>(card).unwrap().border_radius,
        Fixed::from_int(12)
    );
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&app.world, card, AnimSlot::BorderRadius),
        Some(AnimValue::Fixed(Fixed::from_int(18)))
    );
    assert_eq!(
        PropertyAnimationPool::effective_target_for(&app.world, card, AnimSlot::ScaleY),
        Some(AnimValue::Fixed(Fixed::from_f32(0.95)))
    );

    with_transition(Transition::immediate(), || radius.set(20));
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        app.world.get::<Style>(card).unwrap().border_radius,
        Fixed::from_int(20)
    );

    without_animation(|| scale.set(false));
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        app.world.get::<TransformState>(card).unwrap().sy,
        Fixed::ONE
    );
    assert!(
        !app.world
            .resource::<PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(card)
    );
    app.set_motion_policy(MotionPolicy::Reduced);
    with_transition(BOUNCY, || radius.set(24));
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(
        app.world.get::<Style>(card).unwrap().border_radius,
        Fixed::from_int(24)
    );
}

#[test]
fn tuple_presets_override_transition_slots_and_withdraw_inline_layer() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let active = Signal::new(true);
    let read = active.clone();
    app.compose(root, move |cx| {
        ui! {
            View (
                id: "card",
                style: ${
                    if read.get() {
                        (CARD, style!(border_radius : 9, animate : (border_radius = SNAPPY)))
                    } else {
                        (style!(), style!())
                    }
                }
            )
        }
    });
    let card = app.world.find_by_id("card").unwrap();
    let layers = app.world.get::<EntityTransitions>(card).unwrap();
    assert_eq!(layers.get(AnimSlot::BorderRadius), Some(SNAPPY));
    assert_eq!(layers.get(AnimSlot::ScaleY), Some(BOUNCY));
    assert_eq!(
        app.world.get::<Style>(card).unwrap().border_radius,
        Fixed::from_int(9)
    );
    active.set(false);
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    assert!(!app.world.has::<EntityTransitions>(card));
    assert_eq!(
        app.world.get::<Style>(card).unwrap().border_radius,
        Fixed::ZERO
    );
}

#[mirui::component]
#[derive(Default)]
struct OutlinedCard {
    #[property]
    pub label: i32,
}

#[test]
fn outline_works_on_custom_component_and_animates_without_negative_overshoot() {
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let width = Signal::new(4_i32);
    let read_width = width.clone();
    app.compose(root, move |cx| {
        ui! {
            Column () {
                OutlinedCard (
                    id: "static_custom",
                    label: 1,
                    outline: (ColorToken::Primary, 2)
                )
                OutlinedCard (
                    id: "anim_custom",
                    label: 2,
                    outline_color: ColorToken::Secondary,
                    outline_width: ${ read_width.get() },
                    animate: (outline_width = BOUNCY)
                )
            }
        }
    });
    app.render().unwrap();

    let static_custom = app.world.find_by_id("static_custom").unwrap();
    assert_eq!(
        app.world.get::<Outline>(static_custom),
        Some(&Outline::new(ColorToken::Primary, 2))
    );

    let anim_custom = app.world.find_by_id("anim_custom").unwrap();
    assert_eq!(
        app.world.get::<Outline>(anim_custom),
        Some(&Outline::new(ColorToken::Secondary, 4))
    );

    width.set(0);
    mirui::core::reactive::flush_signal_dirty(&mut app.world);
    for _ in 0..80 {
        PropertyAnimationPool::advance(&mut app.world);
        if let Some(outline) = app.world.get::<Outline>(anim_custom) {
            assert!(
                outline.width >= Fixed::ZERO,
                "spring overshoot must stay non-negative, got {:?}",
                outline.width
            );
        }
    }
    assert_eq!(
        app.world
            .get::<Outline>(anim_custom)
            .map_or(Fixed::ZERO, |o| o.width),
        Fixed::ZERO
    );
}
