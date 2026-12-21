use super::*;
use core::any::TypeId;

use crate::ecs::Component;
use crate::ecs::query::system::{ComponentDriver, EntityItem, OptionalRead, Read, Write};
use crate::test_support::tracked_allocations;

#[derive(Debug, PartialEq, Eq)]
struct Position(i32);

impl Component for Position {}

#[derive(Debug, PartialEq, Eq)]
struct Velocity(i32);

impl Component for Velocity {}

struct Clock(u32);
struct Settings(u32);
struct Missing;

#[test]
fn resource_borrows_keep_the_fetched_world_identity_without_allocating() {
    let mut first = World::new();
    let mut other = World::new();
    first.insert_resource(Clock(4));
    first.insert_resource(Settings(2));
    let owner = first.id();
    crate::core::reactive::with_world_scope(&mut other, || {
        assert_eq!(
            tracked_allocations(|| {
                // SAFETY: all declared resource types are disjoint.
                let (clock, mut settings, missing) = unsafe {
                    fetch_system_params::<(Res<Clock>, ResMut<Settings>, OptionalRes<Missing>)>(
                        &mut first,
                        "resource-owner",
                    )
                };
                assert_eq!(clock.owner, owner);
                assert_eq!(settings.owner, owner);
                assert!(missing.is_none());
                settings.0 += clock.0;
            }),
            0
        );
    });
    let read = OptionalRes::<Settings>::read_for_view(&first).unwrap();
    assert_eq!(read.owner, owner);
    assert_eq!(read.0, 6);
}

#[test]
fn aggregate_fetch_combines_resources_and_multiple_queries() {
    let mut world = World::new();
    world.insert_resource(Clock(4));
    world.insert_resource(Settings(2));
    let first = world.spawn_empty();
    world.insert(first, Position(3));
    world.insert(first, Velocity(5));
    let second = world.spawn_empty();
    world.insert(second, Position(7));

    type Positions = QueryParam<
        ComponentDriver<Position>,
        (EntityItem, Read<Position>, OptionalRead<Velocity>),
        (),
    >;
    type Velocities = QueryParam<ComponentDriver<Velocity>, Write<Velocity>, ()>;
    type Params = (
        Res<Clock>,
        ResMut<Settings>,
        OptionalRes<Missing>,
        Positions,
        Velocities,
    );

    // SAFETY: this test's parameter set has no conflicting accesses and no
    // structural World operations occur while the returned values live.
    let (clock, mut settings, missing, positions, velocities) =
        unsafe { fetch_system_params::<Params>(&mut world, "aggregate") };
    settings.0 += clock.0;
    assert!(missing.is_none());
    let rows = positions
        .into_iter()
        .map(|(entity, position, velocity)| (entity, position.0, velocity.map(|v| v.0)))
        .collect::<alloc::vec::Vec<_>>();
    for mut velocity in velocities {
        velocity.0 += 1;
    }

    assert_eq!(settings.0, 6);
    assert_eq!(rows, [(first, 3, Some(5)), (second, 7, None)]);
    assert_eq!(world.get::<Velocity>(first), Some(&Velocity(6)));
}

#[test]
#[should_panic(expected = "callback `required` requires resource")]
fn required_resource_reports_callback_and_type() {
    let mut world = World::new();
    // SAFETY: the sole read is conflict-free; the test verifies the
    // required-resource failure before any reference is returned.
    let _ = unsafe { fetch_system_params::<(Res<Missing>,)>(&mut world, "required") };
}

#[test]
fn aggregate_fetch_and_iteration_do_not_allocate() {
    let mut world = World::new();
    world.insert_resource(Clock(4));
    let entity = world.spawn_empty();
    world.insert(entity, Position(3));
    type Positions = QueryParam<ComponentDriver<Position>, (EntityItem, Read<Position>), ()>;
    type Params = (Res<Clock>, Positions);

    let allocations = tracked_allocations(|| {
        // SAFETY: both accesses are read-only and the body performs no
        // structural World operation.
        let (clock, positions) = unsafe { fetch_system_params::<Params>(&mut world, "allocation") };
        assert_eq!(clock.0, 4);
        assert_eq!(positions.into_iter().count(), 1);
    });

    assert_eq!(allocations, 0);
}

#[test]
fn aggregate_preflight_reserves_all_mutable_query_changes_before_iteration() {
    const ROWS: usize = 65;

    let mut world = World::new();
    for value in 0..ROWS {
        let entity = world.spawn_empty();
        world.insert(entity, Position(value as i32));
        world.insert(entity, Velocity(value as i32));
    }

    // Establish an individual high-water mark for each watched type. The
    // combined callback still needs room for both write streams at once.
    world.watch_component_type(TypeId::of::<Position>());
    world.drain_component_changes(|_, _| {});
    world.watch_component_type(TypeId::of::<Velocity>());
    world.drain_component_changes(|_, _| {});

    type Positions = QueryParam<ComponentDriver<Position>, Write<Position>, ()>;
    type Velocities = QueryParam<ComponentDriver<Velocity>, Write<Velocity>, ()>;
    type Params = (Positions, Velocities);

    // SAFETY: the two mutable queries access distinct component types and
    // no structural World operation occurs while either query is alive.
    let (positions, velocities) =
        unsafe { fetch_system_params::<Params>(&mut world, "change-budget") };
    let allocations = tracked_allocations(|| {
        for mut position in positions {
            position.0 += 1;
        }
        for mut velocity in velocities {
            velocity.0 += 1;
        }
    });

    assert_eq!(allocations, 0);
}
