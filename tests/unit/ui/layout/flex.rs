use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutStyle, LayoutTree, Padding, Position,
};

#[test]
fn align_stretch_overrides_intrinsic_cross_size_only_for_auto() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Stretch,
        width: Dimension::px(200),
        height: Dimension::px(120),
        ..Default::default()
    });
    let col = tree.root();

    let auto_text = tree.add_child(col, LayoutStyle::default());
    tree.set_intrinsic_size(auto_text, Fixed::from_int(48), Fixed::from_int(16));

    let capped_text = tree.add_child(
        col,
        LayoutStyle {
            max_width: Dimension::px(120),
            ..Default::default()
        },
    );
    tree.set_intrinsic_size(capped_text, Fixed::from_int(48), Fixed::from_int(16));

    let explicit_text = tree.add_child(
        col,
        LayoutStyle {
            width: Dimension::px(72),
            ..Default::default()
        },
    );
    tree.set_intrinsic_size(explicit_text, Fixed::from_int(48), Fixed::from_int(16));

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(120),
    );

    assert_eq!(tree.rect(auto_text), Rect::new(0, 0, 200, 16));
    assert_eq!(tree.rect(capped_text), Rect::new(0, 16, 120, 16));
    assert_eq!(tree.rect(explicit_text), Rect::new(0, 32, 72, 16));
}

#[test]
fn stack_overlays_children_with_alignment_and_stretch() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Stack,
        justify: JustifyContent::Center,
        align: AlignItems::Center,
        padding: Padding::hv(10, 5),
        width: Dimension::px(120),
        height: Dimension::px(70),
        ..Default::default()
    });
    let stack = tree.root();

    // Auto without intrinsic fills content_rect (100x60 at (10, 5))
    let fill_layer = tree.add_child(stack, LayoutStyle::default());
    // Intrinsic text stays natural size and centers inside content_rect
    let label = tree.add_child(stack, LayoutStyle::default());
    tree.set_intrinsic_size(label, Fixed::from_int(40), Fixed::from_int(20));
    // Absolute child positions relative to border box (0, 0, 120, 70)
    let badge = tree.add_child(
        stack,
        LayoutStyle {
            position: Position::Absolute,
            left: Dimension::px(4),
            top: Dimension::px(6),
            width: Dimension::px(12),
            height: Dimension::px(12),
            ..Default::default()
        },
    );

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(70),
    );

    assert_eq!(tree.rect(fill_layer), Rect::new(10, 5, 100, 60));
    assert_eq!(tree.rect(label), Rect::new(40, 25, 40, 20));
    assert_eq!(tree.rect(badge), Rect::new(4, 6, 12, 12));

    // With AlignItems::Stretch, intrinsic Auto child stretches to fill content_rect
    tree.style_mut(stack).align = AlignItems::Stretch;
    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(70),
    );
    assert_eq!(tree.rect(label), Rect::new(10, 5, 100, 60));
}

#[test]
fn containers_hug_content_and_propagate_flexibility_per_axis() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(200),
        height: Dimension::px(160),
        row_gap: Dimension::px(4),
        ..Default::default()
    });
    let root = tree.root();

    let header = tree.add_child(
        root,
        LayoutStyle {
            direction: FlexDirection::Row,
            ..Default::default()
        },
    );
    tree.add_child(
        header,
        LayoutStyle {
            width: Dimension::px(40),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    tree.add_child(
        header,
        LayoutStyle {
            grow: Fixed::ONE,
            ..Default::default()
        },
    );
    let header_right = tree.add_child(
        header,
        LayoutStyle {
            width: Dimension::px(30),
            height: Dimension::px(24),
            ..Default::default()
        },
    );

    let outer_wrapper = tree.add_child(
        root,
        LayoutStyle {
            direction: FlexDirection::Column,
            ..Default::default()
        },
    );
    let inner_wrapper = tree.add_child(
        outer_wrapper,
        LayoutStyle {
            direction: FlexDirection::Column,
            ..Default::default()
        },
    );
    let inner_grow = tree.add_child(
        inner_wrapper,
        LayoutStyle {
            grow: Fixed::ONE,
            ..Default::default()
        },
    );

    let footer = tree.add_child(
        root,
        LayoutStyle {
            direction: FlexDirection::Row,
            ..Default::default()
        },
    );
    tree.add_child(
        footer,
        LayoutStyle {
            width: Dimension::px(50),
            height: Dimension::px(18),
            ..Default::default()
        },
    );

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(160),
    );

    assert_eq!(tree.rect(header), Rect::new(0, 0, 200, 24));
    assert_eq!(tree.rect(header_right), Rect::new(170, 0, 30, 24));
    assert_eq!(tree.rect(outer_wrapper), Rect::new(0, 28, 200, 110));
    assert_eq!(tree.rect(inner_grow), Rect::new(0, 28, 200, 110));
    assert_eq!(tree.rect(footer), Rect::new(0, 142, 200, 18));
}

#[test]
fn auto_text_clamps_to_column_and_stack_without_stretching_short_text() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Center,
        padding: Padding::hv(10, 0),
        width: Dimension::px(100),
        height: Dimension::px(120),
        ..Default::default()
    });
    let column = tree.root();

    let short_text = tree.add_child(column, LayoutStyle::default());
    tree.set_clamp_auto_width(short_text, true);
    tree.set_intrinsic_size(short_text, Fixed::from_int(30), Fixed::from_int(14));

    let long_text = tree.add_child(column, LayoutStyle::default());
    tree.set_clamp_auto_width(long_text, true);
    tree.set_intrinsic_size(long_text, Fixed::from_int(140), Fixed::from_int(14));

    let content_text = tree.add_child(
        column,
        LayoutStyle {
            width: Dimension::Content,
            ..Default::default()
        },
    );
    tree.set_clamp_auto_width(content_text, true);
    tree.set_intrinsic_size(content_text, Fixed::from_int(140), Fixed::from_int(14));

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(100),
        Fixed::from_int(120),
    );

    assert_eq!(tree.rect(short_text), Rect::new(35, 0, 30, 14));
    assert_eq!(tree.rect(long_text), Rect::new(10, 14, 80, 14));
    assert_eq!(tree.rect(content_text), Rect::new(-20, 28, 140, 14));

    let mut stack_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Stack,
        justify: JustifyContent::Center,
        align: AlignItems::Center,
        padding: Padding::hv(10, 0),
        width: Dimension::px(100),
        height: Dimension::px(60),
        ..Default::default()
    });
    let stack = stack_tree.root();

    let stack_short = stack_tree.add_child(stack, LayoutStyle::default());
    stack_tree.set_clamp_auto_width(stack_short, true);
    stack_tree.set_intrinsic_size(stack_short, Fixed::from_int(30), Fixed::from_int(14));

    let stack_long = stack_tree.add_child(stack, LayoutStyle::default());
    stack_tree.set_clamp_auto_width(stack_long, true);
    stack_tree.set_intrinsic_size(stack_long, Fixed::from_int(140), Fixed::from_int(14));

    stack_tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(100),
        Fixed::from_int(60),
    );

    assert_eq!(stack_tree.rect(stack_short), Rect::new(35, 23, 30, 14));
    assert_eq!(stack_tree.rect(stack_long), Rect::new(10, 23, 80, 14));
}

