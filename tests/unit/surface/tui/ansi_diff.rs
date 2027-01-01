use super::*;
use crate::render::text_style::{GlyphStyle, GlyphUnderline, UnderlineStyle};
use crate::surface::tui::cell_grid::CellClip;
use textflow::unicode::WidthStability;

#[test]
fn idle_frame_emits_zero_bytes_and_skips_dec2026() {
    let mut grid = DoubleCellGrid::new(10, 2);
    let mut enc = AnsiDiffEncoder::new();
    grid.write_symbol(
        0,
        0,
        CellClip::full(10, 2),
        'A',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::PLAIN,
    );
    let first = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    assert!(first.starts_with(b"\x1b[?2026h"));
    assert!(first.ends_with(b"\x1b[?2026l"));
    grid.commit();

    // Exact same frame -> 0 bytes!
    let second = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    assert!(second.is_empty(), "idle frame must emit 0 bytes");
}

#[test]
fn bold_dim_mutual_reset_reemits_surviving_attribute() {
    let mut grid = DoubleCellGrid::new(4, 1);
    let full = CellClip::full(4, 1);
    let bold_dim = GlyphStyle::BOLD | GlyphStyle::DIM;
    grid.write_symbol(0, 0, full, 'A', Color::rgb(255, 255, 255), None, bold_dim);
    // Clearing BOLD while keeping DIM must emit `22;2` (not just `22`)!
    grid.write_symbol(
        1,
        0,
        full,
        'B',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::DIM,
    );
    // Clearing DIM while turning on BOLD must emit `22;1`!
    grid.write_symbol(
        2,
        0,
        full,
        'C',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::BOLD,
    );

    let mut enc = AnsiDiffEncoder::new();
    let out = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        out.contains("\x1b[22;2mB"),
        "clearing BOLD with DIM active must emit 22;2, got {out:?}"
    );
    assert!(
        out.contains("\x1b[22;1mC"),
        "clearing DIM with BOLD active must emit 22;1, got {out:?}"
    );
}

#[test]
fn undercurl_underline_rgb_osc8_and_column_drift_firewall() {
    let mut grid = DoubleCellGrid::new(10, 1);
    let full = CellClip::full(10, 1);
    let curly = GlyphStyle::PLAIN.with_underline(GlyphUnderline {
        style: UnderlineStyle::Curly,
        color: Some(Color::rgb(255, 64, 32)),
    });
    grid.write_cluster(
        0,
        0,
        full,
        "👍🏽",
        2,
        WidthStability::TerminalDependent,
        Color::rgb(255, 255, 255),
        255,
        None,
        curly,
        Some("https://mirui.rs"),
    );
    grid.write_symbol(
        2,
        0,
        full,
        'Z',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::PLAIN,
    );

    let mut enc = AnsiDiffEncoder::new();
    let out = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        out.contains("4:3"),
        "expected curly undercurl CSI 4:3, got {out:?}"
    );
    assert!(
        out.contains("58:2::255:64:32"),
        "expected ITU T.416 underline RGB CSI 58:2::255:64:32, got {out:?}"
    );
    assert!(
        out.contains("\x1b]8;;https://mirui.rs\x1b\\"),
        "expected OSC 8 open, got {out:?}"
    );
    assert!(
        out.contains("\x1b[1;3H"),
        "Column-Drift Firewall must explicitly re-anchor at col 3 (1-based) after TerminalDependent cluster, got {out:?}"
    );
}

#[test]
fn color_quantization_modes_ansi256_ansi16_and_monochrome() {
    let mut grid = DoubleCellGrid::new(2, 1);
    let full = CellClip::full(2, 1);
    grid.write_symbol(
        0,
        0,
        full,
        'X',
        Color::rgb(255, 85, 85),
        Some(Color::rgb(0, 0, 170)),
        GlyphStyle::PLAIN,
    );

    let mut enc = AnsiDiffEncoder::new();
    let a256 = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::Ansi256, false, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        a256.contains("38;5;") && a256.contains("48;5;"),
        "Ansi256: {a256:?}"
    );

    let a16 = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::Ansi16, false, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        a16.contains("91") && a16.contains("44"),
        "Ansi16 bright red on blue: {a16:?}"
    );

    let mono = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::Monochrome, false, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        !mono.contains("38;") && !mono.contains("48;"),
        "Monochrome NO_COLOR must not emit RGB/indexed colour codes: {mono:?}"
    );
}

