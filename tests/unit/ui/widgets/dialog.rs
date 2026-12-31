use super::*;
use crate::app::App;
use crate::input::event::contract::Event as _;
use crate::input::event::focus::FocusState;
use crate::input::event::gesture::Tap;
use crate::input::event::input::{
    InputEvent, KEY_ESCAPE, Key, PhysicalKey, PointerButton, PointerKind,
};
use crate::surface::CursorIcon;

#[derive(Default)]
struct DialogLog {
    reasons: alloc::vec::Vec<DialogDismissReason>,
    underneath_taps: usize,
}

#[crate::event]
fn on_dialog_dismissed(ev: event!(Dismissed), log: res!(mut DialogLog)) {
    log.reasons.push(ev.reason);
}

#[crate::event]
fn on_underneath_tap(_ev: event!(Tap), log: res!(mut DialogLog)) -> bool {
    log.underneath_taps += 1;
    true
}

#[test]
fn dialog_modal_focus_trap_scrim_blocks_main_close_button_and_escape_dismisses() {
    let mut app = App::headless(400, 300);
    app.world.insert_resource(DialogLog::default());
    let main_root = app.spawn_root().id();
    let _bg_btn = crate::ui::UiScope::new(&mut app.world, main_root).spawn(
        crate::ui::widgets::Button::build()
            .on_event(Tap::EVENT, on_underneath_tap::callback())
            .style(Style::absolute_at(Rect::new(5, 5, 60, 30))),
    );

    let top_root = app.spawn_layer(crate::ui::AppLayer::Top).id();
    let dlg = crate::ui::UiScope::new(&mut app.world, top_root).spawn(
        Dialog::build("Rename Group")
            .open(true)
            .card_width(240)
            .on_event(Dialog::Dismissed, on_dialog_dismissed::callback()),
    );
    let _body = crate::ui::UiScope::new(&mut app.world, dlg)
        .spawn(crate::ui::widgets::Text::new("Enter new name:"));
    app.render().unwrap();

    // Modal FocusScope is attached automatically!
    let scope = app
        .world
        .get::<FocusScope>(dlg)
        .expect("FocusScope::modal attached");
    assert!(scope.trap);
    assert!(!app.world.has::<Hidden>(dlg));

    // Clicking on the scrim over bg_btn (at 10, 10) dismisses dialog AND blocks bg_btn!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(10),
        y: Fixed::from_int(10),
    });
    app.render().unwrap();

    assert!(!app.world.get::<Dialog>(dlg).unwrap().open);
    assert!(app.world.has::<Hidden>(dlg));
    {
        let log = app.world.resource::<DialogLog>().unwrap();
        assert_eq!(log.reasons, alloc::vec![DialogDismissReason::ScrimClick]);
        assert_eq!(
            log.underneath_taps, 0,
            "modal scrim must block clicks to Main layer"
        );
    }

    // Re-open dialog declaratively and dismiss via close button.
    app.world.get_mut::<Dialog>(dlg).unwrap().open = true;
    app.render().unwrap();
    assert!(!app.world.has::<Hidden>(dlg));
    let close_rect = app.world.get::<DialogState>(dlg).unwrap().close_rect;
    assert_eq!(
        resolve_dialog_cursor(
            &app.world,
            dlg,
            true,
            true,
            Some((
                close_rect.x + Fixed::from_int(4),
                close_rect.y + Fixed::from_int(4)
            ))
        ),
        Some(CursorIcon::Pointer)
    );
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: close_rect.x + Fixed::from_int(4),
        y: close_rect.y + Fixed::from_int(4),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: close_rect.x + Fixed::from_int(4),
        y: close_rect.y + Fixed::from_int(4),
    });
    app.render().unwrap();
    assert!(!app.world.get::<Dialog>(dlg).unwrap().open);

    // Re-open dialog declaratively and dismiss with Escape key.
    app.world.get_mut::<Dialog>(dlg).unwrap().open = true;
    app.render().unwrap();
    assert!(!app.world.has::<Hidden>(dlg));
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(dlg);
    app.send_input(InputEvent::from(Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();

    assert!(!app.world.get::<Dialog>(dlg).unwrap().open);
    assert_eq!(
        app.world.resource::<DialogLog>().unwrap().reasons,
        alloc::vec![
            DialogDismissReason::ScrimClick,
            DialogDismissReason::CloseButton,
            DialogDismissReason::Escape,
        ]
    );
}

#[test]
fn clamp_panel_position_keeps_floating_panel_within_viewport() {
    let vp = Rect::new(0, 0, 400, 300);
    // Negative coordinates clamp to (0, 0).
    assert_eq!(
        clamp_panel_position(
            Fixed::from_int(-50),
            Fixed::from_int(-20),
            Fixed::from_int(120),
            Fixed::from_int(80),
            vp,
        ),
        Point::new(0, 0)
    );
    // Overshooting bottom-right clamps to (280, 220).
    assert_eq!(
        clamp_panel_position(
            Fixed::from_int(500),
            Fixed::from_int(400),
            Fixed::from_int(120),
            Fixed::from_int(80),
            vp,
        ),
        Point::new(280, 220)
    );
}

#[derive(Default)]
struct PanelLog {
    moves: alloc::vec::Vec<(Fixed, Fixed)>,
    closed: usize,
}

#[crate::event]
fn on_panel_moved(ev: event!(Moved), log: res!(mut PanelLog)) {
    log.moves.push((ev.x, ev.y));
}

#[crate::event]
fn on_panel_closed(_ev: event!(Closed), log: res!(mut PanelLog)) {
    log.closed += 1;
}

#[test]
fn floating_panel_header_drag_clamps_to_viewport_and_is_non_modal() {
    let mut app = App::headless(300, 200);
    app.world.insert_resource(PanelLog::default());
    let _main = app.spawn_root().id();
    let top_root = app.spawn_layer(crate::ui::AppLayer::Top).id();

    let panel = crate::ui::UiScope::new(&mut app.world, top_root).spawn(
        FloatingPanel::build("Glyph Tools")
            .position(20, 20)
            .on_event(FloatingPanel::Moved, on_panel_moved::callback())
            .on_event(FloatingPanel::Closed, on_panel_closed::callback())
            .style(Style::absolute_at(Rect::new(20, 20, 120, 80))),
    );
    app.render().unwrap();

    // Non-modal: must NOT install FocusScope::modal().
    assert!(!app.world.has::<FocusScope>(panel));

    // Cursor over header is Grab; during active drag it becomes Grabbing.
    assert_eq!(
        resolve_floating_panel_cursor(
            &app.world,
            panel,
            true,
            true,
            Some((Fixed::from_int(40), Fixed::from_int(30)))
        ),
        Some(CursorIcon::Grab)
    );

    // Press in header at (40, 30) and drag far past bottom-right to (500, 400).
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(40),
        y: Fixed::from_int(30),
    });
    app.render().unwrap();
    assert_eq!(
        resolve_floating_panel_active_cursor(&app.world),
        Some(CursorIcon::Grabbing)
    );

    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(500),
        y: Fixed::from_int(400),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(500),
        y: Fixed::from_int(400),
    });
    app.render().unwrap();
    assert_eq!(resolve_floating_panel_active_cursor(&app.world), None);

    let p = app.world.get::<FloatingPanel>(panel).unwrap();
    // Viewport is 300x200, panel is 120x80 -> clamped max origin is (180, 120).
    assert_eq!(p.x, Fixed::from_int(180));
    assert_eq!(p.y, Fixed::from_int(120));
    let log = app.world.resource::<PanelLog>().unwrap();
    assert_eq!(
        log.moves.last().copied(),
        Some((Fixed::from_int(180), Fixed::from_int(120)))
    );
}

