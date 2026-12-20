use crate::types::{Dimension, Fixed, Fixed64, Rect};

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
    let is_fixed_dim = |d: Dimension| matches!(d, Dimension::Px(_) | Dimension::Percent(_));
    if !is_fixed_dim(parent.style.width)
        || !is_fixed_dim(parent.style.height)
        || parent.style.min_width == Dimension::Content
        || parent.style.max_width == Dimension::Content
        || parent.style.min_height == Dimension::Content
        || parent.style.max_height == Dimension::Content
    {
        return None;
    }
    if child.style.position != Position::Flex
        || next_style.position != Position::Flex
        || next_style.min_width == Dimension::Content
        || next_style.max_width == Dimension::Content
        || next_style.min_height == Dimension::Content
        || next_style.max_height == Dimension::Content
    {
        return None;
    }

    let inner = parent.content_rect();
    let (x, y, w, h) = match parent.style.direction {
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
            let offset_x = match parent.style.justify {
                JustifyContent::Center => (inner.w - child_w) / 2,
                JustifyContent::FlexEnd => inner.w - child_w,
                JustifyContent::FlexStart
                | JustifyContent::SpaceBetween
                | JustifyContent::SpaceAround
                | JustifyContent::SpaceEvenly => Fixed::ZERO,
            };
            let offset_y = match parent.style.align {
                AlignItems::Center => (inner.h - child_h) / 2,
                AlignItems::FlexEnd => inner.h - child_h,
                AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
            };
            (inner.x + offset_x, inner.y + offset_y, child_w, child_h)
        }
        FlexDirection::Row | FlexDirection::Column => {
            if parent.style.wrap != FlexWrap::NoWrap
                || child.style.grow != Fixed::ZERO
                || child.style.shrink != Fixed::ZERO
                || next_style.grow != Fixed::ZERO
                || next_style.shrink != Fixed::ZERO
            {
                return None;
            }
            let mut flow_count = 0usize;
            let mut last_flow_index = 0usize;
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
            if flow_count > 1
                && (child_index != last_flow_index
                    || parent.style.justify != JustifyContent::FlexStart)
            {
                return None;
            }
            let is_row = parent.style.direction == FlexDirection::Row;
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
                if cross_dim == Dimension::Auto && parent.style.align == AlignItems::Stretch {
                    cross_size
                } else {
                    resolve_dimension(cross_dim, cross_size, None).unwrap_or(cross_size)
                };
            let cross = constrain_size(natural_cross, min_cross, max_cross, cross_size, None);
            let item_cross_offset = match parent.style.align {
                AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
                AlignItems::FlexEnd => cross_size - cross,
                AlignItems::Center => (cross_size - cross) / 2,
            };
            if flow_count == 1 {
                let free_space = (main_size - main).max(Fixed::ZERO);
                let (offset, _) = justify_spacing(parent.style.justify, free_space, 1);
                if is_row {
                    (inner.x + offset, inner.y + item_cross_offset, main, cross)
                } else {
                    (inner.x + item_cross_offset, inner.y + offset, cross, main)
                }
            } else if is_row {
                (child.rect.x, inner.y + item_cross_offset, main, cross)
            } else {
                (inner.x + item_cross_offset, child.rect.y, cross, main)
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

pub fn compute_layout(node: &mut LayoutNode, x: Fixed, y: Fixed, avail_w: Fixed, avail_h: Fixed) {
    measure_node(node);
    compute_node(node, x, y, avail_w, avail_h, true);
}

fn measure_node(node: &mut LayoutNode) {
    node.clear_content_measure();
    node.min_content_width = Fixed::ZERO;
    node.flags.set(LayoutFlags::FLEX_WIDTH, false);
    node.flags.set(LayoutFlags::FLEX_HEIGHT, false);

    if node.children.is_empty() {
        let mut compressible = false;
        if node.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
            && node.style.width == Dimension::Auto
            && let Some(intrinsic_w) = node.intrinsic_width()
        {
            let preferred_w = static_child_extent(
                node.style.width,
                node.style.min_width,
                node.style.max_width,
                Some(intrinsic_w),
            );
            let floor_w = static_min_bound(node.style.min_width, Some(intrinsic_w));
            if floor_w < preferred_w {
                compressible = true;
                node.min_content_width = floor_w;
            }
        }
        node.flags
            .set(LayoutFlags::COMPRESSIBLE_WIDTH, compressible);
        return;
    }

    for child in &mut node.children {
        measure_node(child);
    }

    let dir = node.style.direction;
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
                min_inner_w += child_min_w;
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
                    min_inner_w += gap_w;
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

    let pad_x = static_px(node.style.padding.left) + static_px(node.style.padding.right);
    let pad_y = static_px(node.style.padding.top) + static_px(node.style.padding.bottom);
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

fn static_px(dim: Dimension) -> Fixed {
    match dim {
        Dimension::Px(v) => v.max(Fixed::ZERO),
        _ => Fixed::ZERO,
    }
}

fn static_min_bound(min: Dimension, measured: Option<Fixed>) -> Fixed {
    match min {
        Dimension::Px(v) => v.max(Fixed::ZERO),
        Dimension::Content => measured.unwrap_or(Fixed::ZERO).max(Fixed::ZERO),
        Dimension::Auto | Dimension::Percent(_) => Fixed::ZERO,
    }
}

fn static_child_extent(
    dim: Dimension,
    min: Dimension,
    max: Dimension,
    measured: Option<Fixed>,
) -> Fixed {
    let base = match dim {
        Dimension::Px(v) => v,
        Dimension::Auto | Dimension::Content => measured.unwrap_or(Fixed::ZERO),
        Dimension::Percent(_) => Fixed::ZERO,
    };
    let min_v = static_min_bound(min, measured);
    let max_v = match max {
        Dimension::Px(v) => Some(v.max(min_v)),
        Dimension::Content => measured.map(|v| v.max(min_v)),
        Dimension::Auto | Dimension::Percent(_) => None,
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
) {
    let natural_w = if resolve_self {
        resolve_dimension(node.style.width, avail_w, node.intrinsic_width()).unwrap_or(avail_w)
    } else {
        avail_w
    };
    let natural_h = if resolve_self {
        resolve_dimension(node.style.height, avail_h, node.intrinsic_height()).unwrap_or(avail_h)
    } else {
        avail_h
    };
    let w = constrain_size(
        natural_w,
        node.style.min_width,
        node.style.max_width,
        avail_w,
        node.intrinsic_width(),
    );
    let h = constrain_size(
        natural_h,
        node.style.min_height,
        node.style.max_height,
        avail_h,
        node.intrinsic_height(),
    );

    node.rect = Rect { x, y, w, h };

    if node.children.is_empty() {
        return;
    }

    let inner = node.content_rect();

    for child in &mut node.children {
        if child.style.position == Position::Absolute {
            layout_absolute(child, x, y, w, h);
        }
    }

    if node.style.direction == FlexDirection::Stack {
        layout_stack(node, inner);
        return;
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

    let axis = FlexAxis {
        is_row,
        main_size,
        cross_size,
        main_gap,
        should_wrap: node.style.wrap == FlexWrap::Wrap,
        scrolls_x: node.flags.contains(LayoutFlags::SCROLLS_X),
    };
    let mut line_cursor = 0usize;
    let mut line_count = 0usize;
    while let Some(line) = next_line(&node.children, line_cursor, axis) {
        line_count += 1;
        line_cursor = line.end;
    }
    if line_count == 0 {
        return;
    }

    line_cursor = 0;
    let mut cross_offset = Fixed::ZERO;
    while let Some(line) = next_line(&node.children, line_cursor, axis) {
        let line_cross = if axis.should_wrap && line_count > 1 {
            line.natural_cross
        } else {
            cross_size
        };
        layout_line(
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
}

#[derive(Clone, Copy)]
struct FlexAxis {
    is_row: bool,
    main_size: Fixed,
    cross_size: Fixed,
    main_gap: Fixed,
    should_wrap: bool,
    scrolls_x: bool,
}

#[derive(Clone, Copy)]
struct Line {
    start: usize,
    end: usize,
    item_count: usize,
    natural_cross: Fixed,
}

#[derive(Clone, Copy)]
struct LineLayout {
    inner_x: Fixed,
    inner_y: Fixed,
    axis: FlexAxis,
    line_cross: Fixed,
    line_offset: Fixed,
    justify: JustifyContent,
    align: AlignItems,
    item_count: usize,
    single_line: bool,
}

fn next_line(children: &[LayoutNode], cursor: usize, axis: FlexAxis) -> Option<Line> {
    let start = (cursor..children.len())
        .find(|index| children[*index].style.position != Position::Absolute)?;
    let mut used_main = Fixed::ZERO;
    let mut natural_cross = Fixed::ZERO;
    let mut item_count = 0usize;
    let mut end = start;

    for (index, child) in children.iter().enumerate().skip(start) {
        if child.style.position == Position::Absolute {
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
        used_main = candidate;
        natural_cross = natural_cross.max(natural_cross_size(child, axis));
        item_count += 1;
        end = index + 1;
    }

    Some(Line {
        start,
        end,
        item_count,
        natural_cross,
    })
}

pub(super) fn layout_absolute(child: &mut LayoutNode, x: Fixed, y: Fixed, w: Fixed, h: Fixed) {
    let abs_x = x + child.style.left.resolve(w).unwrap_or(Fixed::ZERO);
    let abs_y = y + child.style.top.resolve(h).unwrap_or(Fixed::ZERO);
    let abs_w = constrain_size(
        resolve_dimension(child.style.width, w, child.intrinsic_width()).unwrap_or(Fixed::ZERO),
        child.style.min_width,
        child.style.max_width,
        w,
        child.intrinsic_width(),
    );
    let abs_h = constrain_size(
        resolve_dimension(child.style.height, h, child.intrinsic_height()).unwrap_or(Fixed::ZERO),
        child.style.min_height,
        child.style.max_height,
        h,
        child.intrinsic_height(),
    );
    compute_node(child, abs_x, abs_y, abs_w, abs_h, false);
}

#[inline]
fn clamp_compressible_width(child: &LayoutNode, natural_w: Fixed, avail_w: Fixed) -> Fixed {
    if child.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH) {
        let floor = child.min_content_width.min(natural_w);
        natural_w.min(avail_w.max(floor))
    } else {
        natural_w
    }
}

fn layout_stack(node: &mut LayoutNode, inner: Rect) {
    let justify = node.style.justify;
    let align = node.style.align;
    let scrolls_x = node.flags.contains(LayoutFlags::SCROLLS_X);
    for child in &mut node.children {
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
        compute_node(
            child,
            inner.x + offset_x,
            inner.y + offset_y,
            child_w,
            child_h,
            false,
        );
    }
}

fn layout_line(children: &mut [LayoutNode], layout: LineLayout) {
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
    for child in children {
        if child.style.position == Position::Absolute {
            continue;
        }
        let (main, cross) = child_size(child, layout, flex_unit, &mut shrink);
        let item_cross_offset = match layout.align {
            AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
            AlignItems::FlexEnd => layout.line_cross - cross,
            AlignItems::Center => (layout.line_cross - cross) / 2,
        };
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
        compute_node(child, x, y, w, h, false);
        offset += main + axis.main_gap + distributed_gap;
    }
}

fn justify_spacing(
    justify: JustifyContent,
    free_space: Fixed,
    item_count: usize,
) -> (Fixed, Fixed) {
    match justify {
        JustifyContent::FlexStart => (Fixed::ZERO, Fixed::ZERO),
        JustifyContent::FlexEnd => (free_space, Fixed::ZERO),
        JustifyContent::Center => (free_space / 2, Fixed::ZERO),
        JustifyContent::SpaceBetween if item_count > 1 => {
            (Fixed::ZERO, free_space / (item_count as i32 - 1))
        }
        JustifyContent::SpaceAround if item_count > 0 => {
            let gap = free_space / item_count as i32;
            (gap / 2, gap)
        }
        JustifyContent::SpaceEvenly => {
            let gap = free_space / (item_count as i32 + 1);
            (gap, gap)
        }
        JustifyContent::SpaceBetween | JustifyContent::SpaceAround => (Fixed::ZERO, Fixed::ZERO),
    }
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
        Dimension::Auto | Dimension::Content => measured.unwrap_or(Fixed::ZERO),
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
struct ShrinkPlan {
    fraction: Fixed,
    active_weight: Fixed,
    active_reduction: Fixed,
}

impl ShrinkPlan {
    fn cursor(self) -> ShrinkCursor {
        ShrinkCursor {
            plan: self,
            remaining_weight: self.active_weight,
            remaining_reduction: self.active_reduction,
        }
    }
}

struct ShrinkCursor {
    plan: ShrinkPlan,
    remaining_weight: Fixed,
    remaining_reduction: Fixed,
}

fn shrink_params(child: &LayoutNode, axis: FlexAxis) -> (Fixed, Fixed) {
    let (style_min, _) = main_bounds(child, axis.is_row, axis.main_size);
    let authored = child.style.shrink.max(Fixed::ZERO);
    if authored > Fixed::ZERO {
        (authored, style_min)
    } else if axis.is_row
        && !axis.scrolls_x
        && child.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH)
    {
        (Fixed::ONE, style_min.max(child.min_content_width))
    } else {
        (Fixed::ZERO, style_min)
    }
}

impl ShrinkCursor {
    fn apply(&mut self, child: &LayoutNode, axis: FlexAxis, base: Fixed) -> Fixed {
        let (factor, min) = shrink_params(child, axis);
        if factor <= Fixed::ZERO || base <= min || self.plan.fraction <= Fixed::ZERO {
            return base;
        }

        let weight = base * factor;
        if base - weight * self.plan.fraction < min {
            return min;
        }

        let reduction =
            if self.remaining_weight <= Fixed::ZERO || weight >= self.remaining_weight {
                self.remaining_reduction
            } else {
                let numerator = Fixed64::from(self.remaining_reduction) * Fixed64::from(weight);
                Fixed::from(numerator / Fixed64::from(self.remaining_weight))
            }
            .min(base - min);
        self.remaining_weight -= weight;
        self.remaining_reduction -= reduction;
        constrain_main(
            child,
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
    fraction: Fixed,
) -> (Fixed, Fixed) {
    let mut frozen_reduction = Fixed::ZERO;
    let mut active_weight = Fixed::ZERO;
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
        if base - weight * fraction < min {
            frozen_reduction += base - min;
        } else {
            active_weight += weight;
        }
    }
    (frozen_reduction, active_weight)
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

    let (_, initial_weight) = partition_shrink(children, axis, flex_unit, Fixed::ZERO);
    if initial_weight <= Fixed::ZERO {
        return ShrinkPlan::default();
    }

    let mut fraction = overflow / initial_weight;
    for _ in 0..children.len() {
        let (frozen_reduction, active_weight) =
            partition_shrink(children, axis, flex_unit, fraction);
        if active_weight <= Fixed::ZERO {
            return ShrinkPlan {
                fraction,
                active_weight,
                active_reduction: (overflow - frozen_reduction).max(Fixed::ZERO),
            };
        }
        let next = (overflow - frozen_reduction).max(Fixed::ZERO) / active_weight;
        if next == fraction {
            return ShrinkPlan {
                fraction,
                active_weight,
                active_reduction: (overflow - frozen_reduction).max(Fixed::ZERO),
            };
        }
        fraction = next;
    }

    let (frozen_reduction, active_weight) = partition_shrink(children, axis, flex_unit, fraction);
    ShrinkPlan {
        fraction,
        active_weight,
        active_reduction: (overflow - frozen_reduction).max(Fixed::ZERO),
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
    let mut unit = available / grow_total;
    for _ in 0..children.len() {
        let mut bounded_total = Fixed::ZERO;
        let mut active_grow = Fixed::ZERO;
        for child in children {
            let grow = effective_grow(child, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds(child, is_row, main_size);
            if proposed < min {
                bounded_total += min;
            } else if max.is_some_and(|max| proposed > max) {
                bounded_total += max.unwrap_or(Fixed::ZERO);
            } else {
                active_grow += grow;
            }
        }
        if active_grow <= Fixed::ZERO {
            break;
        }
        let next = (available - bounded_total).max(Fixed::ZERO) / active_grow;
        if next == unit {
            break;
        }
        unit = next;
    }
    unit
}

fn effective_grow(child: &LayoutNode, is_row: bool) -> Fixed {
    let dimension = if is_row {
        child.style.width
    } else {
        child.style.height
    };
    if dimension != Dimension::Auto {
        return Fixed::ZERO;
    }
    if child.style.grow > Fixed::ZERO {
        return child.style.grow;
    }
    let propagated = if is_row {
        child.flags.contains(LayoutFlags::FLEX_WIDTH)
    } else {
        child.flags.contains(LayoutFlags::FLEX_HEIGHT)
    };
    if propagated { Fixed::ONE } else { Fixed::ZERO }
}

fn flexible(child: &LayoutNode, is_row: bool) -> bool {
    effective_grow(child, is_row) > Fixed::ZERO
}

fn natural_main_size(child: &LayoutNode, is_row: bool, main_size: Fixed) -> Option<Fixed> {
    let (dimension, measured) = if is_row {
        (child.style.width, child.measured_width())
    } else {
        (child.style.height, child.measured_height())
    };
    resolve_dimension(dimension, main_size, measured)
}

fn constrain_main(child: &LayoutNode, is_row: bool, size: Fixed, parent: Fixed) -> Fixed {
    let (min, max, measured) = if is_row {
        (
            child.style.min_width,
            child.style.max_width,
            child.measured_width(),
        )
    } else {
        (
            child.style.min_height,
            child.style.max_height,
            child.measured_height(),
        )
    };
    constrain_size(size, min, max, parent, measured)
}

fn main_bounds(child: &LayoutNode, is_row: bool, parent: Fixed) -> (Fixed, Option<Fixed>) {
    let (min, max, measured) = if is_row {
        (
            child.style.min_width,
            child.style.max_width,
            child.measured_width(),
        )
    } else {
        (
            child.style.min_height,
            child.style.max_height,
            child.measured_height(),
        )
    };
    constraint_bounds(min, max, parent, measured)
}

fn constrain_size(
    size: Fixed,
    min: Dimension,
    max: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> Fixed {
    let (min, max) = constraint_bounds(min, max, parent, intrinsic);
    size.min(max.unwrap_or(Fixed::MAX)).max(min)
}

fn constraint_bounds(
    min: Dimension,
    max: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> (Fixed, Option<Fixed>) {
    let min = resolve_constraint(min, parent, intrinsic)
        .unwrap_or(Fixed::ZERO)
        .max(Fixed::ZERO);
    let max = resolve_constraint(max, parent, intrinsic).map(|max| max.max(min));
    (min, max)
}

fn resolve_constraint(
    dimension: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> Option<Fixed> {
    match dimension {
        Dimension::Auto => None,
        Dimension::Content => intrinsic,
        Dimension::Px(_) | Dimension::Percent(_) => dimension.resolve(parent),
    }
}

fn resolve_dimension(
    dimension: Dimension,
    parent: Fixed,
    intrinsic: Option<Fixed>,
) -> Option<Fixed> {
    match dimension {
        Dimension::Content => Some(intrinsic.unwrap_or(Fixed::ZERO)),
        Dimension::Auto => intrinsic,
        Dimension::Px(_) | Dimension::Percent(_) => dimension.resolve(parent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::layout::{LayoutStyle, Padding};

    #[test]
    fn align_stretch_overrides_intrinsic_cross_size_only_for_auto() {
        let mut column = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            align: AlignItems::Stretch,
            width: Dimension::px(200),
            height: Dimension::px(120),
            ..Default::default()
        });

        let mut auto_text = LayoutNode::new(LayoutStyle::default());
        auto_text.set_intrinsic_size(Fixed::from_int(48), Fixed::from_int(16));

        let mut capped_text = LayoutNode::new(LayoutStyle {
            max_width: Dimension::px(120),
            ..Default::default()
        });
        capped_text.set_intrinsic_size(Fixed::from_int(48), Fixed::from_int(16));

        let mut explicit_text = LayoutNode::new(LayoutStyle {
            width: Dimension::px(72),
            ..Default::default()
        });
        explicit_text.set_intrinsic_size(Fixed::from_int(48), Fixed::from_int(16));

        column.add_child(auto_text);
        column.add_child(capped_text);
        column.add_child(explicit_text);

        compute_layout(
            &mut column,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(200),
            Fixed::from_int(120),
        );

        assert_eq!(column.children[0].rect, Rect::new(0, 0, 200, 16));
        assert_eq!(column.children[1].rect, Rect::new(0, 16, 120, 16));
        assert_eq!(column.children[2].rect, Rect::new(0, 32, 72, 16));
    }

    #[test]
    fn stack_overlays_children_with_alignment_and_stretch() {
        let mut stack = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Stack,
            justify: JustifyContent::Center,
            align: AlignItems::Center,
            padding: Padding::hv(10, 5),
            width: Dimension::px(120),
            height: Dimension::px(70),
            ..Default::default()
        });

        // Auto without intrinsic fills content_rect (100x60 at (10, 5))
        let fill_layer = LayoutNode::new(LayoutStyle::default());
        // Intrinsic text stays natural size and centers inside content_rect
        let mut label = LayoutNode::new(LayoutStyle::default());
        label.set_intrinsic_size(Fixed::from_int(40), Fixed::from_int(20));
        // Absolute child positions relative to border box (0, 0, 120, 70)
        let badge = LayoutNode::new(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::px(4),
            top: Dimension::px(6),
            width: Dimension::px(12),
            height: Dimension::px(12),
            ..Default::default()
        });

        stack.add_child(fill_layer);
        stack.add_child(label);
        stack.add_child(badge);

        compute_layout(
            &mut stack,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(120),
            Fixed::from_int(70),
        );

        assert_eq!(stack.children[0].rect, Rect::new(10, 5, 100, 60));
        assert_eq!(stack.children[1].rect, Rect::new(40, 25, 40, 20));
        assert_eq!(stack.children[2].rect, Rect::new(4, 6, 12, 12));

        // With AlignItems::Stretch, intrinsic Auto child stretches to fill content_rect
        stack.style.align = AlignItems::Stretch;
        compute_layout(
            &mut stack,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(120),
            Fixed::from_int(70),
        );
        assert_eq!(stack.children[1].rect, Rect::new(10, 5, 100, 60));
    }

    #[test]
    fn containers_hug_content_and_propagate_flexibility_per_axis() {
        // Column (200x160) containing:
        //   0: Row (height: Auto) with fixed 40x20 child, grow:1 spacer, fixed 30x24 child
        //      -> hugs height 24px, flexes horizontally to 200px
        //   1: Nested Column -> Column -> child(grow: 1)
        //      -> propagates flex vertically through both wrapper Columns with zero grow on wrappers
        //   2: Footer Row (height: Auto) with fixed 50x18 child -> hugs height 18px
        let mut root = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            width: Dimension::px(200),
            height: Dimension::px(160),
            row_gap: Dimension::px(4),
            ..Default::default()
        });

        let mut header = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Row,
            ..Default::default()
        });
        header.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(40),
            height: Dimension::px(20),
            ..Default::default()
        }));
        header.add_child(LayoutNode::new(LayoutStyle {
            grow: Fixed::ONE,
            ..Default::default()
        }));
        header.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(30),
            height: Dimension::px(24),
            ..Default::default()
        }));

        let mut outer_wrapper = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            ..Default::default()
        });
        let mut inner_wrapper = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            ..Default::default()
        });
        inner_wrapper.add_child(LayoutNode::new(LayoutStyle {
            grow: Fixed::ONE,
            ..Default::default()
        }));
        outer_wrapper.add_child(inner_wrapper);

        let mut footer = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Row,
            ..Default::default()
        });
        footer.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(50),
            height: Dimension::px(18),
            ..Default::default()
        }));

        root.add_child(header);
        root.add_child(outer_wrapper);
        root.add_child(footer);

        compute_layout(
            &mut root,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(200),
            Fixed::from_int(160),
        );

        // Header hugs height = 24, fills width = 200; spacer pushes right child to x = 170
        assert_eq!(root.children[0].rect, Rect::new(0, 0, 200, 24));
        assert_eq!(root.children[0].children[2].rect, Rect::new(170, 0, 30, 24));
        // Middle nested wrapper claims remaining 160 - 24 - 18 - 8 = 110px
        assert_eq!(root.children[1].rect, Rect::new(0, 28, 200, 110));
        assert_eq!(
            root.children[1].children[0].children[0].rect,
            Rect::new(0, 28, 200, 110)
        );
        // Footer hugs height = 18 at bottom (y = 142)
        assert_eq!(root.children[2].rect, Rect::new(0, 142, 200, 18));
    }

    #[test]
    fn auto_text_clamps_to_column_and_stack_without_stretching_short_text() {
        let mut column = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            align: AlignItems::Center,
            padding: Padding::hv(10, 0),
            width: Dimension::px(100),
            height: Dimension::px(120),
            ..Default::default()
        });

        let mut short_text = LayoutNode::new(LayoutStyle::default());
        short_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        short_text.set_intrinsic_size(Fixed::from_int(30), Fixed::from_int(14));

        let mut long_text = LayoutNode::new(LayoutStyle::default());
        long_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        long_text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));

        let mut content_text = LayoutNode::new(LayoutStyle {
            width: Dimension::Content,
            ..Default::default()
        });
        content_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        content_text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));

        column.add_child(short_text);
        column.add_child(long_text);
        column.add_child(content_text);

        compute_layout(
            &mut column,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(120),
        );

        // inner_w = 80: short stays compact and centered, long clamps to 80, Content opts out.
        assert_eq!(column.children[0].rect, Rect::new(35, 0, 30, 14));
        assert_eq!(column.children[1].rect, Rect::new(10, 14, 80, 14));
        assert_eq!(column.children[2].rect, Rect::new(-20, 28, 140, 14));

        let mut stack = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Stack,
            justify: JustifyContent::Center,
            align: AlignItems::Center,
            padding: Padding::hv(10, 0),
            width: Dimension::px(100),
            height: Dimension::px(60),
            ..Default::default()
        });

        let mut stack_short = LayoutNode::new(LayoutStyle::default());
        stack_short.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        stack_short.set_intrinsic_size(Fixed::from_int(30), Fixed::from_int(14));

        let mut stack_long = LayoutNode::new(LayoutStyle::default());
        stack_long.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        stack_long.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));

        stack.add_child(stack_short);
        stack.add_child(stack_long);

        compute_layout(
            &mut stack,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(60),
        );

        assert_eq!(stack.children[0].rect, Rect::new(35, 23, 30, 14));
        assert_eq!(stack.children[1].rect, Rect::new(10, 23, 80, 14));
    }

    #[test]
    fn auto_text_shrinks_in_row_while_preserving_fixed_siblings_and_content_opt_out() {
        let mut row = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Row,
            column_gap: Dimension::px(8),
            width: Dimension::px(120),
            height: Dimension::px(40),
            ..Default::default()
        });

        let icon = LayoutNode::new(LayoutStyle {
            width: Dimension::px(20),
            height: Dimension::px(20),
            ..Default::default()
        });
        let mut label = LayoutNode::new(LayoutStyle::default());
        label.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        label.set_intrinsic_size(Fixed::from_int(160), Fixed::from_int(14));
        let mut button = LayoutNode::new(LayoutStyle::default());
        button.set_intrinsic_size(Fixed::from_int(36), Fixed::from_int(28));

        row.add_child(icon);
        row.add_child(label);
        row.add_child(button);

        compute_layout(
            &mut row,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(120),
            Fixed::from_int(40),
        );

        // 120 - 20 (icon) - 36 (button) - 16 (2 gaps) = 48px remaining for text.
        assert_eq!(row.children[0].rect, Rect::new(0, 0, 20, 20));
        assert_eq!(row.children[1].rect, Rect::new(28, 0, 48, 14));
        assert_eq!(row.children[2].rect, Rect::new(84, 0, 36, 28));

        // Explicit Dimension::Content opts out of automatic shrinking.
        row.children[1].style.width = Dimension::Content;
        compute_layout(
            &mut row,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(120),
            Fixed::from_int(40),
        );
        assert_eq!(row.children[1].rect.w, Fixed::from_int(160));
    }

    #[test]
    fn horizontal_scroll_container_does_not_clamp_or_shrink_auto_text() {
        let mut col = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            width: Dimension::px(80),
            height: Dimension::px(40),
            ..Default::default()
        });
        col.flags.set(LayoutFlags::SCROLLS_X, true);
        let mut text = LayoutNode::new(LayoutStyle::default());
        text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));
        col.add_child(text);

        compute_layout(
            &mut col,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(80),
            Fixed::from_int(40),
        );
        assert_eq!(col.children[0].rect.w, Fixed::from_int(140));

        let mut row = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Row,
            width: Dimension::px(80),
            height: Dimension::px(40),
            ..Default::default()
        });
        row.flags.set(LayoutFlags::SCROLLS_X, true);
        let mut row_text = LayoutNode::new(LayoutStyle::default());
        row_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        row_text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));
        row.add_child(row_text);

        compute_layout(
            &mut row,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(80),
            Fixed::from_int(40),
        );
        assert_eq!(row.children[0].rect.w, Fixed::from_int(140));
    }

    #[test]
    fn nested_auto_containers_compress_text_down_to_incompressible_floor() {
        // Row(140, gap: 8) { Icon(24), Column { Fixed(60), Text(200) } }
        let mut row = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Row,
            column_gap: Dimension::px(8),
            width: Dimension::px(140),
            height: Dimension::px(80),
            ..Default::default()
        });
        row.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(24),
            height: Dimension::px(24),
            ..Default::default()
        }));
        let mut nested_col = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            ..Default::default()
        });
        nested_col.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(60),
            height: Dimension::px(12),
            ..Default::default()
        }));
        let mut long_text = LayoutNode::new(LayoutStyle::default());
        long_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        long_text.set_intrinsic_size(Fixed::from_int(200), Fixed::from_int(14));
        nested_col.add_child(long_text);
        row.add_child(nested_col);

        compute_layout(
            &mut row,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(140),
            Fixed::from_int(80),
        );
        // Column compresses to 140 - 24 - 8 = 108px, and its Text clamps to 108px.
        assert_eq!(row.children[1].rect.w, Fixed::from_int(108));
        assert_eq!(row.children[1].children[1].rect.w, Fixed::from_int(108));

        // When Row narrows below 24 + 8 + 60 = 92px, Column stops at its 60px fixed-child floor.
        row.style.width = Dimension::px(70);
        compute_layout(
            &mut row,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(70),
            Fixed::from_int(80),
        );
        assert_eq!(row.children[1].rect.w, Fixed::from_int(60));
        assert_eq!(row.children[1].children[0].rect.w, Fixed::from_int(60));
        assert_eq!(row.children[1].children[1].rect.w, Fixed::from_int(60));

        // Centered Column(100) { View(padding: 8) { Text } }:
        // short text stays compact & centered; long text clamps card to 100 and text to 84.
        let mut centered = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Column,
            align: AlignItems::Center,
            width: Dimension::px(100),
            height: Dimension::px(120),
            ..Default::default()
        });
        let mut short_card = LayoutNode::new(LayoutStyle {
            padding: Padding::all(Dimension::px(8)),
            ..Default::default()
        });
        let mut short_label = LayoutNode::new(LayoutStyle::default());
        short_label.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        short_label.set_intrinsic_size(Fixed::from_int(24), Fixed::from_int(14));
        short_card.add_child(short_label);

        let mut long_card = LayoutNode::new(LayoutStyle {
            padding: Padding::all(Dimension::px(8)),
            ..Default::default()
        });
        let mut long_label = LayoutNode::new(LayoutStyle::default());
        long_label.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        long_label.set_intrinsic_size(Fixed::from_int(180), Fixed::from_int(14));
        long_card.add_child(long_label);

        centered.add_child(short_card);
        centered.add_child(long_card);

        compute_layout(
            &mut centered,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(120),
        );
        assert_eq!(centered.children[0].rect, Rect::new(30, 0, 40, 30));
        assert_eq!(centered.children[1].rect, Rect::new(0, 30, 100, 30));
        assert_eq!(
            centered.children[1].children[0].rect,
            Rect::new(8, 38, 84, 14)
        );
    }

    #[test]
    fn solve_fixed_box_leaf_matches_compute_layout_across_containers_and_rejects_moving_siblings() {
        let justifies = [
            JustifyContent::FlexStart,
            JustifyContent::FlexEnd,
            JustifyContent::Center,
            JustifyContent::SpaceBetween,
            JustifyContent::SpaceAround,
            JustifyContent::SpaceEvenly,
        ];
        let aligns = [
            AlignItems::FlexStart,
            AlignItems::FlexEnd,
            AlignItems::Center,
            AlignItems::Stretch,
        ];
        let directions = [
            FlexDirection::Row,
            FlexDirection::Column,
            FlexDirection::Stack,
        ];

        // 1. Sole flow child inside fixed-box Row / Column / Stack across all justify/align pairs.
        for direction in directions {
            for justify in justifies {
                for align in aligns {
                    let parent_style = LayoutStyle {
                        direction,
                        justify,
                        align,
                        padding: Padding::hv_px(4, 3),
                        width: Dimension::px(120),
                        height: Dimension::px(40),
                        ..Default::default()
                    };
                    let initial_child = LayoutStyle {
                        width: Dimension::px(30),
                        height: Dimension::px(10),
                        ..Default::default()
                    };
                    let mut tree = LayoutNode::new(parent_style);
                    tree.add_child(LayoutNode::new(initial_child));
                    compute_layout(&mut tree, 5.into(), 7.into(), 200.into(), 100.into());

                    for next_child in [
                        LayoutStyle {
                            width: Dimension::px(95),
                            height: Dimension::px(12),
                            ..Default::default()
                        },
                        LayoutStyle {
                            width: Dimension::px(0),
                            height: Dimension::Auto,
                            ..Default::default()
                        },
                        LayoutStyle {
                            width: Dimension::Percent(Fixed::from_f32(0.5)),
                            height: Dimension::px(24),
                            min_width: Dimension::px(20),
                            max_width: Dimension::px(50),
                            ..Default::default()
                        },
                    ] {
                        let local = solve_fixed_box_leaf(&tree, 0, next_child)
                            .expect("sole child in fixed box must solve locally");
                        let mut full = LayoutNode::new(parent_style);
                        full.add_child(LayoutNode::new(next_child));
                        compute_layout(&mut full, 5.into(), 7.into(), 200.into(), 100.into());
                        assert_eq!(
                            local, full.children[0].rect,
                            "mismatch for dir={direction:?} justify={justify:?} align={align:?}"
                        );
                    }
                }
            }
        }

        // 2. Multi-child Row: last child solves under FlexStart; earlier sibling is rejected.
        let row_style = LayoutStyle {
            direction: FlexDirection::Row,
            justify: JustifyContent::FlexStart,
            align: AlignItems::Center,
            column_gap: Dimension::px(6),
            width: Dimension::px(160),
            height: Dimension::px(24),
            ..Default::default()
        };
        let mut row = LayoutNode::new(row_style);
        row.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(30),
            height: Dimension::px(12),
            ..Default::default()
        }));
        row.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(40),
            height: Dimension::px(10),
            ..Default::default()
        }));
        compute_layout(&mut row, 0.into(), 0.into(), 160.into(), 24.into());
        assert!(
            solve_fixed_box_leaf(
                &row,
                0,
                LayoutStyle {
                    width: Dimension::px(50),
                    height: Dimension::px(12),
                    ..Default::default()
                }
            )
            .is_none(),
            "non-last flow child must fall back because it shifts later siblings"
        );
        let next_last = LayoutStyle {
            width: Dimension::px(85),
            height: Dimension::px(16),
            ..Default::default()
        };
        let local_last = solve_fixed_box_leaf(&row, 1, next_last).expect("last child solves");
        let mut full_row = LayoutNode::new(row_style);
        full_row.add_child(LayoutNode::new(row.children[0].style));
        full_row.add_child(LayoutNode::new(next_last));
        compute_layout(&mut full_row, 0.into(), 0.into(), 160.into(), 24.into());
        assert_eq!(local_last, full_row.children[1].rect);

        // 3. Auto-sized parent or Wrap parent must be rejected.
        let mut auto_parent = LayoutNode::new(LayoutStyle {
            direction: FlexDirection::Row,
            width: Dimension::Auto,
            height: Dimension::px(20),
            ..Default::default()
        });
        auto_parent.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(20),
            height: Dimension::px(10),
            ..Default::default()
        }));
        compute_layout(&mut auto_parent, 0.into(), 0.into(), 100.into(), 20.into());
        assert!(
            solve_fixed_box_leaf(
                &auto_parent,
                0,
                LayoutStyle {
                    width: Dimension::px(40),
                    height: Dimension::px(10),
                    ..Default::default()
                }
            )
            .is_none()
        );
    }
}
