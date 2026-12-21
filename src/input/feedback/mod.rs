//! Cursor + rotary input feedback overlays.
//!
//! Two ECS entities live under the active render root (the sole layer root or
//! the multi-layer stage container), one per overlay kind. They are spawned by
//! [`InputFeedbackPlugin`](crate::app::plugins::InputFeedbackPlugin) (cursor
//! lazily, on first [`crate::input::event::PointerCursor`]) and dirty-tracked
//! through the standard per-entity `Dirty` + `PaintedCoverage` mechanism.
//!
//! State the systems read/write lives in a single [`InputFeedback`]
//! resource; per-overlay layout (cursor follows the pointer, rotary
//! pins to the right edge) is the entity's `Style.layout`.

pub mod cursor;
pub mod input;
pub mod rotary;

use crate::types::{Fixed, Rect};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorFeedbackMode {
    #[default]
    Dot,
    MagneticRect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorVisual {
    pub present: bool,
    pub x: Fixed,
    pub y: Fixed,
    pub down: bool,
    pub target: Option<crate::ecs::Entity>,
    pub target_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorFeedback {
    pub enabled: bool,
    pub mode: CursorFeedbackMode,
    pub current: CursorVisual,
    pub last_event_seq: u32,
    pub(crate) last_geometry_revision: u64,
    pub(crate) entity: Option<crate::ecs::Entity>,
}

impl Default for CursorFeedback {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: CursorFeedbackMode::Dot,
            current: CursorVisual::default(),
            last_event_seq: 0,
            last_geometry_revision: 0,
            entity: None,
        }
    }
}

/// `entity` is monotonic: `None` until plugin's first `pre_render` spawns
/// it, then a fixed `Some(_)` for the lifetime of the app. Equality compares
/// it like the other fields, which is fine because it doesn't change after
/// spawn — if that ever stops being true, the dirty short-circuit in
/// `rotary_feedback_system` needs revisiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RotaryFeedback {
    pub enabled: bool,
    pub progress: Fixed,
    pub target: Fixed,
    pub velocity: Fixed,
    pub direction: i8,
    pub opacity: Fixed,
    pub last_input_ms: u32,
    pub pulse: Fixed,
    pub last_input_seq: u32,
    pub(crate) entity: Option<crate::ecs::Entity>,
}

