use super::*;

const BYTES: [u8; 24] = [
    40, 0, 0, 0, 4, 0, 0, 0, 1, 2, 3, 4, 48, 0, 0, 0, 2, 0, 0, 0, 5, 6, 7, 8,
];

#[test]
fn independent_records_round_trip_and_retain_exact_ranges() {
    let table = IntegrityTable::open(&BYTES).unwrap();
    assert_eq!(table.len(), 2);
    assert_eq!(table.get(0).unwrap().range(), 40..44);
    assert_eq!(table.get(1).unwrap().checksum(), 0x0807_0605);
    assert_eq!(table.get(usize::MAX), None);
    let records = [table.get(0).unwrap(), table.get(1).unwrap()];
    let mut out = [0xa5; 27];
    assert_eq!(IntegrityTable::encode_into(&records, &mut out[1..]), Ok(24));
    assert_eq!(&out[1..25], BYTES);
    assert_eq!(out[0], 0xa5);
    assert_eq!(&out[25..], &[0xa5; 2]);
    assert!(table.iter().eq(records));
    assert!(table.iter().rev().eq(records.into_iter().rev()));
    assert_eq!(table.iter().nth(1), table.get(1));
    assert_eq!(table.iter().nth_back(1), table.get(0));
    assert_eq!(table.iter().nth(usize::MAX), None);
}

#[test]
fn invalid_ranges_are_bounded_and_atomic() {
    for end in 1..BYTES.len() {
        if end % 12 != 0 {
            assert!(IntegrityTable::open(&BYTES[..end]).is_err());
        }
    }
    assert!(IntegrityRange::new(4..4, 0).is_err());
    assert!(IntegrityRange::new(Range { start: 5, end: 4 }, 0).is_err());
    let mut corrupt = BYTES;
    write_u32_le(&mut corrupt, 12, 43);
    assert!(matches!(
        IntegrityTable::open(&corrupt),
        Err(IntegrityError::RangesOverlapOrReversed { .. })
    ));
    write_u32_le(&mut corrupt, 12, u32::MAX);
    assert_eq!(
        IntegrityTable::open(&corrupt),
        Err(IntegrityError::SizeOverflow)
    );
    let records = [
        IntegrityRange::new(10..20, 0).unwrap(),
        IntegrityRange::new(15..25, 0).unwrap(),
    ];
    let mut out = [0xa5; 24];
    assert!(IntegrityTable::encode_into(&records, &mut out).is_err());
    assert_eq!(out, [0xa5; 24]);
}
