//! Component types a program defines at run time (a dynamic module's
//! `#[component]`s), which have no Rust type and so no `TypeId`.
//!
//! Each registered type has its own storage, watch and despawn hook, as a
//! native type does, so a change to one is recorded under that type alone.
//! The live table is sorted by registration id. Retiring a type frees its
//! space in the table without reusing its id, so old handles stay invalid
//! across module reloads.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::any::TypeId;

use super::{ComponentChangeKind, ComponentStorage, QueryDependencyCause, World};
use crate::ecs::Entity;
use crate::ecs::sparse_set::SparseSet;

/// A component type registered at run time with
/// [`World::register_dynamic_component`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DynComponentId(u32);

impl DynComponentId {
    /// The id's index in registration order.
    pub fn index(self) -> u32 {
        self.0
    }
}

/// A component type: a Rust type, or one registered at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComponentKey {
    Type(TypeId),
    Dynamic(DynComponentId),
}

impl ComponentKey {
    /// The key of the Rust type `T`.
    pub fn of<T: 'static>() -> Self {
        Self::Type(TypeId::of::<T>())
    }
}

impl From<TypeId> for ComponentKey {
    #[inline]
    fn from(type_id: TypeId) -> Self {
        Self::Type(type_id)
    }
}

impl From<DynComponentId> for ComponentKey {
    #[inline]
    fn from(id: DynComponentId) -> Self {
        Self::Dynamic(id)
    }
}

/// Called for each entity that loses a row of a dynamic type by despawn or
/// by the type's release, while the row can still be read.
pub type DynDespawnHook = fn(&mut World, Entity, DynComponentId);

/// What a watched dynamic type records, as a watched native type does.
#[derive(Default)]
struct DynWatch {
    revision: u64,
    membership_revision: u64,
    entity_tracking: bool,
    query_tracking: bool,
    query_pending: Option<QueryDependencyCause>,
    query_snapshot: Option<QueryDependencyCause>,
}

impl DynWatch {
    fn record_query_change(&mut self, cause: QueryDependencyCause) {
        if self.query_tracking {
            self.query_pending = Some(cause.merge(self.query_pending));
        }
    }
}

struct DynComponent {
    id: DynComponentId,
    storage: Box<dyn ComponentStorage>,
    watch: Option<DynWatch>,
    on_despawn: Option<DynDespawnHook>,
}

#[derive(Clone, Copy)]
pub(super) struct DynChange {
    pub(super) entity: Entity,
    pub(super) id: DynComponentId,
    pub(super) kind: ComponentChangeKind,
}

/// The dynamic types of a World and their pending change records.
#[derive(Default)]
pub(super) struct DynComponents {
    next_id: u32,
    slots: Vec<DynComponent>,
    pub(super) changes: Vec<DynChange>,
    released_query_pending: Vec<(DynComponentId, QueryDependencyCause)>,
    released_query_snapshot: Vec<Option<(DynComponentId, QueryDependencyCause)>>,
}

impl DynComponents {
    fn position(&self, id: DynComponentId) -> Result<usize, usize> {
        self.slots.binary_search_by_key(&id, |slot| slot.id)
    }

    fn slot(&self, id: DynComponentId) -> Option<&DynComponent> {
        self.slots.get(self.position(id).ok()?)
    }

    pub(super) fn storage(&self, id: DynComponentId) -> Option<&dyn ComponentStorage> {
        Some(self.slot(id)?.storage.as_ref())
    }

    fn slot_mut(&mut self, id: DynComponentId) -> Option<&mut DynComponent> {
        let at = self.position(id).ok()?;
        self.slots.get_mut(at)
    }

    #[cfg(feature = "std")]
    pub(super) fn collect_entity_components(
        &self,
        entity: Entity,
        out: &mut Vec<super::EntityComponentInfo>,
    ) {
        for slot in &self.slots {
            if slot.storage.contains_entity(entity) {
                let type_path = slot.storage.type_name();
                out.push(super::EntityComponentInfo {
                    key: ComponentKey::Dynamic(slot.id),
                    type_path,
                    short_name: super::short_type_name(type_path),
                });
            }
        }
    }

    /// Record a change of `id` on `entity`, if the type is watched.
    pub(super) fn record_change(
        &mut self,
        entity: Entity,
        id: DynComponentId,
        kind: ComponentChangeKind,
    ) {
        let Some(watch) = self.slot_mut(id).and_then(|slot| slot.watch.as_mut()) else {
            return;
        };
        watch.record_query_change(QueryDependencyCause::Component);
        watch.revision = watch.revision.wrapping_add(1);
        if !watch.entity_tracking {
            return;
        }
        if let Some(existing) = self
            .changes
            .iter_mut()
            .find(|existing| existing.entity == entity && existing.id == id)
        {
            existing.kind = existing.kind.merge(kind);
        } else {
            if self.changes.len() == self.changes.capacity() {
                self.changes
                    .try_reserve(1)
                    .expect("component change queue capacity exhausted");
            }
            self.changes.push(DynChange { entity, id, kind });
        }
    }

