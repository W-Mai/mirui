use super::*;
use crate::app::App;
use crate::input::event::input::{
    InputEvent, KEY_ESCAPE, KEY_RETURN, Key, PhysicalKey, PointerButton, PointerKind,
};
use crate::surface::CursorIcon;
use crate::ui::Hidden;
use crate::ui::widgets::builtin::View;

const MENU_ITEMS: &[ContextMenuItem] = &[
    ContextMenuItem::action_with_shortcut(10, "Rename", "F2"),
    ContextMenuItem::divider(),
    ContextMenuItem::action(20, "Locked Action").disabled(),
    ContextMenuItem::action_with_shortcut(30, "Delete", "Del"),
];

#[test]
fn context_menu_keyboard_skips_dividers_and_disabled_items() {
    let mut menu = ContextMenu::new(MENU_ITEMS);
    assert!(menu.open_at(Point::new(40, 50)));
    assert_eq!(menu.highlighted, Some(0));

    assert_eq!(menu.move_highlight(1), Some(3));
    assert_eq!(menu.move_highlight(1), Some(0));
    assert_eq!(menu.move_highlight(-1), Some(3));

    let selected = menu.activate_highlighted().unwrap();
    assert_eq!(selected, ItemSelected { id: 30, index: 3 });
    assert!(!menu.open);
}

#[derive(Default)]
struct MenuLog {
    selected: alloc::vec::Vec<ItemSelected>,
    opened_at: alloc::vec::Vec<Point>,
    closed: usize,
}

struct MenuTargetRes(Entity);

#[crate::event]
fn on_open_via_commands(
    _ev: event!(Tap),
    target: res!(MenuTargetRes),
    commands: commands!(),
) -> bool {
    commands.open_context_menu(target.0, Point::new(80, 60));
    true
}

#[crate::event]
fn on_close_via_commands(
    ev: event!(Key),
    target: res!(MenuTargetRes),
    commands: commands!(),
) -> bool {
    if ev.pressed && ev.code == u32::from(b'c') {
        commands.close_context_menu(target.0);
        return true;
    }
    false
}

#[crate::event]
fn on_menu_selected(ev: event!(ItemSelected), log: res!(mut MenuLog)) {
    log.selected.push(*ev);
}

#[crate::event]
fn on_menu_opened(ev: event!(Opened), log: res!(mut MenuLog)) {
    log.opened_at.push(ev.point);
}

#[crate::event]
fn on_menu_closed(_ev: event!(Closed), log: res!(mut MenuLog)) {
    log.closed += 1;
}

