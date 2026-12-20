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
    is_authored_hidden(world, entity) || super::widgets::follow_bounds::hidden(world, entity)
}

pub(crate) fn is_authored_hidden(world: &World, entity: Entity) -> bool {
    world.has::<Hidden>(entity)
        || world
            .get::<CachedBranchVisibility>(entity)
            .is_some_and(|branch| !branch.selected)
}

/// Hoisted sparse-set handles for O(1)-per-hop visibility checks without
/// repeated `World::storage` hash lookups inside tree/ancestor walks.
pub(crate) struct VisibilityLookup<'a> {
    hidden: Option<&'a crate::ecs::SparseSet<Hidden>>,
    branch: Option<&'a crate::ecs::SparseSet<CachedBranchVisibility>>,
    follow_bounds: Option<&'a crate::ecs::SparseSet<super::widgets::FollowBounds>>,
    follow_state: Option<&'a crate::ecs::SparseSet<super::widgets::follow_bounds::FollowState>>,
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
        Self {
            hidden,
            branch,
            follow_bounds,
            follow_state,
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
        false
    }
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.hidden.is_none() && self.branch.is_none() && self.follow_bounds.is_none()
    }
}

/// Whether `entity` or any of its ancestors is hidden, so nothing of it is
/// drawn or hit.
pub fn is_hidden_in_tree(world: &World, mut entity: Entity) -> bool {
    let vis = VisibilityLookup::new(world);
    if vis.hidden.is_none() && vis.branch.is_none() && vis.follow_bounds.is_none() {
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
/// + Parent sparse set for a whole walk instead of per-node `world.storage`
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
        select(&mut world, &branches, None, Some(0), true);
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
        select(&mut world, &branches, Some(0), None, false);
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

        select(&mut world, &branches, None, Some(0), true);
        assert!(world.has::<Hidden>(root));
        assert!(is_effectively_hidden(&world, root));
        select(&mut world, &branches, Some(0), None, false);
        select(&mut world, &branches, None, Some(0), true);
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
        select(&mut world, &branches, None, Some(0), true);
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

        select(&mut world, &branches, Some(0), None, false);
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
        select(&mut world, &branches, None, Some(0), true);
        world.insert(
            root,
            PaintedCoverage(crate::ui::dirty::PaintCoverage::solid(Rect::new(
                0, 0, 10, 10,
            ))),
        );

        select(&mut world, &branches, Some(0), None, false);
        let mut rects = alloc::vec::Vec::new();
        world
            .resource_mut::<ExactDirtyRegions>()
            .unwrap()
            .prepare_into(&mut rects);
        assert_eq!(rects, [Rect::new(0, 0, 10, 10)]);
    }
}

#[cfg(test)]
mod presence_tests {
    use super::*;
    use crate::anim::{
        EntityPresence, PresencePhase, PropertyAnimationPool, TransformState, Transition, ease,
    };
    use crate::prelude::{App, Dimension, Fixed, FlexDirection, Position, Style};
    use crate::types::Viewport;
    use crate::ui::{
        ComputedRect, UiScope,
        property::{Property, prop::Visible},
    };

    const MOTION: Transition = Transition::tween(80, &ease::LINEAR);

    #[test]
    fn initially_empty_branch_enters_on_later_selection() {
        let mut world = World::new();
        let parent = world.spawn_empty();
        let child = world.spawn_empty();
        world.insert(child, Parent(parent));
        let branches = [alloc::vec![child]];
        let mut presence = EntityPresence::default();
        presence.upsert_ui(PresencePhase::Enter, MOTION.slide_px(0, 12));
        world.insert(child, presence);
        prepare(&mut world, parent, &branches);
        select(&mut world, &branches, None, None, true);
        assert!(!world.has::<TransformState>(child));
        select(&mut world, &branches, None, Some(0), false);
        assert_eq!(world.get::<TransformState>(child).unwrap().ty, 12);
        for _ in 0..8 {
            PropertyAnimationPool::advance(&mut world);
        }
        assert_eq!(world.get::<TransformState>(child).unwrap().ty, Fixed::ZERO);
    }

