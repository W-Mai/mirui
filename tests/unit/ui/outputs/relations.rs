use super::*;

#[test]
fn source_content_excludes_own_motion_but_includes_descendant_motion() {
    let mut world = World::new();
    let source = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(child, crate::ui::Parent(source));
    world.invalidate_transform(source);
    assert!(!source_is_dirty(&world, source));
    world.invalidate_transform(child);
    assert!(source_is_dirty(&world, source));
    VisualDirty::prepare(&mut world, child);
    assert!(!source_is_dirty(&world, source));
    world.invalidate_visual(source);
    assert!(source_is_dirty(&world, source));
    assert!(
        world
            .get::<VisualDirty>(source)
            .unwrap()
            .transforms_subtree()
    );
}

const CURRENT: OutputDependency = OutputDependency {
    descriptor: OutputDescriptor {
        kind: TypeId::of::<u64>,
        install: |_| {},
        set_demand: |_, _, _, _| {},
        invalidate: |_, _| {},
        reset: |_, _| {},
        version: |world, source| world.get::<u64>(source).copied(),
        reconcile: |_| {},
    },
    source: |world, consumer| world.get::<Entity>(consumer).copied(),
    retain_previous: false,
};

const HISTORY: OutputDependency = OutputDependency {
    retain_previous: true,
    ..CURRENT
};

#[test]
fn producer_maintenance_survives_intervals_without_consumers() {
    const OUTPUT: OutputDependency = OutputDependency {
        descriptor: OutputDescriptor {
            reconcile: |world| {
                let calls = world.resource::<Cell<usize>>().unwrap();
                calls.set(calls.get() + 1);
            },
            ..CURRENT.descriptor
        },
        ..CURRENT
    };
    let mut world = World::new();
    world.insert_resource(Cell::new(0_usize));
    let mut relations = OutputRelations::default();
    relations.register(&OUTPUT.descriptor);
    relations.reconcile(&mut world);
    relations.propagate_publications(&mut world);
    assert_eq!(world.resource::<Cell<usize>>().unwrap().get(), 1);

    let source = world.spawn_empty();
    let consumer = world.spawn_empty();
    world.insert(source, 42_u64);
    world.insert(consumer, source);
    relations.bind(&world, consumer, 0, 0, &OUTPUT, ViewInvalidation::Visual);
    relations.reconcile(&mut world);
    assert_eq!(relations.bindings[0].version.get(), Some(42));
    assert!(world.has::<VisualDirty>(consumer));
    world.despawn(consumer);
    relations.reconcile(&mut world);
    assert!(relations.demands.is_empty());
    assert_eq!(world.resource::<Cell<usize>>().unwrap().get(), 3);
}

#[test]
fn exhausted_sources_do_not_prepare_an_unused_summary() {
    for chained in [false, true] {
        let mut world = World::new();
        let source = world.spawn_empty();
        let middle = world.spawn_empty();
        let last = world.spawn_empty();
        let mut relations = OutputRelations::default();
        if chained {
            world.insert(last, middle);
            // Visit the downstream source before upstream damage reaches it.
            relations.bind(&world, last, 0, 0, &CURRENT, ViewInvalidation::Layout);
        }
        world.insert(middle, source);
        relations.bind(&world, middle, 0, 0, &CURRENT, ViewInvalidation::Visual);
        relations.reconcile(&mut world);
        for entity in [source, middle, last] {
            world.remove::<Dirty>(entity);
            world.remove::<VisualDirty>(entity);
        }
        let rebuilds = relations.dirty_index.rebuilds;
        world.invalidate_visual(source);
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                relations.propagate_invalidations(&mut world);
            }),
            0
        );
        assert!(world.has::<VisualDirty>(middle));
        assert_eq!(world.has::<Dirty>(last), chained);
        assert_eq!(
            relations.dirty_index.rebuilds - rebuilds,
            1 + usize::from(chained)
        );

        // A later call must still observe changed markers in the same frame.
        for entity in [source, middle, last] {
            world.remove::<Dirty>(entity);
            world.remove::<VisualDirty>(entity);
        }
        relations.propagate_invalidations(&mut world);
        assert!(!world.has::<VisualDirty>(middle));
        assert!(!world.has::<Dirty>(last));
        world.invalidate_visual(source);
        relations.propagate_invalidations(&mut world);
        assert!(world.has::<VisualDirty>(middle));
        assert_eq!(world.has::<Dirty>(last), chained);
    }
}

