extern crate std;

use super::*;
use crate::ecs::{Entity, World};
pub(in crate::core::reactive) use crate::test_support::tracked_allocations;

fn entity(index: u32) -> Entity {
    let mut world = World::new();
    let mut entity = world.spawn_empty();
    for _ in 0..index {
        entity = world.spawn_empty();
    }
    entity
}

#[test]
fn retirement_resolves_only_automatic_consumers_for_the_exact_entity() {
    let mut graph = ReactiveGraph::new();
    graph.reserve(GraphCapacity::new(0, 0, 0, 4, 1)).unwrap();
    let mut world = World::new();
    let partition = graph.add_owner(world.id()).unwrap();
    let retired = world.spawn_empty();
    let older = graph
        .register_consumer(partition, Subscriber::Widget(retired))
        .unwrap();
    world.despawn(retired);
    let entity = world.spawn_empty();
    graph
        .register_explicit_consumer(partition, Subscriber::Widget(entity))
        .unwrap();
    let visual = graph
        .register_consumer(partition, Subscriber::VisualWidget(entity))
        .unwrap();
    let widget = graph
        .register_consumer(partition, Subscriber::Widget(entity))
        .unwrap();
    assert_eq!(
        graph.find_widget_consumers(partition, entity),
        [Some(widget), Some(visual)]
    );
    assert_eq!(
        graph.find_widget_consumers(partition, retired),
        [Some(older), None]
    );
}

#[test]
fn overlapping_publications_fit_a_full_pending_queue_after_slot_reuse() {
    let mut graph = ReactiveGraph::new();
    graph.reserve(GraphCapacity::new(2, 2, 0, 0, 0)).unwrap();
    let first = graph.register_shared_source().unwrap();
    let second = graph.register_shared_source().unwrap();
    let target = Subscriber::Effect(super::super::EffectId(SlotId {
        slot: 0,
        generation: 1,
    }));
    let a = graph
        .register_consumer(PartitionKey::Shared, target)
        .unwrap();
    let b = graph
        .register_consumer(PartitionKey::Shared, target)
        .unwrap();
    graph.subscribe(first, a).unwrap();
    graph.subscribe(second, a).unwrap();
    graph.subscribe(second, b).unwrap();
    assert_eq!(
        tracked_allocations(|| {
            graph.publish(first).unwrap();
            graph.publish(second).unwrap();
            assert_eq!(graph.shared.pending.len(), 2);
            graph.remove_consumer(a).unwrap();
            let replacement = graph
                .register_consumer(PartitionKey::Shared, target)
                .unwrap();
            assert_eq!(replacement.slot.slot, a.slot.slot);
            assert_ne!(replacement, a);
            graph.subscribe(first, replacement).unwrap();
            graph.publish(first).unwrap();
            graph.publish(second).unwrap();
            assert_eq!(
                graph.take_pending(PartitionKey::Shared).unwrap(),
                Some((b, target))
            );
            assert_eq!(
                graph.take_pending(PartitionKey::Shared).unwrap(),
                Some((replacement, target))
            );
            assert_eq!(graph.take_pending(PartitionKey::Shared).unwrap(), None);
        }),
        0
    );
}

#[test]
fn empty_column_proof_preserves_other_columns_and_pending_work() {
    let mut graph = BitGraph::try_new(128, 65).unwrap();
    let sources: Vec<_> = (0..128)
        .map(|_| graph.add_source(PartitionKey::Shared).unwrap())
        .collect();
    let target = Subscriber::Effect(super::super::EffectId(SlotId {
        slot: 0,
        generation: 1,
    }));
    let consumers: Vec<_> = (0..65)
        .map(|_| {
            graph
                .add_consumer(PartitionKey::Shared, target, true)
                .unwrap()
        })
        .collect();
    assert!(
        graph
            .consumers
            .iter()
            .all(|node| node.dependency_count == 0)
    );
    let first = consumers[0];
    let last = consumers[64];
    assert_eq!(
        tracked_allocations(|| {
            graph.subscribe(sources[127], first).unwrap();
            graph.subscribe(sources[0], last).unwrap();
            graph.subscribe(sources[0], last).unwrap();
            graph.publish_checked(sources[0], PendingKind::Any);
            graph.clear_consumer(last).unwrap();
            assert!(graph.consumers[64].dependency_count == 0);
            assert!(graph.consumers[64].pending);
            graph.clear_consumer(last).unwrap();
            assert_eq!(graph.row(0), &[0, 0]);
            assert_eq!(graph.row(127), &[1, 0]);
            assert_eq!(
                graph.take_pending_kind(PendingKind::Any),
                Some((last, target))
            );
            graph.remove_consumer(last).unwrap();
            let replacement = graph
                .add_consumer(PartitionKey::Shared, target, true)
                .unwrap();
            assert_eq!(replacement.slot, last.slot);
            assert_ne!(replacement.generation, last.generation);
            graph.subscribe(sources[1], replacement).unwrap();
            assert_eq!(graph.clear_consumer(last), Err(GraphError::StaleConsumer));
            assert!(graph.consumers[64].dependency_count != 0);
            assert_eq!(graph.row(1), &[0, 1]);
        }),
        0
    );
}

