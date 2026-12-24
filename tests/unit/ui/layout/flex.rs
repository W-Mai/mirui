use super::*;
use crate::ui::layout::{LayoutStyle, Padding};

#[test]
fn align_stretch_overrides_intrinsic_cross_size_only_for_auto() {
    let mut column = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Stretch,
        width: Dimension::px(200),
        height: Dimension::px(120),
        ..Default::default()
    });

    let mut auto_text = LayoutNode::new(LayoutStyle::default());
    auto_text.set_intrinsic_size(Fixed::from_int(48), Fixed::from_int(16));

    let mut capped_text = LayoutNode::new(LayoutStyle {
        max_width: Dimension::px(120),
        ..Default::default()
    });
    capped_text.set_intrinsic_size(Fixed::from_int(48), Fixed::from_int(16));

    let mut explicit_text = LayoutNode::new(LayoutStyle {
        width: Dimension::px(72),
        ..Default::default()
    });
    explicit_text.set_intrinsic_size(Fixed::from_int(48), Fixed::from_int(16));

    column.add_child(auto_text);
    column.add_child(capped_text);
    column.add_child(explicit_text);

    compute_layout(
        &mut column,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(120),
    );

    assert_eq!(column.children[0].rect, Rect::new(0, 0, 200, 16));
    assert_eq!(column.children[1].rect, Rect::new(0, 16, 120, 16));
    assert_eq!(column.children[2].rect, Rect::new(0, 32, 72, 16));
}

#[test]
fn stack_overlays_children_with_alignment_and_stretch() {
    let mut stack = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Stack,
        justify: JustifyContent::Center,
        align: AlignItems::Center,
        padding: Padding::hv(10, 5),
        width: Dimension::px(120),
        height: Dimension::px(70),
        ..Default::default()
    });

    // Auto without intrinsic fills content_rect (100x60 at (10, 5))
    let fill_layer = LayoutNode::new(LayoutStyle::default());
    // Intrinsic text stays natural size and centers inside content_rect
    let mut label = LayoutNode::new(LayoutStyle::default());
    label.set_intrinsic_size(Fixed::from_int(40), Fixed::from_int(20));
    // Absolute child positions relative to border box (0, 0, 120, 70)
    let badge = LayoutNode::new(LayoutStyle {
        position: Position::Absolute,
        left: Dimension::px(4),
        top: Dimension::px(6),
        width: Dimension::px(12),
        height: Dimension::px(12),
        ..Default::default()
    });

    stack.add_child(fill_layer);
    stack.add_child(label);
    stack.add_child(badge);

    compute_layout(
        &mut stack,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(70),
    );

    assert_eq!(stack.children[0].rect, Rect::new(10, 5, 100, 60));
    assert_eq!(stack.children[1].rect, Rect::new(40, 25, 40, 20));
    assert_eq!(stack.children[2].rect, Rect::new(4, 6, 12, 12));

    // With AlignItems::Stretch, intrinsic Auto child stretches to fill content_rect
    stack.style.align = AlignItems::Stretch;
    compute_layout(
        &mut stack,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(70),
    );
    assert_eq!(stack.children[1].rect, Rect::new(10, 5, 100, 60));
}

#[test]
fn containers_hug_content_and_propagate_flexibility_per_axis() {
    // Column (200x160) containing:
    //   0: Row (height: Auto) with fixed 40x20 child, grow:1 spacer, fixed 30x24 child
    //      -> hugs height 24px, flexes horizontally to 200px
    //   1: Nested Column -> Column -> child(grow: 1)
    //      -> propagates flex vertically through both wrapper Columns with zero grow on wrappers
    //   2: Footer Row (height: Auto) with fixed 50x18 child -> hugs height 18px
    let mut root = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(200),
        height: Dimension::px(160),
        row_gap: Dimension::px(4),
        ..Default::default()
    });

    let mut header = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        ..Default::default()
    });
    header.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(40),
        height: Dimension::px(20),
        ..Default::default()
    }));
    header.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        ..Default::default()
    }));
    header.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(30),
        height: Dimension::px(24),
        ..Default::default()
    }));

    let mut outer_wrapper = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        ..Default::default()
    });
    let mut inner_wrapper = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        ..Default::default()
    });
    inner_wrapper.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        ..Default::default()
    }));
    outer_wrapper.add_child(inner_wrapper);

    let mut footer = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        ..Default::default()
    });
    footer.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(50),
        height: Dimension::px(18),
        ..Default::default()
    }));

    root.add_child(header);
    root.add_child(outer_wrapper);
    root.add_child(footer);

    compute_layout(
        &mut root,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(160),
    );

    // Header hugs height = 24, fills width = 200; spacer pushes right child to x = 170
    assert_eq!(root.children[0].rect, Rect::new(0, 0, 200, 24));
    assert_eq!(root.children[0].children[2].rect, Rect::new(170, 0, 30, 24));
    // Middle nested wrapper claims remaining 160 - 24 - 18 - 8 = 110px
    assert_eq!(root.children[1].rect, Rect::new(0, 28, 200, 110));
    assert_eq!(
        root.children[1].children[0].children[0].rect,
        Rect::new(0, 28, 200, 110)
    );
    // Footer hugs height = 18 at bottom (y = 142)
    assert_eq!(root.children[2].rect, Rect::new(0, 142, 200, 18));
}

