use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::num::NonZeroU32;

use super::entity::Entity;

/// A one-based 32-bit slot leaves zero for an absent component and matches
/// [`Entity::id`]'s `u32` range, keeping each sparse entry to 4 bytes on all
/// targets.
#[derive(Clone, Copy)]
struct DenseIndex(NonZeroU32);

impl DenseIndex {
    fn new(index: usize) -> Self {
        let one_based = u32::try_from(index)
            .ok()
            .and_then(|value| value.checked_add(1))
            .and_then(NonZeroU32::new)
            .expect("dense index overflow");
        Self(one_based)
    }

    #[inline(always)]
    fn get(self) -> usize {
        self.0.get() as usize - 1
    }
}

/// Pointer-only snapshot of one sparse set during a stable query World window.
///
/// The snapshot never changes storage structure. Its caller must keep the originating World borrowed and prevent insert/remove/despawn until every snapshot and reference produced from it has been dropped. Shared World windows permit only shared value reads; exclusive windows validate every read/write access before capturing parts.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct SparseSetParts<'world, T> {
    sparse: *const Option<DenseIndex>,
    sparse_len: usize,
    dense: *const Entity,
    dense_len: usize,
    data: *const UnsafeCell<T>,
    _world: PhantomData<&'world mut T>,
}

impl<T> Copy for SparseSetParts<'_, T> {}

impl<T> Clone for SparseSetParts<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg_attr(not(test), allow(dead_code))]
impl<'world, T> SparseSetParts<'world, T> {
    #[inline(always)]
    pub(crate) const fn len(self) -> usize {
        self.dense_len
    }

    /// # Safety
    ///
    /// `index` must be smaller than [`Self::len`], and the originating sparse
    /// set must retain its structure for `'world`.
    #[inline(always)]
    pub(crate) unsafe fn entity_unchecked(self, index: usize) -> Entity {
        // SAFETY: guaranteed by the caller; dense stores initialized Entities.
        unsafe { self.dense.add(index).read() }
    }

    #[inline(always)]
    fn dense_index(self, entity: Entity) -> Option<usize> {
        let sparse_index = entity.id as usize;
        if sparse_index >= self.sparse_len {
            return None;
        }
        // SAFETY: sparse_index was checked against the captured slice length.
        let dense_index = unsafe { self.sparse.add(sparse_index).read()?.get() };
        if dense_index >= self.dense_len {
            return None;
        }
        // SAFETY: dense_index was checked against the captured slice length.
        (unsafe { self.dense.add(dense_index).read() } == entity).then_some(dense_index)
    }

    #[inline(always)]
    pub(crate) fn contains(self, entity: Entity) -> bool {
        self.dense_index(entity).is_some()
    }

    /// # Safety
    ///
    /// No mutable reference to this component slot may be alive. The
    /// originating sparse set must retain its structure for `'world`.
    #[inline(always)]
    pub(crate) unsafe fn get(self, entity: Entity) -> Option<&'world T> {
        let index = self.dense_index(entity)?;
        // SAFETY: dense and data use the same index, and the caller guarantees
        // shared access is compatible with every other live query reference.
        Some(unsafe { &*UnsafeCell::raw_get(self.data.add(index)) })
    }

    /// # Safety
    ///
    /// This slot must not have any other live reference. The originating
    /// sparse set must retain its structure for `'world`.
    #[inline(always)]
    pub(crate) unsafe fn get_mut(self, entity: Entity) -> Option<&'world mut T> {
        let index = self.dense_index(entity)?;
        // SAFETY: dense and data use the same index, and the caller guarantees
        // this entity/component pair is yielded at most once with write access.
        Some(unsafe { &mut *UnsafeCell::raw_get(self.data.add(index)) })
    }
}

pub struct SparseSet<T> {
    sparse: Vec<Option<DenseIndex>>,
    dense: Vec<Entity>,
    // Query snapshots are intentionally created through shared SparseSet
    // references: the driver, filters, and row data may all target the same
    // storage. UnsafeCell keeps those snapshots from manufacturing overlapping
    // `&mut SparseSet<T>` borrows while access validation still guarantees that
    // each value slot has either shared readers or one writer.
    data: Vec<UnsafeCell<T>>,
}

// UnsafeCell only protects the crate-private typed-query snapshot path. Public
// SparseSet mutation still requires `&mut self`, so preserve the auto-traits
// the previous `Vec<T>` representation provided.
unsafe impl<T: Send> Send for SparseSet<T> {}
unsafe impl<T: Sync> Sync for SparseSet<T> {}

impl<T> Default for SparseSet<T> {
    fn default() -> Self {
        Self {
            sparse: Vec::new(),
            dense: Vec::new(),
            data: Vec::new(),
        }
    }
}

