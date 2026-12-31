use super::*;

#[test]
fn base64_and_osc52_encode_plain_and_tmux_passthrough() {
    assert_eq!(base64_encode(b""), "");
    assert_eq!(base64_encode(b"f"), "Zg==");
    assert_eq!(base64_encode(b"fo"), "Zm8=");
    assert_eq!(base64_encode(b"foo"), "Zm9v");
    assert_eq!(base64_encode("你好".as_bytes()), "5L2g5aW9");

    let plain = encode_osc52_clipboard("hello", false);
    assert_eq!(plain, b"\x1b]52;c;aGVsbG8=\x07");

    let tmux = encode_osc52_clipboard("hello", true);
    assert_eq!(tmux, b"\x1bPtmux;\x1b\x1b]52;c;aGVsbG8=\x07\x1b\\");
}

#[test]
fn restore_sequences_unwind_all_enabled_protocols() {
    let flags = FLAG_RAW_MODE
        | FLAG_ALT_SCREEN
        | FLAG_MOUSE
        | FLAG_BRACKETED_PASTE
        | FLAG_FOCUS_CHANGE
        | FLAG_KITTY_KB
        | FLAG_MODE_2027;
    let mut buf = Vec::new();
    write_restore_sequences(&mut buf, flags, 0).unwrap();
    let s = String::from_utf8_lossy(&buf);
    assert!(s.contains("\x1b[?2027l"), "must disable Mode 2027: {s:?}");
    assert!(s.contains("\x1b[0m"), "must reset SGR: {s:?}");
    assert!(s.contains("\x1b[0 q"), "must reset DECSCUSR: {s:?}");
    assert!(s.contains("\x1b[?25h"), "must show cursor: {s:?}");
    assert!(s.contains("\x1b[?1049l"), "must leave alt screen: {s:?}");

    // Inline viewport (no alt screen) parks cursor cleanly below the inline region on exit.
    let mut inline_buf = Vec::new();
    write_restore_sequences(&mut inline_buf, FLAG_RAW_MODE | FLAG_MOUSE, 20).unwrap();
    let inline_s = String::from_utf8_lossy(&inline_buf);
    assert!(
        inline_s.contains("\x1b[20;1H\r\n"),
        "inline restore must park cursor below inline region: {inline_s:?}"
    );
    assert!(
        !inline_s.contains("\x1b[?1049l"),
        "inline restore must not leave alt screen: {inline_s:?}"
    );
}

#[test]
fn winsize_and_cell_metrics_compute_logical_pixel_aspect_safely() {
    use crate::render::texture::ColorFormat;
    use crate::surface::{CellMetrics, DisplayInfo};

    // 86x24 cells in 860x480 px => 10x20 cell => exact 0.5 aspect ratio (Q24.8 Fixed::HALF).
    assert_eq!(cell_aspect_from_winsize(86, 24, 860, 480), Fixed::HALF);
    // Slightly narrower 9.6x20 monospace font => 0.48.
    let aspect_48 = cell_aspect_from_winsize(80, 24, 768, 480);
    assert!(
        (aspect_48.to_f32() - 0.48).abs() < 0.01,
        "expected ~0.48, got {}",
        aspect_48.to_f32()
    );
    // Missing pixel dimensions or bogus PTY values fall back safely to 0.5.
    assert_eq!(cell_aspect_from_winsize(86, 24, 0, 0), Fixed::HALF);
    assert_eq!(cell_aspect_from_winsize(86, 24, 10, 4800), Fixed::HALF);
    assert_eq!(cell_aspect_from_winsize(86, 24, 8600, 480), Fixed::HALF);

    // CellMetrics::Native (1x1) preserves physical cell aspect (0.5), while VIRTUAL_8X16
    // already compensates via 2:1 cell height (0.5 * 16/8 == 1.0).
    assert_eq!(
        CellMetrics::Native.logical_pixel_aspect(Fixed::HALF),
        Fixed::HALF
    );
    assert_eq!(
        CellMetrics::VIRTUAL_8X16.logical_pixel_aspect(Fixed::HALF),
        Fixed::ONE
    );

    // DisplayInfo::effective_pixel_aspect guards against zero/negative inputs.
    let base = || DisplayInfo::new(80, 24, Fixed::ONE, ColorFormat::RGBA8888);
    assert_eq!(base().effective_pixel_aspect(), Fixed::ONE);
    assert_eq!(
        base()
            .with_pixel_aspect(Fixed::HALF)
            .effective_pixel_aspect(),
        Fixed::HALF
    );
    assert_eq!(
        base()
            .with_pixel_aspect(Fixed::ZERO)
            .effective_pixel_aspect(),
        Fixed::ONE
    );
    assert_eq!(
        base()
            .with_pixel_aspect(-Fixed::HALF)
            .effective_pixel_aspect(),
        Fixed::ONE
    );
}

#[test]
fn idle_wait_gating_skips_active_animation_frames_and_engages_after_quiet_streak() {
    // Active frames (idle_frames = 0 or 1) never block inside poll_event so FpsLimit paces 60/120 FPS cleanly.
    assert!(!should_wait_for_idle_input(true, true, false, 0));
    assert!(!should_wait_for_idle_input(true, true, false, 1));
    // Once consecutive quiet frames reach the threshold, interruptible idle wait engages.
    assert!(should_wait_for_idle_input(true, true, false, 2));
    assert!(should_wait_for_idle_input(true, true, false, 255));
    // Never block mid-drain, when suspended (no guard), or when a redraw is already pending.
    assert!(!should_wait_for_idle_input(false, true, false, 5));
    assert!(!should_wait_for_idle_input(true, false, false, 5));
    assert!(!should_wait_for_idle_input(true, true, true, 5));
}

