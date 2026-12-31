use super::*;

#[test]
fn primary_shortcut_matches_platform_command_modifier() {
    let stroke = KeyStroke::primary(PhysicalKey::KeyS);
    assert!(stroke.modifiers.has_primary());
    let key = Key {
        physical: Some(PhysicalKey::KeyS),
        code: 0,
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: Some(false),
    };
    assert!(stroke.matches(&key));

    let wrong = Key {
        modifiers: Some(KeyModifiers {
            control: !KeyModifiers::PRIMARY.control,
            meta: !KeyModifiers::PRIMARY.meta,
            ..KeyModifiers::default()
        }),
        ..key
    };
    assert!(!stroke.matches(&wrong));
}

#[test]
fn text_input_focus_suppresses_plain_bindings_but_keeps_modified_shortcuts() {
    let mut state = KeymapState::new();
    state.add_binding(KeyBinding::global(
        KeyChord::single(KeyStroke::key(PhysicalKey::KeyJ)),
        "move_down",
        "Down",
    ));
    state.add_binding(KeyBinding::global(
        KeyChord::single(KeyStroke::primary(PhysicalKey::KeyS)),
        "save",
        "Save",
    ));
    assert!(state.bindings[0].suppress_in_text_input);
    assert!(!state.bindings[1].suppress_in_text_input);

    let plain_j = Key {
        physical: Some(PhysicalKey::KeyJ),
        code: 0,
        pressed: true,
        modifiers: Some(KeyModifiers::default()),
        repeat: Some(false),
    };
    let primary_s = Key {
        physical: Some(PhysicalKey::KeyS),
        code: 0,
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: Some(false),
    };

    // Outside text input, plain 'j' triggers.
    let (consumed, ev) = state.process_key_with_text_input(&plain_j, 10, false);
    assert!(consumed);
    assert_eq!(ev.map(|e| e.action), Some("move_down"));

    // Inside text input, plain 'j' yields to the editor while Cmd/Ctrl+S still fires.
    let (consumed, ev) = state.process_key_with_text_input(&plain_j, 20, true);
    assert!(!consumed);
    assert_eq!(ev, None);
    assert!(state.text_input_focused());

    let (consumed, ev) = state.process_key_with_text_input(&primary_s, 30, true);
    assert!(consumed);
    assert_eq!(ev.map(|e| e.action), Some("save"));
}
