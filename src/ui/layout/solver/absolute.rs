//! Absolute positioning solver shared by full-tree, subtree, and local single-leaf passes.

use crate::types::{Dimension, Fixed, Rect};

use super::super::style::{LayoutFlags, LayoutStyle};
use super::super::tree::SnapshotNode;
use super::{apply_aspect_ratio, clamp_compressible_width, constrain_size, resolve_dimension};

/// Lay out a single absolute-positioned leaf inside its parent's resolved padding box.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn layout_absolute_snapshot_leaf(
    node: &mut SnapshotNode,
    style: &LayoutStyle,
    aspect_ratio: Option<Fixed>,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) {
    debug_assert!(node.is_leaf());
    node.rect = layout_absolute_leaf_rect(
        style,
        aspect_ratio,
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_absolute_leaf_rect(
    style: &LayoutStyle,
    aspect_ratio: Option<Fixed>,
    flags: LayoutFlags,
    min_content_width: Fixed,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) -> Rect {
    let (abs_x, abs_y, abs_w, abs_h) = resolve_absolute_box(
        style,
        aspect_ratio,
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_absolute_box(
    style: &LayoutStyle,
    aspect_ratio: Option<Fixed>,
    flags: LayoutFlags,
    min_content_width: Fixed,
    measured_w: Option<Fixed>,
    measured_h: Option<Fixed>,
    x: Fixed,
    y: Fixed,
    w: Fixed,
    h: Fixed,
) -> (Fixed, Fixed, Fixed, Fixed) {
    let left_px = style.left.resolve(w);
    let right_px = style.right.resolve(w);
    let top_px = style.top.resolve(h);
    let bottom_px = style.bottom.resolve(h);

    let stretch_x = style.width == Dimension::Auto && left_px.is_some() && right_px.is_some();
    let stretch_y = style.height == Dimension::Auto && top_px.is_some() && bottom_px.is_some();

    let natural_w = if stretch_x {
        (w - left_px.unwrap_or(Fixed::ZERO) - right_px.unwrap_or(Fixed::ZERO)).max(Fixed::ZERO)
    } else {
        let raw_w = resolve_dimension(style.width, w, measured_w).unwrap_or(Fixed::ZERO);
        if style.width == Dimension::Auto {
            let inset_x = left_px.or(right_px).unwrap_or(Fixed::ZERO);
            let avail_w = if inset_x > Fixed::ZERO && inset_x < w {
                w - inset_x
            } else {
                w
            };
            clamp_compressible_width(flags, min_content_width, raw_w, avail_w)
        } else {
            raw_w
        }
    };
    let natural_h = if stretch_y {
        (h - top_px.unwrap_or(Fixed::ZERO) - bottom_px.unwrap_or(Fixed::ZERO)).max(Fixed::ZERO)
    } else {
        resolve_dimension(style.height, h, measured_h).unwrap_or(Fixed::ZERO)
    };

    let raw_w = constrain_size(natural_w, style.min_width, style.max_width, w, measured_w);
    let raw_h = constrain_size(natural_h, style.min_height, style.max_height, h, measured_h);

    let w_definite = style.width != Dimension::Auto || stretch_x;
    let h_definite = style.height != Dimension::Auto || stretch_y;
    let (abs_w, abs_h) = apply_aspect_ratio(
        aspect_ratio,
        style,
        raw_w,
        raw_h,
        w_definite,
        h_definite,
        w,
        h,
        measured_w,
        measured_h,
    );

    let abs_x = if let Some(l) = left_px {
        x + l
    } else if let Some(r) = right_px {
        x + w - r - abs_w
    } else {
        x
    };
    let abs_y = if let Some(t) = top_px {
        y + t
    } else if let Some(b) = bottom_px {
        y + h - b - abs_h
    } else {
        y
    };
    (abs_x, abs_y, abs_w, abs_h)
}
