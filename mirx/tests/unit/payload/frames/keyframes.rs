use alloc::vec::Vec;

use super::*;

fn sequence(frames: u32, bound: u16) -> FrameSequence {
    FrameSequence::new(frames, 60, 1)
        .unwrap()
        .with_max_delta_frames(bound)
        .unwrap()
}

#[test]
fn compact_index_roundtrips_and_seeks_backwards() {
    let frames = [0, 4, 8];
    let sequence = sequence(10, 3);
    let asset = KeyframeIndexAsset::new(&frames, sequence).unwrap();
    assert_eq!(asset.encoded_len(), 6);
    let mut bytes = [0xff; 8];
    let len = asset.encode_into(&mut bytes);
    assert_eq!(&bytes[len..], &[0xff; 2]);
    let index = KeyframeIndex::open(&bytes[..len], sequence).unwrap();
    assert_eq!(index.iter().collect::<Vec<_>>(), frames);
    assert_eq!(index.previous(0), Some(0));
    assert_eq!(index.previous(7), Some(4));
    assert_eq!(index.previous(9), Some(8));
    assert_eq!(index.previous(10), None);
}

#[test]
fn gaps_and_tail_obey_the_single_sequence_bound() {
    let sequence = sequence(10, 2);
    assert_eq!(
        KeyframeIndexAsset::new(&[0, 4, 7], sequence),
        Err(KeyframeIndexError::DeltaBoundExceeded {
            previous: 0,
            next: 4,
            delta_frames: 3,
            limit: 2,
        })
    );
    assert_eq!(
        KeyframeIndexAsset::new(&[0, 3, 6], sequence),
        Err(KeyframeIndexError::TailBoundExceeded {
            previous: 6,
            tail_frames: 3,
            limit: 2,
        })
    );
    assert!(KeyframeIndexAsset::new(&[0, 3, 6, 9], sequence).is_ok());
}

#[test]
fn roots_order_and_bounds_are_strict() {
    let sequence = sequence(5, 4);
    assert_eq!(
        KeyframeIndexAsset::new(&[], sequence),
        Err(KeyframeIndexError::Empty)
    );
    assert_eq!(
        KeyframeIndexAsset::new(&[1], sequence),
        Err(KeyframeIndexError::FirstFrameNotIndexed(1))
    );
    assert_eq!(
        KeyframeIndexAsset::new(&[0, 2, 2], sequence),
        Err(KeyframeIndexError::FramesOutOfOrder {
            previous: 2,
            next: 2
        })
    );
    assert_eq!(
        KeyframeIndexAsset::new(&[0, 5], sequence),
        Err(KeyframeIndexError::FrameOutOfBounds {
            frame: 5,
            frame_count: 5
        })
    );
}

#[test]
fn large_sequences_use_u32_indices_without_a_width_field() {
    let sequence = FrameSequence::new(70_000, 1, 1)
        .unwrap()
        .with_max_delta_frames(u16::MAX)
        .unwrap();
    let frames = [0, 65_536];
    let asset = KeyframeIndexAsset::new(&frames, sequence).unwrap();
    assert_eq!(asset.encoded_len(), 8);
    let mut bytes = [0; 8];
    asset.encode_into(&mut bytes);
    let index = KeyframeIndex::open(&bytes, sequence).unwrap();
    assert_eq!(index.get(1), Some(65_536));
}
