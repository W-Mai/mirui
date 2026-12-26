use core::mem::ManuallyDrop;

use super::{Position, SnapshotNode, SnapshotTree, SolveScope, StyleLookup, snapshot_flex};
use crate::ecs::Entity;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::{LayoutInsets, LayoutNode, LayoutStyle, ResolvedStyle, flex};

struct SingleStyle {
    style: LayoutStyle,
    parent_insets: LayoutInsets,
}

impl StyleLookup for SingleStyle {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        let _ = entity;
        ResolvedStyle::Ref(&self.style)
    }

    fn insets(&self, entity: Entity) -> LayoutInsets {
        if entity.id == 0 {
            self.parent_insets
        } else {
            LayoutInsets::ZERO
        }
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

    let parent_insets = LayoutInsets::border(any_u8_px(0, 16));
    let mut root_node =
        SnapshotNode::new_with_insets(root_e, &LayoutStyle::default(), parent_insets);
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
        style: next_abs,
        parent_insets,
    };

    let mut scope = SolveScope::Unchanged;
    scope.observe(fast_tree.node(1), &next_abs, true);
    assert_eq!(scope, SolveScope::Leaf(target));
    assert!(scope.apply(&mut fast_tree, &lookup));

    let pad = fast_tree.node(0).padding_rect(parent_insets);
    let mut slow_abs = ManuallyDrop::new(LayoutNode::new(next_abs));
    let _ = flex::layout_absolute(&mut slow_abs, pad.x, pad.y, pad.w, pad.h);

    assert_eq!(fast_tree.node(0).rect, parent_rect);
    assert_eq!(fast_tree.node(1).rect, slow_abs.rect);
}

struct ThreeNodeStyles {
    styles: [LayoutStyle; 3],
    insets: [LayoutInsets; 3],
}

impl StyleLookup for ThreeNodeStyles {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        ResolvedStyle::Ref(&self.styles[entity.id as usize])
    }

    fn insets(&self, entity: Entity) -> LayoutInsets {
        self.insets[entity.id as usize]
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_snapshot_tree_parent_of_and_subtree_count_invariants() {
    let style = LayoutStyle::default();
    let e0 = Entity {
        id: 0,
        generation: 1,
    };
    let e1 = Entity {
        id: 1,
        generation: 1,
    };
    let e2 = Entity {
        id: 2,
        generation: 1,
    };
    // Toggle between depth-3 (e0 -> [e1 -> [e2]]) and depth-2 (e0 -> [e1, e2]).
    let nested: bool = kani::any();
    let mut n0 = SnapshotNode::new(e0, &style);
    n0.first_child = 1;
    n0.child_count = if nested { 1 } else { 2 };
    let mut n1 = SnapshotNode::new(e1, &style);
    n1.first_child = if nested { 2 } else { 3 };
    n1.child_count = u16::from(nested);
    let mut n2 = SnapshotNode::new(e2, &style);
    n2.first_child = 3;

    let mut tree = ManuallyDrop::new(SnapshotTree::default());
    tree.nodes.reserve_exact(3);
    tree.nodes.push(n0);
    tree.nodes.push(n1);
    tree.nodes.push(n2);

    assert_eq!(tree.parent_of(0), None);
    assert_eq!(tree.parent_of(1), Some((0, 0)));
    assert_eq!(tree.subtree_count(0), 3);
    assert_eq!(tree.subtree_count(1), 1 + usize::from(nested));
    assert_eq!(tree.subtree_count(2), 1);
    if nested {
        assert_eq!(tree.parent_of(2), Some((1, 0)));
    } else {
        assert_eq!(tree.parent_of(2), Some((0, 1)));
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_solve_fixed_box_snapshot_leaf_matches_flex_bit_exact() {
    use crate::ui::layout::{AlignItems, FlexDirection, JustifyContent, LayoutFlags, Padding};

    let dir = match kani::any::<u8>() % 3 {
        0 => FlexDirection::Row,
        1 => FlexDirection::Column,
        _ => FlexDirection::Stack,
    };
    let justify = match kani::any::<u8>() % 3 {
        0 => JustifyContent::FlexStart,
        1 => JustifyContent::Center,
        _ => JustifyContent::FlexEnd,
    };
    let align = match kani::any::<u8>() % 4 {
        0 => AlignItems::FlexStart,
        1 => AlignItems::FlexEnd,
        2 => AlignItems::Center,
        _ => AlignItems::Stretch,
    };

    let mut parent_style = LayoutStyle::default();
    parent_style.direction = dir;
    parent_style.justify = justify;
    parent_style.align = align;
    parent_style.padding = Padding::px(if kani::any() { 0 } else { 4 });
    parent_style.width = Dimension::Px(Fixed::from_int(64));
    parent_style.height = Dimension::Px(Fixed::from_int(48));

    let mut child_style = LayoutStyle::default();
    child_style.width = any_abs_dim_no_percent();
    child_style.height = any_abs_dim_no_percent();
    child_style.min_width = any_abs_dim_no_percent();
    child_style.max_width = any_abs_dim_no_percent();
    child_style.min_height = any_abs_dim_no_percent();
    child_style.max_height = any_abs_dim_no_percent();
    child_style.grow = if kani::any() { Fixed::ONE } else { Fixed::ZERO };
    child_style.shrink = if kani::any() { Fixed::ONE } else { Fixed::ZERO };

    let parent_rect = Rect {
        x: any_u8_px(0, 16),
        y: any_u8_px(0, 16),
        w: Fixed::from_int(64),
        h: Fixed::from_int(48),
    };

    let e0 = Entity {
        id: 0,
        generation: 1,
    };
    let e1 = Entity {
        id: 1,
        generation: 1,
    };
    let default_style = LayoutStyle::default();
    let parent_border = any_u8_px(0, 16);
    let parent_insets = LayoutInsets::border(parent_border);
    let mut n0 = SnapshotNode::new_with_insets(e0, &parent_style, parent_insets);
    n0.rect = parent_rect;
    n0.first_child = 1;
    n0.child_count = 1;
    let mut n1 = SnapshotNode::new(e1, &default_style);
    n1.flags.set(
        LayoutFlags::WAS_FLEXIBLE,
        child_style.grow != Fixed::ZERO || child_style.shrink != Fixed::ZERO,
    );
    n1.first_child = 2;

    let mut fast_tree = ManuallyDrop::new(SnapshotTree::default());
    fast_tree.nodes.reserve_exact(2);
    fast_tree.nodes.push(n0);
    fast_tree.nodes.push(n1);
    let lookup = ThreeNodeStyles {
        styles: [parent_style, child_style, default_style],
        insets: [parent_insets, LayoutInsets::ZERO, LayoutInsets::ZERO],
    };

    let mut slow_parent = ManuallyDrop::new(LayoutNode::new(parent_style));
    slow_parent.rect = parent_rect;
    slow_parent.border_inset = parent_border;
    slow_parent.children.reserve_exact(1);
    slow_parent.children.push(LayoutNode::new(child_style));

    let fast = snapshot_flex::solve_fixed_box_snapshot_leaf(&fast_tree, 0, 0, &lookup, child_style);
    let slow = flex::solve_fixed_box_leaf(&slow_parent, 0, child_style);
    assert_eq!(fast, slow);
}
