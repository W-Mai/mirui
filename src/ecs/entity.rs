use alloc::vec::Vec;

#[mirui::native(scalar)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Entity {
    pub id: u32,
    pub generation: u32,
}

#[derive(Default)]
pub struct EntityAllocator {
    generations: Vec<u32>,
    free_ids: Vec<u32>,
    next_id: u32,
}

impl EntityAllocator {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) const fn allocated_slots(&self) -> u32 {
        self.next_id
    }

    pub(crate) fn live_count(&self) -> usize {
        self.next_id as usize - self.free_ids.len()
    }

    pub fn allocate(&mut self) -> Entity {
        if let Some(id) = self.free_ids.pop() {
            Entity {
                id,
                generation: self.generations[id as usize],
            }
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.generations.push(0);
            if self.free_ids.capacity() < self.generations.len() {
                self.free_ids
                    .reserve_exact(self.generations.capacity() - self.free_ids.len());
            }
            Entity { id, generation: 0 }
        }
    }

    pub fn deallocate(&mut self, entity: Entity) -> bool {
        if !self.retire(entity) {
            return false;
        }
        self.recycle(entity);
        true
    }

    pub(super) fn retire(&mut self, entity: Entity) -> bool {
        if !self.is_alive(entity) {
            return false;
        }
        self.generations[entity.id as usize] += 1;
        true
    }

    pub(super) fn recycle(&mut self, entity: Entity) {
        self.free_ids.push(entity.id);
    }

    pub fn is_alive(&self, entity: Entity) -> bool {
        (entity.id as usize) < self.generations.len()
            && self.generations[entity.id as usize] == entity.generation
    }
}
