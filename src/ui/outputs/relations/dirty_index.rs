use alloc::vec::Vec;

use crate::ecs::{Entity, SparseSet, World};
use crate::ui::Parent;
use crate::ui::dirty::{Dirty, VisualDirty};

#[derive(Default)]
pub(super) struct SourceDirtyIndex {
    entries: Vec<Entry>,
    revisions: Option<[u64; 7]>,
    available: bool,
    layout_unrelated: bool,
    visual_unrelated: bool,
    #[cfg(test)]
    pub(super) rebuilds: usize,
    #[cfg(test)]
    layout_scans: usize,
    #[cfg(test)]
    visual_scans: usize,
}

struct Entry {
    entity: Entity,
    dirty: bool,
    requested: bool,
}

impl SourceDirtyIndex {
    pub(super) fn begin(&mut self, world: &mut World, sources: impl Iterator<Item = Entity>) {
        for entry in &mut self.entries {
            entry.requested = false;
        }
        for entity in sources.filter(|&entity| world.is_alive(entity)) {
            match self
                .entries
                .binary_search_by_key(&key(entity), |entry| key(entry.entity))
            {
                Ok(index) => self.entries[index].requested = true,
                Err(index) => {
                    if self.entries.try_reserve(1).is_err() {
                        *self = Self::default();
                        return;
                    }
                    self.entries.insert(
                        index,
                        Entry {
                            entity,
                            dirty: false,
                            requested: true,
                        },
                    );
                    self.revisions = None;
                }
            }
        }
        let previous_len = self.entries.len();
        self.entries.retain(|entry| entry.requested);
        if self.entries.len() != previous_len {
            self.revisions = None;
        }
        if self.entries.is_empty() {
            *self = Self::default();
            return;
        }
        if !self.available {
            world.watch_component_revision::<Dirty>();
            world.watch_component_revision::<VisualDirty>();
            world.watch_component_revision::<Parent>();
            world.watch_component_revision::<crate::ui::Hidden>();
            world.watch_component_revision::<crate::ui::branch::CachedBranchVisibility>();
        }
        self.available = true;
    }

    pub(super) fn refresh(&mut self, world: &World) {
        if !self.available {
            return;
        }
        let revisions = [
            // Dirty is a presence-only marker. Repeated writes still notify
            // geometry consumers, but cannot change this membership summary.
            world.component_membership_revision::<Dirty>(),
            world.component_revision::<VisualDirty>(),
            world.component_revision::<Parent>(),
            world.component_revision::<crate::ui::Hidden>(),
            world.component_revision::<crate::ui::branch::CachedBranchVisibility>(),
            world.retirement_revision(),
            world.component_membership_revision::<VisualDirty>(),
        ];
        if self.revisions != Some(revisions) {
            let topology_changed = self
                .revisions
                .is_none_or(|previous| previous[2..6] != revisions[2..6]);
            let layout_changed = self
                .revisions
                .is_none_or(|previous| previous[0] != revisions[0] || topology_changed);
            let visual_changed = self
                .revisions
                .is_none_or(|previous| previous[6] != revisions[6] || topology_changed);
            #[cfg(test)]
            {
                self.rebuilds += 1;
            }
            for entry in &mut self.entries {
                entry.dirty = false;
            }
            let parents = world.storage::<Parent>();
            if layout_changed || !self.layout_unrelated {
                if layout_changed {
                    self.layout_unrelated = true;
                }
                #[cfg(test)]
                {
                    self.layout_scans += 1;
                }
                if let Some(storage) = world.storage::<Dirty>() {
                    for &entity in storage.entities() {
                        if self.layout_unrelated {
                            if !self.may_dirty_source(world, parents, entity) {
                                continue;
                            }
                            self.layout_unrelated = false;
                        }
                        self.mark(world, parents, entity, true, true);
                    }
                }
            }
            if visual_changed || !self.visual_unrelated {
                if visual_changed {
                    self.visual_unrelated = true;
                }
                #[cfg(test)]
                {
                    self.visual_scans += 1;
                }
                if let Some(storage) = world.storage::<VisualDirty>() {
                    for (entity, state) in storage.iter() {
                        if self.visual_unrelated {
                            if !self.may_dirty_source(world, parents, entity) {
                                continue;
                            }
                            self.visual_unrelated = false;
                        }
                        self.mark(
                            world,
                            parents,
                            entity,
                            state.content_pending() == VisualDirty::New,
                            state.parent_pending() == VisualDirty::New,
                        );
                    }
                }
            }
            self.revisions = Some(revisions);
        }
    }

    pub(super) fn get(&self, world: &World, source: Entity) -> bool {
        if !self.available {
            return super::source_is_dirty(world, source);
        }
        self.entries
            .binary_search_by_key(&key(source), |entry| key(entry.entity))
            .is_ok_and(|index| self.entries[index].dirty)
    }

    #[cfg(test)]
    fn is_dirty(&mut self, world: &World, source: Entity) -> bool {
        self.refresh(world);
        self.get(world, source)
    }

    fn mark(
        &mut self,
        world: &World,
        parents: Option<&SparseSet<Parent>>,
        mut entity: Entity,
        content: bool,
        ancestors: bool,
    ) {
        if (!content && !ancestors) || crate::ui::branch::is_hidden_in_tree(world, entity) {
            return;
        }
        for depth in 0..=world.live_entity_count() {
            if (depth == 0 && content) || (depth != 0 && ancestors) {
                if let Ok(index) = self
                    .entries
                    .binary_search_by_key(&key(entity), |entry| key(entry.entity))
                {
                    self.entries[index].dirty = true;
                }
            }
            if !ancestors {
                break;
            }
            let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
                break;
            };
            entity = parent.0;
        }
    }

    // Only revision-tracked authored visibility can prove a branch unrelated.
    // Derived visibility remains part of mark's live check.
    fn may_dirty_source(
        &self,
        world: &World,
        parents: Option<&SparseSet<Parent>>,
        mut entity: Entity,
    ) -> bool {
        let mut related = false;
        for _ in 0..=world.live_entity_count() {
            if crate::ui::branch::is_authored_hidden(world, entity) {
                return false;
            }
            related = related
                || self
                    .entries
                    .binary_search_by_key(&key(entity), |entry| key(entry.entity))
                    .is_ok();
            let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
                break;
            };
            entity = parent.0;
        }
        related
    }
}

fn key(entity: Entity) -> (u32, u32) {
    (entity.id, entity.generation)
}

#[cfg(test)]
#[path = "../../../../tests/unit/ui/outputs/relations/dirty_index.rs"]
mod tests;