#[test]
fn conservative_column_proof_survives_source_reuse_and_matrix_growth() {
    let mut graph = BitGraph::try_new(2, 1).unwrap();
    let source = graph.add_source(PartitionKey::Shared).unwrap();
    let target = Subscriber::Effect(super::super::EffectId(SlotId {
        slot: 0,
        generation: 1,
    }));
    let consumer = graph
        .add_consumer(PartitionKey::Shared, target, true)
        .unwrap();
    graph.subscribe(source, consumer).unwrap();
    graph.remove_source(source).unwrap();
    assert!(graph.consumers[0].dependency_count != 0);
    let source = graph.add_source(PartitionKey::Shared).unwrap();
    assert_eq!(graph.row(source.slot as usize), &[0]);
    graph.clear_consumer(consumer).unwrap();
    assert!(graph.consumers[0].dependency_count == 0);
    graph.subscribe(source, consumer).unwrap();
    let growth = graph.prepare_growth(3, 65).unwrap();
    graph.apply_growth(growth);
    assert!(graph.consumers[0].dependency_count != 0);
    assert_eq!(graph.row(source.slot as usize), &[1, 0]);
    graph.clear_consumer(consumer).unwrap();
    assert_eq!(graph.row(source.slot as usize), &[0, 0]);
    assert!(graph.consumers[0].dependency_count == 0);
    graph.subscribe(source, consumer).unwrap();
    graph.renew_source(source).unwrap();
    assert!(graph.consumers[0].dependency_count != 0);
    graph.clear_consumer(consumer).unwrap();
    assert!(graph.consumers[0].dependency_count == 0);
}

#[test]
fn inline_dependencies_and_overflow_clear_the_same_forward_edges() {
    let target = Subscriber::Effect(super::super::EffectId(SlotId {
        slot: 0,
        generation: 1,
    }));
    for degree in 0..=12 {
        let mut graph = BitGraph::try_new(130, 65).unwrap();
        let sources: Vec<_> = (0..130)
            .map(|_| graph.add_source(PartitionKey::Shared).unwrap())
            .collect();
        let consumers: Vec<_> = (0..65)
            .map(|_| {
                graph
                    .add_consumer(PartitionKey::Shared, target, true)
                    .unwrap()
            })
            .collect();
        let survivor = consumers[0];
        let consumer = consumers[64];
        for source in &sources {
            graph.subscribe(*source, survivor).unwrap();
        }
        assert_eq!(
            tracked_allocations(|| {
                for source in &sources[..degree] {
                    for _ in 0..4 {
                        graph.subscribe(*source, consumer).unwrap();
                    }
                }
                assert_eq!(graph.consumers[64].dependency_count as usize, degree.min(3));
                graph.clear_consumer(consumer).unwrap();
                graph.clear_consumer(consumer).unwrap();
                for source in 0..sources.len() {
                    assert_eq!(graph.row(source), &[1, 0]);
                }
            }),
            0
        );
    }
}

