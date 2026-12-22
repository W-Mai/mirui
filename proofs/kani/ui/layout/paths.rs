use core::mem::ManuallyDrop;

use super::{Entry, LayoutNode, LayoutPaths, find_mut};
use crate::ecs::Entity;
use crate::ui::layout::LayoutStyle;

fn entity(id: u32) -> Entity {
    Entity { id, generation: 0 }
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_layout_paths_prepare_enforces_sparse_budget() {
    let mut root = ManuallyDrop::new(LayoutNode::new(LayoutStyle::default()));
    root.entity = Some(entity(0));

    let want_root: bool = kani::any();
    let nodes: usize = kani::any();
    kani::assume(nodes <= 3);

    let mut paths = LayoutPaths {
        entries: alloc::vec::Vec::with_capacity(4),
        steps: alloc::vec::Vec::with_capacity(4),
        prepared: None,
        sparse: false,
    };
    paths.prepare(&root, nodes, [1, 2, 3], |e| want_root && e == entity(0));

    if let Some(selected) = paths.selected() {
        assert!(!paths.entries.is_empty());
        assert!(paths.entries.len() + paths.steps.len() < nodes);
        assert_eq!(selected.contains(entity(0)), want_root);
        assert!(!selected.contains(entity(1)));
    } else {
        assert!(paths.entries.is_empty());
        assert!(paths.steps.is_empty());
        assert!(!want_root || nodes <= 1);
    }
    // Cached preparation key prevents repeated rebuilds on identical keys.
    let Some(cached) = paths.prepared else {
        unreachable!("prepare always records the key");
    };
    assert!(cached[0] == 1 && cached[1] == 2 && cached[2] == 3);
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_layout_paths_node_mut_matches_dfs_and_rejects_stale() {
    let mut c0 = LayoutNode::new(LayoutStyle::default());
    c0.entity = Some(entity(1));
    let mut c1 = LayoutNode::new(LayoutStyle::default());
    c1.entity = Some(entity(2));

    let mut root = ManuallyDrop::new(LayoutNode::new(LayoutStyle::default()));
    root.entity = Some(entity(0));
    root.children = alloc::vec::Vec::with_capacity(2);
    root.children.push(c0);
    root.children.push(c1);

    let sparse: bool = kani::any();
    let cached_id: u32 = kani::any();
    kani::assume(cached_id < 3);
    let step_idx: usize = kani::any();
    kani::assume(step_idx < 3); // Includes out-of-bounds step 2 to prove panic-freedom.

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

    let fast = paths.node_mut(&mut root, probe).map(|n| n.entity);
    let slow = find_mut(&mut root, probe).map(|n| n.entity);

    // When the cached path points to the real slot (or cache misses / is non-sparse),
    // `node_mut` matches `find_mut` identically; when a cached path is stale/OOB,
    // `node_mut` safely returns `None` rather than panicking or returning the wrong entity.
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
