use alloc::vec::Vec;

use super::*;
use crate::ui::layout::{LayoutStyle, SnapshotNode, SnapshotTree};

fn flat_tree() -> SnapshotTree {
    let style = LayoutStyle::default();
    let mut nodes = Vec::with_capacity(65);
    let mut root = SnapshotNode::new(
        Entity {
            id: 0,
            generation: 0,
        },
        &style,
    );
    root.first_child = 1;
    root.child_count = 64;
    nodes.push(root);
    for id in 1..65 {
        let mut child = SnapshotNode::new(Entity { id, generation: 0 }, &style);
        child.first_child = 65;
        nodes.push(child);
    }
    SnapshotTree::from_nodes(nodes)
}

#[test]
fn sparse_paths_reuse_storage_and_revalidate_full_identity() {
    let mut tree = flat_tree();
    let target = tree.node(21).entity;
    let mut paths = LayoutPaths::default();
    paths.prepare(&tree, 65, [0; 3], |entity| entity == target);
    assert_eq!(paths.path(target), Some(&[20][..]));
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..32 {
                paths.prepare(&tree, 65, [0; 3], |_| panic!("unchanged demand"));
                let idx = paths.node_index(&tree, target).unwrap();
                assert_eq!(tree.node(idx).entity, target);
            }
        }),
        0
    );
    tree.nodes.swap(21, 22);
    tree.rebuild_indices();
    paths.invalidate();
    paths.prepare(&tree, 65, [0; 3], |entity| entity == target);
    assert_eq!(paths.path(target), Some(&[21][..]));
    tree.node_mut(22).entity.generation += 1;
    assert!(paths.node_index(&tree, target).is_none());
    paths.invalidate();
    paths.prepare(&tree, 65, [0; 3], |entity| entity == target);
    assert!(paths.path(target).is_none());
    assert_eq!(paths.entries.capacity(), 0);
    assert_eq!(paths.steps.capacity(), 0);
}

#[test]
fn dense_and_empty_choices_do_not_retry_until_invalidated() {
    let tree = flat_tree();
    let mut paths = LayoutPaths::default();
    paths.prepare(&tree, 65, [0; 3], |_| true);
    assert!(paths.selected().is_none());
    assert_eq!(paths.entries.capacity(), 0);
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            paths.prepare(&tree, 65, [0; 3], |_| panic!("dense choice was prepared"));
        }),
        0
    );
    paths.prepare(&tree, 65, [1, 0, 0], |_| false);
    paths.prepare(&tree, 65, [1, 0, 0], |_| {
        panic!("empty choice was prepared")
    });
    paths.release();
    paths.prepare(&tree, 65, [1, 0, 0], |entity| entity.id == 1);
    assert!(paths.selected().is_some());
}

#[test]
fn shared_prefixes_are_visited_once_and_capacity_shrinks_on_demand_change() {
    let style = LayoutStyle::default();
    let mut nodes = Vec::with_capacity(66);
    let mut root = SnapshotNode::new(
        Entity {
            id: 0,
            generation: 0,
        },
        &style,
    );
    root.first_child = 1;
    root.child_count = 1;
    nodes.push(root);
    let mut branch = SnapshotNode::new(
        Entity {
            id: 100,
            generation: 0,
        },
        &style,
    );
    branch.first_child = 2;
    branch.child_count = 64;
    nodes.push(branch);
    for id in 1..65 {
        let mut child = SnapshotNode::new(Entity { id, generation: 0 }, &style);
        child.first_child = 66;
        nodes.push(child);
    }
    let tree = SnapshotTree::from_nodes(nodes);

    let mut paths = LayoutPaths::default();
    paths.prepare(&tree, 66, [0; 3], |entity| entity.id < 16);
    let selection = paths.selected().unwrap();
    let children: Vec<_> = selection.children(0).collect();
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].0, 0);
    assert_eq!(children[0].1.children(1).count(), 15);
    paths.prepare(&tree, 66, [1, 0, 0], |entity| entity.id == 1);
    assert!(paths.entries.capacity() <= 4);
    assert!(paths.steps.capacity() <= 8);
    assert_eq!(
        paths.path(Entity {
            id: 1,
            generation: 0
        }),
        Some(&[0, 0][..])
    );
}
