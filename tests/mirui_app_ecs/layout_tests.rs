#[cfg(test)]
mod tests {
    use crate::tracking_allocator::tracked_allocations;
    use mirui::types::{Dimension, Fixed, Rect};
    use mirui::ui::layout::*;

    #[test]
    fn row_fixed_sizes() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Row,
            width: Dimension::px(300),
            height: Dimension::px(100),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(50),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(50),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(300),
            Fixed::from_int(100),
        );

        assert_eq!(
            tree.rect(c0),
            Rect {
                x: Fixed::from_int(0),
                y: Fixed::from_int(0),
                w: Fixed::from_int(100),
                h: Fixed::from_int(50)
            }
        );
        assert_eq!(
            tree.rect(c1),
            Rect {
                x: Fixed::from_int(100),
                y: Fixed::from_int(0),
                w: Fixed::from_int(100),
                h: Fixed::from_int(50)
            }
        );
    }

    #[test]
    fn column_fixed_sizes() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Column,
            width: Dimension::px(100),
            height: Dimension::px(200),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                height: Dimension::px(60),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                height: Dimension::px(60),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(200),
        );

        assert_eq!(
            tree.rect(c0),
            Rect {
                x: Fixed::from_int(0),
                y: Fixed::from_int(0),
                w: Fixed::from_int(80),
                h: Fixed::from_int(60)
            }
        );
        assert_eq!(
            tree.rect(c1),
            Rect {
                x: Fixed::from_int(0),
                y: Fixed::from_int(60),
                w: Fixed::from_int(80),
                h: Fixed::from_int(60)
            }
        );
    }

    #[test]
    fn row_space_between() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Row,
            justify: JustifyContent::SpaceBetween,
            width: Dimension::px(300),
            height: Dimension::px(100),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(50),
                height: Dimension::px(50),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(50),
                height: Dimension::px(50),
                ..Default::default()
            },
        );
        let c2 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(50),
                height: Dimension::px(50),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(300),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0).x, Fixed::from_int(0));
        assert_eq!(tree.rect(c2).x, Fixed::from_int(250));
        assert_eq!(tree.rect(c1).x, Fixed::from_int(125));
    }

    #[test]
    fn row_grow() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Row,
            width: Dimension::px(300),
            height: Dimension::px(100),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                grow: Fixed::from_f32(1.0),
                height: Dimension::px(100),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                grow: Fixed::from_f32(2.0),
                height: Dimension::px(100),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(300),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0).w, Fixed::from_int(100));
        assert_eq!(tree.rect(c1).w, Fixed::from_int(200));
    }

    #[test]
    fn align_center() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Row,
            align: AlignItems::Center,
            width: Dimension::px(200),
            height: Dimension::px(100),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(50),
                height: Dimension::px(30),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(200),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0).y, Fixed::from_int(35));
    }

    #[test]
    fn padding() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Row,
            width: Dimension::px(200),
            height: Dimension::px(100),
            padding: Padding {
                top: 10.into(),
                right: 10.into(),
                bottom: 10.into(),
                left: 10.into(),
            },
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(50),
                height: Dimension::px(50),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(200),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0).x, Fixed::from_int(10));
        assert_eq!(tree.rect(c0).y, Fixed::from_int(10));
    }

    #[test]
    fn axis_gaps_reserve_space_before_grow() {
        let mut row = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Row,
            column_gap: Dimension::px(10),
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let rr = row.root();
        let r0 = row.add_child(
            rr,
            LayoutStyle {
                grow: Fixed::ONE,
                ..Default::default()
            },
        );
        let r1 = row.add_child(
            rr,
            LayoutStyle {
                grow: Fixed::ONE,
                ..Default::default()
            },
        );

        row.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(row.rect(r0).w, Fixed::from_int(45));
        assert_eq!(row.rect(r1).x, Fixed::from_int(55));

        let mut column = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Column,
            row_gap: Dimension::px(6),
            width: Dimension::px(20),
            height: Dimension::px(50),
            ..Default::default()
        });
        let cr = column.root();
        column.add_child(
            cr,
            LayoutStyle {
                height: Dimension::px(12),
                ..Default::default()
            },
        );
        let c1 = column.add_child(
            cr,
            LayoutStyle {
                height: Dimension::px(12),
                ..Default::default()
            },
        );

        column.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(20),
            Fixed::from_int(50),
        );

        assert_eq!(column.rect(c1).y, Fixed::from_int(18));
    }

    #[test]
    fn fixed_gap_and_distributed_space_compose() {
        let mut tree = LayoutTree::new(LayoutStyle {
            justify: JustifyContent::SpaceBetween,
            column_gap: Dimension::px(10),
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(20),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(20),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(c1).x, Fixed::from_int(80));
    }

    #[test]
    fn distributed_space_accepts_only_absolute_children() {
        let mut tree = LayoutTree::new(LayoutStyle {
            justify: JustifyContent::SpaceAround,
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                position: Position::Absolute,
                width: Dimension::px(10),
                height: Dimension::px(10),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(c0), Rect::new(0, 0, 10, 10));
    }

    #[test]
    fn min_and_max_constraints_clamp_fixed_and_root_sizes() {
        let mut tree = LayoutTree::new(LayoutStyle {
            max_width: Dimension::px(80),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(10),
                min_width: Dimension::px(30),
                height: Dimension::px(40),
                max_height: Dimension::px(16),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(root).w, Fixed::from_int(80));
        assert_eq!(tree.rect(c0).w, Fixed::from_int(30));
        assert_eq!(tree.rect(c0).h, Fixed::from_int(16));
    }

    #[test]
    fn constrained_grow_redistributes_remaining_space() {
        let mut max_tree = LayoutTree::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let mr = max_tree.root();
        let m0 = max_tree.add_child(
            mr,
            LayoutStyle {
                grow: Fixed::ONE,
                max_width: Dimension::px(30),
                ..Default::default()
            },
        );
        let m1 = max_tree.add_child(
            mr,
            LayoutStyle {
                grow: Fixed::ONE,
                ..Default::default()
            },
        );

        max_tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(max_tree.rect(m0).w, Fixed::from_int(30));
        assert_eq!(max_tree.rect(m1).w, Fixed::from_int(70));
        assert_eq!(max_tree.rect(m1).x, Fixed::from_int(30));

        let mut min_tree = LayoutTree::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let nr = min_tree.root();
        let n0 = min_tree.add_child(
            nr,
            LayoutStyle {
                grow: Fixed::ONE,
                min_width: Dimension::px(60),
                ..Default::default()
            },
        );
        let n1 = min_tree.add_child(
            nr,
            LayoutStyle {
                grow: Fixed::ONE,
                ..Default::default()
            },
        );

        min_tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(min_tree.rect(n0).w, Fixed::from_int(60));
        assert_eq!(min_tree.rect(n1).w, Fixed::from_int(40));
        assert_eq!(min_tree.rect(n1).x, Fixed::from_int(60));
    }

    #[test]
    fn minimum_wins_when_bounds_cross() {
        let mut tree = LayoutTree::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(40),
                min_width: Dimension::px(60),
                max_width: Dimension::px(20),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(c0).w, Fixed::from_int(60));
    }

    #[test]
    fn shrink_uses_scaled_base_sizes() {
        let mut tree = LayoutTree::new(LayoutStyle {
            width: Dimension::px(60),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                shrink: Fixed::ONE,
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(40),
                shrink: Fixed::ONE,
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(60),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(c0).w, Fixed::from_int(40));
        assert_eq!(tree.rect(c1).w, Fixed::from_int(20));
        assert_eq!(tree.rect(c1).x, Fixed::from_int(40));
    }

    #[test]
    fn shrink_redistributes_after_minimum_is_reached() {
        let mut tree = LayoutTree::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                min_width: Dimension::px(70),
                shrink: Fixed::ONE,
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                shrink: Fixed::ONE,
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(c0).w, Fixed::from_int(70));
        assert_eq!(tree.rect(c1).w, Fixed::from_int(30));
        assert_eq!(tree.rect(c1).x, Fixed::from_int(70));
    }

    #[test]
    fn shrink_is_opt_in() {
        let mut tree = LayoutTree::new(LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(20),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(80),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(20),
        );

        assert_eq!(tree.rect(c0).w, Fixed::from_int(80));
        assert_eq!(tree.rect(c1).w, Fixed::from_int(80));
        assert_eq!(tree.rect(c1).x, Fixed::from_int(80));
    }

    #[test]
    fn row_wraps_with_independent_axis_gaps() {
        let mut tree = LayoutTree::new(LayoutStyle {
            wrap: FlexWrap::Wrap,
            width: Dimension::px(100),
            height: Dimension::px(100),
            row_gap: Dimension::px(5),
            column_gap: Dimension::px(10),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(45),
                height: Dimension::px(20),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(45),
                height: Dimension::px(20),
                ..Default::default()
            },
        );
        let c2 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(45),
                height: Dimension::px(20),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0), Rect::new(0, 0, 45, 20));
        assert_eq!(tree.rect(c1), Rect::new(55, 0, 45, 20));
        assert_eq!(tree.rect(c2), Rect::new(0, 25, 45, 20));
    }

    #[test]
    fn column_wraps_with_independent_axis_gaps() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Column,
            wrap: FlexWrap::Wrap,
            width: Dimension::px(100),
            height: Dimension::px(100),
            row_gap: Dimension::px(10),
            column_gap: Dimension::px(5),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(20),
                height: Dimension::px(45),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(20),
                height: Dimension::px(45),
                ..Default::default()
            },
        );
        let c2 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(20),
                height: Dimension::px(45),
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0), Rect::new(0, 0, 20, 45));
        assert_eq!(tree.rect(c1), Rect::new(0, 55, 20, 45));
        assert_eq!(tree.rect(c2), Rect::new(25, 0, 20, 45));
    }

    #[test]
    fn wrapped_lines_resolve_grow_and_shrink_independently() {
        let mut tree = LayoutTree::new(LayoutStyle {
            wrap: FlexWrap::Wrap,
            width: Dimension::px(100),
            height: Dimension::px(100),
            row_gap: Dimension::px(5),
            column_gap: Dimension::px(10),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(60),
                height: Dimension::px(20),
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                grow: Fixed::ONE,
                height: Dimension::px(20),
                ..Default::default()
            },
        );
        let c2 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::px(120),
                height: Dimension::px(20),
                shrink: Fixed::ONE,
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0), Rect::new(0, 0, 60, 20));
        assert_eq!(tree.rect(c1), Rect::new(70, 0, 30, 20));
        assert_eq!(tree.rect(c2), Rect::new(0, 25, 100, 20));
    }

    #[test]
    fn minimums_wrap_flexible_items_before_grow_distribution() {
        let mut tree = LayoutTree::new(LayoutStyle {
            wrap: FlexWrap::Wrap,
            width: Dimension::px(100),
            height: Dimension::px(100),
            row_gap: Dimension::px(5),
            column_gap: Dimension::px(10),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(
            root,
            LayoutStyle {
                min_width: Dimension::px(60),
                height: Dimension::px(20),
                grow: Fixed::ONE,
                ..Default::default()
            },
        );
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                min_width: Dimension::px(60),
                height: Dimension::px(20),
                grow: Fixed::ONE,
                ..Default::default()
            },
        );

        tree.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(100),
            Fixed::from_int(100),
        );

        assert_eq!(tree.rect(c0), Rect::new(0, 0, 100, 20));
        assert_eq!(tree.rect(c1), Rect::new(0, 25, 100, 20));
    }

    #[test]
    fn responsive_layout_reuses_existing_tree_storage() {
        let mut tree = LayoutTree::new(LayoutStyle {
            wrap: FlexWrap::Wrap,
            width: Dimension::px(160),
            height: Dimension::px(120),
            row_gap: Dimension::px(6),
            column_gap: Dimension::px(8),
            ..Default::default()
        });
        let root = tree.root();
        let mut ids = Vec::with_capacity(12);
        for index in 0..12 {
            ids.push(tree.add_child(
                root,
                LayoutStyle {
                    width: Dimension::px(36 + index % 3 * 4),
                    min_width: Dimension::px(24),
                    max_width: Dimension::px(48),
                    height: Dimension::px(18),
                    shrink: Fixed::ONE,
                    ..Default::default()
                },
            ));
        }

        tree.prepare();
        let allocations = tracked_allocations(|| {
            tree.compute(
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::from_int(160),
                Fixed::from_int(120),
            );
        });

        assert_eq!(allocations, 0);
        assert_eq!(tree.rect(ids[0]), Rect::new(0, 0, 36, 18));
        assert!(tree.rect(ids[11]).y > Fixed::ZERO);
    }

    #[test]
    fn initially_hidden_deeper_branch_layout_switches_without_allocating() {
        use mirui::ecs::{Entity, World};
        use mirui::types::Viewport;
        use mirui::ui::render_system::try_update_layout;
        use mirui::ui::{Children, ComputedRect, Hidden, Style, Widget};

        fn widget(world: &mut World, width: i32) -> Entity {
            let entity = world.spawn_empty();
            world.insert(entity, Widget::default());
            world.insert(
                entity,
                Style {
                    layout: LayoutStyle {
                        width: Dimension::px(width),
                        height: Dimension::px(16),
                        ..LayoutStyle::default()
                    },
                    ..Style::default()
                },
            );
            world.insert(entity, ComputedRect(Rect::ZERO));
            entity
        }

        let mut world = World::new();
        let root = widget(&mut world, 64);
        let deep = widget(&mut world, 24);
        let middle = widget(&mut world, 16);
        let leaf = widget(&mut world, 8);
        let shallow = widget(&mut world, 20);
        let shallow_leaf = widget(&mut world, 8);
        let tail = widget(&mut world, 8);
        world.insert(root, Children(vec![deep, shallow, tail]));
        world.insert(deep, Children(vec![middle]));
        world.insert(middle, Children(vec![leaf]));
        world.insert(shallow, Children(vec![shallow_leaf]));
        world.insert(deep, Hidden);
        let viewport = Viewport::new(64, 64, Fixed::ONE);
        try_update_layout(&mut world, root, &viewport).unwrap();

        world.remove::<Hidden>(deep);
        world.insert(shallow, Hidden);
        let first = tracked_allocations(|| try_update_layout(&mut world, root, &viewport).unwrap());
        assert_eq!(first, 0, "first deeper-branch reveal allocated");
        assert_eq!(
            world.get::<ComputedRect>(leaf).unwrap().0.w,
            Fixed::from_int(8)
        );

        world.insert(deep, Hidden);
        world.remove::<Hidden>(shallow);
        let back = tracked_allocations(|| try_update_layout(&mut world, root, &viewport).unwrap());
        assert_eq!(back, 0, "return to initial branch allocated");
        assert_eq!(
            world.get::<ComputedRect>(shallow_leaf).unwrap().0.w,
            Fixed::from_int(8)
        );
    }

    #[test]
    fn dimension_constants_and_padding_hv_helpers() {
        assert_eq!(Dimension::ZERO, Dimension::px(0));
        assert_eq!(Dimension::FULL, Dimension::percent(100));
        assert_eq!(Dimension::HALF, Dimension::percent(50));

        assert_eq!(Padding::ZERO, Padding::all(0));
        assert_eq!(
            Padding::hv(12, 6),
            Padding {
                top: Dimension::px(6),
                right: Dimension::px(12),
                bottom: Dimension::px(6),
                left: Dimension::px(12),
            }
        );
        assert_eq!(Padding::horizontal(8), Padding::hv(8, 0));
        assert_eq!(Padding::vertical(4), Padding::hv(0, 4));
    }

    #[test]
    fn stack_direction_layouts_without_allocating() {
        let mut tree = LayoutTree::new(LayoutStyle {
            direction: FlexDirection::Stack,
            justify: JustifyContent::FlexEnd,
            align: AlignItems::FlexEnd,
            padding: Padding::hv(10, 8),
            width: Dimension::px(200),
            height: Dimension::px(100),
            ..Default::default()
        });
        let root = tree.root();
        let c0 = tree.add_child(root, LayoutStyle::default());
        let c1 = tree.add_child(
            root,
            LayoutStyle {
                width: Dimension::HALF,
                height: Dimension::px(24),
                ..Default::default()
            },
        );

        tree.prepare();
        let allocations = tracked_allocations(|| {
            tree.compute(
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::from_int(200),
                Fixed::from_int(100),
            );
        });

        assert_eq!(allocations, 0);
        // Content rect is x=10, y=8, w=180, h=84
        assert_eq!(tree.rect(c0), Rect::new(10, 8, 180, 84));
        // Second child is 50% of 180 = 90 wide, 24 tall, aligned to bottom-right
        assert_eq!(tree.rect(c1), Rect::new(100, 68, 90, 24));
    }
}
