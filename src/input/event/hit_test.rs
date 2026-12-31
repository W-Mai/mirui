use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::input::event::scroll::ScrollOffset;
use crate::types::{Fixed, Point, Rect, Transform, Transform3D};
use crate::ui::layout::SnapshotTree;
use crate::ui::{HitTarget, HoverCursor, IgnoreHitTest, WindowDragRegion};

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitShape {
    Rect(Rect),
    TransformedRect { rect: Rect, inverse: Transform },
    Quad([Point; 4]),
}

const HIT_INTERACTIVE: u8 = 1 << 0;
const HIT_DROP_TARGET: u8 = 1 << 1;

#[derive(Clone, Copy, PartialEq, Eq)]
struct HitGeometry {
    entity: Entity,
    shape: HitShape,
    scroll_clip: Option<Rect>,
    flags: u8,
}

/// Layout-derived input geometry retained between pointer events.
///
/// Only explicit input targets and scroll viewports occupy this buffer. Its
/// allocation is owned by the world and reused by every layout pass.
#[derive(Default)]
struct HitTestGeometry {
    root: Option<Entity>,
    prepared_root: Option<Entity>,
    logical_w: u16,
    logical_h: u16,
    revision: u64,
    layout_revision: u64,
    visual_revision: u64,
    geometry_group_revision: u64,
    preparation_blocked: bool,
    entries: Vec<HitGeometry>,
}

fn is_hit_target(world: &World, entity: Entity) -> bool {
    !world.has::<IgnoreHitTest>(entity)
        && (world.has::<HitTarget>(entity)
            || world.has::<ScrollOffset>(entity)
            || world.has::<super::drag_drop::Draggable>(entity)
            || world.has::<HoverCursor>(entity)
            || world.has::<WindowDragRegion>(entity)
            || world.has::<crate::ui::widgets::Tooltip>(entity)
            || world.has::<crate::ui::widgets::ContextMenu>(entity))
}

fn hit_flags(world: &World, entity: Entity) -> u8 {
    if world.has::<IgnoreHitTest>(entity) {
        return 0;
    }
    let mut flags = 0;
    if world.has::<HitTarget>(entity)
        || world.has::<ScrollOffset>(entity)
        || world.has::<super::drag_drop::Draggable>(entity)
        || world.has::<HoverCursor>(entity)
        || world.has::<WindowDragRegion>(entity)
        || world.has::<crate::ui::widgets::Tooltip>(entity)
        || world.has::<crate::ui::widgets::ContextMenu>(entity)
    {
        flags |= HIT_INTERACTIVE;
    }
    if world.has::<super::drag_drop::DropTarget>(entity) {
        flags |= HIT_DROP_TARGET;
    }
    flags
}

impl HitGeometry {
    fn contains(&self, point: Point) -> bool {
        if !self.scroll_clip.is_none_or(|clip| inside(clip, point)) {
            return false;
        }
        match self.shape {
            HitShape::Rect(rect) => inside(rect, point),
            HitShape::TransformedRect { rect, inverse } => inside(rect, inverse.apply_point(point)),
            HitShape::Quad(quad) => crate::types::transform_3d::point_in_quad(&quad, point),
        }
    }
}

fn count_potential_targets(world: &World, entity: Entity) -> usize {
    if world.get::<crate::ui::Widget>(entity).is_none()
        || world.get::<crate::ui::Style>(entity).is_none()
    {
        return 0;
    }
    let mut count = usize::from(hit_flags(world, entity) != 0);
    count = count.saturating_add(crate::ui::widgets::scrollbar::potential_extra_targets(
        world, entity,
    ));
    if let Some(children) = world.get::<crate::ui::Children>(entity) {
        for &child in &children.0 {
            count = count.saturating_add(count_potential_targets(world, child));
        }
    }
    count
}

impl HitTestGeometry {
    fn matches(&self, root: Entity, logical_w: u16, logical_h: u16) -> bool {
        self.root == Some(root) && self.logical_w == logical_w && self.logical_h == logical_h
    }
}

struct GeometryWriter<'a> {
    entries: &'a mut Vec<HitGeometry>,
    used: usize,
    changed: bool,
}

impl GeometryWriter<'_> {
    fn record(&mut self, entry: HitGeometry) {
        if let Some(previous) = self.entries.get_mut(self.used) {
            if *previous != entry {
                *previous = entry;
                self.changed = true;
            }
        } else {
            self.entries.push(entry);
            self.changed = true;
        }
        self.used += 1;
    }

    fn finish(&mut self) {
        if self.entries.len() != self.used {
            self.entries.truncate(self.used);
            self.changed = true;
        }
    }
}

