//! Flat iterative Flexbox solver operating directly on [`SnapshotTree`] and [`StyleLookup`].
//!
//! Shares all pure sizing, wrapping, grow, and shrink math kernels with `flex`
//! while keeping zero references to `LayoutNode` or `compute_layout` so Fat LTO
//! eliminates `compute_layout(&mut LayoutNode)` completely from `App` binaries.

use crate::surface::{DisplayContour, SafeAreaInsets};
use crate::types::{Dimension, Fixed, Point, Rect};
use crate::ui::{ContourAxis, FollowContour};

use super::flex::{
    self, FlexAxis, Line, LineLayout, ShrinkCursor, ShrinkPlan, align_offset,
    child_measured_cross_for_wrap_style, clamp_compressible_width_flags,
    compute_compressible_width_leaf, compute_fixed_box_intrinsic_leaf_rect,
    compute_fixed_box_leaf_rect, constrain_main_style, constrain_size, effective_grow_style,
    fixed_box_leaf_style_eligible, fixed_box_parent_eligible, justify_spacing,
    layout_absolute_leaf_rect, main_bounds_style, natural_main_size_style,
    resolve_absolute_box_style, resolve_dimension, shrink_params_style, static_child_extent,
    static_min_bound, static_px, static_wrap_main_bound_style,
};
use super::math;
use super::node::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutFlags, LayoutStyle, Position,
};
use super::snapshot::{
    ChildCorner, SnapshotNode, SnapshotTree, StyleLookup, hash_layout_style_with_insets,
};

const MAX_WRAP_PASSES: usize = 4;

/// Compute full-tree Flexbox layout directly over a flat BFS [`SnapshotTree`].
///
/// Both the bottom-up measure pass (`(0..len).rev()`) and the top-down placement
/// pass (`0..len`) run iteratively in O(1) call-stack space with linear cache-line
/// streaming and zero heap allocations.
pub(crate) fn compute_snapshot_layout(
    tree: &mut SnapshotTree,
    styles: &impl StyleLookup,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
) {
    if tree.nodes.is_empty() {
        return;
    }
    let len = tree.nodes.len();
    let has_safe = styles.has_safe_table();
    let contour = styles.display_contour();
    for pass in 0..MAX_WRAP_PASSES {
        let reset_wrap_hints = pass == 0;
        if has_safe {
            styles.set_safe_measuring(true);
        }
        for idx in (0..len).rev() {
            measure_snapshot_node(&mut tree.nodes, idx, styles, reset_wrap_hints);
        }
        if has_safe {
            styles.set_safe_measuring(false);
        }
        resolve_snapshot_rect(&mut tree.nodes[0], styles, x, y, avail_w, avail_h, true);
        let mut wrap_changed = false;
        for idx in 0..len {
            if has_safe {
                let expand = styles.safe_expand(idx);
                let actual = if expand.is_zero() {
                    SafeAreaInsets::ZERO
                } else {
                    let stop = styles.safe_expand_stop(idx);
                    apply_safe_area_expand(
                        &mut tree.nodes[idx],
                        expand,
                        stop,
                        x,
                        y,
                        avail_w,
                        avail_h,
                    )
                };
                wrap_changed |= styles.commit_safe_expand(idx, actual);
            }
            if tree.nodes[idx].is_leaf() {
                if let (Some(contour), Some(fc)) = (contour, styles.follow_contour(idx)) {
                    let (fit_x, fit_y) = resolve_contour_axes(fc.axis, FlexDirection::Stack, true);
                    let scroll = styles.viewport_scroll(idx);
                    let corner = styles.child_corner(tree.nodes[idx].entity);
                    let ctx = ContourFitCtx {
                        contour,
                        contour_origin: styles.contour_origin(),
                        enclosing_radius: styles.node_outer_radius(idx),
                        margin: fc.margin,
                        fit_x,
                        fit_y,
                        apply_caps: true,
                        in_scroll_x: styles.node_in_scroll_x(idx),
                        in_scroll_y: styles.node_in_scroll_y(idx),
                        scroll,
                    };
                    fit_rect_to_contour(&mut tree.nodes[idx].rect, corner, ctx);
                }
            } else {
                wrap_changed |= layout_snapshot_children(&mut tree.nodes, idx, styles, idx == 0);
            }
        }
        if !wrap_changed {
            break;
        }
    }
}