#[test]
fn inline_dependencies_reclaim_retired_source_entries_before_overflow() {
    let mut graph = BitGraph::try_new(4, 1).unwrap();
    let target = Subscriber::Effect(super::super::EffectId(SlotId {
        slot: 0,
        generation: 1,
    }));
    let consumer = graph
        .add_consumer(PartitionKey::Shared, target, true)
        .unwrap();
    let first = graph.add_source(PartitionKey::Shared).unwrap();
    let second = graph.add_source(PartitionKey::Shared).unwrap();
    let third = graph.add_source(PartitionKey::Shared).unwrap();
    graph.subscribe(first, consumer).unwrap();
    graph.subscribe(second, consumer).unwrap();
    graph.remove_source(first).unwrap();
    graph.subscribe(third, consumer).unwrap();
    assert_eq!(graph.consumers[0].dependency_count, 2);
    assert_eq!(
        graph.consumers[0].dependency_slots,
        [second.slot, third.slot]
    );
    let replacement = graph.add_source(PartitionKey::Shared).unwrap();
    assert_eq!(replacement.slot, first.slot);
    assert_ne!(replacement.generation, first.generation);
    assert_eq!(graph.row(replacement.slot as usize), &[0]);
    let renewed = graph.renew_source(second).unwrap();
    graph.subscribe(replacement, consumer).unwrap();
    assert_eq!(graph.consumers[0].dependency_count, 2);
    graph.clear_consumer(consumer).unwrap();
    for source in [replacement, renewed, third] {
        assert_eq!(graph.row(source.slot as usize), &[0]);
    }
}

#[test]
fn logical_growth_reuses_rows_and_never_admits_physical_spare_slots() {
    let mut graph = BitGraph::try_new(4, 4).unwrap();
    let target = Subscriber::Effect(super::super::EffectId(SlotId {
        slot: 0,
        generation: 1,
    }));
    let source = graph.add_source(PartitionKey::Shared).unwrap();
    let consumers: Vec<_> = (0..4)
        .map(|_| {
            graph
                .add_consumer(PartitionKey::Shared, target, true)
                .unwrap()
        })
        .collect();
    graph.subscribe(source, consumers[0]).unwrap();
    graph.publish_checked(source, PendingKind::Any);
    let rows = graph.rows.as_ptr();
    let sources = graph.sources.as_ptr();
    let growth = graph.prepare_growth(4, 5).unwrap();
    graph.apply_growth(growth);
    assert_eq!(graph.rows.as_ptr(), rows);
    assert_eq!(graph.sources.as_ptr(), sources);
    assert_eq!(graph.consumers.capacity(), 6);
    graph
        .add_consumer(PartitionKey::Shared, target, true)
        .unwrap();
    assert!(matches!(
        graph.add_consumer(PartitionKey::Shared, target, true),
        Err(GraphError::Full { limit: 5, .. })
    ));
    assert_eq!(
        tracked_allocations(|| {
            let growth = graph.prepare_growth(4, 6).unwrap();
            graph.apply_growth(growth);
            graph
                .add_consumer(PartitionKey::Shared, target, true)
                .unwrap();
        }),
        0
    );
    assert_eq!(graph.rows.as_ptr(), rows);
    assert_eq!(
        graph.take_pending_kind(PendingKind::Any),
        Some((consumers[0], target))
    );
    assert_eq!(graph.consumers[0].dependency_count, 1);
}

#[test]
fn all_owner_logical_growth_reuses_already_prepared_storage() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 2, 4, 2)).unwrap();
    let a = World::new();
    let b = World::new();
    graph.add_owner(a.id()).unwrap();
    graph.add_owner(b.id()).unwrap();
    graph.reserve(GraphCapacity::new(0, 0, 2, 5, 2)).unwrap();
    let bytes = graph.reserved_bytes();
    let rows = [
        graph.owners[0].graph.rows.as_ptr(),
        graph.owners[1].graph.rows.as_ptr(),
    ];
    assert_eq!(
        tracked_allocations(|| graph.reserve(GraphCapacity::new(0, 0, 2, 6, 2)).unwrap()),
        0
    );
    assert_eq!(graph.reserved_bytes(), bytes);
    for (owner, rows) in graph.owners.iter().zip(rows) {
        assert_eq!(owner.graph.rows.as_ptr(), rows);
        assert_eq!(owner.graph.consumer_limit, 6);
    }
}