pub(crate) fn geometry_matches(
    world: &World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
) -> bool {
    world
        .resource::<HitTestGeometry>()
        .is_some_and(|geometry| geometry.matches(root, logical_w, logical_h))
}

pub(crate) fn geometry_revision(world: &World) -> u64 {
    world
        .resource::<HitTestGeometry>()
        .map_or(0, |geometry| geometry.revision)
}

pub(super) fn geometry_viewport(world: &World) -> Option<(Entity, u16, u16)> {
    let geometry = world.resource::<HitTestGeometry>()?;
    if geometry.preparation_blocked {
        return None;
    }
    Some((geometry.root?, geometry.logical_w, geometry.logical_h))
}

#[inline]
pub(crate) fn prepare_geometry_tracking(world: &mut World) {
    if world.geometry_watches_registered() {
        return;
    }
    register_geometry_watches(world);
}

#[cold]
#[inline(never)]
fn register_geometry_watches(world: &mut World) {
    use crate::ecs::world::RevisionGroup;
    macro_rules! watch_non_style_geometry {
        ($($ty:ty),+ $(,)?) => {
            $(
                world.watch_component_in_group::<$ty>(RevisionGroup::Geometry);
                world.watch_component_in_group::<$ty>(RevisionGroup::NonStyleGeometry);
            )+
        };
    }
    world.watch_component_revision::<crate::ui::dirty::Dirty>();
    world.watch_component_revision::<crate::ui::dirty::VisualDirty>();
    watch_non_style_geometry!(
        crate::ui::widgets::transform::WidgetTransform,
        crate::ui::widgets::transform_3d::WidgetTransform3D,
        crate::ui::widgets::transform_3d::TransformOrigin,
        ScrollOffset,
        HitTarget,
        HoverCursor,
        WindowDragRegion,
        crate::ui::widgets::Tooltip,
        crate::ui::widgets::ContextMenu,
        IgnoreHitTest,
        super::drag_drop::Draggable,
        super::drag_drop::DropTarget,
        crate::ui::Hidden,
        crate::ui::branch::CachedBranchVisibility,
        crate::anim::Exiting,
        crate::ui::widgets::BackgroundBlur,
        crate::text::TextPath,
        crate::ui::dirty::PaintInflate,
        crate::ui::OffscreenRender,
        crate::ui::NodeOpacity,
        crate::ui::widgets::FollowBounds,
        crate::ui::SafeAreaPadding,
        crate::ui::IgnoreSafeArea,
        crate::ui::ConcentricRadius,
        crate::ui::FollowContour,
    );
    world.watch_component_in_group::<crate::ui::ComputedRect>(RevisionGroup::Geometry);
    world.watch_component_in_group::<crate::ui::state::UserState>(RevisionGroup::State);
    world.watch_component_in_group::<crate::ui::state::InteractionState>(RevisionGroup::State);
    world.mark_geometry_watches_registered();
}

pub(crate) fn set_preparation_blocked(world: &mut World, blocked: bool) {
    if let Some(geometry) = world.resource_mut::<HitTestGeometry>() {
        geometry.preparation_blocked = blocked;
    } else if blocked {
        world.insert_resource(HitTestGeometry {
            preparation_blocked: true,
            ..HitTestGeometry::default()
        });
    }
}

pub(crate) fn preparation_blocked(world: &World) -> bool {
    world
        .resource::<HitTestGeometry>()
        .is_some_and(|geometry| geometry.preparation_blocked)
}

pub(crate) fn geometry_changes(world: &World) -> (bool, bool) {
    world
        .resource::<HitTestGeometry>()
        .map_or((true, true), |geometry| {
            (
                geometry.layout_revision != world.component_revision::<crate::ui::dirty::Dirty>(),
                geometry.visual_revision
                    != world.component_revision::<crate::ui::dirty::VisualDirty>(),
            )
        })
}

pub(crate) fn invalidate_hit_test_geometry(world: &mut World) {
    if let Some(geometry) = world.resource_mut::<HitTestGeometry>() {
        geometry.root = None;
        geometry.revision = geometry.revision.wrapping_add(1);
    }
}

fn shifted(rect: Rect, scroll: (Fixed, Fixed)) -> Rect {
    Rect {
        x: rect.x - scroll.0,
        y: rect.y - scroll.1,
        w: rect.w,
        h: rect.h,
    }
}

fn inside(rect: Rect, point: Point) -> bool {
    point.x >= rect.x && point.x < rect.x + rect.w && point.y >= rect.y && point.y < rect.y + rect.h
}

