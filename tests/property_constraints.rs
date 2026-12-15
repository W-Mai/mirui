use mirui::core::reactive::flush_signal_dirty;
use mirui::prelude::*;
use mirui::ui::property::prop;
use mirui::ui::widgets::{Slider, TabBar};

#[test]
fn all_slider_permutations_commit_the_same_requested_value() {
    macro_rules! check {
        ($a:ident, $b:ident, $c:ident, $($args:tt)*) => {{
            let mut app = App::headless(120, 100);
            let root = app.spawn_root().id();
            let phase = Signal::new(false);
            let ($a, $b, $c) = (phase.clone(), phase.clone(), phase.clone());
            let node = app.compose(root, |cx| ui! { Slider ($($args)*) });
            for (i, expected) in [(10,20,15), (30,40,35), (10,20,15)].into_iter().enumerate() {
                if i != 0 {
                    phase.set(i == 1);
                    flush_signal_dirty(&mut app.world);
                }
                let s = app.world.get::<Slider>(node).unwrap();
                assert_eq!((s.min.to_int(), s.max.to_int(), s.value.to_int()), expected, "{}", stringify!($($args)*));
            }
        }};
    }
    check!(a,b,c,value: $ if a.get() {35} else {15}, min: $ if b.get() {30} else {10}, max: $ if c.get() {40} else {20});
    check!(a,b,c,value: $ if a.get() {35} else {15}, max: $ if c.get() {40} else {20}, min: $ if b.get() {30} else {10});
    check!(a,b,c,min: $ if b.get() {30} else {10}, value: $ if a.get() {35} else {15}, max: $ if c.get() {40} else {20});
    check!(a,b,c,min: $ if b.get() {30} else {10}, max: $ if c.get() {40} else {20}, value: $ if a.get() {35} else {15});
    check!(a,b,c,max: $ if c.get() {40} else {20}, value: $ if a.get() {35} else {15}, min: $ if b.get() {30} else {10});
    check!(a,b,c,max: $ if c.get() {40} else {20}, min: $ if b.get() {30} else {10}, value: $ if a.get() {35} else {15});
}

#[test]
fn tab_selection_uses_the_final_count() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let phase = Signal::new(false);
    let (a, b) = (phase.clone(), phase.clone());
    let node = app.compose(root, |cx| {
        ui! {
            TabBar(selected: $ if a.get() {6u8} else {2u8}, count: $ if b.get() {7u8} else {4u8})
        }
    });
    for (i, expected) in [(4, 2), (7, 6), (4, 2)].into_iter().enumerate() {
        if i != 0 {
            phase.set(i == 1);
            flush_signal_dirty(&mut app.world);
        }
        let t = app.world.get::<TabBar>(node).unwrap();
        assert_eq!((t.count, t.selected), expected);
    }
}

#[test]
fn builder_keeps_binding_intent_until_an_explicit_write_even_if_equal() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let request = Signal::new(80);
    let bound = Signal::new(100);
    let (a, b) = (request.clone(), bound.clone());
    let node = app.compose(root, |cx| {
        cx.spawn(
            Slider::build(0, 1)
                .bind_property::<prop::SliderValue>(move || Fixed::from_int(a.get()))
                .bind_property::<prop::SliderMax>(move || Fixed::from_int(b.get())),
        )
    });
    let value = |app: &App<_>| app.world.get::<Slider>(node).unwrap().value.to_int();
    assert_eq!(value(&app), 80);
    for (max, expected) in [(50, 50), (100, 80), (50, 50)] {
        bound.set(max);
        flush_signal_dirty(&mut app.world);
        assert_eq!(value(&app), expected);
    }
    app.world
        .widget_mut(node)
        .unwrap()
        .set::<prop::SliderValue>(Fixed::from_int(50));
    bound.set(100);
    flush_signal_dirty(&mut app.world);
    assert_eq!(value(&app), 50);
    request.set(73);
    flush_signal_dirty(&mut app.world);
    assert_eq!(value(&app), 73);
}

#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;

#[derive(Default)]
#[component]
struct Gauge {
    #[property(layout, constrain = Self::limit(cap, level))]
    level: i32,
    #[property]
    cap: i32,
    #[property(constrain = Self::limit(cap, peak))]
    peak: i32,
}

impl Gauge {
    fn limit(cap: i32, requested: i32) -> i32 {
        requested.min(cap)
    }
}

#[test]
fn first_shared_update_reuses_capacity_for_all_mounted_bindings() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let bound = Signal::new(100);
    let nodes: [_; 8] = core::array::from_fn(|_| {
        let cap = bound.clone();
        app.compose(root, |cx| ui! { Gauge(level: 82, cap: $ cap.get()) })
    });
    let requests = tracking_allocator::tracked_requests(|| {
        bound.set(50);
        flush_signal_dirty(&mut app.world);
    });
    for node in nodes {
        assert_eq!(app.world.get::<Gauge>(node).unwrap().level, 50);
    }
    assert_eq!(requests, (0, 0));
}

