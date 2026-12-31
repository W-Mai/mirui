//! Rounded display contour (`FollowContour`) chord fitting and cap clearance.

use crate::surface::DisplayContour;
use crate::types::{Dimension, Fixed, Point, Rect};
use crate::ui::{ConcentricRadius, ContourAxis, FollowContour};

use super::lookup::StyleLookup;
use super::safe_area::SafeAreaTable;
use super::solver::{constrain_size, resolve_dimension, static_min_bound};
use super::style::{AlignItems, FlexDirection, LayoutFlags, LayoutStyle, Position};
use super::tree::SnapshotNode;

/// Child corner geometry queried by [`FollowContour`] fitting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ChildCorner {
    #[default]
    Sharp,
    Fixed(Fixed),
    Concentric(ConcentricRadius),
}

#[inline]
pub(crate) const fn resolve_contour_axes(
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
pub(crate) struct ContourFitCtx {
    pub(crate) contour: DisplayContour,
    pub(crate) contour_origin: Point,
    pub(crate) enclosing_radius: Fixed,
    pub(crate) margin: Fixed,
    pub(crate) fit_x: bool,
    pub(crate) fit_y: bool,
    pub(crate) apply_caps: bool,
    pub(crate) in_scroll_x: bool,
    pub(crate) in_scroll_y: bool,
    pub(crate) scroll: Point,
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

pub(crate) fn fit_rect_to_contour(rect: &mut Rect, corner: ChildCorner, ctx: ContourFitCtx) {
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

/// Fit a standalone leaf carrying [`FollowContour`] directly to the display contour.
pub(crate) fn fit_leaf_to_contour(
    node: &mut SnapshotNode,
    idx: usize,
    safe_area: &SafeAreaTable,
    contour: DisplayContour,
    fc: FollowContour,
    styles: &impl StyleLookup,
) {
    let (fit_x, fit_y) = resolve_contour_axes(fc.axis, FlexDirection::Stack, true);
    let ctx = ContourFitCtx {
        contour,
        contour_origin: safe_area.contour_origin(),
        enclosing_radius: safe_area.node_outer_radius(idx),
        margin: fc.margin,
        fit_x,
        fit_y,
        apply_caps: true,
        in_scroll_x: safe_area.node_in_scroll_x(idx),
        in_scroll_y: safe_area.node_in_scroll_y(idx),
        scroll: safe_area.viewport_scroll(idx),
    };
    fit_rect_to_contour(&mut node.rect, styles.child_corner(node.entity), ctx);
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
    let item_align = child_style.align_self.unwrap_or(parent_align);
    let fills_cross = dim == Dimension::Auto
        && (item_align == AlignItems::Stretch
            || flex_cross
            || (is_container && item_align == AlignItems::FlexStart));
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_contour_cap_clearance(
    inner: &mut Rect,
    children: &[SnapshotNode],
    styles: &(impl StyleLookup + ?Sized),
    safe_area: &SafeAreaTable,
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
    let in_scroll_y = safe_area.node_in_scroll_y(idx);
    let in_scroll_x = scrolls_x || safe_area.node_in_scroll_x(idx);
    let origin = safe_area.contour_origin();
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

pub(crate) fn apply_follow_contour_children(
    children: &mut [SnapshotNode],
    idx: usize,
    direction: FlexDirection,
    fc: FollowContour,
    contour: DisplayContour,
    safe_area: &SafeAreaTable,
    styles: &(impl StyleLookup + ?Sized),
) {
    let (fit_x, fit_y) = resolve_contour_axes(fc.axis, direction, false);
    let ctx = ContourFitCtx {
        contour,
        contour_origin: safe_area.contour_origin(),
        enclosing_radius: safe_area.children_outer_radius(idx),
        margin: fc.margin,
        fit_x,
        fit_y,
        apply_caps: direction == FlexDirection::Stack,
        in_scroll_x: safe_area.node_in_scroll_x(idx),
        in_scroll_y: safe_area.node_in_scroll_y(idx),
        scroll: safe_area.children_viewport_scroll(idx),
    };
    for child in children.iter_mut() {
        if styles.style(child.entity).position == Position::Absolute {
            continue;
        }
        let corner = styles.child_corner(child.entity);
        fit_rect_to_contour(&mut child.rect, corner, ctx);
    }
}