#[test]
fn auto_text_shrinks_in_row_while_preserving_fixed_siblings_and_content_opt_out() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        column_gap: Dimension::px(8),
        width: Dimension::px(120),
        height: Dimension::px(40),
        ..Default::default()
    });
    let row = tree.root();

    let icon = tree.add_child(
        row,
        LayoutStyle {
            width: Dimension::px(20),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let label = tree.add_child(row, LayoutStyle::default());
    tree.set_clamp_auto_width(label, true);
    tree.set_intrinsic_size(label, Fixed::from_int(160), Fixed::from_int(14));
    let button = tree.add_child(row, LayoutStyle::default());
    tree.set_intrinsic_size(button, Fixed::from_int(36), Fixed::from_int(28));

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(40),
    );

    // 120 - 20 (icon) - 36 (button) - 16 (2 gaps) = 48px remaining for text.
    assert_eq!(tree.rect(icon), Rect::new(0, 0, 20, 20));
    assert_eq!(tree.rect(label), Rect::new(28, 0, 48, 14));
    assert_eq!(tree.rect(button), Rect::new(84, 0, 36, 28));

    // Explicit Dimension::Content opts out of automatic shrinking.
    tree.style_mut(label).width = Dimension::Content;
    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(120),
        Fixed::from_int(40),
    );
    assert_eq!(tree.rect(label).w, Fixed::from_int(160));
}

#[test]
fn horizontal_scroll_container_does_not_clamp_or_shrink_auto_text() {
    let mut col_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(80),
        height: Dimension::px(40),
        ..Default::default()
    });
    let col = col_tree.root();
    col_tree.set_scrolls_x(col, true);
    let text = col_tree.add_child(col, LayoutStyle::default());
    col_tree.set_clamp_auto_width(text, true);
    col_tree.set_intrinsic_size(text, Fixed::from_int(140), Fixed::from_int(14));

    col_tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(80),
        Fixed::from_int(40),
    );
    assert_eq!(col_tree.rect(text).w, Fixed::from_int(140));

    let mut row_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(80),
        height: Dimension::px(40),
        ..Default::default()
    });
    let row = row_tree.root();
    row_tree.set_scrolls_x(row, true);
    let row_text = row_tree.add_child(row, LayoutStyle::default());
    row_tree.set_clamp_auto_width(row_text, true);
    row_tree.set_intrinsic_size(row_text, Fixed::from_int(140), Fixed::from_int(14));

    row_tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(80),
        Fixed::from_int(40),
    );
    assert_eq!(row_tree.rect(row_text).w, Fixed::from_int(140));
}

#[test]
fn nested_auto_containers_compress_text_down_to_incompressible_floor() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        column_gap: Dimension::px(8),
        width: Dimension::px(140),
        height: Dimension::px(80),
        ..Default::default()
    });
    let row = tree.root();
    tree.add_child(
        row,
        LayoutStyle {
            width: Dimension::px(24),
            height: Dimension::px(24),
            ..Default::default()
        },
    );
    let nested_col = tree.add_child(
        row,
        LayoutStyle {
            direction: FlexDirection::Column,
            ..Default::default()
        },
    );
    let fixed_60 = tree.add_child(
        nested_col,
        LayoutStyle {
            width: Dimension::px(60),
            height: Dimension::px(12),
            ..Default::default()
        },
    );
    let long_text = tree.add_child(nested_col, LayoutStyle::default());
    tree.set_clamp_auto_width(long_text, true);
    tree.set_intrinsic_size(long_text, Fixed::from_int(200), Fixed::from_int(14));

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(140),
        Fixed::from_int(80),
    );
    assert_eq!(tree.rect(nested_col).w, Fixed::from_int(108));
    assert_eq!(tree.rect(long_text).w, Fixed::from_int(108));

    tree.style_mut(row).width = Dimension::px(70);
    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(70),
        Fixed::from_int(80),
    );
    assert_eq!(tree.rect(nested_col).w, Fixed::from_int(60));
    assert_eq!(tree.rect(fixed_60).w, Fixed::from_int(60));
    assert_eq!(tree.rect(long_text).w, Fixed::from_int(60));

    let mut centered_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Center,
        width: Dimension::px(100),
        height: Dimension::px(120),
        ..Default::default()
    });
    let centered = centered_tree.root();
    let short_card = centered_tree.add_child(
        centered,
        LayoutStyle {
            padding: Padding::all(Dimension::px(8)),
            ..Default::default()
        },
    );
    let short_label = centered_tree.add_child(short_card, LayoutStyle::default());
    centered_tree.set_clamp_auto_width(short_label, true);
    centered_tree.set_intrinsic_size(short_label, Fixed::from_int(24), Fixed::from_int(14));

    let long_card = centered_tree.add_child(
        centered,
        LayoutStyle {
            padding: Padding::all(Dimension::px(8)),
            ..Default::default()
        },
    );
    let long_label = centered_tree.add_child(long_card, LayoutStyle::default());
    centered_tree.set_clamp_auto_width(long_label, true);
    centered_tree.set_intrinsic_size(long_label, Fixed::from_int(180), Fixed::from_int(14));

    centered_tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(100),
        Fixed::from_int(120),
    );
    assert_eq!(centered_tree.rect(short_card), Rect::new(30, 0, 40, 30));
    assert_eq!(centered_tree.rect(long_card), Rect::new(0, 30, 100, 30));
    assert_eq!(centered_tree.rect(long_label), Rect::new(8, 38, 84, 14));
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
                let mut tree = LayoutTree::new(parent_style);
                let root = tree.root();
                tree.add_child(root, initial_child);
                tree.compute(5.into(), 7.into(), 200.into(), 100.into());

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
                    let local = tree
                        .solve_fixed_box_leaf(root, 0, next_child)
                        .expect("sole child in fixed box must solve locally");
                    let mut full = LayoutTree::new(parent_style);
                    let fr = full.root();
                    let fc = full.add_child(fr, next_child);
                    full.compute(5.into(), 7.into(), 200.into(), 100.into());
                    assert_eq!(
                        local,
                        full.rect(fc),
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
    let c0_style = LayoutStyle {
        width: Dimension::px(30),
        height: Dimension::px(12),
        ..Default::default()
    };
    let mut row_tree = LayoutTree::new(row_style);
    let row = row_tree.root();
    row_tree.add_child(row, c0_style);
    row_tree.add_child(
        row,
        LayoutStyle {
            width: Dimension::px(40),
            height: Dimension::px(10),
            ..Default::default()
        },
    );
    row_tree.compute(0.into(), 0.into(), 160.into(), 24.into());
    assert!(
        row_tree
            .solve_fixed_box_leaf(
                row,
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
    let local_last = row_tree
        .solve_fixed_box_leaf(row, 1, next_last)
        .expect("last child solves");
    let mut full_row = LayoutTree::new(row_style);
    let fr = full_row.root();
    full_row.add_child(fr, c0_style);
    let fl = full_row.add_child(fr, next_last);
    full_row.compute(0.into(), 0.into(), 160.into(), 24.into());
    assert_eq!(local_last, full_row.rect(fl));

    // 3. Auto-sized parent or Wrap parent must be rejected.
    let mut auto_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::Auto,
        height: Dimension::px(20),
        ..Default::default()
    });
    let ap = auto_tree.root();
    auto_tree.add_child(
        ap,
        LayoutStyle {
            width: Dimension::px(20),
            height: Dimension::px(10),
            ..Default::default()
        },
    );
    auto_tree.compute(0.into(), 0.into(), 100.into(), 20.into());
    assert!(
        auto_tree
            .solve_fixed_box_leaf(
                ap,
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
                    let mut tree = LayoutTree::new(parent_style);
                    let root = tree.root();
                    let leaf = tree.add_child(root, child_style);
                    tree.set_intrinsic_size(leaf, Fixed::from_int(32), Fixed::from_int(12));
                    if clamp_auto {
                        tree.set_clamp_auto_width(leaf, true);
                    }
                    tree.compute(5.into(), 7.into(), 200.into(), 100.into());

                    for (new_w, new_h) in [
                        (Fixed::from_int(18), Fixed::from_int(12)),
                        (Fixed::from_int(72), Fixed::from_int(12)),
                        (Fixed::from_int(40), Fixed::from_int(36)),
                    ] {
                        let local = tree
                            .solve_fixed_box_intrinsic_leaf(root, 0, new_w, new_h, depends_w)
                            .expect("in-bounds intrinsic leaf must solve locally");
                        let mut full = LayoutTree::new(parent_style);
                        let fr = full.root();
                        let full_leaf = full.add_child(fr, child_style);
                        let expected_w = if depends_w {
                            new_w
                        } else {
                            Fixed::from_int(32)
                        };
                        full.set_intrinsic_size(full_leaf, expected_w, new_h);
                        if clamp_auto {
                            full.set_clamp_auto_width(full_leaf, true);
                        }
                        full.compute(5.into(), 7.into(), 200.into(), 100.into());
                        assert_eq!(
                            local,
                            full.rect(full_leaf),
                            "dir={direction:?} justify={justify:?} align={align:?} depends_w={depends_w} size=({new_w:?},{new_h:?})"
                        );
                    }
                }
            }
        }
    }

    let mut box_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        justify: JustifyContent::Center,
        align: AlignItems::Center,
        width: Dimension::px(50),
        height: Dimension::px(20),
        ..Default::default()
    });
    let box_root = box_tree.root();
    let leaf = box_tree.add_child(
        box_root,
        LayoutStyle {
            width: Dimension::Auto,
            height: Dimension::Auto,
            max_width: Dimension::px(30),
            ..Default::default()
        },
    );
    box_tree.set_intrinsic_size(leaf, Fixed::from_int(20), Fixed::from_int(10));
    box_tree.compute(0.into(), 0.into(), 50.into(), 20.into());
    assert!(
        box_tree
            .solve_fixed_box_intrinsic_leaf(
                box_root,
                0,
                Fixed::from_int(52),
                Fixed::from_int(10),
                true
            )
            .is_none()
    );
    assert!(
        box_tree
            .solve_fixed_box_intrinsic_leaf(
                box_root,
                0,
                Fixed::from_int(36),
                Fixed::from_int(10),
                true
            )
            .is_none()
    );
    box_tree.add_child(
        box_root,
        LayoutStyle {
            width: Dimension::px(10),
            height: Dimension::px(10),
            ..Default::default()
        },
    );
    assert!(
        box_tree
            .solve_fixed_box_intrinsic_leaf(
                box_root,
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
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(400),
        height: Dimension::px(400),
        ..Default::default()
    });
    let root = tree.root();
    let px_wrap = tree.add_child(
        root,
        LayoutStyle {
            direction: FlexDirection::Row,
            wrap: FlexWrap::Wrap,
            width: Dimension::px(320),
            height: Dimension::Auto,
            column_gap: Dimension::px(10),
            row_gap: Dimension::px(10),
            ..Default::default()
        },
    );
    for _ in 0..5 {
        tree.add_child(
            px_wrap,
            LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(40),
                ..Default::default()
            },
        );
    }
    let footer = tree.add_child(
        root,
        LayoutStyle {
            width: Dimension::px(200),
            height: Dimension::px(24),
            ..Default::default()
        },
    );
    tree.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        tree.compute(0.into(), 0.into(), 400.into(), 400.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(tree.rect(px_wrap), Rect::new(0, 0, 320, 90));
    assert_eq!(tree.rect(footer), Rect::new(0, 90, 200, 24));

    let mut page = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::FULL,
        height: Dimension::FULL,
        ..Default::default()
    });
    let pr = page.root();
    let panel = page.add_child(
        pr,
        LayoutStyle {
            direction: FlexDirection::Column,
            width: Dimension::FULL,
            height: Dimension::Auto,
            padding: Padding::all(10),
            row_gap: Dimension::px(8),
            ..Default::default()
        },
    );
    let grid = page.add_child(
        panel,
        LayoutStyle {
            direction: FlexDirection::Row,
            wrap: FlexWrap::Wrap,
            width: Dimension::FULL,
            height: Dimension::Auto,
            column_gap: Dimension::px(10),
            row_gap: Dimension::px(10),
            ..Default::default()
        },
    );
    for _ in 0..5 {
        page.add_child(
            grid,
            LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(40),
                ..Default::default()
            },
        );
    }
    page.add_child(
        panel,
        LayoutStyle {
            width: Dimension::px(80),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let below = page.add_child(
        pr,
        LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(30),
            ..Default::default()
        },
    );

    page.compute(0.into(), 0.into(), 340.into(), 500.into());
    assert_eq!(page.rect(grid).h, Fixed::from_int(90));
    assert_eq!(page.rect(panel).h, Fixed::from_int(138));
    assert_eq!(page.rect(below).y, Fixed::from_int(138));

    page.compute(0.into(), 0.into(), 230.into(), 500.into());
    assert_eq!(page.rect(grid).h, Fixed::from_int(140));
    assert_eq!(page.rect(panel).h, Fixed::from_int(188));
    assert_eq!(page.rect(below).y, Fixed::from_int(188));

    page.compute(0.into(), 0.into(), 600.into(), 500.into());
    assert_eq!(page.rect(grid).h, Fixed::from_int(40));
    assert_eq!(page.rect(panel).h, Fixed::from_int(88));
    assert_eq!(page.rect(below).y, Fixed::from_int(88));
}

