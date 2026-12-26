use super::*;
use textflow::unicode::WidthStability;

#[test]
fn internal_cell_is_20_bytes_and_copy() {
    assert_eq!(core::mem::size_of::<InternalCell>(), 20);
}

#[test]
fn wide_glyph_overwrite_heals_lead_and_continuation_both_ways() {
    let mut grid = DoubleCellGrid::new(6, 1);
    let full = CellClip::full(6, 1);

    // Place "中文" at cols 0..4.
    grid.write_cluster(
        0,
        0,
        full,
        "中",
        2,
        WidthStability::Stable,
        Color::rgb(255, 255, 255),
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );
    grid.write_cluster(
        2,
        0,
        full,
        "文",
        2,
        WidthStability::Stable,
        Color::rgb(255, 255, 255),
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), "中文");

    // Overwrite continuation of '中' (col 1) with 'X' -> col 0 must heal to Blank!
    grid.write_symbol(
        1,
        0,
        full,
        'X',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::PLAIN,
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), " X文");

    // Overwrite lead of '文' (col 2) with 'Y' -> col 3 must heal to Blank!
    grid.write_symbol(
        2,
        0,
        full,
        'Y',
        Color::rgb(255, 255, 255),
        None,
        GlyphStyle::PLAIN,
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), " XY");

    // Place wide glyph spanning boundary of another wide glyph at cols 1..3.
    grid.write_cluster(
        2,
        0,
        full,
        "字",
        2,
        WidthStability::Stable,
        Color::rgb(255, 255, 255),
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );
    grid.write_cluster(
        1,
        0,
        full,
        "👍🏽",
        2,
        WidthStability::TerminalDependent,
        Color::rgb(255, 255, 255),
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), " 👍🏽");
}

#[test]
fn wide_glyph_rejected_at_clip_or_grid_right_edge() {
    let mut grid = DoubleCellGrid::new(4, 1);
    let clip = CellClip {
        x0: 0,
        y0: 0,
        x1: 3,
        y1: 1,
    };
    // col 2 would spill into col 3 (outside clip x1=3) -> MUST be rejected!
    grid.write_cluster(
        2,
        0,
        clip,
        "中",
        2,
        WidthStability::Stable,
        Color::rgb(255, 255, 255),
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), "");

    // col 3 on 4-col grid -> MUST be rejected!
    grid.write_cluster(
        3,
        0,
        CellClip::full(4, 1),
        "中",
        2,
        WidthStability::Stable,
        Color::rgb(255, 255, 255),
        255,
        None,
        GlyphStyle::PLAIN,
        None,
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), "");
}

#[test]
fn clear_rect_heals_wide_glyphs_at_left_and_right_clip_boundaries() {
    let mut grid = DoubleCellGrid::new(6, 1);
    let full = CellClip::full(6, 1);
    for (col, sym) in [(0, "甲"), (2, "乙"), (4, "丙")] {
        grid.write_cluster(
            col,
            0,
            full,
            sym,
            2,
            WidthStability::Stable,
            Color::rgb(255, 255, 255),
            255,
            None,
            GlyphStyle::PLAIN,
            None,
        );
    }
    // Clear cols 1..5: cuts through right half of 甲 (col 1) and left half of 丙 (col 4)!
    grid.clear_rect(
        CellClip {
            x0: 1,
            y0: 0,
            x1: 5,
            y1: 1,
        },
        Color::rgb(0, 0, 0),
    );
    grid.verify_invariants().unwrap();
    assert_eq!(grid.row_text(0, false), "");
}