#[test]
fn context_menu_secondary_click_on_plain_view_cursor_and_deferred_commands() {
    let mut app = App::headless(300, 200);
    app.world.insert_resource(MenuLog::default());
    let root = app.spawn_root().id();
    // Plain View with attached ContextMenu component (tests hit_test.rs registration too!).
    let target = crate::ui::UiScope::new(&mut app.world, root).spawn((
        View::build()
            .on_event(ContextMenu::ItemSelected, on_menu_selected::callback())
            .on_event(ContextMenu::Opened, on_menu_opened::callback())
            .on_event(ContextMenu::Closed, on_menu_closed::callback())
            .on_event(Key::EVENT, on_close_via_commands::callback())
            .style(Style::absolute_at(Rect::new(10, 10, 120, 80))),
        ContextMenu::new(MENU_ITEMS),
    ));
    app.world.insert_resource(MenuTargetRes(target));
    let _open_btn = crate::ui::UiScope::new(&mut app.world, root).spawn(
        crate::ui::widgets::Button::build()
            .on_event(Tap::EVENT, on_open_via_commands::callback())
            .style(Style::absolute_at(Rect::new(150, 10, 60, 28))),
    );
    app.render().unwrap();

    // Right-click (Secondary button) on target opens menu anchored at pointer point.
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Secondary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(40),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Secondary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(40),
    });
    app.render().unwrap();

    let menu = app.world.get::<ContextMenu>(target).unwrap();
    assert!(menu.open);
    assert_eq!(menu.anchor_point, Point::new(50, 40));
    let popup = app
        .world
        .get::<ContextMenuPopupLink>(target)
        .and_then(|l| l.popup)
        .expect("popup spawned on AppLayer::Top");
    assert!(!app.world.has::<Hidden>(popup));
    assert_eq!(
        app.world.get::<Popover>(popup).unwrap().dismiss,
        DismissPolicy::ConsumeOutsideClick
    );

    // Cursor is Pointer over selectable row 0, None over divider (row 1) & disabled row 2.
    let pop_rect = app.world.get::<ComputedRect>(popup).unwrap().0;
    assert_eq!(
        resolve_context_menu_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + Fixed::from_int(12),
                pop_rect.y + Fixed::from_int(10)
            ))
        ),
        Some(CursorIcon::Pointer)
    );
    assert_eq!(
        resolve_context_menu_popup_cursor(
            &app.world,
            popup,
            true,
            true,
            Some((
                pop_rect.x + Fixed::from_int(12),
                pop_rect.y + Fixed::from_int(32)
            ))
        ),
        None
    );

    // ArrowDown -> Delete (id 30), Enter activates and closes.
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

    assert!(!app.world.get::<ContextMenu>(target).unwrap().open);
    assert!(app.world.has::<Hidden>(popup));
    let log = app.world.resource::<MenuLog>().unwrap();
    assert_eq!(log.selected, alloc::vec![ItemSelected { id: 30, index: 3 }]);
    assert_eq!(log.opened_at, alloc::vec![Point::new(50, 40)]);
    assert_eq!(log.closed, 1);

    // Open programmatically via DeferredCommands::open_context_menu inside an event handler!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(170),
        y: Fixed::from_int(20),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(170),
        y: Fixed::from_int(20),
    });
    app.render().unwrap();
    assert!(app.world.get::<ContextMenu>(target).unwrap().open);
    assert_eq!(
        app.world.get::<ContextMenuPopupLink>(target).unwrap().popup,
        Some(popup)
    );

    // Escape dismisses without activating.
    app.send_input(InputEvent::from(Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(!app.world.get::<ContextMenu>(target).unwrap().open);
    assert_eq!(app.world.resource::<MenuLog>().unwrap().selected.len(), 1);
    assert_eq!(app.world.resource::<MenuLog>().unwrap().closed, 2);

    // Re-open via commands, then close cleanly via DeferredCommands::close_context_menu!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(170),
        y: Fixed::from_int(20),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(170),
        y: Fixed::from_int(20),
    });
    app.render().unwrap();
    assert!(app.world.get::<ContextMenu>(target).unwrap().open);
    // Press 'c' to close programmatically via DeferredCommands::close_context_menu!
    app.send_input(InputEvent::from(Key {
        code: u32::from(b'c'),
        physical: None,
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(!app.world.get::<ContextMenu>(target).unwrap().open);
}

#[test]
fn open_context_menu_popup_does_not_invalidate_on_idle_frames() {
    let mut app = App::headless(300, 200);
    let root = app.spawn_root().id();
    let target = crate::ui::UiScope::new(&mut app.world, root).spawn(
        ContextMenu::build(MENU_ITEMS).style(Style::absolute_at(Rect::new(10, 10, 120, 80))),
    );
    app.render().unwrap();
    assert!(open_context_menu(
        &mut app.world,
        target,
        Point::new(60, 50)
    ));
    app.render().unwrap();
    app.render().unwrap();

    let popup = app
        .world
        .get::<ContextMenuPopupLink>(target)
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
fn context_menu_reactive_ui_dsl_updates_open_and_anchor() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let open = Signal::new(false);
    let anchor = Signal::new(Point::new(40, 50));
    let mut app = App::headless(300, 200);
    let root = app.spawn_root().id();
    let target = app.compose(root, |cx| {
        let open_s = open.clone();
        let anchor_s = anchor.clone();
        ui! {
            ContextMenu (
                items: MENU_ITEMS,
                open: ${ open_s.get() },
                anchor_point: ${ anchor_s.get() },
                width: 120,
                height: 80
            )
        }
    });
    app.render().unwrap();
    assert!(!app.world.get::<ContextMenu>(target).unwrap().open);

    open.set(true);
    anchor.set(Point::new(88, 64));
    app.render().unwrap();
    let menu = app.world.get::<ContextMenu>(target).unwrap();
    assert!(menu.open);
    assert_eq!(menu.anchor_point, Point::new(88, 64));
    let popup = app
        .world
        .get::<ContextMenuPopupLink>(target)
        .and_then(|l| l.popup)
        .expect("reactive open must materialize context menu popup");
    assert!(!app.world.has::<Hidden>(popup));

    open.set(false);
    app.render().unwrap();
    assert!(app.world.has::<Hidden>(popup));
}

#[test]
fn context_menu_reactive_highlight_change_invalidates_open_popup_without_idle_churn() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let highlighted = Signal::new(Some(0usize));
    let mut app = App::headless(300, 200);
    let root = app.spawn_root().id();
    let target = app.compose(root, |cx| {
        let hi = highlighted.clone();
        ui! {
            ContextMenu (
                items: MENU_ITEMS,
                open: true,
                anchor_point: Point::new(40, 40),
                highlighted: ${ hi.get() },
                width: 120,
                height: 80
            )
        }
    });
    app.render().unwrap();
    app.render().unwrap();
    let popup = app
        .world
        .get::<ContextMenuPopupLink>(target)
        .and_then(|l| l.popup)
        .expect("popup spawned");

    highlighted.set(Some(1));
    crate::ui::lifecycle::prepare(&mut app.world);
    assert!(
        app.world.has::<crate::ui::dirty::VisualDirty>(popup)
            || app.world.has::<crate::ui::dirty::Dirty>(popup),
        "reactive highlight update while ContextMenu popup is open must invalidate popup"
    );
    app.render().unwrap();
    app.step();
    assert!(!app.world.has::<crate::ui::dirty::VisualDirty>(popup));
    assert!(!app.world.has::<crate::ui::dirty::Dirty>(popup));
}
