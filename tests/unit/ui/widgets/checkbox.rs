use super::*;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::{EventCapacity, runtime};
use crate::ui::dirty::VisualDirty;

#[derive(Default)]
struct ToggleTrace {
    calls: usize,
    checked: bool,
}

#[crate::event]
fn record_toggle(input: event!(Toggled), trace: res!(mut ToggleTrace)) {
    trace.calls += 1;
    trace.checked = input.now;
}

#[crate::event]
fn remove_checkbox(node: entity!(), values: query!(Checkbox, VisualDirty), commands: commands!()) {
    assert!(values.get(node).is_some());
    commands.despawn(node);
}

#[test]
fn build_spawns_checkbox_with_style_and_typed_event_binding() {
    let mut world = World::new();
    world.insert_resource(ToggleTrace::default());
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .commands(crate::input::event::view_input::fixture_capacity())
            .notifications::<Toggled>(1)
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(
        Checkbox::build()
            .on_event(Checkbox::Toggled, record_toggle::callback())
            .style(crate::ui::Style::default()),
    );
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(world.has::<crate::ui::Widget>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: crate::types::Fixed::ZERO,
                y: crate::types::Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(world.resource::<ToggleTrace>().unwrap().calls, 0);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
    let trace = world.resource::<ToggleTrace>().unwrap();
    assert_eq!(trace.calls, 1);
    assert!(trace.checked);
}

#[test]
fn bare_builder_does_not_require_notification_storage() {
    let mut world = World::new();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(Checkbox::build());
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: crate::types::Fixed::ZERO,
                y: crate::types::Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert!(world.get::<Checkbox>(entity).unwrap().checked);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
}

#[test]
fn external_checked_value_and_tap_share_one_update_path() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Checkbox::new());
    let update = world
        .get_mut::<Checkbox>(entity)
        .unwrap()
        .update_checked(true);
    assert!(world.get::<Checkbox>(entity).unwrap().checked);
    assert_eq!(update, PropertyChange::Visual);
    assert_eq!(
        world
            .get_mut::<Checkbox>(entity)
            .unwrap()
            .update_checked(true),
        PropertyChange::Unchanged
    );
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: crate::types::Fixed::ZERO,
                y: crate::types::Fixed::ZERO,
                target: entity,
            },
        )
        .unwrap()
    );
    assert!(!world.get::<Checkbox>(entity).unwrap().checked);
    assert!(world.has::<VisualDirty>(entity));
}

#[test]
fn tap_callback_can_remove_checkbox_after_invalidation_and_input() {
    let mut world = World::new();
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .notifications::<Toggled>(1)
            .commands(crate::input::event::view_input::fixture_capacity())
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent)
        .spawn(Checkbox::build().on_event(Checkbox::Toggled, remove_checkbox::callback()));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: crate::types::Fixed::ZERO,
                y: crate::types::Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert!(world.is_alive(entity));
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
    assert!(!world.is_alive(entity));
}

#[test]
fn programmatic_checked_value_does_not_publish_user_toggled_notification() {
    let mut world = World::new();
    world.insert_resource(ToggleTrace::default());
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .commands(crate::input::event::view_input::fixture_capacity())
            .notifications::<Toggled>(1)
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent)
        .spawn(Checkbox::build().on_event(Checkbox::Toggled, record_toggle::callback()));
    crate::ui::property::apply_to_world::<crate::ui::property::prop::CheckboxChecked>(
        &mut world, entity, true,
    );
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
    assert_eq!(world.resource::<ToggleTrace>().unwrap().calls, 0);
}
