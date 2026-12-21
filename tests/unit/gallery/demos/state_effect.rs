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
fn effect_counts_each_source_change() {
    let mut app = App::headless(360, 260);
    let parent = app.spawn_root().id();
    app.compose(parent, build_widgets());
    let world = &mut app.world;
    flush_signal_dirty(world);

    let col = world.get::<Children>(parent).unwrap().0[0];
    let runs_label = world.get::<Children>(col).unwrap().0[1];
    let btn = world.get::<Children>(col).unwrap().0[2];

    // effect ran once at creation
    assert_eq!(label_text(world, runs_label), "effect observed 1 updates");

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
    assert_eq!(label_text(world, runs_label), "effect observed 2 updates");
}
