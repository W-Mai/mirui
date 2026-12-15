use mirui::core::reactive::Signal;
use mirui::{
    prelude::*,
    ui::{
        ClassList, ComputedRect, Style, UiScope, Widget, layout::FlexDirection, property::prop,
        widgets::Button,
    },
};

#[component(default_style=StylePreset::EXPAND)]
#[derive(Default)]
struct Meter;
#[component(requires(Button))]
struct HasButton;
struct Plain;
impl Component for Plain {}
fn forward<T: Component>(cx: &mut UiScope<'_>, v: T) -> Entity {
    cx.spawn(v)
}
#[compose]
fn changing(active: Signal<bool>) -> Entity {
    ui! { Meter (id: "changing", style: ${if active.get(){style!(grow:0,min_height:17)}else{style!()}}) }
}
#[test]
fn construction_and_late_classes_preserve_field_ownership() {
    assert_eq!(core::mem::size_of::<Widget>(), 11);
    for k in 0..15 {
        let mut app = App::headless(120, 100);
        app.add_plugin(
            StyleSheetPlugin::new().class("small", style!(grow:0,min_height:9,padding:0)),
        );
        let root = app.spawn_root().direction(FlexDirection::Column).id();
        let active = Signal::new(true);
        app.compose(root, |cx| {
            let _ = ui! {View(height:20,shrink:0.0)};
        });
        let node = if k == 14 {
            app.compose(root, changing(active.clone()));
            app.world.find_by_id("changing").unwrap()
        } else {
            app.compose(root, |cx| match k {
                0 => ui! {Meter()},
                1 => cx.spawn(Meter),
                2 => forward(cx, Meter),
                3 => ui! {Meter(grow:0,min_height:0)},
                4 => ui! {Meter(style:style!(grow:0,min_height:17))},
                5 => ui! {Meter(style:Style::default())},
                6 => ui! {View()[Button::new()]},
                7 => cx.spawn(HasButton),
                8 => {
                    let e = ui! {View()};
                    cx.attach(e, Button::new());
                    e
                }
                9 => cx.spawn(Button::build()),
                10 => ui! {Button()},
                11 => cx.spawn(Button::new()),
                12 => cx.spawn((Plain, Meter)),
                13 => ui! {Meter(class:"")},
                _ => unreachable!(),
            })
        };
        for phase in 0..4 {
            if phase == 1 || phase == 3 {
                let class = if phase == 1 {
                    ClassList::from("small")
                } else {
                    ClassList::default()
                };
                app.world
                    .widget_mut(node)
                    .unwrap()
                    .set::<prop::Class>(class);
            }
            if phase == 2 {
                active.set(false);
            }
            app.step();
            app.step();
            let w = &app.world;
            let s = w.get::<Style>(node).unwrap();
            let h = w.get::<ComputedRect>(node).unwrap().0.h.to_int();
            let heights = match k {
                0..=2 | 12..=13 => [80, 9, 9, 80],
                3 | 5 => [0; 4],
                4 => [17; 4],
                6..=8 => [0, 9, 9, 0],
                9..=11 => [28, 9, 9, 28],
                14 => [17, 17, 9, 80],
                _ => unreachable!(),
            };
            assert_eq!(h, heights[phase], "case {k}, step {phase}");
            assert_eq!(
                s.layout.grow.to_int(),
                i32::from(h == 80),
                "case {k}, step {phase}"
            );
        }
    }
}

#[test]
fn conflicts_fail_before_allocating_or_evaluating_attachments() {
    use std::{
        cell::Cell,
        panic::{AssertUnwindSafe, catch_unwind},
    };
    type Alias = Meter;
    for case in 0..12 {
        let mut app = App::headless(120, 100);
        let root = app.spawn_root().id();
        let calls = Cell::new(0);
        let make = || -> Alias {
            calls.set(calls.get() + 1);
            Meter
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            app.compose(root, |cx| match case {
                0 => cx.spawn((Button::build(), (Button::new(), Plain))),
                1 => cx.spawn((Button::new(), Meter)),
                2 => cx.spawn((Style::default(), (Meter, Style::default()))),
                3 => cx.spawn((Button::build().style(style!(grow:1)), Style::default())),
                4 => cx.spawn((Button::build(), Button::build())),
                5 => ui! {Meter(id:"bad")[make()]},
                6 => ui! {View(style:style!(grow:1))[Style::default()]},
                7 => ui! {View()[Style::default(),Style::default()]},
                8 => cx.spawn(
                    Button::build()
                        .text_color(Color::rgb(255, 255, 255))
                        .bind_property::<prop::TextColor>(|| Color::rgb(0, 0, 0).into()),
                ),
                9 => cx.spawn(
                    mirui::ui::widgets::Text::build("x")
                        .bind_property::<prop::FontSize>(|| 12.into())
                        .font_size(9),
                ),
                10 => cx.spawn(
                    mirui::ui::widgets::TextInput::build()
                        .font_size(9)
                        .bind_property::<prop::FontSize>(|| 12.into()),
                ),
                11 => cx.spawn(
                    mirui::ui::widgets::Slider::build(0, 100)
                        .bind_property::<prop::SliderValue>(|| Fixed::ZERO)
                        .bind_property::<prop::SliderValue>(|| Fixed::ONE),
                ),
                _ => unreachable!(),
            })
        }));
        assert!(outcome.is_err(), "case {case}");
        assert_eq!(calls.get(), 0);
        assert!(app.world.find_by_id("bad").is_none());
        assert!(
            app.world
                .get::<mirui::ui::Children>(root)
                .unwrap()
                .0
                .is_empty()
        );
    }
}

