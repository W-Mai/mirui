//! Absolute positioning solver shared by full-tree, subtree, and local single-leaf passes.

use crate::types::{Dimension, Fixed, Rect};

use super::super::style::{LayoutFlags, LayoutStyle};
use super::super::tree::SnapshotNode;
use super::{clamp_compressible_width, constrain_size, resolve_dimension};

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

#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_absolute_leaf_rect(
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
    let (abs_x, abs_y, abs_w, abs_h) = resolve_absolute_box(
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_absolute_box(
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
        clamp_compressible_width(flags, min_content_width, natural_w, avail_w)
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
