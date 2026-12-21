use super::*;
use alloc::vec;
use alloc::vec::Vec;

#[test]
fn independent_offsets_and_checkpoints_resolve_identical_ranges() {
    let offsets = [0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0];
    let checkpointed = [0, 0, 0, 0, 2, 0, 0, 0, 3, 0];
    let expected = [0..2, 2..2, 2..5];
    for index in [
        UnitIndex::ranges(&expected, alignment(1)).unwrap(),
        UnitIndex::offsets(&offsets).unwrap(),
        UnitIndex::lengths16(3, &checkpointed, alignment(1)).unwrap(),
    ] {
        assert_eq!(index.len(), 3);
        assert_eq!(index.byte_len(), 5);
        assert!(index.iter().eq(expected.clone()));
        assert!(index.iter().rev().eq(expected.clone().into_iter().rev()));
        for (ordinal, range) in expected.iter().enumerate() {
            assert_eq!(index.get(ordinal), Some(range.clone()));
        }
        assert_eq!(index.get(usize::MAX), None);
        assert_eq!(index.get(3), None);
    }
}

#[test]
fn checkpoint_boundaries_and_mixed_iterator_skips_preserve_coverage() {
    for count in [0, 1, 63, 64, 65, 127, 128, 129, 4097] {
        let lengths: Vec<_> = (0..count).map(|index| index * 101 % 65536).collect();
        let mut expected_offset = 0;
        let expected: Vec<_> = lengths
            .iter()
            .map(|length| {
                let range = expected_offset..expected_offset + length;
                expected_offset += length;
                range
            })
            .collect();
        for encoding in [
            UnitIndexEncoding::Offsets,
            UnitIndexEncoding::Lengths16,
            UnitIndexEncoding::Lengths32,
        ] {
            let mut bytes = vec![0xa5; encoding.encoded_len(&lengths, alignment(1)).unwrap() + 3];
            let len = encoding
                .encode_into(&lengths, alignment(1), &mut bytes[1..])
                .unwrap();
            assert_eq!(bytes[0], 0xa5);
            assert_eq!(&bytes[1 + len..], &[0xa5; 2]);
            let index = match encoding {
                UnitIndexEncoding::Offsets => UnitIndex::offsets(&bytes[1..1 + len]),
                UnitIndexEncoding::Lengths16 => {
                    UnitIndex::lengths16(count, &bytes[1..1 + len], alignment(1))
                }
                UnitIndexEncoding::Lengths32 => {
                    UnitIndex::lengths32(count, &bytes[1..1 + len], alignment(1))
                }
            }
            .unwrap();
            assert_eq!(index.byte_len(), expected_offset);
            assert!(index.iter().eq(expected.iter().cloned()));
            for (ordinal, range) in expected.iter().enumerate() {
                assert_eq!(index.get(ordinal), Some(range.clone()));
            }
            let mut ranges = index.iter();
            let mut reference = expected.iter().cloned();
            assert_eq!(ranges.next(), reference.next());
            assert_eq!(ranges.next_back(), reference.next_back());
            assert_eq!(ranges.nth(62), reference.nth(62));
            assert_eq!(ranges.nth_back(62), reference.nth_back(62));
            assert_eq!(ranges.len(), reference.len());
            assert!(ranges.eq(reference));
            let mut exhausted = index.iter();
            assert_eq!(exhausted.nth(usize::MAX), None);
            assert_eq!(exhausted.next_back(), None);
            assert_eq!(exhausted.len(), 0);
        }
    }
}

#[test]
fn fixed_ranges_need_no_table_and_check_arithmetic() {
    let index = UnitIndex::fixed(3, 4, alignment(1)).unwrap();
    assert!(index.iter().eq([0..4, 4..8, 8..12]));
    assert_eq!(index.byte_len(), 12);
    assert_eq!(
        UnitIndex::fixed(u32::MAX, 2, alignment(1)),
        Err(UnitIndexError::SizeOverflow)
    );
    let large = UnitIndex::fixed(u32::MAX, 1, alignment(1)).unwrap();
    assert_eq!(large.iter().count(), u32::MAX as usize);
    assert_eq!(large.iter().last(), Some(u32::MAX - 1..u32::MAX));
    assert_eq!(
        large.iter().nth(u32::MAX as usize - 1),
        Some(u32::MAX - 1..u32::MAX)
    );
    assert_eq!(large.iter().nth_back(u32::MAX as usize - 1), Some(0..1));
    assert!(
        UnitIndex::fixed(0, u32::MAX, alignment(1))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn malformed_offsets_and_checkpoint_sums_are_rejected() {
    assert!(matches!(
        UnitIndex::ranges(&[0..2, 1..3], alignment(1)),
        Err(UnitIndexError::RangeStartMismatch { .. })
    ));
    assert!(matches!(
        UnitIndex::ranges(&[core::ops::Range { start: 2, end: 1 }], alignment(1)),
        Err(UnitIndexError::InvalidRange { .. })
    ));
    assert!(matches!(
        UnitIndex::ranges(&[0..3, 64..65], alignment(1)),
        Err(UnitIndexError::RangeStartMismatch { .. })
    ));
    assert_eq!(
        UnitIndex::ranges(&[0..3, 64..65], alignment(64))
            .unwrap()
            .byte_len(),
        65
    );
    for len in [0, 1, 2, 3, 5, 6, 7] {
        assert!(UnitIndex::offsets(&[0; 7][..len]).is_err());
    }
    assert_eq!(
        UnitIndex::offsets(&[1, 0, 0, 0]),
        Err(UnitIndexError::FirstOffsetNonZero(1))
    );
    assert!(matches!(
        UnitIndex::offsets(&[0, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0]),
        Err(UnitIndexError::OffsetsOutOfOrder { .. })
    ));
    let lengths = [1; 65];
    let mut bytes = [0; 138];
    UnitIndexEncoding::Lengths16
        .encode_into(&lengths, alignment(1), &mut bytes)
        .unwrap();
    for end in 0..bytes.len() {
        assert!(UnitIndex::lengths16(65, &bytes[..end], alignment(1)).is_err());
    }
    for checkpoint in [0, 4] {
        bytes[checkpoint] ^= 1;
        assert!(matches!(
            UnitIndex::lengths16(65, &bytes, alignment(1)),
            Err(UnitIndexError::CheckpointMismatch { .. })
        ));
        bytes[checkpoint] ^= 1;
    }
    assert!(UnitIndex::lengths16(64, &bytes, alignment(1)).is_err());
    assert!(UnitIndex::lengths16(u32::MAX, &[], alignment(1)).is_err());
}

#[test]
fn encoder_rejects_expansion_and_overflow_before_writing() {
    let mut out = [0xa5; 32];
    assert!(matches!(
        UnitIndexEncoding::Lengths16.encode_into(&[65536], alignment(1), &mut out),
        Err(UnitIndexError::LengthTooLarge { .. })
    ));
    assert_eq!(out, [0xa5; 32]);
    for encoding in [UnitIndexEncoding::Offsets, UnitIndexEncoding::Lengths16] {
        assert!(
            encoding
                .encode_into(&[u32::MAX, 1], alignment(1), &mut out)
                .is_err()
        );
        assert_eq!(out, [0xa5; 32]);
    }
}
