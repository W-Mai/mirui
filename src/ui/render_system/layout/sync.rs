use super::super::text_layout::{
    TextInputReuse, TextLayoutFailure, apply_input_intrinsic, apply_static_glyph_intrinsic,
    apply_text_intrinsic, reuse_text_inputs, reuse_text_intrinsic, visible_text_owner,
};
use super::super::{output_plan, prepared_paint::PreparedPaint};
use super::{LayoutInputStamp, LayoutSnapshot, MAX_LOCAL_LEAF_DIRTY};
use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::text::TextGeometry;
use crate::types::Fixed;
use crate::ui::layout::{
    LayoutFlags, LayoutStyle, LayoutStyleReader, ParkedArena, ParkedRoot, SnapshotNode,
    SnapshotTree,
};
use crate::ui::view::ViewRegistry;
use crate::ui::{self, Children, Outputs, Style, Widget};
use alloc::{boxed::Box, vec::Vec};

#[cfg(test)]
use super::super::local_layout_tests;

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

pub(super) fn world_has_transforms(world: &World) -> bool {
    world.has_any_by_id(core::any::TypeId::of::<
        crate::ui::widgets::transform::WidgetTransform,
    >()) || world.has_any_by_id(core::any::TypeId::of::<
        crate::ui::widgets::transform_3d::WidgetTransform3D,
    >())
}

pub(super) fn world_has_font_metric_leaf(world: &World) -> bool {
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
    let mut node = SnapshotNode::new_with_extras(
        entity,
        &effective,
        styles.insets(entity),
        styles.aspect_ratio(entity),
    );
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
pub(in crate::ui::render_system) fn build_snapshot_tree(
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
pub(super) struct LayoutStorageDemand {
    pub(super) nodes: usize,
    pub(super) parked_roots: usize,
    pub(super) max_entity_id: u32,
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
    parked.nodes.push(SnapshotNode::new_with_extras(
        root_entity,
        &effective,
        styles.insets(root_entity),
        styles.aspect_ratio(root_entity),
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
                parked.nodes.push(SnapshotNode::new_with_extras(
                    sub,
                    &sub_eff,
                    styles.insets(sub),
                    styles.aspect_ratio(sub),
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
pub(super) fn prune_parked_layout_nodes(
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
pub(in crate::ui::render_system) struct LayoutTreeChanges {
    pub(in crate::ui::render_system) parked: bool,
    pub(super) structure: bool,
    pub(super) scroll_config_changed: bool,
    pub(super) reuse_inputs: TextInputReuse,
    pub(super) solve: ui::layout::solve::SolveScope,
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
pub(in crate::ui::render_system) fn refresh_layout_tree(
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
            SnapshotNode::new_with_extras(
                entity,
                &effective,
                styles.insets(entity),
                styles.aspect_ratio(entity),
            )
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

pub(super) fn refresh_layout_values(
    world: &World,
    styles: &LayoutStyleReader<'_>,
    entity: Entity,
    node: &mut SnapshotNode,
    style: &Style,
    changes: &mut LayoutTreeChanges,
) -> Result<(), TextLayoutFailure> {
    let next_style = styles.style_from(entity, &style.layout);
    let next_hash = styles.style_hash(entity, &next_style);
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
pub(in crate::ui::render_system) fn refresh_stable_layout_tree(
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

#[cold]
#[inline(never)]
pub(super) fn clear_hidden_root_layout(world: &mut World) {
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
pub(super) fn reserve_initial_layout_storage(
    world: &mut World,
    root: Entity,
) -> LayoutStorageDemand {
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
pub(super) fn begin_text_frame_from_tree(world: &World, root: Entity, entities: &mut Vec<Entity>) {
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
pub(super) fn refresh_structural_layout_tree(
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
pub(super) fn build_initial_layout_snapshot(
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
        valid: false,
        bindings_pending: false,
        inputs: LayoutInputStamp::initial(world, logical_w, logical_h),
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
pub(super) fn rebuild_snapshot_entities(snapshot: &mut LayoutSnapshot) {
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

pub(in crate::ui::render_system) fn collect_entities_preorder(
    world: &World,
    entity: Entity,
    out: &mut Vec<Entity>,
) {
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