#[test]
fn allocation_failure_at_each_growth_stage_preserves_all_partitions_and_pending_work() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 1, 2, 2, 2)).unwrap();
    let a = World::new();
    let b = World::new();
    let a_key = graph.add_owner(a.id()).unwrap();
    let b_key = graph.add_owner(b.id()).unwrap();
    let source = graph.register_shared_source().unwrap();
    let first = graph
        .register_consumer(a_key, Subscriber::Widget(entity(0)))
        .unwrap();
    let second = graph
        .register_consumer(b_key, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(source, first).unwrap();
    graph.subscribe(source, second).unwrap();
    graph.publish(source).unwrap();
    let capacity = graph.capacity();
    let bytes = graph.reserved_bytes();
    for allowed in 0..32 {
        let result = crate::test_support::failing_allocations_after(allowed, || {
            graph.reserve(GraphCapacity::new(3, 3, 4, 65, 3))
        });
        match result {
            Ok(()) => {
                assert!(allowed >= 8);
                assert_eq!(graph.capacity(), GraphCapacity::new(3, 3, 4, 65, 3));
                assert_eq!(graph.take_pending(a_key).unwrap().unwrap().0, first);
                assert_eq!(graph.take_pending(b_key).unwrap().unwrap().0, second);
                return;
            }
            Err(error) => assert_eq!(error, GraphError::Allocation),
        }
        assert_eq!(graph.capacity(), capacity);
        assert_eq!(graph.reserved_bytes(), bytes);
        assert_eq!(graph.take_pending(a_key).unwrap().unwrap().0, first);
        assert_eq!(graph.take_pending(b_key).unwrap().unwrap().0, second);
        graph.publish(source).unwrap();
    }
    panic!("growth never reached its commit point");
}

#[test]
fn reclamation_stamps_are_owner_local_and_preserve_new_registrations() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 1, 2, 2, 2)).unwrap();
    let a = World::new();
    let b = World::new();
    let ka = graph.add_owner(a.id()).unwrap();
    graph.add_owner(b.id()).unwrap();
    let sa = graph.pending_reclamation(a.id(), 0).unwrap();
    let sb = graph.pending_reclamation(b.id(), 0).unwrap();
    graph.acknowledge_reclamation(b.id(), sb);
    graph
        .register_consumer(ka, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.acknowledge_reclamation(a.id(), sa);
    assert!(graph.pending_reclamation(a.id(), 0).is_some());
    assert!(graph.pending_reclamation(b.id(), 0).is_none());
    let sa = graph.pending_reclamation(a.id(), 0).unwrap();
    graph.acknowledge_reclamation(a.id(), sa);
    assert!(graph.pending_reclamation(a.id(), 0).is_none());
    assert!(graph.pending_reclamation(a.id(), 1).is_some());
    graph.remove_owner(a.id());
    graph.add_owner(a.id()).unwrap();
    assert!(graph.pending_reclamation(a.id(), 0).is_some());
}

#[test]
fn shared_source_fans_out_to_distinct_owner_queues() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 1, 2, 2, 2)).unwrap();
    let mut a = World::new();
    let mut b = World::new();
    let a_widget = a.spawn_empty();
    let b_widget = b.spawn_empty();
    assert_eq!(a_widget, b_widget);
    let a_key = graph.add_owner(a.id()).unwrap();
    let b_key = graph.add_owner(b.id()).unwrap();
    let shared = graph.register_shared_source().unwrap();
    let ca = graph
        .register_consumer(a_key, Subscriber::Widget(a_widget))
        .unwrap();
    let cb = graph
        .register_consumer(b_key, Subscriber::Widget(b_widget))
        .unwrap();
    graph.subscribe(shared, ca).unwrap();
    graph.subscribe(shared, cb).unwrap();
    graph.publish(shared).unwrap();
    assert_eq!(
        graph.take_pending(a_key).unwrap(),
        Some((ca, Subscriber::Widget(a_widget)))
    );
    assert_eq!(graph.take_pending(a_key).unwrap(), None);
    assert_eq!(
        graph.take_pending(b_key).unwrap(),
        Some((cb, Subscriber::Widget(b_widget)))
    );
}

#[test]
fn first_registered_branch_switch_reuses_dependency_storage() {
    let mut graph = ReactiveGraph::new();
    let world = World::new();
    graph.reserve_for_owner().unwrap();
    let owner = graph.add_owner(world.id()).unwrap();
    graph.reserve_for_owner_source(world.id()).unwrap();
    let first = graph.register_owner_source(world.id()).unwrap();
    graph.reserve_for_owner_source(world.id()).unwrap();
    let second = graph.register_owner_source(world.id()).unwrap();
    graph.reserve_for_consumer(owner).unwrap();
    let consumer = graph
        .register_consumer(
            owner,
            Subscriber::Effect(super::super::EffectId(SlotId {
                slot: 0,
                generation: 1,
            })),
        )
        .unwrap();
    graph.subscribe(first, consumer).unwrap();
    let reserved = graph.reserved_bytes();
    let allocations = tracked_allocations(|| {
        graph.clear_consumer(consumer).unwrap();
        graph.subscribe(second, consumer).unwrap();
        graph.publish(first).unwrap();
        assert_eq!(graph.take_pending(owner).unwrap(), None);
        graph.publish(second).unwrap();
        assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumer);
    });
    assert_eq!(allocations, 0);
    assert_eq!(graph.reserved_bytes(), reserved);
}

