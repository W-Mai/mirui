use super::*;
#[cfg(feature = "complex-scripts")]
use textflow::shaping::TextRange;
use textflow::shaping::{ShapeRequest, Typeface};
use textflow::{bidi::Direction, unicode::Script};

const FONT: &[u8] = include_bytes!("../../../src/gallery/demos/assets/misans_ui.mirx");
const ARABIC_FONT: &[u8] =
    include_bytes!("../../../src/gallery/demos/assets/typography_arabic.mirx");
#[cfg(feature = "complex-scripts")]
const DEVANAGARI_FONT: &[u8] =
    include_bytes!("../../../src/gallery/demos/assets/typography_devanagari.mirx");
#[cfg(feature = "complex-scripts")]
const THAI_FONT: &[u8] = include_bytes!("../../../src/gallery/demos/assets/typography_thai.mirx");

fn source() -> MirxGlyphSource<'static> {
    let reader = ::mirx::Reader::open(FONT).unwrap();
    let chunk = reader
        .chunks()
        .find(|chunk| chunk.chunk_type() == ::mirx::ChunkType::FONT)
        .unwrap();
    let face = chunk
        .font(&::mirx::reader::PayloadLimits::HOST)
        .unwrap()
        .unwrap();
    MirxGlyphSource::new(FontId::new(17), face)
}

