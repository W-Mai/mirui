use core::mem::ManuallyDrop;

use super::{Position, SnapshotNode, SnapshotTree, SolveScope, StyleLookup, snapshot_flex};
use crate::ecs::Entity;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::{LayoutNode, LayoutStyle, ResolvedStyle, flex};

struct SingleStyle {
    entity: Entity,
    style: LayoutStyle,
}

impl StyleLookup for SingleStyle {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        let _ = entity;
        ResolvedStyle::Ref(&self.style)
    }
}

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

    let leaf = SnapshotNode::new(e0, &style);

    // Non-absolute previous state must always degrade to Full.
    let mut scope = SolveScope::Unchanged;
    scope.observe(&leaf, &style, false);
    assert_eq!(scope, SolveScope::Full);

    // Non-leaf node must always degrade to Full.
    let mut branch = SnapshotNode::new(e0, &style);
    branch.child_count = 1;
    let mut scope = SolveScope::Unchanged;
    scope.observe(&branch, &style, true);
    assert_eq!(scope, SolveScope::Full);

    // First eligible absolute leaf selects Leaf(e0); any second observation degrades to Full.
    let mut scope = SolveScope::Unchanged;
    scope.observe(&leaf, &style, true);
    assert_eq!(scope, SolveScope::Leaf(e0));

    let leaf2 = SnapshotNode::new(e1, &style);
    scope.observe(&leaf2, &style, true);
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

    let target = Entity {
        id: 1,
        generation: 0,
    };
    let mut fast = SnapshotNode::new(target, &style);
    if has_iw {
        fast.set_intrinsic_width(Some(iw));
    }
    if has_ih {
        fast.set_intrinsic_height_opt(Some(ih));
    }
    let mut slow = ManuallyDrop::new(LayoutNode::new(style));
    if has_iw {
        slow.set_intrinsic_width(Some(iw));
    }
    if has_ih {
        slow.set_intrinsic_height_opt(Some(ih));
    }

    snapshot_flex::layout_absolute_snapshot_leaf(
        &mut fast, &style, origin_x, origin_y, parent_w, parent_h,
    );
    let changed = flex::layout_absolute(&mut slow, origin_x, origin_y, parent_w, parent_h);
    assert!(!changed);
    assert_eq!(fast.rect, slow.rect);
    assert!(fast.rect.w >= Fixed::ZERO && fast.rect.h >= Fixed::ZERO);
}

#[kani::proof]
#[kani::unwind(3)]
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

    let root_e = Entity {
        id: 0,
        generation: 1,
    };
    let target = Entity {
        id: 1,
        generation: 1,
    };
    let parent_rect = Rect {
        x: origin_x,
        y: origin_y,
        w: parent_w,
        h: parent_h,
    };

    let mut root_node = SnapshotNode::new(root_e, &LayoutStyle::default());
    root_node.rect = parent_rect;
    root_node.first_child = 1;
    root_node.child_count = 1;
    let mut abs_node = SnapshotNode::new(target, &next_abs);
    abs_node.first_child = 2;

    let mut nodes = alloc::vec::Vec::with_capacity(2);
    nodes.push(root_node);
    nodes.push(abs_node);
    let mut fast_tree = ManuallyDrop::new(SnapshotTree::from_nodes(nodes));
    let lookup = SingleStyle {
        entity: target,
        style: next_abs,
    };

    let mut scope = SolveScope::Unchanged;
    scope.observe(fast_tree.node(1), &next_abs, true);
    assert_eq!(scope, SolveScope::Leaf(target));
    assert!(scope.apply(&mut fast_tree, &lookup));

    let mut slow_abs = ManuallyDrop::new(LayoutNode::new(next_abs));
    let _ = flex::layout_absolute(&mut slow_abs, origin_x, origin_y, parent_w, parent_h);

    assert_eq!(fast_tree.node(0).rect, parent_rect);
    assert_eq!(fast_tree.node(1).rect, slow_abs.rect);
}
