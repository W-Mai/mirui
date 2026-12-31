use super::*;
use crate::app::App;
use crate::input::event::focus::FocusState;
use crate::input::event::input::{
    InputEvent, KEY_ESCAPE, KEY_RETURN, Key, PhysicalKey, PointerButton, PointerKind,
};
use crate::surface::CursorIcon;
use crate::ui::Hidden;
use crate::ui::widgets::popover::compute_placement;

const STATIC_OPTIONS: &[SelectOption] = &[
    SelectOption::new("PNG"),
    SelectOption::new("JPEG").disabled(),
    SelectOption::new("WebP"),
    SelectOption::new("MIRX"),
];

#[test]
fn select_keyboard_navigation_skips_disabled_and_commits() {
    let mut sel = Select::new(STATIC_OPTIONS);
    assert_eq!(sel.selected_label(), None);
    assert!(!sel.open);

    assert!(sel.open_menu());
    assert!(sel.open);
    assert_eq!(sel.highlighted, Some(0));

    assert_eq!(sel.move_highlight(1), Some(2));
    assert_eq!(sel.move_highlight(1), Some(3));
    assert_eq!(sel.move_highlight(1), Some(0));
    assert_eq!(sel.move_highlight(-1), Some(3));

    let (changed, closed) = sel.confirm_highlighted();
    assert!(closed);
    assert!(!sel.open);
    assert_eq!(
        changed,
        Some(Changed {
            index: 3,
            previous: None,
        })
    );
    assert_eq!(sel.selected_label(), Some("MIRX"));
}

#[test]
fn select_scroll_window_keeps_highlighted_visible() {
    let mut sel = Select::from_labels(["A", "B", "C", "D", "E"]).with_max_visible_items(2);
    sel.open_menu();
    assert_eq!(sel.scroll_offset, 0);
    sel.move_highlight(1);
    assert_eq!(sel.scroll_offset, 0);
    sel.move_highlight(1);
    assert_eq!(sel.scroll_offset, 1);
    sel.move_highlight(1);
    assert_eq!(sel.scroll_offset, 2);
    sel.move_highlight(1);
    assert_eq!(sel.scroll_offset, 3);
    sel.move_highlight(1);
    assert_eq!(sel.highlighted, Some(0));
    assert_eq!(sel.scroll_offset, 0);
}

#[derive(Default)]
struct SelectEventLog {
    changes: alloc::vec::Vec<Changed>,
    opens: usize,
    closes: usize,
}

#[crate::event]
fn on_select_changed(ev: event!(Changed), log: res!(mut SelectEventLog)) {
    log.changes.push(*ev);
}

#[crate::event]
fn on_select_opened(_ev: event!(Opened), log: res!(mut SelectEventLog)) {
    log.opens += 1;
}

#[crate::event]
fn on_select_closed(_ev: event!(Closed), log: res!(mut SelectEventLog)) {
    log.closes += 1;
}

