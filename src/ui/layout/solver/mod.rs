//! Single flat iterative layout solver operating directly on [`SnapshotTree`].
//!
//! Full-tree ([`compute_snapshot_layout`]) and interior-subtree ([`compute_snapshot_subtree`])
//! passes share the exact same sizing, wrapping, safe-area expansion, and display-contour
//! operators via [`LayoutEnv`].

pub(crate) mod absolute;
pub(crate) mod fast_leaf;
pub(crate) mod flex;
pub(crate) mod grid;
pub(crate) mod measure;
pub(crate) mod stack;

use crate::surface::SafeAreaInsets;
use crate::types::{Dimension, Fixed, Rect};

use super::contour::{
    apply_contour_cap_clearance, apply_follow_contour_children, fit_leaf_to_contour,
};
use super::lookup::{LayoutEnv, StyleLookup};
use super::math::{self, AlignMode, JustifyMode};
use super::safe_area::apply_safe_area_expand;
use super::style::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutFlags, LayoutStyle, Position,
};
use super::tree::{SnapshotNode, SnapshotTree};

use absolute::resolve_absolute_box;
use flex::{FlexAxis, LineLayout, layout_line, next_line};
use measure::{measure_snapshot_node, measure_snapshot_subtree, measure_wrapped_cross};
use stack::layout_stack;

pub(crate) use absolute::layout_absolute_snapshot_leaf;
pub(crate) use fast_leaf::{
    solve_fixed_box_intrinsic_snapshot_leaf, solve_fixed_box_snapshot_leaf,
};
pub(crate) use measure::sync_snapshot_leaf_compressible_width;

const MAX_WRAP_PASSES: usize = 4;

/// Compute full-tree layout directly over a flat BFS [`SnapshotTree`].
///
/// Both the bottom-up measure pass (`(0..len).rev()`) and the top-down placement
/// pass (`0..len`) run iteratively in O(1) call-stack space with linear cache-line
/// streaming and zero heap allocations.
pub(crate) fn compute_snapshot_layout(
    tree: &mut SnapshotTree,
    styles: &impl StyleLookup,
    env: LayoutEnv<'_>,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
) {
    if tree.nodes.is_empty() {
        return;
    }
    let len = tree.nodes.len();
    let vp = if env.viewport.w > Fixed::ZERO || env.viewport.h > Fixed::ZERO {
        env.viewport
    } else {
        Rect::new(x, y, avail_w, avail_h)
    };
    let env = LayoutEnv::new(env.safe_area, vp).with_grid(env.grid);
    for pass in 0..MAX_WRAP_PASSES {
        let reset_wrap_hints = pass == 0;
        if let Some(safe) = env.safe_area {
            safe.set_measuring(true);
        }
        for idx in (0..len).rev() {
            measure_snapshot_node(&mut tree.nodes, idx, styles, env.grid, reset_wrap_hints);
        }
        if let Some(safe) = env.safe_area {
            safe.set_measuring(false);
        }
        resolve_snapshot_rect(&mut tree.nodes[0], styles, x, y, avail_w, avail_h, true);
        let mut wrap_changed = false;
        for idx in 0..len {
            wrap_changed |= place_snapshot_node(&mut tree.nodes, idx, styles, env, idx == 0);
        }
        if !wrap_changed {
            break;
        }
    }
}

