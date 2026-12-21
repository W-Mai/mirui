use super::*;
use alloc::vec::Vec;
use textflow::shaping::{FlowPoint, GlyphId};

#[test]
fn maps_scripts_and_languages_to_opentype_tags() {
    assert_eq!(script_tags(Script::Thai), (*b"thai", None));
    assert_eq!(script_tags(Script::Devanagari), (*b"dev2", Some(*b"deva")));
    assert_eq!(language_tag(Some("ar")), Some(*b"ARA "));
    assert_eq!(language_tag(Some("fa-IR")), Some(*b"FAR "));
    assert_eq!(language_tag(Some("ur_PK")), Some(*b"URD "));
    assert_eq!(language_tag(Some("th")), Some(*b"THA "));
    assert_eq!(language_tag(Some("hi-IN")), Some(*b"HIN "));
    assert_eq!(language_tag(Some("en")), None);
}

fn glyph(id: u16, start: u32, end: u32) -> ShapedGlyph {
    let mut glyph = ShapedGlyph::new(GlyphId::new(id), TextRange::new(start, end));
    glyph.advance = FlowPoint { x: 100 << 8, y: 0 };
    glyph
}

fn write_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_be_bytes());
}

fn patch_u16(bytes: &mut [u8], offset: usize, value: usize) {
    bytes[offset..offset + 2].copy_from_slice(&u16::try_from(value).unwrap().to_be_bytes());
}

fn script_list(entries: &[([u8; 4], u16)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_u16(&mut bytes, u16::try_from(entries.len()).unwrap());
    let records = bytes.len();
    bytes.resize(records + entries.len() * 6, 0);
    for (index, (tag, required_feature)) in entries.iter().enumerate() {
        let record = records + index * 6;
        bytes[record..record + 4].copy_from_slice(tag);
        let offset = bytes.len();
        patch_u16(&mut bytes, record + 4, offset);
        for value in [4, 0, 0, *required_feature, 0] {
            write_u16(&mut bytes, value);
        }
    }
    bytes
}

fn ligature_lookup(first: u16, second: u16, replacement: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [
        4,
        0,
        1,
        8,
        1,
        8,
        1,
        14,
        1,
        1,
        first,
        1,
        4,
        replacement,
        2,
        second,
    ] {
        write_u16(&mut bytes, value);
    }
    bytes
}

#[test]
fn script_system_prefers_modern_then_legacy_then_default() {
    let all = script_list(&[(*b"DFLT", 1), (*b"deva", 2), (*b"dev2", 3)]);
    let legacy = script_list(&[(*b"DFLT", 1), (*b"deva", 2)]);
    let default = script_list(&[(*b"DFLT", 1)]);

    for (bytes, required) in [(&all, 3), (&legacy, 2), (&default, 1)] {
        let langsys = Table::new(bytes)
            .langsys(*b"dev2", Some(*b"deva"), Some("hi"))
            .unwrap()
            .unwrap();
        assert_eq!(langsys.u16(2), Some(required));
    }
}

fn layout_table(tag: [u8; 4], lookups: &[Vec<u8>], order: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0, 1, 0, 0, 0, 0, 0, 0, 0, 0];

    let script_list = bytes.len();
    write_u16(&mut bytes, 1);
    bytes.extend_from_slice(b"latn");
    write_u16(&mut bytes, 8);
    for value in [4, 0, 0, u16::MAX, 1, 0] {
        write_u16(&mut bytes, value);
    }

    let feature_list = bytes.len();
    write_u16(&mut bytes, 1);
    bytes.extend_from_slice(&tag);
    write_u16(&mut bytes, 8);
    write_u16(&mut bytes, 0);
    write_u16(&mut bytes, u16::try_from(order.len()).unwrap());
    for lookup in order {
        write_u16(&mut bytes, *lookup);
    }

    let lookup_list = bytes.len();
    write_u16(&mut bytes, u16::try_from(lookups.len()).unwrap());
    let offsets = bytes.len();
    bytes.resize(offsets + lookups.len() * 2, 0);
    for (index, lookup) in lookups.iter().enumerate() {
        let offset = bytes.len() - lookup_list;
        patch_u16(&mut bytes, offsets + index * 2, offset);
        bytes.extend_from_slice(lookup);
    }

    patch_u16(&mut bytes, 4, script_list);
    patch_u16(&mut bytes, 6, feature_list);
    patch_u16(&mut bytes, 8, lookup_list);
    bytes
}

fn pair_lookup() -> Vec<u8> {
    pair_lookup_with_flags(0)
}

