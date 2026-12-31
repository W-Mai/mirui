//! Conservative solve scope collected while refreshing prepared layout inputs.

use super::{LayoutFlags, LayoutStyle, Position, SnapshotNode, SnapshotTree, StyleLookup, solver};
use crate::{ecs::Entity, types::Dimension};

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) enum SolveScope {
    #[default]
    Unchanged,
    Leaf(Entity),
    Full,
}

impl SolveScope {
    pub(crate) fn observe(&mut self, node: &SnapshotNode, style: &LayoutStyle, was_absolute: bool) {
        *self = match *self {
            Self::Unchanged if was_absolute && eligible(node, style) => Self::Leaf(node.entity),
            _ => Self::Full,
        };
    }

    /// Uses the parent's already resolved padding rectangle, like the complete solver.
    pub(crate) fn apply(&self, tree: &mut SnapshotTree, styles: &impl StyleLookup) -> bool {
        match *self {
            Self::Unchanged => true,
            Self::Leaf(target) => solve_leaf(tree, styles, target),
            Self::Full => false,
        }
    }
}

fn eligible(node: &SnapshotNode, style: &LayoutStyle) -> bool {
    let size_known = |value: Dimension, intrinsic: Option<crate::types::Fixed>| {
        matches!(value, Dimension::Px(_) | Dimension::Percent(_)) || intrinsic.is_some()
    };
    let constraint_known = |value: Dimension, intrinsic: Option<crate::types::Fixed>| {
        value != Dimension::Content || intrinsic.is_some()
    };
    style.position == Position::Absolute
        && node.is_leaf()
        && !(node.flags.contains(LayoutFlags::CLAMP_AUTO_WIDTH) && style.width == Dimension::Auto)
        && size_known(style.width, node.intrinsic_width())
        && size_known(style.height, node.intrinsic_height())
        && constraint_known(style.min_width, node.intrinsic_width())
        && constraint_known(style.max_width, node.intrinsic_width())
        && constraint_known(style.min_height, node.intrinsic_height())
        && constraint_known(style.max_height, node.intrinsic_height())
}

fn solve_leaf(tree: &mut SnapshotTree, styles: &impl StyleLookup, target: Entity) -> bool {
    let Some(child_idx) = tree.node_index(target) else {
        return false;
    };
    let Some((parent_idx, _)) = tree.parent_of(child_idx) else {
        return false;
    };
    let parent = tree.node(parent_idx);
    let parent_rect = parent.padding_rect(styles.insets(parent.entity));
    let style = styles.style(target);
    let child = tree.node_mut(child_idx);
    if !eligible(child, &style) {
        return false;
    }
    solver::layout_absolute_snapshot_leaf(
        child,
        &style,
        styles.aspect_ratio(target),
        parent_rect.x,
        parent_rect.y,
        parent_rect.w,
        parent_rect.h,
    );
    true
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/layout/solve/tests.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/layout/solve.rs"]
mod kani_proofs;
