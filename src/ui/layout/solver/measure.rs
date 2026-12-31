//! Bottom-up intrinsic and content measurement over flat BFS [`SnapshotNode`] slices.

use crate::ecs::World;
use crate::types::{Dimension, Fixed};

use super::super::GridDriver;
use super::super::lookup::StyleLookup;
use super::super::style::{
    AlignItems, FlexDirection, FlexWrap, LayoutFlags, LayoutStyle, Position,
};
use super::super::tree::SnapshotNode;
use super::flex::{FlexAxis, wrap_basis_main_with_ratio};
use super::{
    apply_aspect_ratio, child_measured_cross_for_wrap, compute_compressible_width_leaf,
    constrain_size, static_child_extent, static_min_bound, static_outer_extent, static_px,
    static_wrap_main_bound,
};

/// Synchronize `COMPRESSIBLE_WIDTH` and `min_content_width` on a leaf after an
/// in-place intrinsic-width update, matching [`measure_snapshot_node`] bit-for-bit.
#[inline]
pub(crate) fn sync_snapshot_leaf_compressible_width(node: &mut SnapshotNode, style: &LayoutStyle) {
    debug_assert!(node.is_leaf());
    let (compressible, floor_w) =
        compute_compressible_width_leaf(style, node.flags, node.intrinsic_width());
    node.min_content_width = floor_w;
    node.flags
        .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
}

