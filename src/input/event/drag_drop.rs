//! High-level drag-and-drop protocol built on top of [`GestureEvent`] and
//! hit-test geometry.
//!
//! Attach [`Draggable`] to drag sources and [`DropTarget`] to drop zones
//! sharing a matching `group` (or [`DropTarget::any`]). During a drag gesture,
//! MirUI tracks [`DragDropState`], publishes reactive updates through
//! [`DragDropSignal`], and delivers typed [`DragEnter`], [`DragOver`],
//! [`DragLeave`], and [`Dropped`] notifications with zero steady-state heap
//! allocations.

use core::cell::Cell;

use crate::core::reactive::Signal;
use crate::ecs::{Entity, World};
use crate::types::Fixed;
use crate::ui::Parent;

use super::contract::{EntityNotification, EntitySource, Event, EventKey};
use super::gesture::GestureEvent;
use super::hit_test;
use super::listeners::InputBranch;

/// Marks an interactive widget as a drag-and-drop source belonging to `group`.
///
/// [`Draggable`] participates in pointer hit-testing automatically without
/// requiring a separate [`HitTarget`][crate::ui::HitTarget] marker. The
/// optional `payload` word lets game or UI code carry a lightweight item or
/// slot identifier without heap allocation.
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Draggable {
    pub group: u32,
    pub payload: u64,
}

impl Draggable {
    /// Create a drag source for `group` with payload `0`.
    #[inline]
    pub const fn new(group: u32) -> Self {
        Self { group, payload: 0 }
    }

    /// Set the opaque user payload carried by drag-drop events.
    #[inline]
    pub const fn with_payload(mut self, payload: u64) -> Self {
        self.payload = payload;
        self
    }
}

/// Marks a widget as a drop destination accepting [`Draggable`] items whose
/// `group` matches (or any group when `group` is `None`).
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DropTarget {
    pub group: Option<u32>,
}

impl DropTarget {
    /// Create a drop target accepting drags from `group`.
    #[inline]
    pub const fn new(group: u32) -> Self {
        Self { group: Some(group) }
    }

    /// Create a drop target accepting drags from any group.
    #[inline]
    pub const fn any() -> Self {
        Self { group: None }
    }

    /// Restrict this drop target to drags matching `group`.
    #[inline]
    pub const fn with_group(mut self, group: u32) -> Self {
        self.group = Some(group);
        self
    }

    /// Return `true` when this target accepts a drag belonging to `group`.
    #[inline]
    pub const fn accepts(self, group: u32) -> bool {
        match self.group {
            Some(expected) => expected == group,
            None => true,
        }
    }
}

/// Delivered to a [`DropTarget`] when a compatible drag enters its visible bounds.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragEnter {
    pub source: Entity,
    pub group: u32,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

impl Event for DragEnter {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Delivered to a [`DropTarget`] while a compatible drag moves over its visible bounds.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragOver {
    pub source: Entity,
    pub group: u32,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

impl Event for DragOver {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Delivered to a [`DropTarget`] when a drag leaves its bounds or is cancelled.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragLeave {
    pub source: Entity,
    pub group: u32,
    pub payload: u64,
}

impl Event for DragLeave {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Delivered to a [`DropTarget`] when a compatible drag is released over it.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dropped {
    pub source: Entity,
    pub group: u32,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
    pub local_x: Fixed,
    pub local_y: Fixed,
}

impl Event for Dropped {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Drag-and-drop notification selectors available on component nodes.
#[allow(non_upper_case_globals)]
pub trait DropSelectors: crate::ecs::Component {
    const DragEnter: EventKey<DragEnter> = DragEnter::EVENT;
    const DragOver: EventKey<DragOver> = DragOver::EVENT;
    const DragLeave: EventKey<DragLeave> = DragLeave::EVENT;
    const Dropped: EventKey<Dropped> = Dropped::EVENT;
}

impl<W: crate::ecs::Component> DropSelectors for W {}

/// Snapshot of an in-flight drag-and-drop session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveDrag {
    pub source: Entity,
    pub group: u32,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
    pub hovered_target: Option<Entity>,
}

/// World resource tracking the active drag-and-drop session (if any).
///
/// Systems and imperative code can read `res!(DragDropState)`, while
/// declarative `ui!` views can subscribe reactively via [`DragDropSignal`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragDropState {
    pub active: Option<ActiveDrag>,
}

impl DragDropState {
    /// Return the active drag session, if one is in progress.
    #[inline]
    pub const fn active(&self) -> Option<ActiveDrag> {
        self.active
    }

