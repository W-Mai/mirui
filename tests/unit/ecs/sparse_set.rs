use alloc::rc::Rc;
use core::cell::Cell;

use super::*;

struct DropProbe(Rc<Cell<usize>>);

#[test]
fn membership_tracks_generation_and_dense_moves_without_reading_values() {
    fn check<T: Default>() {
        let mut storage = SparseSet::<T>::new();
        let first = Entity {
            id: 3,
            generation: 0,
        };
        let second = Entity {
            id: 7,
            generation: 0,
        };
        let replacement = Entity {
            generation: 1,
            ..first
        };
        let absent = Entity {
            id: u32::MAX,
            generation: 0,
        };
        let probes = [first, second, replacement, absent];
        let verify = |storage: &SparseSet<T>| {
            // SAFETY: verify only reads the set and the snapshot cannot escape.
            let snapshot = unsafe { storage.parts() };
            for entity in probes {
                let present = storage.get(entity).is_some();
                assert_eq!(storage.contains(entity), present);
                assert_eq!(snapshot.contains(entity), present);
            }
        };
        verify(&storage);
        storage.reserve_entities(7, 2);
        verify(&storage);
        storage.insert(first, T::default());
        storage.insert(second, T::default());
        verify(&storage);
        storage.insert(replacement, T::default());
        assert!(!storage.contains(first));
        assert!(storage.contains(replacement));
        verify(&storage);
        assert!(storage.remove(first).is_none());
        storage.remove(replacement).unwrap();
        assert!(storage.contains(second));
        verify(&storage);
        storage.remove(second).unwrap();
        verify(&storage);
        storage.insert(first, T::default());
        verify(&storage);
        assert_eq!(
            crate::test_support::tracked_allocations(|| verify(&storage)),
            0
        );
    }
    check::<()>();
    check::<u8>();
    check::<[u64; 32]>();
}

impl Drop for DropProbe {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn preparing_a_large_insert_caps_growth_and_leaves_no_allocation_for_insert() {
    let mut set = SparseSet::new();
    for id in 0..8 {
        set.insert(Entity { id, generation: 0 }, [id as u8; 512]);
    }
    let before = set.data.capacity();
    let entity = Entity {
        id: 64,
        generation: 0,
    };
    let failed =
        crate::test_support::failing_allocations_after(0, || set.try_reserve_insert(entity.id));
    assert!(failed.is_err());
    assert_eq!(set.len(), 8);
    assert!(!set.contains(entity));
    set.try_reserve_insert(entity.id).unwrap();
    assert!(set.data.capacity() < 2 * before);
    crate::test_support::failing_allocations_after(0, || {
        set.insert(entity, [9; 512]);
        set.try_reserve_insert(entity.id).unwrap();
        set.insert(entity, [10; 512]);
    });
    assert_eq!(set.get(entity), Some(&[10; 512]));
}

#[test]
fn reserved_entities_do_not_create_components_or_grow_on_insert() {
    let mut storage = SparseSet::<u16>::new();
    storage.reserve_entities(7, 2);
    let sparse_capacity = storage.sparse.capacity();
    let dense_capacity = storage.dense.capacity();
    let data_capacity = storage.data.capacity();
    assert_eq!(storage.len(), 0);

    let first = Entity {
        id: 3,
        generation: 0,
    };
    let second = Entity {
        id: 7,
        generation: 0,
    };
    storage.insert(first, 10);
    storage.insert(second, 20);
    assert_eq!(storage.get(first), Some(&10));
    assert_eq!(storage.get(second), Some(&20));
    assert_eq!(storage.sparse.capacity(), sparse_capacity);
    assert_eq!(storage.dense.capacity(), dense_capacity);
    assert_eq!(storage.data.capacity(), data_capacity);
}

#[test]
fn value_cells_preserve_replace_remove_and_storage_drop() {
    let drops = Rc::new(Cell::new(0));
    let first = Entity {
        id: 0,
        generation: 0,
    };
    let second = Entity {
        id: 1,
        generation: 0,
    };
    let removed = {
        let mut storage = SparseSet::new();
        storage.insert(first, DropProbe(Rc::clone(&drops)));
        storage.insert(second, DropProbe(Rc::clone(&drops)));
        storage.insert(first, DropProbe(Rc::clone(&drops)));
        assert_eq!(drops.get(), 1, "replacement drops the old value");
        assert_eq!(storage.iter().count(), 2);
        storage.remove(second).expect("second value")
    };

    assert_eq!(drops.get(), 2, "storage drop retains only its live value");
    drop(removed);
    assert_eq!(drops.get(), 3, "removed value keeps ordinary ownership");
}
