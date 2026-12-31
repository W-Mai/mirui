//! Flexbox line packing, water-filling grow distribution, and exact rational shrink solver.

use crate::types::{Dimension, Fixed};

use super::super::lookup::StyleLookup;
use super::super::math;
use super::super::style::{
    AlignItems, FlexDirection, JustifyContent, LayoutFlags, LayoutStyle, Position,
};
use super::super::tree::SnapshotNode;
use super::{
    align_offset, clamp_compressible_width, constrain_main, constrain_size, effective_grow,
    justify_spacing, main_bounds, natural_main_size, resolve_dimension,
    resolve_snapshot_rect_with_style,
};

#[derive(Clone, Copy)]
pub(crate) struct FlexAxis {
    pub(crate) is_row: bool,
    pub(crate) main_size: Fixed,
    pub(crate) cross_size: Fixed,
    pub(crate) main_gap: Fixed,
    pub(crate) should_wrap: bool,
    pub(crate) scrolls_x: bool,
    pub(crate) align: AlignItems,
}

#[derive(Clone, Copy)]
pub(crate) struct Line {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) item_count: usize,
    pub(crate) natural_cross: Fixed,
}

#[derive(Clone, Copy)]
pub(crate) struct LineLayout {
    pub(crate) inner_x: Fixed,
    pub(crate) inner_y: Fixed,
    pub(crate) axis: FlexAxis,
    pub(crate) line_cross: Fixed,
    pub(crate) line_offset: Fixed,
    pub(crate) justify: JustifyContent,
    pub(crate) align: AlignItems,
    pub(crate) item_count: usize,
    pub(crate) single_line: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ShrinkPlan {
    pub(crate) active_weight: Fixed,
    pub(crate) active_reduction: Fixed,
    pub(crate) all_frozen: bool,
}

impl ShrinkPlan {
    pub(crate) fn cursor(self) -> ShrinkCursor {
        ShrinkCursor {
            plan: self,
            remaining_weight: self.active_weight,
            remaining_reduction: self.active_reduction,
        }
    }
}

pub(crate) struct ShrinkCursor {
    plan: ShrinkPlan,
    remaining_weight: Fixed,
    remaining_reduction: Fixed,
}

impl ShrinkCursor {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &mut self,
        style: &LayoutStyle,
        flags: LayoutFlags,
        measured_w: Option<Fixed>,
        measured_h: Option<Fixed>,
        min_content_width: Fixed,
        axis: FlexAxis,
        base: Fixed,
    ) -> Fixed {
        let (factor, min) = shrink_params(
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
        constrain_main(
            style,
            measured_w,
            measured_h,
            axis.is_row,
            (base - reduction).max(min),
            axis.main_size,
        )
    }
}

pub(crate) fn shrink_params(
    style: &LayoutStyle,
    flags: LayoutFlags,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    min_content_width: Fixed,
    axis: FlexAxis,
) -> (Fixed, Fixed) {
    let (style_min, _) = main_bounds(style, measured_w, measured_h, axis.is_row, axis.main_size);
    let authored = style.shrink.max(Fixed::ZERO);
    if authored > Fixed::ZERO {
        (authored, style_min)
    } else if axis.is_row && !axis.scrolls_x && flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH) {
        (Fixed::ONE, style_min.max(min_content_width))
    } else {
        (Fixed::ZERO, style_min)
    }
}

