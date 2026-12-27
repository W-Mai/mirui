use super::*;

#[test]
fn decodes_arrows_modifiers_ctrl_and_backtab() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();
    decoder.decode("\x1b[A\x1b[1;5C\x1b[Z\x0b\x1b", &mut out);

    assert_eq!(out.len(), 5);
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::ArrowUp),
            pressed: true,
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::ArrowRight),
            modifiers: Some(KeyModifiers { control: true, .. }),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::Tab),
            modifiers: Some(KeyModifiers { shift: true, .. }),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::KeyK),
            modifiers: Some(KeyModifiers { control: true, .. }),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::Escape),
            ..
        })
    ));
}

#[test]
fn decodes_sgr_mouse_click_drag_coalesced_hover_and_wheel() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();
    decoder.decode(
        "\x1b[<0;12;5M\x1b[<32;13;5M\x1b[<32;15;6M\x1b[<0;15;6m\x1b[<65;10;4M\x1b[<65;10;4M",
        &mut out,
    );

    assert_eq!(out.len(), 4);
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::PointerDown {
            button: PointerButton::Primary,
            x,
            y,
            ..
        }) if x == Fixed::from_int(11) && y == Fixed::from_int(4)
    ));
    // Two consecutive drags coalesce into the latest coordinates.
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::PointerMove { x, y, .. })
            if x == Fixed::from_int(14) && y == Fixed::from_int(5)
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::PointerUp {
            button: PointerButton::Primary,
            x,
            y,
            ..
        }) if x == Fixed::from_int(14) && y == Fixed::from_int(5)
    ));
    // Two consecutive scroll-downs coalesce into dy = -2.
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Wheel { dx, dy, x, y })
            if dx == Fixed::ZERO
                && dy == Fixed::from_int(-2)
                && x == Fixed::from_int(9)
                && y == Fixed::from_int(3)
    ));
}

#[test]
fn decodes_ascii_cjk_and_split_bracketed_paste() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();
    decoder.decode("a你好\x1b[200~line1\r\n", &mut out);
    decoder.decode("line2\x1b[201~", &mut out);

    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::KeyA),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "a"
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "你好"
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "line1\nline2"
    ));
    assert!(out.is_empty());
}
