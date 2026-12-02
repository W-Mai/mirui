use super::slots::SlotAccess;
use alloc::vec::Vec;
use core::any::{Any, TypeId};

use super::{
    AnimSlot, AnimValue, Animatable, EntityTransitions, MotionPolicy, Transition,
    TransitionOverride,
};
use crate::anim::{DeltaTimeMs, Motion, Spring};
use crate::core::reactive::active_transition_override;
use crate::ecs::{Component, Entity, System, SystemSlot, World, world::ComponentChangeKind};
use crate::types::{Fixed, Fixed64};
use crate::ui::property::{PropertyChange, invalidate_for_change};

const PROGRESS_END: Fixed = Fixed::from_int(100);

fn effective_transition(world: &World, declared: Option<Transition>) -> Transition {
    if world.resource::<MotionPolicy>() == Some(&MotionPolicy::Reduced) {
        return Transition::immediate();
    }
    match active_transition_override() {
        TransitionOverride::Inherit => declared.unwrap_or_else(Transition::immediate),
        TransitionOverride::Suppress => Transition::immediate(),
        TransitionOverride::Override(transition) => transition,
    }
}

#[derive(Clone, Copy)]
struct Driver {
    motion: Motion,
    just_started: bool,
}

impl Driver {
    fn new(transition: Transition, from: Fixed, to: Fixed) -> Self {
        Self {
            motion: transition.motion(from, to),
            just_started: true,
        }
    }

    fn progress(transition: Transition) -> Self {
        Self::new(transition, Fixed::ZERO, PROGRESS_END)
    }

    fn tick(&mut self, dt: u16) -> bool {
        let dt = if core::mem::take(&mut self.just_started) {
            dt.min(16)
        } else {
            dt
        };
        self.motion.tick(dt);
        self.motion.is_done()
    }

    fn reverse_progress(&mut self, transition: Transition) -> bool {
        let (Motion::Spring(old), Some(config)) = (self.motion, transition.as_spring()) else {
            return false;
        };
        let mut spring = Spring::preset(Fixed::ZERO, PROGRESS_END, config);
        spring.integrated_position = Fixed64::from_fixed(PROGRESS_END) - old.precise_position();
        spring.integrated_velocity = Fixed64::ZERO - old.precise_velocity();
        spring.position = spring.integrated_position.to_fixed();
        spring.velocity = spring.integrated_velocity.to_fixed();
        self.motion = Motion::Spring(spring);
        true
    }
}