#[test]
fn repeated_reconciliation_keeps_the_summary_and_batches_new_damage() {
    let mut world = World::new();
    let source = world.spawn_empty();
    let middle = world.spawn_empty();
    let last = world.spawn_empty();
    let mut relations = OutputRelations::default();
    for (consumer, source) in [(last, middle), (middle, source)] {
        world.insert(consumer, source);
        relations.bind(&world, consumer, 0, 0, &CURRENT, ViewInvalidation::Visual);
    }
    relations.reconcile(&mut world);
    // Settle the final consumer's damage before checking stable reuse.
    relations.reconcile(&mut world);
    let count = relations.dirty_index.rebuilds;
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..73 {
                relations.reconcile(&mut world);
            }
        }),
        0
    );
    assert_eq!(relations.dirty_index.rebuilds, count);
    for entity in [source, middle, last] {
        world.remove::<VisualDirty>(entity);
    }
    relations.reconcile(&mut world);
    assert!(!world.has::<VisualDirty>(last));
    world.invalidate_visual(source);
    relations.reconcile(&mut world);
    assert!(world.has::<VisualDirty>(middle));
    assert!(world.has::<VisualDirty>(last));
    assert!(relations.dirty_index.rebuilds > count);
}

#[test]
fn output_changes_preserve_each_consumers_view_invalidation() {
    let mut world = World::default();
    let source = world.spawn_empty();
    let visual = world.spawn_empty();
    let layout = world.spawn_empty();
    world.insert(source, 1_u64);
    let mut relations = OutputRelations::default();
    for (consumer, invalidation) in [
        (visual, ViewInvalidation::Visual),
        (layout, ViewInvalidation::Layout),
    ] {
        world.insert(consumer, source);
        relations.bind(&world, consumer, 0, 0, &CURRENT, invalidation);
    }
    relations.reconcile_demands(&mut world);
    world.remove::<VisualDirty>(source);

    for stage in 0..4 {
        match stage {
            0 => relations.propagate_publications(&mut world),
            1 => {
                world.insert(source, 2_u64);
                world.insert(layout, VisualDirty::New);
                relations.propagate_publications(&mut world);
            }
            2 => {
                world.insert(source, Dirty);
                relations.propagate_invalidations(&mut world);
            }
            _ => relations.clear(&mut world),
        }
        assert!(world.has::<VisualDirty>(visual));
        assert!(!world.has::<Dirty>(visual));
        assert!(world.has::<Dirty>(layout), "stage {stage}");
        for consumer in [visual, layout] {
            relations.acknowledge(&world, &[consumer]);
            world.remove::<Dirty>(consumer);
            world.remove::<VisualDirty>(consumer);
        }
    }
}

#[test]
fn mixed_output_dependency_chains_propagate_without_allocating() {
    let mut world = World::default();
    let source = world.spawn_empty();
    let layout = world.spawn_empty();
    let visual = world.spawn_empty();
    let mut relations = OutputRelations::default();
    world.insert(layout, source);
    world.insert(visual, layout);
    // Bind the downstream reader first to require transitive propagation.
    relations.bind(&world, visual, 0, 0, &CURRENT, ViewInvalidation::Visual);
    relations.bind(&world, layout, 0, 0, &CURRENT, ViewInvalidation::Layout);
    relations.reconcile_demands(&mut world);
    world.remove::<VisualDirty>(source);
    relations.propagate_invalidations(&mut world);
    for consumer in [layout, visual] {
        relations.acknowledge(&world, &[consumer]);
        world.remove::<Dirty>(consumer);
        world.remove::<VisualDirty>(consumer);
    }
    world.insert(source, VisualDirty::New);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.propagate_invalidations(&mut world);
        }),
        0
    );
    assert!(world.has::<Dirty>(layout));
    assert!(world.has::<VisualDirty>(visual));
    assert!(!world.has::<Dirty>(visual));
}