#[test]
fn steady_state_diff_is_zero_alloc() {
    let mut grid = DoubleCellGrid::new(40, 10);
    let full = CellClip::full(40, 10);
    let mut enc = AnsiDiffEncoder::new();

    // Warm up front/back/encoder buffers once.
    grid.write_symbol(
        5,
        2,
        full,
        'A',
        Color::rgb(120, 200, 255),
        None,
        GlyphStyle::BOLD,
    );
    let _ = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    grid.commit();

    // Steady-state update + diff + commit must allocate 0 bytes!
    let allocs = mirui_test_support::alloc_track::tracked_allocations(|| {
        grid.write_symbol(
            5,
            2,
            full,
            'B',
            Color::rgb(255, 200, 120),
            None,
            GlyphStyle::ITALIC,
        );
        let bytes = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
        assert!(!bytes.is_empty());
        grid.commit();
    });
    assert_eq!(
        allocs, 0,
        "steady-state ANSI diff + grid commit must perform 0 heap allocations, got {allocs}"
    );
}

#[test]
fn kitty_image_applies_inline_row_origin_and_emits_delete_when_removed() {
    use crate::surface::tui::cell_grid::InlineImageProtocol;

    let mut grid = DoubleCellGrid::new(20, 6);
    let mut enc = AnsiDiffEncoder::new();
    let rgba = alloc::vec![255u8; 2 * 2 * 4];
    assert!(grid.push_inline_image(InlineImageProtocol::Kitty, 1, 1, 4, 2, 2, 2, &rgba));

    // Inline row_origin = 5, image row = 1 -> cursor must move to 1-based row 5 + 1 + 1 = 7, col 2!
    let frame1 = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 5, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        frame1.contains("\x1b[7;2H\x1b_Ga=T"),
        "Kitty image must apply inline row_origin to CUP placement, got {frame1:?}"
    );
    grid.commit();

    // Next frame clears the back buffer (removing the Kitty image) -> encoder must emit Kitty delete!
    grid.clear_rect(CellClip::full(20, 6), Color::rgb(0, 0, 0));
    let frame2 = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 5, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        frame2.contains("\x1b_Ga=d,d=A,q=2\x1b\\"),
        "Removing Kitty image must emit Kitty delete command, got {frame2:?}"
    );
}

