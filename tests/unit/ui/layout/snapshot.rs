use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::ecs::{Entity, World};
use crate::surface::{SafeAreaInsets, SafeAreaSignal, ScreenRadiusSignal};
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::safe_area::SafeAreaTable;
use crate::ui::layout::solver::{compute_snapshot_layout, compute_snapshot_subtree};
use crate::ui::layout::style::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutStyle, Padding, Position,
};
use crate::ui::{FollowContour, IgnoreSafeArea};

struct SliceStyles(Vec<(Entity, LayoutStyle)>);

impl StyleLookup for SliceStyles {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        for (e, s) in &self.0 {
            if *e == entity {
                return ResolvedStyle::Ref(s);
            }
        }
        ResolvedStyle::Ref(&DEFAULT_LAYOUT_STYLE)
    }
}

fn entity(id: u32) -> Entity {
    Entity { id, generation: 1 }
}

#[test]
fn snapshot_node_is_exact_64_bytes() {
    assert_eq!(core::mem::size_of::<SnapshotNode>(), 64);
    assert_eq!(core::mem::align_of::<SnapshotNode>(), 8);
}

#[test]
fn style_hash_is_sensitive_to_every_layout_style_field() {
    let base = LayoutStyle::default();
    let base_hash = hash_layout_style(&base);

    type StyleMutation = (&'static str, fn(&mut LayoutStyle));
    let mutations: [StyleMutation; 20] = [
        ("direction", |s| s.direction = FlexDirection::Column),
        ("wrap", |s| s.wrap = FlexWrap::Wrap),
        ("justify", |s| s.justify = JustifyContent::SpaceBetween),
        ("align", |s| s.align = AlignItems::Center),
        ("padding.top", |s| s.padding.top = Dimension::px(4)),
        ("padding.right", |s| s.padding.right = Dimension::px(4)),
        ("padding.bottom", |s| s.padding.bottom = Dimension::px(4)),
        ("padding.left", |s| s.padding.left = Dimension::px(4)),
        ("row_gap", |s| s.row_gap = Dimension::px(6)),
        ("column_gap", |s| s.column_gap = Dimension::px(6)),
        ("width", |s| s.width = Dimension::px(40)),
        ("min_width", |s| s.min_width = Dimension::px(10)),
        ("max_width", |s| s.max_width = Dimension::px(80)),
        ("height", |s| s.height = Dimension::px(20)),
        ("min_height", |s| s.min_height = Dimension::px(5)),
        ("max_height", |s| s.max_height = Dimension::px(50)),
        ("grow", |s| s.grow = Fixed::ONE),
        ("shrink", |s| s.shrink = Fixed::ONE),
        ("position", |s| s.position = Position::Absolute),
        ("left", |s| s.left = Dimension::px(3)),
    ];

    for (name, mutate) in mutations {
        let mut s = base;
        mutate(&mut s);
        assert_ne!(
            hash_layout_style(&s),
            base_hash,
            "hash failed to change for {name}"
        );
    }

    let mut top_mut = base;
    top_mut.top = Dimension::px(3);
    assert_ne!(hash_layout_style(&top_mut), base_hash);

    // Distinct Dimension variants with zero payload must produce distinct hashes.
    let mut d_auto = base;
    let mut d_content = base;
    let mut d_px = base;
    let mut d_pct = base;
    d_auto.width = Dimension::Auto;
    d_content.width = Dimension::Content;
    d_px.width = Dimension::px(0);
    d_pct.width = Dimension::percent(0);
    let hashes = [
        hash_layout_style(&d_auto),
        hash_layout_style(&d_content),
        hash_layout_style(&d_px),
        hash_layout_style(&d_pct),
    ];
    for i in 0..hashes.len() {
        for j in (i + 1)..hashes.len() {
            assert_ne!(hashes[i], hashes[j], "variant collision {i} vs {j}");
        }
    }
}

#[test]
fn bfs_layout_children_dfs_parent_and_generation_checks() {
    // Tree:
    //   0 (e0)
    //   ├── 1 (e1, leaf)
    //   ├── 2 (e2)
    //   │   ├── 4 (e4)
    //   │   │   └── 6 (e6)
    //   │   └── 5 (e5)
    //   └── 3 (e3, leaf)
    let style = LayoutStyle::default();
    let mut nodes = vec![
        SnapshotNode::new(entity(0), &style),
        SnapshotNode::new(entity(1), &style),
        SnapshotNode::new(entity(2), &style),
        SnapshotNode::new(entity(3), &style),
        SnapshotNode::new(entity(4), &style),
        SnapshotNode::new(entity(5), &style),
        SnapshotNode::new(entity(6), &style),
    ];
    nodes[0].first_child = 1;
    nodes[0].child_count = 3;
    nodes[1].first_child = 4;
    nodes[1].child_count = 0;
    nodes[2].first_child = 4;
    nodes[2].child_count = 2;
    nodes[3].first_child = 6;
    nodes[3].child_count = 0;
    nodes[4].first_child = 6;
    nodes[4].child_count = 1;
    nodes[5].first_child = 7;
    nodes[5].child_count = 0;
    nodes[6].first_child = 7;
    nodes[6].child_count = 0;

    let tree = SnapshotTree::from_nodes(nodes);
    assert_eq!(tree.len(), 7);
    assert_eq!(tree.children(0).len(), 3);
    assert_eq!(tree.child_at(0, 0), Some(1));
    assert_eq!(tree.child_at(0, 2), Some(3));
    assert_eq!(tree.child_at(0, 3), None);

    // DFS preorder indices: 0, 1, 2, 4, 6, 5, 3
    assert_eq!(tree.dfs_to_node(), &[0, 1, 2, 4, 6, 5, 3]);

    // O(1) lookup with strict generation check
    for i in 0..7u32 {
        assert_eq!(tree.node_index(entity(i)), Some(i));
        assert_eq!(
            tree.node_index(Entity {
                id: i,
                generation: 2
            }),
            None
        );
    }

    // O(log N) parent_of matches exact (parent, offset)
    assert_eq!(tree.parent_of(0), None);
    assert_eq!(tree.parent_of(1), Some((0, 0)));
    assert_eq!(tree.parent_of(2), Some((0, 1)));
    assert_eq!(tree.parent_of(3), Some((0, 2)));
    assert_eq!(tree.parent_of(4), Some((2, 0)));
    assert_eq!(tree.parent_of(5), Some((2, 1)));
    assert_eq!(tree.parent_of(6), Some((4, 0)));
    assert_eq!(tree.parent_of(7), None);

    // Subtree counts
    assert_eq!(tree.subtree_count(0), 7);
    assert_eq!(tree.subtree_count(1), 1);
    assert_eq!(tree.subtree_count(2), 4);
    assert_eq!(tree.subtree_count(4), 2);
}

#[test]
fn parked_arena_tracks_subtrees_and_fingerprint_swaps() {
    let empty = ParkedArena::default();
    assert!(empty.is_empty());
    assert_eq!(empty.capacity(), 0);

    let style = LayoutStyle::default();
    let mut arena = ParkedArena::with_capacity(4, 2);
    let mut r1 = SnapshotNode::new(entity(10), &style);
    r1.first_child = 1;
    r1.child_count = 1;
    let c1 = SnapshotNode::new(entity(11), &style);
    arena.nodes.push(r1);
    arena.nodes.push(c1);
    arena.roots.push(ParkedRoot {
        entity: entity(10),
        start: 0,
        len: 2,
    });

    assert_eq!(arena.len(), 1);
    assert_eq!(arena.find_node(entity(11)).unwrap().entity, entity(11));
    assert_eq!(arena.root_children(0).len(), 1);
    assert_eq!(arena.root_children(0)[0].entity, entity(11));
    let fp1 = arena.fingerprint();

    // Swap parked root identity while preserving exact root/node counts.
    arena.clear();
    let mut r2 = SnapshotNode::new(entity(20), &style);
    r2.first_child = 1;
    r2.child_count = 1;
    let c2 = SnapshotNode::new(entity(21), &style);
    arena.nodes.push(r2);
    arena.nodes.push(c2);
    arena.roots.push(ParkedRoot {
        entity: entity(20),
        start: 0,
        len: 2,
    });
    assert_ne!(arena.fingerprint(), fp1);
}

#[test]
fn layout_tree_handles_flex_wrap_large_children_and_zero_alloc_recompute() {
    // 1. Row, Column, Stack across all justify/align pairs with intrinsic + absolute children.
    for direction in [
        FlexDirection::Row,
        FlexDirection::Column,
        FlexDirection::Stack,
    ] {
        for justify in [
            JustifyContent::FlexStart,
            JustifyContent::Center,
            JustifyContent::FlexEnd,
            JustifyContent::SpaceBetween,
            JustifyContent::SpaceAround,
            JustifyContent::SpaceEvenly,
        ] {
            for align in [
                AlignItems::FlexStart,
                AlignItems::Center,
                AlignItems::FlexEnd,
                AlignItems::Stretch,
            ] {
                let mut tree = LayoutTree::new(LayoutStyle {
                    direction,
                    justify,
                    align,
                    padding: Padding {
                        top: Dimension::px(4),
                        right: Dimension::percent(5),
                        bottom: Dimension::px(6),
                        left: Dimension::px(8),
                    },
                    row_gap: Dimension::px(5),
                    column_gap: Dimension::px(3),
                    width: Dimension::px(240),
                    height: Dimension::px(160),
                    ..Default::default()
                });
                let root = tree.root();
                let c1 = tree.add_child(
                    root,
                    LayoutStyle {
                        width: Dimension::px(40),
                        height: Dimension::px(20),
                        ..Default::default()
                    },
                );
                tree.set_intrinsic_size(c1, Fixed::from_int(30), Fixed::from_int(14));
                let c2 = tree.add_child(
                    root,
                    LayoutStyle {
                        width: Dimension::Auto,
                        height: Dimension::Content,
                        grow: Fixed::ONE,
                        min_width: Dimension::px(20),
                        max_width: Dimension::px(90),
                        ..Default::default()
                    },
                );
                tree.set_intrinsic_size(c2, Fixed::from_int(35), Fixed::from_int(26));
                let c3 = tree.add_child(
                    root,
                    LayoutStyle {
                        position: Position::Absolute,
                        left: Dimension::percent(25),
                        top: Dimension::px(12),
                        width: Dimension::percent(40),
                        height: Dimension::px(24),
                        max_width: Dimension::px(70),
                        ..Default::default()
                    },
                );
                tree.prepare();
                let allocs = crate::test_support::tracked_allocations(|| {
                    tree.compute(
                        Fixed::from_int(10),
                        Fixed::from_int(5),
                        Fixed::from_int(240),
                        Fixed::from_int(160),
                    );
                });
                assert_eq!(allocs, 0);
                assert_eq!(tree.rect(root), Rect::new(10, 5, 240, 160));
                assert_eq!(tree.rect(c3), Rect::new(70, 17, 70, 24));
                assert!(tree.rect(c1).w >= Fixed::ZERO && tree.rect(c1).h >= Fixed::ZERO);
                assert!(
                    tree.rect(c2).w >= Fixed::from_int(20)
                        && tree.rect(c2).w <= Fixed::from_int(90)
                );
            }
        }
    }

    // 2. Large >64-child grow + shrink + compressible width computes with zero allocations.
    let mut big = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(300),
        height: Dimension::px(60),
        column_gap: Dimension::px(2),
        ..Default::default()
    });
    let root = big.root();
    let mut ids = Vec::with_capacity(72);
    for i in 0..72 {
        let child = big.add_child(
            root,
            LayoutStyle {
                width: if i % 3 == 0 {
                    Dimension::Auto
                } else {
                    Dimension::px(20)
                },
                height: Dimension::px(20),
                grow: if i % 5 == 0 {
                    Fixed::from_int(2)
                } else {
                    Fixed::ZERO
                },
                shrink: Fixed::ONE,
                min_width: if i % 7 == 0 {
                    Dimension::px(8)
                } else {
                    Dimension::Auto
                },
                max_width: if i % 6 == 0 {
                    Dimension::px(30)
                } else {
                    Dimension::Auto
                },
                ..Default::default()
            },
        );
        big.set_intrinsic_size(child, Fixed::from_int(40), Fixed::from_int(12));
        if i % 4 == 0 {
            big.set_clamp_auto_width(child, true);
        }
        ids.push(child);
    }
    big.prepare();
    let allocs = crate::test_support::tracked_allocations(|| {
        big.compute(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(300),
            Fixed::from_int(60),
        );
    });
    assert_eq!(allocs, 0);
    for &id in &ids {
        let r = big.rect(id);
        assert!(r.w >= Fixed::ZERO && r.h == Fixed::from_int(20));
    }
}