#[inline]
const fn resolve_contour_axes(
    axis: ContourAxis,
    direction: FlexDirection,
    is_leaf: bool,
) -> (bool, bool) {
    match axis {
        ContourAxis::Horizontal => (true, false),
        ContourAxis::Vertical => (false, true),
        ContourAxis::Both => (true, true),
        ContourAxis::Auto => {
            if is_leaf {
                (true, true)
            } else {
                match direction {
                    FlexDirection::Column => (true, false),
                    FlexDirection::Row => (false, true),
                    FlexDirection::Stack => (true, true),
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ContourFitCtx {
    contour: DisplayContour,
    contour_origin: Point,
    enclosing_radius: Fixed,
    margin: Fixed,
    fit_x: bool,
    fit_y: bool,
    apply_caps: bool,
    in_scroll_x: bool,
    in_scroll_y: bool,
    scroll: Point,
}

#[inline]
fn estimate_child_radius(
    corner: ChildCorner,
    ctx: ContourFitCtx,
    band_start: Fixed,
    band_end: Fixed,
    axis_extent: Fixed,
    box_min_dim: Fixed,
) -> Fixed {
    let half = (box_min_dim / 2).max(Fixed::ZERO);
    let contour_radius = ctx.contour.radius;
    match corner {
        ChildCorner::Sharp => Fixed::ZERO,
        ChildCorner::Fixed(r) => r.max(Fixed::ZERO).min(half),
        ChildCorner::Concentric(c) => {
            let min_r = c.min_radius.max(Fixed::ZERO);
            // Only the display-glass contour itself guarantees d_corner <= R - eff_rc;
            // inside a smaller rounded container fall back conservatively to min_radius.
            let mut r = if ctx.enclosing_radius >= contour_radius {
                let d_axis = band_start
                    .max(Fixed::ZERO)
                    .min((axis_extent - band_end).max(Fixed::ZERO));
                let d_est = ctx.margin.max(Fixed::ZERO).max(d_axis);
                (contour_radius - d_est).max(Fixed::ZERO).max(min_r)
            } else {
                min_r
            };
            if c.max_radius.is_positive() {
                r = r.min(c.max_radius);
            }
            r.min(half)
        }
    }
}

fn fit_rect_to_contour(rect: &mut Rect, corner: ChildCorner, ctx: ContourFitCtx) {
    let contour = ctx.contour;
    let origin = ctx.contour_origin;
    let g = ctx.margin.max(Fixed::ZERO);
    if ctx.apply_caps && ctx.fit_x && ctx.fit_y {
        let cap_w = if rect.w >= contour.width - g * 2 {
            let straight_w = contour.width - contour.radius * 2;
            if straight_w.is_positive() {
                Fixed::ZERO
            } else {
                contour.width / 2
            }
        } else {
            rect.w
        };
        let cap_y = contour.cap_inset_y(cap_w, g);
        let safe_t = origin.y + cap_y + ctx.scroll.y;
        let safe_b = origin.y + (contour.height - cap_y) + ctx.scroll.y;
        let safe_h = (safe_b - safe_t).max(Fixed::ZERO);
        let new_h = rect.h.min(safe_h);
        rect.y = rect.y.max(safe_t).min(safe_b - new_h);
        rect.h = new_h;
    }
    if ctx.fit_x {
        let y0 = rect.y - ctx.scroll.y - origin.y;
        let y1 = y0 + rect.h;
        let r_child =
            estimate_child_radius(corner, ctx, y0, y1, contour.height, rect.w.min(rect.h));
        let inset = contour.horizontal_inset(y0, y1, g, r_child);
        let mut safe_l = origin.x + inset + ctx.scroll.x;
        let mut safe_r = origin.x + (contour.width - inset) + ctx.scroll.x;
        let mut safe_w = (safe_r - safe_l).max(Fixed::ZERO);
        if ctx.in_scroll_y {
            let max_chord = (contour.width - g * 2).max(Fixed::ZERO);
            let floor_w = (contour.width / 2).min(rect.w).min(max_chord);
            if safe_w < floor_w {
                safe_w = floor_w;
                let pad = (contour.width - safe_w) / 2;
                safe_l = origin.x + pad + ctx.scroll.x;
                safe_r = origin.x + (contour.width - pad) + ctx.scroll.x;
            }
        }
        let new_w = rect.w.min(safe_w);
        rect.x = rect.x.max(safe_l).min(safe_r - new_w);
        rect.w = new_w;
    }
    if ctx.fit_y {
        let x0 = rect.x - ctx.scroll.x - origin.x;
        let x1 = x0 + rect.w;
        let r_child = estimate_child_radius(corner, ctx, x0, x1, contour.width, rect.w.min(rect.h));
        let inset = contour.vertical_inset(x0, x1, g, r_child);
        let mut safe_t = origin.y + inset + ctx.scroll.y;
        let mut safe_b = origin.y + (contour.height - inset) + ctx.scroll.y;
        let mut safe_h = (safe_b - safe_t).max(Fixed::ZERO);
        if ctx.in_scroll_x {
            let max_chord = (contour.height - g * 2).max(Fixed::ZERO);
            let floor_h = (contour.height / 2).min(rect.h).min(max_chord);
            if safe_h < floor_h {
                safe_h = floor_h;
                let pad = (contour.height - safe_h) / 2;
                safe_t = origin.y + pad + ctx.scroll.y;
                safe_b = origin.y + (contour.height - pad) + ctx.scroll.y;
            }
        }
        let new_h = rect.h.min(safe_h);
        rect.y = rect.y.max(safe_t).min(safe_b - new_h);
        rect.h = new_h;
    }
}

fn contour_cap_target_extent(
    child: &SnapshotNode,
    child_style: &LayoutStyle,
    parent_align: AlignItems,
    inner_cross: Fixed,
    contour_cross: Fixed,
    radius: Fixed,
    is_column: bool,
) -> Fixed {
    let (dim, min_dim, max_dim, measured, flex_cross) = if is_column {
        (
            child_style.width,
            child_style.min_width,
            child_style.max_width,
            child.measured_width(),
            child.flags.contains(LayoutFlags::FLEX_WIDTH),
        )
    } else {
        (
            child_style.height,
            child_style.min_height,
            child_style.max_height,
            child.measured_height(),
            child.flags.contains(LayoutFlags::FLEX_HEIGHT),
        )
    };
    let is_container = !child.is_leaf();
    let fills_cross = dim == Dimension::Auto
        && (parent_align == AlignItems::Stretch
            || flex_cross
            || (is_container && parent_align == AlignItems::FlexStart));
    let explicit = if fills_cross {
        None
    } else {
        resolve_dimension(dim, inner_cross, measured)
            .map(|v| constrain_size(v, min_dim, max_dim, inner_cross, measured))
    };
    if let Some(w) = explicit
        && w < inner_cross
    {
        return w;
    }
    let straight = contour_cross - radius * 2;
    let min_req = static_min_bound(min_dim, measured);
    if straight.is_positive() {
        min_req
    } else {
        min_req.max((contour_cross / 2).min(inner_cross))
    }
}

fn apply_contour_cap_clearance(
    inner: &mut Rect,
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    node_style: &LayoutStyle,
    idx: usize,
    scrolls_x: bool,
    (contour, fc): (DisplayContour, FollowContour),
) {
    let (fit_x, fit_y) = resolve_contour_axes(fc.axis, node_style.direction, false);
    let mut first_flow = None;
    let mut last_flow = None;
    for child in children {
        let style = styles.style(child.entity);
        if style.position == Position::Absolute {
            continue;
        }
        if first_flow.is_none() {
            first_flow = Some((child, *style));
        }
        last_flow = Some((child, *style));
    }
    let (Some((first_node, first_style)), Some((last_node, last_style))) = (first_flow, last_flow)
    else {
        return;
    };
    let in_scroll_y = styles.node_in_scroll_y(idx);
    let in_scroll_x = scrolls_x || styles.node_in_scroll_x(idx);
    let origin = styles.contour_origin();
    match node_style.direction {
        FlexDirection::Column if fit_x => {
            let top_w = contour_cap_target_extent(
                first_node,
                &first_style,
                node_style.align,
                inner.w,
                contour.width,
                contour.radius,
                true,
            );
            let cap_top = origin.y + contour.cap_inset_y(top_w, fc.margin);
            let delta_top = (cap_top - inner.y).max(Fixed::ZERO);
            if in_scroll_y {
                inner.y += delta_top;
            } else {
                let bot_w = contour_cap_target_extent(
                    last_node,
                    &last_style,
                    node_style.align,
                    inner.w,
                    contour.width,
                    contour.radius,
                    true,
                );
                let cap_bot = contour.cap_inset_y(bot_w, fc.margin);
                let delta_bot =
                    (inner.y + inner.h - (origin.y + contour.height - cap_bot)).max(Fixed::ZERO);
                inner.y += delta_top;
                inner.h = (inner.h - delta_top - delta_bot).max(Fixed::ZERO);
            }
        }
        FlexDirection::Row if fit_y => {
            let left_h = contour_cap_target_extent(
                first_node,
                &first_style,
                node_style.align,
                inner.h,
                contour.height,
                contour.radius,
                false,
            );
            let cap_left = origin.x + contour.cap_inset_x(left_h, fc.margin);
            let delta_left = (cap_left - inner.x).max(Fixed::ZERO);
            if in_scroll_x {
                inner.x += delta_left;
            } else {
                let right_h = contour_cap_target_extent(
                    last_node,
                    &last_style,
                    node_style.align,
                    inner.h,
                    contour.height,
                    contour.radius,
                    false,
                );
                let cap_right = contour.cap_inset_x(right_h, fc.margin);
                let delta_right =
                    (inner.x + inner.w - (origin.x + contour.width - cap_right)).max(Fixed::ZERO);
                inner.x += delta_left;
                inner.w = (inner.w - delta_left - delta_right).max(Fixed::ZERO);
            }
        }
        _ => {}
    }
}

fn apply_follow_contour_children(
    children: &mut [SnapshotNode],
    idx: usize,
    direction: FlexDirection,
    fc: FollowContour,
    contour: DisplayContour,
    styles: &impl StyleLookup,
) {
    let (fit_x, fit_y) = resolve_contour_axes(fc.axis, direction, false);
    let ctx = ContourFitCtx {
        contour,
        contour_origin: styles.contour_origin(),
        enclosing_radius: styles.children_outer_radius(idx),
        margin: fc.margin,
        fit_x,
        fit_y,
        apply_caps: direction == FlexDirection::Stack,
        in_scroll_x: styles.node_in_scroll_x(idx),
        in_scroll_y: styles.node_in_scroll_y(idx),
        scroll: styles.children_viewport_scroll(idx),
    };
    for child in children.iter_mut() {
        if styles.style(child.entity).position == Position::Absolute {
            continue;
        }
        let corner = styles.child_corner(child.entity);
        fit_rect_to_contour(&mut child.rect, corner, ctx);
    }
}

/// Expand a widget carrying [`IgnoreSafeArea`][crate::ui::IgnoreSafeArea] (or auto-expanded
/// [`FollowContour`][crate::ui::FollowContour]) outward into ancestor-consumed safe-area edges
/// that it abuts, stopping at `stop` (zero for explicit `IgnoreSafeArea`, physical
/// `screen_insets` for contour-only auto-expansion). Returns the actual per-edge expansion.
#[inline]
#[allow(clippy::too_many_arguments)]
fn apply_safe_area_expand(
    node: &mut SnapshotNode,
    expand: SafeAreaInsets,
    stop: SafeAreaInsets,
    vp_x: Fixed,
    vp_y: Fixed,
    vp_w: Fixed,
    vp_h: Fixed,
) -> SafeAreaInsets {
    let vp_r = vp_x + vp_w;
    let vp_b = vp_y + vp_h;
    let mut actual = SafeAreaInsets::ZERO;
    if expand.left > Fixed::ZERO {
        let gap = node.rect.x - vp_x;
        if gap > stop.left && gap <= expand.left + stop.left {
            let delta = (gap - stop.left).min(expand.left);
            node.rect.x -= delta;
            node.rect.w += delta;
            actual.left = delta;
        }
    }
    if expand.top > Fixed::ZERO {
        let gap = node.rect.y - vp_y;
        if gap > stop.top && gap <= expand.top + stop.top {
            let delta = (gap - stop.top).min(expand.top);
            node.rect.y -= delta;
            node.rect.h += delta;
            actual.top = delta;
        }
    }
    if expand.right > Fixed::ZERO {
        let gap = vp_r - (node.rect.x + node.rect.w);
        if gap > stop.right && gap <= expand.right + stop.right {
            let delta = (gap - stop.right).min(expand.right);
            node.rect.w += delta;
            actual.right = delta;
        }
    }
    if expand.bottom > Fixed::ZERO {
        let gap = vp_b - (node.rect.y + node.rect.h);
        if gap > stop.bottom && gap <= expand.bottom + stop.bottom {
            let delta = (gap - stop.bottom).min(expand.bottom);
            node.rect.h += delta;
            actual.bottom = delta;
        }
    }
    actual
}

/// Recompute layout for an interior subtree rooted at `root_idx`.
pub(crate) fn compute_snapshot_subtree(
    tree: &mut SnapshotTree,
    root_idx: u32,
    styles: &impl StyleLookup,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
) {
    if root_idx == SnapshotTree::ROOT {
        compute_snapshot_layout(tree, styles, x, y, avail_w, avail_h);
        return;
    }
    let root = root_idx as usize;
    if root >= tree.nodes.len() {
        return;
    }
    for pass in 0..MAX_WRAP_PASSES {
        measure_snapshot_subtree(&mut tree.nodes, root, styles, pass == 0);
        resolve_snapshot_rect(&mut tree.nodes[root], styles, x, y, avail_w, avail_h, true);
        if !compute_snapshot_subtree_children(&mut tree.nodes, root, styles, true) {
            break;
        }
    }
}

fn measure_snapshot_subtree(
    nodes: &mut [SnapshotNode],
    root: usize,
    styles: &impl StyleLookup,
    reset_wrap_hints: bool,
) {
    #[derive(Clone, Copy)]
    struct Frame {
        idx: usize,
        next_child: u32,
        end_child: u32,
    }
    const INLINE: usize = 16;
    let first = &nodes[root];
    let mut inline = [Frame {
        idx: root,
        next_child: first.first_child,
        end_child: first.first_child + u32::from(first.child_count),
    }; INLINE];
    let mut inline_len = 1usize;
    let mut overflow: alloc::vec::Vec<Frame> = alloc::vec::Vec::new();

    loop {
        let top = if let Some(frame) = overflow.last_mut() {
            frame
        } else if inline_len > 0 {
            &mut inline[inline_len - 1]
        } else {
            break;
        };
        if top.next_child < top.end_child {
            let child_idx = top.next_child as usize;
            top.next_child += 1;
            let child = &nodes[child_idx];
            if child.is_leaf() {
                measure_snapshot_node(nodes, child_idx, styles, reset_wrap_hints);
            } else {
                let frame = Frame {
                    idx: child_idx,
                    next_child: child.first_child,
                    end_child: child.first_child + u32::from(child.child_count),
                };
                if inline_len < INLINE {
                    inline[inline_len] = frame;
                    inline_len += 1;
                } else {
                    overflow.push(frame);
                }
            }
        } else {
            let idx = top.idx;
            if !overflow.is_empty() {
                overflow.pop();
            } else {
                inline_len -= 1;
            }
            measure_snapshot_node(nodes, idx, styles, reset_wrap_hints);
        }
    }
}

fn compute_snapshot_subtree_children(
    nodes: &mut [SnapshotNode],
    root: usize,
    styles: &impl StyleLookup,
    resolve_self: bool,
) -> bool {
    let mut wrap_changed = layout_snapshot_children(nodes, root, styles, resolve_self);
    let root_range = nodes[root].child_range();
    if root_range.is_empty() {
        return wrap_changed;
    }

    const INLINE: usize = 16;
    let mut inline = [0usize; INLINE];
    let mut inline_len = 0usize;
    let mut overflow: alloc::vec::Vec<usize> = alloc::vec::Vec::new();

    for child_idx in root_range.rev() {
        if !nodes[child_idx].is_leaf() {
            if inline_len < INLINE {
                inline[inline_len] = child_idx;
                inline_len += 1;
            } else {
                overflow.push(child_idx);
            }
        }
    }

    while let Some(idx) = if let Some(v) = overflow.pop() {
        Some(v)
    } else if inline_len > 0 {
        inline_len -= 1;
        Some(inline[inline_len])
    } else {
        None
    } {
        wrap_changed |= layout_snapshot_children(nodes, idx, styles, false);
        let range = nodes[idx].child_range();
        for child_idx in range.rev() {
            if !nodes[child_idx].is_leaf() {
                if inline_len < INLINE {
                    inline[inline_len] = child_idx;
                    inline_len += 1;
                } else {
                    overflow.push(child_idx);
                }
            }
        }
    }
    wrap_changed
}

/// Lay out a single absolute-positioned leaf inside its parent's resolved padding box.
#[inline]
pub(crate) fn layout_absolute_snapshot_leaf(
    node: &mut SnapshotNode,
    style: &LayoutStyle,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) {
    debug_assert!(node.is_leaf());
    node.rect = layout_absolute_leaf_rect(
        style,
        node.flags,
        node.min_content_width,
        node.measured_width(),
        node.measured_height(),
        x,
        y,
        w,
        h,
    );
}

/// Synchronize `COMPRESSIBLE_WIDTH` and `min_content_width` on a leaf after an
/// in-place intrinsic-width update, matching `measure_snapshot_node` bit-for-bit.
#[inline]
pub(crate) fn sync_snapshot_leaf_compressible_width(node: &mut SnapshotNode, style: &LayoutStyle) {
    debug_assert!(node.is_leaf());
    let (compressible, floor_w) =
        compute_compressible_width_leaf(style, node.flags, node.intrinsic_width());
    node.min_content_width = floor_w;
    node.flags
        .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
}

/// Recompute a single non-intrinsic flow leaf's rectangle inside an already
/// laid-out fixed-box container without traversing siblings or ancestors.
pub(crate) fn solve_fixed_box_snapshot_leaf(
    tree: &SnapshotTree,
    parent_idx: u32,
    child_offset: usize,
    styles: &impl StyleLookup,
    next_style: LayoutStyle,
) -> Option<Rect> {
    let parent = tree.get(parent_idx)?;
    let children = tree.children(parent_idx);
    let child = children.get(child_offset)?;
    if !child.is_leaf()
        || child.intrinsic_width().is_some()
        || child.intrinsic_height().is_some()
        || child.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
        || parent.flags.contains(LayoutFlags::SCROLLS_X)
    {
        return None;
    }
    let parent_style = styles.style(parent.entity);
    let parent_insets = styles.insets(parent.entity);
    if parent.style_hash != hash_layout_style_with_insets(&parent_style, parent_insets)
        || !fixed_box_parent_eligible(&parent_style)
        || child.was_absolute()
        || !fixed_box_leaf_style_eligible(&next_style)
    {
        return None;
    }

    let mut flow_count = 0usize;
    let mut last_flow_index = 0usize;
    if matches!(
        parent_style.direction,
        FlexDirection::Row | FlexDirection::Column
    ) {
        if parent_style.wrap != FlexWrap::NoWrap
            || child.was_flexible()
            || next_style.grow != Fixed::ZERO
            || next_style.shrink != Fixed::ZERO
        {
            return None;
        }
        for (idx, sibling) in children.iter().enumerate() {
            if idx == child_offset {
                flow_count += 1;
                last_flow_index = idx;
                continue;
            }
            let sib_style = styles.style(sibling.entity);
            if sibling.style_hash
                != hash_layout_style_with_insets(&sib_style, styles.insets(sibling.entity))
            {
                return None;
            }
            if sib_style.position == Position::Absolute {
                continue;
            }
            flow_count += 1;
            last_flow_index = idx;
            if sib_style.grow != Fixed::ZERO
                || sib_style.shrink != Fixed::ZERO
                || sibling.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH)
            {
                return None;
            }
        }
    }

    compute_fixed_box_leaf_rect(
        &parent_style,
        parent.content_rect(parent_style.padding, parent_insets),
        child.rect,
        &next_style,
        flow_count,
        child_offset,
        last_flow_index,
    )
}

/// Recompute a single intrinsic-sized flow leaf's rectangle inside an already
/// laid-out fixed-box single-flow-child container without traversing the tree.
pub(crate) fn solve_fixed_box_intrinsic_snapshot_leaf(
    tree: &SnapshotTree,
    parent_idx: u32,
    child_offset: usize,
    styles: &impl StyleLookup,
    intrinsic_w: Fixed,
    intrinsic_h: Fixed,
    depends_w: bool,
) -> Option<Rect> {
    let parent = tree.get(parent_idx)?;
    let children = tree.children(parent_idx);
    let child = children.get(child_offset)?;
    if !child.is_leaf() || parent.flags.contains(LayoutFlags::SCROLLS_X) {
        return None;
    }
    let parent_style = styles.style(parent.entity);
    let parent_insets = styles.insets(parent.entity);
    if parent.style_hash != hash_layout_style_with_insets(&parent_style, parent_insets)
        || !fixed_box_parent_eligible(&parent_style)
        || parent_style.wrap != FlexWrap::NoWrap
    {
        return None;
    }
    let child_style = styles.style(child.entity);
    if child.style_hash != hash_layout_style_with_insets(&child_style, styles.insets(child.entity))
        || child_style.position != Position::Flex
        || child_style.grow != Fixed::ZERO
        || child_style.shrink != Fixed::ZERO
    {
        return None;
    }
    let mut flow_count = 0usize;
    for (idx, sibling) in children.iter().enumerate() {
        let is_abs = if idx == child_offset {
            false
        } else {
            let sib_style = styles.style(sibling.entity);
            if sibling.style_hash
                != hash_layout_style_with_insets(&sib_style, styles.insets(sibling.entity))
            {
                return None;
            }
            sib_style.position == Position::Absolute
        };
        if !is_abs {
            flow_count += 1;
            if flow_count > 1 {
                return None;
            }
        }
    }
    if flow_count != 1 {
        return None;
    }

    compute_fixed_box_intrinsic_leaf_rect(
        &parent_style,
        parent.content_rect(parent_style.padding, parent_insets),
        &child_style,
        child.intrinsic_width(),
        intrinsic_w,
        intrinsic_h,
        depends_w,
    )
}

pub(super) fn measure_snapshot_node(
    nodes: &mut [SnapshotNode],
    idx: usize,
    styles: &impl StyleLookup,
    reset_wrap_hints: bool,
) {
    let node = &mut nodes[idx];
    node.clear_content_measure();
    node.min_content_width = Fixed::ZERO;
    node.flags.set(LayoutFlags::FLEX_WIDTH, false);
    node.flags.set(LayoutFlags::FLEX_HEIGHT, false);
    if reset_wrap_hints {
        node.flags.set(LayoutFlags::HAS_WRAP_MAIN, false);
        node.wrap_main_size = Fixed::ZERO;
    }

    let node_style = styles.style(node.entity);
    if node.is_leaf() {
        let (compressible, floor_w) =
            compute_compressible_width_leaf(&node_style, node.flags, node.intrinsic_width());
        node.min_content_width = floor_w;
        node.flags
            .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
        return;
    }

    let child_start = node.first_child as usize;
    let child_count = node.child_count();
    let (left, right) = nodes.split_at_mut(idx + 1);
    let node = &mut left[idx];
    let rel_start = child_start - (idx + 1);
    let children = &right[rel_start..rel_start + child_count];

    let dir = node_style.direction;
    let is_wrap = node_style.wrap == FlexWrap::Wrap;
    let scrolls_x = node.flags.contains(LayoutFlags::SCROLLS_X);
    let mut flow_count = 0usize;
    let mut inner_w = Fixed::ZERO;
    let mut min_inner_w = Fixed::ZERO;
    let mut inner_h = Fixed::ZERO;
    let mut any_flex_x = false;
    let mut any_flex_y = false;

    for child in children {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        flow_count += 1;

        let child_flex_x = child_style.width == Dimension::Auto
            && (child.flags.contains(LayoutFlags::FLEX_WIDTH)
                || (dir == FlexDirection::Row && child_style.grow > Fixed::ZERO));
        let child_flex_y = child_style.height == Dimension::Auto
            && (child.flags.contains(LayoutFlags::FLEX_HEIGHT)
                || (dir == FlexDirection::Column && child_style.grow > Fixed::ZERO));

        any_flex_x |= child_flex_x;
        any_flex_y |= child_flex_y;

        let child_w = if child_flex_x {
            static_min_bound(child_style.min_width, child.measured_width())
        } else {
            static_child_extent(
                child_style.width,
                child_style.min_width,
                child_style.max_width,
                child.measured_width(),
            )
        };
        let child_min_w =
            if !scrolls_x && !child_flex_x && child.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH)
            {
                child.min_content_width.min(child_w)
            } else {
                child_w
            };
        let child_h = if child_flex_y {
            static_min_bound(child_style.min_height, child.measured_height())
        } else {
            static_child_extent(
                child_style.height,
                child_style.min_height,
                child_style.max_height,
                child.measured_height(),
            )
        };

        match dir {
            FlexDirection::Row => {
                inner_w += child_w;
                if is_wrap {
                    min_inner_w = min_inner_w.max(child_min_w);
                } else {
                    min_inner_w += child_min_w;
                }
                inner_h = inner_h.max(child_h);
            }
            FlexDirection::Column => {
                inner_w = inner_w.max(child_w);
                min_inner_w = min_inner_w.max(child_min_w);
                inner_h += child_h;
            }
            FlexDirection::Stack => {
                inner_w = inner_w.max(child_w);
                min_inner_w = min_inner_w.max(child_min_w);
                inner_h = inner_h.max(child_h);
            }
        }
    }

    if flow_count == 0 {
        node.flags.set(LayoutFlags::COMPRESSIBLE_WIDTH, false);
        return;
    }

    if flow_count > 1 {
        let gaps = (flow_count as i32) - 1;
        match dir {
            FlexDirection::Row => {
                if let Dimension::Px(gap) = node_style.column_gap {
                    let gap_w = gap.max(Fixed::ZERO) * gaps;
                    inner_w += gap_w;
                    if !is_wrap {
                        min_inner_w += gap_w;
                    }
                }
            }
            FlexDirection::Column => {
                if let Dimension::Px(gap) = node_style.row_gap {
                    inner_h += gap.max(Fixed::ZERO) * gaps;
                }
            }
            FlexDirection::Stack => {}
        }
    }

    let node_insets = styles.insets(node.entity);
    let pad_x = SnapshotNode::static_inset_x(node_style.padding, node_insets);
    let pad_y = SnapshotNode::static_inset_y(node_style.padding, node_insets);

    if is_wrap && matches!(dir, FlexDirection::Row | FlexDirection::Column) {
        let is_row = dir == FlexDirection::Row;
        let known_main = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
            Some(node.wrap_main_size)
        } else {
            static_wrap_main_bound_style(&node_style, is_row, if is_row { pad_x } else { pad_y })
        };
        if let Some(main_size) = known_main {
            let wrapped_cross =
                measure_wrapped_cross_snapshot(&node_style, children, styles, is_row, main_size);
            if is_row {
                inner_h = wrapped_cross;
            } else {
                inner_w = wrapped_cross;
            }
        }
    }

    let total_w = inner_w + pad_x;
    let total_h = inner_h + pad_y;

    if total_w > Fixed::ZERO {
        node.set_content_width(Some(
            node.intrinsic_width().map_or(total_w, |i| i.max(total_w)),
        ));
    }
    if total_h > Fixed::ZERO {
        node.set_content_height(Some(
            node.intrinsic_height().map_or(total_h, |i| i.max(total_h)),
        ));
    }
    let flex_width = node_style.width == Dimension::Auto && any_flex_x;
    let flex_height = node_style.height == Dimension::Auto && any_flex_y;
    node.flags.set(LayoutFlags::FLEX_WIDTH, flex_width);
    node.flags.set(LayoutFlags::FLEX_HEIGHT, flex_height);

    let mut compressible = false;
    if node_style.width == Dimension::Auto
        && !flex_width
        && !scrolls_x
        && let Some(measured_w) = node.measured_width()
    {
        let preferred_w = static_child_extent(
            node_style.width,
            node_style.min_width,
            node_style.max_width,
            Some(measured_w),
        );
        let floor_w =
            (min_inner_w + pad_x).max(static_min_bound(node_style.min_width, Some(measured_w)));
        if floor_w < preferred_w {
            compressible = true;
            node.min_content_width = floor_w;
        }
    }
    node.flags
        .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
}

fn measure_wrapped_cross_snapshot(
    node_style: &LayoutStyle,
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    is_row: bool,
    main_size: Fixed,
) -> Fixed {
    let main_gap = if is_row {
        node_style.column_gap.resolve(main_size)
    } else {
        node_style.row_gap.resolve(main_size)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);
    let cross_gap = static_px(if is_row {
        node_style.row_gap
    } else {
        node_style.column_gap
    });

    let mut total_cross = Fixed::ZERO;
    let mut line_count = 0usize;
    let mut used_main = Fixed::ZERO;
    let mut line_cross = Fixed::ZERO;
    let mut item_count = 0usize;

    for child in children {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        let basis = wrap_basis_main_snapshot(child, &child_style, is_row, main_size);
        let candidate = if item_count == 0 {
            basis
        } else {
            used_main + main_gap + basis
        };
        let child_cross = child_measured_cross_for_wrap_style(
            &child_style,
            child.flags,
            child.measured_width(),
            child.measured_height(),
            is_row,
        );
        if item_count > 0 && candidate > main_size {
            total_cross += line_cross;
            line_count += 1;
            used_main = basis;
            line_cross = child_cross;
            item_count = 1;
        } else {
            used_main = candidate;
            line_cross = line_cross.max(child_cross);
            item_count += 1;
        }
    }
    if item_count > 0 {
        total_cross += line_cross;
        line_count += 1;
    }
    if line_count > 1 {
        total_cross += cross_gap * ((line_count as i32) - 1);
    }
    total_cross
}

#[inline]
fn resolve_snapshot_rect(
    node: &mut SnapshotNode,
    styles: &impl StyleLookup,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
    resolve_self: bool,
) {
    let style = styles.style(node.entity);
    resolve_snapshot_rect_with_style(node, &style, x, y, avail_w, avail_h, resolve_self);
}

#[inline]
fn resolve_snapshot_rect_with_style(
    node: &mut SnapshotNode,
    style: &LayoutStyle,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
    resolve_self: bool,
) {
    let (natural_w, min_max_w_hint) = if resolve_self {
        let content_hint = node.measured_width();
        let natural_hint = if style.width == Dimension::Content {
            content_hint
        } else {
            node.intrinsic_width()
        };
        (
            resolve_dimension(style.width, avail_w, natural_hint).unwrap_or(avail_w),
            content_hint,
        )
    } else {
        (avail_w, node.intrinsic_width())
    };
    let (natural_h, min_max_h_hint) = if resolve_self {
        let content_hint = node.measured_height();
        let natural_hint = if style.height == Dimension::Content {
            content_hint
        } else {
            node.intrinsic_height()
        };
        (
            resolve_dimension(style.height, avail_h, natural_hint).unwrap_or(avail_h),
            content_hint,
        )
    } else {
        (avail_h, node.intrinsic_height())
    };
    let w = constrain_size(
        natural_w,
        style.min_width,
        style.max_width,
        avail_w,
        min_max_w_hint,
    );
    let h = constrain_size(
        natural_h,
        style.min_height,
        style.max_height,
        avail_h,
        min_max_h_hint,
    );
    node.rect = Rect { x, y, w, h };
}

fn layout_snapshot_children(
    nodes: &mut [SnapshotNode],
    idx: usize,
    styles: &impl StyleLookup,
    resolve_self: bool,
) -> bool {
    if nodes[idx].is_leaf() {
        return false;
    }
    let child_start = nodes[idx].first_child as usize;
    let child_count = nodes[idx].child_count();
    let (left, right) = nodes.split_at_mut(idx + 1);
    let node = &mut left[idx];
    let rel_start = child_start - (idx + 1);
    let children = &mut right[rel_start..rel_start + child_count];

    let node_style = styles.style(node.entity);
    let node_insets = styles.insets(node.entity);
    let mut inner = node.content_rect(node_style.padding, node_insets);
    let pad = node.padding_rect(node_insets);
    let mut wrap_changed = false;
    let follow_contour = styles.display_contour().zip(styles.follow_contour(idx));

    for child in children.iter_mut() {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            let (abs_x, abs_y, abs_w, abs_h) = resolve_absolute_box_style(
                &child_style,
                child.flags,
                child.min_content_width,
                child.measured_width(),
                child.measured_height(),
                pad.x,
                pad.y,
                pad.w,
                pad.h,
            );
            resolve_snapshot_rect_with_style(
                child,
                &child_style,
                abs_x,
                abs_y,
                abs_w,
                abs_h,
                false,
            );
        }
    }

    if node_style.direction == FlexDirection::Stack {
        layout_stack_snapshot(
            children,
            styles,
            inner,
            node_style.justify,
            node_style.align,
            node.flags.contains(LayoutFlags::SCROLLS_X),
        );
        if let Some((contour, fc)) = follow_contour {
            apply_follow_contour_children(children, idx, FlexDirection::Stack, fc, contour, styles);
        }
        return false;
    }

    if let Some(contour_fc) = follow_contour {
        apply_contour_cap_clearance(
            &mut inner,
            children,
            styles,
            &node_style,
            idx,
            node.flags.contains(LayoutFlags::SCROLLS_X),
            contour_fc,
        );
    }

    let is_row = node_style.direction == FlexDirection::Row;
    let main_size = if is_row { inner.w } else { inner.h };
    let cross_size = if is_row { inner.h } else { inner.w };
    let main_gap = if is_row {
        node_style.column_gap.resolve(inner.w)
    } else {
        node_style.row_gap.resolve(inner.h)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);

    let cross_gap = if is_row {
        node_style.row_gap.resolve(inner.h)
    } else {
        node_style.column_gap.resolve(inner.w)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);

    let should_wrap = node_style.wrap == FlexWrap::Wrap;
    if should_wrap {
        let cross_depends_on_content = if is_row {
            (!resolve_self && node_style.height == Dimension::Auto)
                || node_style.height == Dimension::Content
                || node_style.min_height == Dimension::Content
                || node_style.max_height == Dimension::Content
        } else {
            (!resolve_self && node_style.width == Dimension::Auto)
                || node_style.width == Dimension::Content
                || node_style.min_width == Dimension::Content
                || node_style.max_width == Dimension::Content
        };
        if cross_depends_on_content {
            let pad_cross = if is_row {
                SnapshotNode::static_inset_y(node_style.padding, node_insets)
            } else {
                SnapshotNode::static_inset_x(node_style.padding, node_insets)
            };
            let prev_hint = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
                Some(node.wrap_main_size)
            } else {
                let pad_main = if is_row {
                    SnapshotNode::static_inset_x(node_style.padding, node_insets)
                } else {
                    SnapshotNode::static_inset_y(node_style.padding, node_insets)
                };
                static_wrap_main_bound_style(&node_style, is_row, pad_main)
            };
            if prev_hint != Some(main_size) {
                let expected_cross = measure_wrapped_cross_snapshot(
                    &node_style,
                    children,
                    styles,
                    is_row,
                    main_size,
                ) + pad_cross;
                let measured_cross = if is_row {
                    node.content_height()
                } else {
                    node.content_width()
                }
                .unwrap_or(Fixed::ZERO);
                if expected_cross != measured_cross {
                    node.wrap_main_size = main_size;
                    node.flags.set(LayoutFlags::HAS_WRAP_MAIN, true);
                    wrap_changed = true;
                }
            }
        }
    }

    let axis = FlexAxis {
        is_row,
        main_size,
        cross_size,
        main_gap,
        should_wrap,
        scrolls_x: node.flags.contains(LayoutFlags::SCROLLS_X),
    };
    let mut line_cursor = 0usize;
    let mut line_count = 0usize;
    while let Some(line) = next_line_snapshot(children, styles, line_cursor, axis) {
        line_count += 1;
        line_cursor = line.end;
    }
    if line_count == 0 {
        return wrap_changed;
    }

    line_cursor = 0;
    let mut cross_offset = Fixed::ZERO;
    while let Some(line) = next_line_snapshot(children, styles, line_cursor, axis) {
        let line_cross = if axis.should_wrap && line_count > 1 {
            line.natural_cross
        } else {
            cross_size
        };
        layout_line_snapshot(
            &mut children[line.start..line.end],
            styles,
            LineLayout {
                inner_x: inner.x,
                inner_y: inner.y,
                axis,
                line_cross,
                line_offset: cross_offset,
                justify: node_style.justify,
                align: node_style.align,
                item_count: line.item_count,
                single_line: !axis.should_wrap || line_count <= 1,
            },
        );
        cross_offset += line_cross + cross_gap;
        line_cursor = line.end;
    }
    if let Some((contour, fc)) = follow_contour {
        apply_follow_contour_children(children, idx, node_style.direction, fc, contour, styles);
    }
    wrap_changed
}

