use alloc::vec;

use super::*;

#[test]
fn narrow_map_roundtrips_noop_frames_without_allocating_records() {
    let ends = [2, 3, 3, 5];
    let asset = FrameMapAsset::new(&ends).unwrap();
    assert_eq!(asset.encoded_len(), 8);
    let mut bytes = [0xff; 12];
    let len = asset.encode_into(&mut bytes);
    assert_eq!(len, 8);
    assert_eq!(&bytes[len..], &[0xff; 4]);
    let map = FrameMap::open(&bytes[..len], 4).unwrap();
    assert_eq!(map.group_count(), 5);
    assert_eq!(
        map.iter().collect::<vec::Vec<_>>(),
        [0..2, 2..3, 3..3, 3..5]
    );
    assert_eq!(map.get(4), None);
}

#[test]
fn counts_write_the_same_canonical_map_without_endpoint_storage() {
    let counts = [2, 1, 0, 2];
    let counted = FrameCounts::new(&counts).unwrap();
    let mut bytes = [0; 8];
    assert_eq!(counted.encode_into(&mut bytes), 8);
    let map = FrameMap::open(&bytes, 4).unwrap();
    assert_eq!(
        map.iter().collect::<vec::Vec<_>>(),
        [0..2, 2..3, 3..3, 3..5]
    );
}

#[test]
fn wide_map_is_used_only_above_the_u16_group_limit() {
    let ends = [1, u16::MAX as u32 + 1];
    let asset = FrameMapAsset::new(&ends).unwrap();
    assert_eq!(asset.encoded_len(), 8);
    let mut bytes = [0; 8];
    asset.encode_into(&mut bytes);
    let map = FrameMap::open(&bytes, 2).unwrap();
    assert_eq!(map.get(1), Some(1..65_536));

    let mut redundant = [0; 8];
    write_u32_le(&mut redundant, 0, 1);
    write_u32_le(&mut redundant, 4, 2);
    assert_eq!(
        FrameMap::open(&redundant, 2),
        Err(FrameMapError::NonCanonicalWide { group_count: 2 })
    );
}

#[test]
fn malformed_maps_are_rejected() {
    assert_eq!(FrameMapAsset::new(&[]), Err(FrameMapError::Empty));
    assert_eq!(
        FrameMapAsset::new(&[0]),
        Err(FrameMapError::FirstFrameEmpty)
    );
    assert_eq!(
        FrameMapAsset::new(&[2, 1]),
        Err(FrameMapError::GroupsOutOfOrder {
            frame: 1,
            previous: 2,
            next: 1,
        })
    );
    assert_eq!(
        FrameMap::open(&[0, 1, 2], 2),
        Err(FrameMapError::InvalidLength {
            frame_count: 2,
            actual: 3,
        })
    );
}

#[test]
fn iterator_skips_in_constant_time_from_both_ends() {
    let ends = [1, 3, 3, 7, 8];
    let asset = FrameMapAsset::new(&ends).unwrap();
    let mut bytes = [0; 10];
    asset.encode_into(&mut bytes);
    let map = FrameMap::open(&bytes, 5).unwrap();
    let mut iter = map.iter();
    assert_eq!(iter.nth(2), Some(3..3));
    assert_eq!(iter.nth_back(1), Some(3..7));
    assert_eq!(iter.len(), 0);
}

#[test]
fn empty_first_frame_is_rejected_even_when_later_frames_have_groups() {
    assert_eq!(
        FrameMapAsset::new(&[0, 1]),
        Err(FrameMapError::FirstFrameEmpty)
    );
    assert_eq!(
        FrameMap::open(&[0, 0, 1, 0], 2),
        Err(FrameMapError::FirstFrameEmpty)
    );
}

#[test]
fn iterator_front_and_back_meet_cleanly_and_large_skips_exhaust() {
    let ends = [1, 2, 3];
    let asset = FrameMapAsset::new(&ends).unwrap();
    let mut bytes = [0; 6];
    asset.encode_into(&mut bytes);
    let map = FrameMap::open(&bytes, 3).unwrap();

    let mut iter = map.iter();
    assert_eq!(iter.next_back(), Some(2..3));
    assert_eq!(iter.next(), Some(0..1));
    assert_eq!(iter.next(), Some(1..2));
    assert_eq!(iter.next(), None);
    assert_eq!(iter.next_back(), None);
    assert_eq!(iter.len(), 0);

    let mut skip_front = map.iter();
    assert_eq!(skip_front.nth(usize::MAX), None);
    assert_eq!(skip_front.len(), 0);
    assert_eq!(skip_front.next(), None);

    let mut skip_back = map.iter();
    assert_eq!(skip_back.nth_back(usize::MAX), None);
    assert_eq!(skip_back.len(), 0);
    assert_eq!(skip_back.next_back(), None);
}