fn intersect_clip(parent: Option<Rect>, next: Rect) -> Option<Rect> {
    match parent {
        Some(parent) => Some(parent.intersect(&next).unwrap_or(Rect::ZERO)),
        None => Some(next),
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_geometry(
    world: &World,
    tree: &SnapshotTree,
    node_idx: u32,
    entities: &[Entity],
    index: &mut usize,
    scroll: (Fixed, Fixed),
    scroll_clip: Option<Rect>,
    parent_2d: Transform,
    parent_3d: Transform3D,
    writer: &mut GeometryWriter<'_>,
    subtree_end: &dyn Fn(usize) -> Option<usize>,
) {
    let Some(&entity) = entities.get(*index) else {
        return;
    };
    let Some(node) = tree.get(node_idx) else {
        return;
    };
    if crate::ui::branch::is_effectively_hidden(world, entity)
        || crate::anim::is_exiting(world, entity)
    {
        *index = subtree_end(*index)
            .unwrap_or_else(|| *index + crate::ui::render_system::count_nodes(tree, node_idx));
        return;
    }
    *index += 1;

    let scroll_clip = crate::ui::widgets::follow_bounds::clip(world, entity)
        .map_or(scroll_clip, |clip| intersect_clip(scroll_clip, clip));

    let rect = shifted(node.rect, scroll);
    let (effective_2d, effective_3d) =
        crate::ui::geometry::render_transforms(parent_2d, parent_3d, world, entity, rect);

    let flags = hit_flags(world, entity);
    if flags != 0 {
        let shape = if effective_3d.is_identity() {
            if effective_2d.is_identity() {
                Some(HitShape::Rect(rect))
            } else {
                effective_2d
                    .inverse()
                    .map(|inverse| HitShape::TransformedRect { rect, inverse })
            }
        } else {
            effective_3d.apply_rect(rect).map(HitShape::Quad)
        };
        if let Some(shape) = shape {
            writer.record(HitGeometry {
                entity,
                shape,
                scroll_clip,
                flags,
            });
        }
    }

    let offset = world.get::<ScrollOffset>(entity);
    let style = world.get::<crate::ui::Style>(entity);
    let child_scroll = offset.map_or(scroll, |offset| (scroll.0 + offset.x, scroll.1 + offset.y));
    let child_clip = if offset.is_some() || style.is_some_and(|style| style.clip_children) {
        let viewport_rect =
            crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect, style);
        let bounds =
            crate::ui::geometry::transformed_clip_bounds(viewport_rect, effective_2d, effective_3d)
                .unwrap_or(Rect::ZERO);
        intersect_clip(scroll_clip, bounds)
    } else {
        scroll_clip
    };

    for child_idx in node.child_indices() {
        collect_geometry(
            world,
            tree,
            child_idx,
            entities,
            index,
            child_scroll,
            child_clip,
            effective_2d,
            effective_3d,
            writer,
            subtree_end,
        );
    }

    // Pinned table headers and overlay scrollbars paint after children; record their
    // interactive rects after children so clicking a sticky header or floating thumb
    // beats scrolled child rows.
    if flags & HIT_INTERACTIVE != 0 {
        let mut record_overlay_rect = |overlay: Rect| {
            let shape = if effective_3d.is_identity() {
                if effective_2d.is_identity() {
                    Some(HitShape::Rect(overlay))
                } else {
                    effective_2d
                        .inverse()
                        .map(|inverse| HitShape::TransformedRect {
                            rect: overlay,
                            inverse,
                        })
                }
            } else {
                effective_3d.apply_rect(overlay).map(HitShape::Quad)
            };
            if let Some(shape) = shape {
                writer.record(HitGeometry {
                    entity,
                    shape,
                    scroll_clip,
                    flags: HIT_INTERACTIVE,
                });
            }
        };
        if let Some(header) = crate::ui::widgets::table::header_hit_rect(world, entity, rect, style)
        {
            record_overlay_rect(header);
        }
        for track in crate::ui::widgets::scrollbar::overlay_hit_rects(world, entity, rect, style)
            .into_iter()
            .flatten()
        {
            record_overlay_rect(track);
        }
    }
}

pub(crate) fn sync_unchanged_layout_revision(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    expected_geom_rev: u64,
    final_geom_rev: u64,
) {
    let layout_rev = world.component_revision::<crate::ui::dirty::Dirty>();
    if let Some(geometry) = world.resource_mut::<HitTestGeometry>()
        && geometry.matches(root, logical_w, logical_h)
        && (geometry.geometry_group_revision == expected_geom_rev
            || geometry.geometry_group_revision == final_geom_rev)
    {
        geometry.layout_revision = layout_rev;
        geometry.geometry_group_revision = final_geom_rev;
    }
}

/// Refresh retained input geometry from the layout snapshot produced in the
/// same pass. The backing allocation is cleared and reused.
pub(crate) fn update_hit_test_geometry(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    layout_tree: &SnapshotTree,
    entities: &[Entity],
    subtree_end: &dyn Fn(usize) -> Option<usize>,
) {
    prepare_geometry_tracking(world);
    let layout_rev = world.component_revision::<crate::ui::dirty::Dirty>();
    let visual_rev = world.component_revision::<crate::ui::dirty::VisualDirty>();
    let geom_rev = world.revision_group(crate::ecs::world::RevisionGroup::Geometry);
    let style_reconciled = world.is_watching_component_entities::<crate::ui::Style>()
        && !world.has_pending_component_changes();
    if style_reconciled
        && let Some(geometry) = world.resource_mut::<HitTestGeometry>()
        && geometry.matches(root, logical_w, logical_h)
        && geometry.layout_revision == layout_rev
        && geometry.geometry_group_revision == geom_rev
    {
        geometry.visual_revision = visual_rev;
        return;
    }
    rebuild_hit_test_geometry(
        world,
        root,
        logical_w,
        logical_h,
        layout_rev,
        visual_rev,
        geom_rev,
        layout_tree,
        entities,
        subtree_end,
    );
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn rebuild_hit_test_geometry(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    layout_rev: u64,
    visual_rev: u64,
    geom_rev: u64,
    layout_tree: &SnapshotTree,
    entities: &[Entity],
    subtree_end: &dyn Fn(usize) -> Option<usize>,
) {
    let mut geometry = world
        .take_resource_box::<HitTestGeometry>()
        .unwrap_or_default();
    let has_targets = world.storage::<HitTarget>().is_some_and(|s| !s.is_empty())
        || world
            .storage::<ScrollOffset>()
            .is_some_and(|s| !s.is_empty())
        || world
            .storage::<super::drag_drop::Draggable>()
            .is_some_and(|s| !s.is_empty())
        || world
            .storage::<super::drag_drop::DropTarget>()
            .is_some_and(|s| !s.is_empty())
        || world
            .storage::<HoverCursor>()
            .is_some_and(|s| !s.is_empty())
        || world
            .storage::<WindowDragRegion>()
            .is_some_and(|s| !s.is_empty())
        || world
            .storage::<crate::ui::widgets::Tooltip>()
            .is_some_and(|s| !s.is_empty())
        || world
            .storage::<crate::ui::widgets::ContextMenu>()
            .is_some_and(|s| !s.is_empty());
    if !has_targets {
        let changed = !geometry.entries.is_empty() || !geometry.matches(root, logical_w, logical_h);
        geometry.entries.clear();
        geometry.prepared_root = Some(root);
        geometry.root = Some(root);
        geometry.logical_w = logical_w;
        geometry.logical_h = logical_h;
        geometry.layout_revision = layout_rev;
        geometry.visual_revision = visual_rev;
        geometry.geometry_group_revision = geom_rev;
        if changed {
            geometry.revision = geometry.revision.wrapping_add(1);
        }
        world.put_resource_box(geometry);
        return;
    }
    if geometry.prepared_root != Some(root) {
        let target_count = count_potential_targets(world, root);
        geometry
            .entries
            .reserve(target_count.saturating_sub(geometry.entries.len()));
        geometry.prepared_root = Some(root);
    }
    let geometry_changed = !geometry.matches(root, logical_w, logical_h);
    let mut writer = GeometryWriter {
        entries: &mut geometry.entries,
        used: 0,
        changed: geometry_changed,
    };
    let mut index = 0;
    if !layout_tree.is_empty() {
        collect_geometry(
            world,
            layout_tree,
            SnapshotTree::ROOT,
            entities,
            &mut index,
            (Fixed::ZERO, Fixed::ZERO),
            None,
            Transform::IDENTITY,
            Transform3D::IDENTITY,
            &mut writer,
            subtree_end,
        );
    }
    writer.finish();
    let geometry_changed = writer.changed;
    geometry.root = Some(root);
    geometry.logical_w = logical_w;
    geometry.logical_h = logical_h;
    geometry.layout_revision = layout_rev;
    geometry.visual_revision = visual_rev;
    geometry.geometry_group_revision = geom_rev;
    if geometry_changed {
        geometry.revision = geometry.revision.wrapping_add(1);
    }
    world.put_resource_box(geometry);
}

/// Find the deepest input target containing the coordinate.
///
/// Ordinary visual widgets do not participate. Scroll viewports remain
/// candidates so a drag can begin over otherwise empty viewport space.
pub fn hit_test(
    world: &World,
    root: Entity,
    x: Fixed,
    y: Fixed,
    screen_w: u16,
    screen_h: u16,
) -> Option<Entity> {
    if crate::ui::branch::is_hidden_in_tree(world, root)
        || crate::anim::is_exiting_in_tree(world, root)
    {
        return None;
    }
    let geometry = world.resource::<HitTestGeometry>().filter(|geometry| {
        !geometry.preparation_blocked && geometry.matches(root, screen_w, screen_h)
    })?;
    let point = Point { x, y };
    let mut hit = None;
    for entry in &geometry.entries {
        if entry.flags & HIT_INTERACTIVE == 0 || !is_hit_target(world, entry.entity) {
            continue;
        }
        if entry.contains(point)
            && !crate::ui::branch::is_hidden_in_tree(world, entry.entity)
            && !crate::anim::is_exiting_in_tree(world, entry.entity)
        {
            hit = Some(entry.entity);
        }
    }
    hit
}

/// Find the topmost visible, enabled [`DropTarget`][super::drag_drop::DropTarget]
/// matching `group` at logical `(x, y)` while ignoring `dragged_source`'s subtree
/// and respecting occlusion from higher interactive widgets (such as modal scrims
/// on [`AppLayer::Top`][crate::ui::AppLayer::Top]). Performs zero heap allocations.
pub(crate) fn hit_test_drop_target(
    world: &World,
    x: Fixed,
    y: Fixed,
    group: u32,
    dragged_source: Entity,
) -> Option<Entity> {
    let root = crate::ui::layers::AppLayers::render_root_in(world)?;
    let geometry = world
        .resource::<HitTestGeometry>()
        .filter(|geometry| !geometry.preparation_blocked && geometry.root == Some(root))?;
    let point = Point { x, y };
    let mut best: Option<Entity> = None;
    for entry in &geometry.entries {
        if entry.entity == dragged_source
            || crate::ui::branch::is_in_subtree(world, dragged_source, entry.entity)
        {
            continue;
        }
        if !entry.contains(point)
            || crate::ui::branch::is_hidden_in_tree(world, entry.entity)
            || crate::anim::is_exiting_in_tree(world, entry.entity)
        {
            continue;
        }
        if entry.flags & HIT_DROP_TARGET != 0
            && !world.has::<IgnoreHitTest>(entry.entity)
            && world
                .get::<super::drag_drop::DropTarget>(entry.entity)
                .is_some_and(|target| target.accepts(group))
            && crate::ui::retained::enabled(world, entry.entity)
            && !super::entity_or_ancestor_disabled_or_blocked(world, entry.entity)
        {
            best = Some(entry.entity);
        } else if entry.flags & HIT_INTERACTIVE != 0
            && is_hit_target(world, entry.entity)
            && crate::ui::retained::enabled(world, entry.entity)
            && !super::entity_or_ancestor_disabled_or_blocked(world, entry.entity)
            && best.is_some_and(|current| {
                !crate::ui::branch::is_in_subtree(world, current, entry.entity)
            })
        {
            best = None;
        }
    }
    best
}

/// Map a logical surface coordinate `(x, y)` into `entity`'s pre-transform
/// local logical coordinate space (border origin at `(0, 0)`), matching
/// `PaintCtx::rect()`. Performs zero heap allocations.
pub(crate) fn local_point(world: &World, entity: Entity, x: Fixed, y: Fixed) -> (Fixed, Fixed) {
    let point = Point { x, y };
    if let Some(geometry) = world
        .resource::<HitTestGeometry>()
        .filter(|geometry| !geometry.preparation_blocked && geometry.root.is_some())
        && let Some(entry) = geometry.entries.iter().find(|entry| entry.entity == entity)
    {
        match entry.shape {
            HitShape::Rect(rect) => return (x - rect.x, y - rect.y),
            HitShape::TransformedRect { rect, inverse } => {
                let local = inverse.apply_point(point);
                return (local.x - rect.x, local.y - rect.y);
            }
            HitShape::Quad(_) => {}
        }
    }
    if let Some((rect, affine, projective)) =
        crate::ui::geometry::widget_render_geometry(world, entity)
    {
        let local = if !projective.is_identity() {
            projective
                .inverse()
                .and_then(|inverse| inverse.apply_point(point))
        } else if !affine.is_identity() {
            affine.inverse().map(|inverse| inverse.apply_point(point))
        } else {
            Some(point)
        };
        if let Some(local) = local {
            return (local.x - rect.x, local.y - rect.y);
        }
    }
    (x, y)
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/hit_test.rs"]
mod tests;