#[test]
fn snapshot_subtree_solve_matches_full_solve_with_and_without_safe_area_and_contour() {
    // 1. Plain subtree without SafeArea / FollowContour.
    let styles_vec = vec![
        (
            entity(1),
            LayoutStyle {
                direction: FlexDirection::Column,
                width: Dimension::px(200),
                height: Dimension::px(120),
                padding: Padding::all(8),
                ..Default::default()
            },
        ),
        (
            entity(2),
            LayoutStyle {
                direction: FlexDirection::Row,
                width: Dimension::px(160),
                height: Dimension::px(50),
                column_gap: Dimension::px(4),
                ..Default::default()
            },
        ),
        (
            entity(3),
            LayoutStyle {
                width: Dimension::px(40),
                height: Dimension::px(20),
                ..Default::default()
            },
        ),
        (
            entity(4),
            LayoutStyle {
                grow: Fixed::ONE,
                height: Dimension::px(20),
                ..Default::default()
            },
        ),
    ];
    let make_tree = || {
        let mut nodes = vec![
            SnapshotNode::new(entity(1), &styles_vec[0].1),
            SnapshotNode::new(entity(2), &styles_vec[1].1),
            SnapshotNode::new(entity(3), &styles_vec[2].1),
            SnapshotNode::new(entity(4), &styles_vec[3].1),
        ];
        nodes[0].first_child = 1;
        nodes[0].child_count = 1;
        nodes[1].first_child = 2;
        nodes[1].child_count = 2;
        nodes[2].first_child = 4;
        nodes[3].first_child = 4;
        SnapshotTree::from_nodes(nodes)
    };
    let styles = SliceStyles(styles_vec.clone());
    let mut full_tree = make_tree();
    let mut sub_tree = make_tree();
    compute_snapshot_layout(
        &mut full_tree,
        &styles,
        LayoutEnv::NONE,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(120),
    );
    let branch_rect = full_tree.node(1).rect;
    compute_snapshot_subtree(
        &mut sub_tree,
        1,
        &styles,
        LayoutEnv::NONE,
        branch_rect.x,
        branch_rect.y,
        branch_rect.w,
        branch_rect.h,
    );
    assert_eq!(sub_tree.node(1).rect, full_tree.node(1).rect);
    assert_eq!(sub_tree.node(2).rect, full_tree.node(2).rect);
    assert_eq!(sub_tree.node(3).rect, full_tree.node(3).rect);
    assert_eq!(sub_tree.node(0).rect, Rect::ZERO);

    // 2. Subtree inside a rounded display with SafeArea + FollowContour matches full-tree solve.
    let mut world = World::new();
    let e_root = world.spawn_empty();
    let e_branch = world.spawn_empty();
    let e_leaf = world.spawn_empty();
    world.insert(e_root, IgnoreSafeArea::all());
    world.insert(e_branch, FollowContour::new());
    world.insert_resource(SafeAreaSignal::new(SafeAreaInsets::uniform(
        Fixed::from_int(10),
    )));
    world.insert_resource(ScreenRadiusSignal::new(Fixed::from_int(40)));

    let contour_styles = SliceStyles(vec![
        (
            e_root,
            LayoutStyle {
                direction: FlexDirection::Column,
                width: Dimension::px(200),
                height: Dimension::px(200),
                ..Default::default()
            },
        ),
        (
            e_branch,
            LayoutStyle {
                direction: FlexDirection::Column,
                width: Dimension::FULL,
                height: Dimension::FULL,
                ..Default::default()
            },
        ),
        (
            e_leaf,
            LayoutStyle {
                width: Dimension::FULL,
                height: Dimension::px(20),
                ..Default::default()
            },
        ),
    ]);
    let make_contour_tree = || {
        let mut nodes = vec![
            SnapshotNode::new(e_root, &contour_styles.0[0].1),
            SnapshotNode::new(e_branch, &contour_styles.0[1].1),
            SnapshotNode::new(e_leaf, &contour_styles.0[2].1),
        ];
        nodes[0].first_child = 1;
        nodes[0].child_count = 1;
        nodes[1].first_child = 2;
        nodes[1].child_count = 1;
        nodes[2].first_child = 3;
        SnapshotTree::from_nodes(nodes)
    };
    let vp = Rect::new(0, 0, 200, 200);
    let mut full_c = make_contour_tree();
    let mut sub_c = make_contour_tree();
    let mut safe_full = SafeAreaTable::default();
    safe_full.prepare(&full_c, &world, 200, 200);
    compute_snapshot_layout(
        &mut full_c,
        &contour_styles,
        LayoutEnv::new(Some(&safe_full), vp),
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(200),
    );
    let mut safe_sub = SafeAreaTable::default();
    safe_sub.prepare(&sub_c, &world, 200, 200);
    let br = full_c.node(1).rect;
    compute_snapshot_subtree(
        &mut sub_c,
        1,
        &contour_styles,
        LayoutEnv::new(Some(&safe_sub), vp),
        br.x,
        br.y,
        br.w,
        br.h,
    );
    assert_eq!(sub_c.node(1).rect, full_c.node(1).rect);
    assert_eq!(sub_c.node(2).rect, full_c.node(2).rect);
    // Contour shrinks the top row horizontally relative to full 200px width.
    assert!(sub_c.node(2).rect.w < Fixed::from_int(200));
}