#[test]
fn zero_capacity_const_graph_grows_only_at_explicit_structural_points() {
    let mut graph = ReactiveGraph::new();
    assert_eq!(graph.capacity(), GraphCapacity::new(0, 0, 0, 0, 0));
    assert_eq!(
        graph.register_shared_source(),
        Err(GraphError::Full {
            partition: PartitionKey::Shared,
            kind: CapacityKind::Sources,
            limit: 0,
        })
    );
    graph.reserve_for_shared_source().unwrap();
    let shared = graph.register_shared_source().unwrap();
    graph.reserve_for_owner().unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    graph.reserve_for_consumer(owner).unwrap();
    let widget = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(shared, widget).unwrap();
    graph.publish(shared).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, widget);
    assert_eq!(graph.capacity(), GraphCapacity::new(1, 0, 1, 1, 1));
}

#[test]
fn owner_consumer_headroom_survives_registration_without_hot_growth() {
    let mut graph = ReactiveGraph::new();
    let first = World::new();
    let second = World::new();
    graph.reserve_for_owner().unwrap();
    let first_partition = graph.add_owner(first.id()).unwrap();
    graph.reserve_for_owner().unwrap();
    let second_partition = graph.add_owner(second.id()).unwrap();
    graph.reserve_owner_consumer_headroom(2).unwrap();
    let first_target = Subscriber::Widget(entity(1));
    let first_consumer = graph
        .register_consumer(first_partition, first_target)
        .unwrap();
    assert_eq!(
        graph.find_consumer(first_partition, first_target),
        Some(first_consumer)
    );

    graph.reserve_owner_consumer_headroom(2).unwrap();
    let visual_target = Subscriber::VisualWidget(entity(2));
    let second_target = Subscriber::Widget(entity(3));
    let allocations = tracked_allocations(|| {
        graph
            .register_consumer(first_partition, visual_target)
            .unwrap();
        graph
            .register_consumer(second_partition, second_target)
            .unwrap();
    });
    assert_eq!(allocations, 0);
    assert_eq!(
        graph.count_consumers_matching(|target| matches!(target, Subscriber::Widget(_))),
        2
    );
}

#[test]
fn owner_specific_consumer_reserve_does_not_grow_for_another_full_owner() {
    let mut graph = ReactiveGraph::new();
    let first = World::new();
    let second = World::new();
    graph.reserve_for_owner().unwrap();
    let first_partition = graph.add_owner(first.id()).unwrap();
    graph.reserve_for_owner().unwrap();
    let second_partition = graph.add_owner(second.id()).unwrap();

    graph
        .reserve_owner_consumer_for(first_partition, 0)
        .unwrap();
    graph
        .register_explicit_consumer(first_partition, Subscriber::Widget(entity(1)))
        .unwrap();
    graph
        .reserve_owner_consumer_for(second_partition, 0)
        .unwrap();
    let second_consumer = graph
        .register_explicit_consumer(second_partition, Subscriber::Widget(entity(2)))
        .unwrap();
    graph
        .reserve_owner_consumer_for(first_partition, 0)
        .unwrap();
    graph
        .register_explicit_consumer(first_partition, Subscriber::Widget(entity(3)))
        .unwrap();

    graph.remove_consumer(second_consumer).unwrap();
    let reserved = graph.reserved_bytes();
    let replacement_target = Subscriber::Widget(entity(4));
    let reserve_allocations = tracked_allocations(|| {
        graph
            .reserve_owner_consumer_for(second_partition, 0)
            .unwrap();
    });
    let register_allocations = tracked_allocations(|| {
        graph
            .register_explicit_consumer(second_partition, replacement_target)
            .unwrap();
    });

    assert_eq!(reserve_allocations, 0);
    assert_eq!(register_allocations, 0);
    assert_eq!(graph.reserved_bytes(), reserved);
}