#[test]
fn style_is_an_inline_input_and_direct_attributes_always_win() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let nodes = app.compose(root, |cx| {
        let ordinary = ui! {Meter(grow:2)[Style::default()]};
        let fixed = ui! {Meter(grow:2)};
        cx.attach(fixed, Style::default());
        assert!(cx.detach::<Style>(fixed).is_none());
        let full = cx.spawn(Button::build().style(Style::default()));
        let partial = cx.spawn((Meter, Button::build().style(style!(grow:2))));
        [ordinary, fixed, full, partial]
    });
    app.step();
    for (node, grow) in nodes.into_iter().zip([2, 2, 0, 2]) {
        assert_eq!(
            app.world.get::<Style>(node).unwrap().layout.grow.to_int(),
            grow
        );
    }
    assert_eq!(
        app.world.get::<Style>(nodes[2]).unwrap().layout.min_height,
        Dimension::Auto
    );
    assert_eq!(
        app.world.get::<Style>(nodes[3]).unwrap().layout.min_height,
        Dimension::px(28)
    );
}

#[test]
fn raw_component_bundles_do_not_create_ui_nodes() {
    let mut world = mirui::ecs::World::new();
    let e = world.spawn(Meter);
    assert!(!world.has::<Widget>(e));
    assert!(!world.has::<Style>(e));
}

#[test]
fn conditional_metrics_follow_the_original_button_and_current_height() {
    use mirui::ui::widgets::ButtonSize;
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let (owner, host) = app.compose(root, |cx| (cx.spawn(Button::new()), ui! {View()}));
    let min = |app: &App<_>, e| app.world.get::<Style>(e).unwrap().layout.min_height;
    app.compose(root, |cx| {
        cx.attach(owner, Button::new().with_size(ButtonSize::Compact));
        cx.attach(host, Button::new().with_size(ButtonSize::Compact));
    });
    assert_eq!(min(&app, owner), Dimension::px(20));
    assert_eq!(min(&app, host), Dimension::Auto);
    app.world
        .widget_mut(owner)
        .unwrap()
        .set::<prop::Height>(Dimension::px(12));
    assert_eq!(min(&app, owner), Dimension::Auto);
    app.world
        .widget_mut(owner)
        .unwrap()
        .set::<prop::Height>(Dimension::Auto);
    assert_eq!(min(&app, owner), Dimension::px(20));
    app.compose(root, |cx| {
        cx.detach::<Button>(owner);
    });
    assert_eq!(min(&app, owner), Dimension::Auto);
    app.compose(root, |cx| {
        cx.attach(owner, Button::new());
    });
    assert_eq!(min(&app, owner), Dimension::px(28));
}

#[test]
fn inferred_border_restores_after_class_removal() {
    let mut app = App::headless(120, 100);
    app.add_plugin(StyleSheetPlugin::new().class("rim", style!(border_width:4)));
    let root = app.spawn_root().id();
    let (inferred, direct) = app.compose(root, |cx| {
        (
            ui! {View(border_color:Color::rgb(0,0,0))},
            ui! {View(border_color:Color::rgb(0,0,0),border_width:0)},
        )
    });
    for (class, width) in [("rim", 4), ("", 1)] {
        for e in [inferred, direct] {
            app.world
                .widget_mut(e)
                .unwrap()
                .set::<prop::Class>(ClassList::from(class));
        }
        app.step();
        assert_eq!(
            app.world
                .get::<Style>(inferred)
                .unwrap()
                .border_width
                .to_int(),
            width
        );
        assert_eq!(
            app.world
                .get::<Style>(direct)
                .unwrap()
                .border_width
                .to_int(),
            0
        );
    }
}

#[test]
fn a_local_name_does_not_change_a_reserved_constructor() {
    struct Button;
    let _ = Button;
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let button = app.compose(root, |cx| ui! { Button("ok") });
    assert!(app.world.has::<mirui::ui::widgets::Button>(button));
}

#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;

#[test]
fn stable_default_styles_do_not_allocate_per_frame() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        for _ in 0..127 {
            cx.spawn(Meter);
        }
    });
    app.step();
    app.step();
    assert_eq!(
        tracking_allocator::tracked_allocations(|| app.compose(root, |_| ())),
        0
    );
    assert_eq!(
        tracking_allocator::tracked_requests(|| {
            for _ in 0..120 {
                app.step();
            }
        }),
        (0, 0)
    );
}