#[test]
fn select_end_to_end_open_keyboard_select_cursor_and_escape_dismiss() {
    let mut app = App::headless(240, 160);
    app.world.insert_resource(SelectEventLog::default());
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root).spawn(
        Select::build(STATIC_OPTIONS)
            .selected(Some(0))
            .on_event(Select::Changed, on_select_changed::callback())
            .on_event(Select::Opened, on_select_opened::callback())
            .on_event(Select::Closed, on_select_closed::callback()),
    );
    app.render().unwrap();

    app.world.resource_mut::<FocusState>().unwrap().focused = Some(entity);
    app.send_input(InputEvent::from(Key {
        code: 0,
        physical: Some(PhysicalKey::ArrowDown),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(app.world.get::<Select>(entity).unwrap().open);
    assert_eq!(app.world.resource::<SelectEventLog>().unwrap().opens, 1);

    let popup = app
        .world
        .get::<SelectPopupLink>(entity)
        .and_then(|l| l.popup)
        .expect("popup spawned on open");
    assert!(!app.world.has::<Hidden>(popup));
    assert!(app.world.has::<Popover>(popup));

    // Enabled row 0 -> Pointer; disabled row 1 -> None.
    let pop_rect = app.world.get::<ComputedRect>(popup).unwrap().0;
    assert_eq!(
        resolve_select_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + Fixed::from_int(10),
                pop_rect.y + Fixed::from_int(10)
            ))
        ),
        Some(CursorIcon::Pointer)
    );
    assert_eq!(
        resolve_select_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + Fixed::from_int(10),
                pop_rect.y + Fixed::from_int(36)
            ))
        ),
        None
    );

    app.send_input(InputEvent::from(Key {
        code: 0,
        physical: Some(PhysicalKey::ArrowDown),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.send_input(InputEvent::from(Key {
        code: KEY_RETURN,
        physical: Some(PhysicalKey::Enter),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();

    let sel = app.world.get::<Select>(entity).unwrap();
    assert!(!sel.open);
    assert_eq!(sel.selected, Some(2));
    assert!(app.world.has::<Hidden>(popup));
    let log = app.world.resource::<SelectEventLog>().unwrap();
    assert_eq!(
        log.changes.as_slice(),
        &[Changed {
            index: 2,
            previous: Some(0),
        }]
    );
    assert_eq!(log.closes, 1);

    app.send_input(InputEvent::from(Key {
        code: KEY_RETURN,
        physical: Some(PhysicalKey::Enter),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    let popup_reused = app
        .world
        .get::<SelectPopupLink>(entity)
        .and_then(|l| l.popup)
        .unwrap();
    assert_eq!(popup_reused, popup);
    assert!(app.world.get::<Select>(entity).unwrap().open);

    app.send_input(InputEvent::from(Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(!app.world.get::<Select>(entity).unwrap().open);
    assert_eq!(app.world.get::<Select>(entity).unwrap().selected, Some(2));
}

#[test]
fn select_popover_flips_when_near_bottom_edge() {
    let viewport = Rect::new(0, 0, 200, 120);
    let anchor = Rect::new(10, 95, 140, 24);
    let (_, chosen) = compute_placement(
        anchor,
        Fixed::from_int(140),
        Fixed::from_int(80),
        viewport,
        Placement::BottomStart,
        Fixed::from_int(2),
        true,
        true,
    );
    assert_eq!(chosen, Placement::TopStart);
}

#[test]
fn select_tap_toggles_open_and_outside_click_dismisses() {
    let mut app = App::headless(240, 180);
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root)
        .spawn(Select::build(STATIC_OPTIONS).selected(Some(0)));
    app.render().unwrap();

    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    let cx = rect.x + rect.w / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: cx,
        y: cy,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: cx,
        y: cy,
    });
    app.render().unwrap();
    assert!(app.world.get::<Select>(entity).unwrap().open);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(230),
        y: Fixed::from_int(170),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(230),
        y: Fixed::from_int(170),
    });
    app.render().unwrap();
    assert!(!app.world.get::<Select>(entity).unwrap().open);
}

#[test]
fn open_select_popup_does_not_invalidate_on_idle_frames() {
    let mut app = App::headless(280, 200);
    let root = app.spawn_root().id();
    let entity = crate::ui::UiScope::new(&mut app.world, root).spawn(
        Select::build(STATIC_OPTIONS).style(Style {
            layout: LayoutStyle {
                position: Position::Absolute,
                left: Dimension::Px(Fixed::from_int(20)),
                top: Dimension::Px(Fixed::from_int(20)),
                width: Dimension::Px(Fixed::from_int(140)),
                height: Dimension::Px(Fixed::from_int(28)),
                ..LayoutStyle::default()
            },
            ..Style::default()
        }),
    );
    app.render().unwrap();
    app.world.get_mut::<Select>(entity).unwrap().open_menu();
    app.render().unwrap();
    app.render().unwrap();
    let popup = app
        .world
        .get::<SelectPopupLink>(entity)
        .and_then(|l| l.popup)
        .expect("popup spawned");
    let style_rev_before = app.world.component_revision::<Style>();
    let popover_rev_before = app.world.component_revision::<Popover>();
    app.step();
    assert_eq!(app.world.component_revision::<Style>(), style_rev_before);
    assert_eq!(
        app.world.component_revision::<Popover>(),
        popover_rev_before
    );
    assert!(!app.world.has::<crate::ui::dirty::Dirty>(popup));
}

#[test]
fn select_reactive_ui_dsl_updates_selection_and_open() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let selected = Signal::new(Some(0usize));
    let open = Signal::new(false);
    let mut app = App::headless(260, 180);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |cx| {
        let sel_s = selected.clone();
        let open_s = open.clone();
        ui! {
            Select (
                options: STATIC_OPTIONS,
                selected: ${ sel_s.get() },
                open: ${ open_s.get() },
                width: 140,
                height: 28
            )
        }
    });
    app.render().unwrap();
    assert_eq!(app.world.get::<Select>(entity).unwrap().selected, Some(0));
    assert!(!app.world.get::<Select>(entity).unwrap().open);

    selected.set(Some(1));
    open.set(true);
    app.render().unwrap();
    assert_eq!(app.world.get::<Select>(entity).unwrap().selected, Some(1));
    assert!(app.world.get::<Select>(entity).unwrap().open);
    let popup = app
        .world
        .get::<SelectPopupLink>(entity)
        .and_then(|l| l.popup)
        .expect("reactive open must materialize select popup");
    assert!(!app.world.has::<Hidden>(popup));

    open.set(false);
    app.render().unwrap();
    assert!(app.world.has::<Hidden>(popup));
}

#[test]
fn select_reactive_highlight_change_invalidates_open_popup_without_idle_churn() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let highlighted = Signal::new(Some(0usize));
    let mut app = App::headless(260, 180);
    let root = app.spawn_root().id();
    let entity = app.compose(root, |cx| {
        let hi = highlighted.clone();
        ui! {
            Select (
                options: STATIC_OPTIONS,
                open: true,
                highlighted: ${ hi.get() },
                width: 140,
                height: 28
            )
        }
    });
    app.render().unwrap();
    app.render().unwrap();
    let popup = app
        .world
        .get::<SelectPopupLink>(entity)
        .and_then(|l| l.popup)
        .expect("popup spawned");

    highlighted.set(Some(1));
    crate::ui::lifecycle::prepare(&mut app.world);
    assert!(
        app.world.has::<crate::ui::dirty::VisualDirty>(popup)
            || app.world.has::<crate::ui::dirty::Dirty>(popup),
        "reactive highlight update while Select popup is open must invalidate popup"
    );
    app.render().unwrap();
    app.step();
    assert!(!app.world.has::<crate::ui::dirty::VisualDirty>(popup));
    assert!(!app.world.has::<crate::ui::dirty::Dirty>(popup));
}