fn source_from(bytes: &'static [u8], id: u64) -> MirxGlyphSource<'static> {
    let reader = ::mirx::Reader::open(bytes).unwrap();
    let chunk = reader
        .chunks()
        .find(|chunk| chunk.chunk_type() == ::mirx::ChunkType::FONT)
        .unwrap();
    let face = chunk
        .font(&::mirx::reader::PayloadLimits::HOST)
        .unwrap()
        .unwrap();
    MirxGlyphSource::new(FontId::new(id), face)
}

#[test]
fn exposes_stable_identity_metrics_and_cmap() {
    let source = source();
    let metrics = source.metrics().unwrap();
    assert_eq!(source.id(), FontId::new(17));
    assert!(metrics.units_per_em > 0);
    assert!(metrics.ascender > 0);
    assert!(metrics.descender < 0);
    assert!(source.glyph_for('A').unwrap().is_some());
    assert!(source.glyph_for('\u{10ffff}').unwrap().is_none());
}

#[test]
fn covers_every_scalar_in_a_grapheme() {
    let source = source_from(ARABIC_FONT, 18);
    let typeface = source.typeface(48);

    assert!(typeface.covers("مَ").unwrap());
    assert!(!typeface.covers("م\u{10ffff}").unwrap());
}

#[test]
fn typeface_normalizes_face_metrics_to_ppem() {
    let source = source();
    let raw = source.metrics().unwrap();
    let scaled = source.typeface(24).metrics().unwrap();
    let units_per_em = i32::from(raw.units_per_em);
    assert_eq!(scaled.units_per_em, raw.units_per_em);
    assert_eq!(scaled.ascender, raw.ascender * 24 / units_per_em);
    assert_eq!(scaled.descender, raw.descender * 24 / units_per_em);
    assert_eq!(scaled.line_gap, raw.line_gap * 24 / units_per_em);
}

#[test]
fn reads_shaping_backed_advances_without_an_owned_font() {
    let mut hhea = [0; 36];
    hhea[34..36].copy_from_slice(&2_u16.to_be_bytes());
    let mut maxp = [0; 6];
    maxp[4..6].copy_from_slice(&3_u16.to_be_bytes());
    let hmtx = [0x01, 0x2c, 0, 0, 0x02, 0x58, 0, 0, 0, 0];
    assert_eq!(horizontal_advance_tables(&hhea, &hmtx, &maxp, 0), Ok(300));
    assert_eq!(horizontal_advance_tables(&hhea, &hmtx, &maxp, 1), Ok(600));
    assert_eq!(horizontal_advance_tables(&hhea, &hmtx, &maxp, 2), Ok(600));
    assert_eq!(
        horizontal_advance_tables(&hhea, &hmtx[..9], &maxp, 2),
        Err(FontAccessError::Malformed)
    );
}

#[test]
fn reads_horizontal_format_zero_kerning() {
    let table = [
        0, 0, 0, 1, 0, 0, 0, 20, 0, 1, 0, 1, 0, 6, 0, 0, 0, 0, 0, 4, 0, 7, 0xff, 0xec,
    ];
    assert_eq!(legacy_kerning_table(&table, 4, 7), Ok(-20));
    assert_eq!(legacy_kerning_table(&table, 4, 8), Ok(0));
}

#[cfg(not(feature = "complex-scripts"))]
#[test]
fn complex_scripts_disabled_shapes_simple_latin_and_rejects_arabic() {
    let source = source();
    let typeface = source.typeface(24);
    assert!(!typeface.supports_complex_shaping());
    let request = ShapeRequest::new("AV", 0..2, Direction::LeftToRight, Script::Latin);
    let mut glyphs = [textflow::shaping::ShapedGlyph::default(); 2];
    assert_eq!(typeface.shape_into(&request, &mut glyphs).unwrap(), 2);

    let arabic_source = source_from(ARABIC_FONT, 18);
    let arabic_typeface = arabic_source.typeface(48);
    let text = "مَرْحَبًا";
    let arabic_req = ShapeRequest::new(text, 0..text.len(), Direction::RightToLeft, Script::Arabic);
    let mut arabic_glyphs = [textflow::shaping::ShapedGlyph::default(); 16];
    assert_eq!(
        arabic_typeface.shape_into(&arabic_req, &mut arabic_glyphs),
        Err(ShapeError::UnsupportedScript {
            script: Script::Arabic,
        })
    );
}

#[cfg(feature = "complex-scripts")]
#[test]
fn shapes_mirx_cmap_hmtx_and_pair_positioning_into_caller_storage() {
    let source = source();
    let typeface = source.typeface(24);
    let request = ShapeRequest::new("AV", 0..2, Direction::LeftToRight, Script::Latin);
    let mut glyphs = [textflow::shaping::ShapedGlyph::default(); 2];
    assert_eq!(typeface.shape_into(&request, &mut glyphs).unwrap(), 2);
    assert_eq!(
        glyphs[0].glyph_id(),
        source.glyph_for('A').unwrap().unwrap()
    );
    assert_eq!(
        glyphs[1].glyph_id(),
        source.glyph_for('V').unwrap().unwrap()
    );
    let source_advance = source
        .glyph_advance(source.glyph_for('A').unwrap().unwrap())
        .unwrap()
        .x;
    let units_per_em = i32::from(source.metrics().unwrap().units_per_em);
    assert!(glyphs[0].advance.x < source_advance * 24 / units_per_em);
    assert_eq!(typeface.ppem(), 24);
    assert!(glyphs.iter().all(|glyph| glyph.advance.x > 0));
}

#[cfg(feature = "complex-scripts")]
#[test]
fn shapes_arabic_forms_marks_and_rtl_order_from_mirx() {
    let source = source_from(ARABIC_FONT, 18);
    let typeface = source.typeface(48);
    let text = "مَرْحَبًا بِالْعَالَمِ";
    let request = ShapeRequest::new(text, 0..text.len(), Direction::RightToLeft, Script::Arabic);
    let mut glyphs = [textflow::shaping::ShapedGlyph::default(); 32];
    let count = typeface.shape_into(&request, &mut glyphs).unwrap();

    assert_eq!(count, 22);
    assert_eq!(glyphs[0].glyph_id(), GlyphId::new(46));
    assert_eq!(glyphs[0].advance.x, 0);
    assert_eq!(glyphs[0].offset, FlowPoint { x: 3219, y: -233 });
    assert_eq!(glyphs[0].cluster, glyphs[1].cluster);
    assert_eq!(glyphs[14].glyph_id(), GlyphId::new(44));
    assert_eq!(glyphs[14].advance.x, 0);
    assert_eq!(glyphs[14].offset, FlowPoint { x: -86, y: -4042 });
    assert_eq!(glyphs[18].offset, FlowPoint { x: -135, y: -3944 });
    assert_eq!(glyphs[19].offset, FlowPoint { x: -737, y: 0 });
    assert_eq!(glyphs[21].glyph_id(), GlyphId::new(29));
    assert!(
        glyphs[..count]
            .iter()
            .filter(|glyph| matches!(glyph.glyph_id().value(), 44..=47))
            .all(|glyph| glyph.advance.x == 0 && glyph.unsafe_to_break())
    );
}

#[cfg(feature = "complex-scripts")]
#[test]
fn shapes_thai_marks_and_decomposition_from_mirx() {
    let source = source_from(THAI_FONT, 19);
    let typeface = source.typeface(48);
    let text = "สวัสดีครับ ภาษาไทย กำลังทดสอบ";
    let request = ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Thai)
        .with_language("th");
    let mut glyphs = [textflow::shaping::ShapedGlyph::default(); 48];
    let count = typeface.shape_into(&request, &mut glyphs).unwrap();

    assert_eq!(count, 30);
    assert_eq!(glyphs[0].glyph_id(), GlyphId::new(19));
    assert_eq!(glyphs[0].advance.x, 7028);
    assert_eq!(glyphs[2].glyph_id(), GlyphId::new(6));
    assert_eq!(glyphs[2].offset, FlowPoint { x: 122, y: 0 });
    assert_eq!(glyphs[8].offset, FlowPoint { x: 602, y: 0 });
    assert_eq!(glyphs[20].glyph_id(), GlyphId::new(10));
    assert_eq!(glyphs[20].offset, FlowPoint { x: -24, y: 0 });
    assert_eq!(glyphs[20].cluster, glyphs[21].cluster);
    assert_eq!(glyphs[23].offset, FlowPoint { x: -86, y: 0 });
    assert!(
        [2, 5, 8, 20, 23]
            .into_iter()
            .all(|index| glyphs[index].advance.x == 0 && glyphs[index].unsafe_to_break())
    );
}