#[test]
fn growing_matrix_stride_preserves_edges_pending_flags_and_keys() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 0, 2, 64, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let shared = graph.register_shared_source().unwrap();
    let local = graph.register_owner_source(world.id()).unwrap();
    let mut consumers = Vec::new();
    for index in 0..64 {
        consumers.push(
            graph
                .register_consumer(owner, Subscriber::Widget(entity(index)))
                .unwrap(),
        );
    }
    graph.subscribe(shared, consumers[0]).unwrap();
    graph.subscribe(shared, consumers[63]).unwrap();
    graph.subscribe(local, consumers[1]).unwrap();
    graph.publish(shared).unwrap();
    graph.reserve(GraphCapacity::new(2, 0, 3, 65, 1)).unwrap();
    let last = graph
        .register_consumer(owner, Subscriber::Widget(entity(64)))
        .unwrap();
    graph.subscribe(shared, last).unwrap();
    graph.publish(shared).unwrap();
    graph.publish(local).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumers[0]);
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumers[63]);
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, last);
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumers[1]);
    assert_eq!(graph.take_pending(owner).unwrap(), None);
    assert_eq!(graph.capacity(), GraphCapacity::new(2, 0, 3, 65, 1));
}

#[test]
fn shared_source_growth_preserves_full_owner_local_edges() {
    let mut graph = ReactiveGraph::new();
    let world = World::new();
    graph.reserve_for_owner().unwrap();
    let owner = graph.add_owner(world.id()).unwrap();
    graph.reserve_for_owner_source(world.id()).unwrap();
    let local = graph.register_owner_source(world.id()).unwrap();
    graph.reserve_for_consumer(owner).unwrap();
    let consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(local, consumer).unwrap();

    graph.reserve_for_shared_source().unwrap();
    let shared = graph.register_shared_source().unwrap();
    assert_eq!(graph.capacity(), GraphCapacity::new(1, 0, 2, 1, 1));
    graph.publish(local).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumer);
    graph.subscribe(shared, consumer).unwrap();
    graph.publish(shared).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumer);
}

#[test]
fn failed_growth_leaves_edges_keys_queues_and_limits_unchanged() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 0, 1, 1, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let shared = graph.register_shared_source().unwrap();
    let widget = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(shared, widget).unwrap();
    graph.publish(shared).unwrap();
    let before_capacity = graph.capacity();
    let before_bytes = graph.reserved_bytes();
    assert!(matches!(
        graph.reserve(GraphCapacity::new(2, 0, 1, usize::MAX, 1)),
        Err(GraphError::CapacityOverflow | GraphError::Allocation)
    ));
    assert_eq!(graph.capacity(), before_capacity);
    assert_eq!(graph.reserved_bytes(), before_bytes);
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, widget);
    graph.publish(shared).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, widget);
}

#[test]
fn stale_consumer_cannot_clear_reused_edges_or_pending_work() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 1, 1, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let source = graph.register_owner_source(world.id()).unwrap();
    let old = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(source, old).unwrap();
    graph.publish(source).unwrap();
    graph.remove_consumer(old).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap(), None);
    let current = graph
        .register_consumer(owner, Subscriber::Widget(entity(1)))
        .unwrap();
    assert_ne!(old, current);
    graph.subscribe(source, current).unwrap();
    assert_eq!(graph.clear_consumer(old), Err(GraphError::StaleConsumer));
    graph.publish(source).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, current);
}

#[test]
fn shared_registration_checks_every_owner_before_mutating_any_partition() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(2, 0, 1, 0, 2)).unwrap();
    let a = World::new();
    let b = World::new();
    let a_key = graph.add_owner(a.id()).unwrap();
    let b_key = graph.add_owner(b.id()).unwrap();
    let b_source = graph.register_owner_source(b.id()).unwrap();
    let reserved = graph.reserved_bytes();
    assert_eq!(
        graph.register_shared_source(),
        Err(GraphError::Full {
            partition: b_key,
            kind: CapacityKind::Sources,
            limit: 1,
        })
    );
    assert_eq!(graph.shared.sources.len(), 0);
    assert_eq!(graph.owners[0].graph.sources.len(), 0);
    assert_eq!(graph.reserved_bytes(), reserved);
    graph.remove_source(b_source).unwrap();
    let shared = graph.register_shared_source().unwrap();
    assert_eq!(graph.owners[0].key, a_key);
    assert_eq!(graph.owners[1].key, b_key);
    assert_eq!(shared.partition, PartitionKey::Shared);
}

#[test]
fn shared_source_reuse_rejects_old_identity_and_refreshes_proxies() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 0, 1, 1, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let old = graph.register_shared_source().unwrap();
    let consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(old, consumer).unwrap();
    graph.remove_source(old).unwrap();
    let current = graph.register_shared_source().unwrap();
    assert_ne!(old, current);
    assert_eq!(graph.publish(old), Err(GraphError::StaleSource));
    graph.publish(current).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap(), None);
    graph.subscribe(current, consumer).unwrap();
    graph.publish(current).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumer);
}

