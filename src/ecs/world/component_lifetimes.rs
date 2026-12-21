use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::any::TypeId;

use crate::ecs::Entity;

#[derive(Clone, Copy)]
struct Instance {
    entity: Entity,
    kind_index: u16,
    generation: u64,
}

impl Instance {
    fn key(&self) -> (u32, u32, u16) {
        (self.entity.id, self.entity.generation, self.kind_index)
    }
}

struct PendingAttachment {
    entity: Entity,
    settled: bool,
}

#[derive(Default)]
pub(super) struct ComponentLifetimes {
    kinds: Vec<TypeId>,
    instances: Vec<Instance>,
    pending: VecDeque<PendingAttachment>,
    next: u64,
}

impl ComponentLifetimes {
    pub(super) fn watch(&mut self, kind: TypeId) -> bool {
        if self.kinds.contains(&kind) {
            return false;
        }
        self.kinds.push(kind);
        true
    }

    fn kind_index(&self, kind: TypeId) -> Option<u16> {
        let index = self.kinds.iter().position(|&watched| watched == kind)?;
        u16::try_from(index).ok()
    }

    pub(super) fn replace(&mut self, entity: Entity, kind: TypeId) {
        let Some(kind_index) = self.kind_index(kind) else {
            return;
        };
        let Some(generation) = self.next.checked_add(1) else {
            self.remove(entity, kind);
            crate::warn!("component attachment identity exhausted");
            return;
        };
        self.next = generation;
        let instance = Instance {
            entity,
            kind_index,
            generation,
        };
        match self.locate(entity, kind_index) {
            Ok(index) => self.instances[index] = instance,
            Err(index) => self.instances.insert(index, instance),
        }
        self.enqueue(entity);
    }

    pub(super) fn enqueue(&mut self, entity: Entity) {
        if let Some(change) = self
            .pending
            .iter_mut()
            .rev()
            .find(|change| change.entity == entity)
        {
            change.settled = false;
        } else {
            self.pending.push_back(PendingAttachment {
                entity,
                settled: false,
            });
        }
    }

    pub(super) fn acknowledge(&mut self, entity: Entity) {
        if let Some(change) = self
            .pending
            .iter_mut()
            .rev()
            .find(|change| change.entity == entity)
        {
            change.settled = true;
        }
    }

    pub(super) fn remove(&mut self, entity: Entity, kind: TypeId) {
        if let Some(kind_index) = self.kind_index(kind)
            && let Ok(index) = self.locate(entity, kind_index)
        {
            self.instances.remove(index);
            self.enqueue(entity);
        }
    }

    pub(super) fn despawn(&mut self, entity: Entity) {
        self.instances.retain(|instance| instance.entity != entity);
        self.enqueue(entity);
    }

    pub(super) fn generation(&self, entity: Entity, kind: TypeId) -> Option<u64> {
        let kind_index = self.kind_index(kind)?;
        self.locate(entity, kind_index)
            .ok()
            .map(|index| self.instances[index].generation)
    }

    fn locate(&self, entity: Entity, kind_index: u16) -> Result<usize, usize> {
        self.instances
            .binary_search_by_key(&(entity.id, entity.generation, kind_index), Instance::key)
    }

    pub(super) fn next_pending(&mut self) -> Option<(Entity, bool)> {
        let change = self.pending.pop_front()?;
        Some((change.entity, change.settled))
    }

    pub(super) fn pending_len(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ecs/world/component_lifetimes.rs"]
mod tests;
