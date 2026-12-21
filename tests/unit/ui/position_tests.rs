use super::*;
use crate::ui::dirty::Dirty;

#[test]
fn unchanged_position_does_not_invalidate_widget() {
    let mut world = crate::ecs::World::new();
    let entity = world.spawn_empty();
    let mut style = Style::default();
    style.layout.left = crate::types::Dimension::px(12);
    style.layout.top = crate::types::Dimension::px(24);
    world.insert(entity, style);

    set_position(&mut world, entity, 12, 24);

    assert!(!world.has::<Dirty>(entity));
}
