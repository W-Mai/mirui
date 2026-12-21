use super::*;

#[test]
fn accepts_the_complete_wire_range() {
    assert_eq!(ByteAlignment::new(1), Ok(ByteAlignment::ONE));
    assert_eq!(ByteAlignment::new(64).unwrap().get(), 64);
    assert_eq!(ByteAlignment::new(1 << 31).unwrap().log2(), 31);
}

#[test]
fn rejects_invalid_values_at_construction() {
    assert_eq!(ByteAlignment::new(0), Err(InvalidByteAlignment::Zero));
    assert_eq!(
        ByteAlignment::new(48),
        Err(InvalidByteAlignment::NotPowerOfTwo { bytes: 48 })
    );
}