fn scaled(value: Fixed) -> Fixed {
    Fixed::from_bits(value.to_bits().saturating_mul(100))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Units {
    Scalar,
    Scale,
    Progress,
}

impl Units {
    fn for_slot(slot: AnimSlot, from: AnimValue, to: AnimValue) -> Self {
        match (slot, from, to) {
            (AnimSlot::ScaleX | AnimSlot::ScaleY, AnimValue::Fixed(a), AnimValue::Fixed(b))
                if scaled(a).to_bits() / 100 == a.to_bits()
                    && scaled(b).to_bits() / 100 == b.to_bits() =>
            {
                Self::Scale
            }
            (AnimSlot::ScaleX | AnimSlot::ScaleY, ..) => Self::Progress,
            (_, AnimValue::Fixed(_), _) => Self::Scalar,
            _ => Self::Progress,
        }
    }

    fn encode(self, value: Fixed) -> Fixed {
        if self == Self::Scale {
            scaled(value)
        } else {
            value
        }
    }

    fn decode(self, value: Fixed) -> Fixed {
        if self == Self::Scale {
            value / PROGRESS_END
        } else {
            value
        }
    }
}

#[derive(Clone, Copy)]
struct StyleTrack {
    entity: Entity,
    slot: AnimSlot,
    from: AnimValue,
    authored_target: AnimValue,
    transition: Transition,
    units: Units,
    driver: Driver,
}

impl StyleTrack {
    fn new(
        entity: Entity,
        slot: AnimSlot,
        from: AnimValue,
        target: AnimValue,
        transition: Transition,
    ) -> Self {
        let units = Units::for_slot(slot, from, target);
        let driver = match (units, from, target) {
            (Units::Scalar | Units::Scale, AnimValue::Fixed(a), AnimValue::Fixed(b)) => {
                Driver::new(transition, units.encode(a), units.encode(b))
            }
            _ => Driver::progress(transition),
        };
        Self {
            entity,
            slot,
            from,
            authored_target: target,
            transition,
            units,
            driver,
        }
    }

    fn retarget(
        &mut self,
        world: &World,
        from: AnimValue,
        target: AnimValue,
        transition: Transition,
    ) {
        let units = Units::for_slot(self.slot, from, target);
        if units != Units::Progress && units == self.units {
            if let AnimValue::Fixed(value) = target {
                transition.retarget(&mut self.driver.motion, units.encode(value));
            }
        } else if self.units == Units::Progress
            && units == Units::Progress
            && target == self.from
            && self.driver.reverse_progress(transition)
        {
            self.from = self.authored_target;
        } else {
            let from = match from {
                AnimValue::Color(Some(crate::ui::theme::ThemedColor::Raw(_))) => from,
                AnimValue::Color(_) => from.lerp(self.authored_target, Fixed::ZERO, world),
                _ => from,
            };
            let just_started = self.driver.just_started;
            *self = Self::new(self.entity, self.slot, from, target, transition);
            self.driver.just_started = just_started;
        }
        self.authored_target = target;
        self.transition = transition;
    }

    fn presented(&self, world: &World) -> AnimValue {
        let value = self.driver.motion.value();
        match self.units {
            Units::Progress => self
                .from
                .lerp(self.authored_target, value / PROGRESS_END, world),
            units => AnimValue::Fixed(units.decode(value)),
        }
    }

    fn apply(self, world: &mut World, done: bool) {
        let value = if done {
            self.authored_target
        } else {
            self.presented(world)
        };
        self.slot.present(world, self.entity, value);
    }
}

#[derive(Clone, Copy)]
enum Step {
    Tick(u16),
    Snap,
    Retire,
}

#[derive(Clone, Copy)]
struct CustomTrack {
    entity: Entity,
    component: TypeId,
    slot_id: u16,
    index: usize,
    step: fn(&mut World, Entity, usize, Step) -> bool,
}

type ReadField<C, V> = fn(&C) -> &V;
type WriteField<C, V> = fn(&mut C) -> &mut V;
type Field<C, V> = (ReadField<C, V>, WriteField<C, V>);

#[derive(Clone, Copy)]
struct FieldTrack<C, V> {
    project: Field<C, V>,
    change: PropertyChange,
    from: V,
    target: V,
    transition: Transition,
    units: Units,
    driver: Driver,
}

// Typed payloads share one allocation per field type. The main pool stores
// only copyable indices and static functions, with no per-track allocation.
struct FieldTracks<C, V>(Vec<Option<FieldTrack<C, V>>>);

impl<C: Component, V: Animatable> FieldTrack<C, V> {
    fn new(
        project: Field<C, V>,
        change: PropertyChange,
        from: V,
        target: V,
        transition: Transition,
    ) -> Self {
        let mut units = Units::Progress;
        let mut driver = Driver::progress(transition);
        if let (Some(&a), Some(&b)) = (
            (&from as &dyn Any).downcast_ref::<Fixed>(),
            (&target as &dyn Any).downcast_ref::<Fixed>(),
        ) {
            units = if (i64::from(a.to_bits()) - i64::from(b.to_bits())).abs()
                <= i64::from(Fixed::ONE.to_bits())
                && scaled(a).to_bits() / 100 == a.to_bits()
                && scaled(b).to_bits() / 100 == b.to_bits()
            {
                Units::Scale
            } else {
                Units::Scalar
            };
            driver = Driver::new(transition, units.encode(a), units.encode(b));
        }
        Self {
            project,
            change,
            from,
            target,
            transition,
            units,
            driver,
        }
    }

    fn presented(&self) -> V {
        let value = self.driver.motion.value();
        if self.units == Units::Progress {
            return V::lerp(self.from, self.target, value / PROGRESS_END);
        }
        let mut result = self.target;
        *(&mut result as &mut dyn Any)
            .downcast_mut::<Fixed>()
            .expect("scalar field") = self.units.decode(value);
        result
    }

    fn step(world: &mut World, entity: Entity, index: usize, step: Step) -> bool {
        let entries = &mut world
            .resource_mut::<FieldTracks<C, V>>()
            .expect("field tracks")
            .0;
        let entry = &mut entries[index];
        let track = entry.as_mut().expect("active field track");
        let done = match step {
            Step::Tick(dt) => track.driver.tick(dt),
            Step::Snap | Step::Retire => true,
        };
        let value = if done {
            track.target
        } else {
            track.presented()
        };
        let (project, change) = (track.project, track.change);
        if matches!(step, Step::Retire) {
            *entry = None;
            return true;
        }
        let live = write_field(world, entity, project, value, change);
        if done || !live {
            world
                .resource_mut::<FieldTracks<C, V>>()
                .expect("field tracks")
                .0[index] = None;
        }
        done || !live
    }
}

fn field_change_kind(change: PropertyChange) -> ComponentChangeKind {
    match change {
        PropertyChange::Layout => ComponentChangeKind::Layout,
        PropertyChange::Transform => ComponentChangeKind::Transform,
        PropertyChange::Unchanged | PropertyChange::Visual => ComponentChangeKind::Visual,
    }
}

fn write_field<C: Component, V: Animatable>(
    world: &mut World,
    entity: Entity,
    project: Field<C, V>,
    value: V,
    change: PropertyChange,
) -> bool {
    let (read, write) = project;
    let Some(component) = world.get::<C>(entity) else {
        return false;
    };
    if *read(component) != value {
        let component = world
            .get_mut_with_change::<C>(entity, field_change_kind(change))
            .expect("live animated component");
        *write(component) = value;
        invalidate_for_change(world, entity, change);
    }
    true
}

/// Identity for an active presentation projection. IDs are local to a World.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectionId(u64);

/// An active normalized projection. The owner stores its typed endpoints and
/// applies each progress sample through a static callback.
#[derive(Clone, Copy)]
pub struct ProjectionTrack {
    id: ProjectionId,
    owner: Option<Entity>,
    driver: Driver,
    sample: fn(&mut World, ProjectionId, Fixed, bool),
}

/// Shared presentation tracks. Vector capacity is retained when tracks finish.
#[derive(Default)]
pub struct PropertyAnimationPool {
    style_tracks: Vec<StyleTrack>,
    custom_tracks: Vec<CustomTrack>,
    projections: Vec<ProjectionTrack>,
    next_projection: u64,
}

impl PropertyAnimationPool {
    pub(crate) fn system() -> System {
        System::new(
            "property_animation",
            SystemSlot::Animation.priority(),
            |world| {
                Self::advance(world);
                Ok(())
            },
        )
    }

    pub(crate) fn snap_reduced(world: &mut World) {
        debug_assert_eq!(
            world.resource::<MotionPolicy>(),
            Some(&MotionPolicy::Reduced)
        );
        Self::advance(world);
    }

    fn advance(world: &mut World) {
        if world.resource::<Self>().is_none_or(Self::is_idle) {
            return;
        }
        let dt = world.resource::<DeltaTimeMs>().map_or(16, |dt| dt.0);
        let reduced = world.resource::<MotionPolicy>() == Some(&MotionPolicy::Reduced);
        world.with_resource_box::<Self, _>(|pool, world| {
            pool.style_tracks.retain_mut(|track| {
                if track.slot.read(world, track.entity).is_none() {
                    return false;
                }
                let done = reduced || track.driver.tick(dt);
                track.apply(world, done);
                !done
            });
            pool.custom_tracks.retain(|track| {
                !(track.step)(
                    world,
                    track.entity,
                    track.index,
                    if reduced { Step::Snap } else { Step::Tick(dt) },
                )
            });
        });
        Self::advance_projections(world, dt, reduced);
    }

    fn is_idle(&self) -> bool {
        self.style_tracks.is_empty() && self.custom_tracks.is_empty() && self.projections.is_empty()
    }

    pub fn has_tracks_for(&self, entity: Entity) -> bool {
        self.style_tracks.iter().any(|track| track.entity == entity)
            || self
                .custom_tracks
                .iter()
                .any(|track| track.entity == entity)
            || self
                .projections
                .iter()
                .any(|track| track.owner == Some(entity))
    }

    pub fn effective_target_for(
        world: &World,
        entity: Entity,
        slot: AnimSlot,
    ) -> Option<AnimValue> {
        world
            .resource::<Self>()
            .and_then(|pool| {
                pool.style_tracks
                    .iter()
                    .find(|track| (track.entity, track.slot) == (entity, slot))
                    .map(|track| track.authored_target)
            })
            .or_else(|| slot.read(world, entity))
    }

    pub(crate) fn reconcile_slot(
        world: &mut World,
        entity: Entity,
        slot: AnimSlot,
        target: AnimValue,
        initial: bool,
    ) {
        if initial {
            let change = Self::snap_style_slot(world, entity, slot, target);
            invalidate_for_change(world, entity, change);
        } else if Self::effective_target_for(world, entity, slot) != Some(slot.clamp_value(target))
        {
            Self::set_style_slot(world, entity, slot, target);
        }
    }

    pub(crate) fn snap_style_slot(
        world: &mut World,
        entity: Entity,
        slot: AnimSlot,
        target: AnimValue,
    ) -> PropertyChange {
        let target = slot.clamp_value(target);
        if let Some(pool) = world.resource_mut::<Self>() {
            pool.style_tracks
                .retain(|track| (track.entity, track.slot) != (entity, slot));
        }
        slot.write(world, entity, target)
    }

    /// Apply an authored slot value, consulting the current transaction and
    /// entity declaration layers. Transform slots start from the default state
    /// when it is absent. Other slots require their backing component.
    pub fn set_style_slot(world: &mut World, entity: Entity, slot: AnimSlot, target: AnimValue) {
        let Some(from) = slot.read(world, entity) else {
            return;
        };
        if core::mem::discriminant(&from) != core::mem::discriminant(&target)
            || matches!(
                (slot, target),
                (AnimSlot::ButtonNormalColor, AnimValue::Color(None))
            )
        {
            return;
        }
        let target = slot.clamp_value(target);
        let declared = world
            .get::<EntityTransitions>(entity)
            .and_then(|layers| layers.get(slot));
        let transition = effective_transition(world, declared);
        let existing = world.resource::<Self>().and_then(|pool| {
            pool.style_tracks
                .iter()
                .enumerate()
                .find(|(_, track)| (track.entity, track.slot) == (entity, slot))
                .map(|(index, track)| (index, track.driver.just_started))
        });
        if transition.is_immediate()
            || !from.can_interpolate(target)
            || (from == target && existing.is_none_or(|(_, just_started)| just_started))
            || !crate::ui::retained::display_enabled(world, entity)
        {
            if let Some((index, _)) = existing {
                world
                    .resource_mut::<Self>()
                    .expect("animation pool")
                    .style_tracks
                    .remove(index);
            }
            slot.present(world, entity, target);
            return;
        }
        if let Some((index, _)) = existing {
            world.with_resource_box::<Self, _>(|pool, world| {
                let track = &mut pool.style_tracks[index];
                if track.authored_target != target || track.transition != transition {
                    track.retarget(world, from, target, transition);
                }
            });
        } else {
            Self::get_or_insert(world)
                .style_tracks
                .push(StyleTrack::new(entity, slot, from, target, transition));
        }
    }

    /// Animate a field through immutable and mutable static projections.
    /// The caller assigns a stable slot ID unique within the component and
    /// keeps its value type fixed.
    pub fn animate_field<C: Component, V: Animatable>(
        world: &mut World,
        entity: Entity,
        slot_id: u16,
        project: Field<C, V>,
        target: V,
        transition: Transition,
        change: PropertyChange,
    ) {
        let transition = effective_transition(world, Some(transition));
        let component = TypeId::of::<FieldTracks<C, V>>();
        let existing = world.resource::<Self>().and_then(|pool| {
            pool.custom_tracks
                .iter()
                .enumerate()
                .find_map(|(index, track)| {
                    ((track.entity, track.component, track.slot_id) == (entity, component, slot_id))
                        .then_some((index, track.index))
                })
        });
        let Some(component_value) = world.get::<C>(entity) else {
            Self::remove_custom(world, existing.map(|(index, _)| index));
            return;
        };
        let from = *project.0(component_value);
        let at_start = || {
            existing.is_none_or(|(_, index)| {
                world
                    .resource::<FieldTracks<C, V>>()
                    .expect("field tracks")
                    .0[index]
                    .as_ref()
                    .expect("active field track")
                    .driver
                    .just_started
            })
        };
        if transition.is_immediate()
            || (from == target && at_start())
            || !V::can_interpolate(from, target)
            || !crate::ui::retained::display_enabled(world, entity)
        {
            Self::remove_custom(world, existing.map(|(index, _)| index));
            write_field(world, entity, project, target, change);
            return;
        }
        let mut new = FieldTrack::new(project, change, from, target, transition);
        if let Some((_, index)) = existing {
            let track = world
                .resource_mut::<FieldTracks<C, V>>()
                .expect("field tracks")
                .0[index]
                .as_mut()
                .expect("active field track");
            if track.target != target || track.transition != transition {
                if track.units == new.units && new.units != Units::Progress {
                    let target = *(&target as &dyn Any)
                        .downcast_ref::<Fixed>()
                        .expect("scalar field");
                    new.driver = track.driver;
                    transition.retarget(&mut new.driver.motion, new.units.encode(target));
                } else {
                    new.driver.just_started = track.driver.just_started;
                    if track.units == Units::Progress
                        && new.units == Units::Progress
                        && target == track.from
                    {
                        let mut driver = track.driver;
                        if driver.reverse_progress(transition) {
                            new.driver = driver;
                            new.from = track.target;
                        }
                    }
                }
                *track = new;
            } else {
                track.project = project;
                track.change = change;
            }
        } else {
            if world.resource::<FieldTracks<C, V>>().is_none() {
                world.insert_resource(FieldTracks::<C, V>(Vec::new()));
            }
            let entries = &mut world
                .resource_mut::<FieldTracks<C, V>>()
                .expect("field tracks")
                .0;
            let index = if let Some(index) = entries.iter().position(Option::is_none) {
                entries[index] = Some(new);
                index
            } else {
                entries.push(Some(new));
                entries.len() - 1
            };
            Self::get_or_insert(world).custom_tracks.push(CustomTrack {
                entity,
                component,
                slot_id,
                index,
                step: FieldTrack::<C, V>::step,
            });
        }
    }

    fn remove_custom(world: &mut World, index: Option<usize>) {
        if let Some(index) = index {
            let track = world
                .resource_mut::<Self>()
                .expect("animation pool")
                .custom_tracks
                .remove(index);
            (track.step)(world, track.entity, track.index, Step::Retire);
        }
    }

    fn get_or_insert(world: &mut World) -> &mut Self {
        if world.resource::<Self>().is_none() {
            world.insert_resource(Self::default());
        }
        world.resource_mut::<Self>().expect("animation pool")
    }

    pub fn retire_entity(world: &mut World, entity: Entity) {
        world.with_resource_box::<Self, _>(|pool, world| {
            pool.style_tracks.retain(|track| track.entity != entity);
            pool.custom_tracks.retain(|track| {
                if track.entity != entity {
                    return true;
                }
                (track.step)(world, entity, track.index, Step::Retire);
                false
            });
            pool.projections.retain(|track| track.owner != Some(entity));
        });
    }

    pub fn snap_subtree(world: &mut World, root: Entity) {
        world.with_resource_box::<Self, _>(|pool, world| {
            pool.style_tracks.retain(|track| {
                if !crate::ui::branch::is_in_subtree(world, root, track.entity) {
                    return true;
                }
                track.apply(world, true);
                false
            });
            pool.custom_tracks.retain(|track| {
                if !crate::ui::branch::is_in_subtree(world, root, track.entity) {
                    return true;
                }
                (track.step)(world, track.entity, track.index, Step::Snap);
                false
            });
        });
        Self::sample_projections(world, |world, track| {
            track
                .owner
                .is_some_and(|entity| crate::ui::branch::is_in_subtree(world, root, entity))
                .then_some(true)
        });
    }

    /// Reserve an identity for a view-owned projection.
    pub fn new_projection_id(world: &mut World) -> ProjectionId {
        let pool = Self::get_or_insert(world);
        let id = ProjectionId(pool.next_projection);
        pool.next_projection = pool
            .next_projection
            .checked_add(1)
            .expect("projection IDs exhausted");
        id
    }

    /// Animate normalized progress for a projection with caller-owned endpoints.
    /// Reusing the ID restarts progress. Immediate transitions sample synchronously.
    pub fn animate_projection(
        world: &mut World,
        id: ProjectionId,
        owner: Option<Entity>,
        transition: Transition,
        sample: fn(&mut World, ProjectionId, Fixed, bool),
    ) {
        let transition = effective_transition(world, Some(transition));
        if transition.is_immediate()
            || owner.is_some_and(|entity| !crate::ui::retained::display_enabled(world, entity))
        {
            Self::retire_projection(world, id);
            sample(world, id, Fixed::ONE, true);
        } else {
            let pool = Self::get_or_insert(world);
            let entries = &mut pool.projections;
            let track = ProjectionTrack {
                id,
                owner,
                driver: Driver::progress(transition),
                sample,
            };
            match entries.binary_search_by_key(&id.0, |entry| entry.id.0) {
                Ok(index) => entries[index] = track,
                Err(index) => entries.insert(index, track),
            }
        }
    }

    pub fn retire_projection(world: &mut World, id: ProjectionId) {
        if let Some(pool) = world.resource_mut::<Self>() {
            pool.projections.retain(|track| track.id != id);
        }
    }

    fn advance_projections(world: &mut World, dt: u16, reduced: bool) {
        Self::sample_projections(world, |_, track| Some(reduced || track.driver.tick(dt)));
    }

    fn sample_projections(
        world: &mut World,
        step: impl Fn(&World, &mut ProjectionTrack) -> Option<bool>,
    ) {
        // Each ID is sampled at most once per pass. Callbacks may
        // retire other tracks or start new ones while publishing their values.
        let Some(pool) = world.resource::<Self>() else {
            return;
        };
        let end = pool.next_projection;
        let mut index = 0;
        while let Some(mut track) = world
            .resource::<Self>()
            .and_then(|pool| pool.projections.get(index))
            .copied()
        {
            if track.id.0 >= end {
                break;
            }
            let Some(done) = step(world, &mut track) else {
                index += 1;
                continue;
            };
            let entries = &mut world
                .resource_mut::<Self>()
                .expect("animation pool")
                .projections;
            if done {
                entries.remove(index);
            } else {
                entries[index] = track;
            }
            let progress = if done {
                Fixed::ONE
            } else {
                track.driver.motion.value() / PROGRESS_END
            };
            (track.sample)(world, track.id, progress, done);
            index = world.resource::<Self>().map_or(0, |pool| {
                pool.projections
                    .partition_point(|entry| entry.id.0 <= track.id.0)
            });
        }
    }
}

#[cfg(test)]
mod tests;
