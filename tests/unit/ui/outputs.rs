use super::*;
use crate::ecs::World;

struct SampleOutput;

impl private::OutputKind for SampleOutput {
    type Driver = ();
    fn install(_: &mut World) {}
    fn reconcile(_: &World) {}
}
impl private::HistoryKind for SampleOutput {}
impl HistoryOutput for SampleOutput {}

impl Output for SampleOutput {
    type Storage = [Option<u32>; 4];
    type Record = usize;
    type Read<'a> = Ref<'a, u32>;

    fn read<'a>(storage: Ref<'a, Self::Storage>, record: usize) -> Option<Self::Read<'a>> {
        Ref::filter_map(storage, |storage| storage.get(record)?.as_ref()).ok()
    }
}

fn entity(id: u32) -> Entity {
    Entity { id, generation: 0 }
}

fn outputs() -> Outputs<SampleOutput> {
    let outputs = Outputs::new([Some(10), Some(20), Some(30), None]);
    outputs.reserve(2).unwrap();
    outputs
}

#[test]
fn independent_transfer_preserves_demand_batches_and_publication_identity() {
    for (requests, history) in [(0, 0), (1, 0), (0, 1)] {
        let outputs = outputs();
        let entity = entity(1);
        outputs.set_demand(entity, requests, history).unwrap();
        outputs.prepare(entity, 1).unwrap();
        outputs.publish(entity, 1, 0).unwrap();
        let version = outputs.state(entity).unwrap().current.unwrap().version;
        let value =
            outputs.take_independent(entity, version, |storage, record| storage[record].take());
        if requests != 0 || history != 0 {
            assert!(value.is_none());
            assert_eq!(*outputs.get(entity).unwrap(), 10);
        } else {
            assert_eq!(value, Some(10));
            assert!(outputs.get(entity).is_none());
        }
    }
    let outputs = outputs();
    let entity = entity(1);
    outputs.prepare(entity, 1).unwrap();
    outputs.publish(entity, 1, 0).unwrap();
    let version = outputs.independent_current(entity).unwrap().version;
    {
        let _batch = outputs.begin_batch();
        assert!(outputs.independent_current(entity).is_none());
        assert!(
            outputs
                .take_independent(entity, version, |_, _| Some(()))
                .is_none()
        );
    }
    let records = outputs.records.borrow();
    assert!(
        outputs
            .take_independent(entity, version, |_, _| Some(()))
            .is_none()
    );
    drop(records);
    outputs.publish(entity, 1, 1).unwrap();
    assert!(
        outputs
            .take_independent(entity, version, |_, _| Some(()))
            .is_none()
    );
    assert_eq!(*outputs.get(entity).unwrap(), 20);
    outputs.invalidate(entity);
    assert!(outputs.independent_current(entity).is_none());
}

#[test]
fn detached_payload_destruction_can_reenter_output_storage() {
    struct Retired<'a>(&'a Outputs<SampleOutput>, Entity);
    impl Drop for Retired<'_> {
        fn drop(&mut self) {
            assert!(self.0.get(self.1).is_none());
            assert!(self.0.try_storage_mut().is_some());
            assert!(self.0.records.try_borrow_mut().is_ok());
        }
    }
    let outputs = outputs();
    let entity = entity(1);
    outputs.prepare(entity, 1).unwrap();
    outputs.publish(entity, 1, 0).unwrap();
    let publication = outputs.independent_current(entity).unwrap().version;
    let retired = outputs
        .take_independent(entity, publication, |storage, record| {
            storage[record].take()?;
            Some(Retired(&outputs, entity))
        })
        .unwrap();
    drop(retired);
}

#[test]
fn records_require_explicit_capacity_and_complete_entity_identity() {
    let outputs = Outputs::<SampleOutput>::new([Some(10), None, None, None]);
    let old = entity(7);
    let new = Entity {
        generation: 1,
        ..old
    };
    assert!(matches!(
        outputs.prepare(old, 1),
        Err(OutputStoreError::Capacity { capacity: 0 })
    ));
    outputs.reserve(2).unwrap();
    outputs.prepare(old, 1).unwrap();
    outputs.publish(old, 1, 0).unwrap();
    assert_eq!(*outputs.get(old).unwrap(), 10);
    assert!(outputs.get(new).is_none());
    assert!(outputs.release(new).is_none());
    let released = outputs.release(old).unwrap();
    assert_eq!(released.current.unwrap().record, 0);
    assert!(outputs.get(old).is_none());
    outputs.prepare(new, 1).unwrap();
    assert!(outputs.get(new).is_none());
}

#[test]
fn publication_requires_prepared_inputs_and_success() {
    let outputs = outputs();
    let source = entity(0);
    let consumer = entity(1);
    assert!(matches!(
        outputs.publish(source, 1, 0),
        Err(OutputStoreError::Missing(missing)) if missing == source
    ));
    outputs.prepare(source, 1).unwrap();
    assert!(outputs.get(source).is_none());
    outputs.publish(source, 1, 0).unwrap();
    let first = outputs.state(source).unwrap().current.unwrap();
    assert_eq!(first.input_version, 1);
    outputs.prepare(consumer, 1).unwrap();
    outputs.publish(consumer, 1, 1).unwrap();
    outputs.prepare(source, 2).unwrap();
    assert!(outputs.get(source).is_none());
    assert_eq!(*outputs.get(consumer).unwrap(), 20);
    assert!(matches!(
        outputs.publish(source, 1, 2),
        Err(OutputStoreError::StaleInput)
    ));
    assert_eq!(
        outputs.state(source).unwrap().current.unwrap().version,
        first.version
    );
    outputs.publish(source, 2, 2).unwrap();
    assert_eq!(*outputs.get(source).unwrap(), 30);
    assert!(outputs.state(source).unwrap().current.unwrap().version > first.version);
    assert!(outputs.invalidate(source));
    assert!(outputs.get(source).is_none());
    assert_eq!(*outputs.get(consumer).unwrap(), 20);
}

