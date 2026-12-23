use super::*;

const PACKET: [u8; 32] = [
    3, 0, 0, 0, 0xef, 0xbe, 2, 0, 2, 0, 0, 0, 1, 0, 9, 0, 2, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 4, 0,
    0, 0, 10, 11, 12, 13,
];

#[test]
fn independent_packet_preserves_ordinal_identity_and_parameter_boundaries() {
    let packet = PACKET;
    let table = CodingTable::open(&packet).unwrap();
    assert_eq!(table.len(), 3);
    assert!(!table.is_empty());
    let records = [
        CodingRecord::new(CodingId::new(0xbeef), 2, &[10, 11]),
        CodingRecord::new(CodingId::new(1), 9, &[]),
        CodingRecord::new(CodingId::new(0xffff), 0xffff, &[12, 13]),
    ];
    assert!(table.iter().eq(records));
    assert!(table.iter().rev().eq(records.into_iter().rev()));
    assert_eq!(table.get(usize::MAX), None);
    assert_eq!(table.get(3), None);
    assert_eq!(
        table.get(0).unwrap().params().as_ptr(),
        packet[28..].as_ptr()
    );
    let mut out = [0xa5; 35];
    assert_eq!(CodingTable::encode_into(&records, &mut out), Ok(32));
    assert_eq!(&out[..32], PACKET);
    assert_eq!(&out[32..], &[0xa5; 3]);
}

#[test]
fn every_truncated_prefix_and_unreferenced_suffix_is_rejected() {
    for end in 0..PACKET.len() {
        assert!(CodingTable::open(&PACKET[..end]).is_err(), "end {end}");
    }
    let mut trailing = [0; 33];
    trailing[..32].copy_from_slice(&PACKET);
    assert_eq!(
        CodingTable::open(&trailing),
        Err(CodingTableError::UnreferencedParameters)
    );
    assert_eq!(
        CodingTable::open(&[0; 4]),
        Err(CodingTableError::EmptyTable)
    );
    assert!(CodingTable::open(&[255; 4]).is_err());
}

#[test]
fn parameter_ends_must_partition_the_body_monotonically() {
    for end in [1, 5, u32::MAX] {
        let mut bytes = PACKET;
        write_u32_le(&mut bytes, 16, end);
        assert_eq!(
            CodingTable::open(&bytes),
            Err(CodingTableError::InvalidParameterEnd { index: 1, end })
        );
    }
}

#[test]
fn encoding_validation_and_default_parameters_cost_no_body_bytes() {
    let defaults = [CodingRecord::new(CodingId::new(123), 7, &[])];
    assert_eq!(CodingTable::encoded_len(&defaults), Ok(12));
    let mut out = [0xa5; 11];
    assert_eq!(
        CodingTable::encode_into(&[], &mut out),
        Err(CodingTableError::EmptyTable)
    );
    assert_eq!(out, [0xa5; 11]);
    let mut unaligned = [0; 13];
    CodingTable::encode_into(&defaults, &mut unaligned[1..]).unwrap();
    assert_eq!(
        CodingTable::open(&unaligned[1..]).unwrap().get(0),
        Some(defaults[0])
    );
}