#[cfg(feature = "complex-scripts")]
#[test]
fn shapes_thai_stacked_marks_from_mirx() {
    let source = source_from(THAI_FONT, 19);
    let typeface = source.typeface(48);
    let text = "ตั้ง";
    let request = ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Thai)
        .with_language("th");
    let mut glyphs = [textflow::shaping::ShapedGlyph::default(); 8];
    let count = typeface.shape_into(&request, &mut glyphs).unwrap();

    assert_eq!(count, 4);
    assert_eq!(
        glyphs[..count]
            .iter()
            .map(|glyph| glyph.glyph_id().value())
            .collect::<Vec<_>>(),
        [22, 6, 8, 9]
    );
    assert_eq!(glyphs[0].advance.x, 7815);
    assert_eq!(glyphs[1].advance.x, 0);
    assert_eq!(glyphs[1].offset, FlowPoint { x: -49, y: 0 });
    assert_eq!(glyphs[2].advance.x, 0);
    assert_eq!(glyphs[2].offset, FlowPoint { x: 319, y: -700 });
    assert_eq!(glyphs[3].advance.x, 6598);
    assert!(
        glyphs[..3]
            .iter()
            .all(|glyph| { glyph.cluster == TextRange::new(0, 9) && glyph.unsafe_to_break() })
    );
    assert_eq!(glyphs[3].cluster, TextRange::new(9, 12));
    assert!(!glyphs[3].unsafe_to_break());
}

#[cfg(feature = "complex-scripts")]
#[test]
fn shapes_devanagari_matra_and_conjuncts_from_mirx() {
    let source = source_from(DEVANAGARI_FONT, 20);
    let typeface = source.typeface(36);
    let text = "किरण क्षत्रिय";
    let request = ShapeRequest::new(
        text,
        0..text.len(),
        Direction::LeftToRight,
        Script::Devanagari,
    )
    .with_language("hi");
    let mut glyphs = [textflow::shaping::ShapedGlyph::default(); 24];
    let count = typeface.shape_into(&request, &mut glyphs).unwrap();

    assert_eq!(count, 9);
    assert_eq!(
        glyphs[..count]
            .iter()
            .map(|glyph| glyph.glyph_id().value())
            .collect::<Vec<_>>(),
        [38, 3, 7, 4, 1, 9, 38, 19, 6]
    );
    assert_eq!(
        glyphs[..count]
            .iter()
            .map(|glyph| glyph.advance.x)
            .collect::<Vec<_>>(),
        [2386, 7077, 3769, 6663, 2396, 6607, 2386, 5087, 5345]
    );
    assert_eq!(glyphs[0].cluster, TextRange::new(0, 6));
    assert_eq!(glyphs[1].cluster, TextRange::new(0, 6));
    assert_eq!(glyphs[5].cluster, TextRange::new(13, 22));
    assert_eq!(glyphs[6].cluster, TextRange::new(22, 34));
    assert_eq!(glyphs[7].cluster, TextRange::new(22, 34));
    assert!(
        [0, 1, 5, 6, 7]
            .into_iter()
            .all(|index| glyphs[index].unsafe_to_break())
    );
}

#[test]
fn typeface_scaling_fast_paths_match_exact_scale_and_report_kerning() {
    let src = source();
    let upem = src.metrics().unwrap().units_per_em;
    assert!(upem > 0);

    // ppem == upem 1:1 passthrough matches raw glyph advances exactly.
    let unit = src.typeface(upem);
    let text = "AAAABBB";
    let req = ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Latin);
    let mut unit_glyphs = [textflow::shaping::ShapedGlyph::default(); 8];
    let unit_count = unit.shape_into(&req, &mut unit_glyphs).unwrap();
    assert_eq!(unit_count, text.len());

    // Non-unit ppem (repeated advances exercise 1-entry cache) matches exact scaling.
    let scaled = src.typeface(18);
    let mut scaled_glyphs = [textflow::shaping::ShapedGlyph::default(); 8];
    let scaled_count = scaled.shape_into(&req, &mut scaled_glyphs).unwrap();
    assert_eq!(scaled_count, unit_count);
    for (raw, sc) in unit_glyphs[..unit_count]
        .iter()
        .zip(&scaled_glyphs[..scaled_count])
    {
        assert_eq!(
            sc.advance.x,
            crate::types::fixed::checked_scale_q24_8(raw.advance.x, 18, upem).unwrap()
        );
        assert_eq!(
            sc.advance.y,
            crate::types::fixed::checked_scale_q24_8(raw.advance.y, 18, upem).unwrap()
        );
        assert_eq!(
            sc.offset.x,
            crate::types::fixed::checked_scale_q24_8(raw.offset.x, 18, upem).unwrap()
        );
        assert_eq!(
            sc.offset.y,
            crate::types::fixed::checked_scale_q24_8(raw.offset.y, 18, upem).unwrap()
        );
    }

    // has_kerning reflects kern table presence when complex shaping is inactive.
    let expected_kern = src
        .view()
        .shaping_data()
        .is_some_and(|s| s.table(*b"kern").is_some());
    assert_eq!(src.has_kerning(), expected_kern);
    if !scaled.supports_complex_shaping() {
        assert_eq!(scaled.has_kerning(), expected_kern);
    } else {
        assert!(scaled.has_kerning());
    }
}
