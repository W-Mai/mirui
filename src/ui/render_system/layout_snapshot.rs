use super::text_layout::{
    InPlaceTextUpdate, TextInputReuse, TextLayoutFailure, apply_input_intrinsic,
    apply_static_glyph_intrinsic, apply_text_intrinsic, layout_text_node, layout_text_tree,
    prepare_text_geometry, publish_text_geometry, reuse_text_inputs, reuse_text_intrinsic,
    text_layout_owner, update_in_place_text_layout, visible_text_owner,
};
use super::{output_plan, prepared_paint::PreparedPaint};
use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::text::TextGeometry;
use crate::types::{Dimension, Fixed, Rect, Viewport};
use crate::ui::layout::{
    LayoutFlags, LayoutInsets, LayoutStyle, LayoutStyleReader, ParkedArena, ParkedRoot,
    SnapshotNode, SnapshotTree, compute_snapshot_layout, hash_layout_style_with_insets,
};
use crate::ui::view::ViewRegistry;
use crate::ui::{self, Children, Outputs, Parent, Style, Widget};
use alloc::{boxed::Box, vec::Vec};

#[cfg(test)]
use super::local_layout_tests;

const SENTINEL_ENTITY: Entity = Entity {
    id: u32::MAX,
    generation: u32::MAX,
};

fn node_clamp_auto_width(world: &World, entity: Entity) -> bool {
    !world.has::<crate::ui::widgets::Button>(entity) && !world.has::<crate::text::TextPath>(entity)
}

fn node_scrolls_x(world: &World, entity: Entity) -> bool {
    world.get::<ScrollConfig>(entity).is_some_and(|config| {
        matches!(config.direction, ScrollAxis::Horizontal | ScrollAxis::Both)
            && world.has::<ScrollOffset>(entity)
    })
}

fn world_has_transforms(world: &World) -> bool {
    world.has_any_by_id(core::any::TypeId::of::<
        crate::ui::widgets::transform::WidgetTransform,
    >()) || world.has_any_by_id(core::any::TypeId::of::<
        crate::ui::widgets::transform_3d::WidgetTransform3D,
    >())
}

pub(crate) fn display_pixel_aspect(world: &World) -> Fixed {
    world.resource::<crate::surface::DisplayInfo>().map_or(
        Fixed::ONE,
        crate::surface::DisplayInfo::effective_pixel_aspect,
    )
}

pub(crate) fn resolve_inherited_line_height(world: &World, entity: Entity, style: &Style) -> Fixed {
    let typography = ui::Typography::inherited(world, entity, style);
    let lh = crate::render::font::resolve_or_default(world, typography.font_stack.primary())
        .map_or_else(
            || Fixed::from_int(i32::from(typography.font_size.unwrap_or(16))),
            |font| {
                let ppem = font.ppem_for(typography.font_size);
                font.metrics(ppem).line_height
            },
        );
    lh.max(Fixed::ONE)
}

pub(crate) fn resolve_padding_line_height(world: &World, entity: Entity, style: &Style) -> Fixed {
    if style.layout.padding.has_em() {
        resolve_inherited_line_height(world, entity, style)
    } else {
        Fixed::ONE
    }
}

fn world_has_font_metric_leaf(world: &World) -> bool {
    use core::any::TypeId;
    world.has_any_by_id(TypeId::of::<ui::widgets::Text>())
        || world.has_any_by_id(TypeId::of::<ui::widgets::TextInput>())
        || world.has_any_by_id(TypeId::of::<ui::widgets::StaticGlyphRun>())
        || world
            .resource::<ViewRegistry>()
            .is_some_and(|registry| registry.has_font_metric_leaf_in(world))
        || world
            .storage::<Style>()
            .is_some_and(|styles| styles.iter().any(|(_, style)| style.layout.has_em()))
}

fn apply_leaf_intrinsics(
    world: &World,
    entity: Entity,
    style: &Style,
    effective_layout: &LayoutStyle,
    node: &mut SnapshotNode,
) {
    apply_static_glyph_intrinsic(world, entity, style, node);
    apply_input_intrinsic(world, entity, style, node);
    if node.intrinsic_width().is_none()
        && node.intrinsic_height().is_none()
        && let Some(registry) = world.resource::<ViewRegistry>()
        && registry.has_leaf_intrinsics()
    {
        for hook in registry.leaf_intrinsic_iter() {
            if world.has_type_ref(entity, &hook.component) {
                (hook.apply)(world, entity, style, effective_layout, node);
                if node.intrinsic_width().is_some() || node.intrinsic_height().is_some() {
                    break;
                }
            }
        }
    }
}

fn make_snapshot_node(
    world: &World,
    styles: &LayoutStyleReader<'_>,
    entity: Entity,
    active: bool,
) -> Result<Option<SnapshotNode>, TextLayoutFailure> {
    if world.get::<Widget>(entity).is_none() {
        return Ok(None);
    }
    let Some(style) = world.get::<Style>(entity) else {
        return Ok(None);
    };
    let effective = styles.style_from(entity, &style.layout);
    let mut node = SnapshotNode::new_with_insets(entity, &effective, styles.insets(entity));
    if world.has::<crate::ui::widgets::Text>(entity) && node_clamp_auto_width(world, entity) {
        node.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    }
    if node_scrolls_x(world, entity) {
        node.flags.set(LayoutFlags::SCROLLS_X, true);
    }
    if active {
        apply_text_intrinsic(world, entity, &mut node)?;
        apply_leaf_intrinsics(world, entity, style, &effective, &mut node);
    }
    Ok(Some(node))
}

/// Iteratively build a flat BFS [`SnapshotTree`] from ECS entities (used by fallback paths
/// that have no retained [`LayoutSnapshot`]).
pub(super) fn build_snapshot_tree(
    world: &World,
    root: Entity,
) -> Result<Option<SnapshotTree>, TextLayoutFailure> {
    if ui::branch::is_authored_hidden(world, root) {
        return Ok(None);
    }
    let styles = LayoutStyleReader::new(world);
    let Some(root_node) = make_snapshot_node(world, &styles, root, true)? else {
        return Ok(None);
    };
    let mut tree = SnapshotTree::default();
    tree.nodes.push(root_node);
    let mut cursor = 0usize;
    while cursor < tree.nodes.len() {
        let parent_entity = tree.nodes[cursor].entity;
        let first_child = tree.nodes.len() as u32;
        if let Some(children) = world.get::<Children>(parent_entity) {
            for &child in &children.0 {
                if ui::branch::is_authored_hidden(world, child) {
                    continue;
                }
                if let Some(child_node) = make_snapshot_node(world, &styles, child, true)? {
                    tree.nodes.push(child_node);
                }
            }
        }
        let count = (tree.nodes.len() as u32) - first_child;
        tree.nodes[cursor].first_child = first_child;
        tree.nodes[cursor].child_count = u16::try_from(count).unwrap_or(u16::MAX);
        cursor += 1;
    }
    tree.rebuild_indices();
    Ok(Some(tree))
}

#[derive(Default)]
struct LayoutStorageDemand {
    nodes: usize,
    parked_roots: usize,
    max_entity_id: u32,
    missing_computed: usize,
    missing_visual_dirty: usize,
    missing_prev: usize,
    missing_text_handles: usize,
    missing_input_handles: usize,
    missing_scroll_bounds: usize,
}

fn count_layout_storage(world: &World, entity: Entity, demand: &mut LayoutStorageDemand) {
    if world.get::<Widget>(entity).is_none() || world.get::<Style>(entity).is_none() {
        return;
    }
    demand.nodes = demand.nodes.saturating_add(1);
    if world.has::<ui::Hidden>(entity) || world.has::<ui::branch::CachedBranchVisibility>(entity) {
        demand.parked_roots = demand.parked_roots.saturating_add(1);
    }
    demand.max_entity_id = demand.max_entity_id.max(entity.id);
    demand.missing_computed += usize::from(world.get::<ui::ComputedRect>(entity).is_none());
    demand.missing_visual_dirty += usize::from(!world.has::<ui::dirty::VisualDirty>(entity));
    demand.missing_prev += usize::from(world.get::<ui::dirty::PaintedCoverage>(entity).is_none());
    demand.missing_scroll_bounds += usize::from(
        world.has::<ScrollOffset>(entity)
            && !world.has::<crate::input::event::scroll::ScrollBounds>(entity),
    );
    demand.missing_text_handles += usize::from(
        world.get::<crate::ui::widgets::Text>(entity).is_some()
            && world.get::<crate::text::TextLayoutHandle>(entity).is_none(),
    );
    demand.missing_input_handles += usize::from(
        world.has::<ui::widgets::TextEditing>(entity)
            && !world.has::<ui::widgets::text_editing::geometry::TextEditingLayoutHandle>(entity),
    );
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            count_layout_storage(world, child, demand);
        }
    }
}

