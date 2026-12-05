//! Retained rows of a keyed reactive `walk`: each run keeps the rows whose
//! keys are still present, builds rows for new keys, retires the rest, and
//! places the rows in item order.

use alloc::vec::Vec;

use crate::core::reactive::OwnedEffects;
use crate::ecs::{Entity, World};

use super::sibling_order::{SiblingRegion, place_sibling_region};

/// The roots one row mounted.
pub trait KeyedRow {
    fn roots(&self) -> &[Entity];
    /// Retire the row's roots (and drop what it owns).
    fn retire(self, world: &mut World);
}

impl KeyedRow for Entity {
    fn roots(&self) -> &[Entity] {
        core::slice::from_ref(self)
    }
    fn retire(self, world: &mut World) {
        super::retire_or_despawn_subtree(world, self);
    }
}

impl KeyedRow for (Vec<Entity>, OwnedEffects) {
    fn roots(&self) -> &[Entity] {
        &self.0
    }
    fn retire(self, world: &mut World) {
        drop(self.1);
        for root in self.0 {
            super::retire_or_despawn_subtree(world, root);
        }
    }
}

impl KeyedRow for Vec<Entity> {
    fn roots(&self) -> &[Entity] {
        self
    }
    fn retire(self, world: &mut World) {
        for root in self {
            if world.is_alive(root) {
                super::retire_or_despawn_subtree(world, root);
            }
        }
    }
}

/// The row tables of a keyed walk: the rows of the last run and the rows
/// the current run collects. Both keep their storage across runs, so a run
/// that only reorders or keeps rows allocates nothing.
pub struct KeyedRows<K, R> {
    old: Vec<(K, R)>,
    new: Vec<(K, R)>,
    initial: bool,
}

impl<K, R> Default for KeyedRows<K, R> {
    fn default() -> Self {
        Self {
            old: Vec::new(),
            new: Vec::new(),
            initial: true,
        }
    }
}

impl<K: PartialEq, R: KeyedRow> KeyedRows<K, R> {
    /// Start a run.
    pub fn begin(&mut self) {
        self.new.clear();
    }

    /// Keep the last run's row of `key`, in the current position; or hand
    /// the key back when there is none, for [`Self::insert`].
    pub fn keep(&mut self, key: K) -> Result<(), K> {
        match self.old.iter().position(|(old, _)| *old == key) {
            Some(index) => {
                let (_, row) = self.old.remove(index);
                self.new.push((key, row));
                Ok(())
            }
            None => Err(key),
        }
    }

    /// Add the row built for a new `key` in the current position; after
    /// the first run its roots enter.
    pub fn insert(&mut self, world: &mut World, key: K, row: R) {
        if !self.initial {
            for &root in row.roots() {
                crate::__macro_support::queue_pending_enter(world, root);
            }
        }
        self.new.push((key, row));
    }

    /// End the run: retire the rows whose keys are gone and place the rows
    /// in item order at `region` of `parent`.
    pub fn finish(&mut self, world: &mut World, parent: Entity, region: SiblingRegion) {
        for (_, row) in self.old.drain(..) {
            row.retire(world);
        }
        place_sibling_region(
            world,
            parent,
            region,
            self.new
                .iter()
                .flat_map(|(_, row)| row.roots().iter().copied()),
        );
        self.old.reserve(self.new.len());
        core::mem::swap(&mut self.old, &mut self.new);
        self.initial = false;
    }
}
