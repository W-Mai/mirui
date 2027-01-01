use super::layout::{
    LayoutSnapshot, build_snapshot_tree, compute_layout_snapshot, reconcile_layout_snapshot,
    record_text_layout_failure, reset_paint_preparation,
};
use super::text_layout::{TextLayoutFailure, prepare_text_geometry, publish_text_geometry};
use super::{output_plan, prepared_paint, prepared_paint::PreparedPaint, scroll};
use crate::ecs::{Entity, World};
use crate::text::TextGeometry;
use crate::types::{Fixed, Point, Rect, Transform, Transform3D, Viewport};
use crate::ui::dirty::{DirtyRegions, PaintCoverage, RegionShift};
use crate::ui::geometry::transformed_clip_bounds;
use crate::ui::layout::{LayoutStyleReader, SnapshotTree, compute_snapshot_layout};
use crate::ui::state::{InteractionState, UserState};
use crate::ui::theme::WidgetState;
use crate::ui::view::ViewRegistry;
use crate::ui::{self, Outputs, Parent, Style, WidgetTexture};
use alloc::vec::Vec;

pub(super) fn resolve_widget_state(world: &World, entity: Entity) -> WidgetState {
    if let Some(states) = world
        .storage::<UserState>()
        .filter(|states| !states.is_empty())
    {
        let mut cur = Some(entity);
        while let Some(e) = cur {
            if matches!(states.get(e), Some(UserState::Disabled)) {
                return WidgetState::Disabled;
            }
            cur = world.get::<Parent>(e).map(|p| p.0);
        }
        if matches!(states.get(entity), Some(UserState::Errored)) {
            return WidgetState::Error;
        }
    }
    match world.get::<InteractionState>(entity) {
        Some(InteractionState::Pressed) => WidgetState::Pressed,
        Some(InteractionState::Hovered) => WidgetState::Hovered,
        None => WidgetState::Enabled,
    }
}

pub(super) fn quad_bbox(q: [Point; 4]) -> Rect {
    Rect::bounding_quad(&q)
}

fn affine_visual_bounds(
    world: &World,
    entity: Entity,
    rect: Rect,
    transform: Transform,
    output_scale: Fixed,
) -> Rect {
    let layout = transform.apply_rect_bbox(style_paint_bounds(world, entity, rect));
    crate::ui::widgets::text::path_text_ink_bounds(world, entity, rect, transform, output_scale)
        .map(|ink| layout.union(&ink))
        .unwrap_or(layout)
}

fn projective_visual_bounds(
    world: &World,
    entity: Entity,
    rect: Rect,
    transform: Transform3D,
    output_scale: Fixed,
) -> Option<Rect> {
    let layout = transform
        .apply_rect(style_paint_bounds(world, entity, rect))
        .map(quad_bbox)?;
    let ink = crate::ui::widgets::text::path_text_ink_bounds(
        world,
        entity,
        rect,
        Transform::IDENTITY,
        output_scale,
    )
    .and_then(|bounds| transform.apply_rect(bounds))
    .map(quad_bbox);
    Some(ink.map(|bounds| layout.union(&bounds)).unwrap_or(layout))
}

fn style_paint_bounds(_world: &World, _entity: Entity, rect: Rect) -> Rect {
    // DrawCommand::Border and Outline are strictly inward on `rect`.
    rect
}

pub(super) fn visual_bounds(
    world: &World,
    entity: Entity,
    rect: Rect,
    affine: Transform,
    projective: Transform3D,
    output_scale: Fixed,
) -> Rect {
    let bounds = if projective.is_identity() {
        affine_visual_bounds(world, entity, rect, affine, output_scale)
    } else {
        projective_visual_bounds(world, entity, rect, projective, output_scale).unwrap_or(rect)
    };
    if let Some(blur) = world.get::<crate::ui::widgets::BackgroundBlur>(entity) {
        let padding = blur.radius + blur.spread;
        if padding > Fixed::ZERO {
            return bounds.inflate(padding);
        }
    }
    bounds
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn planned_visual_bounds(
    world: &World,
    entity: Entity,
    rect: Rect,
    affine: &Transform,
    projective: &Transform3D,
    output_scale: Fixed,
    position: usize,
    plan: Option<&output_plan::TexturePlan>,
    preparation: Option<&PreparedPaint>,
) -> Rect {
    visible_paint_coverage(
        world,
        entity,
        rect,
        affine,
        projective,
        output_scale,
        position,
        plan,
        preparation,
    )
    .outer
}

#[allow(clippy::too_many_arguments)]
pub(super) fn visible_paint_coverage(
    world: &World,
    entity: Entity,
    rect: Rect,
    affine: &Transform,
    projective: &Transform3D,
    output_scale: Fixed,
    position: usize,
    plan: Option<&output_plan::TexturePlan>,
    preparation: Option<&PreparedPaint>,
) -> PaintCoverage {
    let coverage_preparation = preparation.filter(|_| plan.is_none());
    if let Some(coverage) = coverage_preparation.and_then(|prepared| prepared.get(position)) {
        return coverage;
    }
    let fallback = || {
        PaintCoverage::solid(visual_bounds(
            world,
            entity,
            rect,
            *affine,
            *projective,
            output_scale,
        ))
    };
    if !projective.is_identity()
        || affine.m00 != Fixed::ONE
        || affine.m11 != Fixed::ONE
        || affine.m01 != Fixed::ZERO
        || affine.m10 != Fixed::ZERO
    {
        return plan
            .and_then(|plan| plan.local_paint_bounds(position, rect))
            .and_then(|extra| transformed_clip_bounds(extra, *affine, *projective))
            .map_or_else(fallback, |extra| {
                fallback().union(PaintCoverage::solid(extra))
            });
    }
    let Some(registry) = world.resource::<ViewRegistry>() else {
        return fallback();
    };
    let mut coverage = PaintCoverage::EMPTY;
    let mut reusable = true;
    let matching =
        preparation.and_then(|prepared| prepared.matching_views(world, registry, entity, position));
    let mut index = 0;
    loop {
        if let Some(matching) = &matching {
            let Some(next) = matching.next_index(index) else {
                break;
            };
            index = next;
        }
        let Some(view) = registry.paint_at(index) else {
            break;
        };
        index += 1;
        if matching.is_none()
            && !view
                .component_filter_ref()
                .is_none_or(|ty| world.has_type_ref(entity, ty))
        {
            continue;
        }
        reusable &= view.measurement_reusable();
        let measured = view.measurement().and_then(|measure| {
            measure(world, entity, rect, output_scale, &|source| {
                plan.and_then(|plan| plan.output_layout(source))
            })
        });
        let next = match measured {
            Some(measured) if measured.coverage.is_empty() => PaintCoverage::EMPTY,
            Some(measured) if output_scale < Fixed::ONE => {
                PaintCoverage::solid(affine.apply_rect_bbox(measured.coverage.outer))
            }
            Some(measured) => PaintCoverage::frame(
                affine.apply_rect_bbox(measured.coverage.outer),
                affine.apply_rect_bbox(measured.coverage.excluded),
            ),
            None => fallback(),
        };
        coverage = coverage.union(next);
    }
    if registry.has_after_children_paint() {
        for view in registry.after_children_paint_iter() {
            if !view
                .component_filter_ref()
                .is_none_or(|ty| world.has_type_ref(entity, ty))
            {
                continue;
            }
            reusable &= view.measurement_reusable();
            let measured = view.measurement().and_then(|measure| {
                measure(world, entity, rect, output_scale, &|source| {
                    plan.and_then(|plan| plan.output_layout(source))
                })
            });
            let next = match measured {
                Some(measured) if measured.coverage.is_empty() => PaintCoverage::EMPTY,
                Some(measured) if output_scale < Fixed::ONE => {
                    PaintCoverage::solid(affine.apply_rect_bbox(measured.coverage.outer))
                }
                Some(measured) => PaintCoverage::frame(
                    affine.apply_rect_bbox(measured.coverage.outer),
                    affine.apply_rect_bbox(measured.coverage.excluded),
                ),
                None => fallback(),
            };
            coverage = coverage.union(next);
        }
    }
    if let Some(capture) = plan.and_then(|plan| plan.captured_paint_bounds(position, rect)) {
        coverage = coverage.union(PaintCoverage::solid(affine.apply_rect_bbox(capture)));
    }
    if reusable && let Some(preparation) = coverage_preparation {
        preparation.set(position, coverage);
    }
    coverage
}

#[inline]
fn union_rect_opt(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let x0 = a.x.min(b.x);
            let y0 = a.y.min(b.y);
            let x1 = (a.x + a.w).max(b.x + b.w);
            let y1 = (a.y + a.h).max(b.y + b.h);
            Some(Rect {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: y1 - y0,
            })
        }
        (a, b) => a.or(b),
    }
}

