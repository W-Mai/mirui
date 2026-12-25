use core::mem::ManuallyDrop;

use super::{Entry, LayoutPaths, SnapshotTree, find_index};
use crate::ecs::Entity;
use crate::ui::layout::{LayoutStyle, SnapshotNode};

fn entity(id: u32) -> Entity {
    Entity { id, generation: 0 }
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_layout_paths_prepare_enforces_sparse_budget() {
    let mut nodes = alloc::vec::Vec::with_capacity(1);
    let mut root = SnapshotNode::new(entity(0), &LayoutStyle::default());
    root.first_child = 1;
    nodes.push(root);
    let tree = ManuallyDrop::new(SnapshotTree::from_nodes(nodes));

    let want_root: bool = kani::any();
    let node_count: usize = kani::any();
    kani::assume(node_count <= 3);

    let mut paths = LayoutPaths {
        entries: alloc::vec::Vec::with_capacity(4),
        steps: alloc::vec::Vec::with_capacity(4),
        prepared: None,
        sparse: false,
    };
    paths.prepare(&tree, node_count, [1, 2, 3], |e| {
        want_root && e == entity(0)
    });

    if let Some(selected) = paths.selected() {
        assert!(!paths.entries.is_empty());
        assert!(paths.entries.len() + paths.steps.len() < node_count);
        assert_eq!(selected.contains(entity(0)), want_root);
        assert!(!selected.contains(entity(1)));
    } else {
        assert!(paths.entries.is_empty());
        assert!(paths.steps.is_empty());
        assert!(!want_root || node_count <= 1);
    }
    let Some(cached) = paths.prepared else {
        unreachable!("prepare always records the key");
    };
    assert!(cached[0] == 1 && cached[1] == 2 && cached[2] == 3);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_layout_paths_node_index_matches_dfs_and_rejects_stale() {
    let style = LayoutStyle::default();
    let mut root = SnapshotNode::new(entity(0), &style);
    root.first_child = 1;
    root.child_count = 2;
    let mut c0 = SnapshotNode::new(entity(1), &style);
    c0.first_child = 3;
    let mut c1 = SnapshotNode::new(entity(2), &style);
    c1.first_child = 3;

    let mut nodes = alloc::vec::Vec::with_capacity(3);
    nodes.push(root);
    nodes.push(c0);
    nodes.push(c1);
    let tree = ManuallyDrop::new(SnapshotTree::from_nodes(nodes));

    let sparse: bool = kani::any();
    let cached_id: u32 = kani::any();
    kani::assume(cached_id < 3);
    let step_idx: usize = kani::any();
    kani::assume(step_idx < 3);

    let mut entries = alloc::vec::Vec::with_capacity(1);
    let mut steps = alloc::vec::Vec::with_capacity(1);
    if sparse {
        if cached_id == 0 {
            entries.push(Entry {
                entity: entity(0),
                steps: 0..0,
            });
        } else {
            steps.push(step_idx);
            entries.push(Entry {
                entity: entity(cached_id),
                steps: 0..1,
            });
        }
    }
    let paths = ManuallyDrop::new(LayoutPaths {
        entries,
        steps,
        prepared: Some([1, 2, 3]),
        sparse,
    });

    let probe_id: u32 = kani::any();
    kani::assume(probe_id < 4);
    let probe = entity(probe_id);

    let fast = paths.node_index(&tree, probe).map(|i| tree.node(i).entity);
    let slow = find_index(&tree, SnapshotTree::ROOT, probe).map(|i| tree.node(i).entity);

    let valid_cache = !sparse
        || probe_id != cached_id
        || cached_id == 0
        || (cached_id == 1 && step_idx == 0)
        || (cached_id == 2 && step_idx == 1);
    if valid_cache {
        assert_eq!(fast, slow);
    } else {
        assert_eq!(fast, None);
    }
}
