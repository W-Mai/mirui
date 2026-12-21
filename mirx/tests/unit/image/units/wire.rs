use super::*;
use crate::image::{ColorDescription, Region, SampleLayout};
use alloc::vec;

const CODINGS: [u8; 14] = [1, 0, 0, 0, 0x34, 0x12, 7, 0, 2, 0, 0, 0, 8, 9];
const RECORD: [u8; 36] = [
    0, 0, 0, 0, 4, 0, 0, 0, 8, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 1, 0, 1, 1,
    1, 0, 0, 0,
];
const INDEXES: [u8; 30] = [
    0xa5, 0xa5, 0, 0, 0, 0, 2, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 5, 0, 0, 0, 8, 0, 0, 0,
];
fn surface() -> SurfaceDescriptor {
    SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap()
}

#[test]
fn group_ranges_validate_without_allocating_or_borrowing_data() {
    let surface =
        SurfaceDescriptor::new(1, u32::MAX, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let record = UnitGroupRecord::new(0, 0..u32::MAX).unwrap();
    let (layout, indexes) = record
        .layout_with(surface, u32::MAX, &[], |_| {
            Some(crate::media::CodingRecord::RAW)
        })
        .unwrap();
    assert_eq!(indexes, 0..0);
    assert_eq!(layout.index.get(0), Some(0..u32::MAX));
    assert_eq!(
        layout.grid.get(0),
        Some(Region::new(0, 0, 1, u32::MAX).unwrap())
    );
    assert!(matches!(
        layout.bind(&[]),
        Err(UnitGroupError::DataLengthMismatch {
            expected: u32::MAX,
            actual: 0
        })
    ));
    assert_eq!(
        record.layout_with(surface, u32::MAX - 1, &[], |_| Some(
            crate::media::CodingRecord::RAW
        )),
        Err(UnitGroupRecordError::DataOutOfBounds)
    );
}

#[test]
fn aligned_group_records_exclude_padding_from_exact_lz4_streams() {
    use crate::{coding::Lz4, image::SurfaceRequirements};
    let surface = SurfaceDescriptor::new(26, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let codec = Lz4::new();
    let mut table = [0; Lz4::TABLE_LEN];
    let mut encoder = codec.encoder(&mut table).unwrap();
    let mut coding_bytes = [0; 12];
    CodingTable::encode_into(&[codec.record()], &mut coding_bytes).unwrap();
    let codings = CodingTable::open(&coding_bytes).unwrap();
    for encoding in [
        None,
        Some(UnitIndexEncoding::Lengths16),
        Some(UnitIndexEncoding::Lengths32),
    ] {
        let first = [17; 13];
        let second = if encoding.is_none() {
            [23; 13]
        } else {
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
        };
        #[repr(align(64))]
        struct Buffer([u8; 128]);
        let mut data = Buffer([0xa5; 128]);
        let a = encoder.encode_into(&first, &mut data.0).unwrap();
        let b = encoder.encode_into(&second, &mut data.0[64..]).unwrap();
        let mut indexes = [0; 12];
        let index_len = encoding
            .map(|e| {
                e.encode_into(
                    &[a as u32, b as u32],
                    crate::ByteAlignment::new(64).unwrap(),
                    &mut indexes,
                )
                .unwrap()
            })
            .unwrap_or(0);
        let mut record = UnitGroupRecord::new(0, 0..(64 + b) as u32)
            .unwrap()
            .with_tiles(13, 1)
            .with_input_alignment(crate::ByteAlignment::new(64).unwrap());
        if let Some(encoding) = encoding {
            record = record.with_index_encoding(encoding);
        }
        let wire = record.encode_record().unwrap();
        let group = UnitGroupRecord::open(&wire)
            .unwrap()
            .resolve(surface, codings, &data.0[..64 + b], &indexes[..index_len])
            .unwrap();
        assert_eq!(group.index().byte_len(), (64 + b) as u32);
        for (unit, expected) in group.iter().zip([first, second]) {
            assert!(unit.data_address_is_aligned());
            let mut output = [0; 13];
            unit.decode_plan(SurfaceRequirements::new())
                .unwrap()
                .decode_into(&mut output)
                .unwrap();
            assert_eq!(output, expected);
        }
        assert_eq!(group.get(0).unwrap().data_range(), 0..a as u32);
        assert_eq!(group.get(1).unwrap().data_range(), 64..(64 + b) as u32);
        assert!(data.0[a..64].iter().all(|b| *b == 0xa5));
    }
}

#[test]
fn independent_group_packet_resolves_relative_bases_and_shared_rules() {
    let record = UnitGroupRecord::open(&RECORD).unwrap();
    let data = [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0xff];
    let (group, index_range) = record
        .resolve_with_index_range(
            surface(),
            CodingTable::open(&CODINGS).unwrap(),
            &data,
            &INDEXES,
        )
        .unwrap();
    assert_eq!(record.data_range(), 4..12);
    assert_eq!(index_range, 2..30);
    let unit = group.cell(5).unwrap();
    assert_eq!(unit.data(), &[6, 7, 8]);
    assert_eq!(unit.data().as_ptr(), data[9..].as_ptr());
    assert_eq!(unit.data_range(), 5..8);
    assert_eq!(unit.region(), Region::new(4, 2, 1, 1).unwrap());
    assert_eq!(unit.plane_region(1), Some(Region::new(2, 1, 1, 1).unwrap()));
    assert_eq!(unit.reference(), ReferenceMode::Previous);
    assert_eq!(unit.coding().id().raw(), 0x1234);
    assert_eq!(unit.coding().params(), &[8, 9]);
    assert_eq!(record.encode_record(), Ok(RECORD));
    let authored = UnitGroupRecord::new(0, 4..12)
        .unwrap()
        .with_tiles(2, 2)
        .with_index_offset(2)
        .with_selection(GroupSelection::List(3))
        .with_index_encoding(UnitIndexEncoding::Offsets)
        .with_reference(ReferenceMode::Previous);
    assert_eq!(authored, record);
}

#[test]
fn selection_and_range_forms_share_one_resolution_contract() {
    let codings = CodingTable::open(&CODINGS).unwrap();
    for selection_form in [
        GroupSelection::All,
        GroupSelection::List(3),
        GroupSelection::Bitmap,
    ] {
        let selected = match selection_form {
            GroupSelection::All => &[0, 1, 2, 3, 4, 5][..],
            _ => &[0, 2, 5][..],
        };
        let lengths = vec![2; selected.len()];
        for encoding in [
            None,
            Some(UnitIndexEncoding::Offsets),
            Some(UnitIndexEncoding::Lengths16),
            Some(UnitIndexEncoding::Lengths32),
        ] {
            let selection_encoding = match selection_form {
                GroupSelection::All => None,
                GroupSelection::List(_) => Some(UnitSelectionEncoding::List),
                GroupSelection::Bitmap => Some(UnitSelectionEncoding::Bitmap),
            };
            let selection_len = selection_encoding
                .map(|encoding| encoding.encoded_len(6, selected).unwrap())
                .unwrap_or(0);
            let range_len = encoding
                .map(|encoding| {
                    encoding
                        .encoded_len(&lengths, crate::ByteAlignment::ONE)
                        .unwrap()
                })
                .unwrap_or(0);
            let mut indexes = vec![0xa5; selection_len + range_len];
            if let Some(encoding) = selection_encoding {
                encoding.encode_into(6, selected, &mut indexes).unwrap();
            }
            if let Some(encoding) = encoding {
                encoding
                    .encode_into(
                        &lengths,
                        crate::ByteAlignment::ONE,
                        &mut indexes[selection_len..],
                    )
                    .unwrap();
            }
            let data = vec![9; selected.len() * 2];
            let mut record = UnitGroupRecord::new(0, 0..data.len() as u32)
                .unwrap()
                .with_tiles(2, 2)
                .with_selection(selection_form);
            if let Some(encoding) = encoding {
                record = record.with_index_encoding(encoding);
            }
            let bytes = record.encode_record().unwrap();
            let group = UnitGroupRecord::open(&bytes)
                .unwrap()
                .resolve(surface(), codings, &data, &indexes)
                .unwrap();
            let (layout, used) = UnitGroupRecord::open(&bytes)
                .unwrap()
                .layout_with(surface(), data.len() as u32, &indexes, |ordinal| {
                    codings.get(ordinal as usize)
                })
                .unwrap();
            assert_eq!(used, 0..indexes.len() as u32);
            assert_eq!(layout.bind(&data).unwrap(), group);
            assert!(layout.bind(&data[..data.len() - 1]).is_err());
            assert!(
                group
                    .iter()
                    .map(|unit| unit.cell())
                    .eq(selected.iter().copied())
            );
            assert!(group.iter().all(|unit| unit.data() == [9, 9]));
        }
    }
    let whole = UnitGroupRecord::new(0, 0..3)
        .unwrap()
        .resolve(surface(), codings, &[1, 2, 3], &[])
        .unwrap();
    assert_eq!(whole.len(), 1);
    assert_eq!(
        whole.get(0).unwrap().region(),
        Region::new(0, 0, 5, 3).unwrap()
    );
    let planar_record = UnitGroupRecord::new(0, 0..6)
        .unwrap()
        .with_tiles(1, 1)
        .with_planes(GroupPlanes::Plane(1));
    let planar_bytes = planar_record.encode_record().unwrap();
    assert_eq!(planar_bytes[29], 1);
    assert_eq!(planar_bytes[34], 1);
    let planar = UnitGroupRecord::open(&planar_bytes)
        .unwrap()
        .resolve(surface(), codings, &[1; 6], &[])
        .unwrap();
    assert_eq!(
        planar.get(5).unwrap().region(),
        Region::new(2, 1, 1, 1).unwrap()
    );
}

#[test]
fn malformed_records_and_resolved_bounds_are_rejected_before_writes() {
    for offset in [28, 30, 31, 32, 33, 34, 35] {
        let mut record = RECORD;
        record[offset] = 255;
        assert!(UnitGroupRecord::open(&record).is_err());
    }
    for length in 0..36 {
        assert_eq!(
            UnitGroupRecord::open(&RECORD[..length]),
            Err(UnitGroupRecordError::Truncated)
        );
    }
    let mut overflow = RECORD;
    overflow[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        UnitGroupRecord::open(&overflow),
        Err(UnitGroupRecordError::SizeOverflow)
    );
    let mut noncanonical = RECORD;
    noncanonical[31] = 0;
    assert_eq!(
        UnitGroupRecord::open(&noncanonical),
        Err(UnitGroupRecordError::NonCanonical { offset: 24 })
    );
    noncanonical = RECORD;
    noncanonical[28] = 0;
    assert_eq!(
        UnitGroupRecord::open(&noncanonical),
        Err(UnitGroupRecordError::NonCanonical { offset: 16 })
    );
    let base = UnitGroupRecord::new(0, 0..4).unwrap();
    for record in [
        base.with_tiles(0, 1),
        base.with_planes(GroupPlanes::Joint(0)),
        base.with_index_offset(1),
        UnitGroupRecord::new(0, 1..4)
            .unwrap()
            .with_input_alignment(crate::ByteAlignment::new(64).unwrap()),
    ] {
        assert!(record.encode_record().is_err());
    }
    assert!(crate::ByteAlignment::new(3).is_err());
    let codings = CodingTable::open(&CODINGS).unwrap();
    let record = UnitGroupRecord::open(&RECORD).unwrap();
    assert_eq!(
        record.resolve(surface(), codings, &[1; 11], &INDEXES),
        Err(UnitGroupRecordError::DataOutOfBounds)
    );
    assert_eq!(
        record.resolve(surface(), codings, &[1; 12], &INDEXES[..29]),
        Err(UnitGroupRecordError::IndexOutOfBounds)
    );
    assert_eq!(
        UnitGroupRecord::new(1, 0..1)
            .unwrap()
            .resolve(surface(), codings, &[1], &[]),
        Err(UnitGroupRecordError::MissingCoding(1))
    );
    assert!(matches!(
        base.with_planes(GroupPlanes::Plane(7))
            .resolve(surface(), codings, &[1; 4], &[]),
        Err(UnitGroupRecordError::Group(UnitGroupError::InvalidPlanes(
            _
        )))
    ));
}