/// Recompute layout for an interior subtree rooted at `root_idx`.
///
/// Shares [`place_snapshot_node`] with [`compute_snapshot_layout`] so `SafeArea`
/// expansion and `FollowContour` fitting stay consistent whenever `env.safe_area`
/// is provided.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_snapshot_subtree(
    tree: &mut SnapshotTree,
    root_idx: u32,
    styles: &impl StyleLookup,
    env: LayoutEnv<'_>,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
) {
    if root_idx == SnapshotTree::ROOT {
        compute_snapshot_layout(tree, styles, env, x, y, avail_w, avail_h);
        return;
    }
    let root = root_idx as usize;
    if root >= tree.nodes.len() {
        return;
    }
    let vp = if env.viewport.w > Fixed::ZERO || env.viewport.h > Fixed::ZERO {
        env.viewport
    } else {
        Rect::new(x, y, avail_w, avail_h)
    };
    let env = LayoutEnv::new(env.safe_area, vp).with_grid(env.grid);
    for pass in 0..MAX_WRAP_PASSES {
        if let Some(safe) = env.safe_area {
            safe.set_measuring(true);
        }
        measure_snapshot_subtree(&mut tree.nodes, root, styles, env.grid, pass == 0);
        if let Some(safe) = env.safe_area {
            safe.set_measuring(false);
        }
        resolve_snapshot_rect(&mut tree.nodes[root], styles, x, y, avail_w, avail_h, true);
        if !compute_snapshot_subtree_children(&mut tree.nodes, root, styles, env, true) {
            break;
        }
    }
}

/// Execute one top-down placement step on `nodes[idx]`, shared by both full-tree
/// and subtree solvers.
fn place_snapshot_node(
    nodes: &mut [SnapshotNode],
    idx: usize,
    styles: &impl StyleLookup,
    env: LayoutEnv<'_>,
    resolve_self: bool,
) -> bool {
    let mut wrap_changed = false;
    if let Some(safe) = env.safe_area {
        let expand = safe.expand(idx);
        let actual = if expand.is_zero() {
            SafeAreaInsets::ZERO
        } else {
            let stop = safe.expand_stop(idx);
            apply_safe_area_expand(
                &mut nodes[idx],
                expand,
                stop,
                env.viewport.x,
                env.viewport.y,
                env.viewport.w,
                env.viewport.h,
            )
        };
        wrap_changed |= safe.commit_expand(idx, actual);
    }
    if nodes[idx].is_leaf() {
        if let Some(safe) = env.safe_area
            && let (Some(contour), Some(fc)) = (safe.display_contour(), safe.follow_contour(idx))
        {
            fit_leaf_to_contour(&mut nodes[idx], idx, safe, contour, fc, styles);
        }
    } else {
        wrap_changed |= layout_snapshot_children(nodes, idx, styles, env, resolve_self);
    }
    wrap_changed
}

