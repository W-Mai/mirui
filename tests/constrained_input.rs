use mirui::core::reactive::flush_signal_dirty;
use mirui::input::event::gesture::GestureEvent;
use mirui::prelude::*;
use mirui::types::Rect;
use mirui::ui::widgets::{Slider, TabBar, TabContent};
use mirui::ui::{ComputedRect, Hidden};

fn tap(world: &mut mirui::ecs::World, target: Entity, x: i32) {
    world.insert(target, ComputedRect(Rect::new(0, 0, 100, 20)));
    mirui::__macro_support::dispatch_entity_gesture(
        world,
        &GestureEvent::Tap {
            x: Fixed::from_int(x),
            y: Fixed::ZERO,
            target,
        },
        100,
    )
    .unwrap();
    mirui::__macro_support::flush_entity_events(world).unwrap();
}

#[test]
fn tap_takes_over_until_the_selection_binding_publishes_again() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let selected = Signal::new(4u8);
    let count = Signal::new(3u8);
    let (a, b) = (selected.clone(), count.clone());
    let bar = app.compose(root, |cx| ui! {TabBar(selected:$ a.get(),count:$ b.get())});
    app.step();
    assert_eq!(app.world.get::<TabBar>(bar).unwrap().selected, 2);
    tap(&mut app.world, bar, 40);
    assert_eq!(app.world.get::<TabBar>(bar).unwrap().selected, 1);
    count.set(6);
    flush_signal_dirty(&mut app.world);
    assert_eq!(app.world.get::<TabBar>(bar).unwrap().selected, 1);
    selected.set(5);
    flush_signal_dirty(&mut app.world);
    assert_eq!(app.world.get::<TabBar>(bar).unwrap().selected, 5);
}

#[test]
fn empty_bar_hides_every_page_and_recovers_the_requested_page() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let count = Signal::new(2u8);
    let n = count.clone();
    let selected = Signal::new(1u8);
    let (bar, first, second) = app.compose(root, |cx| {
        let bar = ui! {TabBar(count:$ n.get(),selected:$ selected.get())};
        let first = cx.spawn(TabContent {
            tab_bar: bar,
            index: 0,
        });
        let second = cx.spawn(TabContent {
            tab_bar: bar,
            index: 1,
        });
        (bar, first, second)
    });
    app.step();
    for total in [0, 2] {
        count.set(total);
        flush_signal_dirty(&mut app.world);
        assert_eq!(
            app.world.get::<TabBar>(bar).unwrap().selected,
            u8::from(total > 0)
        );
        assert!(app.world.has::<Hidden>(first));
        assert_eq!(app.world.has::<Hidden>(second), total == 0);
    }
}

#[test]
fn slider_tap_at_the_clamped_end_replaces_the_hidden_request() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let max = Signal::new(50);
    let n = max.clone();
    let request = Signal::new(80);
    let slider = app.compose(root, |cx| ui! {Slider(max:$ n.get(),value:$ request.get())});
    tap(&mut app.world, slider, 100);
    max.set(100);
    flush_signal_dirty(&mut app.world);
    assert_eq!(app.world.get::<Slider>(slider).unwrap().value.to_int(), 50);
}

#[test]
fn slider_ratio_round_trips_in_both_directions_and_collapses_at_equal_bounds() {
    for (a, b) in [(10, 30), (30, 10), (10, 10)] {
        let mut slider = Slider::new(Fixed::from_int(a), Fixed::from_int(b));
        let half = Fixed::ONE / Fixed::from_int(2);
        slider.set_ratio(half);
        assert_eq!(slider.ratio(), if a == b { Fixed::ZERO } else { half });
    }
}
