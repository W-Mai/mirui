use super::*;

#[test]
fn indexed_rows_use_msb_first_samples_across_byte_boundaries() {
    let row = [0b1011_0001, 0b1000_0101];
    for (format, bits, first, tail) in [
        (ColorFormat::I1, 1, 1, 1),
        (ColorFormat::I2, 2, 2, 1),
        (ColorFormat::I4, 4, 11, 5),
        (ColorFormat::I8, 8, 177, 133),
    ] {
        assert_eq!(read_index_at(&row, 0, format), Some(first));
        assert_eq!(read_index_at(&row, 16 - bits, format), Some(tail));
        assert_eq!(read_index_at(&row, 17 - bits, format), None);
    }
    assert_eq!(read_index_at(&row, 6, ColorFormat::I4), Some(6));
    assert_eq!(read_index_at(&row, usize::MAX, ColorFormat::I8), None);
    assert_eq!(read_index_at(&row, 0, ColorFormat::A4), None);
}

#[test]
fn every_bit_offset_preserves_exact_source_samples_and_target_neighbours() {
    let source = [0x95, 0x3e, 0x76, 0xac, 0x5b, 0x13, 0xed, 0x22, 0xff];
    for source_bit in 0..8u8 {
        for target_bit in 0..8u8 {
            for bits in 0..=64u64 {
                let mut target = [0xa5; 9];
                let mut expected = target;
                for bit in 0..bits as usize {
                    let s = usize::from(source_bit) + bit;
                    let t = usize::from(target_bit) + bit;
                    let value = source[s / 8] >> (7 - s % 8) & 1;
                    expected[t / 8] =
                        (expected[t / 8] & !(1 << (7 - t % 8))) | (value << (7 - t % 8));
                }
                copy(&source, source_bit, &mut target, target_bit, bits);
                assert_eq!(
                    target, expected,
                    "source={source_bit}, target={target_bit}, bits={bits}"
                );
            }
        }
    }
}

#[test]
fn every_clear_offset_preserves_neighbouring_bits() {
    for target_bit in 0..8u8 {
        for bits in 0..=64u64 {
            let mut target = [0xa5; 9];
            let mut expected = target;
            for bit in 0..bits as usize {
                let target = usize::from(target_bit) + bit;
                expected[target / 8] &= !(1 << (7 - target % 8));
            }
            clear(&mut target, target_bit, bits);
            assert_eq!(target, expected, "target={target_bit}, bits={bits}");
        }
    }
}