    #[test]
    fn cached_exit_pins_flex_flow_and_releases_layout_on_reentry_and_completion() {
        for direction in [
            FlexDirection::Row,
            FlexDirection::Column,
            FlexDirection::Stack,
        ] {
            let mut app = App::headless(160, 160);
            let parent = app.spawn_root().id();
            let world = &mut app.world;
            let parent_style = &mut world.get_mut::<Style>(parent).unwrap().layout;
            parent_style.direction = direction;
            parent_style.padding = crate::prelude::Padding::all(4);
            let mut style = Style::default();
            style.layout.width = Dimension::px(40);
            style.layout.height = Dimension::px(30);
            style.layout.min_width = Dimension::px(18);
            style.layout.min_height = Dimension::px(17);
            style.layout.max_width = Dimension::px(60);
            style.layout.max_height = Dimension::px(50);
            style.layout.grow = Fixed::ONE;
            style.layout.shrink = Fixed::from_int(2);
            let resting = style.layout;
            let mut layers = EntityPresence::default();
            layers.upsert_ui(PresencePhase::Enter, MOTION.slide_px(0, 16));
            layers.upsert_ui(PresencePhase::Exit, MOTION.slide_px(20, 0));
            let outgoing = UiScope::new(world, parent).spawn((style.clone(), layers));
            let incoming = UiScope::new(world, parent).spawn(style);
            let branches = [alloc::vec![outgoing], alloc::vec![incoming]];
            prepare(world, parent, &branches);
            select(world, &branches, None, Some(0), true);
            assert!(!world.has::<TransformState>(outgoing));
            let viewport = Viewport::new(160, 160, Fixed::ONE);
            crate::ui::render_system::try_update_layout(world, parent, &viewport).unwrap();
            let original = world.get::<ComputedRect>(outgoing).unwrap().0;
            select(world, &branches, Some(0), Some(1), false);
            assert!(is_exiting(world, outgoing));
            assert!(!is_effectively_hidden(world, outgoing));
            // An unchanged independent visibility binding cannot cancel the branch exit.
            Visible::apply_binding(world, outgoing, true, false);
            assert!(is_exiting(world, outgoing));
            let layout = world.get::<Style>(outgoing).unwrap().layout;
            if direction == FlexDirection::Stack {
                assert_eq!(layout.position, Position::Flex);
            } else {
                assert_eq!(layout.position, Position::Absolute);
                assert_eq!(layout.width, Dimension::Px(original.w));
                assert_eq!(layout.height, Dimension::Px(original.h));
                assert_eq!(layout.min_width, Dimension::Auto);
                assert_eq!(layout.max_height, Dimension::Auto);
                assert_eq!((layout.grow, layout.shrink), (Fixed::ZERO, Fixed::ZERO));
            }
            crate::ui::render_system::try_update_layout(world, parent, &viewport).unwrap();
            assert_eq!(world.get::<ComputedRect>(outgoing).unwrap().0, original);
            assert_eq!(world.get::<ComputedRect>(incoming).unwrap().0, original);

            PropertyAnimationPool::advance(world);
            let displayed = world.get::<TransformState>(outgoing).copied().unwrap();
            select(world, &branches, Some(1), Some(0), false);
            assert!(!is_exiting(world, outgoing));
            assert!(!is_effectively_hidden(world, outgoing));
            assert_eq!(
                world.get::<TransformState>(outgoing).copied(),
                Some(displayed)
            );
            assert_eq!(world.get::<Style>(outgoing).unwrap().layout, resting);

            select(world, &branches, Some(0), Some(1), false);
            for _ in 0..8 {
                PropertyAnimationPool::advance(world);
            }
            assert!(is_effectively_hidden(world, outgoing));
            assert!(!is_exiting(world, outgoing));
            assert_eq!(world.get::<Style>(outgoing).unwrap().layout, resting);
        }
    }
}
