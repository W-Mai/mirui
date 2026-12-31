use super::*;
use crate::app::App;
use crate::input::event::input::{
    InputEvent, KEY_ESCAPE, Key, KeyModifiers, PhysicalKey, PointerButton, PointerKind,
    TextCommitted,
};
use crate::prelude::*;
use crate::ui::{ComputedRect, Hidden};

fn tap_entity<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, id: &str) {
    let entity = app.find_by_id(id).expect("widget entity exists");
    let rect = app
        .world
        .get::<ComputedRect>(entity)
        .expect("computed rect")
        .0;
    let x = rect.x + rect.w / Fixed::from_int(2);
    let y = rect.y + rect.h / Fixed::from_int(2);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x,
        y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x,
        y,
    });
    app.render().unwrap();
}

#[test]
fn material_studio_mounts_all_widgets_and_drives_interactive_flows() {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();

    // Custom View::with_intrinsic_size badge gets a non-zero auto-measured box.
    let badge = app.find_by_id("ms_badge").expect("badge mounted");
    let badge_rect = app.world.get::<ComputedRect>(badge).unwrap().0;
    assert!(badge_rect.w >= Fixed::from_int(46));
    assert!(badge_rect.h >= Fixed::from_int(22));

    // FloatingPanel and Dialog start hidden.
    let panel = app.find_by_id("ms_palette_panel").expect("palette panel");
    let dialog = app.find_by_id("ms_export_dialog").expect("export dialog");
    assert!(app.world.has::<Hidden>(panel));
    assert!(app.world.has::<Hidden>(dialog));

    // Clicking "Palette" opens the draggable FloatingPanel reactively.
    tap_entity(&mut app, "ms_palette_btn");
    assert!(app.world.get::<FloatingPanel>(panel).unwrap().open);
    assert!(!app.world.has::<Hidden>(panel));

    // Clicking "Export" opens the modal Dialog reactively; Escape dismisses it cleanly.
    tap_entity(&mut app, "ms_export_btn");
    assert!(app.world.get::<Dialog>(dialog).unwrap().open);
    assert!(!app.world.has::<Hidden>(dialog));

    app.world
        .resource_mut::<crate::input::event::focus::FocusState>()
        .unwrap()
        .focused = Some(dialog);
    app.send_input(InputEvent::from(Key {
        code: KEY_ESCAPE,
        physical: Some(PhysicalKey::Escape),
        pressed: true,
        modifiers: None,
        repeat: None,
    }));
    app.render().unwrap();
    assert!(!app.world.get::<Dialog>(dialog).unwrap().open);
    assert!(app.world.has::<Hidden>(dialog));

    // Opening the ContextMenu via the Menu button creates its Top-layer popup;
    // clicking outside consumes the click and dismisses the menu cleanly.
    let menu = app.find_by_id("ms_stage_menu").expect("stage menu");
    tap_entity(&mut app, "ms_menu_btn");
    assert!(app.world.get::<ContextMenu>(menu).unwrap().open);

    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(4),
        y: Fixed::from_int(4),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(4),
        y: Fixed::from_int(4),
    });
    app.render().unwrap();
    assert!(!app.world.get::<ContextMenu>(menu).unwrap().open);

    // Notes Disclosure starts collapsed; clicking its header expands it and enables
    // history-backed TextEditing Undo/Redo.
    let notes_disc = app.find_by_id("ms_disc_notes").expect("notes disclosure");
    assert!(!app.world.get::<Disclosure>(notes_disc).unwrap().open);
    let disc_rect = app.world.get::<ComputedRect>(notes_disc).unwrap().0;
    let hx = disc_rect.x + Fixed::from_int(24);
    let hy = disc_rect.y + Fixed::from_int(12);
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: hx,
        y: hy,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: hx,
        y: hy,
    });
    app.render().unwrap();
    assert!(app.world.get::<Disclosure>(notes_disc).unwrap().open);

    let note_input = app.find_by_id("ms_note_input").expect("note input");
    assert!(
        app.world
            .get::<crate::ui::widgets::TextEditing>(note_input)
            .unwrap()
            .has_history(),
        "Material Studio notes TextInput must have Undo/Redo history enabled"
    );

    // Verify Primary+Z Undo and Primary+Shift+Z Redo on the history-enabled TextInput.
    app.world
        .resource_mut::<crate::input::event::focus::FocusState>()
        .unwrap()
        .focused = Some(note_input);
    let initial_text = app
        .world
        .get::<crate::ui::widgets::TextEditing>(note_input)
        .unwrap()
        .read_str(|s| alloc::string::String::from(s));
    app.send_input(InputEvent::TextCommitted(TextCommitted::new("!")));
    app.render().unwrap();
    let edited_text = app
        .world
        .get::<crate::ui::widgets::TextEditing>(note_input)
        .unwrap()
        .read_str(|s| alloc::string::String::from(s));
    assert_ne!(edited_text, initial_text);

    app.send_input(InputEvent::from(Key {
        code: b'z' as u32,
        physical: Some(PhysicalKey::KeyZ),
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: None,
    }));
    app.render().unwrap();
    let undone_text = app
        .world
        .get::<crate::ui::widgets::TextEditing>(note_input)
        .unwrap()
        .read_str(|s| alloc::string::String::from(s));
    assert_eq!(undone_text, initial_text);

    app.send_input(InputEvent::from(Key {
        code: b'z' as u32,
        physical: Some(PhysicalKey::KeyZ),
        pressed: true,
        modifiers: Some(KeyModifiers {
            shift: true,
            ..KeyModifiers::PRIMARY
        }),
        repeat: None,
    }));
    app.render().unwrap();
    let redone_text = app
        .world
        .get::<crate::ui::widgets::TextEditing>(note_input)
        .unwrap()
        .read_str(|s| alloc::string::String::from(s));
    assert_eq!(redone_text, edited_text);
}