fn layout_stack_snapshot(
    children: &mut [SnapshotNode],
    styles: &impl StyleLookup,
    inner: Rect,
    justify: JustifyContent,
    align: AlignItems,
    scrolls_x: bool,
) {
    for child in children {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        let is_container = !child.is_leaf();
        let fill_x = child_style.width == Dimension::Auto
            && (align == AlignItems::Stretch
                || child.flags.contains(LayoutFlags::FLEX_WIDTH)
                || (is_container
                    && matches!(
                        justify,
                        JustifyContent::FlexStart
                            | JustifyContent::SpaceBetween
                            | JustifyContent::SpaceAround
                            | JustifyContent::SpaceEvenly
                    )));
        let fill_y = child_style.height == Dimension::Auto
            && (align == AlignItems::Stretch
                || child.flags.contains(LayoutFlags::FLEX_HEIGHT)
                || (is_container && align == AlignItems::FlexStart));
        let mut natural_w = if fill_x {
            inner.w
        } else {
            resolve_dimension(child_style.width, inner.w, child.measured_width()).unwrap_or(inner.w)
        };
        if !scrolls_x && !fill_x {
            natural_w = clamp_compressible_width_flags(
                child.flags,
                child.min_content_width,
                natural_w,
                inner.w,
            );
        }
        let natural_h = if fill_y {
            inner.h
        } else {
            resolve_dimension(child_style.height, inner.h, child.measured_height())
                .unwrap_or(inner.h)
        };
        let child_w = constrain_size(
            natural_w,
            child_style.min_width,
            child_style.max_width,
            inner.w,
            child.measured_width(),
        );
        let child_h = constrain_size(
            natural_h,
            child_style.min_height,
            child_style.max_height,
            inner.h,
            child.measured_height(),
        );
        let offset_x = match justify {
            JustifyContent::Center => (inner.w - child_w) / 2,
            JustifyContent::FlexEnd => inner.w - child_w,
            JustifyContent::FlexStart
            | JustifyContent::SpaceBetween
            | JustifyContent::SpaceAround
            | JustifyContent::SpaceEvenly => Fixed::ZERO,
        };
        let offset_y = match align {
            AlignItems::Center => (inner.h - child_h) / 2,
            AlignItems::FlexEnd => inner.h - child_h,
            AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
        };
        resolve_snapshot_rect_with_style(
            child,
            &child_style,
            inner.x + offset_x,
            inner.y + offset_y,
            child_w,
            child_h,
            false,
        );
    }
}