#[test]
fn inline_image_queue_partial_punch_tint_and_compaction_stay_bounded() {
    use crate::surface::tui::cell_grid::InlineImageProtocol;

    let mut grid = DoubleCellGrid::new(20, 10);
    // 8 cols x 4 rows image at (2, 2), 16x16 RGBA (2x4 pixels per cell).
    let rgba = alloc::vec![200u8; 16 * 16 * 4];
    assert!(grid.push_inline_image(InlineImageProtocol::Kitty, 2, 2, 8, 4, 16, 16, &rgba));
    // Static second image at (12, 2) that stays untouched while the first updates 200 times.
    let static_rgba = alloc::vec![100u8; 8 * 8 * 4];
    assert!(grid.push_inline_image(InlineImageProtocol::Kitty, 12, 2, 4, 2, 8, 8, &static_rgba));

    // Partially punch the right half of image #1 via opaque clear_rect -> alpha zeroed only there.
    grid.clear_rect(
        CellClip {
            x0: 6,
            y0: 2,
            x1: 10,
            y1: 6,
        },
        Color::rgb(0, 0, 0),
    );
    assert_eq!(grid.back_images.items.len(), 2);
    let img0 = grid.back_images.items[0];
    let bytes = grid.back_images.bytes_for(&img0);
    // Left pixel (x=0, y=0) stays opaque; right pixel (x=12, y=0) is punched to alpha=0.
    assert_eq!(bytes[3], 200);
    assert_eq!(bytes[12 * 4 + 3], 0);

    // Semi-transparent backdrop dims remaining opaque pixels without resurrecting punched pixels.
    grid.fill_rect(CellClip::full(20, 10), Color::rgba(0, 0, 0, 128), 255);
    let bytes_tinted = grid.back_images.bytes_for(&grid.back_images.items[0]);
    assert!(
        bytes_tinted[0] < 130 && bytes_tinted[0] > 70,
        "semi-transparent overlay must dim uncovered pixels, got r={}",
        bytes_tinted[0]
    );
    assert_eq!(
        bytes_tinted[12 * 4 + 3],
        0,
        "punched transparent pixels must stay transparent after backdrop tint"
    );

    // 200 frames of replacing image #1 while image #2 stays static must compact in-place cleanly.
    let expected_total = rgba.len() + static_rgba.len();
    for _ in 0..200 {
        grid.clear_rect(
            CellClip {
                x0: 2,
                y0: 2,
                x1: 10,
                y1: 6,
            },
            Color::rgb(10, 10, 10),
        );
        assert!(grid.push_inline_image(InlineImageProtocol::Kitty, 2, 2, 8, 4, 16, 16, &rgba));
        assert_eq!(grid.back_images.items.len(), 2);
        assert_eq!(
            grid.back_images.rgba.len(),
            expected_total,
            "partial redraw replacement must compact RGBA storage without fragmentation"
        );
    }

    // Split partial punches covering left half then right half must evict the zombie image.
    grid.clear_rect(
        CellClip {
            x0: 2,
            y0: 2,
            x1: 6,
            y1: 6,
        },
        Color::rgb(0, 0, 0),
    );
    assert_eq!(grid.back_images.items.len(), 2);
    grid.clear_rect(
        CellClip {
            x0: 6,
            y0: 2,
            x1: 10,
            y1: 6,
        },
        Color::rgb(0, 0, 0),
    );
    assert_eq!(
        grid.back_images.items.len(),
        1,
        "image punched 100% transparent across split partial redraws must be evicted"
    );
    assert_eq!(grid.back_images.rgba.len(), static_rgba.len());
}

