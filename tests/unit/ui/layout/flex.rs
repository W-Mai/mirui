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