pub(crate) fn next_line(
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
        let ratio = styles.aspect_ratio(child.entity);
        let basis = wrap_basis_main_with_ratio(child, &child_style, ratio, axis);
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
        natural_cross =
            natural_cross.max(natural_cross_size(child, &child_style, ratio, axis, basis));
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

pub(crate) fn layout_line(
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
        let grow = effective_grow(&child_style, child.flags, axis.is_row);
        if grow > Fixed::ZERO {
            grow_total += grow;
        } else {
            fixed_total += wrap_basis_main_with_ratio(
                child,
                &child_style,
                styles.aspect_ratio(child.entity),
                axis,
            );
        }
    }

    let gap_total = if layout.item_count > 1 {
        axis.main_gap * (layout.item_count as i32 - 1)
    } else {
        Fixed::ZERO
    };
    let remaining = (axis.main_size - fixed_total - gap_total).max(Fixed::ZERO);
    let flex_unit = resolve_flex_unit(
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
            total_main += base_main_size_with_ratio(
                child,
                &child_style,
                styles.aspect_ratio(child.entity),
                axis,
                flex_unit,
            );
        }
    }
    let shrink_plan = resolve_shrink_plan(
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
            total_main += child_size(
                child,
                &child_style,
                styles.aspect_ratio(child.entity),
                layout,
                flex_unit,
                &mut shrink,
            )
            .0;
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
        let ratio = styles.aspect_ratio(child.entity);
        let (main, cross) = child_size(child, &child_style, ratio, layout, flex_unit, &mut shrink);
        let item_align = child_style.align_self.unwrap_or(layout.align);
        let item_cross_offset = align_offset(item_align, layout.line_cross, cross);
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

fn child_size(
    child: &SnapshotNode,
    style: &LayoutStyle,
    ratio: Option<Fixed>,
    layout: LineLayout,
    flex_unit: Fixed,
    shrink: &mut ShrinkCursor,
) -> (Fixed, Fixed) {
    let axis = layout.axis;
    let base_main = base_main_size_with_ratio(child, style, ratio, axis, flex_unit);
    let main = shrink.apply(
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
    let item_align = style.align_self.unwrap_or(layout.align);
    // Because mirui defaults `AlignItems` to `FlexStart` (keeping leaf widgets like
    // `Text` and `Button` content-hugging), non-leaf containers automatically fill
    // the cross axis in single-line `FlexStart` containers (and `Row`s inside `Column`s
    // with non-start `justify`) so nested `Column { Row { ... } }` works without
    // repeating `width: Dimension::FULL` on every wrapper row.
    let is_container = !child.is_leaf();
    let has_active_ratio = ratio.is_some_and(|r| r.to_bits() > 0);
    let container_fills_cross = is_container
        && !has_active_ratio
        && ((item_align == AlignItems::FlexStart && layout.single_line)
            || (!axis.is_row
                && style.direction == FlexDirection::Row
                && style.justify != JustifyContent::FlexStart));
    let stretch_cross = cross_dimension == Dimension::Auto
        && (item_align == AlignItems::Stretch || cross_flex || container_fills_cross);
    let mut natural_cross = if stretch_cross {
        layout.line_cross
    } else if cross_dimension == Dimension::Auto
        && let Some(r) = ratio
        && r.to_bits() > 0
        && main > Fixed::ZERO
    {
        if axis.is_row {
            (main / r).max(Fixed::ZERO)
        } else {
            (main * r).max(Fixed::ZERO)
        }
    } else {
        resolve_dimension(cross_dimension, axis.cross_size, cross_measured)
            .unwrap_or(layout.line_cross)
    };
    if !axis.is_row && !axis.scrolls_x && !stretch_cross {
        natural_cross = clamp_compressible_width(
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

/// Derive a definite main-axis basis from a definite cross-axis extent when
/// `AspectRatio` is active and the main-axis dimension is `Dimension::Auto`.
#[inline]
fn aspect_derived_main(
    child: &SnapshotNode,
    style: &LayoutStyle,
    ratio: Option<Fixed>,
    axis: FlexAxis,
) -> Option<Fixed> {
    let r = ratio?;
    if r.to_bits() <= 0 {
        return None;
    }
    let main_dim = if axis.is_row {
        style.width
    } else {
        style.height
    };
    if main_dim != Dimension::Auto {
        return None;
    }
    let (cross_dim, min_cross, max_cross, cross_measured, cross_flex) = if axis.is_row {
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
    let item_align = style.align_self.unwrap_or(axis.align);
    let stretch_cross =
        cross_dim == Dimension::Auto && (item_align == AlignItems::Stretch || cross_flex);
    let cross = if stretch_cross {
        if axis.cross_size <= Fixed::ZERO {
            return None;
        }
        constrain_size(
            axis.cross_size,
            min_cross,
            max_cross,
            axis.cross_size,
            cross_measured,
        )
    } else if cross_dim != Dimension::Auto {
        let resolved = resolve_dimension(cross_dim, axis.cross_size, cross_measured)?;
        constrain_size(
            resolved,
            min_cross,
            max_cross,
            axis.cross_size,
            cross_measured,
        )
    } else {
        return None;
    };
    let derived = if axis.is_row {
        (cross * r).max(Fixed::ZERO)
    } else {
        (cross / r).max(Fixed::ZERO)
    };
    Some(constrain_main(
        style,
        child.measured_width(),
        child.measured_height(),
        axis.is_row,
        derived,
        axis.main_size,
    ))
}

#[inline]
pub(crate) fn wrap_basis_main_with_ratio(
    child: &SnapshotNode,
    style: &LayoutStyle,
    ratio: Option<Fixed>,
    axis: FlexAxis,
) -> Fixed {
    if effective_grow(style, child.flags, axis.is_row) <= Fixed::ZERO
        && let Some(derived) = aspect_derived_main(child, style, ratio, axis)
    {
        return derived;
    }
    wrap_basis_main(child, style, axis.is_row, axis.main_size)
}

#[inline]
pub(crate) fn wrap_basis_main(
    child: &SnapshotNode,
    style: &LayoutStyle,
    is_row: bool,
    main_size: Fixed,
) -> Fixed {
    if effective_grow(style, child.flags, is_row) > Fixed::ZERO {
        constrain_main(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            Fixed::ZERO,
            main_size,
        )
    } else {
        constrain_main(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            natural_main_size(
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

fn natural_cross_size(
    child: &SnapshotNode,
    style: &LayoutStyle,
    ratio: Option<Fixed>,
    axis: FlexAxis,
    main_basis: Fixed,
) -> Fixed {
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
    let mut natural = if dimension == Dimension::Auto
        && let Some(r) = ratio
        && r.to_bits() > 0
        && main_basis > Fixed::ZERO
    {
        if axis.is_row {
            (main_basis / r).max(Fixed::ZERO)
        } else {
            (main_basis * r).max(Fixed::ZERO)
        }
    } else {
        match dimension {
            Dimension::Auto | Dimension::Content | Dimension::Em(_) => {
                measured.unwrap_or(Fixed::ZERO)
            }
            Dimension::Px(_) | Dimension::Percent(_) => {
                dimension.resolve(axis.cross_size).unwrap_or(Fixed::ZERO)
            }
        }
    };
    if !axis.is_row && !axis.scrolls_x {
        natural = clamp_compressible_width(
            child.flags,
            child.min_content_width,
            natural,
            axis.cross_size,
        );
    }
    constrain_size(natural, min, max, axis.cross_size, measured)
}

#[inline]
pub(crate) fn base_main_size_with_ratio(
    child: &SnapshotNode,
    style: &LayoutStyle,
    ratio: Option<Fixed>,
    axis: FlexAxis,
    flex_unit: Fixed,
) -> Fixed {
    if effective_grow(style, child.flags, axis.is_row) <= Fixed::ZERO
        && let Some(derived) = aspect_derived_main(child, style, ratio, axis)
    {
        return derived;
    }
    base_main_size(child, style, axis.is_row, axis.main_size, flex_unit)
}

#[inline]
pub(crate) fn base_main_size(
    child: &SnapshotNode,
    style: &LayoutStyle,
    is_row: bool,
    main_size: Fixed,
    flex_unit: Fixed,
) -> Fixed {
    let grow = effective_grow(style, child.flags, is_row);
    if grow > Fixed::ZERO {
        constrain_main(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            flex_unit * grow,
            main_size,
        )
    } else {
        constrain_main(
            style,
            child.measured_width(),
            child.measured_height(),
            is_row,
            natural_main_size(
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

fn partition_shrink(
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
        let (factor, min) = shrink_params(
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
        let base = base_main_size_with_ratio(
            child,
            &style,
            styles.aspect_ratio(child.entity),
            axis,
            flex_unit,
        );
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

pub(crate) fn resolve_shrink_plan(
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
        let (factor, min) = shrink_params(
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
        let base = base_main_size_with_ratio(
            child,
            &style,
            styles.aspect_ratio(child.entity),
            axis,
            flex_unit,
        );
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
        let (frozen_reduction, next_weight) = partition_shrink(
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

pub(crate) fn resolve_flex_unit(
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
        return resolve_flex_unit_bitmask(
            children, styles, is_row, main_size, available, grow_total,
        );
    }
    resolve_flex_unit_large(children, styles, is_row, main_size, available, grow_total)
}

/// Exact CSS Flexbox §9.7 flexible-length resolution using a stack `u64` freeze mask
/// (zero heap allocation, one division per pass, at most `children.len()` passes).
fn resolve_flex_unit_bitmask(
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
            let grow = effective_grow(&style, child.flags, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds(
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
            let grow = effective_grow(&style, child.flags, is_row);
            active_grow -= grow;
            let (min, max) = main_bounds(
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

/// Zero-allocation fallback for flex lines with more than 64 children.
#[cold]
fn resolve_flex_unit_large(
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
            let grow = effective_grow(&style, child.flags, is_row);
            if grow <= Fixed::ZERO {
                continue;
            }
            let proposed = unit * grow;
            let (min, max) = main_bounds(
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
                let grow = effective_grow(&style, child.flags, is_row);
                if grow <= Fixed::ZERO {
                    continue;
                }
                let (min, _) = main_bounds(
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
                let grow = effective_grow(&style, child.flags, is_row);
                if grow <= Fixed::ZERO {
                    continue;
                }
                let (_, max) = main_bounds(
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