fn next_line_snapshot(
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    cursor: usize,
    axis: FlexAxis,
) -> Option<Line> {
    let mut start = None;
    let mut used_main = Fixed::ZERO;
    let mut natural_cross = Fixed::ZERO;
    let mut item_count = 0usize;
    let mut end = 0usize;

    for (index, child) in children.iter().enumerate() {
        if index < cursor {
            continue;
        }
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        let basis = wrap_basis_main_snapshot(child, &child_style, axis.is_row, axis.main_size);
        let candidate = if item_count == 0 {
            basis
        } else {
            used_main + axis.main_gap + basis
        };
        if axis.should_wrap && item_count > 0 && candidate > axis.main_size {
            break;
        }
        if start.is_none() {
            start = Some(index);
        }
        used_main = candidate;
        natural_cross = natural_cross.max(natural_cross_size_snapshot(child, &child_style, axis));
        item_count += 1;
        end = index + 1;
    }

    Some(Line {
        start: start?,
        end,
        item_count,
        natural_cross,
    })
}

fn layout_line_snapshot(
    children: &mut [SnapshotNode],
    styles: &impl StyleLookup,
    layout: LineLayout,
) {
    let axis = layout.axis;
    let mut fixed_total = Fixed::ZERO;
    let mut grow_total = Fixed::ZERO;
    for child in children.iter() {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        let grow = effective_grow_style(&child_style, child.flags, axis.is_row);
        if grow > Fixed::ZERO {
            grow_total += grow;
        } else {
            fixed_total +=
                wrap_basis_main_snapshot(child, &child_style, axis.is_row, axis.main_size);
        }
    }

    let gap_total = if layout.item_count > 1 {
        axis.main_gap * (layout.item_count as i32 - 1)
    } else {
        Fixed::ZERO
    };
    let remaining = (axis.main_size - fixed_total - gap_total).max(Fixed::ZERO);
    let flex_unit = resolve_flex_unit_snapshot(
        children,
        styles,
        axis.is_row,
        axis.main_size,
        remaining,
        grow_total,
    );

    let mut total_main = gap_total;
    for child in children.iter() {
        let child_style = styles.style(child.entity);
        if child_style.position != Position::Absolute {
            total_main += base_main_size_snapshot(
                child,
                &child_style,
                axis.is_row,
                axis.main_size,
                flex_unit,
            );
        }
    }
    let shrink_plan = resolve_shrink_plan_snapshot(
        children,
        styles,
        axis,
        flex_unit,
        (total_main - axis.main_size).max(Fixed::ZERO),
    );

    total_main = gap_total;
    let mut shrink = shrink_plan.cursor();
    for child in children.iter() {
        let child_style = styles.style(child.entity);
        if child_style.position != Position::Absolute {
            total_main +=
                child_size_snapshot(child, &child_style, layout, flex_unit, &mut shrink).0;
        }
    }

    let free_space = (axis.main_size - total_main).max(Fixed::ZERO);
    let (mut offset, distributed_gap) =
        justify_spacing(layout.justify, free_space, layout.item_count);
    shrink = shrink_plan.cursor();
    for child in children {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        let (main, cross) =
            child_size_snapshot(child, &child_style, layout, flex_unit, &mut shrink);
        let item_cross_offset = align_offset(layout.align, layout.line_cross, cross);
        let (x, y, w, h) = if axis.is_row {
            (
                layout.inner_x + offset,
                layout.inner_y + layout.line_offset + item_cross_offset,
                main,
                cross,
            )
        } else {
            (
                layout.inner_x + layout.line_offset + item_cross_offset,
                layout.inner_y + offset,
                cross,
                main,
            )
        };
        resolve_snapshot_rect_with_style(child, &child_style, x, y, w, h, false);
        offset += main + axis.main_gap + distributed_gap;
    }
}

