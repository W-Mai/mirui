use super::super::damage;
use super::super::scroll;
use super::super::text_layout::{
    InPlaceTextUpdate, TextInputReuse, TextLayoutFailure, layout_text_node, text_layout_owner,
    update_in_place_text_layout,
};
use super::sync::{LayoutTreeChanges, refresh_layout_values, world_has_transforms};
use super::{FontInputs, LayoutSnapshot, TextInputRevisions, resolve_padding_line_height};
use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollConfig, ScrollOffset};
use crate::text::TextGeometry;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::{LayoutInsets, LayoutStyleReader, hash_layout_style_with_insets};
use crate::ui::view::ViewRegistry;
use crate::ui::{self, Children, Outputs, Parent, Style};

#[cfg(test)]
use super::super::local_layout_tests;

pub(super) const MAX_LOCAL_LEAF_DIRTY: usize = 16;
const MAX_LOCAL_LEAF_DEPTH: usize = 16;

/// Single source of truth for local-leaf fast-path eligibility and resize disqualification.
///
/// Shared by both `prepare_local_layout` (absolute-leaf incremental solve) and
/// `try_update_local_leaf_geometry` (O(dirty) `PaintOnly` in-place text & fixed-box leaf updates).
pub(super) struct LocalLeafPolicy;

impl LocalLeafPolicy {
    /// True when `entity` opts into display-contour or safe-area geometry that
    /// couples its bounds to viewport/ancestor glass geometry.
    #[inline]
    pub(super) fn has_contour_or_safe_area_override(world: &World, entity: Entity) -> bool {
        world.has::<ui::IgnoreSafeArea>(entity)
            || world.has::<ui::ConcentricRadius>(entity)
            || world.has::<ui::FollowContour>(entity)
    }

    /// True when `entity` can participate in an in-place O(dirty) local leaf update.
    pub(super) fn admits_in_place_leaf(world: &World, entity: Entity, style: &Style) -> bool {
        !(style.clip_children
            || style.layout.has_em()
            || world
                .get::<Children>(entity)
                .is_some_and(|children| !children.0.is_empty())
            || world.has::<crate::text::TextPath>(entity)
            || world.has::<ui::widgets::TextInput>(entity)
            || world.has::<ui::widgets::StaticGlyphRun>(entity)
            || world
                .resource::<ViewRegistry>()
                .is_some_and(|registry| registry.has_leaf_intrinsic_for(world, entity))
            || world.has::<ui::widgets::Button>(entity)
            || world.has::<ui::SafeAreaPadding>(entity)
            || world.has::<ui::AspectRatio>(entity)
            || ui::layout::is_grid_container(world, entity)
            || ui::layout::is_grid_item(world, entity)
            || Self::has_contour_or_safe_area_override(world, entity))
    }

    /// True when resizing `entity` in place would invalidate hit-testing, scroll,
    /// drag-drop, overlay/split-pane, transform, offscreen, inflate, or blur state.
    pub(super) fn has_resize_disqualifier(world: &World, entity: Entity) -> bool {
        world.has::<ui::HitTarget>(entity)
            || world.has::<ScrollOffset>(entity)
            || world.has::<ScrollConfig>(entity)
            || ui::widgets::scrollbar::potential_extra_targets(world, entity) != 0
            || world.has::<crate::input::event::drag_drop::Draggable>(entity)
            || world.has::<crate::input::event::drag_drop::DropTarget>(entity)
            || world.has::<ui::widgets::FollowBounds>(entity)
            || ui::widgets::popover::is_popover(world, entity)
            || ui::widgets::split_pane::is_split_pane(world, entity)
            || world.has::<ui::widgets::transform::WidgetTransform>(entity)
            || world.has::<ui::widgets::transform_3d::WidgetTransform3D>(entity)
            || world.has::<ui::OffscreenRender>(entity)
            || world.has::<ui::dirty::PaintInflate>(entity)
            || world.has::<ui::widgets::BackgroundBlur>(entity)
    }

