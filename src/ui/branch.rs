//! Retained roots for reactive `ui!` conditionals.

use alloc::vec::Vec;

use crate::ecs::{Entity, World};

use super::{Hidden, Parent};

pub(crate) struct CachedBranchVisibility {
    pub selected: bool,
}

#[doc(hidden)]
pub fn is_effectively_hidden(world: &World, entity: Entity) -> bool {
    is_authored_hidden(world, entity) || super::widgets::follow_bounds::hidden(world, entity)
}

pub(crate) fn is_authored_hidden(world: &World, entity: Entity) -> bool {
    world.has::<Hidden>(entity)
        || world
            .get::<CachedBranchVisibility>(entity)
            .is_some_and(|branch| !branch.selected)
}

/// Whether `entity` or any of its ancestors is hidden, so nothing of it is
/// drawn or hit.
pub fn is_hidden_in_tree(world: &World, mut entity: Entity) -> bool {
    loop {
        if is_effectively_hidden(world, entity) {
            return true;
        }
        let Some(parent) = world.get::<Parent>(entity) else {
            return false;
        };
        entity = parent.0;
    }
}

pub(crate) fn is_in_subtree(world: &World, root: Entity, entity: Entity) -> bool {
    subtree_membership(world, root)(entity)
}

pub(crate) fn subtree_membership(world: &World, root: Entity) -> impl Fn(Entity) -> bool + '_ {
    let parents = world.storage::<Parent>();
    let limit = world.live_entity_count();
    move |mut entity| {
        for _ in 0..=limit {
            if entity == root {
                return true;
            }
            let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
                return false;
            };
            entity = parent.0;
        }
        false
    }
}

/// Prepare all branch roots before the first selection. Branch bodies run once
/// while their parent is composed, including bodies that start out hidden.
#[doc(hidden)]
pub fn prepare(world: &mut World, parent: Entity, branches: &[Vec<Entity>]) {
    world.prepare_cached_branch_dirty(parent, branches);
    for roots in branches {
        for &root in roots {
            world.insert(root, CachedBranchVisibility { selected: false });
        }
    }
    for roots in branches {
        for &root in roots {
            world.clear_subtree_dirty(root);
        }
    }
}

/// Switch visibility without changing the parent-child list or rebuilding a
/// branch. Its entities, components, and nested widget state remain intact.
#[doc(hidden)]
pub fn select(
    world: &mut World,
    branches: &[Vec<Entity>],
    previous: Option<usize>,
    next: Option<usize>,
) {
    if previous == next {
        return;
    }
    if let Some(index) = previous {
        if let Some(roots) = branches.get(index) {
            for &root in roots {
                set_selected(world, root, false);
            }
        }
    }
    if let Some(index) = next {
        if let Some(roots) = branches.get(index) {
            for &root in roots {
                set_selected(world, root, true);
            }
        }
    }
    super::state::clear_hidden_interaction_states(world);
}

