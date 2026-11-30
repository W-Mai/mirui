use crate::types::{Dimension, Fixed, Fixed64, Rect};

use super::node::{AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutNode, Position};

pub fn compute_layout(node: &mut LayoutNode, x: Fixed, y: Fixed, avail_w: Fixed, avail_h: Fixed) {
    measure_node(node);
    compute_node(node, x, y, avail_w, avail_h, true);
}

fn measure_node(node: &mut LayoutNode) {
    node.content_width = None;
    node.content_height = None;
    node.flex_width = false;
    node.flex_height = false;

    if node.children.is_empty() {
        return;
    }

    for child in &mut node.children {
        measure_node(child);
    }

    let dir = node.style.direction;
    let mut flow_count = 0usize;
    let mut inner_w = Fixed::ZERO;
    let mut inner_h = Fixed::ZERO;
    let mut any_flex_x = false;
    let mut any_flex_y = false;

    for child in &node.children {
        if child.style.position == Position::Absolute {
            continue;
        }
        flow_count += 1;

        let child_flex_x = child.style.width == Dimension::Auto
            && (child.flex_width || (dir == FlexDirection::Row && child.style.grow > Fixed::ZERO));
        let child_flex_y = child.style.height == Dimension::Auto
            && (child.flex_height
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
                inner_h = inner_h.max(child_h);
            }
            FlexDirection::Column => {
                inner_w = inner_w.max(child_w);
                inner_h += child_h;
            }
            FlexDirection::Stack => {
                inner_w = inner_w.max(child_w);
                inner_h = inner_h.max(child_h);
            }
        }
    }

    if flow_count == 0 {
        return;
    }

    if flow_count > 1 {
        let gaps = (flow_count as i32) - 1;
        match dir {
            FlexDirection::Row => {
                if let Dimension::Px(gap) = node.style.column_gap {
                    inner_w += gap.max(Fixed::ZERO) * gaps;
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
        node.content_width = Some(node.intrinsic_width.map_or(total_w, |i| i.max(total_w)));
    }
    if total_h > Fixed::ZERO {
        node.content_height = Some(node.intrinsic_height.map_or(total_h, |i| i.max(total_h)));
    }
    node.flex_width = node.style.width == Dimension::Auto && any_flex_x;
    node.flex_height = node.style.height == Dimension::Auto && any_flex_y;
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
        resolve_dimension(node.style.width, avail_w, node.intrinsic_width).unwrap_or(avail_w)
    } else {
        avail_w
    };
    let natural_h = if resolve_self {
        resolve_dimension(node.style.height, avail_h, node.intrinsic_height).unwrap_or(avail_h)
    } else {
        avail_h
    };
    let w = constrain_size(
        natural_w,
        node.style.min_width,
        node.style.max_width,
        avail_w,
        node.intrinsic_width,
    );
    let h = constrain_size(
        natural_h,
        node.style.min_height,
        node.style.max_height,
        avail_h,
        node.intrinsic_height,
    );

    node.rect = Rect { x, y, w, h };

    if node.children.is_empty() {
        return;
    }

    let Rect {
        x: inner_x,
        y: inner_y,
        w: inner_w,
        h: inner_h,
    } = node.content_rect();

    let is_row = node.style.direction == FlexDirection::Row;
    let main_size = if is_row { inner_w } else { inner_h };
    let cross_size = if is_row { inner_h } else { inner_w };
    let main_gap = if is_row {
        node.style.column_gap.resolve(inner_w)
    } else {
        node.style.row_gap.resolve(inner_h)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);

    let cross_gap = if is_row {
        node.style.row_gap.resolve(inner_h)
    } else {
        node.style.column_gap.resolve(inner_w)
    }
    .unwrap_or(Fixed::ZERO)
    .max(Fixed::ZERO);

    for child in &mut node.children {
        if child.style.position == Position::Absolute {
            layout_absolute(child, x, y, w, h);
        }
    }

    if node.style.direction == FlexDirection::Stack {
        layout_stack(
            &mut node.children,
            inner_x,
            inner_y,
            inner_w,
            inner_h,
            node.style.justify,
            node.style.align,
        );
        return;
    }

    let should_wrap = node.style.wrap == FlexWrap::Wrap;
    let mut line_cursor = 0usize;
    let mut line_count = 0usize;
    while let Some(line) = next_line(
        &node.children,
        line_cursor,
        is_row,
        main_size,
        cross_size,
        main_gap,
        should_wrap,
    ) {
        line_count += 1;
        line_cursor = line.end;
    }
    if line_count == 0 {
        return;
    }

    line_cursor = 0;
    let mut cross_offset = Fixed::ZERO;
    while let Some(line) = next_line(
        &node.children,
        line_cursor,
        is_row,
        main_size,
        cross_size,
        main_gap,
        should_wrap,
    ) {
        let line_cross = if should_wrap && line_count > 1 {
            line.natural_cross
        } else {
            cross_size
        };
        layout_line(
            &mut node.children[line.start..line.end],
            LineLayout {
                inner_x,
                inner_y,
                is_row,
                main_size,
                cross_size,
                line_cross,
                line_offset: cross_offset,
                main_gap,
                justify: node.style.justify,
                align: node.style.align,
                item_count: line.item_count,
                single_line: !should_wrap || line_count <= 1,
            },
        );
        cross_offset += line_cross + cross_gap;
        line_cursor = line.end;
    }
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
    is_row: bool,
    main_size: Fixed,
    cross_size: Fixed,
    line_cross: Fixed,
    line_offset: Fixed,
    main_gap: Fixed,
    justify: JustifyContent,
    align: AlignItems,
    item_count: usize,
    single_line: bool,
}

fn next_line(
    children: &[LayoutNode],
    cursor: usize,
    is_row: bool,
    main_size: Fixed,
    cross_size: Fixed,
    main_gap: Fixed,
    should_wrap: bool,
) -> Option<Line> {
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
        let basis = wrap_basis_main(child, is_row, main_size);
        let candidate = if item_count == 0 {
            basis
        } else {
            used_main + main_gap + basis
        };
        if should_wrap && item_count > 0 && candidate > main_size {
            break;
        }
        used_main = candidate;
        natural_cross = natural_cross.max(natural_cross_size(child, is_row, cross_size));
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
        resolve_dimension(child.style.width, w, child.intrinsic_width).unwrap_or(Fixed::ZERO),
        child.style.min_width,
        child.style.max_width,
        w,
        child.intrinsic_width,
    );
    let abs_h = constrain_size(
        resolve_dimension(child.style.height, h, child.intrinsic_height).unwrap_or(Fixed::ZERO),
        child.style.min_height,
        child.style.max_height,
        h,
        child.intrinsic_height,
    );
    compute_node(child, abs_x, abs_y, abs_w, abs_h, false);
}

