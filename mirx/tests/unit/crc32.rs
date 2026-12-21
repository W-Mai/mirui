use super::*;

#[test]
fn empty_buffer_is_zero() {
    assert_eq!(compute(&[]), 0);
}

#[test]
fn matches_known_vectors() {
    // From the standard CRC-32/IEEE test vectors.
    assert_eq!(compute(b"123456789"), 0xCBF43926);
    assert_eq!(compute(b"a"), 0xE8B7BE43);
    assert_eq!(compute(b"abc"), 0x352441C2);
}

#[test]
fn streaming_is_independent_of_segment_boundaries() {
    let bytes = b"123456789";
    for split in 0..=bytes.len() {
        let mut crc = Crc32::new();
        crc.update(&bytes[..split]);
        crc.update(&[]);
        crc.update(&bytes[split..]);
        assert_eq!(crc.finish(), compute(bytes));
    }
}

#[test]
fn table_first_and_last_entries() {
    assert_eq!(TABLE[0], 0);
    assert_eq!(TABLE[1], 0x77073096);
    assert_eq!(TABLE[255], 0x2D02EF8D);
}