#[test]
fn percent_padding_and_gap_participate_in_static_measure() {
    // Container with static Px width (200) + 10% horizontal padding (20 + 20) + 5% column_gap (10)
    // and Auto height wrapping children:
    // Inner width = 200 - 40 = 160; two 80px items with 10px gap = 170 > 160 -> wraps to 2 rows!
    let mut root = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(300),
        height: Dimension::px(200),
        ..Default::default()
    });
    let r = root.root();
    let wrap = root.add_child(
        r,
        LayoutStyle {
            direction: FlexDirection::Row,
            wrap: FlexWrap::Wrap,
            width: Dimension::px(200),
            height: Dimension::Auto,
            padding: Padding::hv(Dimension::percent(10), Dimension::px(4)),
            column_gap: Dimension::percent(5),
            row_gap: Dimension::px(6),
            ..Default::default()
        },
    );
    for _ in 0..2 {
        root.add_child(
            wrap,
            LayoutStyle {
                width: Dimension::px(80),
                height: Dimension::px(20),
                ..Default::default()
            },
        );
    }
    let after = root.add_child(
        r,
        LayoutStyle {
            width: Dimension::px(100),
            height: Dimension::px(15),
            ..Default::default()
        },
    );
    root.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(300),
        Fixed::from_int(200),
    );
    // 2 rows * 20 + 6 row_gap + 4 top + 4 bottom = 54px.
    assert_eq!(root.rect(wrap), Rect::new(0, 0, 200, 54));
    assert_eq!(root.rect(after), Rect::new(0, 54, 100, 15));
}
