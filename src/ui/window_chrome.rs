//! Declarative custom window drag region (`WindowDragRegion`) for integrated titlebars.
//!
//! Attach `[WindowDragRegion]` to a titlebar container (`Row`, `View`, etc.) so
//! clicking unoccupied titlebar space initiates a native OS window drag and
//! double-clicking runs the native titlebar double-click action (zoom, minimize,
//! or none per system preference on macOS; toggle maximize elsewhere), while
//! interactive child widgets (buttons, inputs, sliders, scroll containers, or
//! custom listeners) naturally win hit-testing.

use crate::ecs::{Entity, World};
#[cfg(feature = "std")]
use crate::input::event::entity_or_ancestor_disabled;
#[cfg(feature = "std")]
use crate::input::event::focus::Focusable;
#[cfg(feature = "std")]
use crate::input::event::scroll::ScrollConfig;
use crate::types::Fixed;
#[cfg(feature = "std")]
use crate::ui::{Parent, ViewRegistry};

/// Maximum interval between two clicks on a [`WindowDragRegion`] to trigger
/// window maximize/zoom toggle (matches standard desktop double-click cadence).
#[cfg(feature = "std")]
const DOUBLE_CLICK_MAX_MS: u32 = 400;

/// Maximum logical pointer travel (L-infinity norm) between two clicks of a
/// titlebar double-click.
#[cfg(feature = "std")]
const DOUBLE_CLICK_MAX_DELTA: i32 = 6;

/// Zero-size marker component designating a layout container as a native window
/// drag region inside an integrated or borderless window.
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowDragRegion;

const _: () = assert!(core::mem::size_of::<WindowDragRegion>() == 0);

impl WindowDragRegion {
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug, Default)]
struct WindowDragTracker {
    last_region: Option<Entity>,
    last_ms: u32,
    last_x: Fixed,
    last_y: Fixed,
    has_last: bool,
}

#[cfg(feature = "std")]
fn is_pointer_interaction_event(kind: core::any::TypeId) -> bool {
    use crate::input::event::gesture::{DragCancel, DragEnd, DragMove, DragStart, LongPress, Tap};
    use crate::input::event::input::{PointerDown, PointerUp};
    use crate::input::event::press::{Pressed, Released};
    use core::any::TypeId;

    kind == TypeId::of::<Tap>()
        || kind == TypeId::of::<PointerDown>()
        || kind == TypeId::of::<PointerUp>()
        || kind == TypeId::of::<Pressed>()
        || kind == TypeId::of::<Released>()
        || kind == TypeId::of::<DragStart>()
        || kind == TypeId::of::<DragMove>()
        || kind == TypeId::of::<DragEnd>()
        || kind == TypeId::of::<DragCancel>()
        || kind == TypeId::of::<LongPress>()
}

/// Returns `true` when `entity` is an interactive control that should claim
/// pointer input instead of letting a surrounding [`WindowDragRegion`] drag
/// the OS window.
#[cfg(feature = "std")]
fn is_interactive_barrier(world: &World, entity: Entity) -> bool {
    if world.has::<Focusable>(entity) || world.has::<ScrollConfig>(entity) {
        return true;
    }
    if crate::input::event::runtime::has_entity_any_listener(
        world,
        entity,
        is_pointer_interaction_event,
    )
    .unwrap_or(false)
    {
        return true;
    }
    if let Some(registry) = world.resource::<ViewRegistry>()
        && registry.entity_has_input_hook(world, entity)
    {
        return true;
    }
    false
}

/// Walk upward from the topmost hit `start` entity to determine whether this
/// press lands on an unoccupied [`WindowDragRegion`].
///
/// Returns `Some(region_entity)` when `start` or a non-interactive ancestor
/// carries [`WindowDragRegion`]; returns `None` as soon as an interactive
/// descendant widget sits between `start` and the drag region.
#[cfg(feature = "std")]
pub(crate) fn resolve_drag_region(world: &World, start: Entity) -> Option<Entity> {
    world.storage::<WindowDragRegion>()?;
    let limit = world.live_entity_count();
    let mut current = Some(start);
    let mut steps = 0;
    while let Some(entity) = current {
        if steps > limit {
            break;
        }
        steps += 1;
        if world.has::<WindowDragRegion>(entity) {
            return (!entity_or_ancestor_disabled(world, entity)).then_some(entity);
        }
        if is_interactive_barrier(world, entity) {
            return None;
        }
        current = world.get::<Parent>(entity).map(|parent| parent.0);
    }
    None
}

/// Handle a primary mouse `PointerDown` against an unoccupied [`WindowDragRegion`].
///
/// Returns `true` when a desktop [`crate::surface::WindowControl`] is installed
/// and either `start_drag` (single press) or `titlebar_double_click` (double-click)
/// was scheduled. On platforms without `WindowControl`, returns `false`.
#[cfg(feature = "std")]
pub(crate) fn try_handle_window_drag(
    world: &mut World,
    target: Entity,
    x: Fixed,
    y: Fixed,
    now_ms: u32,
) -> bool {
    let Some(region) = resolve_drag_region(world, target) else {
        return false;
    };
    let Some(control) = world.resource::<crate::surface::WindowControl>().cloned() else {
        return false;
    };
    if !control.state_untracked().available {
        return false;
    }

    let max_delta = Fixed::from_int(DOUBLE_CLICK_MAX_DELTA);
    let is_double_click = world
        .resource::<WindowDragTracker>()
        .copied()
        .is_some_and(|tracker| {
            tracker.has_last
                && tracker.last_region == Some(region)
                && now_ms.wrapping_sub(tracker.last_ms) <= DOUBLE_CLICK_MAX_MS
                && (x - tracker.last_x).abs() <= max_delta
                && (y - tracker.last_y).abs() <= max_delta
        });

    if is_double_click {
        world.insert_resource(WindowDragTracker::default());
        control.titlebar_double_click();
    } else {
        world.insert_resource(WindowDragTracker {
            last_region: Some(region),
            last_ms: now_ms,
            last_x: x,
            last_y: y,
            has_last: true,
        });
        control.start_drag();
    }
    true
}

#[cfg(not(feature = "std"))]
#[inline]
pub(crate) fn try_handle_window_drag(
    _world: &mut World,
    _target: Entity,
    _x: Fixed,
    _y: Fixed,
    _now_ms: u32,
) -> bool {
    false
}

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/ui/window_chrome.rs"]
mod tests;
