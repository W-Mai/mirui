use crate::input::event::input::InputEvent;

#[test]
fn physical_keys_do_not_replace_dom_text_or_cancel_typing() {
    for pressed in [true, false] {
        let input = super::keyboard_input(
            KeyboardSource::TextInput,
            "z".into(),
            pressed,
            KeyModifiers::default(),
            true,
            false,
            Some(PhysicalKey::KeyW),
            false,
        );
        assert_eq!(input.key.unwrap().physical, Some(PhysicalKey::KeyW));
        assert!(input.text.is_none());
        assert!(!input.prevent_default);
    }
    let input = super::keyboard_input(
        KeyboardSource::Canvas,
        "z".into(),
        true,
        KeyModifiers::default(),
        false,
        false,
        Some(PhysicalKey::KeyW),
        false,
    );
    assert_eq!(input.key.unwrap().code, KEY_UNKNOWN);
    assert_eq!(input.text.unwrap().text(), "z");
    assert!(input.prevent_default);
    let input = super::keyboard_input(
        KeyboardSource::TextInput,
        "Process".into(),
        true,
        KeyModifiers::default(),
        false,
        true,
        Some(PhysicalKey::KeyW),
        false,
    );
    assert!(input.key.is_none() && input.text.is_none());
    assert!(!input.prevent_default);
}

#[test]
fn capture_navigation_keys_prevents_browser_scroll_on_canvas_only() {
    for key in ["Tab", " ", "ArrowUp", "ArrowDown", "PageUp", "PageDown"] {
        // Without capture, non-editing navigation keys do not prevent_default on keyup.
        let uncaptured = super::keyboard_input(
            KeyboardSource::Canvas,
            key.into(),
            false,
            KeyModifiers::default(),
            false,
            false,
            Some(PhysicalKey::Tab),
            false,
        );
        assert!(
            !uncaptured.prevent_default,
            "{key} should not prevent_default when disabled"
        );

        // With capture enabled on Canvas, browser default is suppressed for both press and release.
        for pressed in [true, false] {
            let captured = super::keyboard_input(
                KeyboardSource::Canvas,
                key.into(),
                pressed,
                KeyModifiers::default(),
                false,
                false,
                Some(PhysicalKey::Tab),
                true,
            );
            assert!(
                captured.prevent_default,
                "{key} pressed={pressed} should be captured"
            );
        }

        // TextInput source is NEVER hijacked by canvas navigation capture.
        let text_input = super::keyboard_input(
            KeyboardSource::TextInput,
            key.into(),
            true,
            KeyModifiers::default(),
            false,
            false,
            Some(PhysicalKey::Tab),
            true,
        );
        assert!(
            !text_input.prevent_default,
            "{key} must not be hijacked inside TextInput"
        );
    }

    // Alt+Enter chord on Canvas prevents default when navigation capture is enabled.
    let alt_enter = super::keyboard_input(
        KeyboardSource::Canvas,
        "Enter".into(),
        true,
        KeyModifiers {
            alt: true,
            ..Default::default()
        },
        false,
        false,
        Some(PhysicalKey::Enter),
        true,
    );
    assert!(alt_enter.prevent_default);
}
fn logical_input(
    source: KeyboardSource,
    key: String,
    pressed: bool,
    modifiers: KeyModifiers,
    repeat: bool,
    composing: bool,
) -> Option<InputEvent> {
    let input = super::keyboard_input(
        source, key, pressed, modifiers, repeat, composing, None, false,
    );
    input
        .key
        .map(InputEvent::from)
        .or_else(|| input.text.map(InputEvent::from))
}

use super::*;

