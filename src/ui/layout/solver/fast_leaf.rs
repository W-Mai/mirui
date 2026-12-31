//! O(1) single-leaf fast paths inside already laid-out fixed-box containers.

use crate::types::{Dimension, Fixed, Rect};

use super::super::lookup::StyleLookup;
use super::super::style::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutFlags, LayoutStyle, Position,
};
use super::super::tree::SnapshotTree;
use super::stack::stack_offset_x;
use super::{align_offset, constrain_size, justify_spacing, resolve_dimension};

#[inline]
pub(crate) fn fixed_box_parent_eligible(parent_style: &LayoutStyle) -> bool {
    let is_fixed_dim = |d: Dimension| matches!(d, Dimension::Px(_) | Dimension::Percent(_));
    is_fixed_dim(parent_style.width)
        && is_fixed_dim(parent_style.height)
        && parent_style.min_width != Dimension::Content
        && parent_style.max_width != Dimension::Content
        && parent_style.min_height != Dimension::Content
        && parent_style.max_height != Dimension::Content
}

#[inline]
pub(crate) fn fixed_box_leaf_style_eligible(next_style: &LayoutStyle) -> bool {
    next_style.position == Position::Flex
        && next_style.min_width != Dimension::Content
        && next_style.max_width != Dimension::Content
        && next_style.min_height != Dimension::Content
        && next_style.max_height != Dimension::Content
        && !next_style.has_em()
}

/// Recompute a single non-intrinsic flow leaf's rectangle inside an already
/// laid-out fixed-box container without traversing siblings or ancestors.
pub(crate) fn solve_fixed_box_snapshot_leaf(
    tree: &SnapshotTree,
    parent_idx: u32,
    child_offset: usize,
    styles: &impl StyleLookup,
    next_style: LayoutStyle,
) -> Option<Rect> {
    let parent = tree.get(parent_idx)?;
    let children = tree.children(parent_idx);
    let child = children.get(child_offset)?;
    if !child.is_leaf()
        || child.intrinsic_width().is_some()
        || child.intrinsic_height().is_some()
        || child.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH)
        || parent.flags.contains(LayoutFlags::SCROLLS_X)
        || styles.aspect_ratio(child.entity).is_some()
    {
        return None;
    }
    let parent_style = styles.style(parent.entity);
    let parent_insets = styles.insets(parent.entity);
    if parent.style_hash != styles.style_hash(parent.entity, &parent_style)
        || !fixed_box_parent_eligible(&parent_style)
        || child.was_absolute()
        || !fixed_box_leaf_style_eligible(&next_style)
    {
        return None;
    }

    let mut flow_count = 0usize;
    let mut last_flow_index = 0usize;
    if matches!(
        parent_style.direction,
        FlexDirection::Row | FlexDirection::Column
    ) {
        if parent_style.wrap != FlexWrap::NoWrap
            || child.was_flexible()
            || next_style.grow != Fixed::ZERO
            || next_style.shrink != Fixed::ZERO
        {
            return None;
        }
        for (idx, sibling) in children.iter().enumerate() {
            if idx == child_offset {
                flow_count += 1;
                last_flow_index = idx;
                continue;
            }
            let sib_style = styles.style(sibling.entity);
            if sibling.style_hash != styles.style_hash(sibling.entity, &sib_style) {
                return None;
            }
            if sib_style.position == Position::Absolute {
                continue;
            }
            flow_count += 1;
            last_flow_index = idx;
            if sib_style.grow != Fixed::ZERO
                || sib_style.shrink != Fixed::ZERO
                || sibling.flags.contains(LayoutFlags::COMPRESSIBLE_WIDTH)
            {
                return None;
            }
        }
    }

    compute_fixed_box_leaf_rect(
        &parent_style,
        parent.content_rect(parent_style.padding, parent_insets),
        child.rect,
        &next_style,
        flow_count,
        child_offset,
        last_flow_index,
    )
}