fn compute_snapshot_subtree_children(
    nodes: &mut [SnapshotNode],
    root: usize,
    styles: &impl StyleLookup,
    env: LayoutEnv<'_>,
    resolve_self: bool,
) -> bool {
    let mut wrap_changed = place_snapshot_node(nodes, root, styles, env, resolve_self);
    let root_range = nodes[root].child_range();
    if root_range.is_empty() {
        return wrap_changed;
    }

    const INLINE: usize = 16;
    let mut inline = [0usize; INLINE];
    let mut inline_len = 0usize;
    let mut overflow: alloc::vec::Vec<usize> = alloc::vec::Vec::new();

    for child_idx in root_range.rev() {
        if !nodes[child_idx].is_leaf() || env.safe_area.is_some() {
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
        wrap_changed |= place_snapshot_node(nodes, idx, styles, env, false);
        let range = nodes[idx].child_range();
        for child_idx in range.rev() {
            if !nodes[child_idx].is_leaf() || env.safe_area.is_some() {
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

#[inline]
pub(crate) fn resolve_snapshot_rect(
    node: &mut SnapshotNode,
    styles: &impl StyleLookup,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
    resolve_self: bool,
) {
    let style = styles.style(node.entity);
    let ratio = if resolve_self {
        styles.aspect_ratio(node.entity)
    } else {
        None
    };
    resolve_snapshot_rect_with_style_and_ratio(
        node,
        &style,
        ratio,
        x,
        y,
        avail_w,
        avail_h,
        resolve_self,
    );
}

#[inline]
pub(super) fn resolve_snapshot_rect_with_style(
    node: &mut SnapshotNode,
    style: &LayoutStyle,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
    resolve_self: bool,
) {
    resolve_snapshot_rect_with_style_and_ratio(
        node,
        style,
        None,
        x,
        y,
        avail_w,
        avail_h,
        resolve_self,
    );
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn resolve_snapshot_rect_with_style_and_ratio(
    node: &mut SnapshotNode,
    style: &LayoutStyle,
    aspect_ratio: Option<Fixed>,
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
    let raw_w = constrain_size(
        natural_w,
        style.min_width,
        style.max_width,
        avail_w,
        min_max_w_hint,
    );
    let raw_h = constrain_size(
        natural_h,
        style.min_height,
        style.max_height,
        avail_h,
        min_max_h_hint,
    );
    let (w, h) = if resolve_self && aspect_ratio.is_some() {
        apply_aspect_ratio(
            aspect_ratio,
            style,
            raw_w,
            raw_h,
            style.width != Dimension::Auto,
            style.height != Dimension::Auto,
            avail_w,
            avail_h,
            min_max_w_hint,
            min_max_h_hint,
        )
    } else {
        (raw_w, raw_h)
    };
    node.rect = Rect { x, y, w, h };
}

pub(crate) fn layout_snapshot_children(
    nodes: &mut [SnapshotNode],
    idx: usize,
    styles: &impl StyleLookup,
    env: LayoutEnv<'_>,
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
    let contour_env = env.safe_area.and_then(|safe| {
        safe.display_contour()
            .zip(safe.follow_contour(idx))
            .map(|cf| (safe, cf))
    });

    for child in children.iter_mut() {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            let (abs_x, abs_y, abs_w, abs_h) = resolve_absolute_box(
                &child_style,
                styles.aspect_ratio(child.entity),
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

    if let Some((grid_world, driver)) = env.grid
        && let Some(grid_wrap_changed) = (driver.layout_children)(
            grid_world,
            node,
            children,
            &node_style,
            node_insets,
            styles,
            env,
            idx,
            resolve_self,
        )
    {
        return grid_wrap_changed;
    }

    if node_style.direction == FlexDirection::Stack {
        layout_stack(
            children,
            styles,
            inner,
            node_style.justify,
            node_style.align,
            node.flags.contains(LayoutFlags::SCROLLS_X),
        );
        if let Some((safe, (contour, fc))) = contour_env {
            apply_follow_contour_children(
                children,
                idx,
                FlexDirection::Stack,
                fc,
                contour,
                safe,
                styles,
            );
        }
        return false;
    }

    if let Some((safe, contour_fc)) = contour_env {
        apply_contour_cap_clearance(
            &mut inner,
            children,
            styles,
            safe,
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
            let ref_w =
                static_outer_extent(node_style.width, node_style.min_width, node_style.max_width);
            let ref_h = static_outer_extent(
                node_style.height,
                node_style.min_height,
                node_style.max_height,
            );
            let pad_cross = if is_row {
                SnapshotNode::resolved_inset_y(node_style.padding, node_insets, ref_h)
            } else {
                SnapshotNode::resolved_inset_x(node_style.padding, node_insets, ref_w)
            };
            let prev_hint = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
                Some(node.wrap_main_size)
            } else {
                static_wrap_main_bound(&node_style, node_insets, is_row)
            };
            if prev_hint != Some(main_size) {
                let expected_cross =
                    measure_wrapped_cross(&node_style, children, styles, is_row, main_size)
                        + pad_cross;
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
        align: node_style.align,
    };
    let mut line_cursor = 0usize;
    let mut line_count = 0usize;
    while let Some(line) = next_line(children, styles, line_cursor, axis) {
        line_count += 1;
        line_cursor = line.end;
    }
    if line_count == 0 {
        return wrap_changed;
    }

    line_cursor = 0;
    let mut cross_offset = Fixed::ZERO;
    while let Some(line) = next_line(children, styles, line_cursor, axis) {
        let line_cross = if axis.should_wrap && line_count > 1 {
            line.natural_cross
        } else {
            cross_size
        };
        layout_line(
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
    if let Some((safe, (contour, fc))) = contour_env {
        apply_follow_contour_children(
            children,
            idx,
            node_style.direction,
            fc,
            contour,
            safe,
            styles,
        );
    }
    wrap_changed
}

// ---------------------------------------------------------------------------
// Shared pure sizing, alignment, and constraint kernels
// ---------------------------------------------------------------------------

/// Derive one `Dimension::Auto` axis from the other definite axis using pure Q24.8
/// fixed-point arithmetic (`height = width / ratio` or `width = height * ratio`).
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn apply_aspect_ratio(
    ratio: Option<Fixed>,
    style: &LayoutStyle,
    w: Fixed,
    h: Fixed,
    w_definite: bool,
    h_definite: bool,
    avail_w: Fixed,
    avail_h: Fixed,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
) -> (Fixed, Fixed) {
    let Some(r) = ratio else {
        return (w, h);
    };
    if r.to_bits() <= 0 {
        return (w, h);
    }
    if w_definite && !h_definite && style.height == Dimension::Auto {
        let derived_h = (w / r).max(Fixed::ZERO);
        let final_h = constrain_size(
            derived_h,
            style.min_height,
            style.max_height,
            avail_h,
            measured_h,
        );
        (w, final_h)
    } else if h_definite && !w_definite && style.width == Dimension::Auto {
        let derived_w = (h * r).max(Fixed::ZERO);
        let final_w = constrain_size(
            derived_w,
            style.min_width,
            style.max_width,
            avail_w,
            measured_w,
        );
        (final_w, h)
    } else {
        (w, h)
    }
}

#[inline]
pub(crate) fn static_outer_extent(
    dim: Dimension,
    min_dim: Dimension,
    max_dim: Dimension,
) -> Option<Fixed> {
    match dim {
        Dimension::Px(v) => {
            let min_v = static_min_bound(min_dim, None);
            let max_v = match max_dim {
                Dimension::Px(m) => m.max(min_v),
                _ => Fixed::MAX,
            };
            Some(v.min(max_v).max(min_v))
        }
        _ => None,
    }
}

pub(crate) fn static_wrap_main_bound(
    style: &LayoutStyle,
    insets: super::tree::LayoutInsets,
    is_row: bool,
) -> Option<Fixed> {
    let (main_dim, min_dim, max_dim) = if is_row {
        (style.width, style.min_width, style.max_width)
    } else {
        (style.height, style.min_height, style.max_height)
    };
    let outer = match (main_dim, max_dim) {
        (Dimension::Px(v), _) => {
            let min_v = static_min_bound(min_dim, None);
            let max_v = match max_dim {
                Dimension::Px(m) => m.max(min_v),
                _ => Fixed::MAX,
            };
            v.min(max_v).max(min_v)
        }
        (_, Dimension::Px(m)) => m.max(static_min_bound(min_dim, None)),
        _ => return None,
    };
    let pad_main = if is_row {
        SnapshotNode::resolved_inset_x(style.padding, insets, Some(outer))
    } else {
        SnapshotNode::resolved_inset_y(style.padding, insets, Some(outer))
    };
    Some((outer - pad_main).max(Fixed::ZERO))
}

#[inline]
pub(crate) fn compute_compressible_width_leaf(
    style: &LayoutStyle,
    flags: LayoutFlags,
    intrinsic_w: Option<Fixed>,
) -> (bool, Fixed) {
    if flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
        && style.width == Dimension::Auto
        && let Some(intrinsic_w) = intrinsic_w
    {
        let preferred_w = static_child_extent(
            style.width,
            style.min_width,
            style.max_width,
            Some(intrinsic_w),
        );
        let floor_w = static_min_bound(style.min_width, Some(intrinsic_w));
        if floor_w < preferred_w {
            return (true, floor_w);
        }
    }
    (false, Fixed::ZERO)
}

#[inline]
pub(crate) fn clamp_compressible_width(
    flags: LayoutFlags,
    min_content_width: Fixed,
    natural_w: Fixed,
    avail_w: Fixed,
) -> Fixed {
    if flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH) {
        let floor = min_content_width.min(natural_w);
        natural_w.min(avail_w.max(floor))
    } else {
        natural_w
    }
}

pub(crate) fn child_measured_cross_for_wrap(
    style: &LayoutStyle,
    flags: LayoutFlags,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    is_row: bool,
) -> Fixed {
    if is_row {
        let child_flex_y =
            style.height == Dimension::Auto && flags.contains(LayoutFlags::FLEX_HEIGHT);
        if child_flex_y {
            static_min_bound(style.min_height, measured_h)
        } else {
            static_child_extent(style.height, style.min_height, style.max_height, measured_h)
        }
    } else {
        let child_flex_x =
            style.width == Dimension::Auto && flags.contains(LayoutFlags::FLEX_WIDTH);
        if child_flex_x {
            static_min_bound(style.min_width, measured_w)
        } else {
            static_child_extent(style.width, style.min_width, style.max_width, measured_w)
        }
    }
}

#[inline]
pub(crate) fn static_px(dim: Dimension) -> Fixed {
    match dim {
        Dimension::Px(v) => v.max(Fixed::ZERO),
        _ => Fixed::ZERO,
    }
}

#[inline]
pub(crate) fn static_min_bound(min: Dimension, measured: Option<Fixed>) -> Fixed {
    match min {
        Dimension::Px(v) => v.max(Fixed::ZERO),
        Dimension::Content => measured.unwrap_or(Fixed::ZERO).max(Fixed::ZERO),
        Dimension::Auto | Dimension::Percent(_) | Dimension::Em(_) => Fixed::ZERO,
    }
}

#[inline]
pub(crate) fn static_child_extent(
    dim: Dimension,
    min: Dimension,
    max: Dimension,
    measured: Option<Fixed>,
) -> Fixed {
    let base = match dim {
        Dimension::Px(v) => v,
        Dimension::Auto | Dimension::Content => measured.unwrap_or(Fixed::ZERO),
        Dimension::Percent(_) | Dimension::Em(_) => Fixed::ZERO,
    };
    let min_v = static_min_bound(min, measured);
    let max_v = match max {
        Dimension::Px(v) => Some(v.max(min_v)),
        Dimension::Content => measured.map(|v| v.max(min_v)),
        Dimension::Auto | Dimension::Percent(_) | Dimension::Em(_) => None,
    };
    base.min(max_v.unwrap_or(Fixed::MAX)).max(min_v)
}

#[inline]
pub(crate) fn align_offset(align: AlignItems, line_cross: Fixed, item_cross: Fixed) -> Fixed {
    let mode = match align {
        AlignItems::FlexStart => AlignMode::FlexStart,
        AlignItems::FlexEnd => AlignMode::FlexEnd,
        AlignItems::Center => AlignMode::Center,
        AlignItems::Stretch => AlignMode::Stretch,
    };
    Fixed::from_bits(math::align_offset_bits(
        mode,
        line_cross.to_bits(),
        item_cross.to_bits(),
    ))
}

#[inline]
pub(crate) fn justify_spacing(
    justify: JustifyContent,
    free_space: Fixed,
    item_count: usize,
) -> (Fixed, Fixed) {
    let mode = match justify {
        JustifyContent::FlexStart => JustifyMode::FlexStart,
        JustifyContent::FlexEnd => JustifyMode::FlexEnd,
        JustifyContent::Center => JustifyMode::Center,
        JustifyContent::SpaceBetween => JustifyMode::SpaceBetween,
        JustifyContent::SpaceAround => JustifyMode::SpaceAround,
        JustifyContent::SpaceEvenly => JustifyMode::SpaceEvenly,
    };
    let (offset_bits, gap_bits) =
        math::justify_spacing_bits(mode, free_space.max(Fixed::ZERO).to_bits(), item_count);
    (Fixed::from_bits(offset_bits), Fixed::from_bits(gap_bits))
}

#[inline]
pub(crate) fn effective_grow(style: &LayoutStyle, flags: LayoutFlags, is_row: bool) -> Fixed {
    let dimension = if is_row { style.width } else { style.height };
    if dimension != Dimension::Auto {
        return Fixed::ZERO;
    }
    if style.grow > Fixed::ZERO {
        return style.grow;
    }
    let propagated = if is_row {
        flags.contains(LayoutFlags::FLEX_WIDTH)
    } else {
        flags.contains(LayoutFlags::FLEX_HEIGHT)
    };
    if propagated { Fixed::ONE } else { Fixed::ZERO }
}

#[inline]
pub(crate) fn natural_main_size(
    style: &LayoutStyle,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    is_row: bool,
    main_size: Fixed,
) -> Option<Fixed> {
    let (dimension, measured) = if is_row {
        (style.width, measured_w)
    } else {
        (style.height, measured_h)
    };
    resolve_dimension(dimension, main_size, measured)
}

#[inline]
pub(crate) fn constrain_main(
    style: &LayoutStyle,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    is_row: bool,
    size: Fixed,
    parent: Fixed,
) -> Fixed {
    let (min, max, measured) = if is_row {
        (style.min_width, style.max_width, measured_w)
    } else {
        (style.min_height, style.max_height, measured_h)
    };
    constrain_size(size, min, max, parent, measured)
}

#[inline]
pub(crate) fn main_bounds(
    style: &LayoutStyle,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    is_row: bool,
    parent: Fixed,
) -> (Fixed, Option<Fixed>) {
    let (min, max, measured) = if is_row {
        (style.min_width, style.max_width, measured_w)
    } else {
        (style.min_height, style.max_height, measured_h)
    };
    constraint_bounds(min, max, parent, measured)
}

#[inline]
pub(crate) fn constrain_size(
    size: Fixed,
    min: Dimension,
    max: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> Fixed {
    let min_bits = resolve_constraint(min, parent, intrinsic).map(Fixed::to_bits);
    let max_bits = resolve_constraint(max, parent, intrinsic).map(Fixed::to_bits);
    Fixed::from_bits(math::constrain_bits(size.to_bits(), min_bits, max_bits))
}

#[inline]
pub(crate) fn constraint_bounds(
    min: Dimension,
    max: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> (Fixed, Option<Fixed>) {
    let min_bits = resolve_constraint(min, parent, intrinsic).map(Fixed::to_bits);
    let max_bits = resolve_constraint(max, parent, intrinsic).map(Fixed::to_bits);
    let (min_v, max_v) = math::constrain_bounds_bits(min_bits, max_bits);
    (Fixed::from_bits(min_v), max_v.map(Fixed::from_bits))
}

#[inline]
fn resolve_constraint(
    dimension: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> Option<Fixed> {
    match dimension {
        Dimension::Auto | Dimension::Em(_) => None,
        Dimension::Content => intrinsic,
        Dimension::Px(_) | Dimension::Percent(_) => dimension.resolve(parent),
    }
}

#[inline]
pub(crate) fn resolve_dimension(
    dimension: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> Option<Fixed> {
    match dimension {
        Dimension::Content => Some(intrinsic.unwrap_or(Fixed::ZERO)),
        Dimension::Auto | Dimension::Em(_) => intrinsic,
        Dimension::Px(_) | Dimension::Percent(_) => dimension.resolve(parent),
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/ui/layout/flex.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../../proofs/kani/ui/layout/flex.rs"]
mod kani_proofs;