#[test]
fn trimmed_dirty_summary_falls_back_until_demands_are_prepared_again() {
    let mut world = World::new();
    let source = world.spawn_empty();
    let consumer = world.spawn_empty();
    world.insert(consumer, source);
    let mut relations = OutputRelations::default();
    relations.bind(&world, consumer, 0, 0, &CURRENT, ViewInvalidation::Visual);
    relations.reconcile(&mut world);
    world.remove::<VisualDirty>(consumer);
    relations.trim_memory();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.propagate_invalidations(&mut world);
        }),
        0
    );
    assert!(world.has::<VisualDirty>(consumer));
    relations.reconcile_demands(&mut world);
    world.remove::<VisualDirty>(consumer);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.propagate_invalidations(&mut world);
        }),
        0
    );
    assert!(world.has::<VisualDirty>(consumer));
}

#[test]
fn publication_damage_requires_each_consumers_acknowledgement() {
    let mut world = World::default();
    let source = world.spawn_empty();
    let first = world.spawn_empty();
    let second = world.spawn_empty();
    world.insert(source, 7_u64);
    let mut relations = OutputRelations::default();
    for consumer in [first, second] {
        world.insert(consumer, source);
        relations.bind(&world, consumer, 0, 0, &CURRENT, ViewInvalidation::Visual);
    }
    relations.reconcile_demands(&mut world);
    world.remove::<VisualDirty>(source);

    relations.propagate_invalidations(&mut world);
    assert!(
        relations
            .bindings
            .iter()
            .all(|binding| binding.version.get() == Some(7))
    );
    VisualDirty::prepare(&mut world, first);
    VisualDirty::prepare(&mut world, second);

    relations.acknowledge(&world, &[first]);
    VisualDirty::acknowledge(&mut world, first);
    relations.propagate_invalidations(&mut world);
    assert!(!world.has::<VisualDirty>(first));
    assert!(matches!(
        world.get::<VisualDirty>(second),
        Some(VisualDirty::Prepared)
    ));
    assert_eq!(relations.bindings[0].version.get(), Some(7));
    assert_eq!(relations.bindings[1].version.get(), Some(7));

    world.insert(source, 8_u64);
    relations.propagate_invalidations(&mut world);
    assert!(world.has::<VisualDirty>(first));
    assert!(matches!(
        world.get::<VisualDirty>(second),
        Some(VisualDirty::New)
    ));
    assert_eq!(relations.bindings[0].version.get(), Some(8));

    world.insert(source, crate::ui::Hidden);
    relations.acknowledge(&world, &[first]);
    assert_eq!(relations.bindings[0].version.get(), None);
}