    /// Return `true` while a drag-and-drop session is active.
    #[inline]
    pub const fn is_dragging(&self) -> bool {
        self.active.is_some()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DragSession {
    source: Entity,
    group: u32,
    payload: u64,
    hovered_target: Option<Entity>,
}

impl DragSession {
    #[inline]
    const fn from_active(active: ActiveDrag) -> Self {
        Self {
            source: active.source,
            group: active.group,
            payload: active.payload,
            hovered_target: active.hovered_target,
        }
    }
}

/// Reactive drag-and-drop state resource published by [`App`][crate::app::App].
///
/// Updates automatically whenever a drag session starts, moves, changes its
/// hovered [`DropTarget`], or ends so `#[compose]` views can declaratively
/// drive drag ghosts and drop-zone highlights with zero steady-state heap
/// allocations.
///
/// High-frequency pointer coordinates (`get`) are tracked separately from
/// coarse session/hover state (`is_dragging`, `is_dragging_group`,
/// `hovered_target`, `is_hovering`), so drop-zone highlights do not re-evaluate
/// while the pointer moves within the same target.
#[derive(Clone)]
pub struct DragDropSignal {
    active: Signal<Option<ActiveDrag>>,
    session: Signal<Option<DragSession>>,
}

impl DragDropSignal {
    pub(crate) fn new(initial: Option<ActiveDrag>) -> Self {
        Self {
            active: Signal::new(initial),
            session: Signal::new(initial.map(DragSession::from_active)),
        }
    }

    /// Read the active drag session (including live `(x, y)` coordinates) and
    /// subscribe the active reactive owner.
    pub fn get(&self) -> Option<ActiveDrag> {
        self.active.get()
    }

    /// Read the active drag session without creating a reactive dependency.
    pub fn get_untracked(&self) -> Option<ActiveDrag> {
        self.active.get_untracked()
    }

    /// Return `true` while a drag-and-drop session is active (subscribes only
    /// to session/hover transitions, not per-pixel pointer motion).
    pub fn is_dragging(&self) -> bool {
        self.session.get().is_some()
    }

    /// Return `true` while an active drag matching `group` is in progress
    /// (subscribes only to session/hover transitions).
    pub fn is_dragging_group(&self, group: u32) -> bool {
        self.session
            .get()
            .is_some_and(|session| session.group == group)
    }

    /// Return the currently hovered [`DropTarget`] entity, if any (subscribes
    /// only to session/hover transitions).
    pub fn hovered_target(&self) -> Option<Entity> {
        self.session
            .get()
            .and_then(|session| session.hovered_target)
    }

    /// Return `true` while the active drag hovers `target` (subscribes only to
    /// session/hover transitions).
    pub fn is_hovering(&self, target: Entity) -> bool {
        self.hovered_target() == Some(target)
    }

    pub(crate) fn publish(&self, next: Option<ActiveDrag>) -> bool {
        let mut changed = false;
        if self.active.get_untracked() != next {
            self.active.set(next);
            changed = true;
        }
        let next_session = next.map(DragSession::from_active);
        if self.session.get_untracked() != next_session {
            self.session.set(next_session);
            changed = true;
        }
        changed
    }
}

impl Default for DragDropSignal {
    fn default() -> Self {
        Self::new(None)
    }
}

#[derive(Clone, Copy)]
pub(super) enum DropEventKind {
    Enter,
    Over,
    Leave,
    Dropped,
}

type EmitDrop = fn(&mut World, Entity, ActiveDrag, DropEventKind);

#[derive(Default)]
pub(super) struct DropEmitter {
    // Keep drag-and-drop notification emitters reachable only from listener installation.
    emit: Cell<Option<EmitDrop>>,
}

impl DropEmitter {
    pub(super) fn enable(&self) {
        self.emit.set(Some(emit_drop_event_active));
    }

    pub(super) fn emit(
        &self,
        world: &mut World,
        target: Entity,
        active: ActiveDrag,
        kind: DropEventKind,
    ) {
        if let Some(emit) = self.emit.get() {
            emit(world, target, active, kind);
        }
    }
}

fn find_draggable(world: &World, start: Entity) -> Option<(Entity, Draggable)> {
    let draggables = world.storage::<Draggable>()?;
    if draggables.is_empty() {
        return None;
    }
    let mut cur = Some(start);
    let mut depth = 0usize;
    while let Some(entity) = cur {
        if depth >= 64 {
            return None;
        }
        if let Some(&drag) = draggables.get(entity) {
            return Some((entity, drag));
        }
        cur = world.get::<Parent>(entity).map(|parent| parent.0);
        depth += 1;
    }
    None
}

fn active_drag(world: &World) -> Option<ActiveDrag> {
    world
        .resource::<DragDropState>()
        .and_then(|state| state.active)
}

fn target_is_active(world: &World, entity: Entity) -> bool {
    world.is_alive(entity)
        && crate::ui::retained::enabled(world, entity)
        && InputBranch::scan(world, entity).is_ok_and(|branch| branch.allowed())
}

fn source_is_active(world: &World, source: Entity) -> bool {
    world.has::<Draggable>(source) && target_is_active(world, source)
}

fn session_matches_target(world: &World, source: Entity, target: Entity) -> bool {
    source == target || crate::ui::branch::is_in_subtree(world, source, target)
}

fn emit_drop_event(world: &mut World, target: Entity, active: ActiveDrag, kind: DropEventKind) {
    super::runtime::emit_drop_event(world, target, active, kind);
}

fn emit_drop_event_active(
    world: &mut World,
    target: Entity,
    active: ActiveDrag,
    kind: DropEventKind,
) {
    if !world.is_alive(target) {
        return;
    }
    let result = match kind {
        DropEventKind::Leave => super::emission::submit_if_listened(
            world,
            target,
            DragLeave {
                source: active.source,
                group: active.group,
                payload: active.payload,
            },
        ),
        DropEventKind::Enter | DropEventKind::Over | DropEventKind::Dropped => {
            let (local_x, local_y) = hit_test::local_point(world, target, active.x, active.y);
            match kind {
                DropEventKind::Enter => super::emission::submit_if_listened(
                    world,
                    target,
                    DragEnter {
                        source: active.source,
                        group: active.group,
                        payload: active.payload,
                        x: active.x,
                        y: active.y,
                        local_x,
                        local_y,
                    },
                ),
                DropEventKind::Over => super::emission::submit_if_listened(
                    world,
                    target,
                    DragOver {
                        source: active.source,
                        group: active.group,
                        payload: active.payload,
                        x: active.x,
                        y: active.y,
                        local_x,
                        local_y,
                    },
                ),
                DropEventKind::Dropped => super::emission::submit_if_listened(
                    world,
                    target,
                    Dropped {
                        source: active.source,
                        group: active.group,
                        payload: active.payload,
                        x: active.x,
                        y: active.y,
                        local_x,
                        local_y,
                    },
                ),
                DropEventKind::Leave => unreachable!(),
            }
        }
    };
    if let Err(error) = result {
        crate::warn!(target: "mirui::event::drag_drop", "drag-drop notification skipped: {:?}", error);
    }
}

fn store_active(world: &mut World, active: Option<ActiveDrag>) {
    if let Some(state) = world.resource_mut::<DragDropState>() {
        state.active = active;
    } else if active.is_some() {
        world.insert_resource(DragDropState { active });
    }
    if let Some(signal) = world.resource::<DragDropSignal>() {
        signal.publish(active);
    }
}

fn cancel_session(world: &mut World, active: ActiveDrag) {
    store_active(world, None);
    if let Some(prev) = active.hovered_target {
        emit_drop_event(world, prev, active, DropEventKind::Leave);
    }
}

impl ActiveDrag {
    fn update_hover(
        &mut self,
        world: &mut World,
        x: Fixed,
        y: Fixed,
        next_target: Option<Entity>,
        keep_active: bool,
    ) {
        let prev_target = self.hovered_target;
        self.x = x;
        self.y = y;
        self.hovered_target = next_target;
        store_active(world, keep_active.then_some(*self));
        if prev_target != next_target {
            if let Some(prev) = prev_target {
                emit_drop_event(world, prev, *self, DropEventKind::Leave);
            }
            if let Some(next) = next_target {
                emit_drop_event(world, next, *self, DropEventKind::Enter);
            }
        }
    }
}

pub(crate) struct DragDropDriver {
    observe_gesture: fn(&mut World, &GestureEvent),
    observe_cancel: fn(&mut World, Entity),
    retire_subtree: fn(&mut World, Entity),
}

static DRIVER: DragDropDriver = DragDropDriver {
    observe_gesture,
    observe_cancel,
    retire_subtree,
};

pub(crate) struct DragDropRuntime(&'static DragDropDriver);

/// Install the drag-and-drop driver alongside its state and reactive signal
/// resources without overwriting existing instances.
pub(crate) fn install(world: &mut World) {
    if world.resource::<DragDropState>().is_none() {
        world.insert_resource(DragDropState::default());
    }
    if world.resource::<DragDropSignal>().is_none() {
        world.insert_resource(DragDropSignal::default());
    }
    if world.resource::<DragDropRuntime>().is_none() {
        world.insert_resource(DragDropRuntime(&DRIVER));
    }
}

#[inline]
pub(crate) fn dispatch_gesture(world: &mut World, event: &GestureEvent) {
    if let Some(driver) = world.resource::<DragDropRuntime>().map(|rt| rt.0) {
        (driver.observe_gesture)(world, event);
    }
}

#[inline]
pub(crate) fn dispatch_cancel(world: &mut World, gesture_target: Entity) {
    if let Some(driver) = world.resource::<DragDropRuntime>().map(|rt| rt.0) {
        (driver.observe_cancel)(world, gesture_target);
    }
}

#[inline]
pub(crate) fn dispatch_retire_subtree(world: &mut World, root: Entity) {
    if let Some(driver) = world.resource::<DragDropRuntime>().map(|rt| rt.0) {
        (driver.retire_subtree)(world, root);
    }
}

/// Clean up an active drag-and-drop session when `root` (containing either the
/// dragged source or the currently hovered drop target) is hidden, detached, or
/// retired.
fn retire_subtree(world: &mut World, root: Entity) {
    let Some(mut active) = active_drag(world) else {
        return;
    };
    let source_retired = !world.is_alive(active.source)
        || crate::ui::branch::is_in_subtree(world, root, active.source);
    if source_retired {
        cancel_session(world, active);
        return;
    }
    if let Some(prev) = active.hovered_target
        && (!world.is_alive(prev) || crate::ui::branch::is_in_subtree(world, root, prev))
    {
        active.hovered_target = None;
        store_active(world, Some(active));
        emit_drop_event(world, prev, active, DropEventKind::Leave);
    }
}

/// Clean up an active drag session on cancellation even if the dragged source
/// was hidden, disabled, or retired mid-drag.
fn observe_cancel(world: &mut World, gesture_target: Entity) {
    let Some(active) = active_drag(world) else {
        return;
    };
    let matches = session_matches_target(world, active.source, gesture_target)
        || !source_is_active(world, active.source);
    if !matches {
        return;
    }
    cancel_session(world, active);
}

fn active_drag_for_target(world: &mut World, target: Entity) -> Option<ActiveDrag> {
    let active = active_drag(world)?;
    if !source_is_active(world, active.source) {
        cancel_session(world, active);
        return None;
    }
    if !session_matches_target(world, active.source, target) {
        return None;
    }
    if target != active.source && !target_is_active(world, target) {
        cancel_session(world, active);
        return None;
    }
    Some(active)
}

/// Observe one recognized [`GestureEvent`] and emit drag-and-drop notifications
/// to matching visible [`DropTarget`] entities.
fn observe_gesture(world: &mut World, event: &GestureEvent) {
    match *event {
        GestureEvent::DragStart { x, y, target } => {
            let Some((source, drag)) = find_draggable(world, target) else {
                return;
            };
            if !source_is_active(world, source)
                || (target != source && !target_is_active(world, target))
            {
                return;
            }
            // Cancel any stale prior session cleanly before beginning a new one.
            if let Some(prev_session) = active_drag(world) {
                cancel_session(world, prev_session);
            }
            let hovered = hit_test::hit_test_drop_target(world, x, y, drag.group, source);
            let mut active = ActiveDrag {
                source,
                group: drag.group,
                payload: drag.payload,
                x,
                y,
                hovered_target: None,
            };
            active.update_hover(world, x, y, hovered, true);
            if let Some(drop_target) = hovered {
                emit_drop_event(world, drop_target, active, DropEventKind::Over);
            }
        }
        GestureEvent::DragMove { x, y, target, .. } => {
            let Some(mut active) = active_drag_for_target(world, target) else {
                return;
            };
            let next_target =
                hit_test::hit_test_drop_target(world, x, y, active.group, active.source);
            active.update_hover(world, x, y, next_target, true);
            if let Some(next) = next_target {
                emit_drop_event(world, next, active, DropEventKind::Over);
            }
        }
        GestureEvent::DragEnd { x, y, target, .. } => {
            let Some(mut active) = active_drag_for_target(world, target) else {
                return;
            };
            let final_target =
                hit_test::hit_test_drop_target(world, x, y, active.group, active.source);
            active.update_hover(world, x, y, final_target, false);
            if let Some(target_entity) = final_target {
                emit_drop_event(world, target_entity, active, DropEventKind::Dropped);
            }
        }
        GestureEvent::DragCancel { target, .. } => {
            observe_cancel(world, target);
        }
        _ => {}
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/drag_drop.rs"]
mod tests;