#[inline]
fn rect_contains_rect(outer: Rect, inner: Rect) -> bool {
    outer.w > Fixed::ZERO
        && outer.h > Fixed::ZERO
        && outer.x <= inner.x
        && outer.y <= inner.y
        && outer.x + outer.w >= inner.x + inner.w
        && outer.y + outer.h >= inner.y + inner.h
}

#[allow(clippy::too_many_arguments)]
fn seed_prev_rect_walk(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &mut World,
    entities: &[Entity],
    idx: &mut usize,
    parent_transform: &Transform,
    parent_3d: &Transform3D,
    output_scale: Fixed,
    track_scroll: bool,
    scroll_offset: (Fixed, Fixed),
    scroll_clip: Option<Rect>,
    parent_scroll: Option<Entity>,
    scroll_pixels: bool,
    ancestors_visible: bool,
    output_plan: Option<&output_plan::TexturePlan>,
    preparation: Option<&PreparedPaint>,
    mut node_rects: Option<&mut Vec<Rect>>,
    has_transforms_or_clips: &mut bool,
) -> Option<Rect> {
    #[cfg(feature = "perf")]
    crate::core::perf::probe_ack_full_node();
    if *idx >= entities.len() {
        return None;
    }
    let node = tree.get(node_idx)?;
    let pos = *idx;
    let entity = entities[pos];
    let visible = ancestors_visible
        && preparation
            .and_then(|prepared| prepared.cached_visibility(*idx))
            .map_or_else(
                || !ui::branch::is_effectively_hidden(world, entity),
                |visibility| visibility != prepared_paint::PaintVisibility::Hidden,
            );
    let shifted_rect = Rect {
        x: node.rect.x - scroll_offset.0,
        y: node.rect.y - scroll_offset.1,
        ..node.rect
    };
    if let Some(rects) = node_rects.as_deref_mut() {
        rects.push(shifted_rect);
    }
    let (tf, tf_3d) = prepared_paint::transforms(
        parent_transform,
        parent_3d,
        world,
        entity,
        shifted_rect,
        *idx,
        preparation,
    );
    if !tf.is_identity() || !tf_3d.is_identity() || !visible {
        *has_transforms_or_clips = true;
    }
    let current_scroll = if track_scroll {
        scroll::PaintedScroll::capture(
            world,
            entity,
            shifted_rect,
            scroll_clip,
            tf,
            tf_3d,
            parent_scroll,
        )
    } else {
        None
    };
    if let Some(mut painted) = current_scroll {
        painted.reusable &= scroll_pixels;
        world.insert(entity, painted);
    } else if track_scroll {
        world.remove::<scroll::PaintedScroll>(entity);
    }
    let mut coverage = if visible {
        preparation
            .and_then(|prepared| prepared.get(*idx))
            .unwrap_or_else(|| {
                visible_paint_coverage(
                    world,
                    entity,
                    shifted_rect,
                    &tf,
                    &tf_3d,
                    output_scale,
                    *idx,
                    output_plan,
                    None,
                )
            })
    } else {
        PaintCoverage::EMPTY
    };
    coverage = inflated_coverage(world, entity, shifted_rect, coverage);
    if let Some(clip) = scroll_clip {
        coverage = coverage.clipped(clip);
    }
    let coverage = coverage.pixel_aligned();
    if let Some(painted) = world.get_mut::<ui::dirty::PaintedCoverage>(entity) {
        painted.0 = coverage;
    } else {
        world.insert(entity, ui::dirty::PaintedCoverage(coverage));
    }
    ui::dirty::VisualDirty::acknowledge(world, entity);
    let mut subtree_bounds = (!coverage.is_empty()).then_some(coverage.outer);
    *idx += 1;
    if node.is_leaf() {
        if let Some(prepared) = preparation {
            prepared.set_subtree_bounds(pos, subtree_bounds.unwrap_or(Rect::ZERO));
        }
        return subtree_bounds;
    }
    let child_scroll = current_scroll.map_or(scroll_offset, |scroll| {
        (
            scroll_offset.0 + scroll.offset.x,
            scroll_offset.1 + scroll.offset.y,
        )
    });
    let is_scroll = current_scroll.is_some();
    let style = world.get::<Style>(entity);
    let child_clip = if is_scroll || style.is_some_and(|style| style.clip_children) {
        *has_transforms_or_clips = true;
        let viewport_rect =
            ui::widgets::scrollbar::scroll_viewport_rect(world, entity, shifted_rect, style);
        let area = transformed_clip_bounds(viewport_rect, tf, tf_3d).unwrap_or(Rect::ZERO);
        Some(scroll_clip.map_or(area, |clip| area.intersect(&clip).unwrap_or(Rect::ZERO)))
    } else {
        scroll_clip
    };
    let child_scroll_pixels =
        scroll_pixels && (!track_scroll || scroll::children_are_transferable(world, entity));
    for child_idx in node.child_indices() {
        let child_bounds = seed_prev_rect_walk(
            tree,
            child_idx,
            world,
            entities,
            idx,
            &tf,
            &tf_3d,
            output_scale,
            track_scroll,
            child_scroll,
            child_clip,
            if is_scroll {
                Some(entity)
            } else {
                parent_scroll
            },
            child_scroll_pixels,
            visible,
            output_plan,
            preparation,
            node_rects.as_deref_mut(),
            has_transforms_or_clips,
        );
        subtree_bounds = union_rect_opt(subtree_bounds, child_bounds);
    }
    if let Some(prepared) = preparation {
        prepared.set_subtree_bounds(pos, subtree_bounds.unwrap_or(Rect::ZERO));
    }
    subtree_bounds
}

/// Record paint bounds and acknowledge prepared damage after successfully drawing the full pending plan, including descendants moved by scroll transfers. Call before subsequent state changes; collecting damage does not advance these bounds.
pub fn seed_prev_rects(world: &mut World, root: Entity, transform: &Viewport) {
    acknowledge_paint(world, root, transform, false);
}

pub(crate) fn acknowledge_painted_frame(world: &mut World, root: Entity, transform: &Viewport) {
    acknowledge_paint(world, root, transform, true);
}