#[test]
fn publication_propagation_preserves_producers_and_requires_successful_consumption() {
    const PUBLISHED: OutputDependency = OutputDependency {
        descriptor: OutputDescriptor {
            kind: TypeId::of::<Cell<Option<u64>>>,
            invalidate: |world, source| {
                if let Some(version) = world.get::<Cell<Option<u64>>>(source) {
                    version.set(None);
                }
            },
            version: |world, source| world.get::<Cell<Option<u64>>>(source).and_then(Cell::get),
            ..CURRENT.descriptor
        },
        ..CURRENT
    };
    const RETAINED: OutputDependency = OutputDependency {
        retain_previous: true,
        ..PUBLISHED
    };
    let mut world = World::default();
    let source = world.spawn_empty();
    let first = world.spawn_empty();
    let second = world.spawn_empty();
    let retained = world.spawn_empty();
    world.insert(source, Cell::new(Some(1_u64)));
    world.insert(source, Dirty);
    let mut relations = OutputRelations::default();
    for (consumer, dependency) in [
        (first, &PUBLISHED),
        (second, &PUBLISHED),
        (retained, &RETAINED),
    ] {
        world.insert(consumer, source);
        relations.bind(&world, consumer, 0, 0, dependency, ViewInvalidation::Visual);
    }
    relations.reconcile_demands(&mut world);

    relations.propagate_publications(&mut world);
    assert_eq!(
        world.get::<Cell<Option<u64>>>(source).unwrap().get(),
        Some(1)
    );
    assert!(world.has::<VisualDirty>(first));
    assert!(world.has::<VisualDirty>(second));
    assert!(!world.has::<VisualDirty>(retained));
    assert_eq!(relations.bindings[0].version.get(), Some(1));
    assert_eq!(relations.bindings[1].version.get(), Some(1));
    assert_eq!(relations.bindings[2].version.get(), None);
    for consumer in [first, second] {
        relations.acknowledge(&world, &[consumer]);
        world.remove::<VisualDirty>(consumer);
    }

    world.get::<Cell<Option<u64>>>(source).unwrap().set(Some(2));
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.propagate_publications(&mut world);
        }),
        0
    );
    assert_eq!(
        world.get::<Cell<Option<u64>>>(source).unwrap().get(),
        Some(2)
    );
    assert_eq!(relations.bindings[0].version.get(), Some(2));
    assert_eq!(relations.bindings[1].version.get(), Some(2));
    assert!(world.has::<VisualDirty>(first));
    assert!(world.has::<VisualDirty>(second));
    assert!(!world.has::<VisualDirty>(retained));

    relations.acknowledge(&world, &[first]);
    world.remove::<VisualDirty>(first);
    relations.propagate_publications(&mut world);
    assert!(!world.has::<VisualDirty>(first));
    assert!(world.has::<VisualDirty>(second));
    relations.acknowledge(&world, &[second]);
    world.remove::<VisualDirty>(second);

    world.get::<Cell<Option<u64>>>(source).unwrap().set(None);
    relations.propagate_publications(&mut world);
    for consumer in [first, second] {
        assert!(world.has::<VisualDirty>(consumer));
        relations.acknowledge(&world, &[consumer]);
        world.remove::<VisualDirty>(consumer);
    }
    world.get::<Cell<Option<u64>>>(source).unwrap().set(Some(2));
    relations.propagate_publications(&mut world);
    assert!(world.has::<VisualDirty>(first));
    assert!(world.has::<VisualDirty>(second));
    assert!(!world.has::<VisualDirty>(retained));
}

#[test]
fn current_dependency_visitor_excludes_inactive_hidden_and_history_bindings() {
    let mut world = World::default();
    let source = world.spawn_empty();
    let consumer = world.spawn_empty();
    world.insert(consumer, source);
    let mut relations = OutputRelations::default();
    for (slot, dependency) in [&CURRENT, &CURRENT, &CURRENT, &HISTORY]
        .into_iter()
        .enumerate()
    {
        relations.bind(
            &world,
            consumer,
            0,
            slot,
            dependency,
            ViewInvalidation::Visual,
        );
    }
    relations.reconcile_demands(&mut world);
    relations.propagate_invalidations(&mut world);
    relations.bindings[1].visible = false;
    relations.bindings[2].active = false;
    relations.bindings[3].visible = true;

    let mut count = 0;
    relations.visit_current_dependencies(|actual_consumer, actual_source, descriptor| {
        assert_eq!(actual_consumer, consumer);
        assert_eq!(actual_source, source);
        assert_eq!((descriptor.kind)(), TypeId::of::<u64>());
        count += 1;
    });
    assert_eq!(count, 1);
}

#[derive(Default)]
struct SourceReads {
    versions: [Cell<Option<u64>>; 2],
    reads: [Cell<usize>; 2],
    invalidations: [Cell<usize>; 2],
}

impl SourceReads {
    fn version(&self, kind: usize) -> Option<u64> {
        self.reads[kind].set(self.reads[kind].get() + 1);
        self.versions[kind].get()
    }

    fn invalidate(&self, kind: usize) {
        self.invalidations[kind].set(self.invalidations[kind].get() + 1);
        self.versions[kind].set(None);
    }

    fn clear_counts(&self) {
        for counter in self.reads.iter().chain(&self.invalidations) {
            counter.set(0);
        }
    }
}

