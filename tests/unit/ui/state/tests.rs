use super::*;

#[test]
fn swap_marker_inserts_when_target_arrives() {
    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, InteractionFeedback);
    swap_markers(
        &mut world,
        Some(e),
        |s| matches!(s, InteractionState::Hovered),
        InteractionState::Hovered,
    );
    assert!(matches!(
        world.get::<InteractionState>(e),
        Some(InteractionState::Hovered)
    ));
}

#[test]
fn swap_marker_removes_when_target_leaves() {
    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, InteractionState::Hovered);
    swap_markers(
        &mut world,
        None,
        |s| matches!(s, InteractionState::Hovered),
        InteractionState::Hovered,
    );
    assert!(world.get::<InteractionState>(e).is_none());
}

#[test]
fn swap_marker_moves_when_target_changes() {
    let mut world = World::new();
    let a = world.spawn_empty();
    let b = world.spawn_empty();
    world.insert(b, InteractionFeedback);
    world.insert(a, InteractionState::Hovered);
    swap_markers(
        &mut world,
        Some(b),
        |s| matches!(s, InteractionState::Hovered),
        InteractionState::Hovered,
    );
    assert!(world.get::<InteractionState>(a).is_none());
    assert!(matches!(
        world.get::<InteractionState>(b),
        Some(InteractionState::Hovered)
    ));
}

#[test]
fn swap_marker_noop_when_target_unchanged() {
    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, InteractionFeedback);
    world.insert(e, InteractionState::Hovered);
    assert!(world.get::<crate::ui::dirty::Dirty>(e).is_none());
    swap_markers(
        &mut world,
        Some(e),
        |s| matches!(s, InteractionState::Hovered),
        InteractionState::Hovered,
    );
    assert!(world.get::<crate::ui::dirty::Dirty>(e).is_none());
}