#[test]
fn auto_text_clamps_to_column_and_stack_without_stretching_short_text() {
    let mut column = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Center,
        padding: Padding::hv(10, 0),
        width: Dimension::px(100),
        height: Dimension::px(120),
        ..Default::default()
    });

    let mut short_text = LayoutNode::new(LayoutStyle::default());
    short_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    short_text.set_intrinsic_size(Fixed::from_int(30), Fixed::from_int(14));

    let mut long_text = LayoutNode::new(LayoutStyle::default());
    long_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    long_text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));

    let mut content_text = LayoutNode::new(LayoutStyle {
        width: Dimension::Content,
        ..Default::default()
    });
    content_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    content_text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));

    column.add_child(short_text);
    column.add_child(long_text);
    column.add_child(content_text);

    compute_layout(
        &mut column,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(100),
        Fixed::from_int(120),
    );

    // inner_w = 80: short stays compact and centered, long clamps to 80, Content opts out.
    assert_eq!(column.children[0].rect, Rect::new(35, 0, 30, 14));
    assert_eq!(column.children[1].rect, Rect::new(10, 14, 80, 14));
    assert_eq!(column.children[2].rect, Rect::new(-20, 28, 140, 14));

    let mut stack = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Stack,
        justify: JustifyContent::Center,
        align: AlignItems::Center,
        padding: Padding::hv(10, 0),
        width: Dimension::px(100),
        height: Dimension::px(60),
        ..Default::default()
    });

    let mut stack_short = LayoutNode::new(LayoutStyle::default());
    stack_short.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    stack_short.set_intrinsic_size(Fixed::from_int(30), Fixed::from_int(14));

    let mut stack_long = LayoutNode::new(LayoutStyle::default());
    stack_long.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    stack_long.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));

    stack.add_child(stack_short);
    stack.add_child(stack_long);

    compute_layout(
        &mut stack,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(100),
        Fixed::from_int(60),
    );

    assert_eq!(stack.children[0].rect, Rect::new(35, 23, 30, 14));
    assert_eq!(stack.children[1].rect, Rect::new(10, 23, 80, 14));
}

#[test]
fn auto_text_shrinks_in_row_while_preserving_fixed_siblings_and_content_opt_out() {
    let mut row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        column_gap: Dimension::px(8),
        width: Dimension::px(120),
        height: Dimension::px(40),
        ..Default::default()
    });

    let icon = LayoutNode::new(LayoutStyle {
        width: Dimension::px(20),
        height: Dimension::px(20),
        ..Default::default()
    });
    let mut label = LayoutNode::new(LayoutStyle::default());
    label.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    label.set_intrinsic_size(Fixed::from_int(160), Fixed::from_int(14));
    let mut button = LayoutNode::new(LayoutStyle::default());
    button.set_intrinsic_size(Fixed::from_int(36), Fixed::from_int(28));

    row.add_child(icon);
    row.add_child(label);
    row.add_child(button);

    compute_layout(
        &mut row,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(40),
    );

    // 120 - 20 (icon) - 36 (button) - 16 (2 gaps) = 48px remaining for text.
    assert_eq!(row.children[0].rect, Rect::new(0, 0, 20, 20));
    assert_eq!(row.children[1].rect, Rect::new(28, 0, 48, 14));
    assert_eq!(row.children[2].rect, Rect::new(84, 0, 36, 28));

    // Explicit Dimension::Content opts out of automatic shrinking.
    row.children[1].style.width = Dimension::Content;
    compute_layout(
        &mut row,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(40),
    );
    assert_eq!(row.children[1].rect.w, Fixed::from_int(160));
}

#[test]
fn horizontal_scroll_container_does_not_clamp_or_shrink_auto_text() {
    let mut col = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(80),
        height: Dimension::px(40),
        ..Default::default()
    });
    col.flags.set(LayoutFlags::SCROLLS_X, true);
    let mut text = LayoutNode::new(LayoutStyle::default());
    text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));
    col.add_child(text);

    compute_layout(
        &mut col,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(80),
        Fixed::from_int(40),
    );
    assert_eq!(col.children[0].rect.w, Fixed::from_int(140));

    let mut row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(80),
        height: Dimension::px(40),
        ..Default::default()
    });
    row.flags.set(LayoutFlags::SCROLLS_X, true);
    let mut row_text = LayoutNode::new(LayoutStyle::default());
    row_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    row_text.set_intrinsic_size(Fixed::from_int(140), Fixed::from_int(14));
    row.add_child(row_text);

    compute_layout(
        &mut row,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(80),
        Fixed::from_int(40),
    );
    assert_eq!(row.children[0].rect.w, Fixed::from_int(140));
}

