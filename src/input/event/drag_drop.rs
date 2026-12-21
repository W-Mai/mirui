//! High-level drag-and-drop protocol built on top of [`GestureEvent`] and
//! [`HitTestGeometry`].
//!
//! Attach [`Draggable`] to drag sources (alongside [`HitTarget`][crate::ui::HitTarget])
//! and [`DropTarget`] to drop zones sharing the same `group`. During a drag gesture,
//! MirUI tracks [`DragDropState`] and delivers typed [`DragEnter`], [`DragOver`],
//! [`DragLeave`], and [`DragDrop`] notifications with zero steady-state heap allocations.

use crate::ecs::{Entity, World};
use crate::types::Fixed;
use crate::ui::Parent;

use super::contract::{EntityNotification, EntitySource, Event, EventKey};
use super::gesture::GestureEvent;
use super::hit_test;

/// Marks an interactive widget as a drag-and-drop source belonging to `group`.
///
/// The optional `payload` word lets game or UI code carry a lightweight item or
/// slot identifier without heap allocation.
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Draggable {
    pub group: u16,
    pub payload: u64,
}

impl Draggable {
    /// Create a drag source for `group` with payload `0`.
    #[inline]
    pub const fn new(group: u16) -> Self {
        Self { group, payload: 0 }
    }

    /// Create a drag source for `group` carrying `payload`.
    #[inline]
    pub const fn with_payload(group: u16, payload: u64) -> Self {
        Self { group, payload }
    }

    /// Override the opaque user payload carried by drag-drop events.
    #[inline]
    pub const fn payload(mut self, payload: u64) -> Self {
        self.payload = payload;
        self
    }
}

/// Marks a widget as a drop destination accepting [`Draggable`] items whose
/// `group` matches.
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DropTarget {
    pub group: u16,
}

impl DropTarget {
    /// Create a drop target accepting drags from `group`.
    #[inline]
    pub const fn new(group: u16) -> Self {
        Self { group }
    }
}

/// Delivered to a [`DropTarget`] when a compatible drag enters its visible bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragEnter {
    pub source: Entity,
    pub group: u16,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
}

