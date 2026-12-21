use super::*;
use crate::core::reactive::flush_signal_dirty;
use crate::ecs::World;
use crate::input::event::gesture::GestureEvent;
use crate::ui::Children;
use crate::ui::widgets::text::Text;

fn label_text(world: &World, label: Entity) -> alloc::string::String {
    let t = world.get::<Text>(label).expect("label has Text");
    t.resolve(world.resource()).into_owned()
}

#[test]
fn computed_label_tracks_source() {
    let mut app = App::headless(360, 240);
    let parent = app.spawn_root().id();
    app.compose(parent, build_widgets());
    let world = &mut app.world;

    let col = world.get::<Children>(parent).unwrap().0[0];
    let label = world.get::<Children>(col).unwrap().0[0];
    let btn = world.get::<Children>(col).unwrap().0[1];

    assert_eq!(label_text(world, label), "n × n = 4");

    let tap = GestureEvent::Tap {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        target: btn,
    };
    {
        let decision = crate::__macro_support::dispatch_entity_gesture(world, &tap, 0).unwrap();
        crate::__macro_support::flush_entity_events(world).unwrap();
        assert_eq!(decision, crate::input::event::BubbleControl::Prevent);
    };
    flush_signal_dirty(world);
    assert_eq!(label_text(world, label), "n × n = 9");
}
