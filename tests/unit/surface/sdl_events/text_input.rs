use super::*;

#[test]
fn native_ranges_convert_to_utf8_without_splitting_characters() {
    assert_eq!(selection("a🙂你z", 1, 2, true), Some(1..5));
    assert_eq!(selection("a🙂你z", 1, 2, false), Some(1..8));
    assert_eq!(selection("a🙂你z", 2, 0, true), None);
    assert_eq!(selection("a🙂你z", 5, 0, true), Some(9..9));
    assert_eq!(selection("a🙂你z", 4, 0, false), Some(9..9));
    assert_eq!(selection("", 0, 0, false), Some(0..0));
    assert_eq!(selection("ni", -1, 0, false), None);
    assert_eq!(selection("ni", 0, 3, false), None);
}

#[test]
fn composing_suppresses_non_shortcut_keys_and_preserves_clipboard_shortcuts() {
    use crate::input::event::input::{KEY_BACKSPACE, KEY_C, KEY_RETURN, KeyModifiers, PhysicalKey};

    let backspace = InputEvent::Key {
        physical: Some(PhysicalKey::Backspace),
        code: KEY_BACKSPACE,
        pressed: true,
        modifiers: Some(KeyModifiers::default()),
        repeat: Some(false),
    };
    let enter = InputEvent::Key {
        physical: Some(PhysicalKey::Enter),
        code: KEY_RETURN,
        pressed: true,
        modifiers: Some(KeyModifiers::default()),
        repeat: Some(false),
    };
    let copy = InputEvent::Key {
        physical: Some(PhysicalKey::KeyC),
        code: KEY_C,
        pressed: true,
        modifiers: Some(KeyModifiers {
            meta: true,
            ..Default::default()
        }),
        repeat: Some(false),
    };

    let backspace_up = InputEvent::Key {
        physical: Some(PhysicalKey::Backspace),
        code: KEY_BACKSPACE,
        pressed: false,
        modifiers: Some(KeyModifiers::default()),
        repeat: Some(false),
    };

    assert!(filter_composing_key(false, backspace.clone()).is_some());
    assert!(filter_composing_key(true, backspace).is_none());
    assert!(filter_composing_key(true, backspace_up).is_some());
    assert!(filter_composing_key(true, enter).is_none());
    assert!(filter_composing_key(true, copy).is_some());
}

#[test]
fn logical_caret_rect_maps_to_window_coordinates_across_scaling_and_letterbox() {
    use crate::surface::scale::{ScalePolicy, VirtualFit, resolve_presentation};
    use crate::types::{Fixed, Rect};

    // 1. Standard 2x Retina filling the host window (800x600 window, 1600x1200 drawable).
    let retina = resolve_presentation([1600, 1200], Fixed::from_int(2), ScalePolicy::Native, 4);
    let caret = Rect::new(120, 80, 2, 18);
    assert_eq!(
        retina.map_logical_rect_to_host(caret, (Fixed::from_int(800), Fixed::from_int(600))),
        (120, 80, 2, 18)
    );

    // 2. Letterboxed virtual 240x240 inside 800x400 window (1600x800 drawable -> 800x800 centered at x=400).
    let boxed = resolve_presentation(
        [1600, 800],
        Fixed::from_int(2),
        ScalePolicy::Virtual {
            size: (240, 240),
            fit: VirtualFit::Contain,
        },
        4,
    );
    let (wx, wy, ww, wh) = boxed.map_logical_rect_to_host(
        Rect::new(0, 120, 120, 24),
        (Fixed::from_int(800), Fixed::from_int(400)),
    );
    // In window points (800x400), the 400x400 square starts at x = 200, y = 0.
    assert_eq!((wx, wy, ww, wh), (200, 200, 200, 40));
}
