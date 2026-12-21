use super::*;
use crate::ecs::World;
use core::any::TypeId;

#[test]
fn color_flash_only_invalidates_at_counter_start_or_phase_change() {
    let mut world = World::new();
    let source = world.spawn_empty();
    world.insert(source, ColorFlash { frame: 0 });
    world.insert(source, Style::default());
    let style_type = TypeId::of::<Style>();
    world.watch_query_dependency_type(style_type);
    let system = animate_color_flash::system();
    for frame in 1..=180 {
        system.run_once(&mut world).unwrap();
        assert_eq!(world.get::<ColorFlash>(source).unwrap().frame, frame);
        let expected = match (frame / 60) % 3 {
            0 => Color::rgb(220, 60, 60),
            1 => Color::rgb(60, 200, 80),
            _ => Color::rgb(40, 140, 220),
        };
        assert_eq!(
            world.get::<Style>(source).unwrap().bg_color,
            Some(expected.into())
        );
        let mut changes = 0;
        world.drain_query_dependency_changes(|_, kind, _| {
            assert_eq!(kind, style_type.into());
            changes += 1;
        });
        assert_eq!(changes, usize::from(frame == 1 || frame % 60 == 0));
    }
    world.get_mut::<ColorFlash>(source).unwrap().frame = u32::MAX;
    for frame in 0..=2 {
        system.run_once(&mut world).unwrap();
        assert_eq!(world.get::<ColorFlash>(source).unwrap().frame, frame);
        assert_eq!(
            world.get::<Style>(source).unwrap().bg_color,
            Some(Color::rgb(220, 60, 60).into())
        );
        let mut changes = 0;
        world.drain_query_dependency_changes(|_, kind, _| {
            assert_eq!(kind, style_type.into());
            changes += 1;
        });
        assert_eq!(changes, usize::from(frame <= 1));
    }
}
