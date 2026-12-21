use super::*;

#[test]
fn acknowledgement_preserves_queue_order_and_full_entity_identity() {
    let mut lifetimes = ComponentLifetimes::default();
    let first = Entity {
        id: 0,
        generation: 0,
    };
    let old = Entity {
        id: 1,
        generation: 0,
    };
    let replacement = Entity {
        id: 1,
        generation: 1,
    };
    for entity in [first, old, replacement] {
        lifetimes.enqueue(entity);
        lifetimes.acknowledge(entity);
    }
    lifetimes.enqueue(first);
    lifetimes.despawn(old);
    assert_eq!(lifetimes.next_pending(), Some((first, false)));
    assert_eq!(lifetimes.next_pending(), Some((old, false)));
    assert_eq!(lifetimes.next_pending(), Some((replacement, true)));
    assert_eq!(lifetimes.next_pending(), None);
}

#[test]
fn ordered_lifetimes_preserve_identity_through_replacement_and_retirement() {
    let mut lifetimes = ComponentLifetimes::default();
    let kinds = [TypeId::of::<u32>(), TypeId::of::<u64>()];
    for kind in kinds {
        assert!(lifetimes.watch(kind));
    }
    for id in (0..128).rev() {
        for kind in kinds {
            lifetimes.replace(Entity { id, generation: 0 }, kind);
        }
    }
    let original = lifetimes.instances.clone();
    while lifetimes.next_pending().is_some() {}
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for instance in &original {
                assert_eq!(
                    lifetimes.generation(
                        instance.entity,
                        lifetimes.kinds[instance.kind_index as usize],
                    ),
                    Some(instance.generation)
                );
            }
            let old = Entity {
                id: 63,
                generation: 0,
            };
            let generation = lifetimes.generation(old, kinds[0]).unwrap();
            lifetimes.replace(old, kinds[0]);
            assert_ne!(lifetimes.generation(old, kinds[0]), Some(generation));
            lifetimes.remove(old, kinds[0]);
            assert_eq!(lifetimes.generation(old, kinds[0]), None);
            assert!(lifetimes.generation(old, kinds[1]).is_some());
            lifetimes.despawn(old);
            let new = Entity {
                generation: 1,
                ..old
            };
            lifetimes.replace(new, kinds[0]);
            assert!(lifetimes.generation(new, kinds[0]).is_some());
            assert_eq!(lifetimes.generation(old, kinds[0]), None);
            assert_eq!(lifetimes.generation(old, kinds[1]), None);
        }),
        0
    );
    assert!(
        lifetimes
            .instances
            .windows(2)
            .all(|pair| pair[0].key() < pair[1].key())
    );
    assert_eq!(lifetimes.instances.len(), 255);
}