fn acknowledge_paint(world: &mut World, root: Entity, transform: &Viewport, prepared: bool) {
    crate::trace_span!("frame.seed_prev");
    {
        #[cfg(feature = "perf")]
        crate::trace_span!("paint.ack.scroll_baseline");
        scroll::PaintedScroll::invalidate_all(world);
    }
    let retired_paint = world
        .resource::<ui::dirty::ExactDirtyRegions>()
        .is_some_and(|regions| !regions.is_empty());
    if let Some(regions) = world.resource_mut::<ui::dirty::ExactDirtyRegions>() {
        regions.acknowledge();
    }
    let (logical_w, logical_h) = transform.logical_size();
    if let Some(mut snapshot) = world.take_resource_box::<LayoutSnapshot>() {
        if snapshot.matches(root, logical_w, logical_h) {
            let geom_rev = world.revision_group(crate::ecs::world::RevisionGroup::Geometry);
            let dirty_rev = world.component_revision::<ui::dirty::Dirty>();
            if prepared
                && !retired_paint
                && snapshot.paint_only_frame
                && world.is_watching_component_entities::<Style>()
                && !world.has_pending_component_changes()
                && snapshot.seeded_geometry_revision == Some(geom_rev)
                && snapshot.paint_only_dirty_revision == dirty_rev
                && snapshot.seeded_output_scale == transform.scale()
            {
                {
                    crate::trace_span!("paint.ack.walk");
                    #[cfg(feature = "perf")]
                    crate::core::perf::probe_ack_paint_only_call();
                    for &(entity, coverage) in &snapshot.visual_dirty_updates {
                        if !world.is_alive(entity) {
                            continue;
                        }
                        #[cfg(feature = "perf")]
                        crate::core::perf::probe_ack_paint_only_update();
                        if let Some(painted) = world.get_mut::<ui::dirty::PaintedCoverage>(entity) {
                            if painted.0 != coverage {
                                painted.0 = coverage;
                            }
                        } else {
                            world.insert(entity, ui::dirty::PaintedCoverage(coverage));
                        }
                        ui::dirty::VisualDirty::acknowledge(world, entity);
                    }
                }
                snapshot.paint_only_frame = false;
                world.put_resource_box(snapshot);
                return;
            }
            acknowledge_full_snapshot(
                world,
                root,
                transform,
                logical_w,
                logical_h,
                prepared,
                retired_paint,
                snapshot,
            );
            return;
        }
        world.put_resource_box(snapshot);
    }
    acknowledge_layout_fallback(world, root, transform, logical_w, logical_h);
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn acknowledge_full_snapshot(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
    logical_w: u16,
    logical_h: u16,
    prepared: bool,
    retired_paint: bool,
    mut snapshot: alloc::boxed::Box<LayoutSnapshot>,
) {
    #[cfg(feature = "perf")]
    crate::core::perf::probe_ack_full_call();
    if retired_paint {
        #[cfg(feature = "perf")]
        crate::trace_span!("paint.ack.retired");
        for root in snapshot.parked.roots() {
            world.clear_subtree_paint(root.entity);
        }
    }
    let output_plan = output_plan::take_plan(world);
    let mut idx = 0;
    let mut has_transforms_or_clips = false;
    snapshot.node_rects.clear();
    {
        crate::trace_span!("paint.ack.walk");
        let track_scroll = scroll::needs_tracking(world);
        if !snapshot.layout_tree.is_empty() {
            seed_prev_rect_walk(
                &snapshot.layout_tree,
                SnapshotTree::ROOT,
                world,
                &snapshot.entities,
                &mut idx,
                &Transform::IDENTITY,
                &Transform3D::IDENTITY,
                transform.scale(),
                track_scroll,
                (Fixed::ZERO, Fixed::ZERO),
                Some(Rect::new(0, 0, logical_w, logical_h)),
                None,
                true,
                !ui::branch::is_hidden_in_tree(world, root),
                output_plan.as_ref().filter(|plan| plan.matches_root(root)),
                prepared.then_some(&snapshot.prepared_paint),
                Some(&mut snapshot.node_rects),
                &mut has_transforms_or_clips,
            );
        }
    }
    output_plan::return_plan(world, output_plan);
    if world.geometry_watches_registered() && !retired_paint {
        let paint_rev = world
            .resource::<ViewRegistry>()
            .map_or(0, ViewRegistry::paint_revision);
        snapshot.seeded_geometry_revision =
            Some(world.revision_group(crate::ecs::world::RevisionGroup::Geometry));
        snapshot.seeded_non_style_geometry_revision =
            Some(world.revision_group(crate::ecs::world::RevisionGroup::NonStyleGeometry));
        snapshot.seeded_output_scale = transform.scale();
        snapshot.seeded_paint_revision = paint_rev;
        snapshot.seeded_has_transforms_or_clips = has_transforms_or_clips;
        if prepared {
            snapshot.prepared_paint.mark_subtree_bounds_ready();
        }
    } else {
        snapshot.seeded_geometry_revision = None;
        snapshot.seeded_non_style_geometry_revision = None;
    }
    snapshot.paint_only_frame = false;
    world.put_resource_box(snapshot);
}

#[cold]
#[inline(never)]
fn acknowledge_layout_fallback(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
    logical_w: u16,
    logical_h: u16,
) {
    #[cfg(feature = "perf")]
    crate::core::perf::probe_ack_full_call();
    crate::trace_span!("paint.ack.layout_fallback");
    let layout_tree = match build_snapshot_tree(world, root) {
        Ok(layout_tree) => layout_tree,
        Err(failure) => {
            record_text_layout_failure(world, root, failure);
            return;
        }
    };
    let Some(mut layout_tree) = layout_tree else {
        if ui::branch::is_authored_hidden(world, root) {
            world.clear_subtree_paint(root);
        }
        return;
    };
    {
        let mut safe_area = ui::layout::SafeAreaTable::default();
        safe_area.prepare(&layout_tree, world, logical_w, logical_h);
        let styles = if safe_area.is_empty() {
            LayoutStyleReader::new(world)
        } else {
            LayoutStyleReader::with_safe_table(world, &safe_area)
        };
        compute_snapshot_layout(
            &mut layout_tree,
            &styles,
            styles.env(Rect::new(0, 0, logical_w, logical_h)),
            Fixed::ZERO,
            Fixed::ZERO,
            logical_w.into(),
            logical_h.into(),
        );
    }
    let entities: Vec<Entity> = layout_tree
        .dfs_to_node()
        .iter()
        .map(|&idx| layout_tree.node(idx).entity)
        .collect();
    let mut idx = 0;
    let track_scroll = scroll::needs_tracking(world);
    let mut fallback_has_transforms_or_clips = false;
    seed_prev_rect_walk(
        &layout_tree,
        SnapshotTree::ROOT,
        world,
        &entities,
        &mut idx,
        &Transform::IDENTITY,
        &Transform3D::IDENTITY,
        transform.scale(),
        track_scroll,
        (Fixed::ZERO, Fixed::ZERO),
        Some(Rect::new(0, 0, logical_w, logical_h)),
        None,
        true,
        !ui::branch::is_hidden_in_tree(world, root),
        None,
        None,
        None,
        &mut fallback_has_transforms_or_clips,
    );
}

pub(crate) const DIRTY_REGION_CAPACITY: usize = 8;
pub(crate) const DIRTY_PLAN_RECT_CAPACITY: usize = DIRTY_REGION_CAPACITY * 2;

struct DirtyBounds {
    regions: ui::dirty::RegionSet<DIRTY_REGION_CAPACITY>,
}

impl DirtyBounds {
    fn include(&mut self, rect: Rect) {
        self.regions.insert(rect);
    }
}

/// Resource exposing the last frame's plan. Read-only for probes /
/// debug overlays; production code should not depend on it.
#[derive(Clone, Debug, Default)]
pub struct LastDirtyRegions(pub DirtyRegions);

#[allow(clippy::too_many_arguments)]
fn collect_dirty_walk(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &mut World,
    entities: &[Entity],
    idx: &mut usize,
    parent_transform: &Transform,
    parent_3d: &Transform3D,
    output_scale: Fixed,
    track_scroll: bool,
    scroll_offset: (Fixed, Fixed),
    scroll_clip: Option<Rect>,
    parent_scroll: Option<Entity>,
    carrier: Option<Point>,
    ancestor_moved: bool,
    ancestors_visible: bool,
    bounds: &mut DirtyBounds,
    plan: &mut DirtyRegions,
    painted_damage: &mut alloc::vec::Vec<Entity>,
    output_plan: Option<&output_plan::TexturePlan>,
    preparation: &PreparedPaint,
) {
    use ui::dirty::VisualDirty;
    #[cfg(feature = "perf")]
    crate::core::perf::probe_collect_full_node();
    if *idx >= entities.len() {
        return;
    }
    let Some(node) = tree.get(node_idx) else {
        return;
    };
    let entity = entities[*idx];
    let visible =
        ancestors_visible && !prepared_paint::hidden(world, entity, *idx, Some(preparation));
    let shifted_rect = Rect {
        x: node.rect.x - scroll_offset.0,
        y: node.rect.y - scroll_offset.1,
        ..node.rect
    };
    let (tf, tf_3d) = prepared_paint::transforms(
        parent_transform,
        parent_3d,
        world,
        entity,
        shifted_rect,
        *idx,
        Some(preparation),
    );

    let pending = VisualDirty::prepare(world, entity);
    let moved = ancestor_moved || pending.is_some_and(VisualDirty::transforms_subtree);
    // Completed earlier subtrees can transfer pixels underneath a later sibling.
    // Restore both its fixed paint and any pixels displaced by those transfers.
    let overpaint_shifted = visible
        && !plan.shifts.is_empty()
        && world
            .get::<ui::dirty::PaintedCoverage>(entity)
            .is_some_and(|painted| {
                painted.0.regions().any(|rect| {
                    plan.shifts
                        .iter()
                        .any(|shift| rect.intersect(&shift.area).is_some())
                })
            });
    let is_offscreen = output_plan.is_some()
        && prepared_paint::offscreen(world, entity, *idx, Some(preparation)).is_some();
    if is_offscreen {
        let mut sub_idx = *idx + 1;
        let mut pending = pending.map(VisualDirty::content_pending);
        for child_idx in node.child_indices() {
            pending = merge_pending(
                pending,
                scan_subtree_dirty(tree, child_idx, world, entities, &mut sub_idx),
            );
        }
        if pending.is_some() || moved || overpaint_shifted {
            push_entity_dirty(
                world,
                entity,
                shifted_rect,
                &tf,
                &tf_3d,
                output_scale,
                visible,
                scroll_clip,
                bounds,
                painted_damage,
                *idx,
                output_plan,
                preparation,
            );
        }

        if pending == Some(VisualDirty::New) {
            let next_gen = world
                .get::<ui::OffscreenGeneration>(entity)
                .map(|g| g.0.wrapping_add(1))
                .unwrap_or(1);
            world.insert(entity, ui::OffscreenGeneration(next_gen));
        }
        *idx = sub_idx;
        return;
    }

    let current_scroll = if track_scroll {
        scroll::PaintedScroll::capture(
            world,
            entity,
            shifted_rect,
            scroll_clip,
            tf,
            tf_3d,
            parent_scroll,
        )
    } else {
        None
    };
    let painted_scroll = if track_scroll {
        world.get::<scroll::PaintedScroll>(entity).copied()
    } else {
        None
    };
    let my_scroll_op = current_scroll
        .zip(painted_scroll)
        .and_then(|(current, painted)| current.shift_from(painted, carrier, output_scale));
    let scroll_moved = my_scroll_op.is_none()
        && current_scroll
            .map(|scroll| scroll.offset)
            .unwrap_or_default()
            != painted_scroll
                .map(|scroll| scroll.offset)
                .unwrap_or_default();
    let child_carrier = match (current_scroll, painted_scroll, my_scroll_op.as_ref()) {
        (_, _, Some(shift)) => carrier.map(|point| Point {
            x: point.x + shift.dx,
            y: point.y + shift.dy,
        }),
        (Some(current), Some(painted), None) if current.offset == painted.offset => carrier,
        (Some(_), _, None) => None,
        (None, _, _) => carrier,
    };

    if overpaint_shifted || ((pending.is_some() || moved) && my_scroll_op.is_none()) {
        push_entity_dirty(
            world,
            entity,
            shifted_rect,
            &tf,
            &tf_3d,
            output_scale,
            visible,
            scroll_clip,
            bounds,
            painted_damage,
            *idx,
            output_plan,
            preparation,
        );
    }

    *idx += 1;
    if !node.is_leaf() {
        let child_scroll = current_scroll.map_or(scroll_offset, |scroll| {
            (
                scroll_offset.0 + scroll.offset.x,
                scroll_offset.1 + scroll.offset.y,
            )
        });

        let style = world.get::<Style>(entity);
        let clips_children =
            current_scroll.is_some() || style.is_some_and(|style| style.clip_children);
        let child_scroll_clip = if clips_children {
            let viewport_rect =
                ui::widgets::scrollbar::scroll_viewport_rect(world, entity, shifted_rect, style);
            let area = transformed_clip_bounds(viewport_rect, tf, tf_3d).unwrap_or(Rect::ZERO);
            Some(scroll_clip.map_or(area, |clip| area.intersect(&clip).unwrap_or(Rect::ZERO)))
        } else {
            scroll_clip
        };

        let child_carrier = child_carrier
            .filter(|_| !track_scroll || scroll::children_are_transferable(world, entity));
        for child_idx in node.child_indices() {
            collect_dirty_walk(
                tree,
                child_idx,
                world,
                entities,
                idx,
                &tf,
                &tf_3d,
                output_scale,
                track_scroll,
                child_scroll,
                child_scroll_clip,
                if current_scroll.is_some() {
                    Some(entity)
                } else {
                    parent_scroll
                },
                child_carrier,
                moved || scroll_moved,
                visible,
                bounds,
                plan,
                painted_damage,
                output_plan,
                preparation,
            );
        }
    }

    // DFS post-order so a nested inner shift executes before its outer
    // carrier; the outer then moves the already-shifted inner pixels.
    if let Some(sop) = my_scroll_op {
        let carrier = carrier.expect("a scroll transfer requires a valid ancestor mapping");
        let final_shift = RegionShift {
            area: Rect {
                x: sop.area.x + carrier.x,
                y: sop.area.y + carrier.y,
                ..sop.area
            },
            ..sop
        };
        push_scroll_strips(&final_shift, plan);
        if let Some(current) = current_scroll
            && current.full_area != final_shift.area
        {
            for strip in PaintCoverage::frame(current.full_area, final_shift.area).regions() {
                plan.rects.push(strip);
            }
        }
        let style = world.get::<Style>(entity);
        for gutter in
            ui::widgets::scrollbar::gutter_damage_rects(world, entity, shifted_rect, style)
                .into_iter()
                .flatten()
        {
            let clipped =
                scroll_clip.map_or(gutter, |c| gutter.intersect(&c).unwrap_or(Rect::ZERO));
            if clipped.w > Fixed::ZERO && clipped.h > Fixed::ZERO {
                let final_gutter = Rect {
                    x: clipped.x + carrier.x,
                    y: clipped.y + carrier.y,
                    ..clipped
                };
                plan.rects.push(final_gutter);
            }
        }
        plan.shifts.push(sop);
    }
}

pub(crate) fn push_scroll_strips_into_set<const N: usize>(
    sop: &RegionShift,
    set: &mut ui::dirty::RegionSet<N>,
) {
    let area = sop.area;
    if sop.dy < Fixed::ZERO {
        let h = -sop.dy;
        set.insert(Rect {
            x: area.x,
            y: area.y + area.h - h,
            w: area.w,
            h,
        });
    } else if sop.dy > Fixed::ZERO {
        set.insert(Rect {
            x: area.x,
            y: area.y,
            w: area.w,
            h: sop.dy,
        });
    }
    if sop.dx < Fixed::ZERO {
        let w = -sop.dx;
        set.insert(Rect {
            x: area.x + area.w - w,
            y: area.y,
            w,
            h: area.h,
        });
    } else if sop.dx > Fixed::ZERO {
        set.insert(Rect {
            x: area.x,
            y: area.y,
            w: sop.dx,
            h: area.h,
        });
    }
}

/// Append the strip(s) of `area` left without source pixels after the
/// shift. dy < 0 exposes a bottom strip, dy > 0 exposes a top strip;
/// dx mirrors that on the horizontal axis. Both axes can apply.
fn push_scroll_strips(sop: &RegionShift, plan: &mut DirtyRegions) {
    let area = sop.area;
    if sop.dy < Fixed::ZERO {
        let h = -sop.dy;
        plan.rects.push(Rect {
            x: area.x,
            y: area.y + area.h - h,
            w: area.w,
            h,
        });
    } else if sop.dy > Fixed::ZERO {
        plan.rects.push(Rect {
            x: area.x,
            y: area.y,
            w: area.w,
            h: sop.dy,
        });
    }
    if sop.dx < Fixed::ZERO {
        let w = -sop.dx;
        plan.rects.push(Rect {
            x: area.x + area.w - w,
            y: area.y,
            w,
            h: area.h,
        });
    } else if sop.dx > Fixed::ZERO {
        plan.rects.push(Rect {
            x: area.x,
            y: area.y,
            w: sop.dx,
            h: area.h,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn push_entity_dirty(
    world: &World,
    entity: Entity,
    rect: Rect,
    tf: &Transform,
    tf_3d: &Transform3D,
    output_scale: Fixed,
    visible: bool,
    scroll_clip: Option<Rect>,
    bounds: &mut DirtyBounds,
    painted_damage: &mut alloc::vec::Vec<Entity>,
    position: usize,
    output_plan: Option<&output_plan::TexturePlan>,
    preparation: &PreparedPaint,
) {
    let mut curr = if visible {
        visible_paint_coverage(
            world,
            entity,
            rect,
            tf,
            tf_3d,
            output_scale,
            position,
            output_plan,
            Some(preparation),
        )
    } else {
        PaintCoverage::EMPTY
    };
    curr = inflated_coverage(world, entity, rect, curr);
    if world.has::<ui::dirty::PaintedCoverage>(entity) {
        painted_damage.push(entity);
    }
    if let Some(clip) = scroll_clip {
        curr = curr.clipped(clip);
    }
    for rect in curr.pixel_aligned().regions() {
        bounds.include(rect);
    }
}

fn inflated_coverage(
    world: &World,
    entity: Entity,
    rect: Rect,
    coverage: PaintCoverage,
) -> PaintCoverage {
    let Some(inflate) = world.get::<ui::dirty::PaintInflate>(entity) else {
        return coverage;
    };
    if inflate.left == Fixed::ZERO
        && inflate.right == Fixed::ZERO
        && inflate.top == Fixed::ZERO
        && inflate.bottom == Fixed::ZERO
    {
        return coverage;
    }
    let mut outer = if coverage.is_empty() {
        rect
    } else {
        coverage.outer
    };
    outer.x -= inflate.left;
    outer.y -= inflate.top;
    outer.w += inflate.left + inflate.right;
    outer.h += inflate.top + inflate.bottom;
    PaintCoverage::solid(outer)
}

fn merge_pending(
    left: Option<ui::dirty::VisualDirty>,
    right: Option<ui::dirty::VisualDirty>,
) -> Option<ui::dirty::VisualDirty> {
    use ui::dirty::VisualDirty;
    match (left, right) {
        (Some(VisualDirty::New), _) | (_, Some(VisualDirty::New)) => Some(VisualDirty::New),
        _ => left.or(right),
    }
}

fn scan_subtree_dirty(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &mut World,
    entities: &[Entity],
    idx: &mut usize,
) -> Option<ui::dirty::VisualDirty> {
    use ui::dirty::VisualDirty;
    #[cfg(feature = "perf")]
    crate::core::perf::probe_collect_subtree_scan_node();
    if *idx >= entities.len() {
        return None;
    }
    let node = tree.get(node_idx)?;
    let entity = entities[*idx];
    let own_pending = VisualDirty::prepare(world, entity);
    let mut pending = own_pending.map(VisualDirty::content_pending);
    *idx += 1;
    for child_idx in node.child_indices() {
        pending = merge_pending(
            pending,
            scan_subtree_dirty(tree, child_idx, world, entities, idx),
        );
    }
    if pending == Some(VisualDirty::New) && crate::ui::offscreen::config(world, entity).is_some() {
        let generation = world
            .get::<ui::OffscreenGeneration>(entity)
            .map_or(1, |g| g.0.wrapping_add(1));
        world.insert(entity, ui::OffscreenGeneration(generation));
        if let Some(outputs) = world.resource::<Outputs<WidgetTexture>>() {
            outputs.invalidate(entity);
        }
    }
    merge_pending(pending, own_pending.map(VisualDirty::parent_pending))
}

/// Prepare the bounding rect of pending damage in logical pixels. Damage remains pending until `seed_prev_rects` confirms successful drawing. Returns `Ok(None)` when there is no damage, or a layout failure before drawing.
pub fn collect_dirty_region(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
) -> Result<Option<Rect>, TextLayoutFailure> {
    Ok(collect_dirty_regions(world, root, transform)?.bounding_rect())
}

/// Prepare redraw rects and framebuffer scroll operations without acknowledging drawing. Layout failures are returned before any blit or draw.
pub fn collect_dirty_regions(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
) -> Result<DirtyRegions, TextLayoutFailure> {
    let mut plan = DirtyRegions::default();
    try_collect_dirty_regions_into(world, root, transform, &mut plan)?;
    Ok(plan)
}

pub(super) fn needs_geometry_preparation(world: &World) -> bool {
    let text_output = world
        .resource::<Outputs<TextGeometry>>()
        .is_some_and(Outputs::has_requests);
    let text_editing = world
        .storage::<ui::widgets::TextEditing>()
        .is_some_and(|storage| {
            storage
                .entities()
                .iter()
                .any(|&entity| !ui::branch::is_hidden_in_tree(world, entity))
        });
    let text_path = world.resource::<Outputs<TextGeometry>>().is_some()
        && world.has_any_by_id(core::any::TypeId::of::<crate::text::TextPath>());
    let layout_output = world
        .resource::<Outputs<ui::LayoutGeometry>>()
        .is_some_and(Outputs::has_requests);
    let layout_participants = ui::view::ViewRegistry::prepared_layout_count(world) != 0;
    let output_relations = world
        .resource::<ui::outputs::relations::OutputRelations>()
        .is_some_and(|relations| relations.has_current_bindings());
    let offscreen = ui::offscreen::has_texture_requests(world)
        || world
            .storage::<ui::OffscreenRender>()
            .is_some_and(|storage| !storage.is_empty());

    text_output
        || text_editing
        || text_path
        || layout_output
        || layout_participants
        || output_relations
        || offscreen
}

fn expand_subtree_bounds_to_root(
    world: &World,
    snapshot: &LayoutSnapshot,
    entity: Entity,
    pos: usize,
    grown: Rect,
) {
    let mut cur_entity = entity;
    let mut cur_pos = pos;
    loop {
        let Some(existing) = snapshot.prepared_paint.subtree_bounds(cur_pos) else {
            snapshot.prepared_paint.invalidate_subtree_bounds();
            return;
        };
        let next = if existing.w <= Fixed::ZERO || existing.h <= Fixed::ZERO {
            grown
        } else if rect_contains_rect(existing, grown) {
            return;
        } else {
            union_rect_opt(Some(existing), Some(grown)).unwrap_or(grown)
        };
        snapshot.prepared_paint.set_subtree_bounds(cur_pos, next);
        let Some(parent) = world.get::<Parent>(cur_entity).map(|p| p.0) else {
            return;
        };
        let Some(parent_pos) = snapshot.position_of(parent) else {
            snapshot.prepared_paint.invalidate_subtree_bounds();
            return;
        };
        cur_entity = parent;
        cur_pos = parent_pos;
    }
}

fn try_collect_paint_only_damage(
    world: &mut World,
    snapshot: &mut LayoutSnapshot,
    logical_w: u16,
    logical_h: u16,
    output_scale: Fixed,
    bounds: &mut DirtyBounds,
) -> bool {
    #[cfg(feature = "perf")]
    crate::core::perf::probe_collect_paint_only_call();
    let screen_clip = Rect::new(0, 0, logical_w, logical_h);
    if let Some(storage) = world.storage::<ui::dirty::VisualDirty>() {
        for (entity, state) in storage.iter() {
            #[cfg(feature = "perf")]
            crate::core::perf::probe_collect_paint_only_candidate();
            if state.transforms_subtree() {
                snapshot.visual_dirty_updates.clear();
                if let Some(registry) = world.resource::<ViewRegistry>() {
                    snapshot.prepared_paint.clear_for_frame(world, registry);
                } else {
                    snapshot.prepared_paint.clear();
                }
                return false;
            }
            if let Some(pos) = snapshot.position_of(entity) {
                snapshot.prepared_paint.clear_coverage_at(pos);
                let rect = snapshot.node_rects[pos];
                let mut curr = visible_paint_coverage(
                    world,
                    entity,
                    rect,
                    &Transform::IDENTITY,
                    &Transform3D::IDENTITY,
                    output_scale,
                    pos,
                    None,
                    Some(&snapshot.prepared_paint),
                );
                curr = inflated_coverage(world, entity, rect, curr)
                    .clipped(screen_clip)
                    .pixel_aligned();
                if !curr.is_empty()
                    && let Some(cached_subtree) = snapshot.prepared_paint.subtree_bounds(pos)
                    && !rect_contains_rect(cached_subtree, curr.outer)
                {
                    expand_subtree_bounds_to_root(world, snapshot, entity, pos, curr.outer);
                }
                snapshot.visual_dirty_updates.push((entity, curr));
                #[cfg(feature = "perf")]
                crate::core::perf::probe_collect_paint_only_update();
            }
        }
    }
    #[cfg(feature = "perf")]
    crate::trace_span!("dirty.walk");
    for &(entity, curr) in &snapshot.visual_dirty_updates {
        if ui::dirty::VisualDirty::prepare(world, entity).is_some() {
            if let Some(painted) = world.get::<ui::dirty::PaintedCoverage>(entity) {
                for rect in painted.0.regions() {
                    bounds.include(rect);
                }
            }
            for rect in curr.regions() {
                bounds.include(rect);
            }
        }
    }
    true
}

/// Build a dirty plan, reporting text layout failures before any blit or draw.
#[inline(never)]
pub(crate) fn try_collect_dirty_regions_into(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
    plan: &mut DirtyRegions,
) -> Result<(), TextLayoutFailure> {
    crate::input::event::hit_test::prepare_geometry_tracking(world);
    ui::view::ViewRegistry::invalidate_queries(world);
    let (logical_w, logical_h) = transform.logical_size();
    plan.clear();

    if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
        cache.storage_mut().paths.begin_layout();
    }

    if ui::branch::is_authored_hidden(world, root) {
        return collect_hidden_root_damage(world, root, logical_w, logical_h, plan);
    }

    // Idle skip: with no visible Dirty markers the 5-step walk would just
    // re-derive last frame's outputs. Systems that mutate visible
    // state without inserting Dirty (animation helpers, mainly) own
    // the responsibility to mark themselves.
    use ui::dirty::Dirty;
    let mut has_layout_dirty = ui::dirty::has_visible_dirty::<Dirty>(world, root);
    let has_visual_dirty = ui::dirty::has_visible_dirty::<ui::dirty::VisualDirty>(world, root);
    if !has_layout_dirty && has_visual_dirty && ui::view::ViewRegistry::update_layout(world) {
        crate::core::reactive::flush_signal_dirty(world);
        ui::view::ViewRegistry::invalidate_queries(world);
        has_layout_dirty = true;
    }
    let has_exact_dirty = world
        .resource::<ui::dirty::ExactDirtyRegions>()
        .is_some_and(|regions| !regions.is_empty());
    let hit_geometry_valid =
        crate::input::event::hit_test::geometry_matches(world, root, logical_w, logical_h);
    let snapshot_stale = world
        .resource::<LayoutSnapshot>()
        .is_some_and(|snapshot| !snapshot.layout_inputs_current(world, root, logical_w, logical_h));
    if !has_layout_dirty
        && !has_visual_dirty
        && !has_exact_dirty
        && hit_geometry_valid
        && !snapshot_stale
    {
        world.remove_resource::<TextLayoutFailure>();
        return Ok(());
    }

    if !has_layout_dirty
        && !has_visual_dirty
        && !snapshot_stale
        && world
            .resource::<LayoutSnapshot>()
            .is_some_and(|snapshot| snapshot.matches(root, logical_w, logical_h))
        && hit_geometry_valid
    {
        return collect_exact_dirty_only(world, plan);
    }

    collect_active_dirty_regions(
        world,
        root,
        transform,
        logical_w,
        logical_h,
        has_layout_dirty,
        snapshot_stale,
        plan,
    )
}

#[cold]
#[inline(never)]
fn collect_exact_dirty_only(
    world: &mut World,
    plan: &mut DirtyRegions,
) -> Result<(), TextLayoutFailure> {
    reset_paint_preparation(world);
    prepare_dirty_rects(world, plan);
    world.remove_resource::<TextLayoutFailure>();
    Ok(())
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn collect_active_dirty_regions(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
    logical_w: u16,
    logical_h: u16,
    has_layout_dirty: bool,
    snapshot_stale: bool,
    plan: &mut DirtyRegions,
) -> Result<(), TextLayoutFailure> {
    let (_, visual_changed) = crate::input::event::hit_test::geometry_changes(world);
    let paint_rev = world
        .resource::<ViewRegistry>()
        .map_or(0, ViewRegistry::paint_revision);
    let visual_only = !has_layout_dirty
        && !snapshot_stale
        && !(visual_changed && ui::view::ViewRegistry::prepared_layout_count(world) != 0);
    let mut existing = match world.take_resource_box::<LayoutSnapshot>() {
        Some(snapshot) if snapshot.matches(root, logical_w, logical_h) => Some(snapshot),
        Some(snapshot) => {
            world.put_resource_box(snapshot);
            None
        }
        None => None,
    };
    let in_place_settled = if has_layout_dirty
        && !snapshot_stale
        && let Some(snapshot) = existing.as_mut()
    {
        match super::layout::try_update_local_leaf_geometry(
            world,
            root,
            snapshot,
            transform.scale(),
            paint_rev,
        ) {
            Ok(settled) => settled,
            Err(failure) => {
                if let Some(snapshot) = existing {
                    world.put_resource_box(snapshot);
                }
                return fail_dirty_collection(world, root, failure, plan);
            }
        }
    } else {
        false
    };
    let reuse_existing = visual_only || in_place_settled;
    let layout_recomputed = !reuse_existing || existing.is_none();
    let Some(mut snapshot) = (if reuse_existing && existing.is_some() {
        existing
    } else {
        reconcile_dirty_snapshot(world, root, logical_w, logical_h, existing, plan)?
    }) else {
        return finish_empty_snapshot(world);
    };
    if !layout_recomputed {
        // Visual-only parent `Style.border_radius` mutations (including transitions)
        // can change enclosing rounded frames without triggering full layout.
        super::layout::resolve_concentric_radii(
            &snapshot.layout_tree,
            &mut snapshot.concentric_frames,
            logical_w,
            logical_h,
            world,
        );
    }

    let prepare_outputs = needs_geometry_preparation(world);
    let output_plan = if prepare_outputs {
        match prepare_geometry_outputs(
            world,
            &mut snapshot,
            logical_w,
            logical_h,
            transform.scale(),
            layout_recomputed,
        ) {
            Ok(plan) => plan,
            Err(failure) => {
                world.put_resource_box(snapshot);
                return fail_dirty_collection(world, root, failure, plan);
            }
        }
    } else {
        if layout_recomputed {
            ui::view::ViewRegistry::invalidate_queries(world);
            snapshot.publish_scroll_bounds(world);
        }
        snapshot.layout_participants.retire_inactive(world);
        if !snapshot.layout_participants.has_geometry() {
            snapshot.paths.release();
        }
        None
    };

    let mut bounds = DirtyBounds {
        regions: ui::dirty::RegionSet::new(),
    };

    let geom_rev = world.revision_group(crate::ecs::world::RevisionGroup::Geometry);
    let state_rev = world.revision_group(crate::ecs::world::RevisionGroup::State);
    let track_scroll = scroll::needs_tracking(world);
    let can_paint_only = !layout_recomputed
        && !prepare_outputs
        && world.is_watching_component_entities::<Style>()
        && !world.has_pending_component_changes()
        && !snapshot.seeded_has_transforms_or_clips
        && !track_scroll
        && snapshot.node_rects.len() == snapshot.entities.len()
        && snapshot.seeded_geometry_revision == Some(geom_rev)
        && snapshot.seeded_output_scale == transform.scale()
        && snapshot.seeded_paint_revision == paint_rev
        && !ui::branch::is_hidden_in_tree(world, root);

    let paint_only_ready = if can_paint_only {
        let keep_states = snapshot.prepared_state_revision == state_rev;
        let reused = world.resource::<ViewRegistry>().is_some_and(|registry| {
            snapshot
                .prepared_paint
                .refresh_for_paint_only(world, registry, keep_states)
        });
        if reused {
            snapshot.prepared_state_revision = state_rev;
        }
        reused
    } else {
        clear_prepared_paint_for_frame(world, &mut snapshot, state_rev);
        false
    };

    snapshot.painted_damage.clear();
    snapshot.visual_dirty_updates.clear();
    let used_paint_only = paint_only_ready
        && try_collect_paint_only_damage(
            world,
            &mut snapshot,
            logical_w,
            logical_h,
            transform.scale(),
            &mut bounds,
        );

    snapshot.paint_only_frame = used_paint_only;
    if used_paint_only {
        snapshot.paint_only_dirty_revision = world.component_revision::<ui::dirty::Dirty>();
    } else {
        collect_full_dirty_damage(
            world,
            root,
            &mut snapshot,
            logical_w,
            logical_h,
            transform.scale(),
            track_scroll,
            output_plan.as_ref(),
            &mut bounds,
            plan,
        );
    }
    output_plan::return_plan(world, output_plan);
    plan.rects.extend_from_slice(bounds.regions.as_slice());

    if !plan.shifts.is_empty() {
        collect_scroll_overlay_damage(world, plan);
    }

    prepare_dirty_rects(world, plan);

    crate::input::event::hit_test::update_hit_test_geometry(
        world,
        root,
        logical_w,
        logical_h,
        &snapshot.layout_tree,
        &snapshot.entities,
        &|index| snapshot.prepared_paint.subtree_end(index),
    );

    world.put_resource_box(snapshot);
    world.remove_resource::<TextLayoutFailure>();
    Ok(())
}

#[cold]
#[inline(never)]
fn fail_dirty_collection(
    world: &mut World,
    root: Entity,
    failure: TextLayoutFailure,
    plan: &mut DirtyRegions,
) -> Result<(), TextLayoutFailure> {
    record_text_layout_failure(world, root, failure);
    plan.clear();
    Err(failure)
}

#[cold]
#[inline(never)]
fn reconcile_dirty_snapshot(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    existing: Option<alloc::boxed::Box<LayoutSnapshot>>,
    plan: &mut DirtyRegions,
) -> Result<Option<alloc::boxed::Box<LayoutSnapshot>>, TextLayoutFailure> {
    if let Some(snapshot) = existing {
        world.put_resource_box(snapshot);
    }
    match crate::core::perf::perf_detail_span!("dirty.layout", {
        reconcile_layout_snapshot(world, root, logical_w, logical_h, true)
    }) {
        Ok(snapshot) => Ok(snapshot),
        Err(failure) => {
            record_text_layout_failure(world, root, failure);
            plan.clear();
            Err(failure)
        }
    }
}

#[cold]
#[inline(never)]
fn finish_empty_snapshot(world: &mut World) -> Result<(), TextLayoutFailure> {
    if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
        outputs.reset_all();
    }
    world.remove_resource::<TextLayoutFailure>();
    ui::view::ViewRegistry::invalidate_queries(world);
    Ok(())
}

#[cold]
#[inline(never)]
fn clear_prepared_paint_for_frame(world: &World, snapshot: &mut LayoutSnapshot, state_rev: u64) {
    if let Some(registry) = world.resource::<ViewRegistry>() {
        snapshot.prepared_paint.clear_for_frame(world, registry);
    } else {
        snapshot.prepared_paint.clear();
    }
    snapshot.prepared_state_revision = state_rev;
}

#[cold]
#[inline(never)]
fn collect_hidden_root_damage(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    plan: &mut DirtyRegions,
) -> Result<(), TextLayoutFailure> {
    reset_paint_preparation(world);
    let had_snapshot = world.resource::<LayoutSnapshot>().is_some();
    if let Err(failure) = compute_layout_snapshot(world, root, logical_w, logical_h, false) {
        record_text_layout_failure(world, root, failure);
        return Err(failure);
    }
    crate::input::event::scroll::bounds::publish(world, &[]);
    ui::view::ViewRegistry::invalidate_queries(world);
    if had_snapshot {
        world.invalidate_rect(Rect::new(0, 0, logical_w, logical_h));
    }
    prepare_dirty_rects(world, plan);
    if had_snapshot || !plan.rects.is_empty() {
        plan.rects.clear();
        plan.rects.push(Rect::new(0, 0, logical_w, logical_h));
        crate::input::event::hit_test::invalidate_hit_test_geometry(world);
    }
    world.remove_resource::<TextLayoutFailure>();
    Ok(())
}

#[cold]
#[inline(never)]
fn prepare_geometry_outputs(
    world: &mut World,
    snapshot: &mut LayoutSnapshot,
    logical_w: u16,
    logical_h: u16,
    output_scale: Fixed,
    layout_recomputed: bool,
) -> Result<Option<output_plan::TexturePlan>, TextLayoutFailure> {
    let text_changed = prepare_text_geometry(world, &snapshot.entities)?;
    if layout_recomputed || text_changed {
        ui::view::ViewRegistry::invalidate_queries(world);
    }
    publish_text_geometry(world, &snapshot.entities)?;
    if layout_recomputed {
        snapshot.publish_scroll_bounds(world);
    }
    snapshot.prepare_geometry_plan(world);
    ui::layout_geometry::publish_with_safe_area(
        world,
        &snapshot.layout_tree,
        &snapshot.entities,
        &snapshot.paths,
        Rect::new(0, 0, logical_w, logical_h),
        Some(&snapshot.safe_area),
    );
    ui::view::ViewRegistry::propagate_output_publications(world);
    Ok(output_plan::measure_for_dirty(
        world,
        &snapshot.layout_tree,
        &snapshot.entities,
        output_scale,
    ))
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn collect_full_dirty_damage(
    world: &mut World,
    root: Entity,
    snapshot: &mut LayoutSnapshot,
    logical_w: u16,
    logical_h: u16,
    output_scale: Fixed,
    track_scroll: bool,
    output_plan: Option<&output_plan::TexturePlan>,
    bounds: &mut DirtyBounds,
    plan: &mut DirtyRegions,
) {
    #[cfg(feature = "perf")]
    crate::core::perf::probe_collect_full_call();
    #[cfg(feature = "perf")]
    crate::trace_span!("dirty.walk");
    let mut idx = 0;
    if !snapshot.layout_tree.is_empty() {
        collect_dirty_walk(
            &snapshot.layout_tree,
            SnapshotTree::ROOT,
            world,
            &snapshot.entities,
            &mut idx,
            &Transform::IDENTITY,
            &Transform3D::IDENTITY,
            output_scale,
            track_scroll,
            (Fixed::ZERO, Fixed::ZERO),
            Some(Rect::new(0, 0, logical_w, logical_h)),
            None,
            Some(Point::new(0, 0)),
            false,
            !ui::branch::is_hidden_in_tree(world, root),
            bounds,
            plan,
            &mut snapshot.painted_damage,
            output_plan,
            &snapshot.prepared_paint,
        );
    }
    for entity in &snapshot.painted_damage {
        if let Some(painted) = world.get::<ui::dirty::PaintedCoverage>(*entity) {
            for rect in painted.0.regions() {
                if plan.shifts.is_empty() {
                    bounds.include(rect);
                } else {
                    for &mapped in scroll::map_painted_damage(rect, &plan.shifts).as_slice() {
                        bounds.include(mapped);
                    }
                }
            }
        }
    }
}

#[cold]
#[inline(never)]
fn collect_scroll_overlay_damage(world: &World, plan: &mut DirtyRegions) {
    visit_overlay_rects(world, |overlay| {
        if plan
            .shifts
            .iter()
            .any(|shift| overlay.intersect(&shift.area).is_some())
        {
            plan.rects.push(overlay);
            plan.rects
                .extend_from_slice(scroll::map_painted_damage(overlay, &plan.shifts).as_slice());
        }
    });
}

#[inline(never)]
pub(super) fn prepare_dirty_rects(world: &mut World, plan: &mut DirtyRegions) {
    if let Some(regions) = world.resource_mut::<ui::dirty::ExactDirtyRegions>() {
        let start = plan.rects.len();
        regions.prepare_into(&mut plan.rects);
        if !plan.shifts.is_empty() && start < plan.rects.len() {
            let mut exact = ui::dirty::RegionSet::<DIRTY_REGION_CAPACITY>::new();
            for &rect in &plan.rects[start..] {
                exact.insert(rect);
                for &mapped in scroll::map_painted_damage(rect, &plan.shifts).as_slice() {
                    exact.insert(mapped);
                }
            }
            plan.rects.truncate(start);
            plan.rects.extend_from_slice(exact.as_slice());
        }
    }
    expand_background_blur_damage(world, plan);
    plan.coalesce_overlaps();
}

/// Any partial damage intersecting a visible `BackgroundBlur` surface must
/// repaint that blur's full sampling region (`PaintedCoverage.outer`).
/// Otherwise `background_blur_render` reads back already-composited foreground
/// pixels outside the partial clip and smears them across the damaged seam.
fn expand_background_blur_damage(world: &World, plan: &mut DirtyRegions) {
    if plan.rects.is_empty() {
        return;
    }
    let Some(blurs) = world.storage::<crate::ui::widgets::BackgroundBlur>() else {
        return;
    };
    if blurs.is_empty() {
        return;
    }
    let Some(coverages) = world.storage::<ui::dirty::PaintedCoverage>() else {
        return;
    };
    // Fixed-point pass handles overlapping backdrop-blur surfaces in O(blurs * rects).
    loop {
        let before = plan.rects.len();
        for (entity, blur) in blurs.iter() {
            if blur.radius <= Fixed::ZERO || ui::branch::is_hidden_in_tree(world, entity) {
                continue;
            }
            let Some(painted) = coverages.get(entity) else {
                continue;
            };
            let bounds = painted.0.outer;
            if bounds.w <= Fixed::ZERO || bounds.h <= Fixed::ZERO {
                continue;
            }
            let already_covered = plan.rects.iter().any(|r| {
                r.x <= bounds.x
                    && r.y <= bounds.y
                    && r.x + r.w >= bounds.x + bounds.w
                    && r.y + r.h >= bounds.y + bounds.h
            });
            if already_covered {
                continue;
            }
            if plan.rects.iter().any(|r| r.intersect(&bounds).is_some()) {
                plan.rects.push(bounds);
            }
        }
        if plan.rects.len() == before {
            break;
        }
    }
}

/// Expand `set` in place so any damage intersecting a visible `BackgroundBlur`
/// surface covers that blur's full sampling bounds (`PaintedCoverage.outer`).
///
/// Runs entirely within the fixed inline capacity `N` with zero heap
/// allocations and converges in at most `blurs.len() + 1` passes.
pub(crate) fn expand_background_blur_damage_in_set<const N: usize>(
    world: &World,
    set: &mut ui::dirty::RegionSet<N>,
) {
    if set.as_slice().is_empty() {
        return;
    }
    let Some(blurs) = world.storage::<crate::ui::widgets::BackgroundBlur>() else {
        return;
    };
    if blurs.is_empty() {
        return;
    }
    let Some(coverages) = world.storage::<ui::dirty::PaintedCoverage>() else {
        return;
    };
    for _ in 0..=blurs.len() {
        let mut changed = false;
        for (entity, blur) in blurs.iter() {
            if blur.radius <= Fixed::ZERO || ui::branch::is_hidden_in_tree(world, entity) {
                continue;
            }
            let Some(painted) = coverages.get(entity) else {
                continue;
            };
            let bounds = painted.0.outer;
            if bounds.w <= Fixed::ZERO || bounds.h <= Fixed::ZERO {
                continue;
            }
            if set
                .as_slice()
                .iter()
                .any(|&r| rect_contains_rect(r, bounds))
            {
                continue;
            }
            if set
                .as_slice()
                .iter()
                .any(|r| r.intersect(&bounds).is_some())
            {
                set.insert(bounds);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn visit_overlay_rects(world: &World, mut visit: impl FnMut(Rect)) {
    use crate::input::feedback::{OverlayCursor, OverlayRotary};
    use crate::ui::ComputedRect;
    if let Some(storage) = world.storage::<OverlayCursor>() {
        for (e, _) in storage.iter() {
            if let Some(r) = world.get::<ComputedRect>(e).map(|r| r.0) {
                if r.w > Fixed::ZERO && r.h > Fixed::ZERO {
                    visit(r);
                }
            }
        }
    }
    if let Some(storage) = world.storage::<OverlayRotary>() {
        for (e, _) in storage.iter() {
            if let Some(r) = world.get::<ComputedRect>(e).map(|r| r.0) {
                if r.w > Fixed::ZERO && r.h > Fixed::ZERO {
                    visit(r);
                }
            }
        }
    }
}