fn pair_lookup_with_flags(flags: u16) -> Vec<u8> {
    let mut bytes = vec![0, 2];
    write_u16(&mut bytes, flags);
    bytes.extend_from_slice(&[0, 1, 0, 8]);
    bytes.extend_from_slice(&[
        0, 1, 0, 12, 0, 5, 0, 1, 0, 1, 0, 18, 0, 1, 0, 1, 0, 4, 0, 1, 0, 7, 0xff, 0xec, 0, 0, 0, 5,
    ]);
    bytes
}

#[test]
fn ligature_compacts_components_and_unions_the_cluster() {
    let table = [
        0, 1, 0, 8, 0, 1, 0, 14, 0, 1, 0, 1, 0, 4, 0, 1, 0, 4, 0, 9, 0, 3, 0, 5, 0, 6,
    ];
    let mut glyphs = [
        glyph(4, 0, 1),
        glyph(5, 1, 2),
        glyph(6, 2, 3),
        glyph(8, 3, 4),
    ];
    assert_eq!(apply_ligature(Table::new(&table), &mut glyphs, 4, 0), Ok(3));
    assert_eq!(glyphs[0].glyph_id(), GlyphId::new(9));
    assert_eq!(glyphs[0].cluster, TextRange::new(0, 3));
    assert!(glyphs[0].unsafe_to_break());
    assert_eq!(glyphs[1].glyph_id(), GlyphId::new(8));
}

#[test]
fn multiple_substitution_expands_inside_caller_storage() {
    let table = [0, 1, 0, 8, 0, 1, 0, 14, 0, 1, 0, 1, 0, 4, 0, 2, 0, 7, 0, 8];
    let mut storage = [glyph(4, 0, 1), glyph(0, 0, 0), glyph(0, 0, 0)];
    let mut glyphs = GlyphBuffer::new(&mut storage, 1).unwrap();
    glyphs.set_mask(0, GlyphMask::new(3)).unwrap();

    assert_eq!(apply_multiple_at(Table::new(&table), &mut glyphs, 0), Ok(2));
    assert_eq!(glyphs.len(), 2);
    assert_eq!(glyphs.get(0).unwrap().glyph_id(), GlyphId::new(7));
    assert_eq!(glyphs.get(1).unwrap().glyph_id(), GlyphId::new(8));
    assert!(
        glyphs
            .glyphs()
            .iter()
            .all(|glyph| { glyph.cluster == TextRange::new(0, 1) && glyph.unsafe_to_break() })
    );
    assert!((0..2).all(|index| glyphs.mask(index) == Some(GlyphMask::new(3))));
}

#[test]
fn attachment_uses_directional_pen_coordinates() {
    let mut ltr_storage = [glyph(4, 0, 2), glyph(5, 0, 2)];
    let mut ltr = GlyphBuffer::new(&mut ltr_storage, 2).unwrap();
    Attachment {
        first: 0,
        second: 1,
        first_anchor: FlowPoint { x: 20 << 8, y: 0 },
        second_anchor: FlowPoint { x: 5 << 8, y: 0 },
        direction: Direction::LeftToRight,
        zero_second_advance: true,
    }
    .apply(&mut ltr)
    .unwrap();
    assert_eq!(ltr.get(1).unwrap().offset.x, -85 << 8);
    assert_eq!(ltr.get(1).unwrap().advance.x, 0);

    let mut rtl_storage = [glyph(4, 0, 2), glyph(5, 0, 2)];
    let mut rtl = GlyphBuffer::new(&mut rtl_storage, 2).unwrap();
    Attachment {
        first: 0,
        second: 1,
        first_anchor: FlowPoint { x: 20 << 8, y: 0 },
        second_anchor: FlowPoint { x: 5 << 8, y: 0 },
        direction: Direction::RightToLeft,
        zero_second_advance: true,
    }
    .apply(&mut rtl)
    .unwrap();
    assert_eq!(rtl.get(1).unwrap().offset.x, 15 << 8);
    assert_eq!(rtl.get(1).unwrap().advance.x, 0);
}

#[test]
fn layout_applies_lookups_in_feature_order() {
    let lookups = [ligature_lookup(8, 6, 9), ligature_lookup(4, 5, 8)];
    let table = layout_table(LIGA, &lookups, &[1, 0]);
    let request = ShapeRequest::new("abc", 0..3, Direction::LeftToRight, Script::Latin);
    let mut glyphs = [glyph(4, 0, 1), glyph(5, 1, 2), glyph(6, 2, 3)];
    let outcome = apply_layout(
        &table,
        None,
        LayoutKind::Substitution,
        &request,
        &mut glyphs,
        3,
    )
    .unwrap();
    assert_eq!(outcome.glyph_count, 1);
    assert_eq!(glyphs[0].glyph_id(), GlyphId::new(9));
    assert_eq!(glyphs[0].cluster, TextRange::new(0, 3));
    assert!(glyphs[0].unsafe_to_break());
}

