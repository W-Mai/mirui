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
fn popover_only_hidden_lookup_is_not_empty() {
    use crate::ui::widgets::popover::{Popover, PopoverState, install_runtime};

    let mut world = World::new();
    let parent = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(child, Parent(parent));
    install_runtime(&mut world);
    // Default PopoverState has no resolved placement, i.e. hidden. No
    // Hidden / branch / FollowBounds components exist in this world.
    world.insert(parent, Popover::at_entity(child));
    world.insert(parent, PopoverState::default());

    let vis = VisibilityLookup::new(&world);
    assert!(!vis.is_empty());
    assert!(is_hidden_in_tree_with(
        &vis,
        world.storage::<Parent>(),
        child
    ));
    assert!(is_hidden_in_tree(&world, child));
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
    world.insert_resource(DisplayInfo::new(80, 40, Fixed::ONE, ColorFormat::RGBA8888));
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
