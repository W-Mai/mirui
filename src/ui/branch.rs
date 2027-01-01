//! Retained roots for reactive `ui!` conditionals.

use alloc::vec::Vec;

use crate::anim::{ExitCompletion, begin_enter, begin_exit, is_exiting, is_exiting_for};
use crate::ecs::{Entity, World};

use super::{Hidden, Parent};

pub(crate) struct CachedBranchVisibility {
    pub selected: bool,
}

#[doc(hidden)]
pub fn is_effectively_hidden(world: &World, entity: Entity) -> bool {
    is_authored_hidden(world, entity)
        || super::widgets::follow_bounds::hidden(world, entity)
        || super::widgets::popover::hidden(world, entity)
}

pub(crate) fn is_authored_hidden(world: &World, entity: Entity) -> bool {
    world.has::<Hidden>(entity)
        || world
            .get::<CachedBranchVisibility>(entity)
            .is_some_and(|branch| !branch.selected)
}

/// Whether `entity` or any of its ancestors is authored hidden (`Hidden` or an
/// unselected reactive branch), ignoring dynamic layout-participant hiding such
/// as unresolved `FollowBounds` / `Popover` states.
pub(crate) fn is_authored_hidden_in_tree(world: &World, mut entity: Entity) -> bool {
    let hidden = world.storage::<Hidden>().filter(|s| !s.is_empty());
    let branch = world
        .storage::<CachedBranchVisibility>()
        .filter(|s| !s.is_empty());
    if hidden.is_none() && branch.is_none() {
        return false;
    }
    let parents = world.storage::<Parent>();
    loop {
        if hidden.is_some_and(|s| s.contains(entity))
            || branch
                .and_then(|s| s.get(entity))
                .is_some_and(|b| !b.selected)
        {
            return true;
        }
        let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
            return false;
        };
        entity = parent.0;
    }
}

type PopoverHiddenFn = fn(&World, Entity) -> bool;

/// Hoisted sparse-set handles for O(1)-per-hop visibility checks without
/// repeated `World::storage` hash lookups inside tree/ancestor walks.
pub(crate) struct VisibilityLookup<'a> {
    hidden: Option<&'a crate::ecs::SparseSet<Hidden>>,
    branch: Option<&'a crate::ecs::SparseSet<CachedBranchVisibility>>,
    follow_bounds: Option<&'a crate::ecs::SparseSet<super::widgets::FollowBounds>>,
    follow_state: Option<&'a crate::ecs::SparseSet<super::widgets::follow_bounds::FollowState>>,
    popover_hidden: Option<(&'a World, PopoverHiddenFn)>,
}

impl<'a> VisibilityLookup<'a> {
    #[inline]
    pub(crate) fn new(world: &'a World) -> Self {
        let hidden = world.storage::<Hidden>().filter(|s| !s.is_empty());
        let branch = world
            .storage::<CachedBranchVisibility>()
            .filter(|s| !s.is_empty());
        let follow_bounds = world
            .storage::<super::widgets::FollowBounds>()
            .filter(|s| !s.is_empty());
        let follow_state = if follow_bounds.is_some() {
            world
                .storage::<super::widgets::follow_bounds::FollowState>()
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        let popover_hidden = world
            .resource::<super::widgets::popover::PopoverRuntime>()
            .map(|rt| (world, rt.0.hidden));
        Self {
            hidden,
            branch,
            follow_bounds,
            follow_state,
            popover_hidden,
        }
    }

    #[inline(always)]
    pub(crate) fn is_effectively_hidden(&self, entity: Entity) -> bool {
        if self.hidden.is_some_and(|s| s.contains(entity)) {
            return true;
        }
        if self
            .branch
            .and_then(|s| s.get(entity))
            .is_some_and(|b| !b.selected)
        {
            return true;
        }
        if self.follow_bounds.is_some_and(|s| s.contains(entity))
            && self
                .follow_state
                .and_then(|s| s.get(entity))
                .is_some_and(super::widgets::follow_bounds::FollowState::is_hidden)
        {
            return true;
        }
        if let Some((world, popover_hidden)) = self.popover_hidden
            && popover_hidden(world, entity)
        {
            return true;
        }
        false
    }
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.hidden.is_none()
            && self.branch.is_none()
            && self.follow_bounds.is_none()
            && self.popover_hidden.is_none()
    }
}

/// Whether `entity` or any of its ancestors is hidden, so nothing of it is
/// drawn or hit.
pub fn is_hidden_in_tree(world: &World, mut entity: Entity) -> bool {
    let vis = VisibilityLookup::new(world);
    if vis.is_empty() {
        return false;
    }
    let parents = world.storage::<Parent>();
    loop {
        if vis.is_effectively_hidden(entity) {
            return true;
        }
        let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
            return false;
        };
        entity = parent.0;
    }
}

/// `is_hidden_in_tree` with pre-hoisted storage handles (one `VisibilityLookup`
/// and `Parent` sparse set for a whole walk instead of per-node `world.storage`
/// hash probes). Semantics identical to `is_hidden_in_tree`.
pub(crate) fn is_hidden_in_tree_with(
    lookup: &VisibilityLookup,
    parents: Option<&crate::ecs::SparseSet<Parent>>,
    mut entity: Entity,
) -> bool {
    if lookup.is_empty() {
        return false;
    }
    loop {
        if lookup.is_effectively_hidden(entity) {
            return true;
        }
        let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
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
    initial: bool,
) {
    if previous == next {
        return;
    }
    if let Some(index) = previous {
        if let Some(roots) = branches.get(index) {
            for &root in roots {
                set_selected(world, root, false, initial);
            }
        }
    }
    if let Some(index) = next {
        if let Some(roots) = branches.get(index) {
            for &root in roots {
                set_selected(world, root, true, initial);
            }
        }
    }
    super::state::clear_hidden_interaction_states(world);
}

fn set_selected(world: &mut World, root: Entity, selected: bool, initial: bool) {
    let was_exiting = is_exiting(world, root);
    let Some(branch) = world.get::<CachedBranchVisibility>(root) else {
        return;
    };
    let reentering =
        selected && was_exiting && is_exiting_for(world, root, ExitCompletion::HideBranch);
    if branch.selected == selected && !reentering && (selected || !was_exiting) {
        return;
    }
    if reentering {
        super::retained::wake_display(world, root);
        begin_enter(world, root);
        return;
    }
    if !selected {
        if !initial && !was_exiting && begin_exit(world, root, ExitCompletion::HideBranch) {
            return;
        }
        world.invalidate_subtree_paint(root);
        if was_exiting {
            crate::anim::finalize_exit(world, root);
        }
    }
    let Some(branch) = world.get_mut::<CachedBranchVisibility>(root) else {
        return;
    };
    branch.selected = selected;
    crate::input::event::hit_test::invalidate_hit_test_geometry(world);
    if selected {
        crate::ui::retained::wake_display(world, root);
        world.mark_subtree_dirty(root);
        if !initial && !was_exiting && !is_hidden_in_tree(world, root) {
            begin_enter(world, root);
        }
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
#[path = "../../tests/unit/ui/branch/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/ui/branch/presence_tests.rs"]
mod presence_tests;