    /// True when `parent_entity` blocks an in-place child leaf resize because
    /// scrolling or split-pane geometry depends on child bounds.
    #[inline]
    pub(super) fn has_resize_blocked_parent(world: &World, parent_entity: Entity) -> bool {
        world.has::<ScrollOffset>(parent_entity)
            || world.has::<ScrollConfig>(parent_entity)
            || ui::widgets::split_pane::is_split_pane(world, parent_entity)
            || ui::layout::is_grid_container(world, parent_entity)
    }

    /// Verify `entity` has strict `Parent` links at every hop up to `root`.
    /// Required whenever a leaf's bounding rect may resize under `PaintOnly` so
    /// `expand_subtree_bounds_to_root` can walk every ancestor via `Parent`.
    pub(super) fn has_strict_ancestor_chain(world: &World, root: Entity, entity: Entity) -> bool {
        let mut len = 0usize;
        let mut cur = entity;
        while cur != root {
            if len == MAX_LOCAL_LEAF_DEPTH {
                return false;
            }
            len += 1;
            let Some(parent) = world.get::<Parent>(cur) else {
                return false;
            };
            cur = parent.0;
        }
        len > 0
    }
}

#[derive(Clone, Copy)]
pub(super) struct InPlaceTextCandidate {
    entity: Entity,
    pos: usize,
    node_idx: u32,
    resize_parent: Option<(u32, usize)>,
    depends_w: bool,
    depends_h: bool,
    old_measure: crate::text::TextMeasure,
    old_padded: (Fixed, Fixed),
}

#[derive(Clone, Copy)]
pub(super) struct FixedBoxLeafCandidate {
    entity: Entity,
    pos: usize,
    node_idx: u32,
    new_rect: Rect,
}

#[derive(Clone, Copy)]
pub(super) enum LocalLeafCandidate {
    Text(InPlaceTextCandidate),
    FixedBox(FixedBoxLeafCandidate),
}

impl LocalLeafCandidate {
    const fn entity(self) -> Entity {
        match self {
            Self::Text(c) => c.entity,
            Self::FixedBox(c) => c.entity,
        }
    }
}

// Incremental callers have delivered input invalidations before entering here.
// Explicit layout preparation continues to inspect all current inputs.
#[inline(never)]
pub(super) fn prepare_local_layout(
    world: &mut World,
    snapshot: &mut LayoutSnapshot,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    text_inputs: Option<TextInputRevisions>,
) -> Result<bool, TextLayoutFailure> {
    use ui::layout::solve::SolveScope;

    if !snapshot.layout_inputs_current(world, root, logical_w, logical_h)
        || snapshot.safe_area.has_expand()
        || snapshot.safe_area.has_contour()
    {
        return Ok(false);
    }
    // Parked branches retain their pending work. Only the active snapshot
    // participates in this solve; unrelated hidden dirt must not move its
    // parent into a full-tree preparation.
    let mut dirty = snapshot
        .entities
        .iter()
        .copied()
        .filter(|entity| world.has::<ui::dirty::Dirty>(*entity));
    let Some(target) = dirty.next() else {
        return Ok(false);
    };
    if dirty.next().is_some() || target == root {
        return Ok(false);
    }
    let Some(node_idx) = snapshot.layout_tree.node_index(target) else {
        return Ok(false);
    };
    let node = snapshot.layout_tree.node(node_idx);
    if !node.is_leaf()
        || !node.was_absolute()
        || LocalLeafPolicy::has_contour_or_safe_area_override(world, target)
    {
        return Ok(false);
    }
    let Some(style) = world.get::<Style>(target) else {
        return Ok(false);
    };
    // Local preparation skips the full tree's text frame boundary. Reclaim
    // the old measurement and layout of this leaf before measuring its new
    // value whenever its text inputs may have changed, so a long label drag
    // cannot fill the glyph arena while non-text updates on the same entity
    // (such as `TextEditing`) keep the existing `TextLayoutHandle` intact.
    let text_inputs_unchanged = text_inputs.is_some()
        && snapshot.inputs.text_inputs == text_inputs
        && !world.has::<crate::text::TextPath>(target)
        && world
            .get::<crate::ui::widgets::Text>(target)
            .is_some_and(|text| !text.is_localized());
    if !text_inputs_unchanged
        && world.has::<crate::text::TextLayoutHandle>(target)
        && let Some(cache) = world.resource::<Outputs<TextGeometry>>()
    {
        let owner = text_layout_owner(target);
        cache
            .storage_mut()
            .layouts
            .retire_owners(|key| key == owner);
    }
    let mut candidate = *node;
    let mut changes = LayoutTreeChanges::default();
    let solved_or_unchanged = {
        snapshot
            .safe_area
            .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
        if snapshot.safe_area.has_expand() || snapshot.safe_area.has_contour() {
            return Ok(false);
        }
        let styles = if snapshot.safe_area.is_empty() {
            LayoutStyleReader::new(world)
        } else {
            LayoutStyleReader::with_safe_table(world, &snapshot.safe_area)
        };
        refresh_layout_values(world, &styles, target, &mut candidate, style, &mut changes)?;
        if changes.solve == SolveScope::Full {
            return Ok(false);
        }
        *snapshot.layout_tree.node_mut(node_idx) = candidate;
        changes.solve == SolveScope::Unchanged
            || changes.solve.apply(&mut snapshot.layout_tree, &styles)
    };
    if !solved_or_unchanged {
        snapshot.invalidate();
        return Ok(false);
    }
    #[cfg(test)]
    if changes.solve != SolveScope::Unchanged {
        local_layout_tests::record_solve(true);
    }
    let node = snapshot.layout_tree.node_mut(node_idx);
    if layout_text_node(node, world, target, TextInputReuse::Disabled)? {
        snapshot.invalidate();
        return Ok(false);
    }
    snapshot.inputs.text_inputs = text_inputs;
    snapshot.prepared_paint.resize_for_world(
        snapshot.entities.len(),
        world
            .resource::<ViewRegistry>()
            .map_or(0, |registry| registry.paint_iter().len()),
        world
            .resource::<ViewRegistry>()
            .map_or(0, ViewRegistry::paint_revision),
        world_has_transforms(world),
    );
    #[cfg(test)]
    local_layout_tests::record_preparation();
    Ok(true)
}