#[test]
fn nested_auto_containers_compress_text_down_to_incompressible_floor() {
    // Row(140, gap: 8) { Icon(24), Column { Fixed(60), Text(200) } }
    let mut row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        column_gap: Dimension::px(8),
        width: Dimension::px(140),
        height: Dimension::px(80),
        ..Default::default()
    });
    row.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(24),
        height: Dimension::px(24),
        ..Default::default()
    }));
    let mut nested_col = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        ..Default::default()
    });
    nested_col.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(60),
        height: Dimension::px(12),
        ..Default::default()
    }));
    let mut long_text = LayoutNode::new(LayoutStyle::default());
    long_text.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    long_text.set_intrinsic_size(Fixed::from_int(200), Fixed::from_int(14));
    nested_col.add_child(long_text);
    row.add_child(nested_col);

    compute_layout(
        &mut row,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(140),
        Fixed::from_int(80),
    );
    // Column compresses to 140 - 24 - 8 = 108px, and its Text clamps to 108px.
    assert_eq!(row.children[1].rect.w, Fixed::from_int(108));
    assert_eq!(row.children[1].children[1].rect.w, Fixed::from_int(108));

    // When Row narrows below 24 + 8 + 60 = 92px, Column stops at its 60px fixed-child floor.
    row.style.width = Dimension::px(70);
    compute_layout(
        &mut row,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(70),
        Fixed::from_int(80),
    );
    assert_eq!(row.children[1].rect.w, Fixed::from_int(60));
    assert_eq!(row.children[1].children[0].rect.w, Fixed::from_int(60));
    assert_eq!(row.children[1].children[1].rect.w, Fixed::from_int(60));

    // Centered Column(100) { View(padding: 8) { Text } }:
    // short text stays compact & centered; long text clamps card to 100 and text to 84.
    let mut centered = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Center,
        width: Dimension::px(100),
        height: Dimension::px(120),
        ..Default::default()
    });
    let mut short_card = LayoutNode::new(LayoutStyle {
        padding: Padding::all(Dimension::px(8)),
        ..Default::default()
    });
    let mut short_label = LayoutNode::new(LayoutStyle::default());
    short_label.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    short_label.set_intrinsic_size(Fixed::from_int(24), Fixed::from_int(14));
    short_card.add_child(short_label);

    let mut long_card = LayoutNode::new(LayoutStyle {
        padding: Padding::all(Dimension::px(8)),
        ..Default::default()
    });
    let mut long_label = LayoutNode::new(LayoutStyle::default());
    long_label.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
    long_label.set_intrinsic_size(Fixed::from_int(180), Fixed::from_int(14));
    long_card.add_child(long_label);

    centered.add_child(short_card);
    centered.add_child(long_card);

    compute_layout(
        &mut centered,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(100),
        Fixed::from_int(120),
    );
    assert_eq!(centered.children[0].rect, Rect::new(30, 0, 40, 30));
    assert_eq!(centered.children[1].rect, Rect::new(0, 30, 100, 30));
    assert_eq!(
        centered.children[1].children[0].rect,
        Rect::new(8, 38, 84, 14)
    );
}