#[test]
fn reads_hold_storage_borrows_without_mutating_records() {
    let outputs = outputs();
    let source = entity(0);
    outputs.prepare(source, 1).unwrap();
    outputs.publish(source, 1, 0).unwrap();
    let version = outputs.state(source).unwrap().current.unwrap().version;
    let first = outputs.get(source).unwrap();
    let second = outputs.get(source).unwrap();
    assert_eq!(*first, *second);
    assert!(outputs.storage.try_borrow_mut().is_err());
    assert_eq!(
        outputs.state(source).unwrap().current.unwrap().version,
        version
    );
    drop((first, second));
    outputs.invalidate(source);
    outputs.storage_mut()[0] = Some(11);
    assert_eq!(outputs.storage()[0], Some(11));
    assert!(outputs.get(source).is_none());
}

#[test]
fn nested_batches_freeze_history_until_the_next_outer_batch() {
    let outputs = outputs();
    let source = entity(0);
    outputs.set_retained(source, true).unwrap();
    outputs.prepare(source, 1).unwrap();
    {
        let _batch = outputs.begin_batch();
        assert!(outputs.previous(source).is_none());
        outputs.publish(source, 1, 0).unwrap();
        assert!(outputs.previous(source).is_none());
    }
    {
        let _batch = outputs.begin_batch();
        assert_eq!(*outputs.previous(source).unwrap(), 10);
        outputs.prepare(source, 2).unwrap();
        outputs.publish(source, 2, 1).unwrap();
        assert_eq!(*outputs.get(source).unwrap(), 20);
        {
            let _nested = outputs.begin_batch();
            assert_eq!(*outputs.previous(source).unwrap(), 10);
            assert!(outputs.state(source).unwrap().published_in_batch);
        }
        assert_eq!(*outputs.previous(source).unwrap(), 10);
    }
    {
        let _batch = outputs.begin_batch();
        assert_eq!(*outputs.previous(source).unwrap(), 20);
        assert!(!outputs.state(source).unwrap().published_in_batch);
    }
}

#[test]
fn failed_production_preserves_last_success_and_frozen_history() {
    let outputs = outputs();
    let source = entity(0);
    outputs.set_retained(source, true).unwrap();
    outputs.prepare(source, 1).unwrap();
    outputs.publish(source, 1, 0).unwrap();
    outputs.prepare(source, 2).unwrap();
    {
        let _batch = outputs.begin_batch();
        assert!(outputs.get(source).is_none());
        assert_eq!(*outputs.previous(source).unwrap(), 10);
        outputs.storage_mut()[1] = None;
        outputs.invalidate(source);
        assert_eq!(*outputs.previous(source).unwrap(), 10);
    }
    {
        let _batch = outputs.begin_batch();
        assert_eq!(*outputs.previous(source).unwrap(), 10);
        assert!(outputs.get(source).is_none());
    }
    let old = outputs.set_retained(source, false).unwrap();
    assert_eq!(old.previous.unwrap().record, 0);
    assert!(outputs.previous(source).is_none());
}

#[test]
fn enabling_history_does_not_retain_a_reclaimed_slot() {
    let outputs = outputs();
    let source = entity(0);
    outputs.prepare(source, 1).unwrap();
    outputs.publish(source, 1, 0).unwrap();
    outputs.invalidate(source);
    outputs.storage_mut()[0] = None;
    outputs.set_retained(source, true).unwrap();
    let _batch = outputs.begin_batch();
    assert!(outputs.previous(source).is_none());
    assert!(outputs.state(source).unwrap().current.is_none());
}

#[test]
fn reset_releases_payload_records_without_dropping_history_demand() {
    let outputs = outputs();
    let source = entity(0);
    outputs.set_retained(source, true).unwrap();
    outputs.prepare(source, 1).unwrap();
    outputs.publish(source, 1, 0).unwrap();
    let _batch = outputs.begin_batch();
    outputs.publish(source, 1, 1).unwrap();
    let previous = outputs.reset(source).unwrap();
    assert_eq!(previous.current.unwrap().record, 1);
    assert_eq!(previous.previous.unwrap().record, 0);
    let state = outputs.state(source).unwrap();
    assert!(state.retained);
    assert_eq!(state.input_version, 1);
    assert!(outputs.get(source).is_none());
    assert!(outputs.previous(source).is_none());
    assert!(state.current.is_none());
    assert!(state.previous.is_none());
    outputs.publish(source, 1, 2).unwrap();
    assert_eq!(*outputs.get(source).unwrap(), 30);
    assert!(outputs.previous(source).is_none());
}

#[cfg(feature = "std")]
#[test]
fn reserved_reads_publications_and_history_are_allocation_free() {
    let outputs = outputs();
    let source = entity(0);
    outputs.set_retained(source, true).unwrap();
    outputs.prepare(source, 0).unwrap();
    outputs.publish(source, 0, 0).unwrap();
    let allocations = crate::test_support::tracked_allocations(|| {
        for version in 1..16 {
            let _batch = outputs.begin_batch();
            outputs.prepare(source, version).unwrap();
            assert!(outputs.get(source).is_none());
            assert!(outputs.previous(source).is_some());
            outputs
                .publish(source, version, version as usize % 3)
                .unwrap();
            assert!(outputs.get(source).is_some());
        }
        outputs.release(source);
        outputs.prepare(source, 17).unwrap();
        outputs.publish(source, 17, 0).unwrap();
    });
    assert_eq!(allocations, 0);
}
