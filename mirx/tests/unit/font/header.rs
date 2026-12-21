use super::*;

fn face() -> [u8; FACE_RECORD_LEN] {
    let mut bytes = [0; FACE_RECORD_LEN];
    bytes[0..2].copy_from_slice(&1_000_u16.to_le_bytes());
    bytes[2..4].copy_from_slice(&7_u16.to_le_bytes());
    bytes[4..6].copy_from_slice(&23_u16.to_le_bytes());
    bytes[8..12].copy_from_slice(&800_i32.to_le_bytes());
    bytes[12..16].copy_from_slice(&(-200_i32).to_le_bytes());
    bytes[16..20].copy_from_slice(&100_i32.to_le_bytes());
    bytes
}

#[test]
fn face_record_preserves_identity_counts_and_signed_metrics() {
    let bytes = face();
    let value = FontFace::from_record(&bytes).unwrap();
    assert_eq!(value.units_per_em(), 1_000);
    assert_eq!(value.default_glyph(), super::super::GlyphId::new(7));
    assert_eq!(value.raster_count(), 23);
    assert_eq!(value.ascender().to_le_bytes(), 800_i32.to_le_bytes());
    assert_eq!(value.descender().to_le_bytes(), (-200_i32).to_le_bytes());
    assert_eq!(value.line_gap().to_le_bytes(), 100_i32.to_le_bytes());

    assert_eq!(value.encode_record(), bytes);
}

#[test]
fn face_record_rejects_noncanonical_lengths_and_zero_fields() {
    assert!(matches!(
        FontFace::from_record(&face()[..19]),
        Err(FontFaceError::Truncated { .. })
    ));
    let mut trailing = [0; FACE_RECORD_LEN + 1];
    trailing[..FACE_RECORD_LEN].copy_from_slice(&face());
    assert_eq!(
        FontFace::from_record(&trailing),
        Err(FontFaceError::TrailingBytes { byte_len: 21 })
    );
    let mut bytes = face();
    bytes[0..2].fill(0);
    assert_eq!(
        FontFace::from_record(&bytes),
        Err(FontFaceError::ZeroUnitsPerEm)
    );
    let mut bytes = face();
    bytes[4..6].fill(0);
    assert_eq!(
        FontFace::from_record(&bytes),
        Err(FontFaceError::ZeroRasterCount)
    );
    let mut bytes = face();
    bytes[6] = 1;
    assert_eq!(
        FontFace::from_record(&bytes),
        Err(FontFaceError::ReservedNonZero)
    );
}