#[test]
fn solve_fixed_box_leaf_matches_compute_layout_across_containers_and_rejects_moving_siblings() {
    let justifies = [
        JustifyContent::FlexStart,
        JustifyContent::FlexEnd,
        JustifyContent::Center,
        JustifyContent::SpaceBetween,
        JustifyContent::SpaceAround,
        JustifyContent::SpaceEvenly,
    ];
    let aligns = [
        AlignItems::FlexStart,
        AlignItems::FlexEnd,
        AlignItems::Center,
        AlignItems::Stretch,
    ];
    let directions = [
        FlexDirection::Row,
        FlexDirection::Column,
        FlexDirection::Stack,
    ];

    // 1. Sole flow child inside fixed-box Row / Column / Stack across all justify/align pairs.
    for direction in directions {
        for justify in justifies {
            for align in aligns {
                let parent_style = LayoutStyle {
                    direction,
                    justify,
                    align,
                    padding: Padding::hv_px(4, 3),
                    width: Dimension::px(120),
                    height: Dimension::px(40),
                    ..Default::default()
                };
                let initial_child = LayoutStyle {
                    width: Dimension::px(30),
                    height: Dimension::px(10),
                    ..Default::default()
                };
                let mut tree = LayoutNode::new(parent_style);
                tree.add_child(LayoutNode::new(initial_child));
                compute_layout(&mut tree, 5.into(), 7.into(), 200.into(), 100.into());

                for next_child in [
                    LayoutStyle {
                        width: Dimension::px(95),
                        height: Dimension::px(12),
                        ..Default::default()
                    },
                    LayoutStyle {
                        width: Dimension::px(0),
                        height: Dimension::Auto,
                        ..Default::default()
                    },
                    LayoutStyle {
                        width: Dimension::Percent(Fixed::from_f32(0.5)),
                        height: Dimension::px(24),
                        min_width: Dimension::px(20),
                        max_width: Dimension::px(50),
                        ..Default::default()
                    },
                ] {
                    let local = solve_fixed_box_leaf(&tree, 0, next_child)
                        .expect("sole child in fixed box must solve locally");
                    let mut full = LayoutNode::new(parent_style);
                    full.add_child(LayoutNode::new(next_child));
                    compute_layout(&mut full, 5.into(), 7.into(), 200.into(), 100.into());
                    assert_eq!(
                        local, full.children[0].rect,
                        "mismatch for dir={direction:?} justify={justify:?} align={align:?}"
                    );
                }
            }
        }
    }

    // 2. Multi-child Row: last child solves under FlexStart; earlier sibling is rejected.
    let row_style = LayoutStyle {
        direction: FlexDirection::Row,
        justify: JustifyContent::FlexStart,
        align: AlignItems::Center,
        column_gap: Dimension::px(6),
        width: Dimension::px(160),
        height: Dimension::px(24),
        ..Default::default()
    };
    let mut row = LayoutNode::new(row_style);
    row.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(30),
        height: Dimension::px(12),
        ..Default::default()
    }));
    row.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(40),
        height: Dimension::px(10),
        ..Default::default()
    }));
    compute_layout(&mut row, 0.into(), 0.into(), 160.into(), 24.into());
    assert!(
        solve_fixed_box_leaf(
            &row,
            0,
            LayoutStyle {
                width: Dimension::px(50),
                height: Dimension::px(12),
                ..Default::default()
            }
        )
        .is_none(),
        "non-last flow child must fall back because it shifts later siblings"
    );
    let next_last = LayoutStyle {
        width: Dimension::px(85),
        height: Dimension::px(16),
        ..Default::default()
    };
    let local_last = solve_fixed_box_leaf(&row, 1, next_last).expect("last child solves");
    let mut full_row = LayoutNode::new(row_style);
    full_row.add_child(LayoutNode::new(row.children[0].style));
    full_row.add_child(LayoutNode::new(next_last));
    compute_layout(&mut full_row, 0.into(), 0.into(), 160.into(), 24.into());
    assert_eq!(local_last, full_row.children[1].rect);

    // 3. Auto-sized parent or Wrap parent must be rejected.
    let mut auto_parent = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::Auto,
        height: Dimension::px(20),
        ..Default::default()
    });
    auto_parent.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(20),
        height: Dimension::px(10),
        ..Default::default()
    }));
    compute_layout(&mut auto_parent, 0.into(), 0.into(), 100.into(), 20.into());
    assert!(
        solve_fixed_box_leaf(
            &auto_parent,
            0,
            LayoutStyle {
                width: Dimension::px(40),
                height: Dimension::px(10),
                ..Default::default()
            }
        )
        .is_none()
    );
}