#[test]
fn only_ordinary_dom_insertions_commit_outside_composition() {
    assert_eq!(
        text_input_action(false, "insertText"),
        TextInputAction::Commit
    );
    assert_eq!(
        text_input_action(true, "insertText"),
        TextInputAction::Preview
    );
    for kind in [
        "insertCompositionText",
        "insertFromComposition",
        "deleteCompositionText",
    ] {
        assert_eq!(text_input_action(true, kind), TextInputAction::Preview);
        assert_eq!(text_input_action(false, kind), TextInputAction::Ignore);
    }
    for composing in [false, true] {
        assert_eq!(
            text_input_action(composing, "insertFromPaste"),
            TextInputAction::Ignore
        );
    }
    for kind in [
        "historyUndo",
        "deleteContentBackward",
        "insertReplacementText",
        "unknown",
    ] {
        assert_eq!(text_input_action(false, kind), TextInputAction::Ignore);
    }
}

#[test]
fn selection_shortcuts_are_available_during_composition_without_changing_metadata() {
    use crate::input::event::input::{KEY_A, KEY_C, KEY_V, KEY_X};
    for (key, expected) in [
        ("a", KEY_A),
        ("A", KEY_A),
        ("c", KEY_C),
        ("C", KEY_C),
        ("v", KEY_V),
        ("V", KEY_V),
        ("x", KEY_X),
        ("X", KEY_X),
    ] {
        for modifiers in [
            KeyModifiers {
                control: true,
                ..Default::default()
            },
            KeyModifiers {
                meta: true,
                ..Default::default()
            },
        ] {
            for composing in [false, true] {
                for pressed in [false, true] {
                    assert!(
                        matches!(logical_input(KeyboardSource::TextInput, key.into(), pressed, modifiers, true, composing), Some(InputEvent::Key { physical: None, code, pressed: actual, modifiers: Some(actual_modifiers), repeat: Some(true) }) if code == expected && actual == pressed && actual_modifiers == modifiers)
                    );
                }
            }
        }
        for modifiers in [
            KeyModifiers::default(),
            KeyModifiers {
                control: true,
                alt: true,
                ..Default::default()
            },
            KeyModifiers {
                meta: true,
                shift: true,
                ..Default::default()
            },
        ] {
            assert!(
                logical_input(
                    KeyboardSource::TextInput,
                    key.into(),
                    true,
                    modifiers,
                    false,
                    false
                )
                .is_none()
            );
        }
    }
}

#[test]
fn composing_keys_do_not_escape_into_editing_or_shortcuts() {
    for key in [
        "Enter",
        "Backspace",
        "Delete",
        "ArrowLeft",
        "ArrowRight",
        "Home",
        "End",
        "Escape",
        "a",
        "中",
        "Process",
    ] {
        for pressed in [false, true] {
            assert!(
                logical_input(
                    KeyboardSource::TextInput,
                    key.into(),
                    pressed,
                    KeyModifiers::default(),
                    false,
                    true
                )
                .is_none()
            );
        }
    }
}

#[test]
fn editing_keys_keep_metadata_and_characters_belong_to_dom_input() {
    let modifiers = KeyModifiers {
        shift: true,
        ..Default::default()
    };
    for pressed in [false, true] {
        assert!(
            matches!(logical_input(KeyboardSource::TextInput, "Enter".into(), pressed, modifiers, true, false),
            Some(InputEvent::Key { physical: None, code: KEY_RETURN, pressed: actual, modifiers: Some(actual_modifiers), repeat: Some(true) })
            if actual == pressed && actual_modifiers == modifiers)
        );
    }
    for key in ["a", "中", "Dead", "Process", "Unidentified"] {
        for pressed in [false, true] {
            assert!(
                logical_input(
                    KeyboardSource::TextInput,
                    key.into(),
                    pressed,
                    modifiers,
                    false,
                    false
                )
                .is_none()
            );
        }
    }
}

#[test]
fn canvas_commits_characters_without_copying_the_platform_string() {
    for text in ["a", "A", " ", "中", "🙂", "é"] {
        for repeat in [false, true] {
            let key = String::from(text);
            let original = key.as_ptr();
            assert_eq!(
                crate::test_support::tracked_allocations(|| {
                    let input = logical_input(
                        KeyboardSource::Canvas,
                        key,
                        true,
                        KeyModifiers::default(),
                        repeat,
                        false,
                    );
                    let Some(InputEvent::TextCommitted(input)) = input else {
                        panic!("missing canvas text")
                    };
                    assert_eq!(input.text(), text);
                    assert_eq!(input.text().as_ptr(), original);
                }),
                0
            );
        }
    }
}