const COUNTED_FIRST: OutputDependency = OutputDependency {
    descriptor: OutputDescriptor {
        invalidate: |world, source| world.get::<SourceReads>(source).unwrap().invalidate(0),
        version: |world, source| world.get::<SourceReads>(source).unwrap().version(0),
        ..CURRENT.descriptor
    },
    ..CURRENT
};

const COUNTED_SECOND: OutputDependency = OutputDependency {
    descriptor: OutputDescriptor {
        kind: TypeId::of::<u32>,
        invalidate: |world, source| world.get::<SourceReads>(source).unwrap().invalidate(1),
        version: |world, source| world.get::<SourceReads>(source).unwrap().version(1),
        ..CURRENT.descriptor
    },
    ..CURRENT
};

const COUNTED_HISTORY: OutputDependency = OutputDependency {
    retain_previous: true,
    ..COUNTED_FIRST
};

#[test]
fn acknowledgement_confirms_only_live_current_consumers_in_the_successful_range() {
    let mut world = World::default();
    let source = world.spawn_empty();
    world.insert(source, SourceReads::default());
    world.get::<SourceReads>(source).unwrap().versions[0].set(Some(7));
    let consumers: [Entity; 5] = core::array::from_fn(|_| world.spawn_empty());
    let mut relations = OutputRelations::default();
    for (index, consumer) in consumers.into_iter().enumerate() {
        world.insert(consumer, source);
        relations.bind(
            &world,
            consumer,
            0,
            0,
            if index == 2 {
                &COUNTED_HISTORY
            } else {
                &COUNTED_FIRST
            },
            ViewInvalidation::Visual,
        );
    }
    relations.remove(consumers[3], 0);
    assert!(world.despawn(consumers[4]));
    let replacement = world.spawn_empty();
    assert_eq!(replacement.id, consumers[4].id);
    assert_ne!(replacement, consumers[4]);

    relations.acknowledge(&world, &[]);
    assert_eq!(world.get::<SourceReads>(source).unwrap().reads[0].get(), 0);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.acknowledge(
                &world,
                &[
                    consumers[0],
                    consumers[0],
                    consumers[2],
                    consumers[3],
                    consumers[4],
                    replacement,
                ],
            );
        }),
        0
    );
    assert_eq!(world.get::<SourceReads>(source).unwrap().reads[0].get(), 1);
    assert_eq!(relations.bindings[0].version.get(), Some(7));
    assert!(
        relations.bindings[1..]
            .iter()
            .all(|binding| binding.version.get().is_none())
    );

    // A later successful range confirms its own consumer, not the earlier one.
    world.get::<SourceReads>(source).unwrap().versions[0].set(Some(9));
    relations.acknowledge(&world, &[consumers[1]]);
    assert_eq!(relations.bindings[0].version.get(), Some(7));
    assert_eq!(relations.bindings[1].version.get(), Some(9));

    let parent = world.spawn_empty();
    world.insert(source, crate::ui::Parent(parent));
    world.insert(parent, crate::ui::Hidden);
    relations.acknowledge(&world, &consumers);
    assert!(
        relations
            .bindings
            .iter()
            .all(|binding| binding.version.get().is_none())
    );
    assert_eq!(world.get::<SourceReads>(source).unwrap().reads[0].get(), 2);

    world.remove::<crate::ui::Hidden>(parent);
    relations.acknowledge(&world, &consumers);
    assert_eq!(relations.bindings[0].version.get(), Some(9));
    assert_eq!(relations.bindings[1].version.get(), Some(9));
    assert!(world.despawn(source));
    let new_source = world.spawn_empty();
    assert_eq!(new_source.id, source.id);
    world.insert(new_source, SourceReads::default());
    relations.acknowledge(&world, &consumers);
    assert!(
        relations
            .bindings
            .iter()
            .all(|binding| binding.version.get().is_none())
    );
    assert_eq!(
        world.get::<SourceReads>(new_source).unwrap().reads[0].get(),
        0
    );
}