#[test]
fn solve_fixed_box_intrinsic_leaf_matches_compute_layout_and_enforces_guards() {
    let justifies = [
        JustifyContent::FlexStart,
        JustifyContent::FlexEnd,
        JustifyContent::Center,
        JustifyContent::SpaceBetween,
        JustifyContent::SpaceAround,
        JustifyContent::SpaceEvenly,
    ];
    let aligns = [
        AlignItems::FlexStart,
        AlignItems::FlexEnd,
        AlignItems::Center,
        AlignItems::Stretch,
    ];
    let directions = [
        FlexDirection::Row,
        FlexDirection::Column,
        FlexDirection::Stack,
    ];

    // 1. Sole intrinsic text-like leaf inside fixed-box Row / Column / Stack across all alignments.
    for direction in directions {
        for justify in justifies {
            for align in aligns {
                let parent_style = LayoutStyle {
                    direction,
                    justify,
                    align,
                    padding: Padding::hv_px(4, 3),
                    width: Dimension::px(120),
                    height: Dimension::px(30),
                    ..Default::default()
                };
                for (child_style, depends_w, clamp_auto) in [
                    (
                        LayoutStyle {
                            width: Dimension::Auto,
                            height: Dimension::Auto,
                            ..Default::default()
                        },
                        true,
                        true,
                    ),
                    (
                        LayoutStyle {
                            width: Dimension::px(80),
                            height: Dimension::Auto,
                            ..Default::default()
                        },
                        false,
                        false,
                    ),
                ] {
                    let mut tree = LayoutNode::new(parent_style);
                    let mut leaf = LayoutNode::new(child_style);
                    leaf.set_intrinsic_size(Fixed::from_int(32), Fixed::from_int(12));
                    if clamp_auto {
                        leaf.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
                    }
                    tree.add_child(leaf);
                    compute_layout(&mut tree, 5.into(), 7.into(), 200.into(), 100.into());

                    for (new_w, new_h) in [
                        (Fixed::from_int(18), Fixed::from_int(12)),
                        (Fixed::from_int(72), Fixed::from_int(12)),
                        (Fixed::from_int(40), Fixed::from_int(36)), // exceeds parent inner.h -> tests negative cross offset!
                    ] {
                        let local =
                            solve_fixed_box_intrinsic_leaf(&tree, 0, new_w, new_h, depends_w)
                                .expect("in-bounds intrinsic leaf must solve locally");
                        let mut full = LayoutNode::new(parent_style);
                        let mut full_leaf = LayoutNode::new(child_style);
                        let expected_w = if depends_w {
                            new_w
                        } else {
                            tree.children[0].intrinsic_width().unwrap()
                        };
                        full_leaf.set_intrinsic_size(expected_w, new_h);
                        if clamp_auto {
                            full_leaf.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
                        }
                        full.add_child(full_leaf);
                        compute_layout(&mut full, 5.into(), 7.into(), 200.into(), 100.into());
                        assert_eq!(
                            local, full.children[0].rect,
                            "dir={direction:?} justify={justify:?} align={align:?} depends_w={depends_w} size=({new_w:?},{new_h:?})"
                        );
                    }
                }
            }
        }
    }

    // 2. Guards: overflow width (`depends_w`), `max_width` clamp below intrinsic, multi-flow sibling, non-leaf child.
    let mut box_node = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        justify: JustifyContent::Center,
        align: AlignItems::Center,
        width: Dimension::px(50),
        height: Dimension::px(20),
        ..Default::default()
    });
    let mut leaf = LayoutNode::new(LayoutStyle {
        width: Dimension::Auto,
        height: Dimension::Auto,
        max_width: Dimension::px(30),
        ..Default::default()
    });
    leaf.set_intrinsic_size(Fixed::from_int(20), Fixed::from_int(10));
    box_node.add_child(leaf);
    compute_layout(&mut box_node, 0.into(), 0.into(), 50.into(), 20.into());
    // Exceeds inner.w (50) -> None
    assert!(
        solve_fixed_box_intrinsic_leaf(
            &box_node,
            0,
            Fixed::from_int(52),
            Fixed::from_int(10),
            true
        )
        .is_none()
    );
    // Exceeds max_width (30) -> final_w < intrinsic_w -> None
    assert!(
        solve_fixed_box_intrinsic_leaf(
            &box_node,
            0,
            Fixed::from_int(36),
            Fixed::from_int(10),
            true
        )
        .is_none()
    );
    // Multi-flow-child parent -> None
    box_node.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(10),
        height: Dimension::px(10),
        ..Default::default()
    }));
    assert!(
        solve_fixed_box_intrinsic_leaf(
            &box_node,
            0,
            Fixed::from_int(24),
            Fixed::from_int(10),
            true
        )
        .is_none()
    );
}

