//! Typed input snapshots for component fields that must change together.
//! Only participating fields are staged. A subscription keeps its requested
//! value across bound changes, even while the displayed value is clamped.

use super::{PropertyChange, invalidate_for_change};
use crate::ecs::{Component, Entity, World};
use alloc::vec::Vec;

#[doc(hidden)]
pub trait Constrained: Component {
    type Inputs: Copy;
    const EMPTY: Self::Inputs;

    fn reconcile(&mut self, inputs: &mut Self::Inputs, mounting: bool) -> PropertyChange;
}

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum Request<T> {
    Current,
    Once(T),
    Bound(T),
}

impl<T: Copy> Request<T> {
    pub fn take(&mut self, current: T) -> T {
        match *self {
            Self::Bound(value) => value,
            Self::Current => current,
            Self::Once(value) => {
                *self = Self::Current;
                value
            }
        }
    }
}

struct Inputs<C: Constrained> {
    values: C::Inputs,
    queued: bool,
    bound: bool,
}

type Commit = fn(&mut World, Entity);
struct Pending(Vec<(Entity, Commit)>);

fn enqueue<C: Constrained>(world: &mut World, entity: Entity) {
    let entry: (Entity, Commit) = (entity, commit::<C>);
    if let Some(queue) = world.resource_mut::<Pending>() {
        queue.0.push(entry);
    } else {
        world.insert_resource(Pending(alloc::vec![entry]));
    }
}

// Mounts can be nested in a running effect. Finish only the new entity,
// leaving unrelated writes for the end of their reactive round.
#[doc(hidden)]
pub fn finish_properties(world: &mut World, entity: Entity) {
    while let Some(queue) = world.resource_mut::<Pending>() {
        if !matches!(queue.0.last(), Some((target, _)) if *target == entity) {
            break;
        }
        let (_, commit) = queue.0.pop().expect("checked last target");
        commit(world, entity);
    }
}

#[doc(hidden)]
pub fn property_checkpoint(world: &World) -> usize {
    world.resource::<Pending>().map_or(0, |p| p.0.len())
}

#[doc(hidden)]
pub fn finish_since(world: &mut World, start: usize) {
    while let Some(queue) = world.resource_mut::<Pending>() {
        if queue.0.len() <= start {
            break;
        }
        let (entity, commit) = queue.0.pop().expect("checked queue length");
        commit(world, entity);
    }
}

pub(crate) fn flush_properties(world: &mut World) {
    finish_since(world, 0);
}

fn commit<C: Constrained>(world: &mut World, entity: Entity) {
    let Some(inputs) = world.get_mut::<Inputs<C>>(entity) else {
        return;
    };
    if !inputs.queued {
        return;
    }
    inputs.queued = false;
    let mut values = inputs.values;
    let keep = inputs.bound;
    let Some(component) = world.get_mut::<C>(entity) else {
        world.remove::<Inputs<C>>(entity);
        return;
    };
    let change = component.reconcile(&mut values, false);
    if keep {
        world.get_mut::<Inputs<C>>(entity).unwrap().values = values;
    } else {
        world.remove::<Inputs<C>>(entity);
    }
    invalidate_for_change(world, entity, change);
}

pub(crate) fn initialize<C: Constrained>(world: &mut World, entity: Entity) {
    world.remove::<Inputs<C>>(entity);
    let mounting = !world.has::<crate::ui::Parent>(entity);
    let Some(component) = world.get_mut::<C>(entity) else {
        return;
    };
    let mut values = C::EMPTY;
    // Attachment sees valid data. If an authored target was clipped by
    // a temporary default, retain it until the initial bindings arrive.
    if component.reconcile(&mut values, mounting).changed() && mounting {
        world.insert(
            entity,
            Inputs::<C> {
                values,
                queued: true,
                bound: false,
            },
        );
        enqueue::<C>(world, entity);
    }
}

#[doc(hidden)]
pub struct ConstrainedField<C: Constrained, V> {
    write: fn(&mut C::Inputs, V, bool),
}

impl<C: Constrained, V: 'static> ConstrainedField<C, V> {
    pub const fn new(write: fn(&mut C::Inputs, V, bool)) -> Self {
        Self { write }
    }

    pub(crate) fn set(&self, world: &mut World, entity: Entity, value: V) -> PropertyChange {
        if !world.has::<C>(entity) {
            return PropertyChange::Unchanged;
        }
        commit::<C>(world, entity);
        let mut values = world
            .get::<Inputs<C>>(entity)
            .map_or(C::EMPTY, |i| i.values);
        (self.write)(&mut values, value, false);
        let change = world
            .get_mut::<C>(entity)
            .unwrap()
            .reconcile(&mut values, false);
        if let Some(inputs) = world.get_mut::<Inputs<C>>(entity) {
            inputs.values = values;
        }
        change
    }

    pub fn stage(&self, world: &mut World, entity: Entity, value: V, bound: bool) {
        if !world.has::<C>(entity) {
            return;
        }
        if let Some(inputs) = world.get_mut::<Inputs<C>>(entity) {
            (self.write)(&mut inputs.values, value, bound);
            inputs.bound |= bound;
            if inputs.queued {
                return;
            }
            inputs.queued = true;
        } else {
            let mut values = C::EMPTY;
            (self.write)(&mut values, value, bound);
            world.insert(
                entity,
                Inputs::<C> {
                    values,
                    queued: true,
                    bound,
                },
            );
        }
        enqueue::<C>(world, entity);
    }

    pub fn __mirui_prepare_field<F: Fn() -> V + 'static>(
        self,
        _field: &mut V,
        once: bool,
        read: F,
    ) -> impl FnOnce(&mut World, Entity) + use<C, V, F> {
        crate::ui::construction::prepare_direct_field(once, read, move |world, entity, value| {
            self.stage(world, entity, value, !once);
        })
    }
}