#[test]
fn source_checks_are_shared_by_current_demand_not_consumer_or_history_count() {
    let mut world = World::default();
    let source = world.spawn_empty();
    let history_source = world.spawn_empty();
    world.insert(source, SourceReads::default());
    world.insert(history_source, SourceReads::default());
    world.get::<SourceReads>(source).unwrap().versions[0].set(Some(7));
    world.get::<SourceReads>(source).unwrap().versions[1].set(Some(19));
    let consumers: [Entity; 12] = core::array::from_fn(|_| world.spawn_empty());
    let mut relations = OutputRelations::default();
    for (index, consumer) in consumers.into_iter().enumerate() {
        let (source, dependency) = match index {
            0..8 => (source, &COUNTED_FIRST),
            8..11 => (source, &COUNTED_SECOND),
            _ => (history_source, &COUNTED_HISTORY),
        };
        world.insert(consumer, source);
        relations.bind(&world, consumer, 0, 0, dependency, ViewInvalidation::Visual);
    }
    relations.reconcile_demands(&mut world);
    assert_eq!(relations.demands.len(), 3);
    for source in [source, history_source] {
        world.remove::<VisualDirty>(source);
    }
    relations.propagate_publications(&mut world);
    for (index, binding) in relations.bindings.iter().enumerate() {
        assert_eq!(
            binding.version.get(),
            match index {
                0..8 => Some(7),
                8..11 => Some(19),
                _ => None,
            }
        );
    }
    for consumer in consumers {
        VisualDirty::prepare(&mut world, consumer);
        relations.acknowledge(&world, &[consumer]);
        VisualDirty::acknowledge(&mut world, consumer);
    }
    world.get::<SourceReads>(source).unwrap().clear_counts();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.propagate_publications(&mut world);
        }),
        0
    );
    let counts = world.get::<SourceReads>(source).unwrap();
    assert_eq!(counts.reads.each_ref().map(Cell::get), [1, 1]);
    assert_eq!(counts.invalidations.each_ref().map(Cell::get), [0, 0]);
    counts.clear_counts();
    world.invalidate_visual(source);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            relations.propagate_invalidations(&mut world);
        }),
        0
    );
    let counts = world.get::<SourceReads>(source).unwrap();
    assert_eq!(counts.reads.each_ref().map(Cell::get), [1, 1]);
    assert_eq!(counts.invalidations.each_ref().map(Cell::get), [1, 1]);
    assert!(
        consumers[..11]
            .iter()
            .all(|&entity| world.has::<VisualDirty>(entity))
    );
    assert!(!world.has::<VisualDirty>(consumers[11]));
    let history = world.get::<SourceReads>(history_source).unwrap();
    assert_eq!(history.reads.each_ref().map(Cell::get), [0, 0]);
    assert_eq!(history.invalidations.each_ref().map(Cell::get), [0, 0]);
}

#[test]
fn reverse_diamond_dependencies_propagate_again_after_preparation_without_allocating() {
    struct SecondSource(Entity);
    const SECOND_EDGE: OutputDependency = OutputDependency {
        source: |world, consumer| world.get::<SecondSource>(consumer).map(|source| source.0),
        ..CURRENT
    };
    let mut world = World::default();
    let source = world.spawn_empty();
    let left = world.spawn_empty();
    let right = world.spawn_empty();
    let last = world.spawn_empty();
    world.insert(last, left);
    world.insert(last, SecondSource(right));
    world.insert(left, source);
    world.insert(right, source);
    let mut relations = OutputRelations::default();
    for (consumer, slot, dependency, invalidation) in [
        (last, 0, &CURRENT, ViewInvalidation::Visual),
        (last, 1, &SECOND_EDGE, ViewInvalidation::Visual),
        (left, 0, &CURRENT, ViewInvalidation::Layout),
        (right, 0, &CURRENT, ViewInvalidation::Visual),
    ] {
        relations.bind(&world, consumer, 0, slot, dependency, invalidation);
    }
    relations.reconcile(&mut world);
    for entity in [source, left, right, last] {
        VisualDirty::prepare(&mut world, entity);
        relations.acknowledge(&world, &[entity]);
        VisualDirty::acknowledge(&mut world, entity);
    }
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..2 {
                world.invalidate_visual(source);
                relations.propagate_invalidations(&mut world);
                assert!(world.has::<Dirty>(left));
                assert!(world.has::<VisualDirty>(right));
                assert!(world.has::<VisualDirty>(last));
                for entity in [source, left, right, last] {
                    VisualDirty::prepare(&mut world, entity);
                }
                relations.propagate_invalidations(&mut world);
                assert!(!world.has::<Dirty>(left));
                for entity in [source, left, right, last] {
                    assert!(matches!(
                        world.get::<VisualDirty>(entity),
                        Some(VisualDirty::Prepared)
                    ));
                    relations.acknowledge(&world, &[entity]);
                    VisualDirty::acknowledge(&mut world, entity);
                }
            }
        }),
        0
    );
}

