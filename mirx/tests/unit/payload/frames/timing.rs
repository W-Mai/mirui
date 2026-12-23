use super::*;

#[test]
fn all_default_durations_omit_the_section() {
    let asset = FrameTimingAsset::new(&[40, 40, 40], 40).unwrap();
    assert!(asset.is_empty());
    assert_eq!(asset.encoded_len(), 0);
    assert_eq!(asset.encode_into(&mut []), 0);
}

#[test]
fn sparse_overrides_roundtrip_and_default_missing_frames() {
    let durations = [40, 80, 40, 40, 120];
    let asset = FrameTimingAsset::new(&durations, 40).unwrap();
    assert_eq!(asset.encoding(), Some(FrameTimingEncoding::Sparse));
    let mut bytes = [0; 20];
    let len = asset.encode_into(&mut bytes);
    assert_eq!(len, 20);
    let timing = FrameTiming::open(&bytes[..len], 5, 40).unwrap();
    assert_eq!(timing.encoding(), FrameTimingEncoding::Sparse);
    for (frame, duration) in durations.into_iter().enumerate() {
        assert_eq!(timing.duration(frame as u32), Some(duration));
    }
    assert_eq!(timing.duration(5), None);
}

#[test]
fn sparse_timeline_skips_default_runs_around_overrides() {
    let mut durations = [10; 1_000];
    durations[500] = 25;
    let asset = FrameTimingAsset::new(&durations, 10).unwrap();
    assert_eq!(asset.encoding(), Some(FrameTimingEncoding::Sparse));
    let mut bytes = [0; 12];
    let len = asset.encode_into(&mut bytes);
    let timing = FrameTiming::open(&bytes[..len], 1_000, 10).unwrap();

    assert_eq!(timing.cycle_duration_ticks(), 10_015);
    assert_eq!(timing.locate(4_999), Some((499, 9)));
    assert_eq!(timing.locate(5_000), Some((500, 0)));
    assert_eq!(timing.locate(5_024), Some((500, 24)));
    assert_eq!(timing.locate(5_025), Some((501, 0)));
    assert_eq!(timing.locate(10_014), Some((999, 9)));
    assert_eq!(timing.locate(10_015), None);
}

#[test]
fn dense_column_wins_ties_and_roundtrips() {
    let durations = [20, 40, 60, 40];
    let asset = FrameTimingAsset::new(&durations, 40).unwrap();
    assert_eq!(asset.encoding(), Some(FrameTimingEncoding::Dense));
    let mut bytes = [0; 20];
    asset.encode_into(&mut bytes);
    let timing = FrameTiming::open(&bytes, 4, 40).unwrap();
    assert_eq!(timing.encoding(), FrameTimingEncoding::Dense);
    assert_eq!(timing.duration(2), Some(60));
}

#[test]
fn nonminimal_and_redundant_wire_forms_are_rejected() {
    let mut dense = [0; 24];
    for (index, duration) in [40, 40, 80, 40, 40].into_iter().enumerate() {
        write_u32_le(&mut dense, FRAME_TIMING_HEADER_LEN + index * 4, duration);
    }
    assert_eq!(
        FrameTiming::open(&dense, 5, 40),
        Err(FrameTimingError::NonCanonicalEncoding {
            expected: FrameTimingEncoding::Sparse,
            actual: FrameTimingEncoding::Dense,
        })
    );

    let mut sparse = [0; 12];
    sparse[0] = 1;
    write_u32_le(&mut sparse, 4, 2);
    write_u32_le(&mut sparse, 8, 40);
    assert_eq!(
        FrameTiming::open(&sparse, 5, 40),
        Err(FrameTimingError::RedundantDefault { frame: 2 })
    );
}

#[test]
fn malformed_tables_are_rejected() {
    let mut unordered = [0; 20];
    unordered[0] = 1;
    write_u32_le(&mut unordered, 4, 2);
    write_u32_le(&mut unordered, 8, 80);
    write_u32_le(&mut unordered, 12, 1);
    write_u32_le(&mut unordered, 16, 60);
    assert_eq!(
        FrameTiming::open(&unordered, 5, 40),
        Err(FrameTimingError::FramesOutOfOrder {
            previous: 2,
            next: 1,
        })
    );
}

#[test]
fn sparse_table_opens_for_u32_max_frame_count() {
    let mut sparse = [0; 12];
    sparse[0] = 1;
    write_u32_le(&mut sparse, 4, u32::MAX - 1);
    write_u32_le(&mut sparse, 8, 80);
    let timing = FrameTiming::open(&sparse, u32::MAX, 40).unwrap();
    assert_eq!(timing.encoding(), FrameTimingEncoding::Sparse);
    assert_eq!(timing.duration(0), Some(40));
    assert_eq!(timing.duration(u32::MAX - 1), Some(80));
}
