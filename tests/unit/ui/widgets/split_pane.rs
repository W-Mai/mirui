use super::*;

#[test]
fn resolve_split_partitions_and_clamps_across_axes_and_collapse() {
    let rect = Rect::new(
        Fixed::from_int(10),
        Fixed::from_int(20),
        Fixed::from_int(100),
        Fixed::from_int(50),
    );

    // Normal horizontal split with min clamping.
    let h = resolve_split(
        rect,
        SplitDirection::Horizontal,
        Fixed::from_f32(0.1),
        Fixed::from_int(30),
        Fixed::from_int(25),
        Fixed::from_int(4),
        true,
        true,
        false,
    );
    assert!(!h.collapsed);
    assert_eq!(h.first.w, Fixed::from_int(30));
    assert_eq!(h.handle.w, Fixed::from_int(4));
    assert_eq!(h.second.w, Fixed::from_int(66));
    assert_eq!(h.first.w + h.handle.w + h.second.w, rect.w);
    assert_eq!(h.handle.x, h.first.x + h.first.w);
    assert_eq!(h.second.x, h.handle.x + h.handle.w);

    // Overflowing minima proportionally shrink while preserving exact sum.
    let tight = resolve_split(
        rect,
        SplitDirection::Vertical,
        Fixed::from_f32(0.5),
        Fixed::from_int(60),
        Fixed::from_int(60),
        Fixed::from_int(2),
        true,
        true,
        true,
    );
    assert!(!tight.collapsed);
    assert_eq!(tight.first.h + tight.handle.h + tight.second.h, rect.h);
    assert_eq!(tight.first.h, Fixed::from_int(24));
    assert_eq!(tight.second.h, Fixed::from_int(24));

    // Single-visible pane collapses handle and fills full rect.
    let collapsed = resolve_split(
        rect,
        SplitDirection::Horizontal,
        Fixed::from_f32(0.5),
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        true,
        false,
        false,
    );
    assert!(collapsed.collapsed);
    assert_eq!(collapsed.first, rect);
    assert_eq!(collapsed.handle, Rect::ZERO);
    assert_eq!(collapsed.second, Rect::ZERO);
}

#[test]
fn split_pane_runtime_gates_is_split_pane_query() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    let other = world.spawn_empty();
    world.insert(entity, SplitPane::horizontal());

    // Without SplitPaneRuntime installed, type query returns false for DCE isolation.
    assert!(!is_split_pane(&world, entity));
    assert!(!is_split_pane(&world, other));

    // Once SplitPaneRuntime is installed, is_split_pane reports accurately.
    install_runtime(&mut world);
    assert!(is_split_pane(&world, entity));
    assert!(!is_split_pane(&world, other));
}
