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

    /// Bytes retained by this set's three Vecs at current capacity
    /// (sparse index + dense entity list + payload data).
    #[cfg(feature = "diagnostics")]
    pub(crate) fn capacity_bytes(&self) -> usize {
        self.sparse
            .capacity()
            .saturating_mul(core::mem::size_of::<Option<DenseIndex>>())
            .saturating_add(
                self.dense
                    .capacity()
                    .saturating_mul(core::mem::size_of::<Entity>()),
            )
            .saturating_add(
                self.data
                    .capacity()
                    .saturating_mul(core::mem::size_of::<T>()),
            )
    }

    /// Live payload bytes (one `T` per stored entry).
    #[cfg(feature = "diagnostics")]
    pub(crate) fn live_bytes(&self) -> usize {
        self.data.len().saturating_mul(core::mem::size_of::<T>())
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

    /// Release retained capacity beyond the live entries.
    ///
    /// Explicit opt-in only: when empty, all backing `Vec`s are replaced with
    /// empty `Vec::new()` (immediate free with zero transient allocation).
    /// When non-empty, trailing `None` sparse slots are trimmed so every live
    /// id stays at its existing sparse index, and each backing `Vec` is shrunk
    /// via `Vec::shrink_to_fit` (note that on embedded allocators, shrinking a
    /// non-empty `Vec` may briefly require `old_cap + new_cap` contiguous RAM
    /// during reallocation). Removed high ids can be inserted again afterwards;
    /// `sparse` simply regrows. Idempotent.
    pub fn shrink_to_fit(&mut self) {
        if self.dense.is_empty() {
            self.sparse = Vec::new();
            self.dense = Vec::new();
            self.data = Vec::new();
            return;
        }
        while matches!(self.sparse.last(), Some(None)) {
            self.sparse.pop();
        }
        self.sparse.shrink_to_fit();
        self.dense.shrink_to_fit();
        self.data.shrink_to_fit();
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
#[path = "../../tests/unit/ecs/sparse_set.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/ecs/sparse_set.rs"]
mod kani_proofs;
