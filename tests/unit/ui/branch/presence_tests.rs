use super::*;
use crate::anim::{
    EntityPresence, PresencePhase, PropertyAnimationPool, TransformState, Transition, ease,
};
use crate::prelude::{App, Dimension, Fixed, FlexDirection, Position, Style};
use crate::types::Viewport;
use crate::ui::{
    ComputedRect, UiScope,
    property::{Property, prop::Visible},
};

const MOTION: Transition = Transition::tween(80, &ease::LINEAR);

#[test]
fn initially_empty_branch_enters_on_later_selection() {
    let mut world = World::new();
    let parent = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(child, Parent(parent));
    let branches = [alloc::vec![child]];
    let mut presence = EntityPresence::default();
    presence.upsert_ui(PresencePhase::Enter, MOTION.slide_px(0, 12));
    world.insert(child, presence);
    prepare(&mut world, parent, &branches);
    select(&mut world, &branches, None, None, true);
    assert!(!world.has::<TransformState>(child));
    select(&mut world, &branches, None, Some(0), false);
    assert_eq!(world.get::<TransformState>(child).unwrap().ty, 12);
    for _ in 0..8 {
        PropertyAnimationPool::advance(&mut world);
    }
    assert_eq!(world.get::<TransformState>(child).unwrap().ty, Fixed::ZERO);
}

#[test]
fn cached_exit_pins_flex_flow_and_releases_layout_on_reentry_and_completion() {
    for direction in [
        FlexDirection::Row,
        FlexDirection::Column,
        FlexDirection::Stack,
    ] {
        let mut app = App::headless(160, 160);
        let parent = app.spawn_root().id();
        let world = &mut app.world;
        let parent_style = &mut world.get_mut::<Style>(parent).unwrap().layout;
        parent_style.direction = direction;
        parent_style.padding = crate::prelude::Padding::all(4);
        let mut style = Style::default();
        style.layout.width = Dimension::px(40);
        style.layout.height = Dimension::px(30);
        style.layout.min_width = Dimension::px(18);
        style.layout.min_height = Dimension::px(17);
        style.layout.max_width = Dimension::px(60);
        style.layout.max_height = Dimension::px(50);
        style.layout.grow = Fixed::ONE;
        style.layout.shrink = Fixed::from_int(2);
        let resting = style.layout;
        let mut layers = EntityPresence::default();
        layers.upsert_ui(PresencePhase::Enter, MOTION.slide_px(0, 16));
        layers.upsert_ui(PresencePhase::Exit, MOTION.slide_px(20, 0));
        let outgoing = UiScope::new(world, parent).spawn((style.clone(), layers));
        let incoming = UiScope::new(world, parent).spawn(style);
        let branches = [alloc::vec![outgoing], alloc::vec![incoming]];
        prepare(world, parent, &branches);
        select(world, &branches, None, Some(0), true);
        assert!(!world.has::<TransformState>(outgoing));
        let viewport = Viewport::new(160, 160, Fixed::ONE);
        crate::ui::render_system::try_update_layout(world, parent, &viewport).unwrap();
        let original = world.get::<ComputedRect>(outgoing).unwrap().0;
        select(world, &branches, Some(0), Some(1), false);
        assert!(is_exiting(world, outgoing));
        assert!(!is_effectively_hidden(world, outgoing));
        // An unchanged independent visibility binding cannot cancel the branch exit.
        Visible::apply_binding(world, outgoing, true, false);
        assert!(is_exiting(world, outgoing));
        let layout = world.get::<Style>(outgoing).unwrap().layout;
        if direction == FlexDirection::Stack {
            assert_eq!(layout.position, Position::Flex);
        } else {
            assert_eq!(layout.position, Position::Absolute);
            assert_eq!(layout.width, Dimension::Px(original.w));
            assert_eq!(layout.height, Dimension::Px(original.h));
            assert_eq!(layout.min_width, Dimension::Auto);
            assert_eq!(layout.max_height, Dimension::Auto);
            assert_eq!((layout.grow, layout.shrink), (Fixed::ZERO, Fixed::ZERO));
        }
        crate::ui::render_system::try_update_layout(world, parent, &viewport).unwrap();
        assert_eq!(world.get::<ComputedRect>(outgoing).unwrap().0, original);
        assert_eq!(world.get::<ComputedRect>(incoming).unwrap().0, original);

        PropertyAnimationPool::advance(world);
        let displayed = world.get::<TransformState>(outgoing).copied().unwrap();
        select(world, &branches, Some(1), Some(0), false);
        assert!(!is_exiting(world, outgoing));
        assert!(!is_effectively_hidden(world, outgoing));
        assert_eq!(
            world.get::<TransformState>(outgoing).copied(),
            Some(displayed)
        );
        assert_eq!(world.get::<Style>(outgoing).unwrap().layout, resting);

        select(world, &branches, Some(0), Some(1), false);
        for _ in 0..8 {
            PropertyAnimationPool::advance(world);
        }
        assert!(is_effectively_hidden(world, outgoing));
        assert!(!is_exiting(world, outgoing));
        assert_eq!(world.get::<Style>(outgoing).unwrap().layout, resting);
    }
}