impl<T> SparseSet<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn reserve_entities(&mut self, max_entity_id: u32, additional: usize) {
        let sparse_len = max_entity_id as usize + 1;
        if self.sparse.len() < sparse_len {
            self.sparse.resize(sparse_len, None);
        }
        self.dense.reserve(additional);
        self.data.reserve(additional);
    }

    fn reserve_sparse_for(&mut self, id: usize) -> Result<(), alloc::collections::TryReserveError> {
        let needed_len = id + 1;
        if needed_len <= self.sparse.capacity() {
            return Ok(());
        }
        let cap = self.sparse.capacity();
        if cap >= 16 {
            let target = needed_len.max(cap.saturating_add(cap / 2));
            self.sparse
                .try_reserve_exact(target - self.sparse.len())
                .or_else(|_| {
                    self.sparse
                        .try_reserve_exact(needed_len - self.sparse.len())
                })
        } else {
            self.sparse.try_reserve(needed_len - self.sparse.len())
        }
    }

    /// Prepare a single insertion without publishing a sparse entry. Large
    /// payloads grow by half to keep the old and new buffers in RAM together.
    pub(crate) fn try_reserve_insert(
        &mut self,
        id: u32,
    ) -> Result<(), alloc::collections::TryReserveError> {
        let id = id as usize;
        if self.sparse.get(id).is_some_and(Option::is_some) {
            return Ok(());
        }
        if self.data.len() == self.data.capacity() {
            if core::mem::size_of_val(self.data.as_slice()) >= 4096 {
                let extra = self.data.len().div_ceil(2);
                self.data
                    .try_reserve_exact(extra)
                    .or_else(|_| self.data.try_reserve_exact(1))?;
            } else {
                self.data.try_reserve(1)?;
            }
        }
        self.dense.try_reserve(1)?;
        if id >= self.sparse.len() {
            self.reserve_sparse_for(id)?;
        }
        Ok(())
    }

    pub fn insert(&mut self, entity: Entity, value: T) {
        let id = entity.id as usize;
        if id >= self.sparse.len() {
            if id >= self.sparse.capacity() {
                self.reserve_sparse_for(id)
                    .expect("sparse storage capacity exhausted");
            }
            self.sparse.resize(id + 1, None);
        }
        if let Some(idx) = self.sparse[id] {
            *self.data[idx.get()].get_mut() = value;
            self.dense[idx.get()] = entity;
        } else {
            if self.data.len() == self.data.capacity()
                && core::mem::size_of_val(self.data.as_slice()) >= 4096
            {
                let extra = self.data.len().div_ceil(2);
                self.data.reserve_exact(extra);
            }
            self.sparse[id] = Some(DenseIndex::new(self.dense.len()));
            self.dense.push(entity);
            self.data.push(UnsafeCell::new(value));
        }
    }

    pub fn remove(&mut self, entity: Entity) -> Option<T> {
        let id = entity.id as usize;
        let idx = self.sparse.get(id)?.as_ref()?.get();
        if self.dense[idx] != entity {
            return None;
        }
        self.sparse[id] = None;
        let last = self.dense.len() - 1;
        if idx != last {
            let moved_entity = self.dense[last];
            self.sparse[moved_entity.id as usize] = Some(DenseIndex::new(idx));
            self.dense.swap(idx, last);
            self.data.swap(idx, last);
        }
        self.dense.pop();
        self.data.pop().map(UnsafeCell::into_inner)
    }

    #[inline(always)]
    pub fn get(&self, entity: Entity) -> Option<&T> {
        let idx = self.sparse.get(entity.id as usize)?.as_ref()?.get();
        if self.dense[idx] != entity {
            return None;
        }
        // SAFETY: safe mutation requires `&mut self`; crate-private query
        // snapshots only write within a validated exclusive World window.
        // Shared query windows produce compatible shared value references.
        Some(unsafe { &*self.data[idx].get() })
    }

    #[inline(always)]
    pub fn get_mut(&mut self, entity: Entity) -> Option<&mut T> {
        let idx = self.sparse.get(entity.id as usize)?.as_ref()?.get();
        if self.dense[idx] != entity {
            return None;
        }
        Some(self.data[idx].get_mut())
    }

    #[inline(always)]
    pub fn contains(&self, entity: Entity) -> bool {
        let Some(Some(index)) = self.sparse.get(entity.id as usize) else {
            return false;
        };
        self.dense[index.get()] == entity
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.dense.len()
    }

    #[cfg(test)]
    pub(crate) fn reserved_entity_capacity(&self) -> (usize, usize) {
        (self.sparse.len(), self.dense.capacity())
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.dense.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Entity, &T)> {
        self.dense.iter().copied().zip(
            self.data
                .iter()
                // SAFETY: see `get`; safe SparseSet mutation needs `&mut self`.
                .map(|value| unsafe { &*value.get() }),
        )
    }

    pub fn entities(&self) -> &[Entity] {
        &self.dense
    }

    #[cfg_attr(not(test), allow(dead_code))]
    /// # Safety
    ///
    /// The caller must keep the storage structure fixed and validate every
    /// value access represented by all live snapshots.
    pub(crate) unsafe fn parts(&self) -> SparseSetParts<'_, T> {
        SparseSetParts {
            sparse: self.sparse.as_ptr(),
            sparse_len: self.sparse.len(),
            dense: self.dense.as_ptr(),
            dense_len: self.dense.len(),
            data: self.data.as_ptr(),
            _world: PhantomData,
        }
    }
}

#[cfg(test)]
mod tests {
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
}
