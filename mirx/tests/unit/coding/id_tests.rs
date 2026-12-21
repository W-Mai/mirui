use super::CodingId;

#[test]
fn retains_unknown_values_and_band_classification() {
    assert_eq!(CodingId::RAW.raw(), 0);
    assert!(CodingId::RAW.is_standard());
    assert!(!CodingId::RAW.is_private());
    assert!(CodingId::new(0x00FF).is_standard());
    assert!(!CodingId::new(0x0100).is_standard());
    assert!(!CodingId::new(0x0100).is_private());
    assert!(!CodingId::new(0x7FFF).is_private());
    assert!(CodingId::new(0x8000).is_private());
    assert!(CodingId::new(0xbeef).is_private());
    assert_eq!(CodingId::new(0xbeef).raw(), 0xbeef);
}