#[test]
fn shared_input_preserves_only_bound_requests_with_no_steady_state_allocations() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let bound = Signal::new(100);
    let cap = bound.clone();
    let level = Signal::new(82);
    let node = app.compose(root, |cx| {
        ui! {
            Gauge(level: $ level.get(), peak: 94, cap: $ cap.get())
        }
    });
    let read = |app: &App<_>| {
        let gauge = app.world.get::<Gauge>(node).unwrap();
        (gauge.level, gauge.peak)
    };
    assert_eq!(read(&app), (82, 94));
    bound.set(50);
    flush_signal_dirty(&mut app.world);
    assert_eq!(read(&app), (50, 50));
    let calls = tracking_allocator::tracked_allocations(|| {
        for _ in 0..64 {
            bound.set(100);
            flush_signal_dirty(&mut app.world);
            assert_eq!(read(&app), (82, 50));
            bound.set(50);
            flush_signal_dirty(&mut app.world);
            assert_eq!(read(&app), (50, 50));
        }
    });
    assert_eq!(calls, 0);
}

#[test]
fn static_targets_and_late_bounds_normalize_before_returning() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let cap = Signal::new(50);
    let (plain, fixed, mixed) = app.compose(root, |cx| {
        let a = cx.spawn(Gauge {
            level: 90,
            cap: 20,
            peak: 0,
        });
        let b = ui! { Slider(value: 90, max: 20, min: 10) };
        let c = ui! { Slider(value: 31, max: $ cap.get(), min: 10) };
        (a, b, c)
    });
    assert_eq!(app.world.get::<Gauge>(plain).unwrap().level, 20);
    assert_eq!(app.world.get::<Slider>(fixed).unwrap().value.to_int(), 20);
    assert_eq!(app.world.get::<Slider>(mixed).unwrap().value.to_int(), 31);
}

#[test]
fn cached_branch_reveals_the_latest_group_without_replacing_the_node() {
    let mut app = App::headless(128, 64);
    let root = app.spawn_root().id();
    let visible = Signal::new(true);
    let cap = Signal::new(50);
    let request = Signal::new(80);
    let (open, limit, level) = (visible.clone(), cap.clone(), request.clone());
    app.compose(root, move |cx| {
        ui! {
            Column() {
                match ${ open.get() } {
                    true => { Slider(id:"cached",value:$ level.get(),max:$ limit.get()) }
                    false => { View() }
                }
            }
        }
    });
    app.step();
    let slider = app.find_by_id("cached").unwrap();
    assert_eq!(app.world.get::<Slider>(slider).unwrap().value.to_int(), 50);
    visible.set(false);
    app.step();
    assert!(app.world.is_alive(slider));
    request.set(75);
    cap.set(60);
    app.step();
    visible.set(true);
    app.step();
    assert_eq!(app.find_by_id("cached"), Some(slider));
    assert_eq!(app.world.get::<Slider>(slider).unwrap().value.to_int(), 60);
    cap.set(100);
    app.step();
    assert_eq!(app.world.get::<Slider>(slider).unwrap().value.to_int(), 75);
}

#[test]
fn queued_binding_cannot_write_through_retired_entity() {
    use mirui::ui::property::Property;
    let mut app = App::headless(128, 64);
    let root = app.spawn_root().id();
    let first = app.compose(root, |cx| cx.spawn(Slider::build(0, 100)));
    prop::SliderValue::apply_binding(&mut app.world, first, 90.into(), false);
    mirui::ui::despawn_subtree(&mut app.world, first);
    let next = app.compose(root, |cx| cx.spawn(Slider::build(0, 100).value(7)));
    flush_signal_dirty(&mut app.world);
    assert!(!app.world.is_alive(first));
    assert_eq!(app.world.get::<Slider>(next).unwrap().value.to_int(), 7);
    assert_eq!(mirui::__macro_support::property_checkpoint(&app.world), 0);
}

#[derive(Default)]
#[component]
struct Cascade {
    #[property(layout, constrain = Self::bounded(level, limit))]
    level: i32,
    #[property(constrain = Self::bounded(limit, cap))]
    limit: i32,
    #[property]
    cap: i32,
}

impl Cascade {
    fn bounded(request: i32, maximum: i32) -> i32 {
        request.min(maximum)
    }
}

#[test]
fn chained_constraints_restore_each_request_without_allocating_on_refresh() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let cap = Signal::new(35);
    let high = cap.clone();
    let level = Signal::new(90);
    let limit = Signal::new(70);
    let node = app.compose(root, |cx| {
        ui! {
            Cascade(level: $ level.get(), cap: $ high.get(), limit: $ limit.get())
        }
    });
    let read = |app: &App<_>| {
        let data = app.world.get::<Cascade>(node).unwrap();
        (data.level, data.limit)
    };
    assert_eq!(read(&app), (35, 35));
    let counts = tracking_allocator::tracked_requests(|| {
        for n in [95, 20, 95] {
            cap.set(n);
            flush_signal_dirty(&mut app.world);
            assert_eq!(read(&app), (70.min(n), 70.min(n)));
        }
    });
    assert_eq!(counts, (0, 0));
}
