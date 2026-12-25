use super::*;

#[test]
fn native_planning_storage_has_bounded_layout_and_exits_with_the_tree() {
    assert_eq!(
        core::mem::size_of::<NativeAdmission>(),
        if core::mem::size_of::<usize>() == 8 {
            96
        } else {
            52
        }
    );
    let mut plan = TexturePlan::default();
    for trim in [false, true] {
        plan.admissions.try_reserve_exact(4).unwrap();
        for capture in 0..4 {
            plan.admissions.push(NativeAdmission {
                capture,
                plan: None,
                minimum: 4,
                baseline: TextureBaseline::AllocateCpu,
                selection: Selection::Undecided,
            });
        }
        if trim {
            plan.trim_memory();
        } else {
            plan.invalidate_structure();
        }
        assert_eq!(plan.admissions.capacity(), 0);
    }
    plan.admissions.try_reserve_exact(4).unwrap();
    let mut world = World::new();
    let root = world.spawn_empty();
    let mut root_node = crate::ui::layout::SnapshotNode::new(root, &LayoutStyle::default());
    root_node.first_child = 1;
    let tree = crate::ui::layout::SnapshotTree::from_nodes(alloc::vec![root_node]);
    plan.build(&world, &tree, &[root]);
    assert_eq!(plan.admissions.capacity(), 0);
}
