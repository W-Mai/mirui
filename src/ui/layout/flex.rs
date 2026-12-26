use crate::types::{Dimension, Fixed, Rect};

use super::math::{self, AlignMode, JustifyMode};
use super::node::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutFlags, LayoutNode, LayoutStyle,
    Position,
};

/// Recompute a single non-intrinsic flow leaf's rectangle inside an already
/// laid-out fixed-box container without traversing siblings or ancestors.
///
/// Returns `Some(new_rect)` only when changing the leaf from its current style
/// to `next_style` is guaranteed to leave the parent's bounds and every sibling
/// unchanged and match `compute_layout` bit-for-bit.
#[cfg(any(test, kani))]
pub(crate) fn solve_fixed_box_leaf(
    parent: &LayoutNode,
    child_index: usize,
    next_style: LayoutStyle,
) -> Option<Rect> {
    let child = parent.children.get(child_index)?;
    if !child.children.is_empty()
        || child.intrinsic_width().is_some()
        || child.intrinsic_height().is_some()
        || child.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
        || parent.flags.contains(LayoutFlags::SCROLLS_X)
    {
        return None;
    }
    if !fixed_box_parent_eligible(&parent.style)
        || child.style.position != Position::Flex
        || !fixed_box_leaf_style_eligible(&next_style)
    {
        return None;
    }

    let mut flow_count = 0usize;
    let mut last_flow_index = 0usize;
    if matches!(
        parent.style.direction,
        FlexDirection::Row | FlexDirection::Column
    ) {
        if parent.style.wrap != FlexWrap::NoWrap
            || child.style.grow != Fixed::ZERO
            || child.style.shrink != Fixed::ZERO
            || next_style.grow != Fixed::ZERO
            || next_style.shrink != Fixed::ZERO
        {
            return None;
        }
        for (idx, sibling) in parent.children.iter().enumerate() {
            if sibling.style.position == Position::Absolute {
                continue;
            }
            flow_count += 1;
            last_flow_index = idx;
            if idx != child_index
                && (sibling.style.grow != Fixed::ZERO
                    || sibling.style.shrink != Fixed::ZERO
                    || sibling.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH))
            {
                return None;
            }
        }
    }

    compute_fixed_box_leaf_rect(
        &parent.style,
        parent.content_rect(),
        child.rect,
        &next_style,
        flow_count,
        child_index,
        last_flow_index,
    )
}

#[inline]
pub(super) fn fixed_box_parent_eligible(parent_style: &LayoutStyle) -> bool {
    let is_fixed_dim = |d: Dimension| matches!(d, Dimension::Px(_) | Dimension::Percent(_));
    is_fixed_dim(parent_style.width)
        && is_fixed_dim(parent_style.height)
        && parent_style.min_width != Dimension::Content
        && parent_style.max_width != Dimension::Content
        && parent_style.min_height != Dimension::Content
        && parent_style.max_height != Dimension::Content
}

#[inline]
pub(super) fn fixed_box_leaf_style_eligible(next_style: &LayoutStyle) -> bool {
    next_style.position == Position::Flex
        && next_style.min_width != Dimension::Content
        && next_style.max_width != Dimension::Content
        && next_style.min_height != Dimension::Content
        && next_style.max_height != Dimension::Content
        && !next_style.has_em()
}

pub(super) fn compute_fixed_box_leaf_rect(
    parent_style: &LayoutStyle,
    inner: Rect,
    child_rect: Rect,
    next_style: &LayoutStyle,
    flow_count: usize,
    child_index: usize,
    last_flow_index: usize,
) -> Option<Rect> {
    let (x, y, w, h) = match parent_style.direction {
        FlexDirection::Stack => {
            if next_style.width == Dimension::Content || next_style.height == Dimension::Content {
                return None;
            }
            let natural_w = resolve_dimension(next_style.width, inner.w, None).unwrap_or(inner.w);
            let natural_h = resolve_dimension(next_style.height, inner.h, None).unwrap_or(inner.h);
            let child_w = constrain_size(
                natural_w,
                next_style.min_width,
                next_style.max_width,
                inner.w,
                None,
            );
            let child_h = constrain_size(
                natural_h,
                next_style.min_height,
                next_style.max_height,
                inner.h,
                None,
            );
            let offset_x = match parent_style.justify {
                JustifyContent::Center => (inner.w - child_w) / 2,
                JustifyContent::FlexEnd => inner.w - child_w,
                JustifyContent::FlexStart
                | JustifyContent::SpaceBetween
                | JustifyContent::SpaceAround
                | JustifyContent::SpaceEvenly => Fixed::ZERO,
            };
            let offset_y = match parent_style.align {
                AlignItems::Center => (inner.h - child_h) / 2,
                AlignItems::FlexEnd => inner.h - child_h,
                AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
            };
            (inner.x + offset_x, inner.y + offset_y, child_w, child_h)
        }
        FlexDirection::Row | FlexDirection::Column => {
            if flow_count > 1
                && (child_index != last_flow_index
                    || parent_style.justify != JustifyContent::FlexStart)
            {
                return None;
            }
            let is_row = parent_style.direction == FlexDirection::Row;
            let (main_size, cross_size) = if is_row {
                (inner.w, inner.h)
            } else {
                (inner.h, inner.w)
            };
            let (main_dim, min_main, max_main, cross_dim, min_cross, max_cross) = if is_row {
                (
                    next_style.width,
                    next_style.min_width,
                    next_style.max_width,
                    next_style.height,
                    next_style.min_height,
                    next_style.max_height,
                )
            } else {
                (
                    next_style.height,
                    next_style.min_height,
                    next_style.max_height,
                    next_style.width,
                    next_style.min_width,
                    next_style.max_width,
                )
            };
            let natural_main = resolve_dimension(main_dim, main_size, None).unwrap_or(Fixed::ZERO);
            let main = constrain_size(natural_main, min_main, max_main, main_size, None);
            let natural_cross =
                if cross_dim == Dimension::Auto && parent_style.align == AlignItems::Stretch {
                    cross_size
                } else {
                    resolve_dimension(cross_dim, cross_size, None).unwrap_or(cross_size)
                };
            let cross = constrain_size(natural_cross, min_cross, max_cross, cross_size, None);
            let item_cross_offset = match parent_style.align {
                AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
                AlignItems::FlexEnd => cross_size - cross,
                AlignItems::Center => (cross_size - cross) / 2,
            };
            if flow_count == 1 {
                let free_space = (main_size - main).max(Fixed::ZERO);
                let (offset, _) = justify_spacing(parent_style.justify, free_space, 1);
                if is_row {
                    (inner.x + offset, inner.y + item_cross_offset, main, cross)
                } else {
                    (inner.x + item_cross_offset, inner.y + offset, cross, main)
                }
            } else if is_row {
                (child_rect.x, inner.y + item_cross_offset, main, cross)
            } else {
                (inner.x + item_cross_offset, child_rect.y, cross, main)
            }
        }
    };
    let final_w = constrain_size(w, next_style.min_width, next_style.max_width, w, None);
    let final_h = constrain_size(h, next_style.min_height, next_style.max_height, h, None);
    Some(Rect {
        x,
        y,
        w: final_w,
        h: final_h,
    })
}