fn push_parked_subtree(
    world: &World,
    styles: &LayoutStyleReader<'_>,
    root_entity: Entity,
    parked: &mut ParkedArena,
) {
    if parked.roots.iter().any(|r| r.entity == root_entity) {
        return;
    }
    let Some(style) = world.get::<Style>(root_entity) else {
        return;
    };
    let effective = styles.style_from(root_entity, &style.layout);
    let start = parked.nodes.len() as u32;
    parked.nodes.push(SnapshotNode::new_with_insets(
        root_entity,
        &effective,
        styles.insets(root_entity),
    ));
    let mut cursor = start as usize;
    while cursor < parked.nodes.len() {
        let cur_entity = parked.nodes[cursor].entity;
        let rel_first = (parked.nodes.len() as u32) - start;
        if let Some(children) = world.get::<Children>(cur_entity) {
            for &sub in &children.0 {
                if world.get::<Widget>(sub).is_none() {
                    continue;
                }
                let Some(sub_style) = world.get::<Style>(sub) else {
                    continue;
                };
                let sub_eff = styles.style_from(sub, &sub_style.layout);
                parked.nodes.push(SnapshotNode::new_with_insets(
                    sub,
                    &sub_eff,
                    styles.insets(sub),
                ));
            }
        }
        let count = (parked.nodes.len() as u32) - start - rel_first;
        parked.nodes[cursor].first_child = rel_first;
        parked.nodes[cursor].child_count = u16::try_from(count).unwrap_or(u16::MAX);
        cursor += 1;
    }
    let len = (parked.nodes.len() as u32) - start;
    parked.roots.push(ParkedRoot {
        entity: root_entity,
        start,
        len,
    });
}

fn sync_parked_arena(
    world: &World,
    styles: &LayoutStyleReader<'_>,
    tree: &SnapshotTree,
    parked: &mut ParkedArena,
    parked_changed: &mut bool,
) {
    let mut any_hidden = false;
    for node in &tree.nodes {
        let Some(children) = world.get::<Children>(node.entity) else {
            continue;
        };
        for &child in &children.0 {
            if world.get::<Widget>(child).is_some()
                && world.get::<Style>(child).is_some()
                && ui::branch::is_authored_hidden(world, child)
            {
                any_hidden = true;
                break;
            }
        }
        if any_hidden {
            break;
        }
    }
    if !any_hidden {
        if !parked.is_empty() {
            parked.clear();
            *parked_changed = true;
        }
        return;
    }
    let old_fp = parked.fingerprint();
    parked.clear();
    for node in &tree.nodes {
        let Some(children) = world.get::<Children>(node.entity) else {
            continue;
        };
        for &child in &children.0 {
            if world.get::<Widget>(child).is_some()
                && world.get::<Style>(child).is_some()
                && ui::branch::is_authored_hidden(world, child)
            {
                push_parked_subtree(world, styles, child, parked);
            }
        }
    }
    if parked.fingerprint() != old_fp {
        *parked_changed = true;
    }
}

fn build_retained_snapshot_tree(
    world: &World,
    root: Entity,
    tree: &mut SnapshotTree,
    parked: &mut ParkedArena,
    parked_changed: &mut bool,
) -> Result<bool, TextLayoutFailure> {
    if ui::branch::is_authored_hidden(world, root) {
        return Ok(false);
    }
    let styles = LayoutStyleReader::new(world);
    let Some(root_node) = make_snapshot_node(world, &styles, root, false)? else {
        return Ok(false);
    };
    tree.nodes.clear();
    tree.nodes.push(root_node);
    let mut cursor = 0usize;
    while cursor < tree.nodes.len() {
        let parent_entity = tree.nodes[cursor].entity;
        let first_child = tree.nodes.len() as u32;
        if let Some(children) = world.get::<Children>(parent_entity) {
            for &child in &children.0 {
                if world.get::<Widget>(child).is_none() || world.get::<Style>(child).is_none() {
                    continue;
                }
                if ui::branch::is_authored_hidden(world, child) {
                    push_parked_subtree(world, &styles, child, parked);
                    *parked_changed = true;
                } else if let Some(child_node) = make_snapshot_node(world, &styles, child, false)? {
                    tree.nodes.push(child_node);
                }
            }
        }
        let count = (tree.nodes.len() as u32) - first_child;
        tree.nodes[cursor].first_child = first_child;
        tree.nodes[cursor].child_count = u16::try_from(count).unwrap_or(u16::MAX);
        cursor += 1;
    }
    tree.rebuild_indices();
    // Apply text and leaf intrinsics in exact DFS preorder so bounded cache errors report
    // the first failing node deterministically.
    for dfs_pos in 0..tree.dfs_to_node().len() {
        let node_idx = tree.dfs_to_node()[dfs_pos];
        let entity = tree.node(node_idx).entity;
        let style = world.get::<Style>(entity).expect("retained layout style");
        let effective = styles.style_from(entity, &style.layout);
        let node = tree.node_mut(node_idx);
        apply_text_intrinsic(world, entity, node)?;
        apply_leaf_intrinsics(world, entity, style, &effective, node);
    }
    Ok(true)
}

fn collect_layout_reachability(world: &World, root: Entity, out: &mut Vec<Entity>) -> bool {
    if !world.has::<Widget>(root) || !world.has::<Style>(root) {
        return true;
    }
    if out.try_reserve(1).is_err() {
        return false;
    }
    out.push(root);
    world.get::<Children>(root).is_none_or(|children| {
        children
            .0
            .iter()
            .all(|&child| collect_layout_reachability(world, child, out))
    })
}

#[cold]
#[inline(never)]
fn prune_parked_layout_nodes(
    world: &World,
    root: Entity,
    active_entities: &[Entity],
    parked: &mut ParkedArena,
    reachable: &mut Vec<Entity>,
) {
    if parked.is_empty() {
        reachable.clear();
        if reachable.capacity() > active_entities.len().max(1).saturating_mul(4) {
            *reachable = Vec::new();
        }
        return;
    }
    reachable.clear();
    let indexed = collect_layout_reachability(world, root, reachable);
    if indexed {
        crate::core::sort::sort_entities(reachable);
    }
    if parked.is_empty() || reachable.capacity() > reachable.len().max(1).saturating_mul(4) {
        *reachable = Vec::new();
    }
}

#[derive(Default)]
pub(super) struct LayoutTreeChanges {
    pub(super) parked: bool,
    structure: bool,
    scroll_config_changed: bool,
    reuse_inputs: TextInputReuse,
    solve: ui::layout::solve::SolveScope,
}

