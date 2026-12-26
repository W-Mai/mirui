use super::{ScrollConfig, ScrollOffset};
use crate::ecs::{Entity, World};
use crate::types::{Fixed, Rect};

/// Callback returning `(adjusted_viewport, content_width, content_height)` for a virtualized
/// scroll container.
pub(crate) type VirtualScrollMetricsFn = fn(&World, Entity, Rect) -> Option<(Rect, Fixed, Fixed)>;

/// Optional virtualized scroll-metrics callback attached by widgets that virtualize their content
/// and/or inset their scrollable viewport (e.g. pinned gutters), keeping `scroll` decoupled from
/// concrete widgets and preserving linker DCE.
#[derive(Clone, Copy)]
pub(crate) struct VirtualScrollMetrics(pub(crate) VirtualScrollMetricsFn);

impl crate::ecs::Component for VirtualScrollMetrics {}

fn descendant_extent(world: &World, entity: Entity) -> Option<(Fixed, Fixed)> {
    // Layout retains the last rect of a hidden subtree for reuse when it returns.
    if crate::ui::branch::is_authored_hidden(world, entity)
        || crate::anim::is_exiting(world, entity)
    {
        return None;
    }
    let rect = world.get::<crate::ui::ComputedRect>(entity)?.0;
    let mut right = rect.x + rect.w;
    let mut bottom = rect.y + rect.h;
    // Descendants outside a nested viewport cannot extend its parent's range.
    if world.has::<ScrollOffset>(entity)
        || world
            .get::<crate::ui::Style>(entity)
            .is_some_and(|style| style.clip_children)
    {
        return Some((right, bottom));
    }
    if let Some(children) = world.get::<crate::ui::Children>(entity) {
        for &child in &children.0 {
            if let Some((child_right, child_bottom)) = descendant_extent(world, child) {
                right = right.max(child_right);
                bottom = bottom.max(child_bottom);
            }
        }
    }
    Some((right, bottom))
}

/// Scrollable geometry from the most recent successful layout. Absent before the first layout.
///
/// Configure content extents through [`ScrollConfig`]; changing configuration does not update this snapshot until layout succeeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollBounds {
    pub viewport_width: Fixed,
    pub viewport_height: Fixed,
    pub content_width: Fixed,
    pub content_height: Fixed,
    pub max_x: Fixed,
    pub max_y: Fixed,
}

impl crate::ecs::Component for ScrollBounds {}

pub(crate) fn scroll_bounds(world: &World, entity: Entity) -> Option<ScrollBounds> {
    let style = world.get::<crate::ui::Style>(entity);
    let rect = world.get::<crate::ui::ComputedRect>(entity)?.0;
    let mut viewport =
        crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect, style);
    let mut content_width = viewport.w;
    let mut content_height = viewport.h;
    if let Some(children) = world.get::<crate::ui::Children>(entity) {
        for &child in &children.0 {
            if let Some((right, bottom)) = descendant_extent(world, child) {
                content_width = content_width.max(right - viewport.x);
                content_height = content_height.max(bottom - viewport.y);
            }
        }
    }
    if let Some(config) = world.get::<ScrollConfig>(entity) {
        if config.content_width > Fixed::ZERO {
            content_width = config.content_width;
        }
        if config.content_height > Fixed::ZERO {
            content_height = config.content_height;
        }
    }
    if let Some((horizontal, extent)) = crate::ui::widgets::lazy_list::content_extent(world, entity)
    {
        if horizontal {
            content_width = extent;
            content_height = viewport.h;
        } else {
            content_height = extent;
            content_width = viewport.w;
        }
    }
    if let Some((body_h, table_w, table_h)) =
        crate::ui::widgets::table::scroll_metrics(world, entity, viewport)
    {
        viewport.h = body_h;
        content_width = table_w;
        content_height = table_h;
    }
    if let Some(provider) = world.get::<VirtualScrollMetrics>(entity)
        && let Some((adjusted_viewport, virtual_w, virtual_h)) =
            (provider.0)(world, entity, viewport)
    {
        viewport = adjusted_viewport;
        content_width = virtual_w;
        content_height = virtual_h;
    }
    Some(ScrollBounds {
        viewport_width: viewport.w,
        viewport_height: viewport.h,
        content_width,
        content_height,
        max_x: (content_width - viewport.w).max(Fixed::ZERO),
        max_y: (content_height - viewport.h).max(Fixed::ZERO),
    })
}

pub(crate) fn reserve(world: &mut World, max_id: u32, additional: usize) {
    if let Some(drag) = world.resource::<super::ScrollDragState>() {
        (drag.driver.reserve)(world, max_id, additional);
    }
}

pub(crate) fn publish(world: &mut World, entities: &[Entity]) {
    if let Some(drag) = world.resource::<super::ScrollDragState>() {
        (drag.driver.publish)(world, entities);
    }
}

pub(super) fn publish_changes(world: &mut World, entities: &[Entity]) {
    let mut index = 0;
    while let Some(entity) = world
        .storage::<ScrollBounds>()
        .and_then(|storage| storage.entities().get(index))
        .copied()
    {
        if !world.has::<ScrollOffset>(entity) || !entities.contains(&entity) {
            world.remove::<ScrollBounds>(entity);
            crate::ui::view::ViewRegistry::component_published::<ScrollBounds>(world, entity);
        } else {
            index += 1;
        }
    }
    for &entity in entities {
        let Some(&offset) = world.get::<ScrollOffset>(entity) else {
            continue;
        };
        let Some(bounds) = scroll_bounds(world, entity) else {
            continue;
        };
        if let Some(previous) = world.get::<ScrollBounds>(entity) {
            if *previous == bounds {
                continue;
            }
            // An idle viewport has no motion tick to clear a former scroll
            // position. Preserve the other axis and authored initial offsets.
            let mut next = offset;
            if previous.max_x > Fixed::ZERO && bounds.max_x == Fixed::ZERO {
                next.x = Fixed::ZERO;
            }
            if previous.max_y > Fixed::ZERO && bounds.max_y == Fixed::ZERO {
                next.y = Fixed::ZERO;
            }
            if offset != next {
                *world.get_mut::<ScrollOffset>(entity).unwrap() = next;
                world.invalidate_visual(entity);
            }
        }
        world.insert(entity, bounds);
        crate::ui::view::ViewRegistry::component_published::<ScrollBounds>(world, entity);
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/input/event/scroll/bounds/tests.rs"]
mod tests;