fn child_size_snapshot(
    child: &SnapshotNode,
    style: &LayoutStyle,
    layout: LineLayout,
    flex_unit: Fixed,
    shrink: &mut ShrinkCursor,
) -> (Fixed, Fixed) {
    let axis = layout.axis;
    let base_main = base_main_size_snapshot(child, style, axis.is_row, axis.main_size, flex_unit);
    let main = shrink.apply_style(
        style,
        child.flags,
        child.measured_width(),
        child.measured_height(),
        child.min_content_width,
        axis,
        base_main,
    );

    let (cross_dimension, min_cross, max_cross, cross_measured, cross_flex) = if axis.is_row {
        (
            style.height,
            style.min_height,
            style.max_height,
            child.measured_height(),
            child.flags.contains(LayoutFlags::FLEX_HEIGHT),
        )
    } else {
        (
            style.width,
            style.min_width,
            style.max_width,
            child.measured_width(),
            child.flags.contains(LayoutFlags::FLEX_WIDTH),
        )
    };
    let is_container = !child.is_leaf();
    let container_fills_cross = is_container
        && ((layout.align == AlignItems::FlexStart && layout.single_line)
            || (!axis.is_row
                && style.direction == FlexDirection::Row
                && style.justify != JustifyContent::FlexStart));
    let stretch_cross = cross_dimension == Dimension::Auto
        && (layout.align == AlignItems::Stretch || cross_flex || container_fills_cross);
    let mut natural_cross = if stretch_cross {
        layout.line_cross
    } else {
        resolve_dimension(cross_dimension, axis.cross_size, cross_measured)
            .unwrap_or(layout.line_cross)
    };
    if !axis.is_row && !axis.scrolls_x && !stretch_cross {
        natural_cross = clamp_compressible_width_flags(
            child.flags,
            child.min_content_width,
            natural_cross,
            layout.line_cross,
        );
    }
    let cross = constrain_size(
        natural_cross,
        min_cross,
        max_cross,
        axis.cross_size,
        cross_measured,
    );
    (main, cross)
}

