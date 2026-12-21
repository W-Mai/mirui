use super::*;
use crate::input::event::{EventCapacity, gesture::Tap, runtime};

#[crate::event]
fn passthrough(_tap: event!(Tap)) -> bool {
    false
}

#[crate::event]
fn remove(node: entity!(), _tap: event!(Tap), commands: commands!()) {
    commands.despawn(node);
}

#[test]
fn failed_input_tuple_keeps_capacity_and_installs_no_partial_callbacks() {
    let mut world = World::new();
    runtime::configure(&mut world, EventCapacity::new()).unwrap();
    assert!(matches!(
        prepare_inputs(&mut world, (passthrough::callback(), remove::callback())),
        Err(RuntimeInstallError::MissingCommandCapacity)
    ));
    assert_eq!(
        runtime::configure(&mut world, EventCapacity::default()),
        Err(super::super::EventCapacityError::FrozenConfiguration)
    );
    let mut world = World::new();
    runtime::initialize(&mut world);
    let prepared =
        prepare_inputs(&mut world, (passthrough::callback(), remove::callback())).unwrap();
    assert_eq!(prepared.hooks.len(), 2);
    assert_eq!(prepared.max_dispatch, 2);
    assert_eq!(
        runtime::configure(&mut world, EventCapacity::new()),
        Err(super::super::capacity::EventCapacityError::FrozenConfiguration)
    );
}