#[test]
fn wrapped_auto_row_in_centered_column_and_wrapped_column_measure_cross_size() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Center,
        width: Dimension::px(210),
        height: Dimension::px(300),
        ..Default::default()
    });
    let col = tree.root();
    let chips = tree.add_child(
        col,
        LayoutStyle {
            direction: FlexDirection::Row,
            wrap: FlexWrap::Wrap,
            column_gap: Dimension::px(10),
            row_gap: Dimension::px(6),
            ..Default::default()
        },
    );
    for _ in 0..5 {
        tree.add_child(
            chips,
            LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(20),
                ..Default::default()
            },
        );
    }
    let after = tree.add_child(
        col,
        LayoutStyle {
            width: Dimension::px(50),
            height: Dimension::px(15),
            ..Default::default()
        },
    );
    tree.compute(0.into(), 0.into(), 210.into(), 300.into());
    assert_eq!(tree.rect(chips), Rect::new(0, 0, 210, 72));
    assert_eq!(tree.rect(after).y, Fixed::from_int(72));

    let mut row_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(400),
        height: Dimension::px(100),
        ..Default::default()
    });
    let outer_row = row_tree.root();
    let wrap_col = row_tree.add_child(
        outer_row,
        LayoutStyle {
            direction: FlexDirection::Column,
            wrap: FlexWrap::Wrap,
            height: Dimension::FULL,
            width: Dimension::Auto,
            row_gap: Dimension::px(10),
            column_gap: Dimension::px(8),
            ..Default::default()
        },
    );
    for _ in 0..5 {
        row_tree.add_child(
            wrap_col,
            LayoutStyle {
                width: Dimension::px(30),
                height: Dimension::px(40),
                ..Default::default()
            },
        );
    }
    let right = row_tree.add_child(
        outer_row,
        LayoutStyle {
            width: Dimension::px(20),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    row_tree.compute(0.into(), 0.into(), 400.into(), 100.into());
    assert_eq!(row_tree.rect(wrap_col), Rect::new(0, 0, 106, 100));
    assert_eq!(row_tree.rect(right).x, Fixed::from_int(106));
}

#[test]
fn wrapped_root_with_content_cross_size_computes_multiline_intrinsic_extent() {
    let mut row_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        wrap: FlexWrap::Wrap,
        width: Dimension::FULL,
        height: Dimension::Content,
        column_gap: Dimension::px(10),
        row_gap: Dimension::px(6),
        ..Default::default()
    });
    let rr = row_tree.root();
    let mut last_row_item = rr;
    for _ in 0..5 {
        last_row_item = row_tree.add_child(
            rr,
            LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(20),
                ..Default::default()
            },
        );
    }
    row_tree.compute(0.into(), 0.into(), 210.into(), 400.into());
    assert_eq!(row_tree.rect(rr), Rect::new(0, 0, 210, 72));
    assert_eq!(row_tree.rect(last_row_item), Rect::new(0, 52, 100, 20));

    row_tree.style_mut(rr).width = Dimension::Auto;
    row_tree.style_mut(rr).padding = Padding::all(10);
    row_tree.compute(0.into(), 0.into(), 210.into(), 400.into());
    assert_eq!(row_tree.rect(rr), Rect::new(0, 0, 210, 144));

    let mut col_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        wrap: FlexWrap::Wrap,
        width: Dimension::Content,
        height: Dimension::FULL,
        row_gap: Dimension::px(10),
        column_gap: Dimension::px(8),
        ..Default::default()
    });
    let cr = col_tree.root();
    let mut last_col_item = cr;
    for _ in 0..5 {
        last_col_item = col_tree.add_child(
            cr,
            LayoutStyle {
                width: Dimension::px(30),
                height: Dimension::px(40),
                ..Default::default()
            },
        );
    }
    col_tree.compute(0.into(), 0.into(), 400.into(), 100.into());
    assert_eq!(col_tree.rect(cr), Rect::new(0, 0, 106, 100));
    assert_eq!(col_tree.rect(last_col_item), Rect::new(76, 0, 30, 40));
}