#[inline]
fn wrap_basis_main_snapshot(
    child: &SnapshotNode,
    style: &LayoutStyle,
    is_row: bool,
    main_size: Fixed,
) -> Fixed {
    if effective_grow_style(style, child.flags, is_row) > Fixed::ZERO {
        constrain_main_style(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            Fixed::ZERO,
            main_size,
        )
    } else {
        constrain_main_style(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            natural_main_size_style(
                style,
                child.measured_width(),
                child.measured_height(),
                is_row,
                main_size,
            )
            .unwrap_or(Fixed::ZERO),
            main_size,
        )
    }
}

fn natural_cross_size_snapshot(child: &SnapshotNode, style: &LayoutStyle, axis: FlexAxis) -> Fixed {
    let (dimension, min, max, measured) = if axis.is_row {
        (
            style.height,
            style.min_height,
            style.max_height,
            child.measured_height(),
        )
    } else {
        (
            style.width,
            style.min_width,
            style.max_width,
            child.measured_width(),
        )
    };
    let mut natural = match dimension {
        Dimension::Auto | Dimension::Content | Dimension::Em(_) => measured.unwrap_or(Fixed::ZERO),
        Dimension::Px(_) | Dimension::Percent(_) => {
            dimension.resolve(axis.cross_size).unwrap_or(Fixed::ZERO)
        }
    };
    if !axis.is_row && !axis.scrolls_x {
        natural = clamp_compressible_width_flags(
            child.flags,
            child.min_content_width,
            natural,
            axis.cross_size,
        );
    }
    constrain_size(natural, min, max, axis.cross_size, measured)
}