    fn record_membership(&mut self, id: DynComponentId) {
        if let Some(watch) = self.slot_mut(id).and_then(|slot| slot.watch.as_mut()) {
            watch.membership_revision = watch.membership_revision.wrapping_add(1);
        }
    }

    pub(super) fn freeze_query_snapshots(&mut self) -> usize {
        for slot in &mut self.slots {
            if let Some(watch) = slot.watch.as_mut()
                && let Some(pending) = watch.query_pending.take()
            {
                watch.query_snapshot = Some(pending.merge(watch.query_snapshot));
            }
        }
        for (id, cause) in self.released_query_pending.drain(..) {
            if let Some(Some((_, existing))) = self
                .released_query_snapshot
                .iter_mut()
                .find(|entry| entry.is_some_and(|(eid, _)| eid == id))
            {
                *existing = cause.merge(Some(*existing));
            } else {
                self.released_query_snapshot.push(Some((id, cause)));
            }
        }
        self.released_query_snapshot.len()
    }

    pub(super) fn next_query_snapshot(
        &self,
        start: usize,
    ) -> Option<(DynComponentId, QueryDependencyCause)> {
        self.slots
            .get(start..)?
            .iter()
            .find_map(|slot| Some((slot.id, slot.watch.as_ref()?.query_snapshot?)))
    }

    // A callback can release this type or one before it. Resume at the
    // first surviving successor, even when it has moved to an earlier slot.
    pub(super) fn finish_query_snapshot(&mut self, id: DynComponentId) -> usize {
        match self.position(id) {
            Ok(index) => {
                if let Some(watch) = &mut self.slots[index].watch {
                    watch.query_snapshot = None;
                }
                index + 1
            }
            Err(next) => next,
        }
    }

    pub(super) fn released_query_snapshot(
        &self,
        index: usize,
    ) -> Option<(DynComponentId, QueryDependencyCause)> {
        self.released_query_snapshot.get(index).copied().flatten()
    }

    pub(super) fn clear_released_query_snapshot(&mut self, index: usize) {
        if let Some(entry) = self.released_query_snapshot.get_mut(index) {
            *entry = None;
        }
    }

    pub(super) fn finish_released_query_snapshots(&mut self) {
        if self.released_query_snapshot.iter().all(Option::is_none) {
            self.released_query_snapshot.clear();
        }
    }
}

