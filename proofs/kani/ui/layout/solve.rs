use core::mem::ManuallyDrop;

use super::{LayoutNode, Position, SolveScope, flex};
use crate::ecs::Entity;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::LayoutStyle;

fn any_u8_px(min_px: u8, max_px: u8) -> Fixed {
    let v: u8 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

fn any_abs_dim_no_percent() -> Dimension {
    let tag: u8 = kani::any();
    kani::assume(tag < 3);
    match tag {
        0 => Dimension::Auto,
        1 => Dimension::Px(any_u8_px(0, 64)),
        _ => Dimension::Content,
    }
}

#[kani::proof]
fn proof_solve_scope_state_machine_degrades_conservatively() {
    let e0 = Entity {
        id: 1,
        generation: 0,
    };
    let e1 = Entity {
        id: 2,
        generation: 0,
    };

    let mut style = LayoutStyle::default();
    style.position = Position::Absolute;
    style.width = Dimension::Px(Fixed::from_int(10));
    style.height = Dimension::Px(Fixed::from_int(10));

    let mut leaf = ManuallyDrop::new(LayoutNode::new(style));
    leaf.entity = Some(e0);

    // Non-absolute previous state must always degrade to Full.
    let mut scope = SolveScope::Unchanged;
    scope.observe(&leaf, false);
    assert_eq!(scope, SolveScope::Full);

    // Missing entity must always degrade to Full.
    let anon = ManuallyDrop::new(LayoutNode::new(style));
    let mut scope = SolveScope::Unchanged;
    scope.observe(&anon, true);
    assert_eq!(scope, SolveScope::Full);

    // First eligible absolute leaf selects Leaf(e0); any second observation degrades to Full.
    let mut scope = SolveScope::Unchanged;
    scope.observe(&leaf, true);
    assert_eq!(scope, SolveScope::Leaf(e0));

    let mut leaf2 = ManuallyDrop::new(LayoutNode::new(style));
    leaf2.entity = Some(e1);
    scope.observe(&leaf2, true);
    assert_eq!(scope, SolveScope::Full);
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_layout_absolute_leaf_matches_layout_absolute_bit_exact() {
    let parent_w = any_u8_px(16, 128);
    let parent_h = any_u8_px(16, 128);
    let origin_x = any_u8_px(0, 32);
    let origin_y = any_u8_px(0, 32);

    let mut style = LayoutStyle::default();
    style.position = Position::Absolute;
    style.left = any_abs_dim_no_percent();
    style.top = any_abs_dim_no_percent();
    style.width = any_abs_dim_no_percent();
    style.height = any_abs_dim_no_percent();
    style.min_width = any_abs_dim_no_percent();
    style.max_width = any_abs_dim_no_percent();
    style.min_height = any_abs_dim_no_percent();
    style.max_height = any_abs_dim_no_percent();

    let has_iw: bool = kani::any();
    let has_ih: bool = kani::any();
    let iw = any_u8_px(0, 48);
    let ih = any_u8_px(0, 48);

    let make_leaf = || {
        let mut n = LayoutNode::new(style);
        if has_iw {
            n.set_intrinsic_width(Some(iw));
        }
        if has_ih {
            n.set_intrinsic_height_opt(Some(ih));
        }
        n
    };

    let mut fast = ManuallyDrop::new(make_leaf());
    let mut slow = ManuallyDrop::new(make_leaf());

    flex::layout_absolute_leaf(&mut fast, origin_x, origin_y, parent_w, parent_h);
    let changed = flex::layout_absolute(&mut slow, origin_x, origin_y, parent_w, parent_h);
    assert!(!changed);
    assert_eq!(fast.rect, slow.rect);
    assert!(fast.rect.w >= Fixed::ZERO && fast.rect.h >= Fixed::ZERO);
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_solve_scope_apply_matches_layout_absolute_leaf_bit_exact() {
    let parent_w = any_u8_px(16, 128);
    let parent_h = any_u8_px(16, 128);
    let origin_x = any_u8_px(0, 32);
    let origin_y = any_u8_px(0, 32);

    let mut next_abs = LayoutStyle::default();
    next_abs.position = Position::Absolute;
    next_abs.left = Dimension::Px(any_u8_px(0, 64));
    next_abs.top = Dimension::Px(any_u8_px(0, 64));
    next_abs.width = Dimension::Px(any_u8_px(0, 64));
    next_abs.height = Dimension::Px(any_u8_px(0, 64));
    next_abs.min_width = Dimension::Px(any_u8_px(0, 32));
    next_abs.max_width = Dimension::Px(any_u8_px(0, 64));
    next_abs.min_height = Dimension::Px(any_u8_px(0, 32));
    next_abs.max_height = Dimension::Px(any_u8_px(0, 64));

    let target = Entity {
        id: 7,
        generation: 1,
    };
    let mut abs_node = LayoutNode::new(next_abs);
    abs_node.entity = Some(target);

    let parent_rect = Rect {
        x: origin_x,
        y: origin_y,
        w: parent_w,
        h: parent_h,
    };

    let mut fast_tree = ManuallyDrop::new(LayoutNode::new(LayoutStyle::default()));
    fast_tree.rect = parent_rect;
    fast_tree.children = alloc::vec::Vec::with_capacity(1);
    fast_tree.children.push(abs_node);

    let mut scope = SolveScope::Unchanged;
    scope.observe(&fast_tree.children[0], true);
    assert_eq!(scope, SolveScope::Leaf(target));
    assert!(scope.apply(&mut fast_tree));

    let mut slow_abs = ManuallyDrop::new(LayoutNode::new(next_abs));
    slow_abs.entity = Some(target);
    let _ = flex::layout_absolute(&mut slow_abs, origin_x, origin_y, parent_w, parent_h);

    assert_eq!(fast_tree.rect, parent_rect);
    assert_eq!(fast_tree.children[0].rect, slow_abs.rect);
}
