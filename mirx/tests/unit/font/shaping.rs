use super::*;

fn sfnt() -> alloc::vec::Vec<u8> {
    test_sfnt()
}

#[test]
fn shaping_data_borrows_sorted_sfnt_tables() {
    let bytes = sfnt();
    let shaping = ShapingData::open(&bytes).unwrap();
    assert_eq!(shaping.table_count(), 8);
    assert_eq!(shaping.table(*b"head"), Some(&[0; 4][..]));
    assert_eq!(shaping.table(*b"GSUB"), None);
    assert_eq!(shaping.as_bytes().as_ptr(), bytes.as_ptr());
}

#[test]
fn shaping_data_enforces_its_independent_byte_limit() {
    let bytes = sfnt();
    let shaping = ShapingData::open(&bytes).unwrap();
    assert_eq!(
        shaping.preflight(&PayloadLimits::HOST.with_max_font_shaping_bytes(bytes.len() - 1)),
        Err(ShapingDataError::LimitExceeded {
            limit: bytes.len() - 1,
            actual: bytes.len()
        })
    );
    assert_eq!(
        shaping.preflight(&PayloadLimits::HOST.with_max_font_shaping_bytes(bytes.len())),
        Ok(())
    );
}

#[test]
fn shaping_data_rejects_directory_and_table_bounds() {
    assert!(matches!(
        ShapingData::open(&[0; 11]),
        Err(ShapingDataError::TruncatedHeader { .. })
    ));
    let mut bytes = sfnt();
    bytes[SFNT_HEADER_LEN..SFNT_HEADER_LEN + 4].copy_from_slice(b"zzzz");
    assert!(matches!(
        ShapingData::open(&bytes),
        Err(ShapingDataError::UnsortedTable { .. })
    ));
    let mut bytes = sfnt();
    bytes[SFNT_HEADER_LEN + 8..SFNT_HEADER_LEN + 12].copy_from_slice(&1_u32.to_be_bytes());
    assert_eq!(
        ShapingData::open(&bytes),
        Err(ShapingDataError::MisalignedTable {
            index: 0,
            offset: 1
        })
    );
}

#[test]
fn shaping_data_requires_metrics_cmap_and_outlines() {
    for missing in [*b"OS/2", *b"cmap", *b"head", *b"hhea", *b"hmtx", *b"maxp"] {
        let mut bytes = sfnt();
        let index = TEST_TAGS.iter().position(|tag| *tag == missing).unwrap();
        let record = SFNT_HEADER_LEN + index * SFNT_TABLE_RECORD_LEN;
        bytes[record..record + 4].copy_from_slice(b"zzzz");
        assert!(ShapingData::open(&bytes).is_err());
    }
    let mut bytes = sfnt();
    for tag in [*b"glyf", *b"loca"] {
        let index = TEST_TAGS
            .iter()
            .position(|candidate| *candidate == tag)
            .unwrap();
        let record = SFNT_HEADER_LEN + index * SFNT_TABLE_RECORD_LEN;
        bytes[record..record + 4].copy_from_slice(if tag == *b"glyf" { b"glya" } else { b"locb" });
    }
    assert_eq!(
        ShapingData::open(&bytes),
        Err(ShapingDataError::MissingOutlines)
    );
}

#[test]
fn shaping_data_requires_a_parseable_unicode_cmap() {
    let mut bytes = sfnt();
    let record = SFNT_HEADER_LEN + SFNT_TABLE_RECORD_LEN;
    let offset = u32::from_be_bytes(bytes[record + 8..record + 12].try_into().unwrap()) as usize;
    bytes[offset + 4..offset + 6].copy_from_slice(&1_u16.to_be_bytes());
    assert_eq!(
        ShapingData::open(&bytes),
        Err(ShapingDataError::MalformedCmap)
    );
}
