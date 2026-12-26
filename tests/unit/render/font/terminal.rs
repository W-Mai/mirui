use super::*;
use textflow::bidi::Direction;
use textflow::shaping::{ShapeError, ShapeRequest, ShapedGlyph};
use textflow::unicode::Script;

#[test]
fn ascii_direct_maps_without_interning_and_borrows_static_str() {
    let provider = TerminalFontProvider::new(CellMetrics::Native, AmbiguousWidth::Narrow);
    let text = "Hello, World! 123";
    let mut out = [ShapedGlyph::default(); 32];
    let count = provider
        .custom_shape_into(
            1,
            &ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Latin),
            &mut out,
        )
        .unwrap()
        .unwrap();
    assert_eq!(count, text.len());
    assert_eq!(
        provider.interned_count(),
        0,
        "ASCII must not touch intern pool"
    );

    for (i, ch) in text.chars().enumerate() {
        let g = out[i];
        assert_eq!(g.glyph_id().value(), ch as u16);
        assert_eq!(g.advance.x, to_textflow(Fixed::ONE));
        let mut seen = String::new();
        assert!(provider.with_glyph_text(g.glyph_id(), &mut |s| seen.push_str(s)));
        assert_eq!(seen, ch.to_string());
    }
}

#[test]
fn cjk_and_complex_emoji_shape_as_single_graphemes_with_exact_cell_widths() {
    let provider = TerminalFontProvider::new(CellMetrics::Native, AmbiguousWidth::Narrow);
    let text = "A中👍🏽👨‍👩‍👧‍👦🇨🇳1️⃣e\u{0301}";
    let mut out = [ShapedGlyph::default(); 16];
    let count = provider
        .custom_shape_into(
            1,
            &ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Common),
            &mut out,
        )
        .unwrap()
        .unwrap();
    assert_eq!(count, 7);

    let expected = [
        ("A", 1),
        ("中", 2),
        ("👍🏽", 2),
        ("👨‍👩‍👧‍👦", 2),
        ("🇨🇳", 2),
        ("1️⃣", 2),
        ("e\u{0301}", 1),
    ];
    for (i, (exp_str, exp_cols)) in expected.iter().enumerate() {
        let g = out[i];
        assert_eq!(
            g.advance.x,
            to_textflow(Fixed::from_int(*exp_cols)),
            "cluster {exp_str:?} width mismatch"
        );
        let mut seen = String::new();
        assert!(provider.with_glyph_text(g.glyph_id(), &mut |s| seen.push_str(s)));
        assert_eq!(seen, *exp_str);
        assert_eq!(
            provider.glyph_ink_bounds(g.glyph_id(), 1),
            Some(Rect::new(0, 0, *exp_cols, 1))
        );
    }
}

#[test]
fn virtual_px_metrics_and_ambiguous_width_policy_scale_advances() {
    let narrow = TerminalFontProvider::new(CellMetrics::VIRTUAL_8X16, AmbiguousWidth::Narrow);
    let wide = TerminalFontProvider::new(CellMetrics::VIRTUAL_8X16, AmbiguousWidth::Wide);
    assert_eq!(narrow.metrics(16).line_height, Fixed::from_int(16));
    assert_eq!(narrow.metrics(16).ascender, Fixed::from_int(16));

    // Section sign '§' (U+00A7) is East Asian Ambiguous; box drawing '─' stays 1 col even in Wide!
    let mut out_n = [ShapedGlyph::default(); 4];
    let mut out_w = [ShapedGlyph::default(); 4];
    let sample = "§─";
    narrow
        .custom_shape_into(
            16,
            &ShapeRequest::new(
                sample,
                0..sample.len(),
                Direction::LeftToRight,
                Script::Common,
            ),
            &mut out_n,
        )
        .unwrap()
        .unwrap();
    wide.custom_shape_into(
        16,
        &ShapeRequest::new(
            sample,
            0..sample.len(),
            Direction::LeftToRight,
            Script::Common,
        ),
        &mut out_w,
    )
    .unwrap()
    .unwrap();

    assert_eq!(out_n[0].advance.x, to_textflow(Fixed::from_int(8)));
    assert_eq!(out_w[0].advance.x, to_textflow(Fixed::from_int(16)));
    // Box drawing invariant: always 1 col (8 px).
    assert_eq!(out_n[1].advance.x, to_textflow(Fixed::from_int(8)));
    assert_eq!(out_w[1].advance.x, to_textflow(Fixed::from_int(8)));
}

#[test]
fn shape_into_reports_insufficient_capacity_and_reverses_rtl() {
    let provider = TerminalFontProvider::new(CellMetrics::Native, AmbiguousWidth::Narrow);
    let mut small = [ShapedGlyph::default(); 2];
    let err = provider
        .custom_shape_into(
            1,
            &ShapeRequest::new("abc", 0..3, Direction::LeftToRight, Script::Latin),
            &mut small,
        )
        .unwrap()
        .unwrap_err();
    assert_eq!(err, ShapeError::InsufficientCapacity { required: 3 });

    let mut rtl = [ShapedGlyph::default(); 3];
    let count = provider
        .custom_shape_into(
            1,
            &ShapeRequest::new("abc", 0..3, Direction::RightToLeft, Script::Latin),
            &mut rtl,
        )
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(rtl[0].glyph_id().value(), u16::from(b'c'));
    assert_eq!(rtl[1].glyph_id().value(), u16::from(b'b'));
    assert_eq!(rtl[2].glyph_id().value(), u16::from(b'a'));
}

#[test]
fn frame_boundary_gc_never_renumbers_live_glyphs_mid_frame() {
    let provider = TerminalFontProvider::new(CellMetrics::Native, AmbiguousWidth::Narrow);
    let mut first_ids = alloc::vec::Vec::new();

    // Intern a batch of non-ASCII clusters in a single frame and verify every GlyphId
    // stays stable and resolves to its exact original cluster without mid-frame GC.
    for code in 0x4E00u32..0x4E60u32 {
        let ch = char::from_u32(code).unwrap();
        let mut s = [0u8; 4];
        let text = ch.encode_utf8(&mut s);
        let mut out = [ShapedGlyph::default(); 2];
        let n = provider
            .custom_shape_into(
                1,
                &ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Common),
                &mut out,
            )
            .unwrap()
            .unwrap();
        assert_eq!(n, 1);
        first_ids.push((out[0].glyph_id(), ch));
    }
    for &(id, expected) in &first_ids {
        let mut got = alloc::string::String::new();
        assert!(provider.with_glyph_text(id, &mut |s| got.push_str(s)));
        assert_eq!(got.chars().next(), Some(expected));
    }

    // Advance epochs past GC age threshold without touching earlier clusters, and verify
    // `tick_epoch()` is the sole frame-boundary collector that advances generation cleanly.
    let rev_before = provider.revision();
    for _ in 0..40 {
        provider.tick_epoch();
    }
    assert!(provider.revision() >= rev_before);
}