#[test]
fn sixel_removal_erases_stale_cells_text_punches_sixel_and_wide_sixel_reuses_scratch() {
    use crate::surface::tui::cell_grid::InlineImageProtocol;

    let mut grid = DoubleCellGrid::new(90, 6);
    let mut enc = AnsiDiffEncoder::new();
    let full = CellClip::full(90, 6);
    grid.clear_rect(full, Color::rgb(12, 14, 20));
    grid.commit();
    let _ = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    grid.commit();

    // 1. Wide Sixel (> 256 px wide -> 320x12) triggers scratch band buffer on first frame,
    //    then reuses it with 0 steady-state heap allocations on subsequent frames.
    let wide_rgba = alloc::vec![220u8; 320 * 12 * 4];
    assert!(grid.push_inline_image(InlineImageProtocol::Sixel, 2, 1, 80, 2, 320, 12, &wide_rgba));
    let frame1 = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    assert!(!frame1.is_empty());
    grid.commit();

    // Writing non-blank text over Sixel punches those cells from the Sixel payload.
    grid.write_symbol(
        4,
        1,
        full,
        'X',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::PLAIN,
    );
    let img = grid.back_images.items[0];
    let bytes = grid.back_images.bytes_for(&img);
    // Cell col 4 is dx=2 into image (col 2..82, 4 px/col -> px 8..12) -> punched to alpha=0!
    assert_eq!(bytes[8 * 4 + 3], 0);
    // Uncovered cell col 2 (dx=0 -> px 0) stays opaque!
    assert_eq!(bytes[3], 220);

    // Steady-state wide Sixel re-encoding must perform 0 heap allocations.
    let _ = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    grid.commit();
    let allocs = crate::test_support::tracked_allocations(|| {
        grid.clear_rect(
            CellClip {
                x0: 2,
                y0: 1,
                x1: 82,
                y1: 3,
            },
            Color::rgb(12, 14, 20),
        );
        assert!(grid.push_inline_image(
            InlineImageProtocol::Sixel,
            2,
            1,
            80,
            2,
            320,
            12,
            &wide_rgba
        ));
        let bytes = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
        assert!(!bytes.is_empty());
        grid.commit();
    });
    assert_eq!(
        allocs, 0,
        "steady-state wide Sixel encoding (>256px) must allocate 0 bytes, got {allocs}"
    );

    // 2. Clearing Sixel over unchanged blank cells must still emit cell redraws to erase Sixel.
    grid.clear_rect(full, Color::rgb(12, 14, 20));
    let erase = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    assert!(
        !erase.is_empty(),
        "removing Sixel over unchanged cell backgrounds must emit cell redraw bytes"
    );
    assert!(
        !erase.windows(2).any(|w| w == b"\x1bP"),
        "cleared Sixel frame must not emit a new Sixel DCS"
    );
    grid.commit();

    // 3. Rewriting a cell under an unchanged Sixel image must re-emit ONLY Sixel (not duplicate
    //    unrelated unchanged Kitty images).
    let sixel_px = alloc::vec![200u8; 8 * 6 * 4];
    let kitty_px = alloc::vec![180u8; 8 * 8 * 4];
    assert!(grid.push_inline_image(InlineImageProtocol::Sixel, 2, 1, 2, 1, 8, 6, &sixel_px));
    assert!(grid.push_inline_image(InlineImageProtocol::Kitty, 20, 1, 2, 1, 8, 8, &kitty_px));
    let both = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    assert!(both.windows(2).any(|w| w == b"\x1bP"));
    assert!(both.windows(6).any(|w| w == b"\x1b_Ga=T"));
    grid.commit();

    // Mutate cell background directly under Sixel (keeping `back_images` unchanged ->
    // `images_unchanged() == true`) and verify Sixel is re-emitted while Kitty is NOT duplicated.
    grid.back_images.copy_from(&grid.front_images);
    grid.write_symbol(
        2,
        1,
        full,
        ' ',
        Color::rgb(255, 255, 255),
        Some(Color::rgb(40, 50, 60)),
        GlyphStyle::PLAIN,
    );
    let cell_over_sixel = enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None);
    assert!(
        cell_over_sixel.windows(2).any(|w| w == b"\x1bP"),
        "cell redraw over unchanged Sixel must re-emit Sixel overlay"
    );
    assert!(
        !cell_over_sixel.windows(6).any(|w| w == b"\x1b_Ga=T"),
        "Sixel-only re-emission must NOT duplicate unrelated unchanged Kitty images"
    );

    // 4. Duplicate punch of already-punched cells must not falsely bump image generation,
    //    and punching all remaining cells evicts in O(1) via `visible_pixels`.
    grid.commit();
    grid.back_images.copy_from(&grid.front_images);
    let left_half = CellClip {
        x0: 2,
        y0: 1,
        x1: 3,
        y1: 2,
    };
    grid.punch_inline_images(left_half);
    grid.commit();
    grid.back_images.copy_from(&grid.front_images);
    grid.punch_inline_images(left_half);
    assert!(
        grid.images_unchanged(),
        "re-punching an already-transparent cell region must not bump generation"
    );
    grid.punch_inline_images(CellClip {
        x0: 3,
        y0: 1,
        x1: 4,
        y1: 2,
    });
    assert!(
        !grid.back_images.has_sixel(),
        "punching the final visible cell must evict the Sixel image via visible_pixels == 0"
    );

    // 5. Checked 32-bit-safe dimensions reject overflow cleanly without panicking.
    assert!(!grid.push_inline_image(
        InlineImageProtocol::Kitty,
        0,
        0,
        1,
        1,
        u16::MAX,
        u16::MAX,
        &[255; 16],
    ));
}