/// Compute `(compressible, min_content_width)` for a leaf node, matching `measure_node` bit-for-bit.
#[inline]
pub(super) fn compute_compressible_width_leaf(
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

/// Recompute a single intrinsic-sized flow leaf's rectangle inside an already
/// laid-out fixed-box single-flow-child container without traversing the tree.
///
/// Returns `Some(new_rect)` only when updating the leaf's intrinsic dimensions
/// to `(intrinsic_w, intrinsic_h)` is guaranteed to leave the parent's bounds
/// unchanged, match `compute_layout` bit-for-bit, and (when `depends_w`) avoid
/// width clamping that would invalidate the unconstrained measurement.
#[cfg(test)]
pub(crate) fn solve_fixed_box_intrinsic_leaf(
    parent: &LayoutNode,
    child_index: usize,
    intrinsic_w: Fixed,
    intrinsic_h: Fixed,
    depends_w: bool,
) -> Option<Rect> {
    let child = parent.children.get(child_index)?;
    if !child.children.is_empty() || parent.flags.contains(LayoutFlags::SCROLLS_X) {
        return None;
    }
    if !fixed_box_parent_eligible(&parent.style) || parent.style.wrap != FlexWrap::NoWrap {
        return None;
    }
    let style = child.style;
    if style.position != Position::Flex || style.grow != Fixed::ZERO || style.shrink != Fixed::ZERO
    {
        return None;
    }
    let mut flow_count = 0usize;
    for sibling in &parent.children {
        if sibling.style.position != Position::Absolute {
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
        &parent.style,
        parent.content_rect(),
        &style,
        child.intrinsic_width(),
        intrinsic_w,
        intrinsic_h,
        depends_w,
    )
}

pub(super) fn compute_fixed_box_intrinsic_leaf_rect(
    parent_style: &LayoutStyle,
    inner: Rect,
    style: &LayoutStyle,
    existing_intrinsic_w: Option<Fixed>,
    intrinsic_w: Fixed,
    intrinsic_h: Fixed,
    depends_w: bool,
) -> Option<Rect> {
    if depends_w && intrinsic_w > inner.w {
        return None;
    }
    let w_hint = if depends_w {
        Some(intrinsic_w)
    } else {
        existing_intrinsic_w
    };
    let h_hint = Some(intrinsic_h);

    let (x, y, w, h) = match parent_style.direction {
        FlexDirection::Stack => {
            let fill_x =
                style.width == Dimension::Auto && parent_style.align == AlignItems::Stretch;
            let fill_y =
                style.height == Dimension::Auto && parent_style.align == AlignItems::Stretch;
            let natural_w = if fill_x {
                inner.w
            } else {
                resolve_dimension(style.width, inner.w, w_hint).unwrap_or(inner.w)
            };
            let natural_h = if fill_y {
                inner.h
            } else {
                resolve_dimension(style.height, inner.h, h_hint).unwrap_or(inner.h)
            };
            let child_w =
                constrain_size(natural_w, style.min_width, style.max_width, inner.w, w_hint);
            let child_h = constrain_size(
                natural_h,
                style.min_height,
                style.max_height,
                inner.h,
                h_hint,
            );
            let offset_x = match parent_style.justify {
                JustifyContent::Center => (inner.w - child_w) / 2,
                JustifyContent::FlexEnd => inner.w - child_w,
                JustifyContent::FlexStart
                | JustifyContent::SpaceBetween
                | JustifyContent::SpaceAround
                | JustifyContent::SpaceEvenly => Fixed::ZERO,
            };
            let offset_y = match parent_style.align {
                AlignItems::Center => (inner.h - child_h) / 2,
                AlignItems::FlexEnd => inner.h - child_h,
                AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
            };
            (inner.x + offset_x, inner.y + offset_y, child_w, child_h)
        }
        FlexDirection::Row | FlexDirection::Column => {
            let is_row = parent_style.direction == FlexDirection::Row;
            let (main_size, cross_size) = if is_row {
                (inner.w, inner.h)
            } else {
                (inner.h, inner.w)
            };
            let (
                main_dim,
                min_main,
                max_main,
                main_hint,
                cross_dim,
                min_cross,
                max_cross,
                cross_hint,
            ) = if is_row {
                (
                    style.width,
                    style.min_width,
                    style.max_width,
                    w_hint,
                    style.height,
                    style.min_height,
                    style.max_height,
                    h_hint,
                )
            } else {
                (
                    style.height,
                    style.min_height,
                    style.max_height,
                    h_hint,
                    style.width,
                    style.min_width,
                    style.max_width,
                    w_hint,
                )
            };
            let natural_main =
                resolve_dimension(main_dim, main_size, main_hint).unwrap_or(Fixed::ZERO);
            let main = constrain_size(natural_main, min_main, max_main, main_size, main_hint);
            let stretch_cross =
                cross_dim == Dimension::Auto && parent_style.align == AlignItems::Stretch;
            let natural_cross = if stretch_cross {
                cross_size
            } else {
                resolve_dimension(cross_dim, cross_size, cross_hint).unwrap_or(cross_size)
            };
            let cross = constrain_size(natural_cross, min_cross, max_cross, cross_size, cross_hint);
            let free_space = (main_size - main).max(Fixed::ZERO);
            let (offset, _) = justify_spacing(parent_style.justify, free_space, 1);
            let item_cross_offset = align_offset(parent_style.align, cross_size, cross);
            if is_row {
                (inner.x + offset, inner.y + item_cross_offset, main, cross)
            } else {
                (inner.x + item_cross_offset, inner.y + offset, cross, main)
            }
        }
    };
    let final_w = constrain_size(w, style.min_width, style.max_width, w, w_hint);
    let final_h = constrain_size(h, style.min_height, style.max_height, h, h_hint);
    if depends_w && final_w < intrinsic_w {
        return None;
    }
    Some(Rect {
        x,
        y,
        w: final_w,
        h: final_h,
    })
}

pub fn compute_layout(node: &mut LayoutNode, x: Fixed, y: Fixed, avail_w: Fixed, avail_h: Fixed) {
    const MAX_WRAP_PASSES: usize = 4;
    for pass in 0..MAX_WRAP_PASSES {
        measure_node(node, pass == 0);
        if !compute_node(node, x, y, avail_w, avail_h, true) {
            break;
        }
    }
}

pub(super) fn measure_node(node: &mut LayoutNode, reset_wrap_hints: bool) {
    node.clear_content_measure();
    node.min_content_width = Fixed::ZERO;
    node.flags.set(LayoutFlags::FLEX_WIDTH, false);
    node.flags.set(LayoutFlags::FLEX_HEIGHT, false);
    if reset_wrap_hints {
        node.flags.set(LayoutFlags::HAS_WRAP_MAIN, false);
        node.wrap_main_size = Fixed::ZERO;
    }

    if node.children.is_empty() {
        let (compressible, floor_w) =
            compute_compressible_width_leaf(&node.style, node.flags, node.intrinsic_width());
        node.min_content_width = floor_w;
        node.flags
            .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
        return;
    }

    for child in &mut node.children {
        measure_node(child, reset_wrap_hints);
    }

    let dir = node.style.direction;
    let is_wrap = node.style.wrap == FlexWrap::Wrap;
    let scrolls_x = node.flags.contains(LayoutFlags::SCROLLS_X);
    let mut flow_count = 0usize;
    let mut inner_w = Fixed::ZERO;
    let mut min_inner_w = Fixed::ZERO;
    let mut inner_h = Fixed::ZERO;
    let mut any_flex_x = false;
    let mut any_flex_y = false;

    for child in &node.children {
        if child.style.position == Position::Absolute {
            continue;
        }
        flow_count += 1;

        let child_flex_x = child.style.width == Dimension::Auto
            && (child.flags.contains(LayoutFlags::FLEX_WIDTH)
                || (dir == FlexDirection::Row && child.style.grow > Fixed::ZERO));
        let child_flex_y = child.style.height == Dimension::Auto
            && (child.flags.contains(LayoutFlags::FLEX_HEIGHT)
                || (dir == FlexDirection::Column && child.style.grow > Fixed::ZERO));

        any_flex_x |= child_flex_x;
        any_flex_y |= child_flex_y;

        let child_w = if child_flex_x {
            static_min_bound(child.style.min_width, child.measured_width())
        } else {
            static_child_extent(
                child.style.width,
                child.style.min_width,
                child.style.max_width,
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
            static_min_bound(child.style.min_height, child.measured_height())
        } else {
            static_child_extent(
                child.style.height,
                child.style.min_height,
                child.style.max_height,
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
                if let Dimension::Px(gap) = node.style.column_gap {
                    let gap_w = gap.max(Fixed::ZERO) * gaps;
                    inner_w += gap_w;
                    if !is_wrap {
                        min_inner_w += gap_w;
                    }
                }
            }
            FlexDirection::Column => {
                if let Dimension::Px(gap) = node.style.row_gap {
                    inner_h += gap.max(Fixed::ZERO) * gaps;
                }
            }
            FlexDirection::Stack => {}
        }
    }

    let pad_x = node.static_inset_x();
    let pad_y = node.static_inset_y();

    if is_wrap && matches!(dir, FlexDirection::Row | FlexDirection::Column) {
        let is_row = dir == FlexDirection::Row;
        let known_main = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
            Some(node.wrap_main_size)
        } else {
            static_wrap_main_bound(node, is_row, if is_row { pad_x } else { pad_y })
        };
        if let Some(main_size) = known_main {
            let wrapped_cross = measure_wrapped_cross(node, is_row, main_size);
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
    let flex_width = node.style.width == Dimension::Auto && any_flex_x;
    let flex_height = node.style.height == Dimension::Auto && any_flex_y;
    node.flags.set(LayoutFlags::FLEX_WIDTH, flex_width);
    node.flags.set(LayoutFlags::FLEX_HEIGHT, flex_height);

    let mut compressible = false;
    if node.style.width == Dimension::Auto
        && !flex_width
        && !scrolls_x
        && let Some(measured_w) = node.measured_width()
    {
        let preferred_w = static_child_extent(
            node.style.width,
            node.style.min_width,
            node.style.max_width,
            Some(measured_w),
        );
        let floor_w =
            (min_inner_w + pad_x).max(static_min_bound(node.style.min_width, Some(measured_w)));
        if floor_w < preferred_w {
            compressible = true;
            node.min_content_width = floor_w;
        }
    }
    node.flags
        .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
}

fn static_wrap_main_bound(node: &LayoutNode, is_row: bool, pad_main: Fixed) -> Option<Fixed> {
    static_wrap_main_bound_style(&node.style, is_row, pad_main)
}

pub(super) fn static_wrap_main_bound_style(
    style: &LayoutStyle,
    is_row: bool,
    pad_main: Fixed,
) -> Option<Fixed> {
    let (pad_start, pad_end, main_dim, min_dim, max_dim) = if is_row {
        (
            style.padding.left,
            style.padding.right,
            style.width,
            style.min_width,
            style.max_width,
        )
    } else {
        (
            style.padding.top,
            style.padding.bottom,
            style.height,
            style.min_height,
            style.max_height,
        )
    };
    if matches!(pad_start, Dimension::Percent(_)) || matches!(pad_end, Dimension::Percent(_)) {
        return None;
    }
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
    Some((outer - pad_main).max(Fixed::ZERO))
}

/// Single-pass zero-alloc line packing for a `FlexWrap::Wrap` container at a
/// known inner main-axis size, returning its wrapped cross-axis inner extent.
fn measure_wrapped_cross(node: &LayoutNode, is_row: bool, main_size: Fixed) -> Fixed {
    let main_gap = if is_row {
        node.style.column_gap.resolve(main_size)
    } else {
        node.style.row_gap.resolve(main_size)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);
    let cross_gap = static_px(if is_row {
        node.style.row_gap
    } else {
        node.style.column_gap
    });

    let mut total_cross = Fixed::ZERO;
    let mut line_count = 0usize;
    let mut used_main = Fixed::ZERO;
    let mut line_cross = Fixed::ZERO;
    let mut item_count = 0usize;

    for child in &node.children {
        if child.style.position == Position::Absolute {
            continue;
        }
        let basis = wrap_basis_main(child, is_row, main_size);
        let candidate = if item_count == 0 {
            basis
        } else {
            used_main + main_gap + basis
        };
        if item_count > 0 && candidate > main_size {
            total_cross += line_cross;
            line_count += 1;
            used_main = basis;
            line_cross = child_measured_cross_for_wrap(child, is_row);
            item_count = 1;
        } else {
            used_main = candidate;
            line_cross = line_cross.max(child_measured_cross_for_wrap(child, is_row));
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

fn child_measured_cross_for_wrap(child: &LayoutNode, is_row: bool) -> Fixed {
    child_measured_cross_for_wrap_style(
        &child.style,
        child.flags,
        child.measured_width(),
        child.measured_height(),
        is_row,
    )
}

pub(super) fn child_measured_cross_for_wrap_style(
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

pub(super) fn static_px(dim: Dimension) -> Fixed {
    match dim {
        Dimension::Px(v) => v.max(Fixed::ZERO),
        _ => Fixed::ZERO,
    }
}

pub(super) fn static_min_bound(min: Dimension, measured: Option<Fixed>) -> Fixed {
    match min {
        Dimension::Px(v) => v.max(Fixed::ZERO),
        Dimension::Content => measured.unwrap_or(Fixed::ZERO).max(Fixed::ZERO),
        Dimension::Auto | Dimension::Percent(_) | Dimension::Em(_) => Fixed::ZERO,
    }
}

pub(super) fn static_child_extent(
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

fn compute_node(
    node: &mut LayoutNode,
    x: Fixed,
    y: Fixed,
    avail_w: Fixed,
    avail_h: Fixed,
    resolve_self: bool,
) -> bool {
    let (natural_w, min_max_w_hint) = if resolve_self {
        let content_hint = node.measured_width();
        let natural_hint = if node.style.width == Dimension::Content {
            content_hint
        } else {
            node.intrinsic_width()
        };
        (
            resolve_dimension(node.style.width, avail_w, natural_hint).unwrap_or(avail_w),
            content_hint,
        )
    } else {
        (avail_w, node.intrinsic_width())
    };
    let (natural_h, min_max_h_hint) = if resolve_self {
        let content_hint = node.measured_height();
        let natural_hint = if node.style.height == Dimension::Content {
            content_hint
        } else {
            node.intrinsic_height()
        };
        (
            resolve_dimension(node.style.height, avail_h, natural_hint).unwrap_or(avail_h),
            content_hint,
        )
    } else {
        (avail_h, node.intrinsic_height())
    };
    let w = constrain_size(
        natural_w,
        node.style.min_width,
        node.style.max_width,
        avail_w,
        min_max_w_hint,
    );
    let h = constrain_size(
        natural_h,
        node.style.min_height,
        node.style.max_height,
        avail_h,
        min_max_h_hint,
    );

    node.rect = Rect { x, y, w, h };

    if node.children.is_empty() {
        return false;
    }

    let inner = node.content_rect();
    let mut wrap_changed = false;

    let pad = node.padding_rect();
    for child in &mut node.children {
        if child.style.position == Position::Absolute {
            wrap_changed |= layout_absolute(child, pad.x, pad.y, pad.w, pad.h);
        }
    }

    if node.style.direction == FlexDirection::Stack {
        wrap_changed |= layout_stack(node, inner);
        return wrap_changed;
    }

    let is_row = node.style.direction == FlexDirection::Row;
    let main_size = if is_row { inner.w } else { inner.h };
    let cross_size = if is_row { inner.h } else { inner.w };
    let main_gap = if is_row {
        node.style.column_gap.resolve(inner.w)
    } else {
        node.style.row_gap.resolve(inner.h)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);

    let cross_gap = if is_row {
        node.style.row_gap.resolve(inner.h)
    } else {
        node.style.column_gap.resolve(inner.w)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);

    let should_wrap = node.style.wrap == FlexWrap::Wrap;
    if should_wrap {
        let cross_depends_on_content = if is_row {
            (!resolve_self && node.style.height == Dimension::Auto)
                || node.style.height == Dimension::Content
                || node.style.min_height == Dimension::Content
                || node.style.max_height == Dimension::Content
        } else {
            (!resolve_self && node.style.width == Dimension::Auto)
                || node.style.width == Dimension::Content
                || node.style.min_width == Dimension::Content
                || node.style.max_width == Dimension::Content
        };
        if cross_depends_on_content {
            let pad_cross = if is_row {
                node.static_inset_y()
            } else {
                node.static_inset_x()
            };
            let prev_hint = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
                Some(node.wrap_main_size)
            } else {
                let pad_main = if is_row {
                    node.static_inset_x()
                } else {
                    node.static_inset_y()
                };
                static_wrap_main_bound(node, is_row, pad_main)
            };
            if prev_hint != Some(main_size) {
                let expected_cross = measure_wrapped_cross(node, is_row, main_size) + pad_cross;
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
    while let Some(line) = next_line(&node.children, line_cursor, axis) {
        line_count += 1;
        line_cursor = line.end;
    }
    if line_count == 0 {
        return wrap_changed;
    }

    line_cursor = 0;
    let mut cross_offset = Fixed::ZERO;
    while let Some(line) = next_line(&node.children, line_cursor, axis) {
        let line_cross = if axis.should_wrap && line_count > 1 {
            line.natural_cross
        } else {
            cross_size
        };
        wrap_changed |= layout_line(
            &mut node.children[line.start..line.end],
            LineLayout {
                inner_x: inner.x,
                inner_y: inner.y,
                axis,
                line_cross,
                line_offset: cross_offset,
                justify: node.style.justify,
                align: node.style.align,
                item_count: line.item_count,
                single_line: !axis.should_wrap || line_count <= 1,
            },
        );
        cross_offset += line_cross + cross_gap;
        line_cursor = line.end;
    }
    wrap_changed
}

#[derive(Clone, Copy)]
pub(super) struct FlexAxis {
    pub(super) is_row: bool,
    pub(super) main_size: Fixed,
    pub(super) cross_size: Fixed,
    pub(super) main_gap: Fixed,
    pub(super) should_wrap: bool,
    pub(super) scrolls_x: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Line {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) item_count: usize,
    pub(super) natural_cross: Fixed,
}

#[derive(Clone, Copy)]
pub(super) struct LineLayout {
    pub(super) inner_x: Fixed,
    pub(super) inner_y: Fixed,
    pub(super) axis: FlexAxis,
    pub(super) line_cross: Fixed,
    pub(super) line_offset: Fixed,
    pub(super) justify: JustifyContent,
    pub(super) align: AlignItems,
    pub(super) item_count: usize,
    pub(super) single_line: bool,
}

fn next_line(children: &[LayoutNode], cursor: usize, axis: FlexAxis) -> Option<Line> {
    let mut start = None;
    let mut used_main = Fixed::ZERO;
    let mut natural_cross = Fixed::ZERO;
    let mut item_count = 0usize;
    let mut end = 0usize;

    for (index, child) in children.iter().enumerate() {
        if index < cursor || child.style.position == Position::Absolute {
            continue;
        }
        let basis = wrap_basis_main(child, axis.is_row, axis.main_size);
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
        natural_cross = natural_cross.max(natural_cross_size(child, axis));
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

pub(super) fn layout_absolute(
    child: &mut LayoutNode,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) -> bool {
    let (abs_x, abs_y, abs_w, abs_h) = resolve_absolute_box(child, x, y, w, h);
    compute_node(child, abs_x, abs_y, abs_w, abs_h, false)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_absolute_leaf_rect(
    style: &LayoutStyle,
    flags: LayoutFlags,
    min_content_width: Fixed,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) -> Rect {
    let (abs_x, abs_y, abs_w, abs_h) = resolve_absolute_box_style(
        style,
        flags,
        min_content_width,
        measured_w,
        measured_h,
        x,
        y,
        w,
        h,
    );
    let final_w = constrain_size(abs_w, style.min_width, style.max_width, abs_w, measured_w);
    let final_h = constrain_size(abs_h, style.min_height, style.max_height, abs_h, measured_h);
    Rect {
        x: abs_x,
        y: abs_y,
        w: final_w,
        h: final_h,
    }
}

fn resolve_absolute_box(
    child: &LayoutNode,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) -> (Fixed, Fixed, Fixed, Fixed) {
    resolve_absolute_box_style(
        &child.style,
        child.flags,
        child.min_content_width,
        child.measured_width(),
        child.measured_height(),
        x,
        y,
        w,
        h,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_absolute_box_style(
    style: &LayoutStyle,
    flags: LayoutFlags,
    min_content_width: Fixed,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) -> (Fixed, Fixed, Fixed, Fixed) {
    let abs_x = x + style.left.resolve(w).unwrap_or(Fixed::ZERO);
    let abs_y = y + style.top.resolve(h).unwrap_or(Fixed::ZERO);
    let natural_w = resolve_dimension(style.width, w, measured_w).unwrap_or(Fixed::ZERO);
    let clamped_w = if style.width == Dimension::Auto {
        let inset_x = abs_x - x;
        let avail_w = if inset_x > Fixed::ZERO && inset_x < w {
            w - inset_x
        } else {
            w
        };
        clamp_compressible_width_flags(flags, min_content_width, natural_w, avail_w)
    } else {
        natural_w
    };
    let abs_w = constrain_size(clamped_w, style.min_width, style.max_width, w, measured_w);
    let abs_h = constrain_size(
        resolve_dimension(style.height, h, measured_h).unwrap_or(Fixed::ZERO),
        style.min_height,
        style.max_height,
        h,
        measured_h,
    );
    (abs_x, abs_y, abs_w, abs_h)
}

#[inline]
fn clamp_compressible_width(child: &LayoutNode, natural_w: Fixed, avail_w: Fixed) -> Fixed {
    clamp_compressible_width_flags(child.flags, child.min_content_width, natural_w, avail_w)
}

#[inline]
pub(super) fn clamp_compressible_width_flags(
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

fn layout_stack(node: &mut LayoutNode, inner: Rect) -> bool {
    let justify = node.style.justify;
    let align = node.style.align;
    let scrolls_x = node.flags.contains(LayoutFlags::SCROLLS_X);
    layout_stack_children(&mut node.children, inner, justify, align, scrolls_x)
}

fn layout_stack_children(
    children: &mut [LayoutNode],
    inner: Rect,
    justify: JustifyContent,
    align: AlignItems,
    scrolls_x: bool,
) -> bool {
    let mut wrap_changed = false;
    for child in children {
        if child.style.position == Position::Absolute {
            continue;
        }
        let is_container = !child.children.is_empty();
        let fill_x = child.style.width == Dimension::Auto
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
        let fill_y = child.style.height == Dimension::Auto
            && (align == AlignItems::Stretch
                || child.flags.contains(LayoutFlags::FLEX_HEIGHT)
                || (is_container && align == AlignItems::FlexStart));
        let mut natural_w = if fill_x {
            inner.w
        } else {
            resolve_dimension(child.style.width, inner.w, child.measured_width()).unwrap_or(inner.w)
        };
        if !scrolls_x && !fill_x {
            natural_w = clamp_compressible_width(child, natural_w, inner.w);
        }
        let natural_h = if fill_y {
            inner.h
        } else {
            resolve_dimension(child.style.height, inner.h, child.measured_height())
                .unwrap_or(inner.h)
        };
        let child_w = constrain_size(
            natural_w,
            child.style.min_width,
            child.style.max_width,
            inner.w,
            child.measured_width(),
        );
        let child_h = constrain_size(
            natural_h,
            child.style.min_height,
            child.style.max_height,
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
        wrap_changed |= compute_node(
            child,
            inner.x + offset_x,
            inner.y + offset_y,
            child_w,
            child_h,
            false,
        );
    }
    wrap_changed
}

fn layout_line(children: &mut [LayoutNode], layout: LineLayout) -> bool {
    let axis = layout.axis;
    let mut fixed_total = Fixed::ZERO;
    let mut grow_total = Fixed::ZERO;
    for child in children.iter() {
        if child.style.position == Position::Absolute {
            continue;
        }
        let grow = effective_grow(child, axis.is_row);
        if grow > Fixed::ZERO {
            grow_total += grow;
        } else {
            fixed_total += wrap_basis_main(child, axis.is_row, axis.main_size);
        }
    }

    let gap_total = if layout.item_count > 1 {
        axis.main_gap * (layout.item_count as i32 - 1)
    } else {
        Fixed::ZERO
    };
    let remaining = (axis.main_size - fixed_total - gap_total).max(Fixed::ZERO);
    let flex_unit = resolve_flex_unit(children, axis.is_row, axis.main_size, remaining, grow_total);

    let mut total_main = gap_total;
    for child in children.iter() {
        if child.style.position != Position::Absolute {
            total_main += base_main_size(child, axis.is_row, axis.main_size, flex_unit);
        }
    }
    let shrink_plan = resolve_shrink_plan(
        children,
        axis,
        flex_unit,
        (total_main - axis.main_size).max(Fixed::ZERO),
    );

    total_main = gap_total;
    let mut shrink = shrink_plan.cursor();
    for child in children.iter() {
        if child.style.position != Position::Absolute {
            total_main += child_size(child, layout, flex_unit, &mut shrink).0;
        }
    }

    let free_space = (axis.main_size - total_main).max(Fixed::ZERO);
    let (mut offset, distributed_gap) =
        justify_spacing(layout.justify, free_space, layout.item_count);
    shrink = shrink_plan.cursor();
    let mut wrap_changed = false;
    for child in children {
        if child.style.position == Position::Absolute {
            continue;
        }
        let (main, cross) = child_size(child, layout, flex_unit, &mut shrink);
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
        wrap_changed |= compute_node(child, x, y, w, h, false);
        offset += main + axis.main_gap + distributed_gap;
    }
    wrap_changed
}

pub(super) fn align_offset(align: AlignItems, line_cross: Fixed, item_cross: Fixed) -> Fixed {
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

pub(super) fn justify_spacing(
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

fn child_size(
    child: &LayoutNode,
    layout: LineLayout,
    flex_unit: Fixed,
    shrink: &mut ShrinkCursor,
) -> (Fixed, Fixed) {
    let axis = layout.axis;
    let base_main = base_main_size(child, axis.is_row, axis.main_size, flex_unit);
    let main = shrink.apply(child, axis, base_main);

    let (cross_dimension, min_cross, max_cross, cross_measured, cross_flex) = if axis.is_row {
        (
            child.style.height,
            child.style.min_height,
            child.style.max_height,
            child.measured_height(),
            child.flags.contains(LayoutFlags::FLEX_HEIGHT),
        )
    } else {
        (
            child.style.width,
            child.style.min_width,
            child.style.max_width,
            child.measured_width(),
            child.flags.contains(LayoutFlags::FLEX_WIDTH),
        )
    };
    let is_container = !child.children.is_empty();
    let container_fills_cross = is_container
        && ((layout.align == AlignItems::FlexStart && layout.single_line)
            || (!axis.is_row
                && child.style.direction == FlexDirection::Row
                && child.style.justify != JustifyContent::FlexStart));
    let stretch_cross = cross_dimension == Dimension::Auto
        && (layout.align == AlignItems::Stretch || cross_flex || container_fills_cross);
    let mut natural_cross = if stretch_cross {
        layout.line_cross
    } else {
        resolve_dimension(cross_dimension, axis.cross_size, cross_measured)
            .unwrap_or(layout.line_cross)
    };
    if !axis.is_row && !axis.scrolls_x && !stretch_cross {
        natural_cross = clamp_compressible_width(child, natural_cross, layout.line_cross);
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

fn wrap_basis_main(child: &LayoutNode, is_row: bool, main_size: Fixed) -> Fixed {
    if flexible(child, is_row) {
        constrain_main(child, is_row, Fixed::ZERO, main_size)
    } else {
        constrain_main(
            child,
            is_row,
            natural_main_size(child, is_row, main_size).unwrap_or(Fixed::ZERO),
            main_size,
        )
    }
}

fn natural_cross_size(child: &LayoutNode, axis: FlexAxis) -> Fixed {
    let (dimension, min, max, measured) = if axis.is_row {
        (
            child.style.height,
            child.style.min_height,
            child.style.max_height,
            child.measured_height(),
        )
    } else {
        (
            child.style.width,
            child.style.min_width,
            child.style.max_width,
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
        natural = clamp_compressible_width(child, natural, axis.cross_size);
    }
    constrain_size(natural, min, max, axis.cross_size, measured)
}

fn base_main_size(child: &LayoutNode, is_row: bool, main_size: Fixed, flex_unit: Fixed) -> Fixed {
    let grow = effective_grow(child, is_row);
    if grow > Fixed::ZERO {
        constrain_main(child, is_row, flex_unit * grow, main_size)
    } else {
        constrain_main(
            child,
            is_row,
            natural_main_size(child, is_row, main_size).unwrap_or(Fixed::ZERO),
            main_size,
        )
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct ShrinkPlan {
    pub(super) active_weight: Fixed,
    pub(super) active_reduction: Fixed,
    pub(super) all_frozen: bool,
}

impl ShrinkPlan {
    pub(super) fn cursor(self) -> ShrinkCursor {
        ShrinkCursor {
            plan: self,
            remaining_weight: self.active_weight,
            remaining_reduction: self.active_reduction,
        }
    }
}

pub(super) struct ShrinkCursor {
    plan: ShrinkPlan,
    remaining_weight: Fixed,
    remaining_reduction: Fixed,
}

fn shrink_params(child: &LayoutNode, axis: FlexAxis) -> (Fixed, Fixed) {
    shrink_params_style(
        &child.style,
        child.flags,
        child.measured_width(),
        child.measured_height(),
        child.min_content_width,
        axis,
    )
}

pub(super) fn shrink_params_style(
    style: &LayoutStyle,
    flags: LayoutFlags,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    min_content_width: Fixed,
    axis: FlexAxis,
) -> (Fixed, Fixed) {
    let (style_min, _) =
        main_bounds_style(style, measured_w, measured_h, axis.is_row, axis.main_size);
    let authored = style.shrink.max(Fixed::ZERO);
    if authored > Fixed::ZERO {
        (authored, style_min)
    } else if axis.is_row && !axis.scrolls_x && flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH) {
        (Fixed::ONE, style_min.max(min_content_width))
    } else {
        (Fixed::ZERO, style_min)
    }
}

impl ShrinkCursor {
    fn apply(&mut self, child: &LayoutNode, axis: FlexAxis, base: Fixed) -> Fixed {
        self.apply_style(
            &child.style,
            child.flags,
            child.measured_width(),
            child.measured_height(),
            child.min_content_width,
            axis,
            base,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_style(
        &mut self,
        style: &LayoutStyle,
        flags: LayoutFlags,
        measured_w: Option<Fixed>,
        measured_h: Option<Fixed>,
        min_content_width: Fixed,
        axis: FlexAxis,
        base: Fixed,
    ) -> Fixed {
        let (factor, min) = shrink_params_style(
            style,
            flags,
            measured_w,
            measured_h,
            min_content_width,
            axis,
        );
        if factor <= Fixed::ZERO || base <= min {
            return base;
        }
        let weight = base * factor;
        if weight <= Fixed::ZERO {
            return base;
        }
        if self.plan.all_frozen {
            return min;
        }
        if self.plan.active_weight <= Fixed::ZERO || self.plan.active_reduction <= Fixed::ZERO {
            return base;
        }

        let reducible = base - min;
        if math::shrink_hits_floor(
            self.plan.active_reduction.to_bits(),
            self.plan.active_weight.to_bits(),
            reducible.to_bits(),
            weight.to_bits(),
        ) {
            return min;
        }

        let reduction =
            if self.remaining_weight <= Fixed::ZERO || weight >= self.remaining_weight {
                self.remaining_reduction
            } else {
                Fixed::from_bits(math::proportional_bits(
                    self.remaining_reduction.to_bits(),
                    weight.to_bits(),
                    self.remaining_weight.to_bits(),
                ))
            }
            .min(reducible);
        self.remaining_weight -= weight;
        self.remaining_reduction -= reduction;
        constrain_main_style(
            style,
            measured_w,
            measured_h,
            axis.is_row,
            (base - reduction).max(min),
            axis.main_size,
        )
    }
}

fn partition_shrink(
    children: &[LayoutNode],
    axis: FlexAxis,
    flex_unit: Fixed,
    active_reduction: Fixed,
    active_weight: Fixed,
) -> (Fixed, Fixed) {
    let mut frozen_reduction = Fixed::ZERO;
    let mut next_weight = Fixed::ZERO;
    for child in children {
        if child.style.position == Position::Absolute {
            continue;
        }
        let (factor, min) = shrink_params(child, axis);
        if factor <= Fixed::ZERO {
            continue;
        }
        let base = base_main_size(child, axis.is_row, axis.main_size, flex_unit);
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

fn resolve_shrink_plan(
    children: &[LayoutNode],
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
        if child.style.position == Position::Absolute {
            continue;
        }
        let (factor, min) = shrink_params(child, axis);
        if factor <= Fixed::ZERO {
            continue;
        }
        let base = base_main_size(child, axis.is_row, axis.main_size, flex_unit);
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
        let (frozen_reduction, next_weight) =
            partition_shrink(children, axis, flex_unit, active_reduction, active_weight);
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

fn resolve_flex_unit(
    children: &[LayoutNode],
    is_row: bool,
    main_size: Fixed,
    available: Fixed,
    grow_total: Fixed,
) -> Fixed {
    if grow_total <= Fixed::ZERO {
        return Fixed::ZERO;
    }
    if children.len() <= u64::BITS as usize {
        return resolve_flex_unit_bitmask(children, is_row, main_size, available, grow_total);
    }
    resolve_flex_unit_large(children, is_row, main_size, available, grow_total)
}

/// Exact CSS Flexbox §9.7 flexible-length resolution using a stack `u64` freeze mask
/// (zero heap allocation, one division per pass, at most `children.len()` passes).
fn resolve_flex_unit_bitmask(
    children: &[LayoutNode],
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
            if (frozen & bit) != 0 || child.style.position == Position::Absolute {
                continue;
            }
            let grow = effective_grow(child, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds(child, is_row, main_size);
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
            let grow = effective_grow(child, is_row);
            active_grow -= grow;
            let (min, max) = main_bounds(child, is_row, main_size);
            frozen_total += if violation > 0 {
                min
            } else {
                max.unwrap_or(Fixed::ZERO)
            };
        }
    }
    unit
}

/// Zero-allocation fallback for flex lines with more than 64 children.
fn resolve_flex_unit_large(
    children: &[LayoutNode],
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
            if child.style.position == Position::Absolute {
                continue;
            }
            let grow = effective_grow(child, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds(child, is_row, main_size);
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
                if child.style.position == Position::Absolute {
                    continue;
                }
                let grow = effective_grow(child, is_row);
                if grow <= Fixed::ZERO {
                    continue;
                }
                let (min, _) = main_bounds(child, is_row, main_size);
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
                if child.style.position == Position::Absolute {
                    continue;
                }
                let grow = effective_grow(child, is_row);
                if grow <= Fixed::ZERO {
                    continue;
                }
                let (_, max) = main_bounds(child, is_row, main_size);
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

fn effective_grow(child: &LayoutNode, is_row: bool) -> Fixed {
    effective_grow_style(&child.style, child.flags, is_row)
}

pub(super) fn effective_grow_style(style: &LayoutStyle, flags: LayoutFlags, is_row: bool) -> Fixed {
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

fn flexible(child: &LayoutNode, is_row: bool) -> bool {
    effective_grow(child, is_row) > Fixed::ZERO
}

fn natural_main_size(child: &LayoutNode, is_row: bool, main_size: Fixed) -> Option<Fixed> {
    natural_main_size_style(
        &child.style,
        child.measured_width(),
        child.measured_height(),
        is_row,
        main_size,
    )
}

pub(super) fn natural_main_size_style(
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

fn constrain_main(child: &LayoutNode, is_row: bool, size: Fixed, parent: Fixed) -> Fixed {
    constrain_main_style(
        &child.style,
        child.measured_width(),
        child.measured_height(),
        is_row,
        size,
        parent,
    )
}

pub(super) fn constrain_main_style(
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

fn main_bounds(child: &LayoutNode, is_row: bool, parent: Fixed) -> (Fixed, Option<Fixed>) {
    main_bounds_style(
        &child.style,
        child.measured_width(),
        child.measured_height(),
        is_row,
        parent,
    )
}

pub(super) fn main_bounds_style(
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

pub(super) fn constrain_size(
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

pub(super) fn constraint_bounds(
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

pub(super) fn resolve_dimension(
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
#[path = "../../../tests/unit/ui/layout/flex.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/layout/flex.rs"]
mod kani_proofs;