#[test]
fn canvas_does_not_commit_composition_control_keys_or_shortcut_text() {
    for text in ["", "Dead", "Process", "Unidentified", "Shift", "\n", "\t"] {
        assert!(
            logical_input(
                KeyboardSource::Canvas,
                text.into(),
                true,
                KeyModifiers::default(),
                false,
                false
            )
            .is_none()
        );
    }
    for text in ["a", " ", "中"] {
        assert!(
            logical_input(
                KeyboardSource::Canvas,
                text.into(),
                false,
                KeyModifiers::default(),
                false,
                false
            )
            .is_none()
        );
        assert!(
            logical_input(
                KeyboardSource::Canvas,
                text.into(),
                true,
                KeyModifiers::default(),
                false,
                true
            )
            .is_none()
        );
        for modifiers in [
            KeyModifiers {
                control: true,
                ..Default::default()
            },
            KeyModifiers {
                meta: true,
                ..Default::default()
            },
        ] {
            assert!(!matches!(
                logical_input(
                    KeyboardSource::Canvas,
                    text.into(),
                    true,
                    modifiers,
                    false,
                    false
                ),
                Some(InputEvent::TextCommitted(_))
            ));
        }
    }
}

#[test]
fn pointer_identity_survives_colliding_native_ids_without_allocations() {
    use PointerPhase::*;
    let mut pointers = WebPointers::new();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert_eq!(pointers.translate(1, PointerKind::Mouse, Down), Some(0));
            assert_eq!(pointers.translate(1, PointerKind::Touch, Down), Some(1));
            assert_eq!(pointers.translate(256, PointerKind::Touch, Down), Some(2));
            assert_eq!(pointers.translate(1, PointerKind::Touch, Down), None);
            assert_eq!(pointers.translate(256, PointerKind::Touch, Move), Some(2));
            assert_eq!(pointers.translate(1, PointerKind::Touch, Up), Some(1));
            assert_eq!(pointers.translate(1, PointerKind::Touch, Cancel), None);
            assert_eq!(pointers.translate(1, PointerKind::Touch, Move), None);
            assert_eq!(pointers.translate(511, PointerKind::Touch, Down), Some(1));
            assert_eq!(pointers.translate(256, PointerKind::Touch, Cancel), Some(2));
            assert_eq!(pointers.translate(1, PointerKind::Mouse, Up), Some(0));
            assert_eq!(pointers.translate(1, PointerKind::Mouse, Cancel), None);
        }),
        0
    );
}

#[test]
fn hover_slots_remain_stable_during_capture_and_release_on_leave() {
    use PointerPhase::*;
    let mut pointers = WebPointers::new();
    assert_eq!(pointers.translate(80, PointerKind::Pen, Move), Some(1));
    assert_eq!(pointers.translate(80, PointerKind::Pen, Down), Some(1));
    assert_eq!(pointers.translate(80, PointerKind::Pen, Leave), Some(1));
    assert_eq!(pointers.translate(80, PointerKind::Pen, Enter), Some(1));
    assert_eq!(pointers.translate(80, PointerKind::Pen, Up), Some(1));
    assert_eq!(pointers.translate(80, PointerKind::Pen, Move), Some(1));
    assert_eq!(pointers.translate(80, PointerKind::Pen, Leave), Some(1));
    assert_eq!(pointers.translate(90, PointerKind::Pen, Move), Some(1));
    assert_eq!(pointers.translate(90, PointerKind::Pen, Down), Some(1));
    assert_eq!(pointers.translate(90, PointerKind::Pen, Cancel), Some(1));
    assert_eq!(pointers.translate(90, PointerKind::Pen, Cancel), None);
}