#[test]
fn dialog_and_floating_panel_reactive_ui_dsl_bindings() {
    use crate::core::reactive::Signal;
    use mirui_macros::ui;

    let dlg_open = Signal::new(false);
    let dlg_title = Signal::new("Confirm");
    let panel_open = Signal::new(true);
    let panel_x = Signal::new(Fixed::from_int(12));
    let panel_y = Signal::new(Fixed::from_int(18));

    let mut app = App::headless(320, 220);
    let root = app.spawn_root().id();
    let (dlg, panel) = app.compose(root, |cx| {
        let dlg_open_s = dlg_open.clone();
        let dlg_title_s = dlg_title.clone();
        let panel_open_s = panel_open.clone();
        let panel_x_s = panel_x.clone();
        let panel_y_s = panel_y.clone();
        let dlg = ui! {
            Dialog (title: ${ dlg_title_s.get() }, open: ${ dlg_open_s.get() }) {
                View (height: 20)
            }
        };
        let panel = ui! {
            FloatingPanel (
                title: "Inspector",
                open: ${ panel_open_s.get() },
                x: ${ panel_x_s.get() },
                y: ${ panel_y_s.get() },
                width: 120,
                height: 80
            )
        };
        (dlg, panel)
    });
    app.render().unwrap();
    assert!(!app.world.get::<Dialog>(dlg).unwrap().open);
    assert!(app.world.has::<Hidden>(dlg));
    assert_eq!(
        app.world.get::<FloatingPanel>(panel).unwrap().x,
        Fixed::from_int(12)
    );
    assert_eq!(
        app.world.get::<FloatingPanel>(panel).unwrap().y,
        Fixed::from_int(18)
    );
    assert!(!app.world.has::<Hidden>(panel));

    dlg_open.set(true);
    dlg_title.set("Saved");
    panel_x.set(Fixed::from_int(44));
    panel_y.set(Fixed::from_int(56));
    app.render().unwrap();
    assert!(app.world.get::<Dialog>(dlg).unwrap().open);
    assert_eq!(app.world.get::<Dialog>(dlg).unwrap().title, "Saved");
    assert!(!app.world.has::<Hidden>(dlg));
    assert_eq!(
        app.world.get::<FloatingPanel>(panel).unwrap().x,
        Fixed::from_int(44)
    );
    assert_eq!(
        app.world.get::<FloatingPanel>(panel).unwrap().y,
        Fixed::from_int(56)
    );

    panel_open.set(false);
    app.render().unwrap();
    assert!(app.world.has::<Hidden>(panel));

    // Re-opening a hidden FloatingPanel via reactive signal must also work and flush deferred x/y.
    panel_x.set(Fixed::from_int(72));
    panel_open.set(true);
    app.render().unwrap();
    assert!(app.world.get::<FloatingPanel>(panel).unwrap().open);
    assert!(!app.world.has::<Hidden>(panel));
    assert_eq!(
        app.world.get::<FloatingPanel>(panel).unwrap().x,
        Fixed::from_int(72)
    );
}