#[test]
fn grouped_sources_preserve_hidden_damage_and_reject_reused_entity_slots() {
    let mut world = World::default();
    let source = world.spawn_empty();
    let first = world.spawn_empty();
    let second = world.spawn_empty();
    world.insert(source, 1_u64);
    let mut relations = OutputRelations::default();
    for consumer in [first, second] {
        world.insert(consumer, source);
        relations.bind(&world, consumer, 0, 0, &CURRENT, ViewInvalidation::Visual);
    }
    relations.reconcile(&mut world);
    for entity in [source, first, second] {
        VisualDirty::prepare(&mut world, entity);
        relations.acknowledge(&world, &[entity]);
        VisualDirty::acknowledge(&mut world, entity);
    }

    world.insert(source, crate::ui::Hidden);
    world.invalidate_visual(source);
    relations.propagate_invalidations(&mut world);
    assert!(matches!(
        world.get::<VisualDirty>(source),
        Some(VisualDirty::New)
    ));
    for consumer in [first, second] {
        assert!(world.has::<VisualDirty>(consumer));
        VisualDirty::prepare(&mut world, consumer);
        relations.acknowledge(&world, &[consumer]);
        VisualDirty::acknowledge(&mut world, consumer);
    }
    assert!(
        relations
            .bindings
            .iter()
            .all(|binding| !binding.visible && binding.version.get().is_none())
    );

    world.remove::<crate::ui::Hidden>(source);
    relations.propagate_invalidations(&mut world);
    assert!(
        relations
            .bindings
            .iter()
            .all(|binding| binding.visible && binding.version.get() == Some(1))
    );
    for entity in [source, first, second] {
        VisualDirty::prepare(&mut world, entity);
        relations.acknowledge(&world, &[entity]);
        VisualDirty::acknowledge(&mut world, entity);
    }

    assert!(world.despawn(source));
    let replacement = world.spawn_empty();
    assert_eq!(replacement.id, source.id);
    assert_ne!(replacement.generation, source.generation);
    world.insert(replacement, 99_u64);
    relations.propagate_publications(&mut world);
    assert!(
        relations
            .bindings
            .iter()
            .all(|binding| !binding.visible && binding.version.get().is_none())
    );
    assert!(world.has::<VisualDirty>(first));
    assert!(world.has::<VisualDirty>(second));

    world.insert(first, replacement);
    relations.bind(&world, first, 0, 0, &CURRENT, ViewInvalidation::Visual);
    relations.reconcile_demands(&mut world);
    world.remove::<VisualDirty>(replacement);
    relations.propagate_publications(&mut world);
    assert_eq!(relations.bindings[0].version.get(), Some(99));
    assert_eq!(relations.bindings[1].version.get(), None);
    assert!(!relations.bindings[1].visible);

    assert!(world.despawn(first));
    relations.propagate_publications(&mut world);
    assert!(!world.has::<VisualDirty>(first));
    relations.reconcile(&mut world);
    assert!(!relations.bindings[0].active);
    assert!(relations.demands.is_empty());
}

#[test]
fn relationship_metadata_borrows_static_descriptors() {
    assert!(core::mem::size_of::<Binding>() <= 64);
    assert!(core::mem::size_of::<Demand>() <= 64);
    std::println!(
        "output metadata: binding={} bytes, source={} bytes, kind={} bytes",
        core::mem::size_of::<Binding>(),
        core::mem::size_of::<Demand>(),
        core::mem::size_of::<&OutputDescriptor>(),
    );
}
