use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::ecs::Entity;
use crate::types::{Dimension, Fixed, Rect};
use crate::ui::layout::flex::compute_layout;
use crate::ui::layout::node::{
    AlignItems, FlexDirection, FlexWrap, JustifyContent, LayoutFlags, LayoutNode, LayoutStyle,
    Padding, Position,
};
use crate::ui::layout::snapshot_flex::{compute_snapshot_layout, compute_snapshot_subtree};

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

fn layout_node_to_snapshot(root: &LayoutNode) -> (SnapshotTree, SliceStyles) {
    let mut nodes: Vec<SnapshotNode> = Vec::new();
    let mut styles: Vec<(Entity, LayoutStyle)> = Vec::new();
    let mut queue: Vec<&LayoutNode> = Vec::new();

    let push_node = |src: &LayoutNode,
                     next_id: &mut u32,
                     nodes: &mut Vec<SnapshotNode>,
                     styles: &mut Vec<(Entity, LayoutStyle)>| {
        let e = entity(*next_id);
        *next_id += 1;
        let mut sn = SnapshotNode::new(e, &src.style);
        sn.set_intrinsic_width(src.intrinsic_width());
        sn.set_intrinsic_height_opt(src.intrinsic_height());
        sn.flags.set(
            LayoutFlags::SCROLLS_X,
            src.flags.contains(LayoutFlags::SCROLLS_X),
        );
        sn.flags.set(
            LayoutFlags::CLAMP_AUTO_WIDTH,
            src.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH),
        );
        nodes.push(sn);
        styles.push((e, src.style));
    };

    let mut next_id = 1u32;
    push_node(root, &mut next_id, &mut nodes, &mut styles);
    queue.push(root);

    let mut cursor = 0usize;
    while cursor < queue.len() {
        let parent = queue[cursor];
        let first_child = nodes.len() as u32;
        for child in &parent.children {
            push_node(child, &mut next_id, &mut nodes, &mut styles);
            queue.push(child);
        }
        let count = (nodes.len() as u32) - first_child;
        nodes[cursor].first_child = first_child;
        nodes[cursor].child_count = u16::try_from(count).unwrap();
        cursor += 1;
    }

    (SnapshotTree::from_nodes(nodes), SliceStyles(styles))
}