#[test]
fn wrapped_row_measures_multiline_height_for_px_percent_auto_and_resize() {
    // 1. Static Px width: 320px fits 3 items (100+10+100+10+100 = 320), 5 items -> 2 rows = 90px.
    let mut root = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(400),
        height: Dimension::px(400),
        ..Default::default()
    });
    let mut px_wrap = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        wrap: FlexWrap::Wrap,
        width: Dimension::px(320),
        height: Dimension::Auto,
        column_gap: Dimension::px(10),
        row_gap: Dimension::px(10),
        ..Default::default()
    });
    for _ in 0..5 {
        px_wrap.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(40),
            ..Default::default()
        }));
    }
    let footer = LayoutNode::new(LayoutStyle {
        width: Dimension::px(200),
        height: Dimension::px(24),
        ..Default::default()
    });
    root.add_child(px_wrap);
    root.add_child(footer);

    let allocs = crate::test_support::tracked_allocations(|| {
        compute_layout(&mut root, 0.into(), 0.into(), 400.into(), 400.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(root.children[0].rect, Rect::new(0, 0, 320, 90));
    assert_eq!(root.children[1].rect, Rect::new(0, 90, 200, 24));

    // 2. Percent (Dimension::FULL) width inside nested Auto Column + resize across viewports.
    let mut page = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::FULL,
        height: Dimension::FULL,
        ..Default::default()
    });
    let mut panel = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::FULL,
        height: Dimension::Auto,
        padding: Padding::all(10),
        row_gap: Dimension::px(8),
        ..Default::default()
    });
    let mut grid = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        wrap: FlexWrap::Wrap,
        width: Dimension::FULL,
        height: Dimension::Auto,
        column_gap: Dimension::px(10),
        row_gap: Dimension::px(10),
        ..Default::default()
    });
    for _ in 0..5 {
        grid.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(40),
            ..Default::default()
        }));
    }
    panel.add_child(grid);
    panel.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(80),
        height: Dimension::px(20),
        ..Default::default()
    }));
    page.add_child(panel);
    page.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(100),
        height: Dimension::px(30),
        ..Default::default()
    }));

    // At 340px wide: panel inner width = 320 -> 2 rows (90px); panel = 10 + 90 + 8 + 20 + 10 = 138px.
    compute_layout(&mut page, 0.into(), 0.into(), 340.into(), 500.into());
    assert_eq!(page.children[0].children[0].rect.h, Fixed::from_int(90));
    assert_eq!(page.children[0].rect.h, Fixed::from_int(138));
    assert_eq!(page.children[1].rect.y, Fixed::from_int(138));

    // Narrow to 230px: panel inner width = 210 -> 2 per row = 3 rows (40*3 + 10*2 = 140px).
    compute_layout(&mut page, 0.into(), 0.into(), 230.into(), 500.into());
    assert_eq!(page.children[0].children[0].rect.h, Fixed::from_int(140));
    assert_eq!(page.children[0].rect.h, Fixed::from_int(188));
    assert_eq!(page.children[1].rect.y, Fixed::from_int(188));

    // Widen to 600px: panel inner width = 580 -> all 5 fit on 1 row (40px), no stale hint leak!
    compute_layout(&mut page, 0.into(), 0.into(), 600.into(), 500.into());
    assert_eq!(page.children[0].children[0].rect.h, Fixed::from_int(40));
    assert_eq!(page.children[0].rect.h, Fixed::from_int(88));
    assert_eq!(page.children[1].rect.y, Fixed::from_int(88));
}

#[test]
fn wrapped_auto_row_in_centered_column_and_wrapped_column_measure_cross_size() {
    // Auto-width wrapped Row inside Column(align: Center) compresses to 210px and wraps to 3 rows.
    let mut col = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Center,
        width: Dimension::px(210),
        height: Dimension::px(300),
        ..Default::default()
    });
    let mut chips = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        wrap: FlexWrap::Wrap,
        column_gap: Dimension::px(10),
        row_gap: Dimension::px(6),
        ..Default::default()
    });
    for _ in 0..5 {
        chips.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        }));
    }
    col.add_child(chips);
    col.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(50),
        height: Dimension::px(15),
        ..Default::default()
    }));
    compute_layout(&mut col, 0.into(), 0.into(), 210.into(), 300.into());
    assert_eq!(col.children[0].rect, Rect::new(0, 0, 210, 72));
    assert_eq!(col.children[1].rect.y, Fixed::from_int(72));

    // Symmetric Column + Wrap inside Row: height 100px fits 2 items (40+10+40 = 90), 5 items -> 3 cols.
    let mut outer_row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(400),
        height: Dimension::px(100),
        ..Default::default()
    });
    let mut wrap_col = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        wrap: FlexWrap::Wrap,
        height: Dimension::FULL,
        width: Dimension::Auto,
        row_gap: Dimension::px(10),
        column_gap: Dimension::px(8),
        ..Default::default()
    });
    for _ in 0..5 {
        wrap_col.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(30),
            height: Dimension::px(40),
            ..Default::default()
        }));
    }
    outer_row.add_child(wrap_col);
    outer_row.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(20),
        height: Dimension::px(20),
        ..Default::default()
    }));
    compute_layout(&mut outer_row, 0.into(), 0.into(), 400.into(), 100.into());
    // 3 columns of 30px + 2 gaps of 8px = 106px.
    assert_eq!(outer_row.children[0].rect, Rect::new(0, 0, 106, 100));
    assert_eq!(outer_row.children[1].rect.x, Fixed::from_int(106));
}