fn layout_stack(
    children: &mut [LayoutNode],
    inner_x: Fixed,
    inner_y: Fixed,
    inner_w: Fixed,
    inner_h: Fixed,
    justify: JustifyContent,
    align: AlignItems,
) {
    for child in children {
        if child.style.position == Position::Absolute {
            continue;
        }
        let is_container = !child.children.is_empty();
        let fill_x = child.style.width == Dimension::Auto
            && (align == AlignItems::Stretch
                || child.flex_width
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
                || child.flex_height
                || (is_container && align == AlignItems::FlexStart));
        let natural_w = if fill_x {
            inner_w
        } else {
            resolve_dimension(child.style.width, inner_w, child.measured_width()).unwrap_or(inner_w)
        };
        let natural_h = if fill_y {
            inner_h
        } else {
            resolve_dimension(child.style.height, inner_h, child.measured_height())
                .unwrap_or(inner_h)
        };
        let child_w = constrain_size(
            natural_w,
            child.style.min_width,
            child.style.max_width,
            inner_w,
            child.measured_width(),
        );
        let child_h = constrain_size(
            natural_h,
            child.style.min_height,
            child.style.max_height,
            inner_h,
            child.measured_height(),
        );
        let offset_x = match justify {
            JustifyContent::Center => (inner_w - child_w) / 2,
            JustifyContent::FlexEnd => inner_w - child_w,
            JustifyContent::FlexStart
            | JustifyContent::SpaceBetween
            | JustifyContent::SpaceAround
            | JustifyContent::SpaceEvenly => Fixed::ZERO,
        };
        let offset_y = match align {
            AlignItems::Center => (inner_h - child_h) / 2,
            AlignItems::FlexEnd => inner_h - child_h,
            AlignItems::FlexStart | AlignItems::Stretch => Fixed::ZERO,
        };
        compute_node(
            child,
            inner_x + offset_x,
            inner_y + offset_y,
            child_w,
            child_h,
            false,
        );
    }
}

