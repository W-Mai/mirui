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

#[test]
fn bracketed_paste_handles_split_end_marker_crlf_and_false_starts() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();

    // Split `\x1b[201~` across two chunks + split `\r` / `\n` across chunks.
    decoder.decode("\x1b[200~first\r", &mut out);
    decoder.decode("\nsecond\x1b[20", &mut out);
    assert!(out.is_empty());
    decoder.decode("1~z", &mut out);

    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "first\nsecond"
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::KeyZ),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "z"
    ));
    assert!(out.is_empty());

    // Split `\x1b[201~` across six single-byte chunks after a false-start prefix + CJK.
    decoder.decode("\x1b[200~a\x1b[20\x1b[2你好", &mut out);
    for piece in ["\x1b", "[", "2", "0", "1", "~"] {
        decoder.decode(piece, &mut out);
    }
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "a\x1b[20\x1b[2你好"
    ));
    assert!(out.is_empty());

    // Subsequent normal input works immediately (no lockup).
    decoder.decode("\x1b[B", &mut out);
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::ArrowDown),
            ..
        })
    ));
    assert!(out.is_empty());
}

#[test]
fn bracketed_paste_caps_heap_growth_and_recovers_cleanly() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();

    decoder.decode("\x1b[200~", &mut out);
    // Feed > MAX_PASTE_BYTES using multi-byte UTF-8 to verify UTF-8 boundary safety + cap.
    let block = "中".repeat(1024); // 3072 bytes per chunk
    for _ in 0..30 {
        decoder.decode(&block, &mut out);
    }
    decoder.decode("\x1b[201~k", &mut out);

    let Some(InputEvent::TextCommitted(pasted)) = out.pop_front() else {
        panic!("expected bounded TextCommitted from oversized paste");
    };
    assert!(pasted.text().len() <= MAX_PASTE_BYTES);
    assert!(pasted.text().len() > MAX_PASTE_BYTES - 4);
    assert!(pasted.text().chars().all(|c| c == '中'));

    // Keypress right after the oversized paste still decodes cleanly.
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::KeyK),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::TextCommitted(tc)) if tc.text() == "k"
    ));
    assert!(out.is_empty());
}

#[test]
fn malformed_sgr_and_unterminated_csi_do_not_corrupt_or_swallow_following_input() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();

    // 1. Malformed SGR-1006 with non-digit letter must not scan forward to `'m'` in `"commit"`.
    decoder.decode("\x1b[<0;12;34xcommit", &mut out);
    let committed: String = out
        .drain(..)
        .filter_map(|ev| match ev {
            InputEvent::TextCommitted(tc) => Some(tc.text().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(committed, "commit");

    // 2. Malformed SGR-1006 with extra parameter is dropped without emitting pointer events.
    decoder.decode("\x1b[<0;12;5;99M", &mut out);
    assert!(out.is_empty());

    // 3. Truncated SGR-1006 interrupted by valid CSI arrow preserves the arrow key.
    decoder.decode("\x1b[<0;12\x1b[A", &mut out);
    assert_eq!(out.len(), 1);
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::ArrowUp),
            ..
        })
    ));

    // 4. Unterminated CSI at end of chunk must not emit Escape or type literal `[1;5`.
    decoder.decode("\x1b[1;5", &mut out);
    assert!(out.is_empty());

    // 5. Unterminated private CSI followed by valid CSI preserves the valid key.
    decoder.decode("\x1b[?999\x1b[D", &mut out);
    assert_eq!(out.len(), 1);
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::ArrowLeft),
            ..
        })
    ));
}

#[test]
fn decodes_ss3_csi_u_alt_keys_and_host_focus() {
    let mut decoder = VtInputDecoder::new();
    let mut out = VecDeque::new();

    decoder.decode(
        "\x1bOA\x1bOP\x1bOM\x1bOZ\x1b[99;5u\x1bx\x1b[I\x1b[O",
        &mut out,
    );

    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::ArrowUp),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::F1),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            code: KEY_RETURN,
            physical: Some(PhysicalKey::NumpadEnter),
            ..
        })
    ));
    // Unknown SS3 `\x1bOZ` is consumed silently without emitting Escape or typing `OZ`.
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            code: KEY_C,
            physical: Some(PhysicalKey::KeyC),
            modifiers: Some(KeyModifiers { control: true, .. }),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::Key {
            physical: Some(PhysicalKey::KeyX),
            modifiers: Some(KeyModifiers { alt: true, .. }),
            ..
        })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::HostFocus { focused: true })
    ));
    assert!(matches!(
        out.pop_front(),
        Some(InputEvent::HostFocus { focused: false })
    ));
    assert!(out.is_empty());
}