#[test]
fn inline_insert_before_and_resize_emit_exact_scrollback_sequences() {
    // Case 1: Plenty of room below (origin=10, vp=4, term=80x24, insert 2 lines -> origin=12, no extra scroll).
    let mut buf = Vec::new();
    let origin =
        write_insert_before_sequences(&mut buf, 10, 4, 80, 24, &["line A", "line B"]).unwrap();
    assert_eq!(origin, 12);
    let s = String::from_utf8(buf).unwrap();
    assert_eq!(s, "\x1b[11;1H\x1b[0m\x1b[Jline A\x1b[K\r\nline B\x1b[K\r\n");

    // Case 2: At bottom of terminal (origin=20, vp=4, term=80x24, insert 2 lines -> origin stays 20,
    // emits `vp - 1 == 3` trailing `\r\n` so both flushed lines scroll cleanly above rows 20..24).
    let mut buf = Vec::new();
    let origin =
        write_insert_before_sequences(&mut buf, 20, 4, 80, 24, &["line 1", "line 2"]).unwrap();
    assert_eq!(origin, 20);
    let s = String::from_utf8(buf).unwrap();
    assert_eq!(
        s,
        "\x1b[21;1H\x1b[0m\x1b[Jline 1\x1b[K\r\nline 2\x1b[K\r\n\r\n\r\n\r\n"
    );

    // Case 3: Resize grow past bottom (origin=20, old=4 -> new=6, term=24 -> scrolls 2 rows, origin=18).
    let mut buf = Vec::new();
    let origin = write_resize_inline_sequences(&mut buf, 20, 4, 6, 24).unwrap();
    assert_eq!(origin, 18);
    assert_eq!(String::from_utf8(buf).unwrap(), "\x1b[24;1H\x1b[0m\r\n\r\n");

    // Case 4: Resize shrink (origin=18, old=6 -> new=4, term=24 -> clears trailing rows 23 & 24, origin=18).
    let mut buf = Vec::new();
    let origin = write_resize_inline_sequences(&mut buf, 18, 6, 4, 24).unwrap();
    assert_eq!(origin, 18);
    assert_eq!(
        String::from_utf8(buf).unwrap(),
        "\x1b[0m\x1b[23;1H\x1b[2K\x1b[24;1H\x1b[2K"
    );

    // Case 5: Wrapped long line (> term_cols) and embedded '\n' count exact visual rows.
    let mut buf = Vec::new();
    let origin =
        write_insert_before_sequences(&mut buf, 5, 4, 10, 24, &["0123456789abc", "x\ny"]).unwrap();
    // "0123456789abc" wraps to 2 visual rows in 10 cols; "x\ny" spans 2 visual rows -> +4 rows.
    assert_eq!(origin, 9);
}

#[test]
fn input_budget_prevents_render_starvation_while_guaranteeing_forward_progress() {
    // Must never yield before dispatching at least 1 event in a frame.
    assert!(!should_yield_input_budget(0, Duration::from_millis(100)));
    // Within both event count and time budget -> keep draining.
    assert!(!should_yield_input_budget(1, Duration::from_millis(1)));
    assert!(!should_yield_input_budget(
        MAX_EVENTS_PER_FRAME - 1,
        Duration::from_millis(3)
    ));
    // Exceeding time budget after >= 1 event -> yield to render immediately.
    assert!(should_yield_input_budget(1, MAX_POLL_BUDGET));
    // Exceeding per-frame event cap -> yield to render immediately.
    assert!(should_yield_input_budget(
        MAX_EVENTS_PER_FRAME,
        Duration::ZERO
    ));
}

#[test]
fn osc11_and_colorfgbg_parsers_detect_light_and_dark_terminals() {
    use crate::ui::ColorScheme;

    // 16-bit XTerm OSC 11 responses (ST and BEL terminators, with trailing DA1 sentinel).
    assert_eq!(
        parse_osc11_color_scheme(b"\x1b]11;rgb:0d0d/1111/1717\x1b\\\x1b[?62;c"),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        parse_osc11_color_scheme(b"\x1b]11;rgb:f8f8/f8f8/fafa\x07\x1b[?62;c"),
        Some(ColorScheme::Light)
    );
    // 1-digit and 2-digit channels per XParseColor.
    assert_eq!(
        parse_osc11_color_scheme(b"\x1b]11;rgb:f/f/f\x07"),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        parse_osc11_color_scheme(b"\x1b]11;rgb:10/10/14\x1b\\"),
        Some(ColorScheme::Dark)
    );
    // Malformed / missing OSC 11 returns None cleanly.
    assert_eq!(parse_osc11_color_scheme(b"\x1b[?62;c"), None);
    assert_eq!(parse_osc11_color_scheme(b"\x1b]11;rgb:zz/00/00\x07"), None);

    // $COLORFGBG parsing.
    assert_eq!(
        parse_colorfgbg_color_scheme("15;0"),
        Some(ColorScheme::Dark)
    );
    assert_eq!(
        parse_colorfgbg_color_scheme("0;15"),
        Some(ColorScheme::Light)
    );
    assert_eq!(
        parse_colorfgbg_color_scheme("15;default;7"),
        Some(ColorScheme::Light)
    );
    assert_eq!(parse_colorfgbg_color_scheme("invalid"), None);
}
