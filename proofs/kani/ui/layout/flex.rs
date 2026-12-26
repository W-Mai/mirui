use core::mem::ManuallyDrop;

use super::{
    AlignItems, Dimension, Fixed, FlexAxis, FlexDirection, JustifyContent, LayoutNode, LayoutStyle,
    Position, constrain_size, constraint_bounds, justify_spacing, next_line, resolve_flex_unit,
    resolve_shrink_plan, solve_fixed_box_leaf,
};

fn any_fixed_px(min_px: i16, max_px: i16) -> Fixed {
    let v: i16 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

fn any_u8_px(min_px: u8, max_px: u8) -> Fixed {
    let v: u8 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

fn any_dim_no_percent(allow_content: bool, max_px: u8) -> Dimension {
    let tag: u8 = kani::any();
    if allow_content {
        kani::assume(tag < 3);
    } else {
        kani::assume(tag < 2);
    }
    match tag {
        0 => Dimension::Auto,
        1 => Dimension::Px(any_u8_px(0, max_px)),
        _ => Dimension::Content,
    }
}

fn any_justify() -> JustifyContent {
    let tag: u8 = kani::any();
    kani::assume(tag < 6);
    match tag {
        0 => JustifyContent::FlexStart,
        1 => JustifyContent::FlexEnd,
        2 => JustifyContent::Center,
        3 => JustifyContent::SpaceBetween,
        4 => JustifyContent::SpaceAround,
        _ => JustifyContent::SpaceEvenly,
    }
}

fn any_align() -> AlignItems {
    let tag: u8 = kani::any();
    kani::assume(tag < 4);
    match tag {
        0 => AlignItems::FlexStart,
        1 => AlignItems::FlexEnd,
        2 => AlignItems::Center,
        _ => AlignItems::Stretch,
    }
}

#[kani::proof]
fn proof_constrain_size_bounds_and_idempotence() {
    let size = any_fixed_px(-1024, 1024);
    let parent = any_fixed_px(0, 1024);
    let has_intrinsic: bool = kani::any();
    let intrinsic = has_intrinsic.then(|| any_fixed_px(-1024, 1024));

    let any_signed_dim = || {
        let tag: u8 = kani::any();
        kani::assume(tag < 3);
        match tag {
            0 => Dimension::Auto,
            1 => Dimension::Px(any_fixed_px(-1024, 1024)),
            _ => Dimension::Content,
        }
    };
    let min = any_signed_dim();
    let max = any_signed_dim();

    let (min_b, max_b) = constraint_bounds(min, max, parent, intrinsic);
    assert!(min_b >= Fixed::ZERO);
    if let Some(mx) = max_b {
        assert!(mx >= min_b);
    }

    let out = constrain_size(size, min, max, parent, intrinsic);
    assert!(out >= Fixed::ZERO);
    assert!(out >= min_b);
    if let Some(mx) = max_b {
        assert!(out <= mx);
    }
    if size >= min_b && max_b.is_none_or(|mx| size <= mx) {
        assert_eq!(out, size);
    }
    assert_eq!(constrain_size(out, min, max, parent, intrinsic), out);
}

#[kani::proof]
fn proof_constrain_size_percent_bounds() {
    let size = any_fixed_px(-256, 512);
    let parent = any_u8_px(0, 200);
    let min_pct: u8 = kani::any();
    let max_pct: u8 = kani::any();
    kani::assume(min_pct <= 100 && max_pct <= 100);
    let min = Dimension::Percent(Fixed::from_int(i32::from(min_pct)));
    let max = Dimension::Percent(Fixed::from_int(i32::from(max_pct)));

    let (min_b, max_b) = constraint_bounds(min, max, parent, None);
    assert!(min_b >= Fixed::ZERO);
    let Some(mx) = max_b else {
        unreachable!("percent max resolves to Some");
    };
    assert!(mx >= min_b);

    let out = constrain_size(size, min, max, parent, None);
    assert!(out >= min_b && out <= mx);
    assert_eq!(constrain_size(out, min, max, parent, None), out);
}

#[kani::proof]
fn proof_justify_spacing_sound_and_within_free_space() {
    let justify = any_justify();
    let free_bits: i32 = kani::any();
    kani::assume((0..=4096 * 256).contains(&free_bits));
    let free_space = Fixed::from_bits(free_bits);

    let item_count: usize = kani::any();
    kani::assume(item_count <= 16);

    let (offset, gap) = justify_spacing(justify, free_space, item_count);
    assert!(offset >= Fixed::ZERO);
    assert!(gap >= Fixed::ZERO);

    let between = if item_count > 1 {
        gap * (item_count as i32 - 1)
    } else {
        Fixed::ZERO
    };
    assert!(offset + between <= free_space);

    match justify {
        JustifyContent::FlexStart => {
            assert_eq!(offset, Fixed::ZERO);
            assert_eq!(gap, Fixed::ZERO);
        }
        JustifyContent::FlexEnd => {
            assert_eq!(offset, free_space);
            assert_eq!(gap, Fixed::ZERO);
        }
        JustifyContent::Center => {
            assert_eq!(gap, Fixed::ZERO);
            let rem = free_space.to_bits() - offset.to_bits() * 2;
            assert!((0..=1).contains(&rem));
        }
        JustifyContent::SpaceBetween if item_count > 1 => {
            assert_eq!(offset, Fixed::ZERO);
            let gaps = item_count as i32 - 1;
            let rem = free_space.to_bits() - gap.to_bits() * gaps;
            assert!(rem >= 0 && rem < gaps);
        }
        JustifyContent::SpaceEvenly => {
            assert_eq!(offset, gap);
            let slots = item_count as i32 + 1;
            let rem = free_space.to_bits() - gap.to_bits() * slots;
            assert!(rem >= 0 && rem < slots);
        }
        JustifyContent::SpaceAround if item_count > 0 => {
            assert!(offset * 2 <= gap);
            assert!(offset * 2 + between <= free_space);
        }
        JustifyContent::SpaceBetween | JustifyContent::SpaceAround => {
            assert_eq!(offset, Fixed::ZERO);
            assert_eq!(gap, Fixed::ZERO);
        }
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_flex_grow_water_filling_optimality() {
    let is_row: bool = kani::any();
    let main_size = any_u8_px(0, 128);

    let g0: u8 = kani::any();
    let g1: u8 = kani::any();
    kani::assume((1..=3).contains(&g0) && (1..=3).contains(&g1));
    let min0 = any_u8_px(0, 128);
    let min1 = any_u8_px(0, 128);
    let max0 = any_u8_px(0, 128);
    let max1 = any_u8_px(0, 128);

    let make_flow = |grow: u8, min_v: Fixed, max_v: Fixed| {
        let mut style = LayoutStyle::default();
        style.grow = Fixed::from_int(i32::from(grow));
        if is_row {
            style.min_width = Dimension::Px(min_v);
            style.max_width = Dimension::Px(max_v);
        } else {
            style.min_height = Dimension::Px(min_v);
            style.max_height = Dimension::Px(max_v);
        }
        LayoutNode::new(style)
    };

    let flow = ManuallyDrop::new([make_flow(g0, min0, max0), make_flow(g1, min1, max1)]);
    let grow_total = Fixed::from_int(i32::from(g0) + i32::from(g1));
    let unit = resolve_flex_unit(&*flow, is_row, main_size, main_size, grow_total);

    let s0 = super::base_main_size(&flow[0], is_row, main_size, unit);
    let s1 = super::base_main_size(&flow[1], is_row, main_size, unit);

    let eff_max0 = max0.max(min0);
    let eff_max1 = max1.max(min1);
    assert!(s0 >= min0 && s0 <= eff_max0);
    assert!(s1 >= min1 && s1 <= eff_max1);

    // Water-filling optimality (CSS Flexbox §9.7):
    // 1. When mins fit, allocated total NEVER overflows main_size.
    // 2. When maxes can absorb main_size, slack is bounded by Q24.8 division truncation.
    // 3. When maxes are smaller than main_size, every item saturates at its max.
    if min0 + min1 <= main_size {
        assert!(s0 + s1 <= main_size);
        if eff_max0 + eff_max1 >= main_size {
            let slack = main_size.to_bits() - (s0 + s1).to_bits();
            assert!(slack >= 0 && slack <= i32::from(g0) + i32::from(g1));
        } else {
            assert_eq!(s0, eff_max0);
            assert_eq!(s1, eff_max1);
        }
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_flex_grow_absolute_child_isolation() {
    let main_size = any_u8_px(0, 128);
    let min0 = any_u8_px(0, 96);
    let max0 = any_u8_px(0, 128);
    let min1 = any_u8_px(0, 96);
    let max1 = any_u8_px(0, 128);

    let make_flow = |min_v: Fixed, max_v: Fixed| {
        let mut style = LayoutStyle::default();
        style.grow = Fixed::ONE;
        style.min_width = Dimension::Px(min_v);
        style.max_width = Dimension::Px(max_v);
        LayoutNode::new(style)
    };

    let mut abs_style = LayoutStyle::default();
    abs_style.position = Position::Absolute;
    abs_style.grow = Fixed::from_int(2);
    abs_style.min_width = Dimension::Px(any_u8_px(0, 128));
    abs_style.max_width = Dimension::Px(any_u8_px(0, 128));

    let flow_only = ManuallyDrop::new([make_flow(min0, max0), make_flow(min1, max1)]);
    let with_abs = ManuallyDrop::new([
        make_flow(min0, max0),
        LayoutNode::new(abs_style),
        make_flow(min1, max1),
    ]);

    let grow_total = Fixed::from_int(2);
    let unit_only = resolve_flex_unit(&*flow_only, true, main_size, main_size, grow_total);
    let unit_with_abs = resolve_flex_unit(&*with_abs, true, main_size, main_size, grow_total);
    assert_eq!(unit_with_abs, unit_only);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_flex_shrink_water_filling_bounds_and_tightness() {
    let main_size = any_u8_px(0, 32);
    let b0 = any_u8_px(1, 16);
    let b1 = any_u8_px(1, 16);
    let min0 = any_u8_px(0, 16);
    let min1 = any_u8_px(0, 16);
    kani::assume(min0 <= b0 && min1 <= b1);

    let k0: u8 = kani::any();
    let k1: u8 = kani::any();
    kani::assume((1..=2).contains(&k0) && (1..=2).contains(&k1));

    let make_item = |base: Fixed, min_v: Fixed, shrink: u8| {
        let mut style = LayoutStyle::default();
        style.width = Dimension::Px(base);
        style.min_width = Dimension::Px(min_v);
        style.shrink = Fixed::from_int(i32::from(shrink));
        LayoutNode::new(style)
    };

    let children = ManuallyDrop::new([make_item(b0, min0, k0), make_item(b1, min1, k1)]);
    let axis = FlexAxis {
        is_row: true,
        main_size,
        cross_size: Fixed::from_int(32),
        main_gap: Fixed::ZERO,
        should_wrap: false,
        scrolls_x: false,
    };

    let overflow = (b0 + b1 - main_size).max(Fixed::ZERO);
    let plan = resolve_shrink_plan(&*children, axis, Fixed::ZERO, overflow);
    let mut cursor = plan.cursor();
    let out0 = cursor.apply(&children[0], axis, b0);
    let out1 = cursor.apply(&children[1], axis, b1);

    assert!(out0 >= min0 && out0 <= b0);
    assert!(out1 >= min1 && out1 <= b1);

    let reduced = (b0 - out0) + (b1 - out1);
    assert!(reduced <= overflow);

    let max_reducible = (b0 - min0) + (b1 - min1);
    if overflow == Fixed::ZERO {
        assert_eq!(out0, b0);
        assert_eq!(out1, b1);
    } else if max_reducible <= overflow {
        assert_eq!(out0, min0);
        assert_eq!(out1, min1);
    } else {
        // Exact rational partitioning guarantees 0-bit rounding gap for 2 items.
        assert_eq!(reduced, overflow);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_layout_line_non_overlap_and_non_negative() {
    let is_row: bool = kani::any();
    let justify = any_justify();
    let align = any_align();
    let avail_w = any_u8_px(0, 64);
    let avail_h = any_u8_px(0, 64);
    let gap = any_u8_px(0, 8);

    let make_child = || {
        let mut s = LayoutStyle::default();
        s.width = any_dim_no_percent(false, 40);
        s.height = any_dim_no_percent(false, 40);
        let g: u8 = kani::any();
        kani::assume(g <= 1);
        s.grow = Fixed::from_int(i32::from(g));
        LayoutNode::new(s)
    };

    let mut children = ManuallyDrop::new([make_child(), make_child()]);
    let (main_size, cross_size) = if is_row {
        (avail_w, avail_h)
    } else {
        (avail_h, avail_w)
    };
    let layout = super::LineLayout {
        inner_x: Fixed::ZERO,
        inner_y: Fixed::ZERO,
        axis: FlexAxis {
            is_row,
            main_size,
            cross_size,
            main_gap: gap,
            should_wrap: false,
            scrolls_x: false,
        },
        line_cross: cross_size,
        line_offset: Fixed::ZERO,
        justify,
        align,
        item_count: 2,
        single_line: true,
    };

    let _ = super::layout_line(&mut *children, layout);

    let r0 = children[0].rect;
    let r1 = children[1].rect;
    assert!(r0.w >= Fixed::ZERO && r0.h >= Fixed::ZERO);
    assert!(r1.w >= Fixed::ZERO && r1.h >= Fixed::ZERO);
    if is_row {
        assert!(r0.x + r0.w + gap <= r1.x);
    } else {
        assert!(r0.y + r0.h + gap <= r1.y);
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_solve_fixed_box_leaf_stack_matches_layout_stack_bit_exact() {
    let justify = any_justify();
    let align = any_align();

    let parent_w = any_u8_px(16, 128);
    let parent_h = any_u8_px(16, 128);
    let pad = any_u8_px(0, 8);
    let origin_x = any_u8_px(0, 32);
    let origin_y = any_u8_px(0, 32);

    let mut parent_style = LayoutStyle::default();
    parent_style.direction = FlexDirection::Stack;
    parent_style.justify = justify;
    parent_style.align = align;
    parent_style.width = Dimension::Px(parent_w);
    parent_style.height = Dimension::Px(parent_h);
    parent_style.padding = super::super::Padding::from_dim(Dimension::Px(pad));

    let c0_style = LayoutStyle {
        width: Dimension::Px(any_u8_px(0, 48)),
        height: Dimension::Px(any_u8_px(0, 48)),
        ..LayoutStyle::default()
    };
    let mut next_style = LayoutStyle::default();
    next_style.width = any_dim_no_percent(false, 64);
    next_style.height = any_dim_no_percent(false, 64);
    next_style.min_width = any_dim_no_percent(false, 32);
    next_style.max_width = any_dim_no_percent(false, 64);
    next_style.min_height = any_dim_no_percent(false, 32);
    next_style.max_height = any_dim_no_percent(false, 64);

    let parent_rect = super::Rect {
        x: origin_x,
        y: origin_y,
        w: parent_w,
        h: parent_h,
    };

    let mut fast_tree = ManuallyDrop::new(LayoutNode::new(parent_style));
    fast_tree.rect = parent_rect;
    fast_tree.border_inset = any_u8_px(0, 16);
    fast_tree.children = alloc::vec::Vec::with_capacity(1);
    fast_tree.children.push(LayoutNode::new(c0_style));

    let Some(fast_rect) = solve_fixed_box_leaf(&fast_tree, 0, next_style) else {
        return;
    };

    let inner = fast_tree.content_rect();
    let mut slow_children = ManuallyDrop::new([LayoutNode::new(next_style)]);
    let _ = super::layout_stack_children(&mut *slow_children, inner, justify, align, false);

    assert_eq!(slow_children[0].rect, fast_rect);
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_solve_fixed_box_leaf_flex_two_children_matches_layout_line_bit_exact() {
    let is_row: bool = kani::any();
    let dir = if is_row {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    };
    let justify = any_justify();
    let align = any_align();

    let parent_w = any_u8_px(16, 128);
    let parent_h = any_u8_px(16, 128);
    let pad = any_u8_px(0, 8);
    let gap = any_u8_px(0, 8);
    let origin_x = any_u8_px(0, 32);
    let origin_y = any_u8_px(0, 32);

    let mut parent_style = LayoutStyle::default();
    parent_style.direction = dir;
    parent_style.justify = justify;
    parent_style.align = align;
    parent_style.width = Dimension::Px(parent_w);
    parent_style.height = Dimension::Px(parent_h);
    parent_style.padding = super::super::Padding::from_dim(Dimension::Px(pad));
    parent_style.row_gap = Dimension::Px(gap);
    parent_style.column_gap = Dimension::Px(gap);

    let c0_style = LayoutStyle {
        width: Dimension::Px(any_u8_px(0, 48)),
        height: Dimension::Px(any_u8_px(0, 48)),
        ..LayoutStyle::default()
    };
    let c1_style = LayoutStyle {
        width: Dimension::Px(any_u8_px(0, 48)),
        height: Dimension::Px(any_u8_px(0, 48)),
        ..LayoutStyle::default()
    };
    let mut next_style = LayoutStyle::default();
    next_style.width = any_dim_no_percent(false, 64);
    next_style.height = any_dim_no_percent(false, 64);
    next_style.min_width = any_dim_no_percent(false, 32);
    next_style.max_width = any_dim_no_percent(false, 64);
    next_style.min_height = any_dim_no_percent(false, 32);
    next_style.max_height = any_dim_no_percent(false, 64);

    let mut parent = ManuallyDrop::new(LayoutNode::new(parent_style));
    parent.rect = super::Rect {
        x: origin_x,
        y: origin_y,
        w: parent_w,
        h: parent_h,
    };
    parent.border_inset = any_u8_px(0, 16);
    let inner = parent.content_rect();
    let (main_size, cross_size) = if is_row {
        (inner.w, inner.h)
    } else {
        (inner.h, inner.w)
    };
    let layout = super::LineLayout {
        inner_x: inner.x,
        inner_y: inner.y,
        axis: FlexAxis {
            is_row,
            main_size,
            cross_size,
            main_gap: gap,
            should_wrap: false,
            scrolls_x: false,
        },
        line_cross: cross_size,
        line_offset: Fixed::ZERO,
        justify,
        align,
        item_count: 2,
        single_line: true,
    };

    let mut fast_children =
        ManuallyDrop::new([LayoutNode::new(c0_style), LayoutNode::new(c1_style)]);
    let _ = super::layout_line(&mut *fast_children, layout);

    let child_index: usize = if kani::any() { 1 } else { 0 };
    parent.children = alloc::vec::Vec::with_capacity(2);
    let [fc0, fc1] = ManuallyDrop::into_inner(fast_children);
    parent.children.push(fc0);
    parent.children.push(fc1);

    let Some(fast_rect) = solve_fixed_box_leaf(&parent, child_index, next_style) else {
        return;
    };

    // Non-last flow child must never be accepted; only index 1 under FlexStart may pass.
    assert_eq!(child_index, 1);
    assert_eq!(justify, JustifyContent::FlexStart);

    let mut slow_children =
        ManuallyDrop::new([LayoutNode::new(c0_style), LayoutNode::new(next_style)]);
    let _ = super::layout_line(&mut *slow_children, layout);

    assert_eq!(slow_children[0].rect, parent.children[0].rect);
    assert_eq!(slow_children[1].rect, fast_rect);
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_solve_fixed_box_leaf_percent_matches_layout_bit_exact() {
    let is_row: bool = kani::any();
    let dir = if is_row {
        FlexDirection::Row
    } else {
        FlexDirection::Column
    };
    let justify = any_justify();
    let align = any_align();
    let parent_w = any_u8_px(16, 128);
    let parent_h = any_u8_px(16, 128);
    let pct_w: u8 = kani::any();
    let pct_h: u8 = kani::any();
    kani::assume(pct_w <= 100 && pct_h <= 100);

    let mut parent_style = LayoutStyle::default();
    parent_style.direction = dir;
    parent_style.justify = justify;
    parent_style.align = align;
    parent_style.width = Dimension::Px(parent_w);
    parent_style.height = Dimension::Px(parent_h);

    let initial = LayoutStyle {
        width: Dimension::Px(Fixed::from_int(10)),
        height: Dimension::Px(Fixed::from_int(10)),
        ..LayoutStyle::default()
    };
    let next_style = LayoutStyle {
        width: Dimension::Percent(Fixed::from_int(i32::from(pct_w))),
        height: Dimension::Percent(Fixed::from_int(i32::from(pct_h))),
        ..LayoutStyle::default()
    };

    let mut parent = ManuallyDrop::new(LayoutNode::new(parent_style));
    parent.rect = super::Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: parent_w,
        h: parent_h,
    };
    parent.border_inset = any_u8_px(0, 16);
    parent.children = alloc::vec::Vec::with_capacity(1);
    parent.children.push(LayoutNode::new(initial));

    let Some(fast_rect) = solve_fixed_box_leaf(&parent, 0, next_style) else {
        return;
    };

    let inner = parent.content_rect();
    let (main_size, cross_size) = if is_row {
        (inner.w, inner.h)
    } else {
        (inner.h, inner.w)
    };
    let layout = super::LineLayout {
        inner_x: inner.x,
        inner_y: inner.y,
        axis: FlexAxis {
            is_row,
            main_size,
            cross_size,
            main_gap: Fixed::ZERO,
            should_wrap: false,
            scrolls_x: false,
        },
        line_cross: cross_size,
        line_offset: Fixed::ZERO,
        justify,
        align,
        item_count: 1,
        single_line: true,
    };
    let mut slow_children = ManuallyDrop::new([LayoutNode::new(next_style)]);
    let _ = super::layout_line(&mut *slow_children, layout);

    assert_eq!(slow_children[0].rect, fast_rect);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_next_line_wrap_partitions_every_flow_child_once() {
    let should_wrap: bool = kani::any();
    let is_row: bool = kani::any();
    let main_size = any_u8_px(0, 64);
    let main_gap = any_u8_px(0, 8);

    let make_node = || {
        let mut s = LayoutStyle::default();
        if kani::any() {
            s.position = Position::Absolute;
        }
        s.width = Dimension::Px(any_u8_px(0, 48));
        s.height = Dimension::Px(any_u8_px(0, 48));
        LayoutNode::new(s)
    };

    let children = ManuallyDrop::new([make_node(), make_node(), make_node()]);
    let is_flow = |i: usize| children[i].style.position != Position::Absolute;
    let flow_total = usize::from(is_flow(0)) + usize::from(is_flow(1)) + usize::from(is_flow(2));

    let axis = FlexAxis {
        is_row,
        main_size,
        cross_size: Fixed::from_int(64),
        main_gap,
        should_wrap,
        scrolls_x: false,
    };

    let mut cursor = 0usize;
    let mut seen_items = 0usize;
    let mut lines = 0usize;

    for _ in 0..3 {
        let Some(line) = next_line(&*children, cursor, axis) else {
            break;
        };
        assert!(line.start >= cursor);
        assert!(line.end > line.start);
        assert!(line.end <= 3);
        assert!(line.item_count >= 1);
        assert!(line.natural_cross >= Fixed::ZERO);

        if cursor < line.start && cursor < 3 {
            assert!(!is_flow(cursor));
        }
        if cursor + 1 < line.start && cursor + 1 < 3 {
            assert!(!is_flow(cursor + 1));
        }

        let actual_flow = usize::from(line.start <= 0 && 0 < line.end && is_flow(0))
            + usize::from(line.start <= 1 && 1 < line.end && is_flow(1))
            + usize::from(line.start <= 2 && 2 < line.end && is_flow(2));
        assert_eq!(actual_flow, line.item_count);

        seen_items += line.item_count;
        lines += 1;
        cursor = line.end;
    }

    assert!(next_line(&*children, cursor, axis).is_none());
    if cursor == 0 {
        assert!(!is_flow(0) && !is_flow(1) && !is_flow(2));
    } else if cursor == 1 {
        assert!(!is_flow(1) && !is_flow(2));
    } else if cursor == 2 {
        assert!(!is_flow(2));
    }
    assert_eq!(seen_items, flow_total);
    assert!(lines <= flow_total);
}

#[kani::proof]
fn proof_layout_node_border_inset_and_content_rect_bounds() {
    let x = any_u8_px(0, 64);
    let y = any_u8_px(0, 64);
    let w = any_u8_px(0, 128);
    let h = any_u8_px(0, 128);
    let pad_l = any_u8_px(0, 24);
    let pad_r = any_u8_px(0, 24);
    let pad_t = any_u8_px(0, 24);
    let pad_b = any_u8_px(0, 24);
    let border = any_fixed_px(-8, 32);

    let mut style = LayoutStyle::default();
    style.padding = super::super::Padding {
        top: Dimension::Px(pad_t),
        right: Dimension::Px(pad_r),
        bottom: Dimension::Px(pad_b),
        left: Dimension::Px(pad_l),
    };
    let mut node = ManuallyDrop::new(LayoutNode::new(style));
    node.rect = super::Rect { x, y, w, h };
    node.border_inset = border;

    let pad_rect = node.padding_rect();
    let bw = border.max(Fixed::ZERO);
    assert!(pad_rect.w >= Fixed::ZERO && pad_rect.h >= Fixed::ZERO);
    assert_eq!(pad_rect.x, x + bw);
    assert_eq!(pad_rect.y, y + bw);

    let content = node.content_rect();
    assert!(content.w >= Fixed::ZERO && content.h >= Fixed::ZERO);
    assert_eq!(content.x, x + pad_l + bw);
    assert_eq!(content.y, y + pad_t + bw);
    if pad_l + pad_r + bw * 2 <= w {
        assert_eq!(content.w, w - pad_l - pad_r - bw * 2);
    } else {
        assert_eq!(content.w, Fixed::ZERO);
    }
    if pad_t + pad_b + bw * 2 <= h {
        assert_eq!(content.h, h - pad_t - pad_b - bw * 2);
    } else {
        assert_eq!(content.h, Fixed::ZERO);
    }
}
