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
use crate::ui::layout::{LayoutFlags, LayoutNode, LayoutStyle, compute_layout};
use crate::ui::view::ViewRegistry;
use crate::ui::{self, Children, Outputs, Parent, Style, Widget};
use alloc::{boxed::Box, vec::Vec};

#[cfg(test)]
use super::local_layout_tests;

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

fn apply_leaf_intrinsics(world: &World, entity: Entity, style: &Style, node: &mut LayoutNode) {
    apply_static_glyph_intrinsic(world, entity, style, node);
    apply_input_intrinsic(world, entity, style, node);
    if node.intrinsic_width().is_none()
        && node.intrinsic_height().is_none()
        && let Some(icon) = world.get::<ui::widgets::Icon>(entity)
    {
        ui::widgets::icon::apply_intrinsic(icon, node);
    }
}

fn layout_node(
    world: &World,
    entity: Entity,
    active: bool,
) -> Result<Option<LayoutNode>, TextLayoutFailure> {
    let Some(_) = world.get::<Widget>(entity) else {
        return Ok(None);
    };
    let Some(style) = world.get::<Style>(entity) else {
        return Ok(None);
    };
    let mut node = LayoutNode::new(layout_style(world, entity, style.layout));
    node.entity = Some(entity);
    if world.has::<crate::ui::widgets::Text>(entity) && node_clamp_auto_width(world, entity) {
        node.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    }
    if node_scrolls_x(world, entity) {
        node.flags.set(LayoutFlags::SCROLLS_X, true);
    }
    if active {
        apply_text_intrinsic(world, entity, &mut node)?;
        apply_leaf_intrinsics(world, entity, style, &mut node);
    }
    Ok(Some(node))
}

/// Recursively build a LayoutNode tree from ECS entities.
pub(super) fn build_layout_tree(
    world: &World,
    entity: Entity,
) -> Result<Option<LayoutNode>, TextLayoutFailure> {
    if ui::branch::is_authored_hidden(world, entity) {
        return Ok(None);
    }
    let Some(mut node) = layout_node(world, entity, true)? else {
        return Ok(None);
    };

    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            if let Some(child_node) = build_layout_tree(world, child)? {
                node.add_child(child_node);
            }
        }
    }
    Ok(Some(node))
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

fn build_retained_layout_tree(
    world: &World,
    entity: Entity,
    active: bool,
    parked: &mut Vec<LayoutNode>,
    parked_changed: &mut bool,
) -> Result<Option<LayoutNode>, TextLayoutFailure> {
    let Some(mut node) = layout_node(world, entity, active)? else {
        return Ok(None);
    };
    if let Some(children) = world.get::<Children>(entity) {
        node.children.reserve_exact(children.0.len());
        for &child in &children.0 {
            let child_active = active && !ui::branch::is_authored_hidden(world, child);
            if let Some(child_node) =
                build_retained_layout_tree(world, child, child_active, parked, parked_changed)?
            {
                if child_active {
                    node.children.push(child_node);
                } else if active {
                    parked.push(child_node);
                    *parked_changed = true;
                } else {
                    node.children.push(child_node);
                }
            }
        }
    }
    Ok(Some(node))
}

fn take_parked_layout_node(
    parked: &mut Vec<LayoutNode>,
    entity: Entity,
    parked_changed: &mut bool,
) -> Option<LayoutNode> {
    parked
        .iter()
        .position(|node| node.entity == Some(entity))
        .map(|index| {
            *parked_changed = true;
            parked.swap_remove(index)
        })
}

fn park_layout_node(
    world: &mut World,
    parked: &mut Vec<LayoutNode>,
    node: LayoutNode,
    parked_changed: &mut bool,
) {
    if let Some(entity) = node.entity {
        world.invalidate_subtree_paint(entity);
    }
    if let Some(index) = parked.iter().position(|other| other.entity == node.entity) {
        parked[index] = node;
    } else {
        parked.push(node);
    }
    *parked_changed = true;
}

