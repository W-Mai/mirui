use super::*;

#[test]
fn compute_placement_flips_and_clamps_within_viewport() {
    let viewport = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(200),
        Fixed::from_int(100),
    );
    // Anchor near bottom-right corner forces BottomStart to flip to TopStart and clamp X.
    let anchor = Rect::new(
        Fixed::from_int(170),
        Fixed::from_int(85),
        Fixed::from_int(20),
        Fixed::from_int(10),
    );
    let (pos, chosen) = compute_placement(
        anchor,
        Fixed::from_int(60),
        Fixed::from_int(30),
        viewport,
        Placement::BottomStart,
        Fixed::from_int(4),
        true,
        true,
    );
    assert_eq!(chosen, Placement::TopStart);
    assert!(pos.x >= viewport.x && pos.x + Fixed::from_int(60) <= viewport.w);
    assert!(pos.y >= viewport.y && pos.y + Fixed::from_int(30) <= viewport.h);
    assert_eq!(pos.x, Fixed::from_int(140));
    assert_eq!(pos.y, Fixed::from_int(51));

    // Disabled flip keeps requested placement while still clamping to viewport.
    let (clamped_pos, kept) = compute_placement(
        anchor,
        Fixed::from_int(60),
        Fixed::from_int(30),
        viewport,
        Placement::BottomStart,
        Fixed::from_int(4),
        false,
        true,
    );
    assert_eq!(kept, Placement::BottomStart);
    assert_eq!(clamped_pos.x, Fixed::from_int(140));
    assert_eq!(clamped_pos.y, Fixed::from_int(70));
}

#[test]
fn popover_runtime_gates_hidden_and_is_popover_queries() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Popover::at_point(Point::ZERO));
    world.insert(entity, PopoverState::default());

    // Without PopoverRuntime installed, lookups short-circuit without touching Popover storage.
    assert!(!is_popover(&world, entity));
    assert!(!hidden(&world, entity));
    assert!(!crate::ui::branch::is_hidden_in_tree(&world, entity));

    // Installing PopoverRuntime enables both direct and VisibilityLookup-backed queries.
    install_runtime(&mut world);
    assert!(is_popover(&world, entity));
    assert!(hidden(&world, entity));
    assert!(crate::ui::branch::is_hidden_in_tree(&world, entity));

    // Once resolved, the popover is visible while still identified as a popover.
    world.get_mut::<PopoverState>(entity).unwrap().resolved = Some(ResolvedPopover {
        local_pos: Point::ZERO,
        placement: Placement::BottomStart,
    });
    assert!(is_popover(&world, entity));
    assert!(!hidden(&world, entity));
    assert!(!crate::ui::branch::is_hidden_in_tree(&world, entity));
}
