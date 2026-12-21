use super::*;
use crate::core::reactive::identity::SlotId;
use crate::ecs::World;

fn id(slot: u32, generation: u32) -> EffectId {
    EffectId(SlotId { slot, generation })
}

#[test]
fn entity_and_world_members_keep_full_identity_and_registry_order() {
    let mut index = EffectIndex::new();
    let a = World::new();
    let b = World::new();
    let entity = Entity {
        id: 1,
        generation: 2,
    };
    let replacement = Entity {
        generation: 3,
        ..entity
    };
    for world in [a.id(), b.id()] {
        index.register_world(world, EffectIndex::prepare_world(0).unwrap());
    }
    for (world, entity, effect) in [
        (a.id(), entity, id(9, 0)),
        (a.id(), replacement, id(2, 1)),
        (b.id(), entity, id(0, 1)),
        (a.id(), entity, id(1, 4)),
    ] {
        index.prepare_owned(world, 0).unwrap();
        index.insert_owned(world, Some(entity), effect);
    }
    assert_eq!(index.first_world(a.id()), Some(id(1, 4)));
    assert_eq!(
        index.first_entity(a.id(), entity, |_| false),
        Some(id(1, 4))
    );
    assert!(!index.remove(a.id(), Some(entity), id(1, 3)));
    assert!(!index.remove(a.id(), Some(replacement), id(1, 4)));
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert!(index.remove(a.id(), Some(entity), id(1, 4)));
            assert_eq!(
                index.first_entity(a.id(), entity, |_| false),
                Some(id(9, 0))
            );
            assert_eq!(index.first_world(a.id()), Some(id(2, 1)));
            assert!(index.remove(a.id(), Some(entity), id(9, 0)));
        }),
        0
    );
    assert_eq!(index.first_entity(a.id(), entity, |_| false), None);
    assert_eq!(
        index.first_entity(a.id(), replacement, |_| false),
        Some(id(2, 1))
    );
    assert_eq!(
        index.first_entity(b.id(), entity, |_| false),
        Some(id(0, 1))
    );
    assert_eq!(index.entities.len(), 2);
}

#[test]
fn all_worlds_retain_unbound_headroom_after_owned_spawns() {
    let mut index = EffectIndex::new();
    let a = World::new();
    let b = World::new();
    for world in [a.id(), b.id()] {
        index.register_world(world, EffectIndex::prepare_world(2).unwrap());
    }
    for slot in 0..8 {
        index.prepare_owned(a.id(), 2).unwrap();
        index.insert_owned(a.id(), None, id(slot, 0));
    }
    index
        .reserve_unbound([a.id(), b.id()].into_iter(), 3)
        .unwrap();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for slot in 8..11 {
                index.bind_world(a.id(), id(slot, 0));
            }
            for slot in 11..14 {
                index.bind_world(b.id(), id(slot, 0));
            }
        }),
        0
    );
    for slot in 8..11 {
        assert!(index.remove(a.id(), None, id(slot, 0)));
    }
    for slot in 11..14 {
        assert!(index.remove(b.id(), None, id(slot, 0)));
    }
    index.remove_world(b.id());
    assert!(!index.worlds.contains_key(&b.id().diagnostic_id()));
}

#[test]
fn static_worlds_allocate_index_storage_only_when_effects_are_admitted() {
    let mut index = EffectIndex::new();
    let world = World::new();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            index.register_world(world.id(), EffectIndex::prepare_world(0).unwrap());
        }),
        0
    );
    assert!(index.worlds.is_empty());
    index
        .reserve_unbound(core::iter::once(world.id()), 1)
        .unwrap();
    assert_eq!(
        crate::test_support::tracked_allocations(|| index.bind_world(world.id(), id(0, 1))),
        0
    );
    assert!(index.remove(world.id(), None, id(0, 1)));
    index.remove_world(world.id());
    assert!(index.worlds.is_empty());
}