/// Resolve active `Dirty` leaf updates in place when tree structure, non-style
/// geometry, transforms, clips, and fonts are unchanged.
///
/// Admits both geometry-preserving `Text` leaves (text changes whose measured
/// dimensions stay identical) and fixed-box non-text flow leaves (such as
/// progress-bar fills resizing inside fixed-size tracks), including frames that
/// mix both. On success, dirty flags are promoted to `VisualDirty` and the
/// caller stays on the O(dirty) `PaintOnly` path while keeping `PreparedPaint`
/// and `HitTestGeometry` intact.
#[inline(never)]
pub(in crate::ui::render_system) fn try_update_local_leaf_geometry(
    world: &mut World,
    root: Entity,
    snapshot: &mut LayoutSnapshot,
    output_scale: Fixed,
    paint_rev: u64,
) -> Result<bool, TextLayoutFailure> {
    use crate::ecs::world::RevisionGroup;
    use crate::text::{TextLayoutHandle, TextMeasure};
    use crate::ui::widgets::Text;

    let Some(prev_geom_rev) = snapshot.seeded_geometry_revision else {
        return Ok(false);
    };
    let geom_rev = world.revision_group(RevisionGroup::Geometry);
    let non_style_rev = world.revision_group(RevisionGroup::NonStyleGeometry);
    if snapshot.bindings_pending
        || !world.is_watching_component_entities::<Style>()
        || world.has_pending_component_changes()
        || !snapshot.maintenance_current(world)
        || !snapshot.scroll_config_current(world)
        || snapshot.safe_area.has_contour()
        || damage::needs_geometry_preparation(world)
        || snapshot.seeded_has_transforms_or_clips
        || scroll::needs_tracking(world)
        || snapshot.node_rects.len() != snapshot.entities.len()
        || snapshot.seeded_non_style_geometry_revision != Some(non_style_rev)
        || snapshot.seeded_output_scale != output_scale
        || snapshot.seeded_paint_revision != paint_rev
        || ui::branch::is_hidden_in_tree(world, root)
        || world
            .storage::<ui::layout_binding::LayoutBinding>()
            .is_some_and(|storage| !storage.is_empty())
        || crate::input::event::runtime::size_observer_count(world) != 0
        || ui::view::ViewRegistry::has_layout_updates(world)
    {
        return Ok(false);
    }
    let font_inputs = FontInputs::capture(world);
    if !snapshot.inputs.font_inputs.matches(&font_inputs) {
        return Ok(false);
    }
    let style_geometry_changed = snapshot.seeded_geometry_revision != Some(geom_rev);
    let current_text_inputs = TextInputRevisions::capture(world);
    let text_style_metrics_changed = snapshot.inputs.text_inputs.map(|t| t.style_metrics)
        != current_text_inputs.map(|t| t.style_metrics);

    snapshot.local_leaf_candidates.clear();
    let mut has_text_candidates = false;
    let mut has_fixed_box_candidates = false;
    {
        let Some(dirty_storage) = world
            .storage::<ui::dirty::Dirty>()
            .filter(|storage| !storage.is_empty())
        else {
            return Ok(false);
        };
        let styles = LayoutStyleReader::new(world);
        let text_storage = world
            .resource::<Outputs<TextGeometry>>()
            .map(Outputs::storage);
        for &entity in dirty_storage.entities() {
            let Some(pos) = snapshot.position_of(entity) else {
                continue;
            };
            if snapshot.local_leaf_candidates.len() == MAX_LOCAL_LEAF_DIRTY || entity == root {
                return Ok(false);
            }
            let Some(style) = world.get::<Style>(entity) else {
                return Ok(false);
            };
            if !LocalLeafPolicy::admits_in_place_leaf(world, entity, style) {
                return Ok(false);
            }
            let Some(node_idx) = snapshot.layout_tree.node_index(entity) else {
                return Ok(false);
            };

            if let Some(text) = world.get::<Text>(entity) {
                if text.is_localized() || text_style_metrics_changed {
                    return Ok(false);
                }
                let current_node = snapshot.layout_tree.node(node_idx);
                let effective = styles.style_from(entity, &style.layout);
                let style_hash = styles.style_hash(entity, &effective);
                if style_geometry_changed && current_node.style_hash != style_hash {
                    return Ok(false);
                }
                let Some(ref storage) = text_storage else {
                    return Ok(false);
                };
                let depends_w = matches!(style.layout.width, Dimension::Auto | Dimension::Content)
                    || style.layout.min_width == Dimension::Content
                    || style.layout.max_width == Dimension::Content;
                let depends_h = matches!(style.layout.height, Dimension::Auto | Dimension::Content)
                    || style.layout.min_height == Dimension::Content
                    || style.layout.max_height == Dimension::Content;
                let (old_measure, old_padded) = if !depends_w && !depends_h {
                    (TextMeasure::default(), (Fixed::ZERO, Fixed::ZERO))
                } else if !depends_w {
                    let Some(old_handle) = world.get::<TextLayoutHandle>(entity).copied() else {
                        return Ok(false);
                    };
                    let Some(old_measure) = storage.layouts.entry_measure(old_handle) else {
                        return Ok(false);
                    };
                    let lh = resolve_padding_line_height(world, entity, style);
                    let old_padded = crate::ui::widgets::text::padded_text_intrinsic_size(
                        style,
                        old_measure,
                        lh,
                    );
                    (old_measure, old_padded)
                } else {
                    let Some(old_handle) = world.get::<TextLayoutHandle>(entity).copied() else {
                        return Ok(false);
                    };
                    let Some(old_layout_measure) = storage.layouts.entry_measure(old_handle) else {
                        return Ok(false);
                    };
                    let owner = text_layout_owner(entity);
                    let Some(old_unconstrained) = storage.layouts.unique_measurement(owner) else {
                        return Ok(false);
                    };
                    if old_layout_measure != old_unconstrained {
                        return Ok(false);
                    }
                    let lh = resolve_padding_line_height(world, entity, style);
                    let old_padded = crate::ui::widgets::text::padded_text_intrinsic_size(
                        style,
                        old_unconstrained,
                        lh,
                    );
                    (old_unconstrained, old_padded)
                };
                let resize_parent = if (depends_w || depends_h)
                    && !LocalLeafPolicy::has_resize_disqualifier(world, entity)
                    && current_node.style_hash == style_hash
                    && LocalLeafPolicy::has_strict_ancestor_chain(world, root, entity)
                {
                    world.get::<Parent>(entity).and_then(|parent| {
                        let parent_entity = parent.0;
                        if LocalLeafPolicy::has_resize_blocked_parent(world, parent_entity) {
                            return None;
                        }
                        snapshot.layout_tree.parent_of(node_idx)
                    })
                } else {
                    None
                };
                if snapshot.local_leaf_candidates.capacity() < MAX_LOCAL_LEAF_DIRTY {
                    snapshot
                        .local_leaf_candidates
                        .reserve_exact(MAX_LOCAL_LEAF_DIRTY - snapshot.local_leaf_candidates.len());
                }
                snapshot
                    .local_leaf_candidates
                    .push(LocalLeafCandidate::Text(InPlaceTextCandidate {
                        entity,
                        pos,
                        node_idx,
                        resize_parent,
                        depends_w,
                        depends_h,
                        old_measure,
                        old_padded,
                    }));
                has_text_candidates = true;
                continue;
            }

            // Fixed-box non-text leaf candidate.
            if LocalLeafPolicy::has_resize_disqualifier(world, entity) {
                return Ok(false);
            }
            let Some(parent_entity) = world.get::<Parent>(entity).map(|p| p.0) else {
                return Ok(false);
            };
            if LocalLeafPolicy::has_resize_blocked_parent(world, parent_entity) {
                return Ok(false);
            }
            let Some((parent_idx, child_offset)) = snapshot.layout_tree.parent_of(node_idx) else {
                return Ok(false);
            };
            let next_style = style.layout;
            let next_hash = styles.style_hash(entity, &next_style);
            let current_node = snapshot.layout_tree.node(node_idx);
            let new_rect = if current_node.style_hash == next_hash {
                current_node.rect
            } else {
                let Some(rect) = ui::layout::solver::solve_fixed_box_snapshot_leaf(
                    &snapshot.layout_tree,
                    parent_idx,
                    child_offset,
                    &styles,
                    next_style,
                ) else {
                    return Ok(false);
                };
                rect
            };
            if snapshot.local_leaf_candidates.capacity() < MAX_LOCAL_LEAF_DIRTY {
                snapshot
                    .local_leaf_candidates
                    .reserve_exact(MAX_LOCAL_LEAF_DIRTY - snapshot.local_leaf_candidates.len());
            }
            snapshot
                .local_leaf_candidates
                .push(LocalLeafCandidate::FixedBox(FixedBoxLeafCandidate {
                    entity,
                    pos,
                    node_idx,
                    new_rect,
                }));
            has_fixed_box_candidates = true;
        }
    }
    let count = snapshot.local_leaf_candidates.len();
    if count == 0 {
        return Ok(false);
    }

    // Validate all text candidates before committing any tree mutations.
    snapshot.local_leaf_outcomes.clear();
    if has_text_candidates {
        if snapshot.local_leaf_outcomes.capacity() < MAX_LOCAL_LEAF_DIRTY {
            snapshot
                .local_leaf_outcomes
                .reserve_exact(MAX_LOCAL_LEAF_DIRTY);
        }
        if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
            let candidates = snapshot.local_leaf_candidates.as_slice();
            cache.storage_mut().layouts.retire_owners(|owner| {
                candidates.iter().any(|candidate| {
                    matches!(candidate, LocalLeafCandidate::Text(c) if text_layout_owner(c.entity) == owner)
                })
            });
        }
        for i in 0..count {
            let LocalLeafCandidate::Text(candidate) = snapshot.local_leaf_candidates[i] else {
                continue;
            };
            let old_rect = snapshot.node_rects[candidate.pos];
            let resize_parent = candidate.resize_parent.map(|(parent_idx, child_offset)| {
                (&snapshot.layout_tree, parent_idx, child_offset)
            });
            let Some(outcome) = update_in_place_text_layout(
                world,
                candidate.entity,
                InPlaceTextUpdate {
                    old_rect,
                    depends_w: candidate.depends_w,
                    depends_h: candidate.depends_h,
                    old_measure: candidate.old_measure,
                    old_padded: candidate.old_padded,
                    resize_parent,
                },
            )?
            else {
                return Ok(false);
            };
            snapshot.local_leaf_outcomes.push(outcome);
        }
    }

    // Commit all validated leaf updates atomically (cannot fail).
    let mut has_resized_text_candidates = false;
    let mut outcome_idx = 0usize;
    for i in 0..count {
        #[cfg(feature = "perf")]
        crate::core::perf::probe_layout_refresh_node();
        match snapshot.local_leaf_candidates[i] {
            LocalLeafCandidate::Text(candidate) => {
                let outcome = snapshot.local_leaf_outcomes[outcome_idx];
                outcome_idx += 1;
                world.insert(candidate.entity, outcome.handle);
                let old_rect = snapshot.node_rects[candidate.pos];
                let padded_changed = (candidate.depends_w || candidate.depends_h)
                    && outcome.new_padded != candidate.old_padded;
                let rect_changed = outcome.new_rect != old_rect;
                if padded_changed || rect_changed {
                    let node = snapshot.layout_tree.node_mut(candidate.node_idx);
                    if padded_changed {
                        let style = world
                            .get::<Style>(candidate.entity)
                            .expect("validated text leaf style");
                        if candidate.depends_w {
                            node.set_intrinsic_width(Some(outcome.new_padded.0));
                        }
                        node.set_intrinsic_height_opt(Some(outcome.new_padded.1));
                        ui::layout::solver::sync_snapshot_leaf_compressible_width(
                            node,
                            &style.layout,
                        );
                    }
                    if rect_changed {
                        node.rect = outcome.new_rect;
                    }
                }
                if rect_changed {
                    snapshot.node_rects[candidate.pos] = outcome.new_rect;
                    if let Some(computed) = world.get_mut::<ui::ComputedRect>(candidate.entity) {
                        if computed.0 != outcome.new_rect {
                            computed.0 = outcome.new_rect;
                        }
                    } else {
                        world.insert(candidate.entity, ui::ComputedRect(outcome.new_rect));
                    }
                    snapshot.prepared_paint.clear_coverage_at(candidate.pos);
                    has_resized_text_candidates = true;
                }
            }
            LocalLeafCandidate::FixedBox(candidate) => {
                let style = world
                    .get::<Style>(candidate.entity)
                    .expect("validated fixed-box leaf style");
                let next_style = style.layout;
                let next_hash = hash_layout_style_with_insets(
                    &next_style,
                    LayoutInsets::border(style.border_inset()),
                );
                let node = snapshot.layout_tree.node_mut(candidate.node_idx);
                node.set_style_with_hash(&next_style, next_hash);
                node.rect = candidate.new_rect;
                snapshot.node_rects[candidate.pos] = candidate.new_rect;
                if let Some(computed) = world.get_mut::<ui::ComputedRect>(candidate.entity) {
                    if computed.0 != candidate.new_rect {
                        computed.0 = candidate.new_rect;
                    }
                } else {
                    world.insert(candidate.entity, ui::ComputedRect(candidate.new_rect));
                }
                snapshot.prepared_paint.clear_coverage_at(candidate.pos);
            }
        }
    }
    // Drain component query notifications queued by `TextLayoutHandle` / `ComputedRect`
    // writes before clearing `Dirty`, so `has_pending_component_changes()` stays false
    // and `PaintOnly` damage collection runs directly on the updated leaves.
    ui::view::ViewRegistry::invalidate_queries(world);
    for &candidate in &snapshot.local_leaf_candidates {
        let entity = candidate.entity();
        world.remove::<ui::dirty::Dirty>(entity);
        world.invalidate_visual(entity);
    }
    if has_text_candidates || has_fixed_box_candidates {
        snapshot.inputs.text_inputs = TextInputRevisions::capture(world);
    }
    let final_geom_rev = world.revision_group(RevisionGroup::Geometry);
    if has_fixed_box_candidates || has_resized_text_candidates || style_geometry_changed {
        snapshot.seeded_geometry_revision = Some(final_geom_rev);
        snapshot.seeded_non_style_geometry_revision =
            Some(world.revision_group(RevisionGroup::NonStyleGeometry));
    }
    crate::input::event::hit_test::sync_unchanged_layout_revision(
        world,
        root,
        snapshot.inputs.logical_w,
        snapshot.inputs.logical_h,
        prev_geom_rev,
        final_geom_rev,
    );
    Ok(true)
}
