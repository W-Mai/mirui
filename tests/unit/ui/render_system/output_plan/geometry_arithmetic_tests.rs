use super::*;

#[test]
fn local_node_bounds_do_not_retain_or_double_add_layout_coordinates() {
    let rect = Rect::new(6_000_000, 6_000_000, 8, 8);
    let origin = Point::new(rect.x, rect.y);
    assert_eq!(geometry_translate(rect, origin, origin), Ok(rect));
    assert_eq!(
        geometry_translate(rect, origin, Point::ZERO),
        Ok(Rect::new(0, 0, 8, 8))
    );
    let mut plan = TexturePlan::default();
    plan.nodes.push(NodeGeometry {
        subtree_end: 1,
        extra: Some(geometry_translate(rect, origin, Point::ZERO).unwrap()),
        capture: None,
        workspace_bytes: 0,
        measurement_valid: false,
    });
    plan.geometry_valid = true;
    assert_eq!(
        core::mem::size_of::<NodeGeometry>(),
        if core::mem::size_of::<usize>() == 8 {
            56
        } else {
            40
        }
    );
    assert_eq!(plan.local_paint_bounds(0, rect), Some(rect));
    assert_eq!(
        plan.local_paint_bounds(0, Rect::new(0, 0, 8, 8)),
        Some(Rect::new(0, 0, 8, 8))
    );
    assert_eq!(
        plan.local_paint_bounds(0, Rect::new(12, -4, 8, 8)),
        Some(Rect::new(12, -4, 8, 8))
    );
}

#[test]
fn unrepresentable_footprints_are_rejected_before_rect_arithmetic() {
    assert!(geometry_translate(Rect::new(Fixed::MAX, 0, 1, 1), Point::ZERO, Point::ZERO).is_err());
    assert!(
        geometry_translate(
            Rect::new(-6_000_000, 0, 1, 1),
            Point::new(6_000_000, 0),
            Point::ZERO,
        )
        .is_err()
    );
    assert!(
        geometry_union(
            Rect::new(-6_000_000, 0, 1, 1),
            Rect::new(6_000_000, 0, 1, 1),
        )
        .is_err()
    );
    assert_eq!(
        geometry_union(Rect::new(-4, -2, 8, 4), Rect::new(2, 1, 4, 3)),
        Ok(Rect::new(-4, -2, 10, 6))
    );
    let mut plan = TexturePlan::default();
    plan.nodes.push(NodeGeometry {
        subtree_end: 1,
        extra: Some(Rect::new(0, 0, 1, 1)),
        capture: None,
        workspace_bytes: 0,
        measurement_valid: false,
    });
    assert!(
        plan.local_paint_bounds(0, Rect::new(Fixed::MAX, 0, 1, 1))
            .is_none()
    );
}

#[test]
fn invalid_capture_geometry_is_missing_and_preserves_preorder_progress() {
    let mut world = World::new();
    let root = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(root, crate::ui::OffscreenRender::new());
    let mut root_node = crate::ui::layout::SnapshotNode::new(root, &LayoutStyle::default());
    root_node.rect = Rect::new(-6_000_000, 0, 1, 1);
    root_node.first_child = 1;
    root_node.child_count = 1;
    let mut child_node = crate::ui::layout::SnapshotNode::new(child, &LayoutStyle::default());
    child_node.rect = Rect::new(6_000_000, 0, 1, 1);
    child_node.first_child = 2;
    let mut tree = crate::ui::layout::SnapshotTree::from_nodes(alloc::vec![root_node, child_node]);
    let entities = [root, child];
    let mut plan = TexturePlan::default();
    plan.build(&world, &tree, &entities);
    let mut index = 0;
    assert!(
        plan.measure_tree(
            &world,
            &tree,
            crate::ui::layout::SnapshotTree::ROOT,
            &entities,
            &mut index,
            Some(0),
            Transform::IDENTITY,
            Transform3D::IDENTITY,
            Point::ZERO,
            None,
            Fixed::ONE,
        )
        .is_err()
    );
    assert_eq!(index, entities.len());
    plan.measure(&world, &tree, &entities, Fixed::ONE);
    assert!(matches!(plan.captures[0].state, CaptureState::Missing));
    assert_eq!((plan.captures[0].key.w, plan.captures[0].key.h), (0, 0));

    let node_capacity = plan.nodes.capacity();
    tree.nodes.truncate(1);
    tree.nodes[0].child_count = 0;
    tree.nodes[0].rect = Rect::new(Fixed::MAX - Fixed::ONE, 0, 1, 1);
    tree.rebuild_indices();
    world.insert(root, crate::ui::OffscreenRender::with_scale(Fixed::ONE / 8));
    plan.measure(&world, &tree, &entities[..1], Fixed::ONE);
    assert!(matches!(plan.captures[0].state, CaptureState::Missing));
    assert_eq!((plan.captures[0].key.w, plan.captures[0].key.h), (0, 0));
    assert_eq!(plan.nodes.capacity(), node_capacity);
}