/// Recompute a single intrinsic-sized flow leaf's rectangle inside an already
/// laid-out fixed-box single-flow-child container without traversing the tree.
pub(crate) fn solve_fixed_box_intrinsic_snapshot_leaf(
    tree: &SnapshotTree,
    parent_idx: u32,
    child_offset: usize,
    styles: &impl StyleLookup,
    intrinsic_w: Fixed,
    intrinsic_h: Fixed,
    depends_w: bool,
) -> Option<Rect> {
    let parent = tree.get(parent_idx)?;
    let children = tree.children(parent_idx);
    let child = children.get(child_offset)?;
    if !child.is_leaf()
        || parent.flags.contains(LayoutFlags::SCROLLS_X)
        || styles.aspect_ratio(child.entity).is_some()
    {
        return None;
    }
    let parent_style = styles.style(parent.entity);
    let parent_insets = styles.insets(parent.entity);
    if parent.style_hash != styles.style_hash(parent.entity, &parent_style)
        || !fixed_box_parent_eligible(&parent_style)
        || parent_style.wrap != FlexWrap::NoWrap
    {
        return None;
    }
    let child_style = styles.style(child.entity);
    if child.style_hash != styles.style_hash(child.entity, &child_style)
        || child_style.position != Position::Flex
        || child_style.grow != Fixed::ZERO
        || child_style.shrink != Fixed::ZERO
    {
        return None;
    }
    let mut flow_count = 0usize;
    for (idx, sibling) in children.iter().enumerate() {
        let is_abs = if idx == child_offset {
            false
        } else {
            let sib_style = styles.style(sibling.entity);
            if sibling.style_hash != styles.style_hash(sibling.entity, &sib_style) {
                return None;
            }
            sib_style.position == Position::Absolute
        };
        if !is_abs {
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
        &parent_style,
        parent.content_rect(parent_style.padding, parent_insets),
        &child_style,
        child.intrinsic_width(),
        intrinsic_w,
        intrinsic_h,
        depends_w,
    )
}

fn compute_fixed_box_leaf_rect(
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
            let offset_x = stack_offset_x(parent_style.justify, inner.w, child_w);
            let item_align = next_style.align_self.unwrap_or(parent_style.align);
            let offset_y = align_offset(item_align, inner.h, child_h);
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
            let item_align = next_style.align_self.unwrap_or(parent_style.align);
            let natural_cross = if cross_dim == Dimension::Auto && item_align == AlignItems::Stretch
            {
                cross_size
            } else {
                resolve_dimension(cross_dim, cross_size, None).unwrap_or(cross_size)
            };
            let cross = constrain_size(natural_cross, min_cross, max_cross, cross_size, None);
            let item_cross_offset = align_offset(item_align, cross_size, cross);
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

fn compute_fixed_box_intrinsic_leaf_rect(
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
            let item_align = style.align_self.unwrap_or(parent_style.align);
            let fill_x = style.width == Dimension::Auto && item_align == AlignItems::Stretch;
            let fill_y = style.height == Dimension::Auto && item_align == AlignItems::Stretch;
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
            let offset_x = stack_offset_x(parent_style.justify, inner.w, child_w);
            let offset_y = align_offset(item_align, inner.h, child_h);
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
            let item_align = style.align_self.unwrap_or(parent_style.align);
            let stretch_cross = cross_dim == Dimension::Auto && item_align == AlignItems::Stretch;
            let natural_cross = if stretch_cross {
                cross_size
            } else {
                resolve_dimension(cross_dim, cross_size, cross_hint).unwrap_or(cross_size)
            };
            let cross = constrain_size(natural_cross, min_cross, max_cross, cross_size, cross_hint);
            let free_space = (main_size - main).max(Fixed::ZERO);
            let (offset, _) = justify_spacing(parent_style.justify, free_space, 1);
            let item_cross_offset = align_offset(item_align, cross_size, cross);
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