#[test]
fn deterministic_stress_random_writes_never_violate_wide_invariants() {
    let mut grid = DoubleCellGrid::new(16, 4);
    let full = CellClip::full(16, 4);
    let mut seed: u32 = 0x1234_5678;
    let mut next_u32 = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let wide_syms = ["中", "👍🏽", "👨‍👩‍👧‍👦", "🇨🇳"];
    for _ in 0..400 {
        let col = (next_u32() % 16) as u16;
        let row = (next_u32() % 4) as u16;
        match next_u32() % 4 {
            0 => {
                let sym = wide_syms[(next_u32() as usize) % wide_syms.len()];
                grid.write_cluster(
                    col,
                    row,
                    full,
                    sym,
                    2,
                    WidthStability::TerminalDependent,
                    Color::rgb(255, 255, 255),
                    255,
                    None,
                    GlyphStyle::PLAIN,
                    None,
                );
            }
            1 => {
                grid.write_symbol(
                    col,
                    row,
                    full,
                    'a',
                    Color::rgb(255, 255, 255),
                    None,
                    GlyphStyle::PLAIN,
                );
            }
            2 => {
                let x1 = (col + 1 + (next_u32() % 4) as u16).min(16);
                let y1 = (row + 1).min(4);
                grid.clear_rect(
                    CellClip {
                        x0: col,
                        y0: row,
                        x1,
                        y1,
                    },
                    Color::rgb(0, 0, 0),
                );
            }
            _ => {
                grid.write_cluster(
                    col,
                    row,
                    full,
                    "e\u{0301}",
                    1,
                    WidthStability::Stable,
                    Color::rgb(255, 255, 255),
                    255,
                    None,
                    GlyphStyle::BOLD,
                    Some("https://mirui.rs"),
                );
            }
        }
        grid.verify_invariants().unwrap();
    }
}

#[test]
fn inline_utf8_symbols_avoid_arena_and_partial_redraw_compaction_bounds_memory() {
    let mut grid = DoubleCellGrid::new(16, 4);
    let full = CellClip::full(16, 4);

    // 1. All 1..=4 byte clusters (ASCII, box-drawing, HalfBlock, Braille, CJK, single-codepoint
    //    emoji, and short combining clusters like `é`) must live 100% inline with 0 arena spans!
    for (col, (cluster, width)) in [
        ("A", 1u8),
        ("─", 1),
        ("▀", 1),
        ("⠋", 1),
        ("e\u{0301}", 1),
        ("你", 2),
        ("🚀", 2),
    ]
    .into_iter()
    .enumerate()
    {
        let c = (col as u16) * 2;
        if c + u16::from(width) <= 16 {
            grid.write_cluster(
                c,
                0,
                full,
                cluster,
                width,
                WidthStability::Stable,
                Color::rgb(255, 255, 255),
                255,
                None,
                GlyphStyle::PLAIN,
                None,
            );
        }
    }
    grid.commit();
    grid.verify_invariants().unwrap();
    assert!(
        grid.back.arena.is_empty() && grid.front.arena.is_empty(),
        "1..=4 byte clusters must live inline without touching ClusterArena"
    );
    assert_eq!(grid.inspect_cell(2, 0, true).unwrap().symbol(), "─");
    assert_eq!(grid.inspect_cell(4, 0, true).unwrap().symbol(), "▀");
    assert_eq!(grid.inspect_cell(6, 0, true).unwrap().symbol(), "⠋");
    assert_eq!(grid.inspect_cell(8, 0, true).unwrap().symbol(), "e\u{0301}");
    assert_eq!(grid.inspect_cell(10, 0, true).unwrap().symbol(), "你");
    assert_eq!(grid.inspect_cell(12, 0, true).unwrap().symbol(), "🚀");

    // 2. Repeated partial-redraw churn of distinct >4-byte grapheme clusters & hyperlinks must
    //    compact automatically on `commit()` and stay strictly bounded!
    for step in 0..400u32 {
        let cluster = format!("👍🏽\u{200D}{step}");
        let url = format!("https://example.com/{step}");
        grid.write_cluster(
            0,
            1,
            full,
            &cluster,
            2,
            WidthStability::TerminalDependent,
            Color::rgb(255, 255, 255),
            255,
            None,
            GlyphStyle::PLAIN,
            Some(&url),
        );
        grid.commit();
        grid.verify_invariants().unwrap();
    }
    assert_eq!(
        grid.inspect_cell(0, 1, true).unwrap().symbol(),
        "👍🏽\u{200D}399"
    );
    assert_eq!(
        grid.inspect_cell(0, 1, true).unwrap().hyperlink(),
        Some("https://example.com/399")
    );
    // Compaction keeps both arena spans and hyperlink URLs bounded (never 400!).
    assert!(
        grid.back.arena.spans.len() <= 64,
        "arena spans must compact under partial redraws, got {}",
        grid.back.arena.spans.len()
    );
    assert!(
        grid.back.links.urls.len() <= 32,
        "hyperlink URLs must compact under partial redraws, got {}",
        grid.back.links.urls.len()
    );
}