#[test]
fn theme_ansi16_round_trips_palette_with_zero_drift_and_distinct_surface_roles() {
    use crate::ui::theme::{ANSI16_PALETTE, ColorToken, Theme};

    let theme = Theme::ansi16();
    let tokens = [
        ColorToken::Primary,
        ColorToken::OnPrimary,
        ColorToken::Secondary,
        ColorToken::OnSecondary,
        ColorToken::Tertiary,
        ColorToken::OnTertiary,
        ColorToken::Surface,
        ColorToken::OnSurface,
        ColorToken::SurfaceVariant,
        ColorToken::OnSurfaceVariant,
        ColorToken::Success,
        ColorToken::Error,
        ColorToken::Outline,
        ColorToken::Shadow,
        ColorToken::Focus,
    ];
    for token in tokens {
        let c = theme.resolve(token);
        let idx = rgb_to_ansi16(c.r, c.g, c.b);
        assert_eq!(
            (c.r, c.g, c.b),
            ANSI16_PALETTE[usize::from(idx)],
            "Theme::ansi16() token {token:?} must match ANSI16_PALETTE[{idx}] with zero quantization drift"
        );
    }

    let idx = |t: ColorToken| {
        let c = theme.resolve(t);
        rgb_to_ansi16(c.r, c.g, c.b)
    };
    assert_ne!(idx(ColorToken::Surface), idx(ColorToken::SurfaceVariant));
    assert_ne!(idx(ColorToken::SurfaceVariant), idx(ColorToken::Outline));
    assert_ne!(idx(ColorToken::Outline), idx(ColorToken::OnSurface));
    assert_ne!(idx(ColorToken::Surface), idx(ColorToken::OnSurface));
}

#[test]
fn monochrome_relative_luminance_is_symmetric_across_dark_and_light_themes() {
    use crate::ui::theme::{ColorToken, Theme};

    for theme in [Theme::dark(), Theme::light()] {
        let mut grid = DoubleCellGrid::new(6, 1);
        let full = CellClip::full(6, 1);
        grid.clear_rect(full, theme.resolve(ColorToken::Surface));
        // Col 0: normal text on Surface -> no reverse, no dim.
        grid.write_symbol(
            0,
            0,
            full,
            'N',
            theme.resolve(ColorToken::OnSurface),
            Some(theme.resolve(ColorToken::Surface)),
            GlyphStyle::PLAIN,
        );
        // Col 1: muted text on Surface -> dim (SGR 2), no reverse.
        grid.write_symbol(
            1,
            0,
            full,
            'M',
            theme.resolve(ColorToken::OnSurfaceVariant),
            Some(theme.resolve(ColorToken::Surface)),
            GlyphStyle::PLAIN,
        );
        // Col 2: subtle card SurfaceVariant -> normal text, NO reverse.
        grid.write_symbol(
            2,
            0,
            full,
            'C',
            theme.resolve(ColorToken::OnSurface),
            Some(theme.resolve(ColorToken::SurfaceVariant)),
            GlyphStyle::PLAIN,
        );
        // Col 3: contrasting Primary button -> reverse video (SGR 7).
        grid.write_symbol(
            3,
            0,
            full,
            'B',
            theme.resolve(ColorToken::OnPrimary),
            Some(theme.resolve(ColorToken::Primary)),
            GlyphStyle::PLAIN,
        );

        let mut enc = AnsiDiffEncoder::new();
        let out = String::from_utf8(
            enc.encode(&grid, ResolvedTuiColor::Monochrome, false, 0, None)
                .to_vec(),
        )
        .unwrap();
        assert!(
            !out.contains("38;") && !out.contains("48;"),
            "Monochrome on {:?} must emit zero colour sequences: {out:?}",
            theme.info().id
        );
        assert!(
            out.contains("\x1b[39;49mN"),
            "Normal text on {:?} surface must not be reversed or dimmed: {out:?}",
            theme.info().id
        );
        assert!(
            out.contains("\x1b[2mM"),
            "Muted OnSurfaceVariant text on {:?} must enable SGR 2 dim: {out:?}",
            theme.info().id
        );
        assert!(
            out.contains("\x1b[22mC"),
            "SurfaceVariant card on {:?} must clear dim and stay un-reversed: {out:?}",
            theme.info().id
        );
        assert!(
            out.contains("\x1b[7mB"),
            "Contrasting Primary button on {:?} must enable SGR 7 reverse: {out:?}",
            theme.info().id
        );
        assert!(
            out.contains("\x1b[27m "),
            "Trailing blank Surface cell on {:?} must clear SGR 7 reverse: {out:?}",
            theme.info().id
        );
    }
}

