use super::*;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::{EventCapacity, runtime};
use crate::ui::dirty::VisualDirty;

#[derive(Default)]
struct SelectionTrace(Option<SelectionChanged>);

#[crate::event]
fn record_selection(input: event!(SelectionChanged), selected: res!(mut SelectionTrace)) {
    selected.0 = Some(*input);
}

#[crate::event]
fn remove_bar(node: entity!(), bars: query!(TabBar, VisualDirty), commands: commands!()) {
    assert!(bars.get(node).is_some());
    commands.despawn(node);
}

#[test]
fn defaults() {
    let tb = TabBar::new(4);
    assert_eq!(tb.count, 4);
    assert_eq!(tb.selected, 0);
    assert_eq!(tb.indicator_offset, Fixed::ZERO);
}

#[test]
fn with_indicator_overrides() {
    use crate::types::Color;
    let tb = TabBar::new(3)
        .with_indicator_color(Color::rgb(255, 0, 0))
        .with_indicator_height(5);
    assert_eq!(tb.indicator_color, ThemedColor::Raw(Color::rgb(255, 0, 0)));
    assert_eq!(tb.indicator_height, Fixed::from_int(5));
}

#[test]
fn with_indicator_token_via_into() {
    let tb = TabBar::new(3).with_indicator_color(ColorToken::Success);
    assert_eq!(tb.indicator_color, ThemedColor::Token(ColorToken::Success),);
}

#[test]
fn builder_inserts_style_and_typed_event_binding() {
    let mut world = World::new();
    world.insert_resource(SelectionTrace::default());
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .commands(crate::input::event::view_input::fixture_capacity())
            .notifications::<SelectionChanged>(1)
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(
        TabBar::build(3)
            .on_event(TabBar::SelectionChanged, record_selection::callback())
            .style(crate::ui::Style::default()),
    );
    world.insert(entity, ComputedRect(Rect::new(0, 0, 90, 20)));
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(world.has::<crate::ui::Widget>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 45.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(world.get::<TabBar>(entity).unwrap().selected, 1);
    assert!(world.has::<TabIndicatorTween>(entity));
    assert!(world.has::<VisualDirty>(entity));
    assert_eq!(world.resource::<SelectionTrace>().unwrap().0, None);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
    assert_eq!(
        world.resource::<SelectionTrace>().unwrap().0,
        Some(SelectionChanged { old: 0, new: 1 })
    );
    world.resource_mut::<SelectionTrace>().unwrap().0 = None;
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 45.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
    assert_eq!(world.resource::<SelectionTrace>().unwrap().0, None);
}

#[test]
fn bare_builder_does_not_require_notification_storage() {
    let mut world = World::new();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(TabBar::build(3));
    world.insert(entity, ComputedRect(Rect::new(0, 0, 90, 20)));
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 45.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(world.get::<TabBar>(entity).unwrap().selected, 1);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
}

#[test]
fn selection_callback_can_remove_tab_bar_after_the_input_route() {
    let mut world = World::new();
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .notifications::<SelectionChanged>(1)
            .commands(crate::input::event::view_input::fixture_capacity())
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent)
        .spawn(TabBar::build(3).on_event(TabBar::SelectionChanged, remove_bar::callback()));
    world.insert(entity, ComputedRect(Rect::new(0, 0, 90, 20)));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 45.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert!(world.is_alive(entity));
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
    assert!(!world.is_alive(entity));
}