#[test]
fn wrapped_root_with_content_cross_size_computes_multiline_intrinsic_extent() {
    // Row + Wrap root with width: FULL, height: Content in a 210x400 viewport.
    // 5 items of 100x20 with column_gap=10, row_gap=6 -> 2 per row = 3 rows -> height = 72.
    let mut wrap_row_root = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        wrap: FlexWrap::Wrap,
        width: Dimension::FULL,
        height: Dimension::Content,
        column_gap: Dimension::px(10),
        row_gap: Dimension::px(6),
        ..Default::default()
    });
    for _ in 0..5 {
        wrap_row_root.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        }));
    }
    compute_layout(
        &mut wrap_row_root,
        0.into(),
        0.into(),
        210.into(),
        400.into(),
    );
    assert_eq!(wrap_row_root.rect, Rect::new(0, 0, 210, 72));
    assert_eq!(wrap_row_root.children[4].rect, Rect::new(0, 52, 100, 20));

    // Same root with width: Auto (fills viewport width 210) and padding=10 -> inner width 190 ->
    // 1 item per row (100+10+100=210 > 190) -> 5 rows = 5*20 + 4*6 = 124 + 20 pad = 144.
    wrap_row_root.style.width = Dimension::Auto;
    wrap_row_root.style.padding = Padding::all(10);
    compute_layout(
        &mut wrap_row_root,
        0.into(),
        0.into(),
        210.into(),
        400.into(),
    );
    assert_eq!(wrap_row_root.rect, Rect::new(0, 0, 210, 144));

    // Column + Wrap root with width: Content, height: FULL in a 400x100 viewport.
    // 5 items of 30x40 with row_gap=10, column_gap=8 -> 2 per col = 3 cols -> width = 106.
    let mut wrap_col_root = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        wrap: FlexWrap::Wrap,
        width: Dimension::Content,
        height: Dimension::FULL,
        row_gap: Dimension::px(10),
        column_gap: Dimension::px(8),
        ..Default::default()
    });
    for _ in 0..5 {
        wrap_col_root.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(30),
            height: Dimension::px(40),
            ..Default::default()
        }));
    }
    compute_layout(
        &mut wrap_col_root,
        0.into(),
        0.into(),
        400.into(),
        100.into(),
    );
    assert_eq!(wrap_col_root.rect, Rect::new(0, 0, 106, 100));
    assert_eq!(wrap_col_root.children[4].rect, Rect::new(76, 0, 30, 40));
}

#[test]
fn flex_grow_water_filling_handles_opposing_min_max_without_overflow_or_waste() {
    // Case 1 (overflow regression): C0 [90, 100] and C1 [0, 40] in 100px with equal grow.
    // Freezing min and max violations simultaneously previously yielded 90 + 40 = 130 > 100.
    // CSS Flexbox §9.7 freezes the positive-violation (min) item first -> 90 and 10.
    let mut overflow_row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    });
    overflow_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(90),
        max_width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    }));
    overflow_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(0),
        max_width: Dimension::px(40),
        height: Dimension::px(20),
        ..Default::default()
    }));
    let allocs = crate::test_support::tracked_allocations(|| {
        compute_layout(&mut overflow_row, 0.into(), 0.into(), 100.into(), 20.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(overflow_row.children[0].rect, Rect::new(0, 0, 90, 20));
    assert_eq!(overflow_row.children[1].rect, Rect::new(90, 0, 10, 20));

    // Case 2 (wasted-space regression): C0 [60, 80] and C1 [0, 10] in 100px with equal grow.
    // Freezing min and max simultaneously previously stopped at 60 + 10 = 70 instead of 80 + 10 = 90.
    let mut waste_row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    });
    waste_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(60),
        max_width: Dimension::px(80),
        height: Dimension::px(20),
        ..Default::default()
    }));
    waste_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(0),
        max_width: Dimension::px(10),
        height: Dimension::px(20),
        ..Default::default()
    }));
    compute_layout(&mut waste_row, 0.into(), 0.into(), 100.into(), 20.into());
    assert_eq!(waste_row.children[0].rect, Rect::new(0, 0, 80, 20));
    assert_eq!(waste_row.children[1].rect, Rect::new(80, 0, 10, 20));

    // Case 3 (3-child mixed): C0 [60, 60], C1 [0, 10], C2 [0, 100] in 100px -> 60, 10, 30.
    let mut mixed_row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    });
    mixed_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(60),
        max_width: Dimension::px(60),
        height: Dimension::px(20),
        ..Default::default()
    }));
    mixed_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(0),
        max_width: Dimension::px(10),
        height: Dimension::px(20),
        ..Default::default()
    }));
    mixed_row.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(0),
        max_width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    }));
    compute_layout(&mut mixed_row, 0.into(), 0.into(), 100.into(), 20.into());
    assert_eq!(mixed_row.children[0].rect, Rect::new(0, 0, 60, 20));
    assert_eq!(mixed_row.children[1].rect, Rect::new(60, 0, 10, 20));
    assert_eq!(mixed_row.children[2].rect, Rect::new(70, 0, 30, 20));
}