fn layout_entity_reachable(world: &World, root: Entity, target: Entity) -> bool {
    if !world.has::<Widget>(root) || !world.has::<Style>(root) {
        return false;
    }
    if root == target {
        return true;
    }
    world.get::<Children>(root).is_some_and(|children| {
        children
            .0
            .iter()
            .any(|&child| layout_entity_reachable(world, child, target))
    })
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

fn prune_parked_children(world: &World, node: &mut LayoutNode) {
    let Some(parent) = node.entity else {
        return;
    };
    node.children.retain(|child| {
        child.entity.is_some_and(|entity| {
            world.is_alive(entity)
                && world.has::<Widget>(entity)
                && world.has::<Style>(entity)
                && world
                    .get::<Children>(parent)
                    .is_some_and(|children| children.0.contains(&entity))
        })
    });
    for child in &mut node.children {
        prune_parked_children(world, child);
    }
}

#[cold]
#[inline(never)]
fn prune_parked_layout_nodes(
    world: &World,
    root: Entity,
    active_entities: &[Entity],
    parked: &mut Vec<LayoutNode>,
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
    parked.retain(|node| {
        node.entity.is_some_and(|entity| {
            world.is_alive(entity)
                && if indexed {
                    reachable
                        .binary_search_by_key(&(entity.id, entity.generation), |e| {
                            (e.id, e.generation)
                        })
                        .is_ok()
                } else {
                    layout_entity_reachable(world, root, entity)
                }
                && !active_entities.contains(&entity)
        })
    });
    for node in parked.iter_mut() {
        prune_parked_children(world, node);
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

pub(super) fn refresh_layout_tree(
    world: &mut World,
    entity: Entity,
    node: &mut LayoutNode,
    parked: &mut Vec<LayoutNode>,
    changes: &mut LayoutTreeChanges,
) -> Result<bool, TextLayoutFailure> {
    if node.entity != Some(entity)
        || world.get::<Widget>(entity).is_none()
        || ui::branch::is_authored_hidden(world, entity)
    {
        return Ok(false);
    }
    let Some(style) = world.get::<Style>(entity) else {
        return Ok(false);
    };
    refresh_layout_values(world, entity, node, style, changes)?;

    refresh_layout_children(world, entity, node, parked, changes)?;
    Ok(true)
}

fn refresh_layout_values(
    world: &World,
    entity: Entity,
    node: &mut LayoutNode,
    style: &Style,
    changes: &mut LayoutTreeChanges,
) -> Result<(), TextLayoutFailure> {
    let next_style = layout_style(world, entity, style.layout);
    let has_text = world.has::<crate::ui::widgets::Text>(entity);
    if changes.reuse_inputs.enabled()
        && !changes.scroll_config_changed
        && node.style == next_style
        && !has_text
        && !node.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
        && !world.has::<ui::dirty::Dirty>(entity)
        && !world.has::<crate::ui::widgets::StaticGlyphRun>(entity)
    {
        return Ok(());
    }
    #[cfg(test)]
    local_layout_tests::record_input_visit(false);
    let observe_solve = !changes.structure && changes.solve != ui::layout::solve::SolveScope::Full;
    let was_absolute = node.style.position == ui::layout::Position::Absolute;
    let next_clamp_auto_width = has_text && node_clamp_auto_width(world, entity);
    let next_scrolls_x = if changes.scroll_config_changed {
        node_scrolls_x(world, entity)
    } else {
        node.flags.contains(LayoutFlags::SCROLLS_X)
    };
    let flags_changed = node.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH) != next_clamp_auto_width
        || node.flags.contains(LayoutFlags::SCROLLS_X) != next_scrolls_x;
    let style_unchanged = node.style == next_style && !flags_changed;
    let style_changed = observe_solve && !style_unchanged;
    let old_intrinsic = (node.intrinsic_width(), node.intrinsic_height());
    node.style = next_style;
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
    apply_leaf_intrinsics(world, entity, style, node);
    if observe_solve
        && (style_changed || old_intrinsic != (node.intrinsic_width(), node.intrinsic_height()))
    {
        changes.solve.observe(node, was_absolute);
    }
    Ok(())
}

// The snapshot's maintenance revisions certify membership and child order.
// Unchanged values reuse measurements from the common text cache.
pub(super) fn refresh_stable_layout_tree(
    world: &World,
    node: &mut LayoutNode,
    changes: &mut LayoutTreeChanges,
) -> Result<(), TextLayoutFailure> {
    let entity = node.entity.expect("retained layout entity");
    let style = world.get::<Style>(entity).expect("retained layout style");
    refresh_layout_values(world, entity, node, style, changes)?;
    for child in &mut node.children {
        refresh_stable_layout_tree(world, child, changes)?;
    }
    Ok(())
}

fn refresh_layout_children(
    world: &mut World,
    entity: Entity,
    node: &mut LayoutNode,
    parked: &mut Vec<LayoutNode>,
    changes: &mut LayoutTreeChanges,
) -> Result<(), TextLayoutFailure> {
    let mut used = 0;
    if let Some(count) = world
        .get::<Children>(entity)
        .map(|children| children.0.len())
    {
        for index in 0..count {
            let child = world.get::<Children>(entity).unwrap().0[index];
            if world.get::<Widget>(child).is_none()
                || world.get::<Style>(child).is_none()
                || ui::branch::is_authored_hidden(world, child)
            {
                continue;
            }
            if let Some(index) = node.children[used..]
                .iter()
                .position(|candidate| candidate.entity == Some(child))
            {
                changes.structure |= index != 0;
                node.children.swap(used, used + index);
            } else {
                let replacement = match take_parked_layout_node(parked, child, &mut changes.parked)
                {
                    Some(node) => Some(node),
                    None => {
                        build_retained_layout_tree(world, child, true, parked, &mut changes.parked)?
                    }
                };
                let Some(replacement) = replacement else {
                    continue;
                };
                changes.structure = true;
                if used < node.children.len() {
                    let displaced = core::mem::replace(&mut node.children[used], replacement);
                    park_layout_node(world, parked, displaced, &mut changes.parked);
                } else {
                    node.children.push(replacement);
                }
            }
            if refresh_layout_tree(world, child, &mut node.children[used], parked, changes)? {
                used += 1;
            }
        }
    }
    while node.children.len() > used {
        changes.structure = true;
        park_layout_node(
            world,
            parked,
            node.children.pop().expect("trailing layout child"),
            &mut changes.parked,
        );
    }
    Ok(())
}

fn layout_style(world: &World, entity: Entity, mut layout: LayoutStyle) -> LayoutStyle {
    ui::widgets::follow_bounds::layout_style(world, entity, &mut layout);
    let Some(policy) = world.get::<ui::RespectSafeArea>(entity).copied() else {
        return layout;
    };
    let Some(insets) = world
        .resource::<crate::surface::SafeAreaSignal>()
        .map(crate::surface::SafeAreaSignal::get_untracked)
    else {
        return layout;
    };
    if policy.top {
        layout.padding.top = safe_area_padding(layout.padding.top, insets.top, policy.mode);
    }
    if policy.right {
        layout.padding.right = safe_area_padding(layout.padding.right, insets.right, policy.mode);
    }
    if policy.bottom {
        layout.padding.bottom =
            safe_area_padding(layout.padding.bottom, insets.bottom, policy.mode);
    }
    if policy.left {
        layout.padding.left = safe_area_padding(layout.padding.left, insets.left, policy.mode);
    }
    layout
}

fn safe_area_padding(authored: Dimension, inset: Fixed, mode: ui::SafeAreaMode) -> Dimension {
    match authored {
        Dimension::Px(value) => match mode {
            ui::SafeAreaMode::Minimum => Dimension::Px(value.max(inset)),
            ui::SafeAreaMode::Additive => Dimension::Px(value + inset),
        },
        Dimension::Auto | Dimension::Content => Dimension::Px(inset),
        Dimension::Percent(_) => authored,
    }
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
    use ui::layout::{Position, solve::SolveScope};

    if !snapshot.matches(root, logical_w, logical_h)
        || snapshot.bindings_pending
        || !snapshot.maintenance_current(world)
        || !snapshot.scroll_config_current(world)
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
    let Some(node) = snapshot.paths.node_mut(&mut snapshot.layout_tree, target) else {
        return Ok(false);
    };
    if !node.children.is_empty() || node.style.position != Position::Absolute {
        return Ok(false);
    }
    let Some(style) = world.get::<Style>(target) else {
        return Ok(false);
    };
    let mut candidate = LayoutNode::new(node.style);
    candidate.entity = Some(target);
    candidate.rect = node.rect;
    candidate.set_intrinsic_width(node.intrinsic_width());
    candidate.set_intrinsic_height_opt(node.intrinsic_height());
    candidate.min_content_width = node.min_content_width;
    candidate.flags = node.flags;
    let mut changes = LayoutTreeChanges::default();
    refresh_layout_values(world, target, &mut candidate, style, &mut changes)?;
    if changes.solve == SolveScope::Full {
        return Ok(false);
    }
    node.style = candidate.style;
    node.set_intrinsic_width(candidate.intrinsic_width());
    node.set_intrinsic_height_opt(candidate.intrinsic_height());
    node.min_content_width = candidate.min_content_width;
    node.flags = candidate.flags;
    if changes.solve != SolveScope::Unchanged && !changes.solve.apply(&mut snapshot.layout_tree) {
        snapshot.invalidate();
        return Ok(false);
    }
    #[cfg(test)]
    if changes.solve != SolveScope::Unchanged {
        local_layout_tests::record_solve(true);
    }
    let node = snapshot
        .paths
        .node_mut(&mut snapshot.layout_tree, target)
        .expect("prepared leaf");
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
    depends_w: bool,
    depends_h: bool,
    can_resize: bool,
    old_measure: crate::text::TextMeasure,
    old_padded: (Fixed, Fixed),
}

#[derive(Clone, Copy)]
struct FixedBoxLeafCandidate {
    entity: Entity,
    pos: usize,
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

/// Trace `entity` strictly via `Parent` components at every hop up to `root`.
/// Required whenever a leaf's bounding rect may resize under `PaintOnly` so
/// `expand_subtree_bounds_to_root` can walk every ancestor via `Parent`.
fn collect_strict_ancestor_path(
    world: &World,
    root: Entity,
    entity: Entity,
) -> Option<(u8, [Entity; MAX_LOCAL_LEAF_DEPTH])> {
    let mut path = [Entity {
        id: 0,
        generation: 0,
    }; MAX_LOCAL_LEAF_DEPTH];
    let mut len = 0usize;
    let mut cur = entity;
    while cur != root {
        if len == MAX_LOCAL_LEAF_DEPTH {
            return None;
        }
        path[len] = cur;
        len += 1;
        cur = world.get::<Parent>(cur)?.0;
    }
    if len == 0 {
        return None;
    }
    path[..len].reverse();
    Some((len as u8, path))
}

fn has_local_resize_disqualifier(world: &World, entity: Entity) -> bool {
    world.has::<ui::HitTarget>(entity)
        || world.has::<ScrollOffset>(entity)
        || world.has::<ScrollConfig>(entity)
        || world.has::<crate::input::event::drag_drop::Draggable>(entity)
        || world.has::<crate::input::event::drag_drop::DropTarget>(entity)
        || world.has::<ui::widgets::FollowBounds>(entity)
        || world.has::<ui::widgets::transform::WidgetTransform>(entity)
        || world.has::<ui::widgets::transform_3d::WidgetTransform3D>(entity)
        || world.has::<ui::OffscreenRender>(entity)
        || world.has::<ui::dirty::PaintInflate>(entity)
        || world.has::<ui::widgets::BackgroundBlur>(entity)
}

/// Trace `entity` up to `root` via `Parent` links into a fixed stack buffer
/// `[child_of_root, ..., entity]` (excluding `root`) and return the depth.
fn collect_ancestor_path(
    world: &World,
    root: Entity,
    entity: Entity,
) -> Option<(u8, [Entity; MAX_LOCAL_LEAF_DEPTH])> {
    let mut path = [Entity {
        id: 0,
        generation: 0,
    }; MAX_LOCAL_LEAF_DEPTH];
    let mut len = 0usize;
    let mut cur = entity;
    while cur != root {
        if len == MAX_LOCAL_LEAF_DEPTH {
            return None;
        }
        path[len] = cur;
        len += 1;
        cur = match world.get::<Parent>(cur) {
            Some(parent) => parent.0,
            None if world
                .get::<Children>(root)
                .is_some_and(|children| children.0.contains(&cur)) =>
            {
                root
            }
            None => return None,
        };
    }
    if len == 0 {
        return None;
    }
    path[..len].reverse();
    Some((len as u8, path))
}

#[inline(never)]
fn locate_parent_and_child_in<'a>(
    world: &World,
    root: Entity,
    tree: &'a LayoutNode,
    entity: Entity,
    strict: bool,
) -> Option<(&'a LayoutNode, usize)> {
    let (depth, path) = if strict {
        collect_strict_ancestor_path(world, root, entity)?
    } else {
        collect_ancestor_path(world, root, entity)?
    };
    locate_parent_and_child(tree, &path[..depth as usize])
}

#[inline(never)]
fn locate_leaf_mut_in<'a>(
    world: &World,
    root: Entity,
    tree: &'a mut LayoutNode,
    entity: Entity,
    strict: bool,
) -> Option<&'a mut LayoutNode> {
    let (depth, path) = if strict {
        collect_strict_ancestor_path(world, root, entity)?
    } else {
        collect_ancestor_path(world, root, entity)?
    };
    locate_leaf_mut(tree, &path[..depth as usize])
}