fn layout_line(children: &mut [LayoutNode], layout: LineLayout) {
    let mut fixed_total = Fixed::ZERO;
    let mut grow_total = Fixed::ZERO;
    for child in children.iter() {
        if child.style.position == Position::Absolute {
            continue;
        }
        let grow = effective_grow(child, layout.is_row);
        if grow > Fixed::ZERO {
            grow_total += grow;
        } else {
            fixed_total += wrap_basis_main(child, layout.is_row, layout.main_size);
        }
    }

    let gap_total = if layout.item_count > 1 {
        layout.main_gap * (layout.item_count as i32 - 1)
    } else {
        Fixed::ZERO
    };
    let remaining = (layout.main_size - fixed_total - gap_total).max(Fixed::ZERO);
    let flex_unit = resolve_flex_unit(
        children,
        layout.is_row,
        layout.main_size,
        remaining,
        grow_total,
    );

    let mut total_main = gap_total;
    for child in children.iter() {
        if child.style.position != Position::Absolute {
            total_main += base_main_size(child, layout.is_row, layout.main_size, flex_unit);
        }
    }
    let shrink_plan = resolve_shrink_plan(
        children,
        layout.is_row,
        layout.main_size,
        flex_unit,
        (total_main - layout.main_size).max(Fixed::ZERO),
    );

    total_main = gap_total;
    let mut shrink = shrink_plan.cursor();
    for child in children.iter() {
        if child.style.position != Position::Absolute {
            total_main += child_size(child, layout, flex_unit, &mut shrink).0;
        }
    }

    let free_space = (layout.main_size - total_main).max(Fixed::ZERO);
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
        let (x, y, w, h) = if layout.is_row {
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
        offset += main + layout.main_gap + distributed_gap;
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
    let base_main = base_main_size(child, layout.is_row, layout.main_size, flex_unit);
    let main = shrink.apply(child, layout.is_row, layout.main_size, base_main);

    let (cross_dimension, min_cross, max_cross, cross_measured, cross_flex) = if layout.is_row {
        (
            child.style.height,
            child.style.min_height,
            child.style.max_height,
            child.measured_height(),
            child.flex_height,
        )
    } else {
        (
            child.style.width,
            child.style.min_width,
            child.style.max_width,
            child.measured_width(),
            child.flex_width,
        )
    };
    let is_container = !child.children.is_empty();
    let container_fills_cross = is_container
        && ((layout.align == AlignItems::FlexStart && layout.single_line)
            || (!layout.is_row
                && child.style.direction == FlexDirection::Row
                && child.style.justify != JustifyContent::FlexStart));
    let stretch_cross = cross_dimension == Dimension::Auto
        && (layout.align == AlignItems::Stretch || cross_flex || container_fills_cross);
    let natural_cross = if stretch_cross {
        layout.line_cross
    } else {
        resolve_dimension(cross_dimension, layout.cross_size, cross_measured)
            .unwrap_or(layout.line_cross)
    };
    let cross = constrain_size(
        natural_cross,
        min_cross,
        max_cross,
        layout.cross_size,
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

fn natural_cross_size(child: &LayoutNode, is_row: bool, cross_size: Fixed) -> Fixed {
    let (dimension, min, max, measured) = if is_row {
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
    let natural = match dimension {
        Dimension::Auto | Dimension::Content => measured.unwrap_or(Fixed::ZERO),
        Dimension::Px(_) | Dimension::Percent(_) => {
            dimension.resolve(cross_size).unwrap_or(Fixed::ZERO)
        }
    };
    constrain_size(natural, min, max, cross_size, measured)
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

impl ShrinkCursor {
    fn apply(&mut self, child: &LayoutNode, is_row: bool, main_size: Fixed, base: Fixed) -> Fixed {
        let factor = child.style.shrink.max(Fixed::ZERO);
        let (min, _) = main_bounds(child, is_row, main_size);
        if factor <= Fixed::ZERO || base <= min || self.plan.fraction <= Fixed::ZERO {
            return base;
        }

        let weight = base * factor;
        if base - weight * self.plan.fraction < min {
            return min;
        }

        let reduction = if weight >= self.remaining_weight {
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
            is_row,
            (base - reduction).max(Fixed::ZERO),
            main_size,
        )
    }
}

fn resolve_shrink_plan(
    children: &[LayoutNode],
    is_row: bool,
    main_size: Fixed,
    flex_unit: Fixed,
    overflow: Fixed,
) -> ShrinkPlan {
    if overflow <= Fixed::ZERO {
        return ShrinkPlan::default();
    }

    let mut active_weight = Fixed::ZERO;
    for child in children {
        if child.style.position == Position::Absolute || child.style.shrink <= Fixed::ZERO {
            continue;
        }
        let base = base_main_size(child, is_row, main_size, flex_unit);
        let (min, _) = main_bounds(child, is_row, main_size);
        if base > min {
            active_weight += base * child.style.shrink;
        }
    }
    if active_weight <= Fixed::ZERO {
        return ShrinkPlan::default();
    }

    let mut fraction = overflow / active_weight;
    for _ in 0..children.len() {
        let mut frozen_reduction = Fixed::ZERO;
        active_weight = Fixed::ZERO;
        for child in children {
            if child.style.position == Position::Absolute || child.style.shrink <= Fixed::ZERO {
                continue;
            }
            let base = base_main_size(child, is_row, main_size, flex_unit);
            let (min, _) = main_bounds(child, is_row, main_size);
            if base <= min {
                continue;
            }
            let weight = base * child.style.shrink;
            if base - weight * fraction < min {
                frozen_reduction += base - min;
            } else {
                active_weight += weight;
            }
        }
        if active_weight <= Fixed::ZERO {
            break;
        }
        let next = (overflow - frozen_reduction).max(Fixed::ZERO) / active_weight;
        if next == fraction {
            break;
        }
        fraction = next;
    }

    let mut frozen_reduction = Fixed::ZERO;
    active_weight = Fixed::ZERO;
    for child in children {
        if child.style.position == Position::Absolute || child.style.shrink <= Fixed::ZERO {
            continue;
        }
        let base = base_main_size(child, is_row, main_size, flex_unit);
        let (min, _) = main_bounds(child, is_row, main_size);
        if base <= min {
            continue;
        }
        let weight = base * child.style.shrink;
        if base - weight * fraction < min {
            frozen_reduction += base - min;
        } else {
            active_weight += weight;
        }
    }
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
        child.flex_width
    } else {
        child.flex_height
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
}