#[test]
fn flex_grow_water_filling_handles_opposing_min_max_without_overflow_or_waste() {
    let mut overflow_row = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    });
    let r1 = overflow_row.root();
    let c0 = overflow_row.add_child(
        r1,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(90),
            max_width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let c1 = overflow_row.add_child(
        r1,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(0),
            max_width: Dimension::px(40),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    overflow_row.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        overflow_row.compute(0.into(), 0.into(), 100.into(), 20.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(overflow_row.rect(c0), Rect::new(0, 0, 90, 20));
    assert_eq!(overflow_row.rect(c1), Rect::new(90, 0, 10, 20));

    let mut waste_row = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    });
    let r2 = waste_row.root();
    let w0 = waste_row.add_child(
        r2,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(60),
            max_width: Dimension::px(80),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let w1 = waste_row.add_child(
        r2,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(0),
            max_width: Dimension::px(10),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    waste_row.compute(0.into(), 0.into(), 100.into(), 20.into());
    assert_eq!(waste_row.rect(w0), Rect::new(0, 0, 80, 20));
    assert_eq!(waste_row.rect(w1), Rect::new(80, 0, 10, 20));

    let mut mixed_row = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(100),
        height: Dimension::px(20),
        ..Default::default()
    });
    let r3 = mixed_row.root();
    let m0 = mixed_row.add_child(
        r3,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(60),
            max_width: Dimension::px(60),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let m1 = mixed_row.add_child(
        r3,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(0),
            max_width: Dimension::px(10),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let m2 = mixed_row.add_child(
        r3,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(0),
            max_width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    mixed_row.compute(0.into(), 0.into(), 100.into(), 20.into());
    assert_eq!(mixed_row.rect(m0), Rect::new(0, 0, 60, 20));
    assert_eq!(mixed_row.rect(m1), Rect::new(60, 0, 10, 20));
    assert_eq!(mixed_row.rect(m2), Rect::new(70, 0, 30, 20));
}

#[test]
fn flex_grow_ignores_absolute_children_and_scales_past_64_items() {
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction,
            width: Dimension::px(100),
            height: Dimension::px(100),
            ..Default::default()
        });
        let container = tree.root();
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
            s
        };
        let f0 = tree.add_child(container, make_flow(60, 80));
        tree.add_child(
            container,
            LayoutStyle {
                position: Position::Absolute,
                grow: Fixed::from_int(3),
                min_width: Dimension::px(80),
                max_width: Dimension::px(90),
                min_height: Dimension::px(80),
                max_height: Dimension::px(90),
                left: Dimension::px(5),
                top: Dimension::px(5),
                ..Default::default()
            },
        );
        let f1 = tree.add_child(container, make_flow(0, 25));

        tree.compute(0.into(), 0.into(), 100.into(), 100.into());
        if direction == FlexDirection::Row {
            assert_eq!(tree.rect(f0), Rect::new(0, 0, 75, 20));
            assert_eq!(tree.rect(f1), Rect::new(75, 0, 25, 20));
        } else {
            assert_eq!(tree.rect(f0), Rect::new(0, 0, 20, 75));
            assert_eq!(tree.rect(f1), Rect::new(0, 75, 20, 25));
        }
    }

    let mut large = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(2000),
        height: Dimension::px(10),
        ..Default::default()
    });
    let lr = large.root();
    let l0 = large.add_child(
        lr,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(120),
            max_width: Dimension::px(120),
            height: Dimension::px(10),
            ..Default::default()
        },
    );
    let l1 = large.add_child(
        lr,
        LayoutStyle {
            grow: Fixed::ONE,
            min_width: Dimension::px(0),
            max_width: Dimension::px(16),
            height: Dimension::px(10),
            ..Default::default()
        },
    );
    let mut rest = alloc::vec::Vec::with_capacity(64);
    for _ in 0..64 {
        rest.push(large.add_child(
            lr,
            LayoutStyle {
                grow: Fixed::ONE,
                min_width: Dimension::px(0),
                max_width: Dimension::px(100),
                height: Dimension::px(10),
                ..Default::default()
            },
        ));
    }
    large.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        large.compute(0.into(), 0.into(), 2000.into(), 10.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(large.rect(l0).w, Fixed::from_int(120));
    assert_eq!(large.rect(l1).w, Fixed::from_int(16));
    let expected = Fixed::from_f32(29.125);
    for id in rest {
        assert_eq!(large.rect(id).w, expected);
    }
}

#[test]
fn flex_shrink_exact_rational_partition_avoids_fraction_truncation_overflow() {
    let mut row = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(50),
        height: Dimension::px(20),
        ..Default::default()
    });
    let rr = row.root();
    let r0 = row.add_child(
        rr,
        LayoutStyle {
            width: Dimension::px(20),
            min_width: Dimension::px(0),
            height: Dimension::px(20),
            shrink: Fixed::from_int(2),
            ..Default::default()
        },
    );
    let r1 = row.add_child(
        rr,
        LayoutStyle {
            width: Dimension::px(32),
            min_width: Dimension::px(31),
            height: Dimension::px(20),
            shrink: Fixed::from_int(2),
            ..Default::default()
        },
    );
    row.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        row.compute(0.into(), 0.into(), 50.into(), 20.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(row.rect(r0), Rect::new(0, 0, 19, 20));
    assert_eq!(row.rect(r1), Rect::new(19, 0, 31, 20));

    let mut sat = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(61),
        height: Dimension::px(20),
        ..Default::default()
    });
    let sr = sat.root();
    let s0 = sat.add_child(
        sr,
        LayoutStyle {
            width: Dimension::px(31),
            min_width: Dimension::px(30),
            height: Dimension::px(20),
            shrink: Fixed::from_int(2),
            ..Default::default()
        },
    );
    let s1 = sat.add_child(
        sr,
        LayoutStyle {
            width: Dimension::px(32),
            min_width: Dimension::px(31),
            height: Dimension::px(20),
            shrink: Fixed::from_int(2),
            ..Default::default()
        },
    );
    sat.compute(0.into(), 0.into(), 61.into(), 20.into());
    assert_eq!(sat.rect(s0), Rect::new(0, 0, 30, 20));
    assert_eq!(sat.rect(s1), Rect::new(30, 0, 31, 20));
}

