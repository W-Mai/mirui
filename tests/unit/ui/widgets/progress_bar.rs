use super::*;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::{EventCapacity, runtime};
use crate::ui::dirty::VisualDirty;

#[derive(Default)]
struct ValueTrace(Option<ValueChanged>);

#[crate::event]
fn record_value(input: event!(ValueChanged), values: res!(mut ValueTrace)) {
    values.0 = Some(*input);
}

#[test]
fn build_spawns_progress_bar_with_style_and_typed_event_binding() {
    let mut world = World::new();
    world.insert_resource(ValueTrace::default());
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .commands(crate::input::event::view_input::fixture_capacity())
            .notifications::<ValueChanged>(1)
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(
        ProgressBar::build()
            .on_event(ProgressBar::ValueChanged, record_value::callback())
            .style(crate::ui::Style::default()),
    );
    world.insert(entity, crate::ui::ComputedRect(Rect::new(0, 0, 100, 20)));
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(world.has::<crate::ui::Widget>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 75.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert!(world.has::<VisualDirty>(entity));
    assert_eq!(world.resource::<ValueTrace>().unwrap().0, None);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
    assert_eq!(
        world.resource::<ValueTrace>().unwrap().0,
        Some(ValueChanged {
            old: Fixed::ZERO,
            new: Fixed::from_ratio(3, 4)
        })
    );
    world.resource_mut::<ValueTrace>().unwrap().0 = None;
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 75.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
    assert_eq!(world.resource::<ValueTrace>().unwrap().0, None);
}

#[test]
fn bare_builder_does_not_require_notification_storage() {
    let mut world = World::new();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(ProgressBar::build());
    world.insert(entity, crate::ui::ComputedRect(Rect::new(0, 0, 100, 20)));
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 150.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(world.get::<ProgressBar>(entity).unwrap().value, Fixed::ONE);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
}