#[test]
fn full_pointer_map_does_not_accept_unstarted_touch_after_a_slot_frees() {
    use PointerPhase::*;
    let mut pointers = WebPointers::new();
    for native in 1..=16 {
        assert_eq!(
            pointers.translate(native, PointerKind::Touch, Down),
            Some(native as u8)
        );
    }
    assert_eq!(pointers.translate(17, PointerKind::Touch, Down), None);
    assert_eq!(pointers.translate(1, PointerKind::Touch, Up), Some(1));
    assert_eq!(pointers.translate(17, PointerKind::Touch, Move), None);
    assert_eq!(pointers.translate(17, PointerKind::Touch, Up), None);
    assert_eq!(pointers.translate(18, PointerKind::Touch, Down), Some(1));
    pointers.clear();
    assert_eq!(pointers.translate(18, PointerKind::Touch, Up), None);
    assert_eq!(pointers.translate(2, PointerKind::Touch, Move), None);
    assert_eq!(pointers.translate(19, PointerKind::Touch, Down), Some(1));
}

#[test]
fn leaving_during_capture_keeps_the_slot_until_release() {
    use PointerPhase::*;
    let mut pointers = WebPointers::new();
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert_eq!(pointers.translate(80, PointerKind::Pen, Enter), Some(1));
            assert_eq!(pointers.translate(80, PointerKind::Pen, Down), Some(1));
            assert_eq!(pointers.translate(80, PointerKind::Pen, Leave), Some(1));
            assert_eq!(pointers.translate(81, PointerKind::Touch, Down), Some(2));
            assert_eq!(pointers.translate(80, PointerKind::Pen, Up), Some(1));
            assert_eq!(pointers.translate(80, PointerKind::Pen, Cancel), None);
            assert_eq!(pointers.translate(82, PointerKind::Pen, Enter), Some(1));
            assert_eq!(pointers.translate(83, PointerKind::Unknown, Enter), None);
            assert_eq!(pointers.translate(84, PointerKind::Touch, Enter), None);
        }),
        0
    );
}

#[test]
fn unknown_pointer_category_does_not_invent_hover_capability() {
    use PointerPhase::*;
    let mut pointers = WebPointers::new();
    assert_eq!(pointers.translate(9, PointerKind::Unknown, Move), None);
    assert_eq!(pointers.translate(9, PointerKind::Unknown, Down), Some(1));
    assert_eq!(pointers.translate(9, PointerKind::Unknown, Move), Some(1));
    assert_eq!(pointers.translate(9, PointerKind::Unknown, Up), Some(1));
    assert_eq!(pointers.translate(9, PointerKind::Unknown, Move), None);
}

#[test]
fn pixel_delta_scales_once_and_retains_subpixel_momentum() {
    assert_eq!(
        wheel_delta(0.25, -0.125, 0, (400.0, 300.0), Some((800, 900))),
        Some((Fixed::from_ratio(1, 2), Fixed::from_ratio(3, 8)))
    );
    assert_eq!(
        wheel_delta(0.5, 0.25, 0, (800.0, 600.0), Some((400, 300))),
        Some((Fixed::from_ratio(1, 4), Fixed::from_ratio(-1, 8)))
    );
    // Scaling happens before conversion to the fixed-point lattice.
    assert_eq!(
        wheel_delta(0.001, 0.001, 0, (10.0, 10.0), Some((200, 200))),
        Some((Fixed::from_f32(0.02), Fixed::from_f32(-0.02)))
    );
}

#[test]
fn line_and_page_units_do_not_inherit_css_pixel_scaling() {
    assert_eq!(
        wheel_delta(1.0, -2.0, 1, (400.0, 300.0), Some((800, 900))),
        Some((Fixed::from_int(20), Fixed::from_int(40)))
    );
    assert_eq!(
        wheel_delta(-0.5, 1.0, 2, (400.0, 300.0), Some((800, 900))),
        Some((Fixed::from_int(-400), Fixed::from_int(-900)))
    );
}

#[test]
fn unscaled_canvas_uses_its_current_css_extent() {
    assert_eq!(
        wheel_delta(0.25, 0.5, 0, (400.0, 300.0), None),
        Some((Fixed::from_ratio(1, 4), Fixed::from_ratio(-1, 2)))
    );
    assert_eq!(
        wheel_delta(1.0, 1.0, 2, (400.0, 300.0), None),
        Some((Fixed::from_int(400), Fixed::from_int(-300)))
    );
}