#[inline]
fn base_main_size_snapshot(
    child: &SnapshotNode,
    style: &LayoutStyle,
    is_row: bool,
    main_size: Fixed,
    flex_unit: Fixed,
) -> Fixed {
    let grow = effective_grow_style(style, child.flags, is_row);
    if grow > Fixed::ZERO {
        constrain_main_style(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            flex_unit * grow,
            main_size,
        )
    } else {
        constrain_main_style(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            natural_main_size_style(
                style,
                child.measured_width(),
                child.measured_height(),
                is_row,
                main_size,
            )
            .unwrap_or(Fixed::ZERO),
            main_size,
        )
    }
}

fn partition_shrink_snapshot(
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    axis: FlexAxis,
    flex_unit: Fixed,
    active_reduction: Fixed,
    active_weight: Fixed,
) -> (Fixed, Fixed) {
    let mut frozen_reduction = Fixed::ZERO;
    let mut next_weight = Fixed::ZERO;
    for child in children {
        let style = styles.style(child.entity);
        if style.position == Position::Absolute {
            continue;
        }
        let (factor, min) = shrink_params_style(
            &style,
            child.flags,
            child.measured_width(),
            child.measured_height(),
            child.min_content_width,
            axis,
        );
        if factor <= Fixed::ZERO {
            continue;
        }
        let base = base_main_size_snapshot(child, &style, axis.is_row, axis.main_size, flex_unit);
        if base <= min {
            continue;
        }
        let weight = base * factor;
        if weight <= Fixed::ZERO {
            continue;
        }
        let reducible = base - min;
        if math::shrink_hits_floor(
            active_reduction.to_bits(),
            active_weight.to_bits(),
            reducible.to_bits(),
            weight.to_bits(),
        ) {
            frozen_reduction += reducible;
        } else {
            next_weight += weight;
        }
    }
    (frozen_reduction, next_weight)
}