#[test]
fn owner_source_renewal_disconnects_edges_without_donating_capacity() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 1, 1, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let source = graph.register_owner_source(world.id()).unwrap();
    let consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(source, consumer).unwrap();
    let mut renewed = None;
    assert_eq!(
        tracked_allocations(|| renewed = Some(graph.renew_owner_source(source).unwrap())),
        0
    );
    let renewed = renewed.unwrap();
    assert_eq!(source.slot.slot, renewed.slot.slot);
    assert_ne!(source.slot.generation, renewed.slot.generation);
    assert_eq!(graph.publish(source), Err(GraphError::StaleSource));
    graph.publish(renewed).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap(), None);
    assert!(matches!(
        graph.register_owner_source(world.id()),
        Err(GraphError::Full {
            kind: CapacityKind::Sources,
            ..
        })
    ));
    graph.remove_source(renewed).unwrap();
    assert!(graph.register_owner_source(world.id()).is_ok());
}

#[test]
fn exhausted_owner_source_is_disconnected_and_never_wraps() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 1, 1, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let mut source = graph.register_owner_source(world.id()).unwrap();
    graph.owner_by_key_mut(owner).unwrap().graph.sources[source.slot.slot as usize].generation =
        u32::MAX;
    source.slot.generation = u32::MAX;
    let consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(source, consumer).unwrap();
    assert_eq!(
        graph.renew_owner_source(source),
        Err(GraphError::IdentityExhausted)
    );
    assert_eq!(graph.publish(source), Err(GraphError::StaleSource));
    assert_eq!(graph.take_pending(owner).unwrap(), None);
    assert!(matches!(
        graph.register_owner_source(world.id()),
        Err(GraphError::Full {
            kind: CapacityKind::Sources,
            ..
        })
    ));
}

#[test]
fn removed_owner_invalidates_old_partition_keys() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 1, 1, 1)).unwrap();
    let world = World::new();
    let first = graph.add_owner(world.id()).unwrap();
    let source = graph.register_owner_source(world.id()).unwrap();
    let consumer = graph
        .register_consumer(first, Subscriber::Widget(entity(0)))
        .unwrap();
    assert!(graph.remove_owner(world.id()));
    let second = graph.add_owner(world.id()).unwrap();
    assert_ne!(first, second);
    assert_eq!(graph.publish(source), Err(GraphError::StaleSource));
    assert_eq!(
        graph.clear_consumer(consumer),
        Err(GraphError::StaleConsumer)
    );
    assert_eq!(graph.take_pending(first), Err(GraphError::StaleConsumer));
}

#[test]
fn ownerless_consumers_cannot_subscribe_to_local_sources() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 1, 1, 1, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let local = graph.register_owner_source(world.id()).unwrap();
    let computed = graph
        .register_consumer(
            PartitionKey::Shared,
            Subscriber::Computed(super::super::ComputedId(SlotId {
                slot: 0,
                generation: 1,
            })),
        )
        .unwrap();
    assert_eq!(
        graph.subscribe(local, computed),
        Err(GraphError::CrossOwner {
            source: owner,
            consumer: PartitionKey::Shared,
        })
    );
    assert_eq!(
        graph.register_consumer(PartitionKey::Shared, Subscriber::Widget(entity(0))),
        Err(GraphError::UnownedWidget)
    );
}

#[test]
fn shared_source_registered_before_owner_gains_a_live_proxy() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 0, 1, 1, 1)).unwrap();
    let shared = graph.register_shared_source().unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(shared, consumer).unwrap();
    graph.publish(shared).unwrap();
    assert_eq!(graph.take_pending(owner).unwrap().unwrap().0, consumer);
}