fn assert_parity(mut legacy: LayoutNode, x: Fixed, y: Fixed, avail_w: Fixed, avail_h: Fixed) {
    let (mut snap, styles) = layout_node_to_snapshot(&legacy);
    compute_layout(&mut legacy, x, y, avail_w, avail_h);
    compute_snapshot_layout(&mut snap, &styles, x, y, avail_w, avail_h);

    let mut dfs_legacy: Vec<&LayoutNode> = Vec::new();
    fn collect_dfs<'a>(node: &'a LayoutNode, out: &mut Vec<&'a LayoutNode>) {
        out.push(node);
        for c in &node.children {
            collect_dfs(c, out);
        }
    }
    collect_dfs(&legacy, &mut dfs_legacy);

    assert_eq!(snap.len(), dfs_legacy.len());
    assert_eq!(snap.dfs_to_node().len(), dfs_legacy.len());
    for (dfs_pos, expected) in dfs_legacy.iter().enumerate() {
        let idx = snap.node_at_dfs(dfs_pos).unwrap();
        let actual = snap.node(idx);
        assert_eq!(actual.rect, expected.rect, "rect mismatch at dfs {dfs_pos}");
        assert_eq!(
            actual.content_width(),
            expected.content_width(),
            "content_width mismatch at dfs {dfs_pos}"
        );
        assert_eq!(
            actual.content_height(),
            expected.content_height(),
            "content_height mismatch at dfs {dfs_pos}"
        );
    }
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

    let mutations: [(&str, fn(&mut LayoutStyle)); 20] = [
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
fn snapshot_layout_matches_compute_layout_across_flex_scenarios() {
    // 1. Row & Column with all justify/align combinations, padding, gaps, intrinsic sizes.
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
                let mut root = LayoutNode::new(LayoutStyle {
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
                let mut c1 = LayoutNode::new(LayoutStyle {
                    width: Dimension::px(40),
                    height: Dimension::px(20),
                    ..Default::default()
                });
                c1.set_intrinsic_size(Fixed::from_int(30), Fixed::from_int(14));
                let mut c2 = LayoutNode::new(LayoutStyle {
                    width: Dimension::Auto,
                    height: Dimension::Content,
                    grow: Fixed::ONE,
                    min_width: Dimension::px(20),
                    max_width: Dimension::px(90),
                    ..Default::default()
                });
                c2.set_intrinsic_size(Fixed::from_int(35), Fixed::from_int(26));
                let c3 = LayoutNode::new(LayoutStyle {
                    position: Position::Absolute,
                    left: Dimension::percent(25),
                    top: Dimension::px(12),
                    width: Dimension::percent(40),
                    height: Dimension::px(24),
                    max_width: Dimension::px(70),
                    ..Default::default()
                });
                root.add_child(c1);
                root.add_child(c2);
                root.add_child(c3);
                assert_parity(
                    root,
                    Fixed::from_int(10),
                    Fixed::from_int(5),
                    Fixed::from_int(240),
                    Fixed::from_int(160),
                );
            }
        }
    }

    // 2. FlexWrap multi-pass (Row and Column).
    for direction in [FlexDirection::Row, FlexDirection::Column] {
        let mut root = LayoutNode::new(LayoutStyle {
            direction,
            wrap: FlexWrap::Wrap,
            width: Dimension::px(120),
            height: Dimension::Auto,
            padding: Padding::all(6),
            row_gap: Dimension::px(4),
            column_gap: Dimension::px(6),
            ..Default::default()
        });
        for i in 0..9 {
            let mut item = LayoutNode::new(LayoutStyle {
                width: Dimension::px(32 + (i % 3) * 14),
                height: Dimension::px(18 + (i % 2) * 8),
                grow: if i % 4 == 0 { Fixed::ONE } else { Fixed::ZERO },
                ..Default::default()
            });
            item.set_intrinsic_size(Fixed::from_int(28), Fixed::from_int(16));
            root.add_child(item);
        }
        assert_parity(
            root,
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(120),
            Fixed::from_int(200),
        );
    }

    // 3. Large >64-child grow + shrink + compressible width + SCROLLS_X container.
    let mut big = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(300),
        height: Dimension::px(60),
        column_gap: Dimension::px(2),
        ..Default::default()
    });
    for i in 0..72 {
        let mut child = LayoutNode::new(LayoutStyle {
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
        });
        child.set_intrinsic_size(Fixed::from_int(40), Fixed::from_int(12));
        if i % 4 == 0 {
            child.flags.set(LayoutFlags::CLAMP_AUTO_WIDTH, true);
        }
        big.add_child(child);
    }
    assert_parity(
        big,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(300),
        Fixed::from_int(60),
    );

    // 4. Nested SCROLLS_X container with overflowing children.
    let mut scroller = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(80),
        height: Dimension::px(40),
        ..Default::default()
    });
    scroller.flags.set(LayoutFlags::SCROLLS_X, true);
    for _ in 0..4 {
        scroller.add_child(LayoutNode::new(LayoutStyle {
            width: Dimension::px(50),
            height: Dimension::px(30),
            shrink: Fixed::ONE,
            ..Default::default()
        }));
    }
    assert_parity(
        scroller,
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(80),
        Fixed::from_int(40),
    );
}

#[test]
fn snapshot_subtree_solve_matches_full_solve() {
    let mut root = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(200),
        height: Dimension::px(120),
        padding: Padding::all(8),
        ..Default::default()
    });
    let mut branch = LayoutNode::new(LayoutStyle {
        direction: FlexDirection::Row,
        width: Dimension::px(160),
        height: Dimension::px(50),
        column_gap: Dimension::px(4),
        ..Default::default()
    });
    branch.add_child(LayoutNode::new(LayoutStyle {
        width: Dimension::px(40),
        height: Dimension::px(20),
        ..Default::default()
    }));
    branch.add_child(LayoutNode::new(LayoutStyle {
        grow: Fixed::ONE,
        height: Dimension::px(20),
        ..Default::default()
    }));
    root.add_child(branch);

    let (mut full_tree, styles) = layout_node_to_snapshot(&root);
    let (mut sub_tree, _) = layout_node_to_snapshot(&root);

    compute_snapshot_layout(
        &mut full_tree,
        &styles,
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
        branch_rect.x,
        branch_rect.y,
        branch_rect.w,
        branch_rect.h,
    );
    assert_eq!(sub_tree.node(1).rect, full_tree.node(1).rect);
    assert_eq!(sub_tree.node(2).rect, full_tree.node(2).rect);
    assert_eq!(sub_tree.node(3).rect, full_tree.node(3).rect);
    assert_eq!(sub_tree.node(0).rect, Rect::ZERO);
}