#[test]
fn transparent_bg_emits_sgr49_for_base_surface_preserves_fills_and_is_zero_alloc() {
    use crate::ui::theme::{ColorToken, Theme};

    let dark = Theme::dark();
    let light = Theme::light();
    let surface = dark.resolve(ColorToken::Surface);
    let surface_var = dark.resolve(ColorToken::SurfaceVariant);
    let secondary = dark.resolve(ColorToken::Secondary);
    let rgb = |c: Color| format!("{};{};{}", c.r, c.g, c.b);
    let mut grid = DoubleCellGrid::new(6, 2);
    let full = CellClip::full(6, 2);
    grid.clear_rect(full, surface);
    // Col 0: text on base Surface -> bg must emit SGR 49.
    grid.write_symbol(
        0,
        0,
        full,
        'S',
        dark.resolve(ColorToken::OnSurface),
        Some(surface),
        GlyphStyle::PLAIN,
    );
    // Col 1: explicit SurfaceVariant card -> bg keeps its explicit RGB.
    grid.write_symbol(
        1,
        0,
        full,
        'C',
        dark.resolve(ColorToken::OnSurface),
        Some(surface_var),
        GlyphStyle::PLAIN,
    );
    // Col 2: foreground matching base_bg RGB on Secondary bg -> fg MUST stay explicit 38;2;...
    grid.write_symbol(2, 0, full, 'F', surface, Some(secondary), GlyphStyle::PLAIN);

    let mut enc = AnsiDiffEncoder::new();
    let frame1 = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, true, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        frame1.contains("49mS"),
        "Surface cell with transparent_bg must emit SGR 49: {frame1:?}"
    );
    let bg_surface_sgr = format!("48;2;{}", rgb(surface));
    assert!(
        !frame1.contains(&bg_surface_sgr),
        "Base Surface RGB must not be emitted as background when transparent_bg=true: {frame1:?}"
    );
    let card_sgr = format!("48;2;{}mC", rgb(surface_var));
    assert!(
        frame1.contains(&card_sgr),
        "Explicit SurfaceVariant card must preserve its background colour: {frame1:?}"
    );
    let fg_matches_base_sgr = format!("38;2;{};48;2;{}mF", rgb(surface), rgb(secondary));
    assert!(
        frame1.contains(&fg_matches_base_sgr),
        "Foreground matching base_bg RGB must remain explicit fg colour: {frame1:?}"
    );
    grid.commit();

    // Idle frame with transparent_bg still emits 0 bytes.
    assert!(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, true, 0, None)
            .is_empty(),
        "idle transparent_bg frame must emit 0 bytes"
    );

    // Steady-state partial redraw with transparent_bg performs 0 heap allocations.
    let allocs = mirui_test_support::alloc_track::tracked_allocations(|| {
        grid.write_symbol(
            0,
            0,
            full,
            'T',
            dark.resolve(ColorToken::OnSurface),
            Some(surface),
            GlyphStyle::PLAIN,
        );
        let bytes = enc.encode(&grid, ResolvedTuiColor::TrueColor, true, 0, None);
        assert!(!bytes.is_empty());
        grid.commit();
    });
    assert_eq!(
        allocs, 0,
        "steady-state transparent_bg diff must allocate 0 bytes, got {allocs}"
    );

    // Toggling transparent_bg off forces a full redraw emitting explicit surface RGB again.
    let opaque = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, false, 0, None)
            .to_vec(),
    )
    .unwrap();
    assert!(
        opaque.contains(&bg_surface_sgr),
        "Disabling transparent_bg must re-emit explicit surface background: {opaque:?}"
    );
    grid.commit();

    // Live switch to Light theme under transparent_bg updates base_bg to light.Surface.
    let light_surface = light.resolve(ColorToken::Surface);
    grid.clear_rect(full, light_surface);
    let light_out = String::from_utf8(
        enc.encode(&grid, ResolvedTuiColor::TrueColor, true, 0, None)
            .to_vec(),
    )
    .unwrap();
    let light_bg_sgr = format!("48;2;{}", rgb(light_surface));
    assert!(
        light_out.contains("49m") && !light_out.contains(&light_bg_sgr),
        "Switching base surface to light theme must emit SGR 49 for new base_bg: {light_out:?}"
    );
}
