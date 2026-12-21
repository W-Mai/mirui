use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirui::prelude::*;
use mirui::ui::{
    ClassList, ComputedRect, Style, Widget,
    layout::FlexDirection,
    property::prop,
    widgets::{Button, Column, Row, Scroll, Spacer, Stack, View},
};

#[test]
fn layout_builders_select_the_same_rules_without_inserting_a_marker() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let (panel, (row, stack, view, slot)) = app.compose(root, |cx| {
        cx.children(Column::build(), |cx| {
            let row = cx.spawn(Row::build());
            let stack = cx.spawn(Stack::build());
            let view = cx.spawn((View::build(), Button::new()));
            let slot = cx.spawn((Button::new(), Spacer::build()));
            (row, stack, view, slot)
        })
    });
    let style = |e| &app.world.get::<Style>(e).unwrap().layout;
    assert_eq!(style(panel).direction, FlexDirection::Column);
    assert_eq!(style(row).direction, FlexDirection::Row);
    assert_eq!(style(stack).direction, FlexDirection::Stack);
    assert_eq!(style(view).min_height, Dimension::Auto);
    assert_eq!(style(slot).grow, Fixed::ONE);
    assert!(app.world.has::<Widget>(slot));
    assert!(!app.world.has::<Spacer>(slot));
}

#[test]
fn a_spacer_restores_its_default_after_an_inline_binding_and_a_class() {
    let mut app = App::headless(120, 100);
    app.add_plugin(StyleSheetPlugin::new().class("small", style!(grow: 0, min_height: 9)));
    let root = app.spawn_root().direction(FlexDirection::Column).id();
    let active = Signal::new(true);
    let flag = active.clone();
    let slot = app.compose(root, |cx| {
        cx.spawn(View::build().style(style!(height: 20)));
        cx.spawn(Spacer::build().class("small").bind_style(move || {
            if flag.get() {
                style!(grow: 0, min_height: 17)
            } else {
                style!()
            }
        }))
    });
    for expected in [17, 9, 80] {
        if expected == 9 {
            active.set(false);
        }
        if expected == 80 {
            app.world
                .widget_mut(slot)
                .unwrap()
                .set::<prop::Class>(ClassList::default());
        }
        app.step();
        assert_eq!(
            app.world.get::<ComputedRect>(slot).unwrap().0.h.to_int(),
            expected
        );
    }
}

#[test]
fn scroll_container_completes_only_missing_data_after_all_attachments() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let initial = ScrollOffset {
        x: Fixed::ZERO,
        y: Fixed::from_int(12),
    };
    let [plain, before, after] = app.compose(root, |cx| {
        [
            cx.spawn(Scroll::build()),
            cx.spawn((ScrollConfig::default(), Scroll::build(), initial)),
            cx.spawn((
                Scroll::build().style(style!(clip_children: false)),
                ScrollConfig::default(),
                initial,
            )),
        ]
    });
    for e in [plain, before, after] {
        let s = app.world.get::<Style>(e).unwrap();
        assert_eq!(s.layout.grow, Fixed::ONE);
        assert_eq!(s.layout.direction, FlexDirection::Column);
        assert_eq!(s.clip_children, e != after);
        assert_eq!(
            app.world.get::<ScrollConfig>(e).unwrap().elastic,
            e != plain
        );
        assert_eq!(
            app.world.get::<ScrollOffset>(e).unwrap().y.to_int(),
            if e == plain { 0 } else { 12 }
        );
    }
}

#[event]
fn touched() {}

#[test]
fn layout_bindings_reserve_explicit_fields_and_install_input() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    let node = app.compose(root, |cx| {
        cx.spawn(
            Spacer::build()
                .bind_property::<prop::MinHeight>(|| Dimension::px(24))
                .style(style!(min_height: 8))
                .on_event(Tap::EVENT, touched::callback()),
        )
    });
    app.step();
    assert_eq!(
        app.world.get::<Style>(node).unwrap().layout.min_height,
        Dimension::px(24)
    );
    assert!(app.world.has::<mirui::ui::HitTarget>(node));
}