pub(crate) fn measure_snapshot_node(
    nodes: &mut [SnapshotNode],
    idx: usize,
    styles: &impl StyleLookup,
    grid: Option<(&World, &GridDriver)>,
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

    let node_insets = styles.insets(node.entity);
    if let Some((grid_world, driver)) = grid
        && (driver.measure_node)(grid_world, node, children, &node_style, node_insets, styles)
    {
        return;
    }
    let ref_w = static_outer_extent(node_style.width, node_style.min_width, node_style.max_width);
    let ref_h = static_outer_extent(
        node_style.height,
        node_style.min_height,
        node_style.max_height,
    );
    let pad_x = SnapshotNode::resolved_inset_x(node_style.padding, node_insets, ref_w);
    let pad_y = SnapshotNode::resolved_inset_y(node_style.padding, node_insets, ref_h);
    let inner_ref_w = ref_w.map(|w| (w - pad_x).max(Fixed::ZERO));
    let inner_ref_h = ref_h.map(|h| (h - pad_y).max(Fixed::ZERO));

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

        let mut child_w = if child_flex_x {
            static_min_bound(child_style.min_width, child.measured_width())
        } else {
            static_child_extent(
                child_style.width,
                child_style.min_width,
                child_style.max_width,
                child.measured_width(),
            )
        };
        let mut child_h = if child_flex_y {
            static_min_bound(child_style.min_height, child.measured_height())
        } else {
            static_child_extent(
                child_style.height,
                child_style.min_height,
                child_style.max_height,
                child.measured_height(),
            )
        };

        if let Some(ratio) = styles.aspect_ratio(child.entity) {
            let item_align = child_style.align_self.unwrap_or(node_style.align);
            let w_stretch = dir == FlexDirection::Column
                && child_style.width == Dimension::Auto
                && item_align == AlignItems::Stretch;
            let h_stretch = dir == FlexDirection::Row
                && child_style.height == Dimension::Auto
                && item_align == AlignItems::Stretch;
            let (eff_w, w_def) = if let Dimension::Px(_) = child_style.width {
                (child_w, true)
            } else if let Dimension::Percent(_) = child_style.width
                && let Some(rw) = inner_ref_w
            {
                let resolved = child_style.width.resolve(rw).unwrap_or(Fixed::ZERO);
                (
                    constrain_size(
                        resolved,
                        child_style.min_width,
                        child_style.max_width,
                        rw,
                        child.measured_width(),
                    ),
                    true,
                )
            } else if w_stretch && let Some(rw) = inner_ref_w {
                (
                    constrain_size(
                        rw,
                        child_style.min_width,
                        child_style.max_width,
                        rw,
                        child.measured_width(),
                    ),
                    true,
                )
            } else {
                (child_w, false)
            };
            let (eff_h, h_def) = if let Dimension::Px(_) = child_style.height {
                (child_h, true)
            } else if let Dimension::Percent(_) = child_style.height
                && let Some(rh) = inner_ref_h
            {
                let resolved = child_style.height.resolve(rh).unwrap_or(Fixed::ZERO);
                (
                    constrain_size(
                        resolved,
                        child_style.min_height,
                        child_style.max_height,
                        rh,
                        child.measured_height(),
                    ),
                    true,
                )
            } else if h_stretch && let Some(rh) = inner_ref_h {
                (
                    constrain_size(
                        rh,
                        child_style.min_height,
                        child_style.max_height,
                        rh,
                        child.measured_height(),
                    ),
                    true,
                )
            } else {
                (child_h, false)
            };
            let (next_w, next_h) = apply_aspect_ratio(
                Some(ratio),
                &child_style,
                eff_w,
                eff_h,
                w_def && !child_flex_x,
                h_def && !child_flex_y,
                inner_ref_w.unwrap_or(Fixed::ZERO),
                inner_ref_h.unwrap_or(Fixed::ZERO),
                child.measured_width(),
                child.measured_height(),
            );
            if !child_flex_x && child_style.width == Dimension::Auto {
                child_w = next_w;
            }
            if !child_flex_y && child_style.height == Dimension::Auto {
                child_h = next_h;
            }
        }

        let child_min_w =
            if !scrolls_x && !child_flex_x && child.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH)
            {
                child.min_content_width.min(child_w)
            } else {
                child_w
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
                let gap = match (node_style.column_gap, inner_ref_w) {
                    (Dimension::Px(g), _) => g.max(Fixed::ZERO),
                    (Dimension::Percent(_), Some(w)) => node_style
                        .column_gap
                        .resolve(w)
                        .unwrap_or(Fixed::ZERO)
                        .max(Fixed::ZERO),
                    _ => Fixed::ZERO,
                };
                if gap > Fixed::ZERO {
                    let gap_w = gap * gaps;
                    inner_w += gap_w;
                    if !is_wrap {
                        min_inner_w += gap_w;
                    }
                }
            }
            FlexDirection::Column => {
                let gap = match (node_style.row_gap, inner_ref_h) {
                    (Dimension::Px(g), _) => g.max(Fixed::ZERO),
                    (Dimension::Percent(_), Some(h)) => node_style
                        .row_gap
                        .resolve(h)
                        .unwrap_or(Fixed::ZERO)
                        .max(Fixed::ZERO),
                    _ => Fixed::ZERO,
                };
                if gap > Fixed::ZERO {
                    inner_h += gap * gaps;
                }
            }
            FlexDirection::Stack => {}
        }
    }

    if is_wrap && matches!(dir, FlexDirection::Row | FlexDirection::Column) {
        let is_row = dir == FlexDirection::Row;
        let known_main = if node.flags.contains(LayoutFlags::HAS_WRAP_MAIN) {
            Some(node.wrap_main_size)
        } else {
            static_wrap_main_bound(&node_style, node_insets, is_row)
        };
        if let Some(main_size) = known_main {
            let wrapped_cross =
                measure_wrapped_cross(&node_style, children, styles, is_row, main_size);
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

pub(crate) fn measure_wrapped_cross(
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

    let measure_axis = FlexAxis {
        is_row,
        main_size,
        cross_size: Fixed::ZERO,
        main_gap,
        should_wrap: true,
        scrolls_x: false,
        align: node_style.align,
    };

    for child in children {
        let child_style = styles.style(child.entity);
        if child_style.position == Position::Absolute {
            continue;
        }
        let ratio = styles.aspect_ratio(child.entity);
        let basis = wrap_basis_main_with_ratio(child, &child_style, ratio, measure_axis);
        let candidate = if item_count == 0 {
            basis
        } else {
            used_main + main_gap + basis
        };
        let mut child_cross = child_measured_cross_for_wrap(
            &child_style,
            child.flags,
            child.measured_width(),
            child.measured_height(),
            is_row,
        );
        if let Some(r) = ratio
            && r.to_bits() > 0
            && basis > Fixed::ZERO
        {
            if is_row && child_style.height == Dimension::Auto {
                child_cross = constrain_size(
                    (basis / r).max(Fixed::ZERO),
                    child_style.min_height,
                    child_style.max_height,
                    Fixed::ZERO,
                    child.measured_height(),
                );
            } else if !is_row && child_style.width == Dimension::Auto {
                child_cross = constrain_size(
                    (basis * r).max(Fixed::ZERO),
                    child_style.min_width,
                    child_style.max_width,
                    Fixed::ZERO,
                    child.measured_width(),
                );
            }
        }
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

pub(crate) fn measure_snapshot_subtree(
    nodes: &mut [SnapshotNode],
    root: usize,
    styles: &impl StyleLookup,
    grid: Option<(&World, &GridDriver)>,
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
                measure_snapshot_node(nodes, child_idx, styles, grid, reset_wrap_hints);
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
            measure_snapshot_node(nodes, idx, styles, grid, reset_wrap_hints);
        }
    }
}
