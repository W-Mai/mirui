use core::mem::ManuallyDrop;

use super::{Position, SnapshotNode, SnapshotTree, SolveScope, StyleLookup, solver};
use crate::ecs::Entity;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::{LayoutEnv, LayoutInsets, LayoutStyle, ResolvedStyle};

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

fn any_u8_px(min_px: u8, max_px: u8) -> Fixed {
    let v: u8 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

fn any_abs_dim_with_percent() -> Dimension {
    let tag: u8 = kani::any();
    kani::assume(tag < 4);
    match tag {
        0 => Dimension::Auto,
        1 => Dimension::Px(any_u8_px(0, 64)),
        2 => Dimension::Percent(any_u8_px(0, 100)),
        _ => Dimension::Content,
    }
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

    let mut scope = SolveScope::Unchanged;
    scope.observe(&leaf, &style, false);
    assert_eq!(scope, SolveScope::Full);

    let mut branch = SnapshotNode::new(e0, &style);
    branch.child_count = 1;
    let mut scope = SolveScope::Unchanged;
    scope.observe(&branch, &style, true);
    assert_eq!(scope, SolveScope::Full);

    let mut scope = SolveScope::Unchanged;
    scope.observe(&leaf, &style, true);
    assert_eq!(scope, SolveScope::Leaf(e0));

    let leaf2 = SnapshotNode::new(e1, &style);
    scope.observe(&leaf2, &style, true);
    assert_eq!(scope, SolveScope::Full);
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_layout_absolute_leaf_matches_full_solver_bit_exact() {
    let parent_w = any_u8_px(16, 128);
    let parent_h = any_u8_px(16, 128);
    let origin_x = any_u8_px(0, 32);
    let origin_y = any_u8_px(0, 32);

    let mut parent_style = LayoutStyle::default();
    parent_style.width = Dimension::Px(parent_w);
    parent_style.height = Dimension::Px(parent_h);

    let mut style = LayoutStyle::default();
    style.position = Position::Absolute;
    style.left = any_abs_dim_with_percent();
    style.right = any_abs_dim_with_percent();
    style.top = any_abs_dim_with_percent();
    style.bottom = any_abs_dim_with_percent();
    style.width = any_abs_dim_with_percent();
    style.height = any_abs_dim_with_percent();
    style.min_width = any_abs_dim_with_percent();
    style.max_width = any_abs_dim_with_percent();
    style.min_height = any_abs_dim_with_percent();
    style.max_height = any_abs_dim_with_percent();

    let has_iw: bool = kani::any();
    let has_ih: bool = kani::any();
    let iw = any_u8_px(0, 48);
    let ih = any_u8_px(0, 48);

    let root_e = Entity {
        id: 0,
        generation: 1,
    };
    let target = Entity {
        id: 1,
        generation: 1,
    };

    let mut fast = SnapshotNode::new(target, &style);
    if has_iw {
        fast.set_intrinsic_width(Some(iw));
    }
    if has_ih {
        fast.set_intrinsic_height_opt(Some(ih));
    }
    solver::layout_absolute_snapshot_leaf(
        &mut fast, &style, None, origin_x, origin_y, parent_w, parent_h,
    );

    let mut n0 = SnapshotNode::new(root_e, &parent_style);
    n0.first_child = 1;
    n0.child_count = 1;
    let mut n1 = SnapshotNode::new(target, &style);
    n1.first_child = 2;
    if has_iw {
        n1.set_intrinsic_width(Some(iw));
    }
    if has_ih {
        n1.set_intrinsic_height_opt(Some(ih));
    }
    let mut nodes = [n0, n1];
    let lookup = ThreeNodeStyles {
        styles: [parent_style, style, LayoutStyle::default()],
        insets: [LayoutInsets::ZERO; 3],
    };
    solver::measure::measure_snapshot_node(&mut nodes, 1, &lookup, None, true);
    solver::measure::measure_snapshot_node(&mut nodes, 0, &lookup, None, true);
    solver::resolve_snapshot_rect(
        &mut nodes[0],
        &lookup,
        origin_x,
        origin_y,
        parent_w,
        parent_h,
        true,
    );
    let wrap_changed =
        solver::layout_snapshot_children(&mut nodes, 0, &lookup, LayoutEnv::NONE, true);
    assert!(!wrap_changed);
    assert_eq!(fast.rect, nodes[1].rect);
    assert!(fast.rect.w >= Fixed::ZERO && fast.rect.h >= Fixed::ZERO);
    if style.left.resolve(parent_w).is_none()
        && let Some(r) = style.right.resolve(parent_w)
    {
        assert_eq!(fast.rect.x + fast.rect.w + r, origin_x + parent_w);
    }
    if style.top.resolve(parent_h).is_none()
        && let Some(b) = style.bottom.resolve(parent_h)
    {
        assert_eq!(fast.rect.y + fast.rect.h + b, origin_y + parent_h);
    }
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
    let mut direct = SnapshotNode::new(target, &next_abs);
    solver::layout_absolute_snapshot_leaf(&mut direct, &next_abs, None, pad.x, pad.y, pad.w, pad.h);

    assert_eq!(fast_tree.node(0).rect, parent_rect);
    assert_eq!(fast_tree.node(1).rect, direct.rect);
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
fn proof_solve_fixed_box_snapshot_leaf_matches_full_solver_bit_exact() {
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
    child_style.align_self = if kani::any() {
        Some(match kani::any::<u8>() % 4 {
            0 => AlignItems::FlexStart,
            1 => AlignItems::FlexEnd,
            2 => AlignItems::Center,
            _ => AlignItems::Stretch,
        })
    } else {
        None
    };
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

    let Some(fast) = solver::solve_fixed_box_snapshot_leaf(&fast_tree, 0, 0, &lookup, child_style)
    else {
        return;
    };

    let mut nodes = [n0, n1];
    solver::measure::measure_snapshot_node(&mut nodes, 1, &lookup, None, true);
    solver::measure::measure_snapshot_node(&mut nodes, 0, &lookup, None, true);
    solver::resolve_snapshot_rect(
        &mut nodes[0],
        &lookup,
        parent_rect.x,
        parent_rect.y,
        parent_rect.w,
        parent_rect.h,
        true,
    );
    let wrap_changed =
        solver::layout_snapshot_children(&mut nodes, 0, &lookup, LayoutEnv::NONE, true);
    assert!(!wrap_changed);
    assert_eq!(fast, nodes[1].rect);
}

#[kani::proof]
fn proof_layout_insets_applied_cleanly_to_content_rect() {
    use crate::ui::layout::Padding;

    let x = any_u8_px(0, 64);
    let y = any_u8_px(0, 64);
    let w = any_u8_px(0, 128);
    let h = any_u8_px(0, 128);
    let pad_l = any_u8_px(0, 16);
    let pad_r = any_u8_px(0, 16);
    let pad_t = any_u8_px(0, 16);
    let pad_b = any_u8_px(0, 16);

    let border_i: i16 = kani::any();
    let sb_r_i: i16 = kani::any();
    let sb_b_i: i16 = kani::any();
    kani::assume((-8..=24).contains(&border_i));
    kani::assume((-8..=24).contains(&sb_r_i));
    kani::assume((-8..=24).contains(&sb_b_i));

    let insets = LayoutInsets {
        border: Fixed::from_int(i32::from(border_i)),
        scrollbar_right: Fixed::from_int(i32::from(sb_r_i)),
        scrollbar_bottom: Fixed::from_int(i32::from(sb_b_i)),
    };
    let padding = Padding {
        top: Dimension::Px(pad_t),
        right: Dimension::Px(pad_r),
        bottom: Dimension::Px(pad_b),
        left: Dimension::Px(pad_l),
    };

    let e = Entity {
        id: 0,
        generation: 1,
    };
    let mut node = SnapshotNode::new(e, &LayoutStyle::default());
    node.rect = Rect { x, y, w, h };

    let bw = insets.border.max(Fixed::ZERO);
    let sbr = insets.scrollbar_right.max(Fixed::ZERO);
    let sbb = insets.scrollbar_bottom.max(Fixed::ZERO);

    let pad_rect = node.padding_rect(insets);
    assert!(pad_rect.w >= Fixed::ZERO && pad_rect.h >= Fixed::ZERO);
    assert_eq!(pad_rect.x, x + bw);
    assert_eq!(pad_rect.y, y + bw);

    let content = node.content_rect(padding, insets);
    assert!(content.w >= Fixed::ZERO && content.h >= Fixed::ZERO);
    assert_eq!(content.x, x + pad_l + bw);
    assert_eq!(content.y, y + pad_t + bw);

    let inset_x = SnapshotNode::static_inset_x(padding, insets);
    let inset_y = SnapshotNode::static_inset_y(padding, insets);
    assert_eq!(inset_x, pad_l + pad_r + bw * 2 + sbr);
    assert_eq!(inset_y, pad_t + pad_b + bw * 2 + sbb);
    assert_eq!(content.w, (w - inset_x).max(Fixed::ZERO));
    assert_eq!(content.h, (h - inset_y).max(Fixed::ZERO));
    assert_eq!(
        crate::ui::layout::hash_layout_style(&LayoutStyle::default()),
        crate::ui::layout::hash_layout_style_with_insets(
            &LayoutStyle::default(),
            LayoutInsets::ZERO
        )
    );
}

#[kani::proof]
fn proof_dimension_em_tag_distinct_and_resolution_bounded() {
    fn any_dim() -> Dimension {
        let tag: u8 = kani::any();
        kani::assume(tag < 5);
        let bits: i32 = kani::any();
        let v = Fixed::from_bits(bits);
        match tag {
            0 => Dimension::Auto,
            1 => Dimension::Content,
            2 => Dimension::Px(v),
            3 => Dimension::Percent(v),
            _ => Dimension::Em(v),
        }
    }

    let a = any_dim();
    let b = any_dim();
    assert_eq!(
        super::super::style::dim_word(a) == super::super::style::dim_word(b),
        a == b
    );

    let em_bits: i32 = kani::any();
    kani::assume((-64 * 256..=64 * 256).contains(&em_bits));
    let em_val = Fixed::from_bits(em_bits);
    let lh_px: u8 = kani::any();
    kani::assume((1..=64).contains(&lh_px));
    let lh = Fixed::from_int(i32::from(lh_px));

    let dim = Dimension::Em(em_val);
    assert!(dim.resolve(Fixed::from_int(100)).is_none());
    let resolved = dim.resolve_em(lh);
    assert_eq!(resolved, Dimension::Px(em_val * lh));
    if let Dimension::Px(px) = resolved {
        assert!(px.to_bits().abs() <= 64 * 64 * 256);
    } else {
        unreachable!("Em must resolve to Px");
    }

    let mut style = LayoutStyle::default();
    style.width = dim;
    style.row_gap = dim;
    assert!(style.has_em());
    style.resolve_em(lh);
    assert!(!style.has_em());
    assert_eq!(style.width, Dimension::Px(em_val * lh));
    assert_eq!(style.row_gap, Dimension::Px(em_val * lh));
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_absolute_auto_container_measure_and_box_bounds() {
    use crate::ui::layout::{FlexDirection, Padding};

    let parent_w = Fixed::from_int(64);
    let parent_h = Fixed::from_int(64);
    let (abs_left, abs_top) = if kani::any() {
        (Fixed::from_int(12), Fixed::from_int(8))
    } else {
        (Fixed::ZERO, Fixed::ZERO)
    };
    let abs_pad = if kani::any() {
        Fixed::from_int(4)
    } else {
        Fixed::ZERO
    };
    let abs_border = if kani::any() {
        Fixed::from_int(2)
    } else {
        Fixed::ZERO
    };
    let child_w = any_u8_px(4, 24);
    let child_h = any_u8_px(4, 24);
    let dir = if kani::any() {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    };

    let mut abs_style = LayoutStyle::default();
    abs_style.position = Position::Absolute;
    abs_style.direction = dir;
    abs_style.left = Dimension::Px(abs_left);
    abs_style.top = Dimension::Px(abs_top);
    abs_style.width = Dimension::Auto;
    abs_style.height = Dimension::Auto;
    abs_style.padding = Padding::from_dim(Dimension::Px(abs_pad));

    let mut leaf_style = LayoutStyle::default();
    leaf_style.width = Dimension::Px(child_w);
    leaf_style.height = Dimension::Px(child_h);

    let e0 = Entity {
        id: 0,
        generation: 1,
    };
    let e1 = Entity {
        id: 1,
        generation: 1,
    };
    let default_style = LayoutStyle::default();
    let abs_insets = LayoutInsets::border(abs_border);
    let mut n0 = SnapshotNode::new(e0, &default_style);
    n0.first_child = 1;
    n0.child_count = 1;
    let mut n1 = SnapshotNode::new(e1, &default_style);
    n1.first_child = 2;

    let mut nodes = [n0, n1];
    let lookup = ThreeNodeStyles {
        styles: [abs_style, leaf_style, LayoutStyle::default()],
        insets: [abs_insets, LayoutInsets::ZERO, LayoutInsets::ZERO],
    };

    solver::measure::measure_snapshot_node(&mut nodes, 1, &lookup, None, true);
    solver::measure::measure_snapshot_node(&mut nodes, 0, &lookup, None, true);

    let expected_w = child_w + (abs_pad + abs_border) * 2;
    let expected_h = child_h + (abs_pad + abs_border) * 2;
    assert_eq!(nodes[0].measured_width(), Some(expected_w));
    assert_eq!(nodes[0].measured_height(), Some(expected_h));

    let abs_box = solver::absolute::resolve_absolute_box(
        &abs_style,
        None,
        nodes[0].flags,
        nodes[0].min_content_width,
        nodes[0].measured_width(),
        nodes[0].measured_height(),
        Fixed::ZERO,
        Fixed::ZERO,
        parent_w,
        parent_h,
    );
    assert_eq!(abs_box.0, abs_left);
    assert_eq!(abs_box.1, abs_top);
    assert_eq!(abs_box.2, expected_w);
    assert_eq!(abs_box.3, expected_h);
}
