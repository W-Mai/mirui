use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::types::{Fixed, Rect};
use crate::ui::layout::{
    LayoutEnv, LayoutStyle, Padding, ResolvedStyle, SnapshotNode, SnapshotTree, StyleLookup,
    compute_snapshot_layout,
};

struct MapStyles(Vec<(Entity, LayoutStyle)>);

impl MapStyles {
    fn set(&mut self, entity: Entity, style: LayoutStyle) {
        if let Some((_, slot)) = self.0.iter_mut().find(|(e, _)| *e == entity) {
            *slot = style;
        } else {
            self.0.push((entity, style));
        }
    }

    fn get(&self, entity: Entity) -> &LayoutStyle {
        &self.0.iter().find(|(e, _)| *e == entity).unwrap().1
    }

    fn get_mut(&mut self, entity: Entity) -> &mut LayoutStyle {
        &mut self.0.iter_mut().find(|(e, _)| *e == entity).unwrap().1
    }
}

impl StyleLookup for MapStyles {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        ResolvedStyle::Ref(self.get(entity))
    }
}

fn tree() -> (SnapshotTree, MapStyles, Entity, Entity) {
    let root_entity = Entity {
        id: 0,
        generation: 1,
    };
    let leaf_entity = Entity {
        id: 1,
        generation: 1,
    };
    let sib_entity = Entity {
        id: 2,
        generation: 1,
    };
    let root_style = LayoutStyle {
        width: Dimension::px(120),
        height: Dimension::px(90),
        padding: Padding::all(9),
        ..Default::default()
    };
    let leaf_style = LayoutStyle {
        width: Dimension::px(20),
        height: Dimension::px(10),
        position: Position::Absolute,
        ..Default::default()
    };
    let sib_style = LayoutStyle {
        width: Dimension::px(30),
        height: Dimension::px(20),
        ..Default::default()
    };

    let mut root = SnapshotNode::new(root_entity, &root_style);
    root.first_child = 1;
    root.child_count = 2;
    let mut leaf = SnapshotNode::new(leaf_entity, &leaf_style);
    leaf.first_child = 3;
    let mut sib = SnapshotNode::new(sib_entity, &sib_style);
    sib.first_child = 3;

    let mut styles = MapStyles(vec![
        (root_entity, root_style),
        (leaf_entity, leaf_style),
        (sib_entity, sib_style),
    ]);
    let mut tree = SnapshotTree::from_nodes(vec![root, leaf, sib]);
    compute_snapshot_layout(
        &mut tree,
        &styles,
        LayoutEnv::NONE,
        Fixed::ZERO,
        Fixed::ZERO,
        120.into(),
        90.into(),
    );
    let _ = &mut styles;
    (tree, styles, root_entity, leaf_entity)
}

#[test]
fn admitted_leaf_uses_the_complete_absolute_solver_without_allocating() {
    for width in [
        Dimension::px(7),
        Dimension::percent(50),
        Dimension::Content,
        Dimension::Auto,
    ] {
        for constraint in [
            Dimension::Auto,
            Dimension::px(15),
            Dimension::Content,
            Dimension::percent(25),
        ] {
            let (mut local, mut local_styles, _, leaf_entity) = tree();
            let (mut full, mut full_styles, _, _) = tree();
            for (t, styles) in [
                (&mut local, &mut local_styles),
                (&mut full, &mut full_styles),
            ] {
                let style = styles.get_mut(leaf_entity);
                style.width = width;
                style.min_width = constraint;
                style.max_height = Dimension::px(4);
                style.left = Dimension::percent(75);
                style.top = Dimension::px(-3);
                let next = *style;
                let leaf = t.node_mut(1);
                leaf.set_style(&next);
                leaf.set_intrinsic_width(Some(13.into()));
            }
            let mut scope = SolveScope::default();
            scope.observe(local.node(1), local_styles.get(leaf_entity), true);
            assert!(matches!(scope, SolveScope::Leaf(_)));
            assert_eq!(
                crate::test_support::tracked_allocations(|| {
                    assert!(scope.apply(&mut local, &local_styles));
                }),
                0
            );
            compute_snapshot_layout(
                &mut full,
                &full_styles,
                LayoutEnv::NONE,
                Fixed::ZERO,
                Fixed::ZERO,
                120.into(),
                90.into(),
            );
            assert_eq!(local.node(0).rect, full.node(0).rect);
            for idx in 0..local.len() as u32 {
                assert_eq!(local.node(idx).rect, full.node(idx).rect);
            }
            assert_eq!(
                local.node(1).rect.x,
                Fixed::from_int(90),
                "absolute position uses the border box, not padding"
            );
        }
    }
}

#[test]
fn uncertain_or_multiple_changes_never_downgrade_to_a_leaf() {
    let (mut root, mut styles, root_entity, leaf_entity) = tree();
    let mut scope = SolveScope::default();
    scope.observe(root.node(1), styles.get(leaf_entity), false);
    assert_eq!(scope, SolveScope::Full);
    scope.observe(root.node(1), styles.get(leaf_entity), true);
    assert_eq!(scope, SolveScope::Full);

    for missing in [Dimension::Auto, Dimension::Content] {
        styles.get_mut(leaf_entity).width = missing;
        let mut scope = SolveScope::default();
        scope.observe(root.node(1), styles.get(leaf_entity), true);
        assert_eq!(scope, SolveScope::Full);
    }

    styles.get_mut(leaf_entity).width = Dimension::px(20);
    styles.get_mut(leaf_entity).min_height = Dimension::Content;
    let mut scope = SolveScope::default();
    scope.observe(root.node(1), styles.get(leaf_entity), true);
    assert_eq!(scope, SolveScope::Full);

    styles.get_mut(leaf_entity).min_height = Dimension::Auto;
    let mut scope = SolveScope::default();
    scope.observe(root.node(1), styles.get(leaf_entity), true);
    scope.observe(root.node(1), styles.get(leaf_entity), true);
    assert_eq!(scope, SolveScope::Full);

    root.node_mut(1).entity.generation += 1;
    assert!(!SolveScope::Leaf(leaf_entity).apply(&mut root, &styles));
    assert!(!SolveScope::Leaf(root_entity).apply(&mut root, &styles));

    // Adding a child makes the node non-leaf so observe degrades to Full.
    root.node_mut(1).entity = leaf_entity;
    let grand = Entity {
        id: 3,
        generation: 1,
    };
    let grand_style = LayoutStyle::default();
    styles.set(grand, grand_style);
    root.node_mut(1).first_child = 3;
    root.node_mut(1).child_count = 1;
    root.nodes.push(SnapshotNode::new(grand, &grand_style));
    root.rebuild_indices();
    let mut scope = SolveScope::default();
    scope.observe(root.node(1), styles.get(leaf_entity), true);
    assert_eq!(scope, SolveScope::Full);
    assert_ne!(root.node(0).rect, Rect::ZERO);
}
