use super::*;

#[test]
fn advances_and_raster_offsets_preserve_signed_q24_8_values() {
    let advances = Advances::open(&[0, 1, 0, 0, 0, 254, 255, 255]).unwrap();
    assert_eq!(advances.get(0), Some(Fixed::ONE));
    assert_eq!(
        advances.get(1).unwrap().to_le_bytes(),
        (-512_i32).to_le_bytes()
    );

    let mut bytes = [0; RASTER_METRICS_RECORD_LEN];
    bytes[..4].copy_from_slice(&(-384_i32).to_le_bytes());
    bytes[4..].copy_from_slice(&640_i32.to_le_bytes());
    let metric = RasterMetricsTable::open(&bytes).unwrap().get(0).unwrap();
    assert_eq!(metric.offset_x().to_le_bytes(), (-384_i32).to_le_bytes());
    assert_eq!(metric.offset_y().to_le_bytes(), 640_i32.to_le_bytes());

    assert_eq!(metric.encode_record(), bytes);
}

#[test]
fn placement_tables_reject_partial_records() {
    assert_eq!(
        Advances::open(&[0; 3]),
        Err(PlacementError::PartialAdvance { byte_len: 3 })
    );
    assert_eq!(
        RasterMetricsTable::open(&[0; 7]),
        Err(PlacementError::PartialRasterMetrics { byte_len: 7 })
    );
}

#[test]
fn placement_get_rejects_overflowing_ordinals_without_panicking() {
    let advances = Advances::open(&[0; 8]).unwrap();
    assert_eq!(advances.get(usize::MAX / ADVANCE_RECORD_LEN), None);
    assert_eq!(advances.get(usize::MAX), None);

    let metrics = RasterMetricsTable::open(&[0; 16]).unwrap();
    assert_eq!(metrics.get(usize::MAX / RASTER_METRICS_RECORD_LEN), None);
    assert_eq!(metrics.get(usize::MAX), None);
}
