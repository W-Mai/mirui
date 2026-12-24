use super::*;

#[test]
fn cmap_maps_sorted_scalars_to_repeating_glyphs() {
    let mut bytes = [0; 3 * CMAP_INDEX_RECORD_LEN];
    for (record, (scalar, glyph)) in bytes.chunks_exact_mut(CMAP_INDEX_RECORD_LEN).zip([
        ('A', 7_u16),
        ('B', 7),
        ('\u{10ffff}', 23),
    ]) {
        record[..4].copy_from_slice(&(scalar as u32).to_le_bytes());
        record[4..].copy_from_slice(&glyph.to_le_bytes());
    }
    let cmap = CmapIndex::open(&bytes).unwrap();
    assert_eq!(cmap.lookup('A'), Some(GlyphId::new(7)));
    assert_eq!(cmap.lookup('C'), None);
    assert_eq!(cmap.get(2).unwrap().scalar(), '\u{10ffff}');
    assert_eq!(cmap.iter().count(), 3);

    let output = CmapEntry::new('中', GlyphId::new(42)).encode_record();
    assert_eq!(&output[..4], &('中' as u32).to_le_bytes());
    assert_eq!(&output[4..6], &42_u16.to_le_bytes());
}

#[test]
fn cmap_rejects_partial_invalid_and_unsorted_records() {
    assert_eq!(
        CmapIndex::open(&[0; 5]),
        Err(CmapIndexError::PartialRecord { byte_len: 5 })
    );
    let mut invalid = [0; CMAP_INDEX_RECORD_LEN];
    invalid[..4].copy_from_slice(&0xd800_u32.to_le_bytes());
    assert_eq!(
        CmapIndex::open(&invalid),
        Err(CmapIndexError::InvalidScalar {
            index: 0,
            value: 0xd800
        })
    );
    let mut duplicate = [0; 2 * CMAP_INDEX_RECORD_LEN];
    for record in duplicate.chunks_exact_mut(CMAP_INDEX_RECORD_LEN) {
        record[..4].copy_from_slice(&('A' as u32).to_le_bytes());
    }
    assert_eq!(
        CmapIndex::open(&duplicate),
        Err(CmapIndexError::NotSorted {
            index: 1,
            previous: 'A',
            current: 'A'
        })
    );
}

#[test]
fn sparse_glyph_ids_map_between_ordinals_and_shaping_ids() {
    let mut bytes = [0; 6];
    for (record, glyph) in bytes.chunks_exact_mut(2).zip([0_u16, 9, u16::MAX]) {
        record.copy_from_slice(&glyph.to_le_bytes());
    }
    let ids = GlyphIds::open(&bytes).unwrap();
    assert_eq!(ids.get(1), Some(GlyphId::new(9)));
    assert_eq!(ids.ordinal(GlyphId::new(9)), Ok(1));
    assert_eq!(ids.ordinal(GlyphId::new(8)), Err(1));
    assert_eq!(ids.get(usize::MAX), None);
}

#[test]
fn sparse_glyph_ids_reject_partial_duplicate_and_descending_records() {
    assert_eq!(
        GlyphIds::open(&[0]),
        Err(GlyphIdsError::PartialRecord { byte_len: 1 })
    );
    for values in [[2_u16, 2_u16], [2, 1]] {
        let mut bytes = [0; 4];
        bytes[..2].copy_from_slice(&values[0].to_le_bytes());
        bytes[2..].copy_from_slice(&values[1].to_le_bytes());
        assert!(matches!(
            GlyphIds::open(&bytes),
            Err(GlyphIdsError::NotSorted { index: 1, .. })
        ));
    }
}

#[test]
fn cmap_get_rejects_overflowing_indices_without_panicking() {
    let mut bytes = [0; CMAP_INDEX_RECORD_LEN];
    bytes[..4].copy_from_slice(&('A' as u32).to_le_bytes());
    let cmap = CmapIndex::open(&bytes).unwrap();
    assert_eq!(cmap.get(usize::MAX / CMAP_INDEX_RECORD_LEN), None);
    assert_eq!(cmap.get(usize::MAX), None);
}

#[test]
fn cmap_lookup_handles_empty_singleton_edges_and_interior_entries() {
    let empty = CmapIndex::open(&[]).unwrap();
    assert_eq!(empty.lookup('A'), None);

    let single_bytes = CmapEntry::new('M', GlyphId::new(5)).encode_record();
    let single = CmapIndex::open(&single_bytes).unwrap();
    assert_eq!(single.lookup('A'), None);
    assert_eq!(single.lookup('M'), Some(GlyphId::new(5)));
    assert_eq!(single.lookup('Z'), None);

    let entries = [
        (' ', 1_u16),
        ('A', 2),
        ('C', 3),
        ('G', 4),
        ('Z', 5),
        ('中', 6),
        ('文', 7),
    ];
    let mut bytes = [0u8; 7 * CMAP_INDEX_RECORD_LEN];
    for (slot, (ch, gid)) in bytes.chunks_exact_mut(CMAP_INDEX_RECORD_LEN).zip(entries) {
        slot.copy_from_slice(&CmapEntry::new(ch, GlyphId::new(gid)).encode_record());
    }
    let cmap = CmapIndex::open(&bytes).unwrap();
    for (ch, gid) in entries {
        assert_eq!(cmap.lookup(ch), Some(GlyphId::new(gid)));
    }
    for miss in ['\0', '!', 'B', 'D', 'a', '\u{4DFF}', '国', '\u{10FFFF}'] {
        assert_eq!(cmap.lookup(miss), None, "unexpected hit for {miss:?}");
    }
}