#[test]
fn align_self_overrides_parent_alignment_in_flex_and_stack() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::FlexStart,
        width: Dimension::px(200),
        height: Dimension::px(140),
        ..Default::default()
    });
    let col = tree.root();
    let start = tree.add_child(
        col,
        LayoutStyle {
            width: Dimension::px(40),
            height: Dimension::px(20),
            ..Default::default()
        },
    );
    let centered = tree.add_child(
        col,
        LayoutStyle {
            width: Dimension::px(60),
            height: Dimension::px(20),
            align_self: Some(AlignItems::Center),
            ..Default::default()
        },
    );
    let end = tree.add_child(
        col,
        LayoutStyle {
            width: Dimension::px(50),
            height: Dimension::px(20),
            align_self: Some(AlignItems::FlexEnd),
            ..Default::default()
        },
    );
    let stretched = tree.add_child(
        col,
        LayoutStyle {
            height: Dimension::px(20),
            align_self: Some(AlignItems::Stretch),
            ..Default::default()
        },
    );
    let centered_container = tree.add_child(
        col,
        LayoutStyle {
            direction: FlexDirection::Row,
            align_self: Some(AlignItems::Center),
            ..Default::default()
        },
    );
    let _inner = tree.add_child(
        centered_container,
        LayoutStyle {
            width: Dimension::px(80),
            height: Dimension::px(24),
            ..Default::default()
        },
    );

    tree.compute(0.into(), 0.into(), 200.into(), 140.into());
    assert_eq!(tree.rect(start), Rect::new(0, 0, 40, 20));
    assert_eq!(tree.rect(centered), Rect::new(70, 20, 60, 20));
    assert_eq!(tree.rect(end), Rect::new(150, 40, 50, 20));
    assert_eq!(tree.rect(stretched), Rect::new(0, 60, 200, 20));
    assert_eq!(tree.rect(centered_container), Rect::new(60, 80, 80, 24));

    let mut stack = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Stack,
        justify: JustifyContent::Center,
        align: AlignItems::FlexStart,
        width: Dimension::px(120),
        height: Dimension::px(80),
        ..Default::default()
    });
    let sr = stack.root();
    let bottom = stack.add_child(
        sr,
        LayoutStyle {
            width: Dimension::px(40),
            height: Dimension::px(20),
            align_self: Some(AlignItems::FlexEnd),
            ..Default::default()
        },
    );
    stack.compute(0.into(), 0.into(), 120.into(), 80.into());
    assert_eq!(stack.rect(bottom), Rect::new(40, 60, 40, 20));
}

#[test]
fn absolute_right_bottom_and_inset_stretch_work_with_zero_allocs() {
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Stack,
        width: Dimension::px(200),
        height: Dimension::px(120),
        ..Default::default()
    });
    let root = tree.root();

    let corner = tree.add_child(
        root,
        LayoutStyle {
            position: Position::Absolute,
            right: Dimension::px(10),
            bottom: Dimension::px(12),
            width: Dimension::px(40),
            height: Dimension::px(24),
            ..Default::default()
        },
    );
    let stretched = tree.add_child(
        root,
        LayoutStyle {
            position: Position::Absolute,
            ..LayoutStyle::default().with_inset_hv(16, 10)
        },
    );
    let pct_anchor = tree.add_child(
        root,
        LayoutStyle {
            position: Position::Absolute,
            right: Dimension::percent(10),
            bottom: Dimension::percent(25),
            width: Dimension::px(20),
            height: Dimension::px(10),
            ..Default::default()
        },
    );

    tree.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        tree.compute(0.into(), 0.into(), 200.into(), 120.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(tree.rect(corner), Rect::new(150, 84, 40, 24));
    assert_eq!(tree.rect(stretched), Rect::new(16, 10, 168, 100));
    assert_eq!(tree.rect(pct_anchor), Rect::new(160, 80, 20, 10));
}

#[test]
fn sparse_aspect_ratio_solves_flex_stack_absolute_and_auto_parent_with_zero_allocs() {
    use crate::ui::layout::AspectRatio;

    // 1. Column(width: 240, align: Stretch, height: Auto) with 2:1 AspectRatio child + sibling
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::Stretch,
        width: Dimension::px(240),
        height: Dimension::Auto,
        ..Default::default()
    });
    let root = tree.root();
    let banner = tree.add_child(root, LayoutStyle::default());
    tree.set_aspect_ratio(banner, AspectRatio::new(2, 1));
    let footer = tree.add_child(
        root,
        LayoutStyle {
            height: Dimension::px(30),
            ..Default::default()
        },
    );
    // Corner-anchored absolute child deriving height from width + AspectRatio
    let badge = tree.add_child(
        root,
        LayoutStyle {
            position: Position::Absolute,
            right: Dimension::px(8),
            bottom: Dimension::px(6),
            width: Dimension::px(40),
            ..Default::default()
        },
    );
    tree.set_aspect_ratio(badge, AspectRatio::new(2, 1));

    tree.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        tree.compute(0.into(), 0.into(), 240.into(), 400.into());
    });
    assert_eq!(allocs, 0);
    assert_eq!(tree.rect(banner), Rect::new(0, 0, 240, 120));
    assert_eq!(tree.rect(footer), Rect::new(0, 120, 240, 30));
    // Root measured height matches banner(120) + footer(30) when constrained by Content
    let mut auto_tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        align: AlignItems::FlexStart,
        width: Dimension::px(240),
        height: Dimension::Content,
        ..Default::default()
    });
    let ar = auto_tree.root();
    let media = auto_tree.add_child(
        ar,
        LayoutStyle {
            width: Dimension::FULL,
            ..Default::default()
        },
    );
    auto_tree.set_aspect_ratio(media, AspectRatio::new(2, 1));
    auto_tree.compute(0.into(), 0.into(), 240.into(), 400.into());
    assert_eq!(auto_tree.rect(ar), Rect::new(0, 0, 240, 120));
    assert_eq!(auto_tree.rect(media), Rect::new(0, 0, 240, 120));

    // Row child deriving width from stretched height
    let mut row = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        align: AlignItems::Stretch,
        width: Dimension::px(300),
        height: Dimension::px(60),
        ..Default::default()
    });
    let rr = row.root();
    let tile = row.add_child(rr, LayoutStyle::default());
    row.set_aspect_ratio(tile, AspectRatio::new(3, 2));
    let next = row.add_child(
        rr,
        LayoutStyle {
            width: Dimension::px(50),
            ..Default::default()
        },
    );
    row.compute(0.into(), 0.into(), 300.into(), 60.into());
    assert_eq!(row.rect(tile), Rect::new(0, 0, 90, 60));
    assert_eq!(row.rect(next), Rect::new(90, 0, 50, 60));

    // Badge anchored to bottom-right of root(240x400)
    assert_eq!(tree.rect(badge), Rect::new(192, 374, 40, 20));
}