impl Event for DragEnter {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Delivered to a [`DropTarget`] while a compatible drag moves over its visible bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragOver {
    pub source: Entity,
    pub group: u16,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
}

impl Event for DragOver {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Delivered to a [`DropTarget`] when a drag leaves its bounds or is cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragLeave {
    pub source: Entity,
    pub group: u16,
    pub payload: u64,
}

impl Event for DragLeave {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Delivered to a [`DropTarget`] when a compatible drag is released over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragDrop {
    pub source: Entity,
    pub group: u16,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
}

impl Event for DragDrop {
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
    const DragDrop: EventKey<DragDrop> = DragDrop::EVENT;
}

impl<W: crate::ecs::Component> DropSelectors for W {}

/// Snapshot of an in-flight drag-and-drop session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveDrag {
    pub source: Entity,
    pub group: u16,
    pub payload: u64,
    pub x: Fixed,
    pub y: Fixed,
    pub hovered_target: Option<Entity>,
}

/// World resource tracking the active drag-and-drop session (if any).
///
/// Views and systems can read `res!(DragDropState)` to render drag ghosts or
/// highlight eligible [`DropTarget`] slots without manual pointer tracking.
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

fn notify<E: Event<Route = EntityNotification, Source = EntitySource>>(
    world: &mut World,
    target: Entity,
    event: E,
) {
    if !world.is_alive(target) {
        return;
    }
    if let Err(error) = super::emission::submit_if_listened(world, target, event) {
        crate::warn!(target: "mirui::event::drag_drop", "drag-drop notification skipped: {:?}", error);
    }
}

fn store_active(world: &mut World, active: Option<ActiveDrag>) {
    if let Some(state) = world.resource_mut::<DragDropState>() {
        state.active = active;
    } else if active.is_some() {
        world.insert_resource(DragDropState { active });
    }
}

/// Clean up an active drag-and-drop session when `root` (containing either the
/// dragged source or the currently hovered drop target) is hidden, detached, or
/// retired.
pub(crate) fn retire_subtree(world: &mut World, root: Entity) {
    let Some(mut active) = world
        .resource::<DragDropState>()
        .and_then(|state| state.active)
    else {
        return;
    };
    let source_retired = !world.is_alive(active.source)
        || crate::ui::branch::is_in_subtree(world, root, active.source);
    if source_retired {
        store_active(world, None);
        if let Some(prev) = active.hovered_target {
            notify(
                world,
                prev,
                DragLeave {
                    source: active.source,
                    group: active.group,
                    payload: active.payload,
                },
            );
        }
        return;
    }
    if let Some(prev) = active.hovered_target
        && (!world.is_alive(prev) || crate::ui::branch::is_in_subtree(world, root, prev))
    {
        active.hovered_target = None;
        store_active(world, Some(active));
        notify(
            world,
            prev,
            DragLeave {
                source: active.source,
                group: active.group,
                payload: active.payload,
            },
        );
    }
}

/// Clean up an active drag session on cancellation even if the dragged source
/// was hidden, disabled, or retired mid-drag.
pub(crate) fn observe_cancel(world: &mut World, gesture_target: Entity) {
    let Some(active) = world
        .resource::<DragDropState>()
        .and_then(|state| state.active)
    else {
        return;
    };
    let matches = active.source == gesture_target
        || crate::ui::branch::is_in_subtree(world, active.source, gesture_target)
        || !world.is_alive(active.source);
    if !matches {
        return;
    }
    store_active(world, None);
    if let Some(prev) = active.hovered_target {
        notify(
            world,
            prev,
            DragLeave {
                source: active.source,
                group: active.group,
                payload: active.payload,
            },
        );
    }
}

/// Observe one recognized [`GestureEvent`] and emit drag-and-drop notifications
/// to matching visible [`DropTarget`] entities.
pub(crate) fn observe_gesture(world: &mut World, event: &GestureEvent) {
    match *event {
        GestureEvent::DragStart { x, y, target } => {
            let Some((source, drag)) = find_draggable(world, target) else {
                return;
            };
            // Cancel any stale prior session cleanly before beginning a new one.
            if let Some(prev_session) = world
                .resource::<DragDropState>()
                .and_then(|state| state.active)
                && let Some(prev_target) = prev_session.hovered_target
            {
                notify(
                    world,
                    prev_target,
                    DragLeave {
                        source: prev_session.source,
                        group: prev_session.group,
                        payload: prev_session.payload,
                    },
                );
            }
            let hovered = hit_test::hit_test_drop_target(world, x, y, drag.group, source);
            store_active(
                world,
                Some(ActiveDrag {
                    source,
                    group: drag.group,
                    payload: drag.payload,
                    x,
                    y,
                    hovered_target: hovered,
                }),
            );
            if let Some(drop_target) = hovered {
                notify(
                    world,
                    drop_target,
                    DragEnter {
                        source,
                        group: drag.group,
                        payload: drag.payload,
                        x,
                        y,
                    },
                );
                notify(
                    world,
                    drop_target,
                    DragOver {
                        source,
                        group: drag.group,
                        payload: drag.payload,
                        x,
                        y,
                    },
                );
            }
        }
        GestureEvent::DragMove { x, y, target, .. } => {
            let Some(mut active) = world
                .resource::<DragDropState>()
                .and_then(|state| state.active)
            else {
                return;
            };
            if active.source != target
                && !crate::ui::branch::is_in_subtree(world, active.source, target)
            {
                return;
            }
            let next_target =
                hit_test::hit_test_drop_target(world, x, y, active.group, active.source);
            let prev_target = active.hovered_target;
            active.x = x;
            active.y = y;
            active.hovered_target = next_target;
            store_active(world, Some(active));
            if prev_target != next_target {
                if let Some(prev) = prev_target {
                    notify(
                        world,
                        prev,
                        DragLeave {
                            source: active.source,
                            group: active.group,
                            payload: active.payload,
                        },
                    );
                }
                if let Some(next) = next_target {
                    notify(
                        world,
                        next,
                        DragEnter {
                            source: active.source,
                            group: active.group,
                            payload: active.payload,
                            x,
                            y,
                        },
                    );
                }
            }
            if let Some(next) = next_target {
                notify(
                    world,
                    next,
                    DragOver {
                        source: active.source,
                        group: active.group,
                        payload: active.payload,
                        x,
                        y,
                    },
                );
            }
        }
        GestureEvent::DragEnd { x, y, target, .. } => {
            let Some(active) = world
                .resource::<DragDropState>()
                .and_then(|state| state.active)
            else {
                return;
            };
            if active.source != target
                && !crate::ui::branch::is_in_subtree(world, active.source, target)
            {
                return;
            }
            let final_target =
                hit_test::hit_test_drop_target(world, x, y, active.group, active.source);
            let prev_target = active.hovered_target;
            store_active(world, None);
            if prev_target != final_target {
                if let Some(prev) = prev_target {
                    notify(
                        world,
                        prev,
                        DragLeave {
                            source: active.source,
                            group: active.group,
                            payload: active.payload,
                        },
                    );
                }
                if let Some(next) = final_target {
                    notify(
                        world,
                        next,
                        DragEnter {
                            source: active.source,
                            group: active.group,
                            payload: active.payload,
                            x,
                            y,
                        },
                    );
                }
            }
            if let Some(target_entity) = final_target {
                notify(
                    world,
                    target_entity,
                    DragDrop {
                        source: active.source,
                        group: active.group,
                        payload: active.payload,
                        x,
                        y,
                    },
                );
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