impl Default for RotaryFeedback {
    fn default() -> Self {
        Self {
            enabled: false,
            progress: Fixed::ZERO,
            target: Fixed::ZERO,
            velocity: Fixed::ZERO,
            direction: 0,
            opacity: Fixed::ZERO,
            last_input_ms: 0,
            pulse: Fixed::ZERO,
            last_input_seq: 0,
            entity: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputFeedback {
    pub cursor: CursorFeedback,
    pub rotary: RotaryFeedback,
}

impl InputFeedback {
    pub fn enabled() -> Self {
        Self {
            cursor: CursorFeedback {
                enabled: true,
                ..CursorFeedback::default()
            },
            rotary: RotaryFeedback {
                enabled: true,
                ..RotaryFeedback::default()
            },
        }
    }
}

/// Accumulates input events between system runs. Cleared each time the
/// rotary system consumes them.
#[derive(Clone, Copy, Debug, Default)]
pub struct InputFeedbackInput {
    pub rotary_delta: i16,
    /// Accumulated vertical wheel displacement in logical pixels.
    pub wheel_delta_y: Fixed,
    pub click_pulse: bool,
    pub event_seq: u32,
}

/// Marker component on the cursor overlay entity.
pub struct OverlayCursor;

impl crate::ecs::Component for OverlayCursor {}

/// Marker component on the rotary overlay entity.
pub struct OverlayRotary;

impl crate::ecs::Component for OverlayRotary {}

/// Update an overlay entity's absolute layout to track a logical-pixel rect.
/// The flex pass picks this up next frame and writes the corresponding
/// `ComputedRect`, which is what the dirty walker and view renderer read.
pub(crate) fn write_overlay_layout(
    world: &mut crate::ecs::World,
    entity: crate::ecs::Entity,
    rect: Rect,
) {
    if let Some(style) = world.get_mut::<crate::ui::Style>(entity) {
        style.layout.left = crate::types::Dimension::Px(rect.x);
        style.layout.top = crate::types::Dimension::Px(rect.y);
        style.layout.width = crate::types::Dimension::Px(rect.w);
        style.layout.height = crate::types::Dimension::Px(rect.h);
    }
}

/// Return `true` when all live overlays (`rotary`, `cursor`) are already
/// parented to `target` and occupy the exact trailing `[rotary, cursor]` suffix
/// of `target`'s `Children` with no duplicate entries.
pub(crate) fn overlay_pair_at_tail(
    world: &crate::ecs::World,
    target: crate::ecs::Entity,
    rotary: Option<crate::ecs::Entity>,
    cursor: Option<crate::ecs::Entity>,
) -> bool {
    let mut expected = [None; 2];
    let mut len = 0usize;
    if let Some(entity) = rotary {
        if world.get::<crate::ui::Parent>(entity).map(|p| p.0) != Some(target) {
            return false;
        }
        expected[len] = Some(entity);
        len += 1;
    }
    if let Some(entity) = cursor {
        if world.get::<crate::ui::Parent>(entity).map(|p| p.0) != Some(target) {
            return false;
        }
        expected[len] = Some(entity);
        len += 1;
    }
    if len == 0 {
        return true;
    }
    let Some(children) = world.get::<crate::ui::Children>(target) else {
        return false;
    };
    if children.0.len() < len {
        return false;
    }
    let prefix_len = children.0.len() - len;
    let tail = &children.0[prefix_len..];
    for i in 0..len {
        if Some(tail[i]) != expected[i] {
            return false;
        }
    }
    !children.0[..prefix_len]
        .iter()
        .any(|&child| Some(child) == rotary || Some(child) == cursor)
}

/// Synchronize live input-feedback overlays (`OverlayRotary`, `OverlayCursor`)
/// onto `target` in deterministic `[rotary, cursor]` tail order.
///
/// Passing `target = None` detaches live overlays from their previous parent
/// (clearing `Parent` and removing them from the parent's `Children`) while
/// keeping the overlay entities alive so detaching or despawning a root never
/// destroys framework overlays.
pub(crate) fn sync_overlay_root(world: &mut crate::ecs::World, target: Option<crate::ecs::Entity>) {
    let Some(mut feedback) = world.resource::<InputFeedback>().copied() else {
        return;
    };
    let mut stale = false;
    let rotary = match feedback.rotary.entity {
        Some(entity) if world.is_alive(entity) => Some(entity),
        Some(_) => {
            feedback.rotary.entity = None;
            stale = true;
            None
        }
        None => None,
    };
    let cursor = match feedback.cursor.entity {
        Some(entity) if world.is_alive(entity) => Some(entity),
        Some(_) => {
            feedback.cursor.entity = None;
            stale = true;
            None
        }
        None => None,
    };
    if stale {
        world.insert_resource(feedback);
    }
    if rotary.is_none() && cursor.is_none() {
        return;
    }

    let Some(target) = target.filter(|&root| world.is_alive(root)) else {
        for entity in [rotary, cursor].into_iter().flatten() {
            if let Some(old_parent) = world.remove::<crate::ui::Parent>(entity).map(|p| p.0)
                && world.is_alive(old_parent)
                && let Some(children) = world.get_mut::<crate::ui::Children>(old_parent)
            {
                children.0.retain(|&child| child != entity);
            }
        }
        return;
    };

    if overlay_pair_at_tail(world, target, rotary, cursor) {
        return;
    }

    for entity in [rotary, cursor].into_iter().flatten() {
        if let Some(old_parent) = world.get::<crate::ui::Parent>(entity).map(|p| p.0)
            && old_parent != target
            && world.is_alive(old_parent)
            && let Some(children) = world.get_mut::<crate::ui::Children>(old_parent)
        {
            children.0.retain(|&child| child != entity);
        }
        world.insert(entity, crate::ui::Parent(target));
    }
    if let Some(children) = world.get_mut::<crate::ui::Children>(target) {
        children
            .0
            .retain(|&child| Some(child) != rotary && Some(child) != cursor);
        if let Some(entity) = rotary {
            children.0.push(entity);
        }
        if let Some(entity) = cursor {
            children.0.push(entity);
        }
    } else {
        let mut list = alloc::vec::Vec::with_capacity(2);
        if let Some(entity) = rotary {
            list.push(entity);
        }
        if let Some(entity) = cursor {
            list.push(entity);
        }
        world.insert(target, crate::ui::Children(list));
    }
    for entity in [rotary, cursor].into_iter().flatten() {
        world.invalidate(entity);
    }
    world.invalidate(target);
}

#[cfg(test)]
#[path = "../../../tests/unit/input/feedback/tests.rs"]
mod tests;
