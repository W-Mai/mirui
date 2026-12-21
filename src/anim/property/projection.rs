use alloc::{rc::Rc, vec::Vec};
use core::{cell::RefCell, marker::PhantomData};

use super::pool::{ProjectionId, ProjectionTracks, Step, ValueTrack, effective_transition};
use super::{Animatable, PropertyAnimationPool, Transition};
use crate::core::reactive::{self, BindingRole, EffectId, SourceKey};
use crate::ecs::{Entity, World};

/// A copyable reference to a value presented by a composition's animation.
///
/// Read it from a reactive binding in the App that mounted it.
pub struct AnimatedValue<T: Animatable> {
    id: ProjectionId,
    source: SourceKey,
    value: PhantomData<fn() -> T>,
}

impl<T: Animatable> Copy for AnimatedValue<T> {}

impl<T: Animatable> Clone for AnimatedValue<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Animatable> core::fmt::Debug for AnimatedValue<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AnimatedValue")
            .field("id", &self.id)
            .field("source", &self.source)
            .finish()
    }
}

impl<T: Animatable> PartialEq for AnimatedValue<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.source) == (other.id, other.source)
    }
}

impl<T: Animatable> Eq for AnimatedValue<T> {}

impl<T: Animatable> AnimatedValue<T> {
    /// Return the presented value and subscribe the current reactive binding.
    ///
    /// Panics when read outside its App's binding scope or after retirement.
    pub fn get(self) -> T {
        reactive::with_world(|world| self.try_get_in(world))
            .flatten()
            .expect("animated value requires a live App binding scope")
    }

    #[doc(hidden)]
    pub fn try_get_in(self, world: &World) -> Option<T> {
        if !reactive::projection_source_belongs_to(self.source, world.id()) {
            return None;
        }
        let values = world.resource::<ProjectionValues<T>>()?.0.borrow();
        let slot = values
            .get(self.id.1)?
            .as_ref()
            .filter(|slot| slot.id == self.id)?;
        let value = slot.presented?;
        reactive::track_projection(self.source);
        Some(value)
    }
}

struct ProjectionValue<T> {
    id: ProjectionId,
    source: SourceKey,
    presented: Option<T>,
    motion: Option<ValueTrack<T>>,
}

type ValueSlots<T> = Rc<RefCell<Vec<Option<ProjectionValue<T>>>>>;

struct ProjectionValues<T>(ValueSlots<T>);

struct ProjectionGuard<T> {
    id: ProjectionId,
    source: SourceKey,
    values: ValueSlots<T>,
    tracks: ProjectionTracks,
}

impl<T> Drop for ProjectionGuard<T> {
    fn drop(&mut self) {
        self.tracks.retire(self.id);
        self.values.borrow_mut()[self.id.1] = None;
        reactive::retire_projection_source(self.source);
    }
}

pub(crate) fn mount<T: Animatable>(
    world: &mut World,
    owner: Entity,
    transition: Transition,
    getter: impl Fn() -> T + 'static,
) -> (AnimatedValue<T>, EffectId) {
    mount_projection(world, owner, transition, move || Some(getter()))
}

/// Register a view-owned projection whose getter can skip invalid samples.
#[doc(hidden)]
pub fn mount_projection<T: Animatable>(
    world: &mut World,
    owner: Entity,
    transition: Transition,
    getter: impl Fn() -> Option<T> + 'static,
) -> (AnimatedValue<T>, EffectId) {
    if world.resource::<ProjectionValues<T>>().is_none() {
        world.insert_resource(ProjectionValues::<T>(Rc::default()));
    }
    let values = Rc::clone(&world.resource::<ProjectionValues<T>>().unwrap().0);
    let mut slots = values.borrow_mut();
    let index = slots
        .iter()
        .position(Option::is_none)
        .unwrap_or(slots.len());
    let (id, tracks) = PropertyAnimationPool::register_projection(world, index);
    let source = reactive::new_projection_source(world.id());
    let slot = Some(ProjectionValue {
        id,
        source,
        presented: None,
        motion: None,
    });
    if index == slots.len() {
        slots.push(slot);
    } else {
        slots[index] = slot;
    }
    drop(slots);
    let guard = ProjectionGuard {
        id,
        source,
        values,
        tracks,
    };
    let handle = AnimatedValue {
        id,
        source,
        value: PhantomData,
    };
    let effect = reactive::with_world_scope(world, || {
        crate::ui::bindings::register_display_effect(owner, BindingRole::Display, move || {
            let guard = &guard;
            let Some(target) = getter() else { return };
            let owner = reactive::current_effect_entity();
            reactive::with_world(|world| retarget(world, owner, guard, transition, target));
        })
    });
    (handle, effect)
}

fn retarget<T: Animatable>(
    world: &mut World,
    owner: Entity,
    guard: &ProjectionGuard<T>,
    declared: Transition,
    target: T,
) {
    let transition = effective_transition(world, Some(declared));
    let mut slots = guard.values.borrow_mut();
    let slot = slots[guard.id.1].as_mut().unwrap();
    let Some(from) = slot.presented else {
        slot.presented = Some(target);
        return;
    };
    if transition.is_immediate()
        || (from == target && slot.motion.as_ref().is_none_or(ValueTrack::at_start))
        || !T::can_interpolate(from, target)
    {
        slot.motion = None;
        let changed = slot
            .presented
            .replace(target)
            .is_some_and(|old| old != target);
        let source = slot.source;
        guard.tracks.retire(guard.id);
        drop(slots);
        if changed {
            reactive::publish_projection(source);
        }
        return;
    }
    if let Some(motion) = &mut slot.motion {
        motion.retarget(from, target, transition);
    } else {
        slot.motion = Some(ValueTrack::new(from, target, transition));
        guard.tracks.start(guard.id, owner, sample::<T>);
    }
}

fn sample<T: Animatable>(world: &mut World, id: ProjectionId, step: Step) -> bool {
    let mut slots = world
        .resource::<ProjectionValues<T>>()
        .unwrap()
        .0
        .borrow_mut();
    let slot = slots[id.1].as_mut().unwrap();
    if matches!(step, Step::Retire) {
        slot.motion = None;
        return true;
    }
    let motion = slot.motion.as_mut().expect("active projection motion");
    let (value, done) = motion.sample(step);
    if done {
        slot.motion = None;
    }
    let changed = slot.presented.replace(value) != Some(value);
    let source = slot.source;
    drop(slots);
    if changed {
        reactive::publish_projection(source);
    }
    done
}

#[cfg(test)]
#[path = "../../../tests/unit/anim/property/projection.rs"]
mod tests;