impl World {
    /// Register a component type with no Rust type, whose rows are `S`
    /// values. `on_despawn` runs for each entity that loses a row by
    /// despawn or by [`Self::release_dynamic_component`].
    pub fn register_dynamic_component<S: 'static>(
        &mut self,
        on_despawn: Option<DynDespawnHook>,
    ) -> DynComponentId {
        let id = DynComponentId(self.dynamic.next_id);
        self.dynamic.next_id = self
            .dynamic
            .next_id
            .checked_add(1)
            .expect("dynamic component ids exhausted");
        self.dynamic.slots.push(DynComponent {
            id,
            storage: Box::new(SparseSet::<S>::new()),
            watch: None,
            on_despawn,
        });
        id
    }

    /// Retire a dynamic type. Each entity that has a row loses it as by
    /// despawn: a watch records the removal and the despawn hook runs while
    /// the row can still be read. The id then names nothing; its pending
    /// change records stay to be drained, and the entities read as not
    /// having the type.
    pub fn release_dynamic_component(&mut self, id: DynComponentId) {
        let Some(slot) = self.dynamic.slot_mut(id) else {
            return;
        };
        let on_despawn = slot.on_despawn;
        while let Some(&entity) = self
            .dynamic
            .storage(id)
            .and_then(|storage| storage.entities().last())
        {
            self.dynamic.record_membership(id);
            self.dynamic
                .record_change(entity, id, ComponentChangeKind::Component);
            if let Some(hook) = on_despawn {
                hook(self, entity, id);
            }
            if let Some(slot) = self.dynamic.slot_mut(id) {
                slot.storage.remove_entity(entity);
            }
        }
        if let Ok(at) = self.dynamic.position(id) {
            let removed = self.dynamic.slots.remove(at);
            if let Some(watch) = removed.watch
                && let Some(cause) = watch
                    .query_pending
                    .map(|pending| pending.merge(watch.query_snapshot))
                    .or(watch.query_snapshot)
            {
                self.dynamic.released_query_pending.push((id, cause));
            }
        }
    }

    /// Give `entity` the row `value` of the dynamic type `id`, replacing
    /// any row it had. False when the entity is not alive or the type was
    /// released.
    pub fn insert_dynamic<S: 'static>(
        &mut self,
        entity: Entity,
        id: DynComponentId,
        value: S,
    ) -> bool {
        if !self.is_alive(entity) {
            return false;
        }
        let Some(storage) = self.dynamic_storage_mut::<S>(id) else {
            return false;
        };
        let added = !storage.contains(entity);
        storage.insert(entity, value);
        if added {
            self.dynamic.record_membership(id);
        }
        self.dynamic
            .record_change(entity, id, ComponentChangeKind::Component);
        true
    }

    /// Take `entity`'s row of the dynamic type `id`.
    pub fn remove_dynamic<S: 'static>(&mut self, entity: Entity, id: DynComponentId) -> Option<S> {
        let removed = self.dynamic_storage_mut::<S>(id)?.remove(entity)?;
        self.dynamic.record_membership(id);
        self.dynamic
            .record_change(entity, id, ComponentChangeKind::Component);
        Some(removed)
    }

    /// `entity`'s row of the dynamic type `id`.
    pub fn get_dynamic<S: 'static>(&self, entity: Entity, id: DynComponentId) -> Option<&S> {
        self.dynamic
            .storage(id)?
            .as_any()
            .downcast_ref::<SparseSet<S>>()
            .expect("dynamic component storage type")
            .get(entity)
    }

    /// `entity`'s row of the dynamic type `id`, to change: records a
    /// possible change, as [`Self::get_mut`] does for a native type.
    pub fn get_dynamic_mut<S: 'static>(
        &mut self,
        entity: Entity,
        id: DynComponentId,
    ) -> Option<&mut S> {
        self.dynamic
            .slot_mut(id)?
            .storage
            .contains_entity(entity)
            .then_some(())?;
        self.dynamic
            .record_change(entity, id, ComponentChangeKind::Component);
        self.dynamic_storage_mut::<S>(id)?.get_mut(entity)
    }

    fn dynamic_storage_mut<S: 'static>(&mut self, id: DynComponentId) -> Option<&mut SparseSet<S>> {
        Some(
            self.dynamic
                .slot_mut(id)?
                .storage
                .as_any_mut()
                .downcast_mut::<SparseSet<S>>()
                .expect("dynamic component storage type"),
        )
    }

    /// Track type-level writes of a dynamic component without entity records.
    pub(super) fn watch_dynamic_query_dependency(&mut self, id: DynComponentId) {
        let Some(slot) = self.dynamic.slot_mut(id) else {
            return;
        };
        slot.watch
            .get_or_insert_with(DynWatch::default)
            .query_tracking = true;
    }

    /// Begin recording changes of the dynamic type `id` per entity; its
    /// existing rows are queued, as for a native type.
    pub(super) fn watch_dynamic(&mut self, id: DynComponentId) {
        let Some(slot) = self.dynamic.slot_mut(id) else {
            return;
        };
        slot.watch
            .get_or_insert_with(DynWatch::default)
            .entity_tracking = true;
        let count = slot.storage.entities().len();
        for index in 0..count {
            let entity = self
                .dynamic
                .storage(id)
                .expect("watched storage")
                .entities()[index];
            self.dynamic
                .record_change(entity, id, ComponentChangeKind::Component);
        }
    }

    /// The membership revision of a watched dynamic type: it moves each
    /// time an entity gains or loses a row.
    #[cold]
    #[inline(never)]
    pub fn dynamic_membership_revision(&self, id: DynComponentId) -> u64 {
        self.dynamic
            .slot(id)
            .and_then(|slot| slot.watch.as_ref())
            .map_or(0, |watch| watch.membership_revision)
    }

    /// Record the loss of every dynamic row of `entity`, which is being
    /// despawned, and run the despawn hooks while the rows can be read.
    pub(super) fn despawn_dynamic(&mut self, entity: Entity) {
        let end = self.dynamic.next_id;
        let mut at = 0;
        while let Some(slot) = self.dynamic.slots.get(at) {
            let id = slot.id;
            if id.0 >= end {
                break;
            }
            at += 1;
            if !slot.storage.contains_entity(entity) {
                continue;
            }
            let on_despawn = slot.on_despawn;
            self.dynamic.record_membership(id);
            self.dynamic
                .record_change(entity, id, ComponentChangeKind::Component);
            if let Some(hook) = on_despawn {
                hook(self, entity, id);
                at = self.dynamic.slots.partition_point(|s| s.id <= id);
            }
        }
        for slot in &mut self.dynamic.slots {
            slot.storage.remove_entity(entity);
        }
    }
}