fn resolve_shrink_plan_snapshot(
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    axis: FlexAxis,
    flex_unit: Fixed,
    overflow: Fixed,
) -> ShrinkPlan {
    if overflow <= Fixed::ZERO {
        return ShrinkPlan::default();
    }

    let mut active_weight = Fixed::ZERO;
    let mut total_reducible = Fixed::ZERO;
    for child in children {
        let style = styles.style(child.entity);
        if style.position == Position::Absolute {
            continue;
        }
        let (factor, min) = shrink_params_style(
            &style,
            child.flags,
            child.measured_width(),
            child.measured_height(),
            child.min_content_width,
            axis,
        );
        if factor <= Fixed::ZERO {
            continue;
        }
        let base = base_main_size_snapshot(child, &style, axis.is_row, axis.main_size, flex_unit);
        if base <= min {
            continue;
        }
        let weight = base * factor;
        if weight <= Fixed::ZERO {
            continue;
        }
        active_weight += weight;
        total_reducible += base - min;
    }
    if active_weight <= Fixed::ZERO {
        return ShrinkPlan::default();
    }
    if total_reducible <= overflow {
        return ShrinkPlan {
            active_weight: Fixed::ZERO,
            active_reduction: Fixed::ZERO,
            all_frozen: true,
        };
    }

    let mut active_reduction = overflow;
    for _ in 0..children.len() {
        let (frozen_reduction, next_weight) = partition_shrink_snapshot(
            children,
            styles,
            axis,
            flex_unit,
            active_reduction,
            active_weight,
        );
        let next_reduction = (overflow - frozen_reduction).max(Fixed::ZERO);
        if next_weight == active_weight && next_reduction == active_reduction {
            return ShrinkPlan {
                active_weight,
                active_reduction,
                all_frozen: false,
            };
        }
        if next_weight <= Fixed::ZERO || next_reduction <= Fixed::ZERO {
            return ShrinkPlan {
                active_weight: Fixed::ZERO,
                active_reduction: Fixed::ZERO,
                all_frozen: next_weight <= Fixed::ZERO,
            };
        }
        active_weight = next_weight;
        active_reduction = next_reduction;
    }

    ShrinkPlan {
        active_weight,
        active_reduction,
        all_frozen: false,
    }
}

fn resolve_flex_unit_snapshot(
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    is_row: bool,
    main_size: Fixed,
    available: Fixed,
    grow_total: Fixed,
) -> Fixed {
    if grow_total <= Fixed::ZERO {
        return Fixed::ZERO;
    }
    if children.len() <= u64::BITS as usize {
        return resolve_flex_unit_bitmask_snapshot(
            children, styles, is_row, main_size, available, grow_total,
        );
    }
    resolve_flex_unit_large_snapshot(children, styles, is_row, main_size, available, grow_total)
}

fn resolve_flex_unit_bitmask_snapshot(
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    is_row: bool,
    main_size: Fixed,
    available: Fixed,
    grow_total: Fixed,
) -> Fixed {
    let mut frozen = 0u64;
    let mut frozen_total = Fixed::ZERO;
    let mut active_grow = grow_total;
    let mut unit = Fixed::ZERO;

    for _ in 0..children.len() {
        if active_grow <= Fixed::ZERO {
            break;
        }
        unit = (available - frozen_total).max(Fixed::ZERO) / active_grow;
        let mut min_violated = 0u64;
        let mut max_violated = 0u64;
        let mut violation = 0i64;

        for (index, child) in children.iter().enumerate() {
            let bit = 1u64 << index;
            if (frozen & bit) != 0 {
                continue;
            }
            let style = styles.style(child.entity);
            if style.position == Position::Absolute {
                continue;
            }
            let grow = effective_grow_style(&style, child.flags, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds_style(
                &style,
                child.measured_width(),
                child.measured_height(),
                is_row,
                main_size,
            );
            if proposed < min {
                min_violated |= bit;
                violation += i64::from(min.to_bits()) - i64::from(proposed.to_bits());
            } else if let Some(max) = max
                && proposed > max
            {
                max_violated |= bit;
                violation += i64::from(max.to_bits()) - i64::from(proposed.to_bits());
            }
        }

        let to_freeze = math::select_freeze_mask(violation, min_violated, max_violated);
        if to_freeze == 0 {
            break;
        }
        frozen |= to_freeze;
        for (index, child) in children.iter().enumerate() {
            if (to_freeze & (1u64 << index)) == 0 {
                continue;
            }
            let style = styles.style(child.entity);
            let grow = effective_grow_style(&style, child.flags, is_row);
            active_grow -= grow;
            let (min, max) = main_bounds_style(
                &style,
                child.measured_width(),
                child.measured_height(),
                is_row,
                main_size,
            );
            frozen_total += if violation > 0 {
                min
            } else {
                max.unwrap_or(Fixed::ZERO)
            };
        }
    }
    unit
}

#[cold]
fn resolve_flex_unit_large_snapshot(
    children: &[SnapshotNode],
    styles: &impl StyleLookup,
    is_row: bool,
    main_size: Fixed,
    available: Fixed,
    grow_total: Fixed,
) -> Fixed {
    let mut unit = available / grow_total;
    let mut lo = Fixed::ZERO;
    let mut hi: Option<Fixed> = None;

    for _ in 0..children.len().saturating_mul(2).saturating_add(4) {
        let mut total = Fixed::ZERO;
        let mut bounded_total = Fixed::ZERO;
        let mut active_grow = Fixed::ZERO;

        for child in children {
            let style = styles.style(child.entity);
            if style.position == Position::Absolute {
                continue;
            }
            let grow = effective_grow_style(&style, child.flags, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds_style(
                &style,
                child.measured_width(),
                child.measured_height(),
                is_row,
                main_size,
            );
            if proposed < min {
                total += min;
                bounded_total += min;
            } else if let Some(max) = max
                && proposed > max
            {
                total += max;
                bounded_total += max;
            } else {
                total += proposed;
                active_grow += grow;
            }
        }

        if total == available {
            return unit;
        }
        if total < available {
            lo = lo.max(unit);
        } else {
            hi = Some(hi.map_or(unit, |cur| cur.min(unit)));
        }

        let mut next = if active_grow > Fixed::ZERO {
            (available - bounded_total).max(Fixed::ZERO) / active_grow
        } else if total < available {
            let mut next_up: Option<Fixed> = None;
            for child in children {
                let style = styles.style(child.entity);
                if style.position == Position::Absolute {
                    continue;
                }
                let grow = effective_grow_style(&style, child.flags, is_row);
                if grow <= Fixed::ZERO {
                    continue;
                }
                let (min, _) = main_bounds_style(
                    &style,
                    child.measured_width(),
                    child.measured_height(),
                    is_row,
                    main_size,
                );
                if unit * grow < min {
                    let bp = min / grow;
                    let step = if bp > unit {
                        bp
                    } else {
                        Fixed::from_bits(unit.to_bits().saturating_add(1))
                    };
                    next_up = Some(next_up.map_or(step, |cur| cur.min(step)));
                }
            }
            let Some(bp) = next_up else {
                return unit;
            };
            bp
        } else {
            let mut next_down: Option<Fixed> = None;
            for child in children {
                let style = styles.style(child.entity);
                if style.position == Position::Absolute {
                    continue;
                }
                let grow = effective_grow_style(&style, child.flags, is_row);
                if grow <= Fixed::ZERO {
                    continue;
                }
                let (_, max) = main_bounds_style(
                    &style,
                    child.measured_width(),
                    child.measured_height(),
                    is_row,
                    main_size,
                );
                if let Some(max) = max
                    && unit * grow > max
                {
                    let bp = max / grow;
                    let step = if bp < unit {
                        bp
                    } else {
                        Fixed::from_bits(unit.to_bits().saturating_sub(1)).max(Fixed::ZERO)
                    };
                    next_down = Some(next_down.map_or(step, |cur| cur.max(step)));
                }
            }
            let Some(bp) = next_down else {
                return unit;
            };
            bp
        };

        if let Some(upper) = hi {
            if upper.to_bits() <= lo.to_bits() + 1 {
                return lo;
            }
            if next <= lo || next >= upper {
                next = Fixed::from_bits(lo.to_bits() + (upper.to_bits() - lo.to_bits()) / 2);
            }
        } else if next == unit {
            return unit;
        }
        unit = next;
    }
    if hi.is_some() { lo } else { unit }
}

// Keep `flex` import referenced for lint cleanliness across build configs.
const _: () = {
    let _ = flex::static_px as fn(Dimension) -> Fixed;
};
