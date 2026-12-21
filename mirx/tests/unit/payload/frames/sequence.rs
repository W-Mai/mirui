use super::*;

#[test]
fn canonical_record_roundtrips_all_shared_state() {
    let sequence = FrameSequence::new(300, 1_000, 40)
        .unwrap()
        .with_play_count(3)
        .with_max_delta_frames(15)
        .unwrap()
        .with_default_composition(BlendMode::SourceOver, DisposalMode::Clear);
    let bytes = sequence.encode_record();
    assert_eq!(bytes.len(), FRAME_SEQUENCE_RECORD_LEN);
    assert_eq!(FrameSequence::open(&bytes), Ok(sequence));
    assert_eq!(sequence.frame_count(), 300);
    assert_eq!(sequence.timescale_hz(), 1_000);
    assert_eq!(sequence.default_duration_ticks(), 40);
    assert_eq!(sequence.play_count(), 3);
    assert_eq!(sequence.max_delta_frames(), 15);
    assert_eq!(sequence.default_blend(), BlendMode::SourceOver);
    assert_eq!(sequence.default_disposal(), DisposalMode::Clear);
}

#[test]
fn invalid_values_are_rejected_before_emission() {
    assert_eq!(FrameSequence::new(0, 1, 1), Err(FrameSequenceError::Empty));
    assert_eq!(
        FrameSequence::new(1, 0, 1),
        Err(FrameSequenceError::InvalidTimescale(0))
    );
    assert_eq!(
        FrameSequence::new(1, 1, 0),
        Err(FrameSequenceError::ZeroDefaultDuration)
    );
    assert_eq!(
        FrameSequence::new(2, 1, 1)
            .unwrap()
            .with_max_delta_frames(2),
        Err(FrameSequenceError::InvalidDeltaBound {
            frame_count: 2,
            max_delta_frames: 2,
        })
    );
}

#[test]
fn unknown_composition_and_truncation_are_rejected() {
    let bytes = FrameSequence::new(2, 60, 1).unwrap().encode_record();
    for end in 0..FRAME_SEQUENCE_RECORD_LEN {
        assert_eq!(
            FrameSequence::open(&bytes[..end]),
            Err(FrameSequenceError::Truncated {
                needed: FRAME_SEQUENCE_RECORD_LEN,
                available: end,
            })
        );
    }
    let mut unknown = bytes;
    unknown[18] = 9;
    assert_eq!(
        FrameSequence::open(&unknown),
        Err(FrameSequenceError::UnknownBlendMode(9))
    );
    unknown = bytes;
    unknown[19] = 9;
    assert_eq!(
        FrameSequence::open(&unknown),
        Err(FrameSequenceError::UnknownDisposalMode(9))
    );
}