fn set_selected(world: &mut World, root: Entity, selected: bool) {
    let Some(branch) = world.get_mut::<CachedBranchVisibility>(root) else {
        return;
    };
    if branch.selected == selected {
        return;
    }
    if !selected {
        world.invalidate_subtree_paint(root);
    }
    world
        .get_mut::<CachedBranchVisibility>(root)
        .expect("cached branch root")
        .selected = selected;
    crate::input::event::hit_test::invalidate_hit_test_geometry(world);
    if selected {
        crate::ui::retained::wake_display(world, root);
        world.mark_subtree_dirty(root);
    } else {
        crate::anim::PropertyAnimationPool::snap_subtree(world, root);
        crate::input::event::retire_subtree_interaction(world, root);
        world.clear_subtree_dirty(root);
    }
    if let Some(parent) = world.get::<Parent>(root).map(|parent| parent.0) {
        world.invalidate(parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::event::scroll::ScrollOffset;
    use crate::render::texture::ColorFormat;
    use crate::surface::DisplayInfo;
    use crate::types::{Fixed, Rect};
    use crate::ui::Children;
    use crate::ui::dirty::{ExactDirtyRegions, PaintedCoverage};

    #[test]
    fn hiding_a_branch_snaps_the_descendants_to_their_authored_targets() {
        use crate::anim::{AnimSlot, AnimValue, PropertyAnimationPool, SNAPPY, with_transition};
        use crate::ui::Style;

        let mut world = World::new();
        let parent = world.spawn_empty();
        let root = world.spawn_empty();
        let child = world.spawn_empty();
        world.insert(parent, Children(alloc::vec![root]));
        world.insert(root, Parent(parent));
        world.insert(root, Children(alloc::vec![child]));
        world.insert(child, Parent(root));
        world.insert(child, Style::default());
        let branches = [alloc::vec![root]];
        prepare(&mut world, parent, &branches);
        select(&mut world, &branches, None, Some(0));
        with_transition(SNAPPY, || {
            PropertyAnimationPool::set_style_slot(
                &mut world,
                child,
                AnimSlot::BorderRadius,
                AnimValue::Fixed(20.into()),
            )
        });
        assert!(
            world
                .resource::<PropertyAnimationPool>()
                .unwrap()
                .has_tracks_for(child)
        );
        select(&mut world, &branches, Some(0), None);
        assert_eq!(
            world.get::<Style>(child).unwrap().border_radius,
            Fixed::from_int(20)
        );
        assert!(
            !world
                .resource::<PropertyAnimationPool>()
                .unwrap()
                .has_tracks_for(child)
        );
    }

    #[test]
    fn selection_does_not_remove_an_independent_hidden_gate() {
        let mut world = World::new();
        let parent = world.spawn_empty();
        let root = world.spawn_empty();
        world.insert(parent, Children(alloc::vec![root]));
        world.insert(root, Parent(parent));
        world.insert(root, Hidden);
        let branches = [alloc::vec![root]];
        prepare(&mut world, parent, &branches);

        select(&mut world, &branches, None, Some(0));
        assert!(world.has::<Hidden>(root));
        assert!(is_effectively_hidden(&world, root));
        select(&mut world, &branches, Some(0), None);
        select(&mut world, &branches, None, Some(0));
        assert!(world.has::<Hidden>(root));
        assert!(is_effectively_hidden(&world, root));
    }

    #[test]
    fn hiding_invalidates_painted_descendants_outside_the_root_rect() {
        let mut world = World::new();
        let parent = world.spawn_empty();
        let root = world.spawn_empty();
        let child = world.spawn_empty();
        world.insert(parent, Children(alloc::vec![root]));
        world.insert(root, Parent(parent));
        world.insert(root, Children(alloc::vec![child]));
        world.insert(child, Parent(root));
        let branches = [alloc::vec![root]];
        prepare(&mut world, parent, &branches);
        select(&mut world, &branches, None, Some(0));
        world.insert(
            root,
            PaintedCoverage(crate::ui::dirty::PaintCoverage::solid(Rect::new(
                0, 0, 10, 10,
            ))),
        );
        world.insert(
            child,
            PaintedCoverage(crate::ui::dirty::PaintCoverage::solid(Rect::new(
                25, 3, 5, 4,
            ))),
        );

        select(&mut world, &branches, Some(0), None);
        let mut rects = alloc::vec::Vec::new();
        world
            .resource_mut::<ExactDirtyRegions>()
            .unwrap()
            .prepare_into(&mut rects);
        assert_eq!(rects, [Rect::new(0, 0, 10, 10), Rect::new(25, 3, 5, 4)]);
    }

    #[test]
    fn hiding_inside_a_scroll_area_covers_shifted_old_pixels() {
        let mut world = World::new();
        world.insert_resource(DisplayInfo {
            width: 80,
            height: 40,
            scale: Fixed::ONE,
            format: ColorFormat::RGBA8888,
        });
        let parent = world.spawn_empty();
        let root = world.spawn_empty();
        world.insert(parent, Children(alloc::vec![root]));
        world.insert(
            parent,
            ScrollOffset {
                x: 0.into(),
                y: 12.into(),
            },
        );
        world.insert(root, Parent(parent));
        let branches = [alloc::vec![root]];
        prepare(&mut world, parent, &branches);
        select(&mut world, &branches, None, Some(0));
        world.insert(
            root,
            PaintedCoverage(crate::ui::dirty::PaintCoverage::solid(Rect::new(
                0, 0, 10, 10,
            ))),
        );

        select(&mut world, &branches, Some(0), None);
        let mut rects = alloc::vec::Vec::new();
        world
            .resource_mut::<ExactDirtyRegions>()
            .unwrap()
            .prepare_into(&mut rects);
        assert_eq!(rects, [Rect::new(0, 0, 10, 10)]);
    }
}