#[test]
fn hidden_canvas_and_unknown_units_do_not_generate_wheel_motion() {
    for mode in 0..=2 {
        for css_size in [(0.0, 300.0), (400.0, 0.0)] {
            assert_eq!(
                wheel_delta(1.0, 1.0, mode, css_size, Some((800, 600))),
                None
            );
        }
    }
    assert_eq!(wheel_delta(1.0, 1.0, 3, (400.0, 300.0), None), None);
}

#[test]
fn pointer_button_maps_mouse_and_non_mouse_buttons() {
    assert_eq!(
        pointer_button(PointerKind::Mouse, 0),
        Some(PointerButton::Primary)
    );
    assert_eq!(
        pointer_button(PointerKind::Mouse, 1),
        Some(PointerButton::Middle)
    );
    assert_eq!(
        pointer_button(PointerKind::Mouse, 2),
        Some(PointerButton::Secondary)
    );
    assert_eq!(pointer_button(PointerKind::Mouse, 3), None);
    assert_eq!(pointer_button(PointerKind::Mouse, 4), None);
    assert_eq!(pointer_button(PointerKind::Mouse, -1), None);
    for kind in [PointerKind::Touch, PointerKind::Pen, PointerKind::Unknown] {
        assert_eq!(pointer_button(kind, 0), Some(PointerButton::Primary));
        assert_eq!(pointer_button(kind, 2), Some(PointerButton::Primary));
    }
}

#[test]
fn presented_wheel_delta_scales_through_present_rect_for_virtual_policies() {
    use crate::surface::{ScalePolicy, resolve_presentation};

    // 480x270 inside 1000x600 physical (500x300 CSS at 2x DPR) -> present_rect = [0, 18, 1000, 563].
    let contain = resolve_presentation(
        [1000, 600],
        Fixed::from_int(2),
        ScalePolicy::virtual_contain(480, 270),
        4,
    );
    let (dx, dy) = wheel_delta_presented(50.0, -28.15, 0, (500.0, 300.0), contain).unwrap();
    // 50 CSS px = 100 physical px out of 1000 -> 48 logical X.
    assert_eq!(dx, Fixed::from_int(48));
    // 28.15 CSS px = 56.3 physical px out of 563 -> ~27 logical Y (scaled through present_rect, not 300!).
    assert!((dy - Fixed::from_int(27)).abs() <= Fixed::from_ratio(1, 2));

    // Line & page modes map to logical units cleanly.
    assert_eq!(
        wheel_delta_presented(1.0, -2.0, 1, (500.0, 300.0), contain),
        Some((Fixed::from_int(20), Fixed::from_int(40)))
    );
    assert_eq!(
        wheel_delta_presented(0.5, 1.0, 2, (500.0, 300.0), contain),
        Some((Fixed::from_int(240), Fixed::from_int(-270)))
    );

    // Non-finite inputs are rejected cleanly in both wheel helpers.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(wheel_delta(bad, 1.0, 0, (400.0, 300.0), None), None);
        assert_eq!(wheel_delta(1.0, bad, 0, (400.0, 300.0), None), None);
        assert_eq!(wheel_delta(1.0, 1.0, 0, (bad, 300.0), None), None);
        assert_eq!(wheel_delta(1.0, 1.0, 0, (400.0, bad), None), None);
        assert_eq!(
            wheel_delta_presented(bad, 1.0, 0, (500.0, 300.0), contain),
            None
        );
        assert_eq!(
            wheel_delta_presented(1.0, bad, 0, (500.0, 300.0), contain),
            None
        );
        assert_eq!(
            wheel_delta_presented(1.0, 1.0, 0, (bad, 300.0), contain),
            None
        );
        assert_eq!(
            wheel_delta_presented(1.0, 1.0, 0, (500.0, bad), contain),
            None
        );
    }
}