#[test]
fn grid_tracks_col_span_aspect_ratio_and_zero_allocs() {
    use crate::app::App;
    use crate::prelude::*;
    use crate::types::Viewport;
    use crate::ui::ComputedRect;
    use crate::ui::render_system::try_update_layout;

    // 1. Heterogeneous tracks: [fixed(60), pct(25), auto(), flex(1), flex_range(40, 80)]
    //    avail = 400, col_gap = 10 -> 4 gaps = 40.
    //    fixed(60) = 60, pct(25) = 100, auto = 40 (wide child), remaining = 400 - 40 - 200 = 160.
    //    flex(1) + flex_range(40, 80): equal share 80 each -> flex(1)=80, flex_range=80.
    let mut app = App::headless(400, 300);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Grid (
                id: "g_hetero",
                frame: (400, Dimension::Content),
                columns: [
                    Track::fixed(60),
                    Track::pct(25),
                    Track::auto(),
                    Track::flex(1),
                    Track::flex_range(40, 80),
                ],
                column_gap: 10,
                row_gap: 8
            ) {
                View (id: "c0", height: 20)
                View (id: "c1", height: 30)
                View (id: "c2", width: 40, height: 20)
                View (id: "c3", height: 20)
                View (id: "c4", height: 20, align_self: AlignItems::Center)
                // Row 2: col_span = 2 + AspectRatio(2, 1) derives height from spanned width (60+10+100=170 -> h=85)
                View (id: "span2", col_span: 2, aspect_ratio: AspectRatio::new(2, 1))
                // Exceeding remaining 3 cols with span 4 wraps to row 3 cleanly!
                View (id: "wrapped_span", col_span: 4, height: 24)
            }
        }
    });

    let vp = Viewport::new(400, 300, Fixed::ONE);
    // Warm up layout snapshot and storages
    try_update_layout(&mut app.world, root, &vp).unwrap();
    let r = |id: &str| {
        app.world
            .get::<ComputedRect>(app.world.find_by_id(id).unwrap())
            .unwrap()
            .0
    };
    assert_eq!(r("c0"), Rect::new(0, 0, 60, 20));
    assert_eq!(r("c1"), Rect::new(70, 0, 100, 30));
    assert_eq!(r("c2"), Rect::new(180, 0, 40, 20));
    assert_eq!(r("c3"), Rect::new(230, 0, 80, 20));
    // Row 1 height = 30; c4 has height 20 + align_self: Center -> y = 5
    assert_eq!(r("c4"), Rect::new(320, 5, 80, 20));
    // Row 2 starts at y = 30 + 8 = 38; span2 spans col 0+1 = 60 + 10 + 100 = 170; aspect 2:1 -> h = 85
    assert_eq!(r("span2"), Rect::new(0, 38, 170, 85));
    // wrapped_span needs 4 cols, only 3 left in row 2 -> starts row 3 at y = 38 + 85 + 8 = 131
    // spans cols 0..4: 60+100+40+80 + 3*10 = 310
    assert_eq!(r("wrapped_span"), Rect::new(0, 131, 310, 24));
    assert_eq!(r("g_hetero"), Rect::new(0, 0, 400, 155));

    // Steady-state recompute with dirty root allocates 0 times for <= 16 columns
    app.world
        .invalidate(app.world.find_by_id("g_hetero").unwrap());
    let allocs = crate::test_support::tracked_allocations(|| {
        try_update_layout(&mut app.world, root, &vp).unwrap();
    });
    assert_eq!(
        allocs, 0,
        "steady-state <=16 col Grid layout must allocate 0 times"
    );

    // 2. Adaptive grid: narrows down to 1 col cleanly without overflowing narrower viewport
    let mut adaptive_app = App::headless(200, 300);
    let aroot = adaptive_app.spawn_root().id();
    adaptive_app.compose(aroot, |cx| {
        ui! {
            Grid (
                id: "ag",
                frame: (100.pct(), Dimension::Content),
                columns: Track::adaptive_range(120, 160),
                row_height: 40,
                gap: 10
            ) {
                View (id: "a0")
                View (id: "a1")
                View (id: "a2")
            }
        }
    });
    // At 200px: (200+10)/(120+10) = 1 col, capped to max=160 -> single column width 160 <= 200
    try_update_layout(
        &mut adaptive_app.world,
        aroot,
        &Viewport::new(200, 300, Fixed::ONE),
    )
    .unwrap();
    let ar = |w: &crate::ecs::World, id: &str| {
        w.get::<ComputedRect>(w.find_by_id(id).unwrap()).unwrap().0
    };
    assert_eq!(ar(&adaptive_app.world, "a0"), Rect::new(0, 0, 160, 40));
    assert_eq!(ar(&adaptive_app.world, "a1"), Rect::new(0, 50, 160, 40));
    assert_eq!(ar(&adaptive_app.world, "a2"), Rect::new(0, 100, 160, 40));

    // At 400px: (400+10)/(120+10) = 3 cols -> (400-20)/3 = 126.66...
    try_update_layout(
        &mut adaptive_app.world,
        aroot,
        &Viewport::new(400, 300, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(ar(&adaptive_app.world, "a0").y, Fixed::ZERO);
    assert_eq!(ar(&adaptive_app.world, "a1").y, Fixed::ZERO);
    assert_eq!(ar(&adaptive_app.world, "a2").y, Fixed::ZERO);
    assert!(
        ar(&adaptive_app.world, "a2").x + ar(&adaptive_app.world, "a2").w <= Fixed::from_int(400)
    );
}

#[test]
fn grid_bare_text_button_walk_scroll_and_follow_contour() {
    use crate::app::App;
    use crate::input::event::scroll::{ScrollBounds, ScrollOffset};
    use crate::prelude::*;
    use crate::surface::ScreenRadiusSignal;
    use crate::types::Viewport;
    use crate::ui::ComputedRect;
    use crate::ui::render_system::try_update_layout;

    // 1. Bare Text wraps inside column width (never overflowing) + bare Button stretches cleanly
    let mut app = App::headless(240, 240);
    app.world
        .insert_resource(ScreenRadiusSignal::new(Fixed::from_int(120)));
    let root = app.spawn_root().id();
    let count = Signal::new(6usize);
    app.compose(root, |cx| {
        ui! {
            Scroll (id: "sc", frame: 100.pct()) {
                Grid (
                    id: "walk_grid",
                    frame: (100.pct(), Dimension::Content),
                    columns: 2,
                    gap: 8
                ) [
                    FollowContour::new(),
                ] {
                    Text (
                        id: "wrap_txt",
                        "A very long label that must wrap inside its grid column"
                    )
                    Button (id: "bare_btn", "Go")
                    walk $0..count.get() with _i {
                        View (height: 60)
                    }
                }
            }
        }
    });

    let vp = Viewport::new(240, 240, Fixed::ONE);
    try_update_layout(&mut app.world, root, &vp).unwrap();
    let rect = |w: &crate::ecs::World, id: &str| {
        w.get::<ComputedRect>(w.find_by_id(id).unwrap()).unwrap().0
    };
    let grid = rect(&app.world, "walk_grid");
    let txt = rect(&app.world, "wrap_txt");
    let btn = rect(&app.world, "bare_btn");
    // Column width is (240 - 8) / 2 = 116; FollowContour may narrow top items further,
    // and neither bare Text nor bare Button overflows its column or grid right edge.
    assert!(txt.w > Fixed::ZERO && txt.w <= Fixed::from_int(116));
    assert!(btn.w > Fixed::ZERO && btn.w <= Fixed::from_int(116));
    assert!(txt.h > Fixed::ZERO);
    assert!(
        grid.h > Fixed::from_int(240),
        "Grid inside Scroll expands to total content height"
    );

    let sc_entity = app.world.find_by_id("sc").unwrap();
    let bounds = app.world.get::<ScrollBounds>(sc_entity).unwrap();
    assert!(
        bounds.max_y > Fixed::ZERO,
        "ScrollBounds reflects multi-row Grid height"
    );

    // Scrolling under FollowContour stays on contour_scroll_only zero-alloc path!
    if let Some(off) = app.world.get_mut::<ScrollOffset>(sc_entity) {
        off.y = Fixed::from_int(40);
    }
    try_update_layout(&mut app.world, root, &vp).unwrap();
    if let Some(off) = app.world.get_mut::<ScrollOffset>(sc_entity) {
        off.y = Fixed::from_int(80);
    }
    let scroll_allocs = crate::test_support::tracked_allocations(|| {
        try_update_layout(&mut app.world, root, &vp).unwrap();
    });
    assert_eq!(
        scroll_allocs, 0,
        "Grid + walk + Scroll + FollowContour scroll must allocate 0 times"
    );
}

#[test]
fn grid_exceeding_16_columns_and_shared_table_track_kernel() {
    use crate::app::App;
    use crate::prelude::*;
    use crate::types::Viewport;
    use crate::ui::ComputedRect;
    use crate::ui::layout::track::{TrackKind, TrackSpec, solve_tracks};
    use crate::ui::render_system::try_update_layout;
    use crate::ui::widgets::table::{ColumnWidth, TableColumn, resolve_columns};

    // 1. >16 columns heap fallback works cleanly (20 columns * 10px = 200px)
    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Grid (id: "wide_grid", frame: (200, Dimension::Content), columns: 20, row_height: 12) {
                walk 0..20 with _i {
                    View ()
                }
            }
        }
    });
    try_update_layout(&mut app.world, root, &Viewport::new(200, 80, Fixed::ONE)).unwrap();
    let grid_e = app.world.find_by_id("wide_grid").unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(grid_e).unwrap().0,
        Rect::new(0, 0, 200, 12)
    );
    let kids = app
        .world
        .get::<crate::ui::Children>(grid_e)
        .unwrap()
        .0
        .clone();
    assert_eq!(kids.len(), 20);
    assert_eq!(
        app.world.get::<ComputedRect>(kids[0]).unwrap().0,
        Rect::new(0, 0, 10, 12)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(kids[19]).unwrap().0,
        Rect::new(190, 0, 10, 12)
    );

    // 2. Shared track-sizing kernel handles opposing min/max bounds without waste & matches Table
    let specs = [
        TrackSpec {
            kind: TrackKind::Flex(Fixed::ONE),
            min: Fixed::from_int(60),
            max: Fixed::from_int(80),
        },
        TrackSpec {
            kind: TrackKind::Flex(Fixed::ONE),
            min: Fixed::ZERO,
            max: Fixed::from_int(20),
        },
    ];
    let mut out = [Fixed::ZERO; 2];
    let total = solve_tracks(&specs, Fixed::from_int(100), Fixed::ZERO, &mut out);
    assert_eq!(out, [Fixed::from_int(80), Fixed::from_int(20)]);
    assert_eq!(total, Fixed::from_int(100));

    let table_cols = [
        TableColumn::px("ID", 40),
        TableColumn::percent("Code", 25).with_min_width(50),
        TableColumn::fill("Name", 1).with_min_width(80),
        TableColumn::fill("Note", 2),
    ];
    let mut table_out = alloc::vec::Vec::new();
    let table_total = resolve_columns(
        &table_cols,
        Fixed::from_int(200),
        Fixed::from_int(4),
        &mut table_out,
    );
    // gaps = 12, px = 40, pct(25% of 200 = 50), rem = 98, fill(1) min 80 freezes -> fill(2) gets 18
    assert_eq!(
        table_out,
        alloc::vec![
            Fixed::from_int(40),
            Fixed::from_int(50),
            Fixed::from_int(80),
            Fixed::from_int(18),
        ]
    );
    assert_eq!(table_total, Fixed::from_int(200));
    let _ = ColumnWidth::default();
}

