//! Cross-surface hover cursor component and zero-allocation cursor resolution system.

use crate::ecs::{Entity, World};
use crate::input::event::gesture::GestureSystem;
use crate::input::event::hit_test::hit_test;
use crate::input::event::{PointerCursor, entity_or_ancestor_disabled, raw_pointer_capture_target};
use crate::surface::DisplayInfo;
use crate::types::Fixed;
use crate::ui::{IgnoreHitTest, Parent, ViewRegistry};

pub use crate::surface::CursorIcon;

/// Attaches a hover/drag mouse cursor icon to a widget node (1 byte, zero allocations).
///
/// Resolved bottom-up from the active dragged/captured entity or topmost hovered entity
/// toward the root. Explicit [`HoverCursor`] overrides built-in widget cursor hooks
/// registered on active [`crate::ui::View`] descriptors.
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HoverCursor(pub CursorIcon);

const _: () = assert!(core::mem::size_of::<HoverCursor>() == 1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HitCacheKey {
    x: Fixed,
    y: Fixed,
    present: bool,
    hover_capable: bool,
    geometry_revision: u64,
    membership_revision: u64,
}

/// Resource tracking the resolved and surface-applied cursor icon without allocations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolvedCursor {
    pub current: CursorIcon,
    pub(crate) applied: CursorIcon,
    cache_key: HitCacheKey,
    cached_hit: Option<Entity>,
    cache_valid: bool,
}

fn active_cursor_override(world: &World) -> Option<CursorIcon> {
    let registry = world.resource::<ViewRegistry>()?;
    for &hook in registry.active_cursor_hooks() {
        if let Some(icon) = hook(world) {
            return Some(icon);
        }
    }
    None
}

fn resolve_from_entity(
    world: &World,
    start: Entity,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> CursorIcon {
    let hooks = world
        .resource::<ViewRegistry>()
        .map_or(&[][..], ViewRegistry::cursor_hooks);
    let limit = world.live_entity_count();
    let mut current = Some(start);
    let mut steps = 0;
    while let Some(entity) = current {
        if steps > limit {
            break;
        }
        steps += 1;
        if world.has::<IgnoreHitTest>(entity) {
            current = world.get::<Parent>(entity).map(|parent| parent.0);
            continue;
        }
        if let Some(explicit) = world.get::<HoverCursor>(entity) {
            return explicit.0;
        }
        if !hooks.is_empty() {
            let is_start = entity == start;
            let mut enabled_cache: Option<bool> = None;
            for hook in hooks {
                if world.has_type_ref(entity, &hook.component) {
                    let enabled = *enabled_cache
                        .get_or_insert_with(|| !entity_or_ancestor_disabled(world, entity));
                    if let Some(icon) =
                        (hook.resolve)(world, entity, is_start, enabled, pointer_pos)
                    {
                        return icon;
                    }
                }
            }
        }
        current = world.get::<Parent>(entity).map(|parent| parent.0);
    }
    CursorIcon::Default
}

fn compute_hover_hit(world: &World, x: Fixed, y: Fixed) -> Option<Entity> {
    let root = super::layers::AppLayers::render_root_in(world)?;
    let info = world.resource::<DisplayInfo>()?;
    hit_test(world, root, x, y, info.width, info.height)
}

/// Resolve the active [`CursorIcon`] for `world` and store it in [`ResolvedCursor`].
///
/// Reuses the cached hit target whenever pointer position, geometry, and component
/// membership are unchanged so idle frames perform zero hit-tests and zero allocations.
pub(crate) fn cursor_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    if let Some(active) = active_cursor_override(world) {
        update_resolved_cursor(world, active, None);
        return Ok(());
    }

    let pointer = world
        .resource::<PointerCursor>()
        .copied()
        .unwrap_or_default();

    let captured = raw_pointer_capture_target(world, pointer.kind, pointer.id).or_else(|| {
        pointer
            .down
            .then(|| {
                world
                    .resource::<GestureSystem>()
                    .and_then(|gs| gs.recognizer.captured_target())
            })
            .flatten()
    });

    let pointer_pos = pointer.present.then_some((pointer.x, pointer.y));

    if let Some(target) = captured {
        let icon = resolve_from_entity(world, target, pointer_pos);
        update_resolved_cursor(world, icon, None);
        return Ok(());
    }

    if !pointer.present || !pointer.hover_capable {
        update_resolved_cursor(world, CursorIcon::Default, None);
        return Ok(());
    }

    let key = HitCacheKey {
        x: pointer.x,
        y: pointer.y,
        present: pointer.present,
        hover_capable: pointer.hover_capable,
        geometry_revision: crate::input::event::hit_test::geometry_revision(world),
        membership_revision: world.membership_revision(),
    };

    let cached = world
        .resource::<ResolvedCursor>()
        .filter(|res| res.cache_valid && res.cache_key == key)
        .map(|res| res.cached_hit);

    let hit = match cached {
        Some(hit) => hit.filter(|&e| world.is_alive(e)),
        None => compute_hover_hit(world, pointer.x, pointer.y),
    };

    let icon = hit.map_or(CursorIcon::Default, |target| {
        resolve_from_entity(world, target, pointer_pos)
    });
    update_resolved_cursor(world, icon, Some((key, hit)));
    Ok(())
}

fn update_resolved_cursor(
    world: &mut World,
    icon: CursorIcon,
    hit_cache: Option<(HitCacheKey, Option<Entity>)>,
) {
    if let Some(resolved) = world.resource_mut::<ResolvedCursor>() {
        resolved.current = icon;
        match hit_cache {
            Some((key, hit)) => {
                resolved.cache_key = key;
                resolved.cached_hit = hit;
                resolved.cache_valid = true;
            }
            None => {
                resolved.cache_valid = false;
                resolved.cached_hit = None;
            }
        }
    } else {
        let (cache_key, cached_hit, cache_valid) = match hit_cache {
            Some((key, hit)) => (key, hit, true),
            None => (HitCacheKey::default(), None, false),
        };
        world.insert_resource(ResolvedCursor {
            current: icon,
            applied: CursorIcon::Default,
            cache_key,
            cached_hit,
            cache_valid,
        });
    }
}

crate::ecs::system::framework_system!(pub cursor_system, PreRender);

#[cfg(test)]
#[path = "../../tests/unit/ui/cursor.rs"]
mod tests;