#[test]
fn subscriber_walk_visits_shared_and_owner_edges_without_scratch_storage() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 1, 1, 1, 2)).unwrap();
    let a = World::new();
    let b = World::new();
    let a_key = graph.add_owner(a.id()).unwrap();
    let b_key = graph.add_owner(b.id()).unwrap();
    let shared = graph.register_shared_source().unwrap();
    let computed = graph
        .register_consumer(
            PartitionKey::Shared,
            Subscriber::Computed(super::super::ComputedId(SlotId {
                slot: 1,
                generation: 1,
            })),
        )
        .unwrap();
    let a_consumer = graph
        .register_consumer(a_key, Subscriber::Widget(entity(0)))
        .unwrap();
    let b_consumer = graph
        .register_consumer(b_key, Subscriber::VisualWidget(entity(0)))
        .unwrap();
    for consumer in [computed, a_consumer, b_consumer] {
        graph.subscribe(shared, consumer).unwrap();
    }
    let mut seen = [None; 3];
    let mut used = 0;
    graph
        .for_each_subscriber(shared, |key, target| {
            seen[used] = Some((key, target));
            used += 1;
        })
        .unwrap();
    assert_eq!(used, 3);
    assert_eq!(seen[0].unwrap().0, computed);
    assert_eq!(seen[1].unwrap().0, a_consumer);
    assert_eq!(seen[2].unwrap().0, b_consumer);
    graph.remove_source(shared).unwrap();
    let mut visited = false;
    assert_eq!(
        graph.for_each_subscriber(shared, |_, _| visited = true),
        Err(GraphError::StaleSource)
    );
    assert!(!visited);
}

#[test]
fn computed_work_can_be_taken_before_other_pending_work() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(1, 1, 1, 2, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let shared = graph.register_shared_source().unwrap();
    let local_computed = graph
        .register_consumer(
            owner,
            Subscriber::Computed(super::super::ComputedId(SlotId {
                slot: 0,
                generation: 1,
            })),
        )
        .unwrap();
    let widget = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    graph.subscribe(shared, widget).unwrap();
    graph.subscribe(shared, local_computed).unwrap();
    graph.publish(shared).unwrap();
    assert_eq!(graph.take_pending_computed().unwrap().0, local_computed);
    assert_eq!(graph.take_pending_computed(), None);
    assert_eq!(
        graph
            .take_pending_kind(owner, PendingKind::NonComputed)
            .unwrap()
            .unwrap()
            .0,
        widget
    );
    assert_eq!(graph.take_pending(owner).unwrap(), None);
}

#[test]
fn exhausted_source_and_consumer_slots_retire_without_reusing_old_keys() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 2, 2, 1)).unwrap();
    let world = World::new();
    let owner = graph.add_owner(world.id()).unwrap();
    let source = graph.register_owner_source(world.id()).unwrap();
    let consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(0)))
        .unwrap();
    let partition = &mut graph.owners[0].graph;
    partition.sources[source.slot.slot as usize].generation = u32::MAX;
    partition.consumers[consumer.slot.slot as usize].generation = u32::MAX;
    let last_source = SourceKey {
        partition: owner,
        slot: SlotId {
            slot: source.slot.slot,
            generation: u32::MAX,
        },
    };
    let last_consumer = ConsumerKey {
        partition: owner,
        slot: SlotId {
            slot: consumer.slot.slot,
            generation: u32::MAX,
        },
    };
    graph.remove_source(last_source).unwrap();
    graph.remove_consumer(last_consumer).unwrap();
    let current_source = graph.register_owner_source(world.id()).unwrap();
    let current_consumer = graph
        .register_consumer(owner, Subscriber::Widget(entity(1)))
        .unwrap();
    assert_ne!(current_source.slot.slot, last_source.slot.slot);
    assert_ne!(current_consumer.slot.slot, last_consumer.slot.slot);
    assert_eq!(graph.publish(last_source), Err(GraphError::StaleSource));
    assert_eq!(
        graph.clear_consumer(last_consumer),
        Err(GraphError::StaleConsumer)
    );
    graph.subscribe(current_source, current_consumer).unwrap();
    assert_eq!(
        graph.register_owner_source(world.id()),
        Err(GraphError::Full {
            partition: owner,
            kind: CapacityKind::Sources,
            limit: 2,
        })
    );
}

#[test]
fn local_sources_reject_consumers_from_another_owner() {
    let mut graph = ReactiveGraph::try_new(GraphCapacity::new(0, 0, 1, 1, 2)).unwrap();
    let a = World::new();
    let b = World::new();
    let a_key = graph.add_owner(a.id()).unwrap();
    let b_key = graph.add_owner(b.id()).unwrap();
    let source = graph.register_owner_source(a.id()).unwrap();
    let consumer = graph
        .register_consumer(b_key, Subscriber::Widget(entity(0)))
        .unwrap();
    assert_eq!(
        graph.subscribe(source, consumer),
        Err(GraphError::CrossOwner {
            source: a_key,
            consumer: b_key,
        })
    );
}