#[test]
fn layout_oversight_regression_suite() {
    use crate::app::App;
    use crate::prelude::*;
    use crate::surface::ScreenRadiusSignal;
    use crate::types::Viewport;
    use crate::ui::ComputedRect;
    use crate::ui::layout::{GridColumns, Track};
    use crate::ui::render_system::try_update_layout;

    // 1. GridConfig.row_height resolves Dimension::Em against inherited line_height.
    let mut app_em = App::headless(200, 200);
    let root_em = app_em.spawn_root().id();
    app_em.compose(root_em, |cx| {
        ui! {
            Grid (id: "em_grid", frame: (200, Dimension::Content), columns: 2, row_height: 2.em(), font_size: 16) {
                View (id: "em_a")
                View (id: "em_b")
                View (id: "em_c")
            }
        }
    });
    try_update_layout(
        &mut app_em.world,
        root_em,
        &Viewport::new(200, 200, Fixed::ONE),
    )
    .unwrap();
    let grid_e = app_em.world.find_by_id("em_grid").unwrap();
    let grid_style = app_em.world.get::<crate::ui::Style>(grid_e).unwrap();
    let expected_lh =
        crate::ui::render_system::resolve_inherited_line_height(&app_em.world, grid_e, grid_style);
    assert!(expected_lh > Fixed::ZERO);
    let expected_row_h = expected_lh * Fixed::from_int(2);
    assert_eq!(
        app_em
            .world
            .get::<ComputedRect>(app_em.world.find_by_id("em_a").unwrap())
            .unwrap()
            .0
            .h,
        expected_row_h
    );
    assert_eq!(
        app_em.world.get::<ComputedRect>(grid_e).unwrap().0.h,
        expected_row_h * Fixed::from_int(2)
    );
    assert!(crate::ui::layout::grid_has_em(&app_em.world));

    // 2. Non-leaf container with AspectRatio in default FlexStart Row/Column keeps aspect ratio.
    let mut app_ar = App::headless(300, 200);
    let root_ar = app_ar.spawn_root().id();
    app_ar.compose(root_ar, |cx| {
        ui! {
            Row (width: 300, height: 200) {
                Column (id: "ar_card_in_row", width: 100, aspect_ratio: 2.0) {
                    View (width: 20, height: 10)
                }
            }
        }
    });
    try_update_layout(
        &mut app_ar.world,
        root_ar,
        &Viewport::new(300, 200, Fixed::ONE),
    )
    .unwrap();
    let ar_row_card = app_ar
        .world
        .get::<ComputedRect>(app_ar.world.find_by_id("ar_card_in_row").unwrap())
        .unwrap()
        .0;
    assert_eq!(ar_row_card.w, Fixed::from_int(100));
    assert_eq!(ar_row_card.h, Fixed::from_int(50));

    let mut app_ar_col = App::headless(300, 200);
    let root_ar_col = app_ar_col.spawn_root().id();
    app_ar_col.compose(root_ar_col, |cx| {
        ui! {
            Column (frame: (300, 200)) {
                Row (id: "ar_card_in_col", height: 80, aspect_ratio: 2.0) {
                    View (width: 20, height: 10)
                }
            }
        }
    });
    try_update_layout(
        &mut app_ar_col.world,
        root_ar_col,
        &Viewport::new(300, 200, Fixed::ONE),
    )
    .unwrap();
    let ar_col_card = app_ar_col
        .world
        .get::<ComputedRect>(app_ar_col.world.find_by_id("ar_card_in_col").unwrap())
        .unwrap()
        .0;
    assert_eq!(ar_col_card.w, Fixed::from_int(160));
    assert_eq!(ar_col_card.h, Fixed::from_int(80));

    // 3. Wrapped Row measures multi-line height accurately when children derive width from AspectRatio.
    let mut app_wrap = App::headless(200, 200);
    let root_wrap = app_wrap.spawn_root().id();
    app_wrap.compose(root_wrap, |cx| {
        ui! {
            Row (id: "wrap_ar_row", width: 200, height: Dimension::Content, wrap: FlexWrap::Wrap) {
                View (id: "w0", height: 50, aspect_ratio: 2.0)
                View (id: "w1", height: 50, aspect_ratio: 2.0)
                View (id: "w2", height: 50, aspect_ratio: 2.0)
            }
        }
    });
    try_update_layout(
        &mut app_wrap.world,
        root_wrap,
        &Viewport::new(200, 200, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        app_wrap
            .world
            .get::<ComputedRect>(app_wrap.world.find_by_id("wrap_ar_row").unwrap())
            .unwrap()
            .0
            .h,
        Fixed::from_int(100)
    );
    assert_eq!(
        app_wrap
            .world
            .get::<ComputedRect>(app_wrap.world.find_by_id("w2").unwrap())
            .unwrap()
            .0,
        Rect::new(0, 50, 100, 50)
    );

    // 4. Grid child height: Percent(...) is not double-scaled under row_height: Auto.
    let mut app_pct = App::headless(200, 200);
    let root_pct = app_pct.spawn_root().id();
    app_pct.compose(root_pct, |cx| {
        ui! {
            Grid (id: "pct_grid", frame: (200, 200), columns: 2) {
                View (id: "pct_child", height: 50.pct())
                View (id: "auto_peer", align_self: AlignItems::FlexStart, height: 20)
            }
        }
    });
    try_update_layout(
        &mut app_pct.world,
        root_pct,
        &Viewport::new(200, 200, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        app_pct
            .world
            .get::<ComputedRect>(app_pct.world.find_by_id("pct_child").unwrap())
            .unwrap()
            .0
            .h,
        Fixed::from_int(100)
    );

    // 5. Absolute box with right + Percent max_width stays anchored 10px from right edge.
    let mut app_abs = App::headless(160, 100);
    let root_abs = app_abs.spawn_root().id();
    app_abs.compose(root_abs, |cx| {
        ui! {
            View (frame: (160, 100)) {
                View (
                    id: "abs_right_pct",
                    position: Position::Absolute,
                    right: 10.px(),
                    bottom: 6.px(),
                    width: 100.px(),
                    height: 80.px(),
                    max_width: 50.pct(),
                    max_height: 50.pct(),
                )
            }
        }
    });
    try_update_layout(
        &mut app_abs.world,
        root_abs,
        &Viewport::new(160, 100, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        app_abs
            .world
            .get::<ComputedRect>(app_abs.world.find_by_id("abs_right_pct").unwrap())
            .unwrap()
            .0,
        Rect::new(70, 44, 80, 50)
    );

    // 6. FollowContour cap clearance honors child align_self override.
    let mut app_fc = App::headless(200, 200);
    app_fc
        .world
        .insert_resource(ScreenRadiusSignal::new(Fixed::from_int(100)));
    let root_fc = app_fc.spawn_root().id();
    app_fc.compose(root_fc, |cx| {
        ui! {
            Column (id: "fc_col", frame: (200, 200), align: AlignItems::Center) [
                IgnoreSafeArea::all(),
                FollowContour::new(),
            ] {
                View (id: "fc_stretched", align_self: AlignItems::Stretch, height: 24)
            }
        }
    });
    try_update_layout(
        &mut app_fc.world,
        root_fc,
        &Viewport::new(200, 200, Fixed::ONE),
    )
    .unwrap();
    let fc_rect = app_fc
        .world
        .get::<ComputedRect>(app_fc.world.find_by_id("fc_stretched").unwrap())
        .unwrap()
        .0;
    // On a 200x200 circular display (R=100), a stretched first item needs cap clearance y > 0
    // so its target extent (100px half-diameter) fits inside the circular chord.
    assert!(
        fc_rect.y > Fixed::ZERO,
        "align_self: Stretch must trigger contour cap clearance"
    );

    // 7. Track::adaptive(0) safely resolves to 1 column without exploding allocations.
    let mut app_z = App::headless(1000, 100);
    let root_z = app_z.spawn_root().id();
    app_z.compose(root_z, |cx| {
        ui! {
            Grid (frame: (1000, Dimension::Content), columns: GridColumns::from(Track::adaptive(0))) {
                View (id: "z0", height: 12)
                View (id: "z1", height: 12)
            }
        }
    });
    try_update_layout(
        &mut app_z.world,
        root_z,
        &Viewport::new(1000, 100, Fixed::ONE),
    )
    .unwrap();
    let z0 = app_z
        .world
        .get::<ComputedRect>(app_z.world.find_by_id("z0").unwrap())
        .unwrap()
        .0;
    let z1 = app_z
        .world
        .get::<ComputedRect>(app_z.world.find_by_id("z1").unwrap())
        .unwrap()
        .0;
    assert_eq!(z0, Rect::new(0, 0, 1000, 12));
    assert_eq!(z1, Rect::new(0, 12, 1000, 12));

    // 8. Dynamic ancestor font_size change invalidates GridConfig.row_height Em hash and re-lays out.
    let mut app_dyn_em = App::headless(200, 200);
    let root_dyn_em = app_dyn_em.spawn_root().id();
    app_dyn_em.compose(root_dyn_em, |cx| {
        ui! {
            Column (id: "em_parent", frame: (200, 200), font_size: 12) {
                Grid (id: "dyn_em_grid", frame: (200, Dimension::Content), columns: 2, row_height: 2.em()) {
                    View (id: "dyn_em_cell")
                }
            }
        }
    });
    let vp_em = Viewport::new(200, 200, Fixed::ONE);
    try_update_layout(&mut app_dyn_em.world, root_dyn_em, &vp_em).unwrap();
    let h_before = app_dyn_em
        .world
        .get::<ComputedRect>(app_dyn_em.world.find_by_id("dyn_em_cell").unwrap())
        .unwrap()
        .0
        .h;
    let parent_e = app_dyn_em.world.find_by_id("em_parent").unwrap();
    app_dyn_em
        .world
        .get_mut::<crate::ui::Style>(parent_e)
        .unwrap()
        .font_size = 24.into();
    try_update_layout(&mut app_dyn_em.world, root_dyn_em, &vp_em).unwrap();
    let h_after = app_dyn_em
        .world
        .get::<ComputedRect>(app_dyn_em.world.find_by_id("dyn_em_cell").unwrap())
        .unwrap()
        .0
        .h;
    assert!(
        h_after > h_before,
        "ancestor font_size 12 -> 24 must invalidate Grid.row_height Em hash ({h_before} -> {h_after})"
    );

    // 9. Fast-leaf fixed-box solver matches full solver on Percent max_width/max_height.
    for dir in [FlexDirection::Row, FlexDirection::Stack] {
        let mut app_fl = App::headless(200, 100);
        let root_fl = app_fl.spawn_root().id();
        app_fl.compose(root_fl, |cx| {
            ui! {
                View (id: "fl_parent", frame: (200, 100), direction: dir) {
                    View (
                        id: "fl_leaf",
                        width: 60.px(),
                        height: 40.px(),
                        max_width: 50.pct(),
                        max_height: 50.pct(),
                    )
                }
            }
        });
        let vp_fl = Viewport::new(200, 100, Fixed::ONE);
        try_update_layout(&mut app_fl.world, root_fl, &vp_fl).unwrap();
        let leaf_e = app_fl.world.find_by_id("fl_leaf").unwrap();
        // Mutate leaf width 60 -> 100 to engage the fixed-box local fast-leaf path.
        app_fl
            .world
            .get_mut::<crate::ui::Style>(leaf_e)
            .unwrap()
            .layout
            .width = 100.px();
        try_update_layout(&mut app_fl.world, root_fl, &vp_fl).unwrap();
        let fast_rect = app_fl.world.get::<ComputedRect>(leaf_e).unwrap().0;
        assert_eq!(fast_rect.w, Fixed::from_int(100));
        assert_eq!(fast_rect.h, Fixed::from_int(40));

        // Compare bit-for-bit against a fresh full-tree layout.
        let mut app_full = App::headless(200, 100);
        let root_full = app_full.spawn_root().id();
        app_full.compose(root_full, |cx| {
            ui! {
                View (id: "fl_parent", frame: (200, 100), direction: dir) {
                    View (
                        id: "fl_leaf",
                        width: 100.px(),
                        height: 40.px(),
                        max_width: 50.pct(),
                        max_height: 50.pct(),
                    )
                }
            }
        });
        try_update_layout(&mut app_full.world, root_full, &vp_fl).unwrap();
        let full_rect = app_full
            .world
            .get::<ComputedRect>(app_full.world.find_by_id("fl_leaf").unwrap())
            .unwrap()
            .0;
        assert_eq!(fast_rect, full_rect);
    }
}