#[test]
fn flex_grow_ignores_absolute_children_and_scales_past_64_items() {
    // 1. Absolute child with grow > 0 and bounds must not perturb flow siblings in Row or Column.
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        let mut container = LayoutNode::new(LayoutStyle {
            direction,
            width: Dimension::px(100),
            height: Dimension::px(100),
            ..Default::default()
        });
        let make_flow = |min_px: i32, max_px: i32| {
            let mut s = LayoutStyle {
                grow: Fixed::ONE,
                ..Default::default()
            };
            if direction == FlexDirection::Row {
                s.min_width = Dimension::px(min_px);
                s.max_width = Dimension::px(max_px);
                s.height = Dimension::px(20);
            } else {
                s.min_height = Dimension::px(min_px);
                s.max_height = Dimension::px(max_px);
                s.width = Dimension::px(20);
            }
            LayoutNode::new(s)
        };
        let abs = LayoutNode::new(LayoutStyle {
            position: Position::Absolute,
            grow: Fixed::from_int(3),
            min_width: Dimension::px(80),
            max_width: Dimension::px(90),
            min_height: Dimension::px(80),
            max_height: Dimension::px(90),
            left: Dimension::px(5),
            top: Dimension::px(5),
            ..Default::default()
        });
        container.add_child(make_flow(60, 80));
        container.add_child(abs);
        container.add_child(make_flow(0, 25));

        compute_layout(&mut container, 0.into(), 0.into(), 100.into(), 100.into());
        if direction == FlexDirection::Row {
            assert_eq!(container.children[0].rect, Rect::new(0, 0, 75, 20));
            assert_eq!(container.children[2].rect, Rect::new(75, 0, 25, 20));
        } else {
            assert_eq!(container.children[0].rect, Rect::new(0, 0, 20, 75));
            assert_eq!(container.children[2].rect, Rect::new(0, 75, 20, 25));
        }
    }

    // 2. Fallback path (> 64 children): 66 children in 2000px:
    //    - 1 child with min=120, max=120
    //    - 1 child with min=0, max=16
    //    - 64 children with min=0, max=100 -> share remaining 2000 - 120 - 16 = 1864px => 29.125px each.
    let mut large = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(2000),
        height: Dimension::px(10),
        ..Default::default()
    });
    large.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(120),
        max_width: Dimension::px(120),
        height: Dimension::px(10),
        ..Default::default()
    }));
    large.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        min_width: Dimension::px(0),
        max_width: Dimension::px(16),
        height: Dimension::px(10),
        ..Default::default()
    }));
    for _ in 0..64 {
        large.add_child(LayoutNode::new(LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(0),
            max_width: Dimension::px(100),
            height: Dimension::px(10),
            ..Default::default()
        }));
    }
    let allocs = crate::test_support::tracked_allocations(|| {
        compute_layout(&mut large, 0.into(), 0.into(), 2000.into(), 10.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(large.children[0].rect.w, Fixed::from_int(120));
    assert_eq!(large.children[1].rect.w, Fixed::from_int(16));
    let expected = Fixed::from_f32(29.125);
    for child in &large.children[2..] {
        assert_eq!(child.rect.w, expected);
    }
}

#[test]
fn flex_shrink_exact_rational_partition_avoids_fraction_truncation_overflow() {
    // Regression caught by Kani:
    // C0: width=20, min=0, shrink=2 (weight=40, reducible=20)
    // C1: width=32, min=31, shrink=2 (weight=64, reducible=1)
    // Main container width=50 -> overflow=2.
    // Truncated Q24.8 fraction `2 / 104 = 4/256` failed to freeze C1 (64 * 4/256 = 1.0 == red1),
    // dropping 0.234375px of overflow on the floor. Exact rational partitioning freezes C1 at 31
    // and shrinks C0 to 19 -> exact 50px total with zero overflow.
    let mut row = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(50),
        height: Dimension::px(20),
        ..Default::default()
    });
    row.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(20),
        min_width: Dimension::px(0),
        height: Dimension::px(20),
        shrink: Fixed::from_int(2),
        ..Default::default()
    }));
    row.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(32),
        min_width: Dimension::px(31),
        height: Dimension::px(20),
        shrink: Fixed::from_int(2),
        ..Default::default()
    }));
    let allocs = crate::test_support::tracked_allocations(|| {
        compute_layout(&mut row, 0.into(), 0.into(), 50.into(), 20.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(row.children[0].rect, Rect::new(0, 0, 19, 20));
    assert_eq!(row.children[1].rect, Rect::new(19, 0, 31, 20));

    // Also test saturation case (`max_reducible == overflow`) where truncated Q24.8 fraction
    // previously left C0 at 30.015625 instead of min=30:
    // C0: width=31, min=30, shrink=2; C1: width=32, min=31, shrink=2; container=61 (overflow=2).
    let mut sat = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(61),
        height: Dimension::px(20),
        ..Default::default()
    });
    sat.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(31),
        min_width: Dimension::px(30),
        height: Dimension::px(20),
        shrink: Fixed::from_int(2),
        ..Default::default()
    }));
    sat.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(32),
        min_width: Dimension::px(31),
        height: Dimension::px(20),
        shrink: Fixed::from_int(2),
        ..Default::default()
    }));
    compute_layout(&mut sat, 0.into(), 0.into(), 61.into(), 20.into());
    assert_eq!(sat.children[0].rect, Rect::new(0, 0, 30, 20));
    assert_eq!(sat.children[1].rect, Rect::new(30, 0, 31, 20));
}