fn locate_parent_and_child<'a>(
    tree: &'a LayoutNode,
    path: &[Entity],
) -> Option<(&'a LayoutNode, usize)> {
    let (&leaf, ancestors) = path.split_last()?;
    let mut node = tree;
    for &step in ancestors {
        node = node
            .children
            .iter()
            .find(|child| child.entity == Some(step))?;
    }
    let child_index = node
        .children
        .iter()
        .position(|child| child.entity == Some(leaf))?;
    Some((node, child_index))
}

fn locate_leaf_mut<'a>(tree: &'a mut LayoutNode, path: &[Entity]) -> Option<&'a mut LayoutNode> {
    let mut node = tree;
    for &step in path {
        node = node
            .children
            .iter_mut()
            .find(|child| child.entity == Some(step))?;
    }
    Some(node)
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
                || world
                    .get::<Children>(entity)
                    .is_some_and(|children| !children.0.is_empty())
                || world.has::<crate::text::TextPath>(entity)
                || world.has::<ui::widgets::TextInput>(entity)
                || world.has::<ui::widgets::StaticGlyphRun>(entity)
                || world.has::<ui::widgets::Icon>(entity)
                || world.has::<ui::widgets::Button>(entity)
                || world.has::<ui::RespectSafeArea>(entity)
            {
                return Ok(false);
            }

            if let Some(text) = world.get::<Text>(entity) {
                if text.is_localized() || text_style_metrics_changed {
                    return Ok(false);
                }
                if style_geometry_changed {
                    let Some((parent_node, child_index)) = locate_parent_and_child_in(
                        world,
                        root,
                        &snapshot.layout_tree,
                        entity,
                        false,
                    ) else {
                        return Ok(false);
                    };
                    if parent_node.children[child_index].style != style.layout {
                        return Ok(false);
                    }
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
                    let old_padded =
                        crate::ui::widgets::text::padded_text_intrinsic_size(style, old_measure);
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
                    let old_padded = crate::ui::widgets::text::padded_text_intrinsic_size(
                        style,
                        old_unconstrained,
                    );
                    (old_unconstrained, old_padded)
                };
                let can_resize = (depends_w || depends_h)
                    && !has_local_resize_disqualifier(world, entity)
                    && world.get::<Parent>(entity).is_some_and(|parent| {
                        let parent_entity = parent.0;
                        !world.has::<ScrollOffset>(parent_entity)
                            && !world.has::<ScrollConfig>(parent_entity)
                            && locate_parent_and_child_in(
                                world,
                                root,
                                &snapshot.layout_tree,
                                entity,
                                true,
                            )
                            .is_some_and(
                                |(parent_node, child_index)| {
                                    parent_node.children[child_index].style == style.layout
                                },
                            )
                    });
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
                        depends_w,
                        depends_h,
                        can_resize,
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
            if world.has::<ScrollOffset>(parent_entity) || world.has::<ScrollConfig>(parent_entity)
            {
                return Ok(false);
            }
            let Some((parent_node, child_index)) =
                locate_parent_and_child_in(world, root, &snapshot.layout_tree, entity, false)
            else {
                return Ok(false);
            };
            let next_style = style.layout;
            let current_node = &parent_node.children[child_index];
            let new_rect = if current_node.style == next_style {
                current_node.rect
            } else {
                let Some(rect) =
                    ui::layout::flex::solve_fixed_box_leaf(parent_node, child_index, next_style)
                else {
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
            let resize_parent = if candidate.can_resize {
                locate_parent_and_child_in(
                    world,
                    root,
                    &snapshot.layout_tree,
                    candidate.entity,
                    true,
                )
            } else {
                None
            };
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
                    if let Some(node) = locate_leaf_mut_in(
                        world,
                        root,
                        &mut snapshot.layout_tree,
                        candidate.entity,
                        candidate.can_resize,
                    ) {
                        if padded_changed {
                            if candidate.depends_w {
                                node.set_intrinsic_width(Some(outcome.new_padded.0));
                            }
                            node.set_intrinsic_height_opt(Some(outcome.new_padded.1));
                            ui::layout::flex::sync_leaf_compressible_width(node);
                        }
                        if rect_changed {
                            node.rect = outcome.new_rect;
                        }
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
                let next_style = world
                    .get::<Style>(candidate.entity)
                    .expect("validated fixed-box leaf style")
                    .layout;
                if let Some(node) = locate_leaf_mut_in(
                    world,
                    root,
                    &mut snapshot.layout_tree,
                    candidate.entity,
                    false,
                ) {
                    node.style = next_style;
                    node.rect = candidate.new_rect;
                }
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
    snapshot: &mut LayoutSnapshot,
    changes: &mut LayoutTreeChanges,
) -> Result<bool, TextLayoutFailure> {
    let refreshed = refresh_layout_tree(
        world,
        root,
        &mut snapshot.layout_tree,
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
    let parked_capacity = initial_demand.map_or(0, |demand| demand.parked_roots);
    let mut parked = Vec::with_capacity(parked_capacity);
    let Some(layout_tree) =
        build_retained_layout_tree(world, root, true, &mut parked, parked_changed)?
    else {
        return Ok(None);
    };
    Ok(Some(Box::new(LayoutSnapshot {
        root,
        logical_w,
        logical_h,
        valid: false,
        bindings_pending: false,
        scroll_config_revision: [0; 2],
        maintenance_revisions: [0; 7],
        font_inputs: FontInputs::default(),
        text_inputs: None,
        layout_tree,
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
fn rebuild_snapshot_entities(world: &World, root: Entity, snapshot: &mut LayoutSnapshot) {
    snapshot.entities.clear();
    collect_entities_preorder(world, root, &mut snapshot.entities);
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
    let local_solve = previous.as_ref().is_some_and(|snapshot| {
        snapshot.matches(root, logical_w, logical_h) && !snapshot.bindings_pending
    });
    let reuse_inputs = if incremental
        && local_solve
        && stable_entities
        && previous
            .as_ref()
            .is_some_and(|snapshot| snapshot.font_inputs.matches(&font_inputs))
    {
        if text_inputs.is_some()
            && previous.as_ref().and_then(|snapshot| snapshot.text_inputs) == text_inputs
        {
            TextInputReuse::UnchangedInputs
        } else {
            TextInputReuse::CleanNodes
        }
    } else {
        TextInputReuse::Disabled
    };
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
    let scroll_config_changed = !previous
        .as_ref()
        .is_some_and(|snapshot| snapshot.scroll_config_current(world));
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
    let mut snapshot = crate::core::perf::perf_detail_span!("layout.build_tree", {
        match previous {
            Some(mut snapshot) if snapshot.root == root => {
                let refreshed = if stable_entities {
                    refresh_stable_layout_tree(world, &mut snapshot.layout_tree, &mut changes)
                        .map(|()| true)
                } else {
                    refresh_structural_layout_tree(world, root, &mut snapshot, &mut changes)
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
        let solved_locally =
            local_solve && !changes.structure && changes.solve.apply(&mut snapshot.layout_tree);
        #[cfg(test)]
        local_layout_tests::record_solve(solved_locally);
        if !solved_locally {
            compute_layout(
                &mut snapshot.layout_tree,
                Fixed::ZERO,
                Fixed::ZERO,
                logical_w.into(),
                logical_h.into(),
            );
        }
    });
    if !stable_entities {
        crate::core::perf::perf_detail_span!("layout.collect_entities", {
            rebuild_snapshot_entities(world, root, &mut snapshot);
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
    let mut text_index = 0;
    let intrinsic_changed = crate::core::perf::perf_detail_span!("layout.text", {
        layout_text_tree(
            &mut snapshot.layout_tree,
            world,
            &snapshot.entities,
            &mut text_index,
            reuse_inputs,
        )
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
            compute_layout(
                &mut snapshot.layout_tree,
                Fixed::ZERO,
                Fixed::ZERO,
                logical_w.into(),
                logical_h.into(),
            )
        });
    }
    snapshot.logical_w = logical_w;
    snapshot.logical_h = logical_h;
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
    let mut prepared_revision = None;

    for pass in 0..=MAX_LAYOUT_BINDING_UPDATES {
        let layout_unchanged = if pass == 0 {
            reuse_visual_layout && !crate::input::event::hit_test::geometry_changes(world).0
        } else {
            prepared_revision.is_some()
                && prepared_revision
                    == world.tracked_component_revision::<crate::ui::dirty::Dirty>()
        };
        let reuse = layout_unchanged
            && !ui::branch::is_authored_hidden(world, root)
            && world.resource::<LayoutSnapshot>().is_some_and(|snapshot| {
                snapshot.matches(root, logical_w, logical_h)
                    && !snapshot.bindings_pending
                    && snapshot.scroll_config_current(world)
            });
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

        let mut idx = 0;
        write_computed_rects(&snapshot.layout_tree, world, &snapshot.entities, &mut idx);
        snapshot.prepare_geometry_plan(world);
        prepared_revision = world.tracked_component_revision::<crate::ui::dirty::Dirty>();
        let participated = snapshot.layout_participants.reconcile(
            world,
            &mut ui::prepared_layout::PreparedLayout {
                tree: &mut snapshot.layout_tree,
                entities: &snapshot.entities,
                paths: &snapshot.paths,
                viewport: Rect::new(0, 0, logical_w, logical_h),
            },
        );
        if participated == ui::property::PropertyChange::Layout {
            prepared_revision = None;
        }
        // A size callback can mount a subtree with its own layout bindings.
        // Recount only at the old limit. The cap applies to the whole frame.
        if pass == update_budget && pass < MAX_LAYOUT_BINDING_UPDATES {
            update_budget = layout_update_budget(world);
        }
        let invoke = pass < update_budget;
        let sizes =
            match crate::input::event::runtime::capture_sizes(world, &snapshot.entities, invoke) {
                Ok(sizes) => sizes,
                Err(error) => {
                    crate::warn!(target: "mirui::layout", "size observation skipped: {:?}", error);
                    None
                }
            };
        world.put_resource_box(snapshot);
        let mut changed =
            participated.changed() | ui::layout_binding::apply_layout_bindings(world, invoke);
        if invoke {
            changed |= ui::view::ViewRegistry::update_layout(world);
        }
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
        ui::flush_bindings(world);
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
    ui::layout_geometry::publish(
        world,
        &snapshot.layout_tree,
        &snapshot.entities,
        &snapshot.paths,
        Rect::new(0, 0, logical_w, logical_h),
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
            ui::layout_geometry::publish(
                world,
                &snapshot.layout_tree,
                &snapshot.entities,
                &snapshot.paths,
                Rect::new(0, 0, width, height),
            );
        });
        ui::view::ViewRegistry::propagate_output_publications(world);
    }
    Ok(())
}

pub(crate) fn write_computed_rects(
    node: &LayoutNode,
    world: &mut World,
    entities: &[Entity],
    idx: &mut usize,
) {
    if *idx < entities.len() {
        let entity = entities[*idx];
        if world
            .get::<ui::ComputedRect>(entity)
            .is_none_or(|rect| rect.0 != node.rect)
        {
            world.insert(entity, ui::ComputedRect(node.rect));
            world.invalidate_visual(entity);
        }
    }
    *idx += 1;
    for child in &node.children {
        write_computed_rects(child, world, entities, idx);
    }
}

#[derive(Default)]
struct FontInputs {
    revision: Option<alloc::rc::Rc<core::cell::Cell<u64>>>,
    observed: u64,
    providers: u64,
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
                if !world.has_any_by_id(core::any::TypeId::of::<Text>()) {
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
        }
    }

    fn matches(&self, other: &Self) -> bool {
        self.observed == other.observed
            && self.providers == other.providers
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
    pub(super) valid: bool,
    pub(super) bindings_pending: bool,
    scroll_config_revision: [u64; 2],
    pub(super) maintenance_revisions: [u64; 7],
    font_inputs: FontInputs,
    text_inputs: Option<TextInputRevisions>,
    pub(crate) layout_tree: LayoutNode,
    pub(super) parked: Vec<LayoutNode>,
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
        self.reachable = Vec::new();
        self.visual_dirty_updates = Vec::new();
        self.local_leaf_candidates = Vec::new();
        self.local_leaf_outcomes = Vec::new();
        self.paint_only_frame = false;
        self.paths.release();
        self.layout_participants.release();
    }

    fn invalidate_geometry_plan(&mut self) {
        self.paths.invalidate();
        self.layout_participants.invalidate();
    }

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
        world.watch_component_revision::<ui::RespectSafeArea>();
    }

    fn maintenance_revisions(world: &World) -> [u64; 7] {
        [
            world.component_revision::<Children>(),
            world.component_revision::<Parent>(),
            world.component_revision::<ui::Hidden>(),
            world.component_revision::<ui::branch::CachedBranchVisibility>(),
            world.component_membership_revision::<Widget>(),
            world.component_membership_revision::<Style>(),
            world.component_revision::<ui::RespectSafeArea>(),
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
