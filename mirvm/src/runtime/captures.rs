//! Values outliving a bytecode frame belong to the UI that captured them.
use super::{Children, Entity, ModuleId, Val, VmFieldStorage, VmRuntime, World};
use alloc::{boxed::Box, rc::Rc, vec::Vec};

#[derive(Default)]
struct DroppedValues(Vec<(ModuleId, Val)>);

pub(super) fn release(world: &mut World, module: ModuleId, values: &[Val]) {
    if values.is_empty() {
        return;
    }
    if let Some(rt) = world.resource_mut::<VmRuntime>() {
        for &value in values {
            rt.drop_value(module, value);
        }
    } else {
        if world.resource::<DroppedValues>().is_none() {
            world.insert_resource(DroppedValues::default());
        }
        let queue = world.resource_mut::<DroppedValues>().unwrap();
        queue.0.extend(values.iter().map(|&value| (module, value)));
    }
}

impl VmRuntime {
    /// Reclaim owned VM values queued by despawn hooks while
    /// this runtime was checked out of `world`.
    pub(crate) fn drain_dropped_values(&mut self, world: &mut World) {
        let Some(mut queued) = world
            .resource_mut::<DroppedValues>()
            .map(|q| core::mem::take(&mut q.0))
        else {
            return;
        };
        for (module, val) in queued.drain(..) {
            self.drop_value(module, val);
        }
        if let Some(slot) = world.resource_mut::<DroppedValues>() {
            if slot.0.is_empty() {
                slot.0 = queued;
            }
        }
    }
}

// The common case fits in a single ECS row. Only sibling roots need shared
// ownership, and only nested composes returning the same root need to join.
enum Captures {
    Owned(ModuleId, VmFieldStorage),
    Shared(Rc<Captures>),
    Joined(Box<(Captures, Captures)>),
}

impl Captures {
    fn attach(self, world: &mut World, entity: Entity) {
        let captures = match world.remove::<Self>(entity) {
            Some(previous) => Self::Joined(Box::new((previous, self))),
            None => self,
        };
        world.insert(entity, captures);
    }

    fn despawn(world: &mut World, entity: Entity) {
        if let Some(values) = world.remove::<Self>(entity) {
            values.release(world);
        }
    }

    fn release(self, world: &mut World) {
        match self {
            Self::Owned(module, values) => release(world, module, values.as_slice()),
            Self::Shared(group) => {
                if let Ok(last) = Rc::try_unwrap(group) {
                    last.release(world);
                }
            }
            Self::Joined(pair) => {
                pair.0.release(world);
                pair.1.release(world);
            }
        }
    }
}

/// One bit per forwarded slot in the bytecode's eight-slot argument array.
/// Keep only the mask across a recursive mount, without copying the values.
pub(crate) struct PendingCaptures {
    module: ModuleId,
    parent: Entity,
    before: usize,
    mask: u8,
}

impl VmRuntime {
    /// Take ownership before calling any nested compose. A handle forwarded
    /// again in the subtree is then borrowed from the outer owner.
    pub(crate) fn claim_captures(
        &mut self,
        world: &World,
        module: ModuleId,
        parent: Entity,
        slots: &[Val],
    ) -> Option<PendingCaptures> {
        let mut mask = 0;
        for (index, &slot) in slots.iter().enumerate() {
            let moved = self.take_scoped_value(slot);
            if moved && crate::handles::decode(slot).is_some() {
                mask |= 1 << index;
            }
        }
        (mask != 0).then(|| PendingCaptures {
            module,
            parent,
            before: world.get::<Children>(parent).map_or(0, |c| c.0.len()),
            mask,
        })
    }
}

impl PendingCaptures {
    #[inline(never)]
    pub(crate) fn finish(
        self,
        rt: &mut VmRuntime,
        world: &mut World,
        root: Option<Entity>,
        slots: &[Val; 8],
    ) {
        let Self {
            module,
            parent,
            before,
            mask,
        } = self;
        let selected = slots
            .iter()
            .enumerate()
            .filter_map(|(index, &slot)| (mask & (1 << index) != 0).then_some(slot));
        let Some(root) = root.filter(|&root| world.is_alive(root)) else {
            for value in selected {
                rt.drop_value(module, value);
            }
            return;
        };
        let storage = VmFieldStorage::from_values(mask.count_ones() as u8, selected);
        let values = Captures::Owned(module, storage);
        world.register_component_despawn_hook::<Captures>(Captures::despawn);
        let end = world.get::<Children>(parent).map_or(0, |c| c.0.len());
        if end <= before + 1 {
            values.attach(world, root);
        } else {
            let shared = Rc::new(values);
            for i in before..end {
                let child = world.get::<Children>(parent).unwrap().0[i];
                Captures::Shared(shared.clone()).attach(world, child);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/runtime/captures.rs"]
mod tests;