#[test]
fn kern_feature_controls_pair_positioning() {
    let table = layout_table(KERN, &[pair_lookup()], &[0]);
    let request = ShapeRequest::new("ab", 0..2, Direction::LeftToRight, Script::Latin);
    let mut glyphs = [glyph(4, 0, 1), glyph(7, 1, 2)];
    let outcome = apply_layout(
        &table,
        None,
        LayoutKind::Positioning,
        &request,
        &mut glyphs,
        2,
    )
    .unwrap();
    assert_eq!(outcome.kern_lookups, 1);
    assert_eq!(glyphs[0].offset.x, -20 << 8);
    assert_eq!(glyphs[1].offset.x, 5 << 8);

    let features = [FontFeature::new(KERN, 0)];
    let request = request.with_features(&features);
    let mut glyphs = [glyph(4, 0, 1), glyph(7, 1, 2)];
    let outcome = apply_layout(
        &table,
        None,
        LayoutKind::Positioning,
        &request,
        &mut glyphs,
        2,
    )
    .unwrap();
    assert_eq!(outcome.kern_lookups, 0);
    assert_eq!(glyphs[0].offset.x, 0);
    assert_eq!(glyphs[1].offset.x, 0);
}

#[test]
fn pair_format_one_applies_placement_and_advance() {
    let table = [
        0, 1, 0, 12, 0, 5, 0, 1, 0, 1, 0, 18, 0, 1, 0, 1, 0, 4, 0, 1, 0, 7, 0xff, 0xec, 0, 0, 0, 5,
    ];
    let mut glyphs = [glyph(4, 0, 1), glyph(7, 1, 2)];
    let (left, right) = glyphs.split_at_mut(1);
    apply_pair(Table::new(&table), &mut left[0], &mut right[0]).unwrap();
    assert_eq!(glyphs[0].offset.x, -20 << 8);
    assert_eq!(glyphs[0].advance.x, 100 << 8);
    assert_eq!(glyphs[1].offset.x, 5 << 8);
}

#[test]
fn ignore_marks_pairs_base_glyphs_across_gdef_marks() {
    let table = layout_table(KERN, &[pair_lookup_with_flags(IGNORE_MARKS)], &[0]);
    let gdef = [
        0, 1, 0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0, 1, 0, 4, 0, 4, 0, 1, 0, 0, 0, 3, 0, 1,
    ];
    let request = ShapeRequest::new("abc", 0..3, Direction::LeftToRight, Script::Latin);
    let mut glyphs = [glyph(4, 0, 1), glyph(6, 1, 2), glyph(7, 2, 3)];
    let outcome = apply_layout(
        &table,
        Some(Table::new(&gdef)),
        LayoutKind::Positioning,
        &request,
        &mut glyphs,
        3,
    )
    .unwrap();

    assert_eq!(outcome.kern_lookups, 1);
    assert_eq!(glyphs[0].offset.x, -20 << 8);
    assert_eq!(glyphs[1].offset.x, 0);
    assert_eq!(glyphs[2].offset.x, 5 << 8);
}

#[test]
fn mark_filtering_set_selects_only_covered_marks() {
    let lookup = [0, 1, 0, 16, 0, 0, 0, 0];
    let gdef = [
        0, 1, 0, 2, 0, 14, 0, 0, 0, 0, 0, 0, 0, 24, 0, 1, 0, 5, 0, 2, 0, 3, 0, 3, 0, 1, 0, 1, 0, 0,
        0, 8, 0, 1, 0, 1, 0, 5,
    ];
    let filter =
        LookupFilter::parse(Table::new(&lookup), Some(Table::new(&gdef)), *b"mark").unwrap();

    assert!(!filter.ignores(&glyph(4, 0, 1)).unwrap());
    assert!(!filter.ignores(&glyph(5, 0, 1)).unwrap());
    assert!(filter.ignores(&glyph(6, 0, 1)).unwrap());
}

#[test]
fn coverage_and_class_def_support_ranges() {
    let coverage = [0, 2, 0, 1, 0, 4, 0, 6, 0, 9];
    assert_eq!(coverage_index(Table::new(&coverage), 5), Ok(Some(10)));
    let classes = [0, 2, 0, 1, 0, 4, 0, 6, 0, 3];
    assert_eq!(class_index(Table::new(&classes), 5), Ok(3));
    assert_eq!(class_index(Table::new(&classes), 7), Ok(0));
}