fn structural_matches_active(world: &World, root: Entity, tree: &SnapshotTree) -> bool {
    if tree.nodes.is_empty() || tree.nodes[0].entity != root {
        return false;
    }
    for node_idx in 0..tree.nodes.len() {
        let node = &tree.nodes[node_idx];
        let existing_children = tree.children(node_idx as u32);
        let mut seen = 0usize;
        if let Some(children) = world.get::<Children>(node.entity) {
            for &child in &children.0 {
                if world.get::<Widget>(child).is_none()
                    || world.get::<Style>(child).is_none()
                    || ui::branch::is_authored_hidden(world, child)
                {
                    continue;
                }
                if existing_children.get(seen).map(|c| c.entity) != Some(child) {
                    return false;
                }
                seen += 1;
            }
        }
        if seen != existing_children.len() {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub(super) fn refresh_layout_tree(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    tree: &mut SnapshotTree,
    safe_area: &mut ui::layout::SafeAreaTable,
    staging: &mut Vec<SnapshotNode>,
    parked: &mut ParkedArena,
    changes: &mut LayoutTreeChanges,
) -> Result<bool, TextLayoutFailure> {
    if world.get::<Widget>(root).is_none()
        || world.get::<Style>(root).is_none()
        || ui::branch::is_authored_hidden(world, root)
    {
        return Ok(false);
    }
    if structural_matches_active(world, root, tree) {
        safe_area.prepare(tree, world, logical_w, logical_h);
        let styles = if safe_area.is_empty() {
            LayoutStyleReader::new(world)
        } else {
            LayoutStyleReader::with_safe_table(world, safe_area)
        };
        refresh_stable_layout_tree(world, tree, safe_area, changes)?;
        sync_parked_arena(world, &styles, tree, parked, &mut changes.parked);
        return Ok(true);
    }

    changes.structure = true;
    core::mem::swap(&mut tree.nodes, staging);
    tree.nodes.clear();
    if tree.nodes.capacity() < staging.len() {
        tree.nodes.reserve(staging.len());
    }

    {
        let styles = LayoutStyleReader::new(world);
        let take_or_create = |entity: Entity,
                              staging: &mut [SnapshotNode],
                              tree: &SnapshotTree,
                              parked: &ParkedArena,
                              parked_changed: &mut bool|
         -> SnapshotNode {
            if let Some(old_idx) = tree.mapped_index_in(staging, entity) {
                let mut node = staging[old_idx as usize];
                staging[old_idx as usize].entity = SENTINEL_ENTITY;
                node.first_child = 0;
                node.child_count = 0;
                return node;
            }
            if let Some(old_parked) = parked.find_node(entity) {
                *parked_changed = true;
                let mut node = *old_parked;
                node.first_child = 0;
                node.child_count = 0;
                return node;
            }
            let effective = styles.style(entity);
            SnapshotNode::new_with_insets(entity, &effective, styles.insets(entity))
        };

        let root_node = take_or_create(root, staging, tree, parked, &mut changes.parked);
        tree.nodes.push(root_node);
        let mut cursor = 0usize;
        while cursor < tree.nodes.len() {
            let parent_entity = tree.nodes[cursor].entity;
            let first_child = tree.nodes.len() as u32;
            if let Some(children) = world.get::<Children>(parent_entity) {
                for &child in &children.0 {
                    if world.get::<Widget>(child).is_none()
                        || world.get::<Style>(child).is_none()
                        || ui::branch::is_authored_hidden(world, child)
                    {
                        continue;
                    }
                    let child_node =
                        take_or_create(child, staging, tree, parked, &mut changes.parked);
                    tree.nodes.push(child_node);
                }
            }
            let count = (tree.nodes.len() as u32) - first_child;
            tree.nodes[cursor].first_child = first_child;
            tree.nodes[cursor].child_count = u16::try_from(count).unwrap_or(u16::MAX);
            cursor += 1;
        }
    }

    // Invalidate subtree paint on every newly hidden or detached root from the previous active tree.
    if !staging.is_empty() {
        if staging[0].entity != SENTINEL_ENTITY {
            world.invalidate_subtree_paint(staging[0].entity);
        } else {
            for old_idx in 0..staging.len() {
                if staging[old_idx].entity != SENTINEL_ENTITY {
                    continue;
                }
                let child_range = staging[old_idx].child_range();
                for child_idx in child_range {
                    let removed = staging[child_idx].entity;
                    if removed != SENTINEL_ENTITY {
                        world.invalidate_subtree_paint(removed);
                    }
                }
            }
        }
    }
    staging.clear();

    tree.rebuild_indices();
    safe_area.prepare(tree, world, logical_w, logical_h);
    {
        let styles = if safe_area.is_empty() {
            LayoutStyleReader::new(world)
        } else {
            LayoutStyleReader::with_safe_table(world, safe_area)
        };
        sync_parked_arena(world, &styles, tree, parked, &mut changes.parked);
    }
    refresh_stable_layout_tree(world, tree, safe_area, changes)?;
    Ok(true)
}

fn refresh_layout_values(
    world: &World,
    styles: &LayoutStyleReader<'_>,
    entity: Entity,
    node: &mut SnapshotNode,
    style: &Style,
    changes: &mut LayoutTreeChanges,
) -> Result<(), TextLayoutFailure> {
    let next_style = styles.style_from(entity, &style.layout);
    let next_hash = hash_layout_style_with_insets(&next_style, styles.insets(entity));
    let has_text = world.has::<crate::ui::widgets::Text>(entity);
    if changes.reuse_inputs.enabled()
        && !changes.scroll_config_changed
        && node.style_hash == next_hash
        && !has_text
        && !node.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
        && !world.has::<ui::dirty::Dirty>(entity)
        && !world.has::<crate::ui::widgets::StaticGlyphRun>(entity)
        && (matches!(changes.reuse_inputs, TextInputReuse::UnchangedInputs)
            || (!world.has::<ui::widgets::TextInput>(entity)
                && !world
                    .resource::<ViewRegistry>()
                    .is_some_and(|registry| registry.is_font_metric_entity(world, entity))))
    {
        return Ok(());
    }
    #[cfg(test)]
    local_layout_tests::record_input_visit(false);
    let observe_solve = !changes.structure && changes.solve != ui::layout::solve::SolveScope::Full;
    let was_absolute = node.was_absolute();
    let next_clamp_auto_width = has_text && node_clamp_auto_width(world, entity);
    let next_scrolls_x = if changes.scroll_config_changed {
        node_scrolls_x(world, entity)
    } else {
        node.flags.contains(LayoutFlags::SCROLLS_X)
    };
    let flags_changed = node.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH) != next_clamp_auto_width
        || node.flags.contains(LayoutFlags::SCROLLS_X) != next_scrolls_x;
    let style_unchanged = node.style_hash == next_hash && !flags_changed;
    let style_changed = observe_solve && !style_unchanged;
    let old_intrinsic = (node.intrinsic_width(), node.intrinsic_height());
    node.set_style_with_hash(&next_style, next_hash);
    node.flags
        .set(LayoutFlags::CLAMP_AUTO_WIDTH, next_clamp_auto_width);
    node.flags.set(LayoutFlags::SCROLLS_X, next_scrolls_x);
    node.clear_intrinsic();
    let settled_intrinsic = style_unchanged
        .then_some(old_intrinsic)
        .and_then(|(w, h)| w.zip(h));
    let reused = changes.reuse_inputs.enabled()
        && reuse_text_inputs(world, entity, changes.reuse_inputs)
        && reuse_text_intrinsic(world, entity, style, node, settled_intrinsic);
    if !reused {
        apply_text_intrinsic(world, entity, node)?;
    }
    apply_leaf_intrinsics(world, entity, style, &next_style, node);
    if observe_solve
        && (style_changed || old_intrinsic != (node.intrinsic_width(), node.intrinsic_height()))
    {
        changes.solve.observe(node, &next_style, was_absolute);
    }
    Ok(())
}

// The snapshot's maintenance revisions certify membership and child order.
// Unchanged values reuse measurements from the common text cache.
pub(super) fn refresh_stable_layout_tree(
    world: &World,
    tree: &mut SnapshotTree,
    safe_area: &ui::layout::SafeAreaTable,
    changes: &mut LayoutTreeChanges,
) -> Result<(), TextLayoutFailure> {
    let styles = if safe_area.is_empty() {
        LayoutStyleReader::new(world)
    } else {
        LayoutStyleReader::with_safe_table(world, safe_area)
    };
    for dfs_pos in 0..tree.dfs_to_node().len() {
        let node_idx = tree.dfs_to_node()[dfs_pos];
        let entity = tree.node(node_idx).entity;
        let style = world.get::<Style>(entity).expect("retained layout style");
        refresh_layout_values(
            world,
            &styles,
            entity,
            tree.node_mut(node_idx),
            style,
            changes,
        )?;
    }
    Ok(())
}

// Incremental callers have delivered input invalidations before entering here.
// Explicit layout preparation continues to inspect all current inputs.
#[inline(never)]
fn prepare_local_layout(
    world: &mut World,
    snapshot: &mut LayoutSnapshot,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
) -> Result<bool, TextLayoutFailure> {
    use ui::layout::solve::SolveScope;

    if !snapshot.matches(root, logical_w, logical_h)
        || !snapshot.screen_radius_current(world)
        || !snapshot.screen_insets_current(world)
        || !snapshot.safe_area_current(world)
        || !snapshot.contour_scroll_current(world)
        || snapshot.bindings_pending
        || !snapshot.maintenance_current(world)
        || !snapshot.scroll_config_current(world)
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
    if dirty.next().is_some() {
        return Ok(false);
    }
    if target == root {
        return Ok(false);
    }
    let Some(node_idx) = snapshot.layout_tree.node_index(target) else {
        return Ok(false);
    };
    let node = snapshot.layout_tree.node(node_idx);
    if !node.is_leaf()
        || !node.was_absolute()
        || world.has::<ui::IgnoreSafeArea>(target)
        || world.has::<ui::ConcentricRadius>(target)
        || world.has::<ui::FollowContour>(target)
    {
        return Ok(false);
    }
    let Some(style) = world.get::<Style>(target) else {
        return Ok(false);
    };
    // Local preparation skips the full tree's text frame boundary. Reclaim
    // the old measurement and layout of this leaf before measuring its new
    // value. Other labels still need their existing handles for painting.
    if world.has::<crate::text::TextLayoutHandle>(target)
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

const MAX_LOCAL_LEAF_DIRTY: usize = 16;
const MAX_LOCAL_LEAF_DEPTH: usize = 16;

#[derive(Clone, Copy)]
struct InPlaceTextCandidate {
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
struct FixedBoxLeafCandidate {
    entity: Entity,
    pos: usize,
    node_idx: u32,
    new_rect: Rect,
}

#[derive(Clone, Copy)]
enum LocalLeafCandidate {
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

/// Verify `entity` has strict `Parent` links at every hop up to `root`.
/// Required whenever a leaf's bounding rect may resize under `PaintOnly` so
/// `expand_subtree_bounds_to_root` can walk every ancestor via `Parent`.
fn has_strict_ancestor_chain(world: &World, root: Entity, entity: Entity) -> bool {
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

fn has_local_resize_disqualifier(world: &World, entity: Entity) -> bool {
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
pub(super) fn try_update_local_leaf_geometry(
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
        || super::damage::needs_geometry_preparation(world)
        || snapshot.seeded_has_transforms_or_clips
        || super::scroll::needs_tracking(world)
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
    if !snapshot.font_inputs.matches(&font_inputs) {
        return Ok(false);
    }
    let style_geometry_changed = snapshot.seeded_geometry_revision != Some(geom_rev);
    let current_text_inputs = TextInputRevisions::capture(world);
    let text_style_metrics_changed = snapshot.text_inputs.map(|t| t.style_metrics)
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
            if style.clip_children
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
                || world.has::<ui::IgnoreSafeArea>(entity)
                || world.has::<ui::ConcentricRadius>(entity)
                || world.has::<ui::FollowContour>(entity)
            {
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
                let style_hash = hash_layout_style_with_insets(&effective, styles.insets(entity));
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
                    && !has_local_resize_disqualifier(world, entity)
                    && current_node.style_hash == style_hash
                    && has_strict_ancestor_chain(world, root, entity)
                {
                    world.get::<Parent>(entity).and_then(|parent| {
                        let parent_entity = parent.0;
                        if world.has::<ScrollOffset>(parent_entity)
                            || world.has::<ScrollConfig>(parent_entity)
                            || ui::widgets::split_pane::is_split_pane(world, parent_entity)
                        {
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
            if has_local_resize_disqualifier(world, entity) {
                return Ok(false);
            }
            let Some(parent_entity) = world.get::<Parent>(entity).map(|p| p.0) else {
                return Ok(false);
            };
            if world.has::<ScrollOffset>(parent_entity)
                || world.has::<ScrollConfig>(parent_entity)
                || ui::widgets::split_pane::is_split_pane(world, parent_entity)
            {
                return Ok(false);
            }
            let Some((parent_idx, child_offset)) = snapshot.layout_tree.parent_of(node_idx) else {
                return Ok(false);
            };
            let next_style = style.layout;
            let next_hash = hash_layout_style_with_insets(&next_style, styles.insets(entity));
            let current_node = snapshot.layout_tree.node(node_idx);
            let new_rect = if current_node.style_hash == next_hash {
                current_node.rect
            } else {
                let Some(rect) = ui::layout::snapshot_flex::solve_fixed_box_snapshot_leaf(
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
                        ui::layout::snapshot_flex::sync_snapshot_leaf_compressible_width(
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
        snapshot.text_inputs = TextInputRevisions::capture(world);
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
        snapshot.logical_w,
        snapshot.logical_h,
        prev_geom_rev,
        final_geom_rev,
    );
    Ok(true)
}

#[cold]
#[inline(never)]
fn clear_hidden_root_layout(world: &mut World) {
    output_plan::invalidate_structure(world);
    if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
        cache
            .storage_mut()
            .layouts
            .begin_frame_with_owner_filter(|_| false);
    }
}

#[cold]
#[inline(never)]
fn reserve_initial_layout_storage(world: &mut World, root: Entity) -> LayoutStorageDemand {
    let mut demand = LayoutStorageDemand::default();
    count_layout_storage(world, root, &mut demand);
    if demand.parked_roots > 0 {
        world.reserve_dirty_traversal_stack();
    }
    if demand.missing_visual_dirty > 0 {
        world.reserve_component_storage::<ui::dirty::VisualDirty>(
            demand.max_entity_id,
            demand.missing_visual_dirty,
        );
    }
    if demand.missing_scroll_bounds > 0 {
        crate::input::event::scroll::bounds::reserve(
            world,
            demand.max_entity_id,
            demand.missing_scroll_bounds,
        );
    }
    if demand.missing_computed > 0 {
        world.reserve_component_storage::<ui::ComputedRect>(
            demand.max_entity_id,
            demand.missing_computed,
        );
    }
    if demand.missing_prev > 0 {
        world.reserve_component_storage::<ui::dirty::PaintedCoverage>(
            demand.max_entity_id,
            demand.missing_prev,
        );
    }
    if demand.missing_text_handles > 0 {
        world.reserve_component_storage::<crate::text::TextLayoutHandle>(
            demand.max_entity_id,
            demand.missing_text_handles,
        );
    }
    if demand.missing_input_handles > 0 {
        world.reserve_component_storage::<ui::widgets::text_editing::geometry::TextEditingLayoutHandle>(
            demand.max_entity_id,
            demand.missing_input_handles,
        );
    }
    demand
}

#[cold]
#[inline(never)]
fn begin_text_frame_from_tree(world: &World, root: Entity, entities: &mut Vec<Entity>) {
    entities.clear();
    collect_entities_preorder(world, root, entities);
    crate::core::sort::sort_entities(entities);
    if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
        cache
            .storage_mut()
            .layouts
            .begin_frame_with_owner_filter(|owner| visible_text_owner(world, entities, owner));
    }
    entities.clear();
}

#[cold]
#[inline(never)]
fn refresh_structural_layout_tree(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    snapshot: &mut LayoutSnapshot,
    changes: &mut LayoutTreeChanges,
) -> Result<bool, TextLayoutFailure> {
    let refreshed = refresh_layout_tree(
        world,
        root,
        logical_w,
        logical_h,
        &mut snapshot.layout_tree,
        &mut snapshot.safe_area,
        &mut snapshot.staging_nodes,
        &mut snapshot.parked,
        changes,
    );
    if changes.structure || !matches!(refreshed, Ok(true)) {
        snapshot.invalidate_geometry_plan();
        output_plan::invalidate_structure(world);
    }
    refreshed
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn build_initial_layout_snapshot(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    initial_demand: Option<&LayoutStorageDemand>,
    entities: Vec<Entity>,
    parked_changed: &mut bool,
) -> Result<Option<Box<LayoutSnapshot>>, TextLayoutFailure> {
    output_plan::invalidate_structure(world);
    let node_count = initial_demand.map_or(0, |demand| demand.nodes);
    let entity_index_capacity = initial_demand.map_or(0, |demand| {
        (demand.max_entity_id as usize).saturating_add(1)
    });
    let parked_roots = initial_demand.map_or(0, |demand| demand.parked_roots);
    let mut layout_tree = SnapshotTree::with_capacity(node_count, entity_index_capacity);
    let staging_nodes = if parked_roots > 0 {
        Vec::with_capacity(node_count)
    } else {
        Vec::new()
    };
    let mut parked = if parked_roots > 0 {
        ParkedArena::with_capacity(node_count, parked_roots.max(4))
    } else {
        ParkedArena::default()
    };
    if !build_retained_snapshot_tree(world, root, &mut layout_tree, &mut parked, parked_changed)? {
        return Ok(None);
    }
    Ok(Some(Box::new(LayoutSnapshot {
        root,
        logical_w,
        logical_h,
        screen_radius: current_screen_radius(world),
        screen_insets: current_screen_insets(world),
        safe_area_insets: current_safe_area_insets(world),
        i18n_fingerprint: current_i18n_fingerprint(world),
        style_revision: 0,
        contour_scroll_hash: 0,
        valid: false,
        bindings_pending: false,
        scroll_config_revision: [0; 2],
        maintenance_revisions: [0; 10],
        font_inputs: FontInputs::default(),
        text_inputs: None,
        layout_tree,
        safe_area: ui::layout::SafeAreaTable::default(),
        concentric_frames: Vec::new(),
        staging_nodes,
        parked,
        reachable: Vec::new(),
        entities,
        entity_to_pos: Vec::with_capacity(entity_index_capacity),
        node_rects: Vec::with_capacity(node_count),
        visual_dirty_updates: Vec::with_capacity(node_count),
        seeded_geometry_revision: None,
        seeded_non_style_geometry_revision: None,
        seeded_output_scale: Fixed::ZERO,
        seeded_paint_revision: 0,
        prepared_state_revision: 0,
        seeded_has_transforms_or_clips: true,
        paint_only_frame: false,
        paint_only_dirty_revision: 0,
        painted_damage: Vec::with_capacity(node_count),
        prepared_paint: PreparedPaint::with_capacity(node_count),
        local_leaf_candidates: Vec::with_capacity(MAX_LOCAL_LEAF_DIRTY),
        local_leaf_outcomes: Vec::with_capacity(MAX_LOCAL_LEAF_DIRTY),
        paths: ui::layout::paths::LayoutPaths::default(),
        layout_participants: Default::default(),
    })))
}

#[cold]
#[inline(never)]
fn rebuild_snapshot_entities(snapshot: &mut LayoutSnapshot) {
    snapshot.entities.clear();
    snapshot.entities.extend(
        snapshot
            .layout_tree
            .dfs_to_node()
            .iter()
            .map(|&idx| snapshot.layout_tree.node(idx).entity),
    );
    snapshot.rebuild_entity_index();
    let entity_count = snapshot.entities.len();
    if snapshot.visual_dirty_updates.capacity() < entity_count {
        snapshot.visual_dirty_updates.clear();
        snapshot.visual_dirty_updates.reserve(entity_count);
    }
}

#[inline(never)]
pub(super) fn compute_layout_snapshot(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    incremental: bool,
) -> Result<Option<Box<LayoutSnapshot>>, TextLayoutFailure> {
    world.watch_component_revision::<ScrollConfig>();
    world.watch_component_revision::<ScrollOffset>();
    LayoutSnapshot::watch_maintenance(world);
    output_plan::invalidate_geometry(world);
    let mut previous = world.take_resource_box::<LayoutSnapshot>();
    let font_inputs = FontInputs::capture(world);
    let text_inputs = TextInputRevisions::capture(world);
    if ui::branch::is_authored_hidden(world, root) {
        clear_hidden_root_layout(world);
        return Ok(None);
    }
    if incremental
        && let Some(snapshot) = &mut previous
        && snapshot.font_inputs.matches(&font_inputs)
    {
        match prepare_local_layout(world, snapshot, root, logical_w, logical_h) {
            Ok(true) => return Ok(previous),
            Ok(false) => {}
            Err(error) => {
                snapshot.invalidate();
                if let Some(snapshot) = previous {
                    world.put_resource_box(snapshot);
                }
                return Err(error);
            }
        }
    }
    let stable_entities = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.root == root && snapshot.maintenance_current(world));
    let stable_geometry = stable_entities
        && previous.as_ref().is_some_and(|snapshot| {
            snapshot.matches(root, logical_w, logical_h)
                && snapshot.screen_radius_current(world)
                && snapshot.screen_insets_current(world)
                && snapshot.safe_area_current(world)
                && !snapshot.bindings_pending
        });
    let contour_scroll_current = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.contour_scroll_current(world));
    let local_solve = stable_geometry && contour_scroll_current;
    let font_inputs_match = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.font_inputs.matches(&font_inputs));
    let text_inputs_match =
        previous.as_ref().and_then(|snapshot| snapshot.text_inputs) == text_inputs;
    let i18n_fingerprint = current_i18n_fingerprint(world);
    let i18n_matches = previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.i18n_fingerprint == i18n_fingerprint);
    let reuse_inputs = if incremental && stable_geometry && font_inputs_match && i18n_matches {
        if text_inputs.is_some() && text_inputs_match {
            TextInputReuse::UnchangedInputs
        } else {
            TextInputReuse::CleanNodes
        }
    } else {
        TextInputReuse::Disabled
    };
    let scroll_config_changed = !previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.scroll_config_current(world));
    let style_revision = world.component_revision::<Style>();
    let contour_scroll_only = incremental
        && stable_geometry
        && !contour_scroll_current
        && !scroll_config_changed
        && font_inputs_match
        && text_inputs_match
        && i18n_matches
        && previous
            .as_ref()
            .is_some_and(|snapshot| snapshot.style_revision == style_revision)
        && !world.has_any_by_id(core::any::TypeId::of::<crate::ui::widgets::StaticGlyphRun>())
        && world
            .resource::<ViewRegistry>()
            .is_none_or(|registry| registry.active_layout_style_hooks(world).is_empty())
        && !ui::dirty::has_visible_dirty::<ui::dirty::Dirty>(world, root);
    let initial_demand = (!previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.root == root))
    .then(|| reserve_initial_layout_storage(world, root));
    let mut scratch_entities = if stable_entities {
        if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
            let snapshot = previous.as_ref().unwrap();
            cache
                .storage_mut()
                .layouts
                .begin_frame_with_owner_filter(|owner| {
                    let entity = Entity {
                        id: owner as u32,
                        generation: (owner >> 32) as u32,
                    };
                    snapshot.position_of(entity).is_some()
                        && world.get::<Widget>(entity).is_some()
                        && world.get::<Style>(entity).is_some()
                });
        }
        None
    } else {
        let mut entities = previous
            .as_mut()
            .map(|snapshot| core::mem::take(&mut snapshot.entities))
            .unwrap_or_default();
        if let Some(demand) = &initial_demand {
            entities.reserve(demand.nodes);
        }
        begin_text_frame_from_tree(world, root, &mut entities);
        Some(entities)
    };
    let mut changes = LayoutTreeChanges {
        scroll_config_changed,
        reuse_inputs,
        solve: if local_solve {
            ui::layout::solve::SolveScope::Unchanged
        } else {
            ui::layout::solve::SolveScope::Full
        },
        ..Default::default()
    };
    let mut safe_area_prepared = false;
    let mut snapshot = crate::core::perf::perf_detail_span!("layout.build_tree", {
        match previous {
            Some(mut snapshot) if snapshot.root == root => {
                let refreshed = if contour_scroll_only {
                    snapshot
                        .safe_area
                        .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
                    safe_area_prepared = true;
                    Ok(true)
                } else if stable_entities {
                    snapshot
                        .safe_area
                        .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
                    safe_area_prepared = true;
                    refresh_stable_layout_tree(
                        world,
                        &mut snapshot.layout_tree,
                        &snapshot.safe_area,
                        &mut changes,
                    )
                    .map(|()| true)
                } else {
                    refresh_structural_layout_tree(
                        world,
                        root,
                        logical_w,
                        logical_h,
                        &mut snapshot,
                        &mut changes,
                    )
                };
                match refreshed {
                    Ok(true) => {}
                    Ok(false) => return Ok(None),
                    Err(failure) => {
                        snapshot.valid = false;
                        if let Some(entities) = scratch_entities.take() {
                            snapshot.entities = entities;
                        }
                        world.put_resource_box(snapshot);
                        return Err(failure);
                    }
                }
                if let Some(entities) = scratch_entities.take() {
                    snapshot.entities = entities;
                }
                snapshot
            }
            _ => {
                let Some(snapshot) = build_initial_layout_snapshot(
                    world,
                    root,
                    logical_w,
                    logical_h,
                    initial_demand.as_ref(),
                    scratch_entities.take().unwrap_or_default(),
                    &mut changes.parked,
                )?
                else {
                    return Ok(None);
                };
                snapshot
            }
        }
    });
    crate::core::perf::perf_detail_span!("layout.initial_compute", {
        if !safe_area_prepared {
            snapshot
                .safe_area
                .prepare(&snapshot.layout_tree, world, logical_w, logical_h);
        }
        let styles = if snapshot.safe_area.is_empty() {
            LayoutStyleReader::new(world)
        } else {
            LayoutStyleReader::with_safe_table(world, &snapshot.safe_area)
        };
        let solved_locally = local_solve
            && !changes.structure
            && !snapshot.safe_area.has_expand()
            && !snapshot.safe_area.has_contour()
            && snapshot.contour_scroll_current(world)
            && changes.solve.apply(&mut snapshot.layout_tree, &styles);
        #[cfg(test)]
        local_layout_tests::record_solve(solved_locally);
        if !solved_locally {
            compute_snapshot_layout(
                &mut snapshot.layout_tree,
                &styles,
                Fixed::ZERO,
                Fixed::ZERO,
                logical_w.into(),
                logical_h.into(),
            );
        }
    });
    if !stable_entities {
        crate::core::perf::perf_detail_span!("layout.collect_entities", {
            rebuild_snapshot_entities(&mut snapshot);
        });
    }
    snapshot.seeded_geometry_revision = None;
    snapshot.seeded_non_style_geometry_revision = None;
    snapshot.paint_only_frame = false;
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
    snapshot
        .prepared_paint
        .prepare_subtrees(&snapshot.layout_tree, changes.structure);
    if !stable_entities || changes.parked {
        crate::core::perf::perf_detail_span!("layout.prune_parked", {
            prune_parked_layout_nodes(
                world,
                root,
                &snapshot.entities,
                &mut snapshot.parked,
                &mut snapshot.reachable,
            );
        });
    }
    let intrinsic_changed = crate::core::perf::perf_detail_span!("layout.text", {
        layout_text_tree(&mut snapshot.layout_tree, world, reuse_inputs)
    });
    let intrinsic_changed = match intrinsic_changed {
        Ok(changed) => changed,
        Err(failure) => {
            snapshot.valid = false;
            world.put_resource_box(snapshot);
            return Err(failure);
        }
    };
    if intrinsic_changed {
        crate::core::perf::perf_detail_span!("layout.final_compute", {
            #[cfg(test)]
            local_layout_tests::record_solve(false);
            let styles = if snapshot.safe_area.is_empty() {
                LayoutStyleReader::new(world)
            } else {
                LayoutStyleReader::with_safe_table(world, &snapshot.safe_area)
            };
            compute_snapshot_layout(
                &mut snapshot.layout_tree,
                &styles,
                Fixed::ZERO,
                Fixed::ZERO,
                logical_w.into(),
                logical_h.into(),
            )
        });
    }
    snapshot.logical_w = logical_w;
    snapshot.logical_h = logical_h;
    snapshot.screen_radius = current_screen_radius(world);
    snapshot.screen_insets = current_screen_insets(world);
    snapshot.safe_area_insets = current_safe_area_insets(world);
    snapshot.i18n_fingerprint = i18n_fingerprint;
    snapshot.style_revision = style_revision;
    snapshot.contour_scroll_hash = snapshot.safe_area.contour_scroll_hash(world);
    snapshot.scroll_config_revision = LayoutSnapshot::scroll_revisions(world);
    snapshot.maintenance_revisions = LayoutSnapshot::maintenance_revisions(world);
    snapshot.font_inputs = font_inputs;
    snapshot.text_inputs = text_inputs;
    snapshot.valid = true;
    Ok(Some(snapshot))
}

pub(super) fn collect_entities_preorder(world: &World, entity: Entity, out: &mut Vec<Entity>) {
    if ui::branch::is_authored_hidden(world, entity) {
        return;
    }
    out.push(entity);
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            collect_entities_preorder(world, child, out);
        }
    }
}

pub(super) fn reset_paint_preparation(world: &World) {
    if let Some(snapshot) = world.resource::<LayoutSnapshot>() {
        if let Some(registry) = world.resource::<ViewRegistry>() {
            snapshot.prepared_paint.clear_for_frame(world, registry);
        } else {
            snapshot.prepared_paint.clear();
        }
    }
}

const MAX_LAYOUT_BINDING_UPDATES: usize = 32;

fn layout_update_budget(world: &World) -> usize {
    if ViewRegistry::has_layout_updates(world) {
        return MAX_LAYOUT_BINDING_UPDATES;
    }
    let binding_count = world
        .storage::<ui::layout_binding::LayoutBinding>()
        .map_or(0, |storage| storage.len())
        + crate::input::event::runtime::size_observer_count(world)
        + ui::view::ViewRegistry::prepared_layout_count(world);
    binding_count
        .saturating_add(1)
        .min(MAX_LAYOUT_BINDING_UPDATES)
}

pub(super) fn reconcile_layout_snapshot(
    world: &mut World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    reuse_visual_layout: bool,
) -> Result<Option<Box<LayoutSnapshot>>, TextLayoutFailure> {
    let mut update_budget = layout_update_budget(world);
    let mut prepared_revision: Option<(u64, u64, [u64; 10])> = None;

    for pass in 0..=MAX_LAYOUT_BINDING_UPDATES {
        let layout_unchanged = if pass == 0 {
            reuse_visual_layout && !crate::input::event::hit_test::geometry_changes(world).0
        } else {
            !world.has_pending_component_changes()
                && prepared_revision
                    == Some((
                        world.component_revision::<crate::ui::dirty::Dirty>(),
                        world.revision_group(crate::ecs::world::RevisionGroup::Geometry),
                        LayoutSnapshot::maintenance_revisions(world),
                    ))
        };
        let reuse = if layout_unchanged && !ui::branch::is_authored_hidden(world, root) {
            let font_inputs = FontInputs::capture(world);
            let text_inputs = TextInputRevisions::capture(world);
            world.resource::<LayoutSnapshot>().is_some_and(|snapshot| {
                snapshot.matches(root, logical_w, logical_h)
                    && snapshot.screen_radius_current(world)
                    && snapshot.screen_insets_current(world)
                    && snapshot.safe_area_current(world)
                    && snapshot.contour_scroll_current(world)
                    && snapshot.maintenance_current(world)
                    && !snapshot.bindings_pending
                    && snapshot.scroll_config_current(world)
                    && snapshot.font_inputs.matches(&font_inputs)
                    && snapshot.text_inputs == text_inputs
            })
        } else {
            false
        };
        let snapshot = if reuse {
            world.take_resource_box::<LayoutSnapshot>()
        } else {
            compute_layout_snapshot(
                world,
                root,
                logical_w,
                logical_h,
                reuse_visual_layout && pass == 0,
            )?
        };
        let Some(mut snapshot) = snapshot else {
            return Ok(None);
        };

        write_computed_rects(&snapshot.layout_tree, world);
        snapshot.prepare_geometry_plan(world);
        let participated = match snapshot.layout_participants.reconcile(
            world,
            &mut ui::prepared_layout::PreparedLayout {
                tree: &mut snapshot.layout_tree,
                entities: &snapshot.entities,
                paths: &snapshot.paths,
                viewport: Rect::new(0, 0, logical_w, logical_h),
            },
        ) {
            Ok(change) => change,
            Err(failure) => {
                world.put_resource_box(snapshot);
                return Err(failure);
            }
        };
        if participated.changed() {
            write_computed_rects(&snapshot.layout_tree, world);
        }
        resolve_concentric_radii(
            &snapshot.layout_tree,
            &mut snapshot.concentric_frames,
            logical_w,
            logical_h,
            world,
        );
        // A size callback can mount a subtree with its own layout bindings.
        // Recount only at the old limit. The cap applies to the whole frame.
        if pass == update_budget && pass < MAX_LAYOUT_BINDING_UPDATES {
            update_budget = layout_update_budget(world);
        }
        let invoke = pass < update_budget;
        let pre_callback_revision = if invoke
            && participated != ui::property::PropertyChange::Layout
            && world.resource::<ViewRegistry>().is_some()
        {
            if !world.geometry_watches_registered() {
                world.watch_component_revision::<crate::ui::dirty::Dirty>();
            }
            Some((
                world.component_revision::<crate::ui::dirty::Dirty>(),
                world.revision_group(crate::ecs::world::RevisionGroup::Geometry),
                LayoutSnapshot::maintenance_revisions(world),
            ))
        } else {
            None
        };
        let sizes =
            match crate::input::event::runtime::capture_sizes(world, &snapshot.entities, invoke) {
                Ok(sizes) => sizes,
                Err(error) => {
                    crate::warn!(target: "mirui::layout", "size observation skipped: {:?}", error);
                    None
                }
            };
        world.put_resource_box(snapshot);
        let bindings_changed = ui::layout_binding::apply_layout_bindings(world, invoke);
        let views_changed = if invoke {
            ui::view::ViewRegistry::update_layout(world)
        } else {
            false
        };
        let mut changed = participated.changed() | bindings_changed | views_changed;
        if let Some(sizes) = sizes {
            changed |= sizes.changed;
            if invoke {
                sizes.dispatch(world, ui::lifecycle::prepare);
            }
        }
        if !changed || !invoke {
            if changed {
                crate::warn!(target: "mirui::layout", "layout bindings did not settle after {} updates", update_budget);
            }
            let mut snapshot = world.take_resource_box::<LayoutSnapshot>();
            if let Some(snapshot) = &mut snapshot {
                snapshot.bindings_pending = changed;
            }
            return Ok(snapshot);
        }
        prepared_revision = if !bindings_changed && !views_changed {
            pre_callback_revision
        } else {
            None
        };
        ui::flush_bindings(world);
        ui::view::ViewRegistry::invalidate_queries(world);
    }
    Ok(None)
}

pub(super) fn record_text_layout_failure(
    world: &mut World,
    root: Entity,
    failure: TextLayoutFailure,
) {
    if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
        outputs.reset_all();
    }
    if let Some(snapshot) = world.resource_mut::<LayoutSnapshot>() {
        snapshot.valid = false;
        snapshot.invalidate_geometry_plan();
    }
    crate::input::event::hit_test::invalidate_hit_test_geometry(world);
    world.mark_subtree_dirty(root);
    world.insert_resource(failure);
}

/// Compute layout, reporting text capacity and shaping failures before drawing.
/// The last failure is also available as a [`TextLayoutFailure`] world resource.
pub fn try_update_layout(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
) -> Result<(), TextLayoutFailure> {
    update_layout(world, root, transform, false)
}

fn update_layout(
    world: &mut World,
    root: Entity,
    transform: &Viewport,
    reuse_visual_layout: bool,
) -> Result<(), TextLayoutFailure> {
    ui::view::ViewRegistry::invalidate_queries(world);
    let (logical_w, logical_h) = transform.logical_size();

    if let Some(cache) = world.resource::<Outputs<TextGeometry>>() {
        cache.storage_mut().paths.begin_layout();
    }

    let snapshot =
        match reconcile_layout_snapshot(world, root, logical_w, logical_h, reuse_visual_layout) {
            Ok(snapshot) => snapshot,
            Err(failure) => {
                record_text_layout_failure(world, root, failure);
                return Err(failure);
            }
        };
    let Some(mut snapshot) = snapshot else {
        if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
            outputs.reset_all();
        }
        crate::input::event::scroll::bounds::publish(world, &[]);
        world.remove_resource::<TextLayoutFailure>();
        ui::view::ViewRegistry::invalidate_queries(world);
        return Ok(());
    };
    if let Err(failure) = prepare_text_geometry(world, &snapshot.entities) {
        world.put_resource_box(snapshot);
        record_text_layout_failure(world, root, failure);
        return Err(failure);
    }
    ui::view::ViewRegistry::invalidate_queries(world);
    if let Err(failure) = publish_text_geometry(world, &snapshot.entities) {
        world.put_resource_box(snapshot);
        record_text_layout_failure(world, root, failure);
        return Err(failure);
    }
    // Use the final scroll offsets for both input and published geometry.
    snapshot.publish_scroll_bounds(world);
    crate::input::event::hit_test::update_hit_test_geometry(
        world,
        root,
        logical_w,
        logical_h,
        &snapshot.layout_tree,
        &snapshot.entities,
        &|index| snapshot.prepared_paint.subtree_end(index),
    );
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
    world.put_resource_box(snapshot);
    world.remove_resource::<TextLayoutFailure>();
    Ok(())
}

pub(crate) fn prepare_input_geometry(
    world: &mut World,
    root: Entity,
    viewport: &Viewport,
) -> Result<(), TextLayoutFailure> {
    use crate::input::event::hit_test;
    hit_test::prepare_geometry_tracking(world);
    if ui::branch::is_authored_hidden(world, root) {
        if let Some(outputs) = world.resource::<Outputs<ui::LayoutGeometry>>() {
            outputs.reset_all();
        }
        hit_test::invalidate_hit_test_geometry(world);
        return Ok(());
    }
    ui::view::ViewRegistry::invalidate_queries(world);
    let (width, height) = viewport.logical_size();
    let (_, visual_changed) = hit_test::geometry_changes(world);
    if visual_changed && ui::view::ViewRegistry::update_layout(world) {
        ui::flush_bindings(world);
        ui::view::ViewRegistry::invalidate_queries(world);
    }
    let (layout_changed, visual_changed) = hit_test::geometry_changes(world);
    let layout_current = world.resource::<LayoutSnapshot>().is_some_and(|snapshot| {
        snapshot.matches(root, width, height)
            && snapshot.screen_radius_current(world)
            && snapshot.screen_insets_current(world)
            && snapshot.safe_area_current(world)
            && snapshot.contour_scroll_current(world)
            && snapshot.maintenance_current(world)
            && !snapshot.bindings_pending
            && snapshot.scroll_config_current(world)
    });
    if layout_changed
        || !layout_current
        || (visual_changed && ui::view::ViewRegistry::prepared_layout_count(world) != 0)
    {
        return update_layout(world, root, viewport, true);
    }
    if visual_changed || !hit_test::geometry_matches(world, root, width, height) {
        world.with_resource_box::<LayoutSnapshot, _>(|snapshot, world| {
            hit_test::update_hit_test_geometry(
                world,
                root,
                width,
                height,
                &snapshot.layout_tree,
                &snapshot.entities,
                &|index| snapshot.prepared_paint.subtree_end(index),
            );
            snapshot.prepare_geometry_plan(world);
            ui::layout_geometry::publish_with_safe_area(
                world,
                &snapshot.layout_tree,
                &snapshot.entities,
                &snapshot.paths,
                Rect::new(0, 0, width, height),
                Some(&snapshot.safe_area),
            );
        });
        ui::view::ViewRegistry::propagate_output_publications(world);
    }
    Ok(())
}

fn write_computed_rects(tree: &SnapshotTree, world: &mut World) {
    for node in &tree.nodes {
        let entity = node.entity;
        if world
            .get::<ui::ComputedRect>(entity)
            .is_none_or(|rect| rect.0 != node.rect)
        {
            world.insert(entity, ui::ComputedRect(node.rect));
            world.invalidate_visual(entity);
        }
    }
}

#[inline]
fn current_screen_radius(world: &World) -> Fixed {
    world
        .resource::<crate::surface::ScreenRadiusSignal>()
        .map_or(
            Fixed::ZERO,
            crate::surface::ScreenRadiusSignal::get_untracked,
        )
}

#[inline]
fn current_screen_insets(world: &World) -> crate::surface::SafeAreaInsets {
    world
        .resource::<crate::surface::ScreenInsetsSignal>()
        .map_or(
            crate::surface::SafeAreaInsets::ZERO,
            crate::surface::ScreenInsetsSignal::get_untracked,
        )
        .clamp_non_negative()
}

#[inline]
fn current_safe_area_insets(world: &World) -> crate::surface::SafeAreaInsets {
    world.resource::<crate::surface::SafeAreaSignal>().map_or(
        crate::surface::SafeAreaInsets::ZERO,
        crate::surface::SafeAreaSignal::get_untracked,
    )
}

#[inline]
fn current_i18n_fingerprint(
    world: &World,
) -> Option<(crate::core::i18n::Locale, u64, usize, usize)> {
    world
        .resource::<crate::core::i18n::I18n>()
        .map(crate::core::i18n::I18n::layout_fingerprint)
}

/// Resolve [`ConcentricRadius`][ui::ConcentricRadius] down the laid-out BFS tree starting
/// from the visible glass aperture `(viewport inset by screen_insets, surface.screen_radius())`,
/// writing [`ComputedBorderRadius`][ui::ComputedBorderRadius] only for entities that request
/// concentric geometry. Zero per-frame heap allocations.
pub(super) fn resolve_concentric_radii(
    tree: &SnapshotTree,
    frames: &mut Vec<(Rect, Fixed, crate::types::Point)>,
    logical_w: u16,
    logical_h: u16,
    world: &mut World,
) {
    let has_concentric = world
        .storage::<ui::ConcentricRadius>()
        .is_some_and(|s| !s.is_empty());
    let has_computed = world
        .storage::<ui::ComputedBorderRadius>()
        .is_some_and(|s| !s.is_empty());
    if !has_concentric && !has_computed {
        return;
    }
    let len = tree.nodes.len();
    if len == 0 {
        return;
    }
    let bezel = current_screen_insets(world);
    let viewport = Rect {
        x: bezel.left,
        y: bezel.top,
        w: (Fixed::from_int(i32::from(logical_w)) - bezel.left - bezel.right).max(Fixed::ZERO),
        h: (Fixed::from_int(i32::from(logical_h)) - bezel.top - bezel.bottom).max(Fixed::ZERO),
    };
    let screen_radius = current_screen_radius(world);
    frames.clear();
    frames.resize(len, (viewport, screen_radius, crate::types::Point::ZERO));

    for idx in 0..len {
        let (outer_rect, outer_radius, scroll_off) = frames[idx];
        let node = &tree.nodes[idx];
        let entity = node.entity;
        let rect = Rect {
            x: node.rect.x - scroll_off.x,
            y: node.rect.y - scroll_off.y,
            ..node.rect
        };
        let effective_radius =
            if let Some(concentric) = world.get::<ui::ConcentricRadius>(entity).copied() {
                let d_l = (rect.x - outer_rect.x).max(Fixed::ZERO);
                let d_t = (rect.y - outer_rect.y).max(Fixed::ZERO);
                let d_r = ((outer_rect.x + outer_rect.w) - (rect.x + rect.w)).max(Fixed::ZERO);
                let d_b = ((outer_rect.y + outer_rect.h) - (rect.y + rect.h)).max(Fixed::ZERO);
                let d_corner = d_l
                    .max(d_t)
                    .min(d_r.max(d_t))
                    .min(d_l.max(d_b))
                    .min(d_r.max(d_b));
                let raw = (outer_radius - d_corner).max(Fixed::ZERO);
                let min_r = concentric.min_radius.max(Fixed::ZERO);
                let mut resolved = raw.max(min_r);
                if concentric.max_radius > Fixed::ZERO {
                    resolved = resolved.min(concentric.max_radius);
                }
                let half_min_dim = rect.w.min(rect.h) / Fixed::from_int(2);
                if half_min_dim >= Fixed::ZERO {
                    resolved = resolved.min(half_min_dim);
                }
                if world
                    .get::<ui::ComputedBorderRadius>(entity)
                    .is_none_or(|prev| prev.0 != resolved)
                {
                    world.insert(entity, ui::ComputedBorderRadius(resolved));
                    world.invalidate_visual(entity);
                }
                resolved
            } else {
                if world.get::<ui::ComputedBorderRadius>(entity).is_some() {
                    world.remove::<ui::ComputedBorderRadius>(entity);
                    world.invalidate_visual(entity);
                }
                world
                    .get::<Style>(entity)
                    .map_or(Fixed::ZERO, |style| style.border_radius.max(Fixed::ZERO))
            };

        let child_scroll = world
            .get::<ScrollOffset>(entity)
            .copied()
            .map_or(scroll_off, |o| crate::types::Point {
                x: scroll_off.x + o.x,
                y: scroll_off.y + o.y,
            });
        let child_frame = if effective_radius > Fixed::ZERO {
            (rect, effective_radius, child_scroll)
        } else {
            (outer_rect, outer_radius, child_scroll)
        };
        for child_idx in node.child_indices() {
            if let Some(slot) = frames.get_mut(child_idx as usize) {
                *slot = child_frame;
            }
        }
    }
}

pub(crate) fn write_computed_rects_subtree(tree: &SnapshotTree, node_idx: u32, world: &mut World) {
    let Some(node) = tree.get(node_idx) else {
        return;
    };
    let entity = node.entity;
    let rect = node.rect;
    if world
        .get::<ui::ComputedRect>(entity)
        .is_none_or(|existing| existing.0 != rect)
    {
        world.insert(entity, ui::ComputedRect(rect));
        world.invalidate_visual(entity);
    }
    for child_idx in node.child_indices() {
        write_computed_rects_subtree(tree, child_idx, world);
    }
}

#[derive(Default)]
struct FontInputs {
    revision: Option<alloc::rc::Rc<core::cell::Cell<u64>>>,
    observed: u64,
    providers: u64,
    pixel_aspect: Fixed,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct TextInputRevisions {
    content: u64,
    style_metrics: u64,
}

impl TextInputRevisions {
    fn capture(world: &mut World) -> Option<Self> {
        use crate::ecs::world::ComponentChangeKind;
        use crate::ui::widgets::Text;

        let style_metrics = match world.filtered_component_revision::<Style>() {
            Some(revision) => revision,
            None => {
                if !world_has_font_metric_leaf(world) {
                    return None;
                }
                world.watch_component_revision::<Text>();
                world.watch_filtered_component_revision::<Style>(|kind| match kind {
                    ComponentChangeKind::Component => true,
                    ComponentChangeKind::InheritedStyle(fields) => {
                        ui::style::metrics_changed(fields)
                    }
                    _ => false,
                });
                world.filtered_component_revision::<Style>()?
            }
        };
        Some(Self {
            content: world.tracked_component_revision::<Text>()?,
            style_metrics,
        })
    }
}

impl FontInputs {
    fn capture(world: &World) -> Self {
        use core::hash::{Hash, Hasher};
        let fonts = world.resource::<crate::render::font::FontManager>();
        let revision = fonts.map(|fonts| fonts.revision_cell());
        let observed = revision.as_ref().map_or(0, |revision| revision.get());
        // Providers may advance independently of their manager. Inspect the
        // resident faces once per preparation, without resolving tokens or
        // changing cache recency. Order-independent accumulation survives LRU
        // reordering; manager revisions cover token-to-value replacement.
        let mut providers = 0_u64;
        if let Some(fonts) = fonts {
            fonts.visit_resident(|font| {
                let mut hash = rustc_hash::FxHasher::default();
                (
                    font.face_id().value(),
                    font.revision(),
                    font.size,
                    font.storage_identity(),
                )
                    .hash(&mut hash);
                providers = providers.wrapping_add(hash.finish());
            });
        }
        Self {
            revision,
            observed,
            providers,
            pixel_aspect: display_pixel_aspect(world),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        self.observed == other.observed
            && self.providers == other.providers
            && self.pixel_aspect == other.pixel_aspect
            && match (&self.revision, &other.revision) {
                (None, None) => true,
                (Some(a), Some(b)) => alloc::rc::Rc::ptr_eq(a, b),
                _ => false,
            }
    }
}

pub(crate) struct LayoutSnapshot {
    pub(super) root: Entity,
    pub(super) logical_w: u16,
    pub(super) logical_h: u16,
    pub(super) screen_radius: Fixed,
    pub(super) screen_insets: crate::surface::SafeAreaInsets,
    pub(super) safe_area_insets: crate::surface::SafeAreaInsets,
    pub(super) i18n_fingerprint: Option<(crate::core::i18n::Locale, u64, usize, usize)>,
    pub(super) style_revision: u64,
    pub(super) contour_scroll_hash: u64,
    pub(super) valid: bool,
    pub(super) bindings_pending: bool,
    scroll_config_revision: [u64; 2],
    pub(super) maintenance_revisions: [u64; 10],
    font_inputs: FontInputs,
    text_inputs: Option<TextInputRevisions>,
    pub(crate) layout_tree: SnapshotTree,
    pub(crate) safe_area: ui::layout::SafeAreaTable,
    pub(super) concentric_frames: Vec<(Rect, Fixed, crate::types::Point)>,
    pub(super) staging_nodes: Vec<SnapshotNode>,
    pub(super) parked: ParkedArena,
    pub(super) reachable: Vec<Entity>,
    pub(crate) entities: Vec<Entity>,
    entity_to_pos: Vec<u32>,
    pub(super) node_rects: Vec<Rect>,
    pub(super) visual_dirty_updates: Vec<(Entity, crate::ui::dirty::PaintCoverage)>,
    pub(super) seeded_geometry_revision: Option<u64>,
    pub(super) seeded_non_style_geometry_revision: Option<u64>,
    pub(super) seeded_output_scale: Fixed,
    pub(super) seeded_paint_revision: u64,
    pub(super) prepared_state_revision: u64,
    pub(super) seeded_has_transforms_or_clips: bool,
    pub(super) paint_only_frame: bool,
    pub(super) paint_only_dirty_revision: u64,
    pub(crate) paths: ui::layout::paths::LayoutPaths,
    pub(crate) layout_participants: ui::prepared_layout::LayoutParticipants,
    pub(super) painted_damage: Vec<Entity>,
    pub(super) prepared_paint: PreparedPaint,
    local_leaf_candidates: Vec<LocalLeafCandidate>,
    local_leaf_outcomes: Vec<super::text_layout::InPlaceTextOutcome>,
}

impl LayoutSnapshot {
    pub(crate) fn trim_memory(&mut self) {
        self.staging_nodes = Vec::new();
        self.reachable = Vec::new();
        self.visual_dirty_updates = Vec::new();
        self.local_leaf_candidates = Vec::new();
        self.local_leaf_outcomes = Vec::new();
        self.paint_only_frame = false;
        self.safe_area.release();
        self.concentric_frames = Vec::new();
        self.paths.release();
        self.layout_participants.release();
    }

    fn invalidate_geometry_plan(&mut self) {
        self.paths.invalidate();
        self.layout_participants.invalidate();
    }

    #[inline(never)]
    pub(crate) fn prepare_geometry_plan(&mut self, world: &mut World) {
        self.layout_participants.prepare(world, &self.entities);
        let outputs = world.resource::<Outputs<ui::LayoutGeometry>>();
        if !outputs.is_some_and(Outputs::has_requests) && !self.layout_participants.has_geometry() {
            self.paths.release();
            return;
        }
        let relation_revision = world
            .resource::<ui::outputs::relations::OutputRelations>()
            .map_or(
                0,
                ui::outputs::relations::OutputRelations::structure_revision,
            );
        self.paths.prepare(
            &self.layout_tree,
            self.entities.len(),
            [relation_revision, self.layout_participants.revision(), 0],
            |entity| {
                outputs.is_some_and(|outputs| outputs.is_requested(entity))
                    || self.layout_participants.needs_geometry(entity)
            },
        );
    }

    fn watch_maintenance(world: &mut World) {
        world.watch_component_revision::<Children>();
        world.watch_component_revision::<Parent>();
        world.watch_component_revision::<ui::Hidden>();
        world.watch_component_revision::<ui::branch::CachedBranchVisibility>();
        world.watch_component_revision::<Widget>();
        world.watch_component_revision::<Style>();
        world.watch_component_revision::<ui::SafeAreaPadding>();
        world.watch_component_revision::<ui::IgnoreSafeArea>();
        world.watch_component_revision::<ui::ConcentricRadius>();
        world.watch_component_revision::<ui::FollowContour>();
    }

    fn maintenance_revisions(world: &World) -> [u64; 10] {
        [
            world.component_revision::<Children>(),
            world.component_revision::<Parent>(),
            world.component_revision::<ui::Hidden>(),
            world.component_revision::<ui::branch::CachedBranchVisibility>(),
            world.component_membership_revision::<Widget>(),
            world.component_membership_revision::<Style>(),
            world.component_revision::<ui::SafeAreaPadding>(),
            world.component_revision::<ui::IgnoreSafeArea>(),
            world.component_revision::<ui::ConcentricRadius>(),
            world.component_revision::<ui::FollowContour>(),
        ]
    }

    pub(super) fn maintenance_current(&self, world: &World) -> bool {
        self.valid && self.maintenance_revisions == Self::maintenance_revisions(world)
    }

    fn scroll_revisions(world: &World) -> [u64; 2] {
        // Changing the position is visual only. Adding or removing a viewport
        // also changes the layout of horizontal content and nested ranges.
        [
            world.component_revision::<ScrollConfig>(),
            world.component_membership_revision::<ScrollOffset>(),
        ]
    }

    pub(super) fn scroll_config_current(&self, world: &World) -> bool {
        self.scroll_config_revision == Self::scroll_revisions(world)
    }

    pub(super) fn publish_scroll_bounds(&mut self, world: &mut World) {
        crate::input::event::scroll::bounds::publish(world, &self.entities);
        self.scroll_config_revision = Self::scroll_revisions(world);
    }

    pub(super) fn matches(&self, root: Entity, logical_w: u16, logical_h: u16) -> bool {
        self.valid
            && self.root == root
            && self.logical_w == logical_w
            && self.logical_h == logical_h
    }

    pub(super) fn screen_radius_current(&self, world: &World) -> bool {
        self.screen_radius == current_screen_radius(world)
    }

    pub(super) fn screen_insets_current(&self, world: &World) -> bool {
        self.screen_insets == current_screen_insets(world)
    }

    pub(super) fn safe_area_current(&self, world: &World) -> bool {
        self.safe_area_insets == current_safe_area_insets(world)
    }

    pub(super) fn contour_scroll_current(&self, world: &World) -> bool {
        self.contour_scroll_hash == self.safe_area.contour_scroll_hash(world)
    }

    pub(super) fn rebuild_entity_index(&mut self) {
        let max_id = self
            .entities
            .iter()
            .map(|e| e.id as usize)
            .max()
            .map_or(0, |m| m + 1);
        self.entity_to_pos.clear();
        self.entity_to_pos.resize(max_id, u32::MAX);
        for (pos, entity) in self.entities.iter().enumerate() {
            self.entity_to_pos[entity.id as usize] = pos as u32;
        }
    }

    #[inline]
    pub(super) fn position_of(&self, entity: Entity) -> Option<usize> {
        let pos = *self.entity_to_pos.get(entity.id as usize)? as usize;
        (self.entities.get(pos) == Some(&entity)).then_some(pos)
    }

    pub(crate) fn invalidate(&mut self) {
        self.valid = false;
        self.seeded_geometry_revision = None;
        self.paint_only_frame = false;
        self.invalidate_geometry_plan();
    }
}
