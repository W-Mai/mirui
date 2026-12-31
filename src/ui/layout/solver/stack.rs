//! Stack (overlay) child placement.

use crate::types::{Dimension, Fixed, Rect};

use super::super::lookup::StyleLookup;
use super::super::style::{AlignItems, JustifyContent, LayoutFlags, Position};
use super::super::tree::SnapshotNode;
use super::{
    align_offset, apply_aspect_ratio, clamp_compressible_width, constrain_size, resolve_dimension,
    resolve_snapshot_rect_with_style,
};

#[inline]
pub(crate) fn stack_offset_x(justify: JustifyContent, inner_w: Fixed, child_w: Fixed) -> Fixed {
    match justify {
        JustifyContent::Center => (inner_w - child_w) / 2,
        JustifyContent::FlexEnd => inner_w - child_w,
        JustifyContent::FlexStart
        | JustifyContent::SpaceBetween
        | JustifyContent::SpaceAround
        | JustifyContent::SpaceEvenly => Fixed::ZERO,
    }
}

pub(crate) fn layout_stack(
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
        let item_align = child_style.align_self.unwrap_or(align);
        let ratio = styles.aspect_ratio(child.entity);
        let is_container = !child.is_leaf();
        let fill_x = child_style.width == Dimension::Auto
            && (item_align == AlignItems::Stretch
                || child.flags.contains(LayoutFlags::FLEX_WIDTH)
                || (is_container
                    && ratio.is_none()
                    && matches!(
                        justify,
                        JustifyContent::FlexStart
                            | JustifyContent::SpaceBetween
                            | JustifyContent::SpaceAround
                            | JustifyContent::SpaceEvenly
                    )));
        let fill_y = child_style.height == Dimension::Auto
            && (item_align == AlignItems::Stretch
                || child.flags.contains(LayoutFlags::FLEX_HEIGHT)
                || (is_container && ratio.is_none() && item_align == AlignItems::FlexStart));
        let mut natural_w = if fill_x {
            inner.w
        } else {
            resolve_dimension(child_style.width, inner.w, child.measured_width()).unwrap_or(inner.w)
        };
        if !scrolls_x && !fill_x {
            natural_w =
                clamp_compressible_width(child.flags, child.min_content_width, natural_w, inner.w);
        }
        let natural_h = if fill_y {
            inner.h
        } else {
            resolve_dimension(child_style.height, inner.h, child.measured_height())
                .unwrap_or(inner.h)
        };
        let raw_w = constrain_size(
            natural_w,
            child_style.min_width,
            child_style.max_width,
            inner.w,
            child.measured_width(),
        );
        let raw_h = constrain_size(
            natural_h,
            child_style.min_height,
            child_style.max_height,
            inner.h,
            child.measured_height(),
        );
        let w_definite = child_style.width != Dimension::Auto || fill_x;
        let h_definite = child_style.height != Dimension::Auto || fill_y;
        let (child_w, child_h) = apply_aspect_ratio(
            ratio,
            &child_style,
            raw_w,
            raw_h,
            w_definite,
            h_definite,
            inner.w,
            inner.h,
            child.measured_width(),
            child.measured_height(),
        );
        let offset_x = stack_offset_x(justify, inner.w, child_w);
        let offset_y = align_offset(item_align, inner.h, child_h);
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
