use super::presence::{ExitCompletion, Exiting, begin_enter};
use super::slots::SlotAccess;
use alloc::{rc::Rc, vec::Vec};
use core::{
    any::{Any, TypeId},
    cell::RefCell,
};

use super::{
    AnimSlot, AnimValue, Animatable, EntityTransitions, MotionPolicy, Transition,
    TransitionOverride,
};
use crate::anim::{DeltaTimeMs, Motion, Spring};
use crate::core::reactive::{TransitionOverrideGuard, active_transition_override};
use crate::ecs::{Component, Entity, System, SystemSlot, World, world::ComponentChangeKind};
use crate::types::{Fixed, Fixed64};
use crate::ui::property::{PropertyChange, invalidate_for_change};

const PROGRESS_END: Fixed = Fixed::from_int(100);

pub(super) fn effective_transition(world: &World, declared: Option<Transition>) -> Transition {
    if world.resource::<MotionPolicy>() == Some(&MotionPolicy::Reduced) {
        return Transition::immediate();
    }
    match active_transition_override() {
        TransitionOverride::Inherit => declared.unwrap_or_else(Transition::immediate),
        TransitionOverride::Suppress => Transition::immediate(),
        TransitionOverride::Override(transition, _) => transition,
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
    exiting: bool,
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
            exiting: false,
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
pub(super) enum Step {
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
    value: ValueTrack<V>,
}

// Typed payloads share one allocation per field type. The main pool stores
// only copyable indices and static functions, with no per-track allocation.
struct FieldTracks<C, V>(Vec<Option<FieldTrack<C, V>>>);

#[derive(Clone, Copy)]
pub(super) struct ValueTrack<V> {
    from: V,
    target: V,
    transition: Transition,
    units: Units,
    driver: Driver,
}

impl<V: Animatable> ValueTrack<V> {
    pub(super) fn new(from: V, target: V, transition: Transition) -> Self {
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

    pub(super) fn retarget(&mut self, from: V, target: V, transition: Transition) {
        if self.target != target || self.transition != transition {
            let mut new = Self::new(from, target, transition);
            if new.units != Units::Progress {
                let target = *(&target as &dyn Any)
                    .downcast_ref::<Fixed>()
                    .expect("scalar field");
                if self.units == new.units {
                    new.driver = self.driver;
                    transition.retarget(&mut new.driver.motion, new.units.encode(target));
                } else {
                    new.driver.just_started = self.driver.just_started;
                    if let (Motion::Spring(old), Motion::Spring(spring)) =
                        (self.driver.motion, &mut new.driver.motion)
                    {
                        let convert = |value: Fixed64| {
                            if new.units == Units::Scale {
                                value * 100
                            } else {
                                value / 100
                            }
                        };
                        spring.integrated_position = convert(old.precise_position());
                        spring.integrated_velocity = convert(old.precise_velocity());
                        spring.position = spring.integrated_position.to_fixed();
                        spring.velocity = spring.integrated_velocity.to_fixed();
                    }
                }
            } else {
                new.driver.just_started = self.driver.just_started;
                if target == self.from {
                    let mut driver = self.driver;
                    if driver.reverse_progress(transition) {
                        new.driver = driver;
                        new.from = self.target;
                    }
                }
            }
            *self = new;
        }
    }
    pub(super) fn at_start(&self) -> bool {
        self.driver.just_started
    }

    pub(super) fn sample(&mut self, step: Step) -> (V, bool) {
        let done = match step {
            Step::Tick(dt) => self.driver.tick(dt),
            Step::Snap | Step::Retire => true,
        };
        (if done { self.target } else { self.presented() }, done)
    }
}

impl<C: Component, V: Animatable> FieldTrack<C, V> {
    fn step(world: &mut World, entity: Entity, index: usize, step: Step) -> bool {
        let entries = &mut world
            .resource_mut::<FieldTracks<C, V>>()
            .expect("field tracks")
            .0;
        let entry = &mut entries[index];
        let track = entry.as_mut().expect("active field track");
        let (value, done) = track.value.sample(step);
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

pub(crate) fn write_field<C: Component, V: PartialEq>(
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
pub(super) struct ProjectionId(pub(super) u64, pub(super) usize);

// The typed slot owns interpolation state, as with custom fields.
#[derive(Clone, Copy)]
struct ProjectionTrack {
    id: ProjectionId,
    owner: Entity,
    step: fn(&mut World, ProjectionId, Step) -> bool,
}

// Shared with projection guards so either effect-retirement path can remove
// an active track without borrowing the World.
#[derive(Clone, Default)]
pub(super) struct ProjectionTracks(Option<Rc<RefCell<Vec<ProjectionTrack>>>>);

impl ProjectionTracks {
    fn is_empty(&self) -> bool {
        self.0
            .as_ref()
            .is_none_or(|tracks| tracks.borrow().is_empty())
    }

    fn any(&self, predicate: impl FnMut(&ProjectionTrack) -> bool) -> bool {
        self.0
            .as_ref()
            .is_some_and(|tracks| tracks.borrow().iter().any(predicate))
    }

    fn retain(&self, keep: impl FnMut(&ProjectionTrack) -> bool) {
        if let Some(tracks) = &self.0 {
            tracks.borrow_mut().retain(keep);
        }
    }

    pub(super) fn start(
        &self,
        id: ProjectionId,
        owner: Entity,
        step: fn(&mut World, ProjectionId, Step) -> bool,
    ) {
        self.0
            .as_ref()
            .expect("projection registered")
            .borrow_mut()
            .push(ProjectionTrack { id, owner, step });
    }

    pub(super) fn retire(&self, id: ProjectionId) {
        self.retain(|track| track.id != id);
    }
}

/// Indirect dispatch table for custom component-field and projection tracks.
pub(crate) struct FieldAnimDriver {
    pub(crate) system: fn() -> System,
    advance: fn(&mut World),
    advance_fields: fn(&mut PropertyAnimationPool, &mut World, u16, bool),
    retire_entity_fields: fn(&mut PropertyAnimationPool, &mut World, Entity),
    snap_subtree_fields: fn(&mut PropertyAnimationPool, &mut World, Entity),
}

/// Indirect dispatch table for built-in style slot transitions and presence tracks.
pub(crate) struct StyleAnimDriver {
    pub(crate) system: fn() -> System,
    advance: fn(&mut World),
    advance_styles: fn(&mut PropertyAnimationPool, &mut World, u16, bool),
    flush_completed_exits: fn(&mut World),
    set_style_slot: fn(&mut World, Entity, AnimSlot, AnimValue),
    retire_entity_styles: fn(&mut PropertyAnimationPool, Entity),
    snap_subtree_styles: fn(&mut PropertyAnimationPool, &mut World, Entity),
    finalize_subtree_exits: fn(&mut World, Entity),
    pub(super) begin_enter: fn(&mut World, Entity),
    pub(super) begin_exit: fn(&mut World, Entity, ExitCompletion) -> bool,
    pub(super) finalize_exit: fn(&mut World, Entity),
}

static FIELD_ANIM_DRIVER: FieldAnimDriver = FieldAnimDriver {
    system: PropertyAnimationPool::system,
    advance: PropertyAnimationPool::advance,
    advance_fields,
    retire_entity_fields,
    snap_subtree_fields,
};

static STYLE_ANIM_DRIVER: StyleAnimDriver = StyleAnimDriver {
    system: PropertyAnimationPool::system,
    advance: PropertyAnimationPool::advance,
    advance_styles,
    flush_completed_exits,
    set_style_slot: PropertyAnimationPool::set_style_slot,
    retire_entity_styles,
    snap_subtree_styles,
    finalize_subtree_exits,
    begin_enter: super::presence::begin_enter_active,
    begin_exit: super::presence::begin_exit_active,
    finalize_exit: super::presence::finalize_exit_active,
};

pub(super) const fn style_driver() -> &'static StyleAnimDriver {
    &STYLE_ANIM_DRIVER
}

fn advance_fields(pool: &mut PropertyAnimationPool, world: &mut World, dt: u16, reduced: bool) {
    let step = if reduced { Step::Snap } else { Step::Tick(dt) };
    pool.custom_tracks
        .retain(|track| !(track.step)(world, track.entity, track.index, step));
    pool.projections
        .retain(|track| !(track.step)(world, track.id, step));
}

fn retire_entity_fields(pool: &mut PropertyAnimationPool, world: &mut World, entity: Entity) {
    pool.custom_tracks.retain(|track| {
        if track.entity != entity {
            return true;
        }
        (track.step)(world, entity, track.index, Step::Retire);
        false
    });
    pool.projections.retain(|track| {
        if track.owner != entity {
            return true;
        }
        (track.step)(world, track.id, Step::Retire);
        false
    });
}

fn snap_subtree_fields(pool: &mut PropertyAnimationPool, world: &mut World, root: Entity) {
    pool.custom_tracks.retain(|track| {
        if !crate::ui::branch::is_in_subtree(world, root, track.entity) {
            return true;
        }
        (track.step)(world, track.entity, track.index, Step::Snap);
        false
    });
    pool.projections.retain(|track| {
        if !crate::ui::branch::is_in_subtree(world, root, track.owner) {
            return true;
        }
        (track.step)(world, track.id, Step::Snap);
        false
    });
}

fn advance_styles(pool: &mut PropertyAnimationPool, world: &mut World, dt: u16, reduced: bool) {
    pool.completed_exits.clear();
    pool.style_tracks.retain_mut(|track| {
        let done = if track.slot.read(world, track.entity).is_none() {
            true
        } else {
            let done = reduced || track.driver.tick(dt);
            track.apply(world, done);
            done
        };
        if done && track.exiting && !pool.completed_exits.contains(&track.entity) {
            pool.completed_exits.push(track.entity);
        }
        !done
    });
    pool.completed_exits.retain(|entity| {
        !pool
            .style_tracks
            .iter()
            .any(|track| track.entity == *entity && track.exiting)
    });
}

fn flush_completed_exits(world: &mut World) {
    while let Some(entity) = world
        .resource_mut::<PropertyAnimationPool>()
        .and_then(|pool| pool.completed_exits.pop())
    {
        super::presence::finalize_exit_active(world, entity);
    }
}

fn retire_entity_styles(pool: &mut PropertyAnimationPool, entity: Entity) {
    pool.style_tracks.retain(|track| track.entity != entity);
}

fn snap_subtree_styles(pool: &mut PropertyAnimationPool, world: &mut World, root: Entity) {
    pool.style_tracks.retain(|track| {
        if !crate::ui::branch::is_in_subtree(world, root, track.entity) {
            return true;
        }
        track.apply(world, true);
        false
    });
}

fn finalize_subtree_exits(world: &mut World, root: Entity) {
    while world.component_count(TypeId::of::<Exiting>()) != 0 {
        // Finalize the deepest exit first. Its own snap cannot recurse into
        // another exiting descendant.
        let exiting = world.storage::<Exiting>().and_then(|storage| {
            let in_subtree = crate::ui::branch::subtree_membership(world, root);
            let depth = crate::ui::retained::ancestry_depth(world);
            storage
                .entities()
                .iter()
                .copied()
                .filter(|&entity| in_subtree(entity))
                .max_by_key(|&entity| depth(entity))
        });
        let Some(entity) = exiting else { break };
        super::presence::finalize_exit_active(world, entity);
    }
}

/// Shared presentation tracks. Vector capacity is retained when tracks finish.
#[derive(Default)]
pub struct PropertyAnimationPool {
    field: Option<&'static FieldAnimDriver>,
    style: Option<&'static StyleAnimDriver>,
    style_tracks: Vec<StyleTrack>,
    completed_exits: Vec<Entity>,
    pending_enters: Vec<(Entity, TransitionOverride)>,
    custom_tracks: Vec<CustomTrack>,
    projections: ProjectionTracks,
    next_projection: u64,
}

impl PropertyAnimationPool {
    pub(crate) fn install_field_driver(world: &mut World) {
        Self::get_or_insert(world).field = Some(&FIELD_ANIM_DRIVER);
    }

    pub(crate) fn install_style_driver(world: &mut World) {
        Self::get_or_insert(world).style = Some(&STYLE_ANIM_DRIVER);
    }

    pub(super) const fn style_driver(&self) -> Option<&'static StyleAnimDriver> {
        self.style
    }

    pub(crate) fn system_factory(&self) -> Option<fn() -> System> {
        self.field
            .map(|driver| driver.system)
            .or_else(|| self.style.map(|driver| driver.system))
    }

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
        let Some(advance) = world.resource::<Self>().and_then(|pool| {
            pool.field
                .map(|driver| driver.advance)
                .or_else(|| pool.style.map(|driver| driver.advance))
        }) else {
            return;
        };
        advance(world);
    }

    #[doc(hidden)]
    pub fn advance(world: &mut World) {
        if world.resource::<Self>().is_none_or(Self::is_idle) {
            return;
        }
        let reduced = world.resource::<MotionPolicy>() == Some(&MotionPolicy::Reduced);
        if !reduced
            && world
                .resource::<crate::app::power::PowerLevelSignal>()
                .is_some_and(|sig| sig.get_untracked().pauses_animations())
        {
            return;
        }
        let dt = world.resource::<DeltaTimeMs>().map_or(16, |dt| dt.0);
        let mut style_driver = None;
        world.with_resource_box::<Self, _>(|pool, world| {
            if let Some(style) = pool.style {
                style_driver = Some(style);
                (style.advance_styles)(pool, world, dt, reduced);
            }
            if let Some(field) = pool.field {
                (field.advance_fields)(pool, world, dt, reduced);
            }
        });
        if let Some(style) = style_driver {
            (style.flush_completed_exits)(world);
        }
    }

    #[doc(hidden)]
    pub fn queue_pending_enter(world: &mut World, entity: Entity) {
        let transition = active_transition_override();
        let pending = &mut Self::get_or_insert(world).pending_enters;
        if let Some((_, queued)) = pending.iter_mut().find(|(queued, _)| *queued == entity) {
            *queued = transition;
        } else {
            pending.push((entity, transition));
        }
    }

    pub(crate) fn flush_pending_enters(world: &mut World) {
        if world
            .resource::<Self>()
            .is_none_or(|pool| pool.pending_enters.is_empty())
        {
            return;
        }
        let mut pending =
            core::mem::take(&mut world.resource_mut::<Self>().unwrap().pending_enters);
        for (entity, transition) in pending.drain(..) {
            if !crate::ui::branch::is_hidden_in_tree(world, entity)
                && !super::is_exiting_in_tree(world, entity)
            {
                let _transition = TransitionOverrideGuard::enter(transition);
                begin_enter(world, entity);
            }
        }
        world.resource_mut::<Self>().unwrap().pending_enters = pending;
    }

    pub(super) fn discard_exit_tracks(world: &mut World, entity: Entity, slot: Option<AnimSlot>) {
        if let Some(pool) = world.resource_mut::<Self>() {
            pool.style_tracks.retain(|track| {
                !(track.exiting
                    && track.entity == entity
                    && slot.is_none_or(|slot| track.slot == slot))
            });
        }
    }

    pub(super) fn start_presence_track(
        world: &mut World,
        entity: Entity,
        slot: AnimSlot,
        from: AnimValue,
        target: AnimValue,
        transition: Transition,
        exiting: bool,
    ) -> bool {
        if transition.is_immediate() || !from.can_interpolate(target) || from == target {
            let change = Self::snap_style_slot(world, entity, slot, target);
            invalidate_for_change(world, entity, change);
            return false;
        }
        let existing = world.resource::<Self>().and_then(|pool| {
            pool.style_tracks
                .iter()
                .position(|track| (track.entity, track.slot) == (entity, slot))
        });
        if let Some(index) = existing {
            world.with_resource_box::<Self, _>(|pool, world| {
                pool.style = Some(&STYLE_ANIM_DRIVER);
                let track = &mut pool.style_tracks[index];
                track.retarget(world, from, target, transition);
                track.exiting = exiting;
            });
        } else {
            if !exiting {
                slot.present(world, entity, from);
            }
            let mut track = StyleTrack::new(entity, slot, from, target, transition);
            track.exiting = exiting;
            let pool = Self::get_or_insert(world);
            pool.style = Some(&STYLE_ANIM_DRIVER);
            pool.style_tracks.push(track);
        }
        true
    }

    fn is_idle(&self) -> bool {
        self.style_tracks.is_empty() && self.custom_tracks.is_empty() && self.projections.is_empty()
    }

    pub(crate) fn has_active(&self) -> bool {
        !self.is_idle() || !self.pending_enters.is_empty() || !self.completed_exits.is_empty()
    }

    pub fn has_tracks_for(&self, entity: Entity) -> bool {
        self.style_tracks.iter().any(|track| track.entity == entity)
            || self
                .custom_tracks
                .iter()
                .any(|track| track.entity == entity)
            || self.projections.any(|track| track.owner == entity)
    }

    pub fn effective_target_for(
        world: &World,
        entity: Entity,
        slot: AnimSlot,
    ) -> Option<AnimValue> {
        Self::style_target(world, entity, slot).or_else(|| slot.read(world, entity))
    }

    pub(super) fn style_target(world: &World, entity: Entity, slot: AnimSlot) -> Option<AnimValue> {
        let pool = world.resource::<Self>()?;
        pool.style?;
        pool.style_tracks
            .iter()
            .find(|track| (track.entity, track.slot) == (entity, slot))
            .map(|track| track.authored_target)
    }

    pub(crate) fn reconcile_slot(
        world: &mut World,
        entity: Entity,
        slot: AnimSlot,
        target: AnimValue,
        initial: bool,
    ) -> bool {
        if initial {
            let change = Self::snap_style_slot(world, entity, slot, target);
            invalidate_for_change(world, entity, change);
            return change.changed();
        }
        let Some(driver) = world
            .resource::<Self>()
            .and_then(|pool| pool.style)
            .or_else(|| active_transition_override().style_driver())
        else {
            let change = slot.write(world, entity, target);
            invalidate_for_change(world, entity, change);
            return change.changed();
        };
        if Self::effective_target_for(world, entity, slot) != Some(slot.clamp_value(target)) {
            (driver.set_style_slot)(world, entity, slot, target);
            return true;
        }
        false
    }

    pub(crate) fn snap_style_slot(
        world: &mut World,
        entity: Entity,
        slot: AnimSlot,
        target: AnimValue,
    ) -> PropertyChange {
        if world
            .resource::<Self>()
            .is_some_and(|pool| pool.style.is_some())
        {
            if world
                .get::<Exiting>(entity)
                .is_some_and(|exit| exit.owns_slot(slot))
            {
                return PropertyChange::Unchanged;
            }
            let target = slot.clamp_value(target);
            if let Some(pool) = world.resource_mut::<Self>() {
                pool.style_tracks
                    .retain(|track| (track.entity, track.slot) != (entity, slot));
            }
            return slot.write(world, entity, target);
        }
        slot.write(world, entity, target)
    }

    /// Apply an authored slot value, consulting the current transaction and
    /// entity declaration layers. Transform slots start from the default state
    /// when it is absent. Other slots require their backing component.
    pub fn set_style_slot(world: &mut World, entity: Entity, slot: AnimSlot, target: AnimValue) {
        if world
            .get::<Exiting>(entity)
            .is_some_and(|exit| exit.owns_slot(slot))
        {
            return;
        }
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
                pool.style = Some(&STYLE_ANIM_DRIVER);
                let track = &mut pool.style_tracks[index];
                if track.authored_target != target || track.transition != transition {
                    track.retarget(world, from, target, transition);
                }
            });
        } else {
            let pool = Self::get_or_insert(world);
            pool.style = Some(&STYLE_ANIM_DRIVER);
            pool.style_tracks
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
                    .value
                    .at_start()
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
        if let Some((_, index)) = existing {
            let track = world
                .resource_mut::<FieldTracks<C, V>>()
                .expect("field tracks")
                .0[index]
                .as_mut()
                .expect("active field track");
            track.value.retarget(from, target, transition);
            track.project = project;
            track.change = change;
        } else {
            if world.resource::<FieldTracks<C, V>>().is_none() {
                world.insert_resource(FieldTracks::<C, V>(Vec::new()));
            }
            let entries = &mut world
                .resource_mut::<FieldTracks<C, V>>()
                .expect("field tracks")
                .0;
            let new = FieldTrack {
                project,
                change,
                value: ValueTrack::new(from, target, transition),
            };
            let index = if let Some(index) = entries.iter().position(Option::is_none) {
                entries[index] = Some(new);
                index
            } else {
                entries.push(Some(new));
                entries.len() - 1
            };
            let pool = Self::get_or_insert(world);
            pool.field = Some(&FIELD_ANIM_DRIVER);
            pool.custom_tracks.push(CustomTrack {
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
        if world
            .resource::<Self>()
            .is_none_or(|pool| pool.style.is_none() && pool.field.is_none())
        {
            return;
        }
        world.with_resource_box::<Self, _>(|pool, world| {
            if let Some(style) = pool.style {
                (style.retire_entity_styles)(pool, entity);
            }
            if let Some(field) = pool.field {
                (field.retire_entity_fields)(pool, world, entity);
            }
        });
    }

    pub fn snap_subtree(world: &mut World, root: Entity) {
        let Some(pool) = world.resource::<Self>() else {
            return;
        };
        let style = pool.style;
        if style.is_none() && pool.field.is_none() {
            return;
        }
        if let Some(style) = style {
            (style.finalize_subtree_exits)(world, root);
        }
        world.with_resource_box::<Self, _>(|pool, world| {
            if let Some(style) = pool.style {
                (style.snap_subtree_styles)(pool, world, root);
            }
            if let Some(field) = pool.field {
                (field.snap_subtree_fields)(pool, world, root);
            }
        });
    }

    /// Reserve an identity for a view-owned projection.
    pub(super) fn register_projection(
        world: &mut World,
        index: usize,
    ) -> (ProjectionId, ProjectionTracks) {
        let pool = Self::get_or_insert(world);
        pool.field = Some(&FIELD_ANIM_DRIVER);
        let id = ProjectionId(pool.next_projection, index);
        pool.next_projection = pool
            .next_projection
            .checked_add(1)
            .expect("projection IDs exhausted");
        pool.projections.0.get_or_insert_with(Default::default);
        (id, pool.projections.clone())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/anim/property/pool/tests.rs"]
mod tests;
