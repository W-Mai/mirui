use super::*;
use crate::{
    PayloadLimits,
    frames::FramesView,
    image::{ColorDescription, SampleLayout, SurfaceRequirements},
};
use alloc::vec;

fn surface() -> SurfaceDescriptor {
    SurfaceDescriptor::new(4, 1, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap()
}

#[test]
fn selects_keyframe_omission_and_delta_then_replays_exactly() {
    let sequence = FrameSequence::new(4, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(2)
        .unwrap();
    let first = [
        10, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255,
    ];
    let same = first;
    let changed = [
        11, 20, 30, 255, 11, 20, 30, 255, 11, 20, 30, 255, 11, 20, 30, 255,
    ];
    let last = [
        12, 20, 30, 255, 12, 20, 30, 255, 12, 20, 30, 255, 12, 20, 30, 255,
    ];
    let profiles = FrameEncodingSet::lossless()
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false);
    let mut encoder = FramesEncoder::new(sequence, surface())
        .unwrap()
        .with_profiles(profiles)
        .unwrap();
    for frame in [&first[..], &same, &changed, &last] {
        encoder.push(frame).unwrap();
    }
    let encoded = encoder.finish().unwrap();
    assert_eq!(encoded.as_ref(), encoded.payload());
    assert_eq!(encoded.reports()[0].storage(), FrameStorage::Keyframe);
    assert_eq!(encoded.reports()[1].storage(), FrameStorage::Omitted);
    assert_eq!(encoded.reports()[2].storage(), FrameStorage::Delta);
    assert_eq!(encoded.reports()[3].storage(), FrameStorage::Keyframe);

    let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
    let mut groups = [None];
    let mut canvas = [0; 16];
    let mut workspace = [0; 16];
    let mut playback = frames
        .test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut groups,
            &mut canvas,
            &mut workspace,
            &mut [],
        )
        .unwrap();
    for (index, expected) in [first, same, changed, last].into_iter().enumerate() {
        let view = playback.present(index as u32).unwrap();
        assert_eq!(view.plane(0).unwrap().bytes(), &expected);
    }
}

#[test]
fn explicit_frame_durations_roundtrip_and_zero_is_atomic() {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let first = [
        10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255,
    ];
    let second = [
        11, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 1, 2, 3, 255,
    ];
    let mut encoder = FramesEncoder::new(sequence, surface()).unwrap();
    assert_eq!(
        encoder.push_with_duration(&first, 0),
        Err(FrameWriteError::Timing(FrameTimingError::ZeroDuration {
            frame: 0,
        }))
    );
    assert_eq!(encoder.frame_count(), 0);
    encoder.push_with_duration(&first, 40).unwrap();
    encoder.push_with_duration(&second, 75).unwrap();

    let encoded = encoder.finish().unwrap();
    let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
    assert_eq!(frames.frame(0).unwrap().duration_ticks(), 40);
    assert_eq!(frames.frame(1).unwrap().duration_ticks(), 75);
}

#[test]
fn aligns_group_starts_and_reports_complete_incremental_bytes() {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let profiles = FrameEncodingSet::lossless()
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false)
        .with_delta(false);
    let mut encoder = FramesEncoder::new(sequence, surface())
        .unwrap()
        .with_profiles(profiles)
        .unwrap()
        .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
        .unwrap();
    encoder.push(&[1; 16]).unwrap();
    encoder.push(&[2; 16]).unwrap();
    let encoded = encoder.finish().unwrap();
    assert_eq!(encoded.reports()[0].stored_bytes(), 16 + 36 + 8);
    assert_eq!(encoded.reports()[1].stored_bytes(), 48 + 16 + 36);
    #[repr(align(64))]
    struct Aligned([u8; 1024]);
    let mut aligned = Aligned([0; 1024]);
    aligned.0[..encoded.payload().len()].copy_from_slice(encoded.payload());
    let frames = FramesView::open_at(
        &aligned.0[..encoded.payload().len()],
        0,
        &PayloadLimits::HOST,
    )
    .unwrap();
    let mut slots = [None];
    let groups = frames
        .groups_into(
            1,
            &mut slots,
            &mut crate::image::CoverageBudget::new(u64::MAX),
        )
        .unwrap();
    assert_eq!(groups.len(), 1);
    assert!(slots[0].unwrap().get(0).unwrap().data_address_is_aligned());
}

#[test]
fn validates_lengths_counts_and_policy_before_mutating_output() {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    assert!(matches!(
        FramesEncoder::new(sequence, surface())
            .unwrap()
            .with_policy(FramePolicy::new(2)),
        Err(FrameWriteError::DeltaPolicyExceedsSequence { .. })
    ));
    let mut encoder = FramesEncoder::new(sequence, surface()).unwrap();
    assert_eq!(
        encoder.push(&[0; 15]),
        Err(FrameWriteError::SampleLengthMismatch {
            expected: 16,
            actual: 15
        })
    );
    assert_eq!(encoder.frame_count(), 0);
    encoder.push(&[0; 16]).unwrap();
    assert!(matches!(
        encoder.finish(),
        Err(FrameWriteError::FrameCountMismatch {
            expected: 2,
            actual: 1
        })
    ));
}

#[test]
fn quantized_history_is_reconstructed_before_the_next_delta() {
    let surface = SurfaceDescriptor::new(8, 8, SampleLayout::L8, ColorDescription::SRGB).unwrap();
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let profiles = FrameEncodingSet::lossless()
        .with_raw(false)
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false)
        .with_quantized_frequency(10)
        .unwrap();
    let source = core::array::from_fn::<_, 64, _>(|index| (index * 37 + 11) as u8);
    let (_, reconstructed) =
        encode_frequency(Frequency::quantized(10).unwrap(), surface, &source).unwrap();
    let second: Vec<_> = reconstructed
        .unwrap()
        .into_iter()
        .map(|sample| sample.wrapping_add(1))
        .collect();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(profiles)
        .unwrap()
        .with_policy(FramePolicy::new(1).allow_lossy())
        .unwrap();
    encoder.push(&source).unwrap();
    encoder.push(&second).unwrap();
    let encoded = encoder.finish().unwrap();
    assert_eq!(
        encoded.reports()[0].encoding(),
        Some(FrameEncoding::FrequencyQuantized(10))
    );
    assert_eq!(encoded.reports()[1].encoding(), Some(FrameEncoding::Delta));

    let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
    let mut groups = [None];
    let mut canvas = [0; 64];
    let mut workspace = [0; 64];
    let mut playback = frames
        .test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut groups,
            &mut canvas,
            &mut workspace,
            &mut [],
        )
        .unwrap();
    let first = playback.present(0).unwrap().plane(0).unwrap().bytes();
    assert_ne!(first, source);
    assert_eq!(
        playback.present(1).unwrap().plane(0).unwrap().bytes(),
        &second
    );
}

#[test]
fn quantized_only_profile_requires_explicit_loss_policy() {
    let surface = SurfaceDescriptor::new(8, 8, SampleLayout::L8, ColorDescription::SRGB).unwrap();
    let profiles = FrameEncodingSet::lossless()
        .with_raw(false)
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false)
        .with_delta(false)
        .with_quantized_frequency(50)
        .unwrap();
    let mut encoder = FramesEncoder::new(FrameSequence::new(1, 1_000, 40).unwrap(), surface)
        .unwrap()
        .with_profiles(profiles)
        .unwrap();
    assert_eq!(
        encoder.push(&[127; 64]),
        Err(FrameWriteError::Candidate(
            FrameSelectionError::NoCandidate { frame: 0 }
        ))
    );
    assert_eq!(encoder.frame_count(), 0);
}

#[test]
fn reversible_frequency_roundtrips_joint_yuv_planes() {
    let surface = SurfaceDescriptor::new(
        4,
        4,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let sequence = FrameSequence::new(1, 1_000, 40).unwrap();
    let profiles = FrameEncodingSet::lossless()
        .with_raw(false)
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_delta(false);
    let source = core::array::from_fn::<_, 24, _>(|index| (index * 19 + 7) as u8);
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(profiles)
        .unwrap();
    encoder.push(&source).unwrap();
    let encoded = encoder.finish().unwrap();
    assert_eq!(
        encoded.reports()[0].encoding(),
        Some(FrameEncoding::FrequencyReversible)
    );

    let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
    let mut groups = [None];
    let mut canvas = [0; 24];
    let mut workspace = [0; 24];
    let mut playback = frames
        .test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut groups,
            &mut canvas,
            &mut workspace,
            &mut [],
        )
        .unwrap();
    let view = playback.present(0).unwrap();
    let decoded: Vec<_> = view
        .planes()
        .flat_map(|plane| plane.rows().unwrap())
        .flatten()
        .copied()
        .collect();
    assert_eq!(decoded, source);
}

#[test]
fn sparse_raw_frame_stores_only_changed_tiles_and_replays_exactly() {
    let surface =
        SurfaceDescriptor::new(64, 64, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let profiles = raw_only_profiles();
    let first = vec![0; 64 * 64 * 4];
    let mut second = first.clone();
    let changed = surface.region(16, 32, 16, 16).unwrap();
    TightSurface::replace_region(surface, &mut second, changed, &[0x5a; 16 * 16 * 4]).unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(profiles)
        .unwrap()
        .with_tiles(16, 16)
        .unwrap();
    encoder.push(&first).unwrap();
    let report = encoder.push(&second).unwrap();
    assert_eq!(report.storage(), FrameStorage::Sparse);
    assert_eq!(report.encoding(), Some(FrameEncoding::Raw));
    assert_eq!(report.encoded_bytes(), 16 * 16 * 4);
    let encoded = encoder.finish().unwrap();

    let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
    let mut slots = [None];
    let groups = frames
        .groups_into(
            1,
            &mut slots,
            &mut crate::image::CoverageBudget::new(u64::MAX),
        )
        .unwrap();
    let group = groups.iter().next().unwrap();
    assert_eq!(group.len(), 1);
    assert_eq!(group.grid().tile_width(), 16);
    assert_eq!(group.get(0).unwrap().cell(), 9);

    let mut canvas = vec![0; second.len()];
    let mut workspace = vec![0; second.len()];
    let mut playback = frames
        .test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut slots,
            &mut canvas,
            &mut workspace,
            &mut [],
        )
        .unwrap();
    playback.present(0).unwrap();
    assert_eq!(tight_frame(playback.present(1).unwrap()), second);
}

#[test]
fn sparse_edge_tiles_use_compact_lengths_and_aligned_unit_starts() {
    let surface = SurfaceDescriptor::new(40, 8, SampleLayout::L8, ColorDescription::SRGB).unwrap();
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let first = [0; 320];
    let mut second = first;
    TightSurface::replace_region(
        surface,
        &mut second,
        surface.region(0, 0, 16, 8).unwrap(),
        &[1; 128],
    )
    .unwrap();
    TightSurface::replace_region(
        surface,
        &mut second,
        surface.region(32, 0, 8, 8).unwrap(),
        &[2; 64],
    )
    .unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(raw_only_profiles())
        .unwrap()
        .with_tiles(16, 8)
        .unwrap()
        .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
        .unwrap();
    encoder.push(&first).unwrap();
    assert_eq!(
        encoder.push(&second).unwrap().storage(),
        FrameStorage::Sparse
    );
    let encoded = encoder.finish().unwrap();

    #[repr(align(64))]
    struct Aligned([u8; 2048]);
    let mut aligned = Aligned([0; 2048]);
    aligned.0[..encoded.payload().len()].copy_from_slice(encoded.payload());
    let frames = FramesView::open_at(
        &aligned.0[..encoded.payload().len()],
        0,
        &PayloadLimits::HOST,
    )
    .unwrap();
    let mut slots = [None];
    let groups = frames
        .groups_into(
            1,
            &mut slots,
            &mut crate::image::CoverageBudget::new(u64::MAX),
        )
        .unwrap();
    let group = groups.iter().next().unwrap();
    assert_eq!(group.len(), 2);
    assert!(group.data_addresses_are_aligned());
    assert_eq!(group.get(0).unwrap().data().len(), 128);
    assert_eq!(group.get(1).unwrap().data().len(), 64);
    assert!(group.iter().all(|unit| unit.data_address_is_aligned()));
}

#[test]
fn sparse_regions_preserve_joint_yuv_edges_and_packed_neighbours() {
    let nv12 = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let first = [0; 27];
    let mut second = first;
    TightSurface::replace_region(
        nv12,
        &mut second,
        nv12.region(4, 2, 1, 1).unwrap(),
        &[7, 8, 9],
    )
    .unwrap();
    sparse_raw_roundtrip(nv12, 4, 2, &first, &second);

    let indexed = SurfaceDescriptor::new(17, 2, SampleLayout::I1, ColorDescription::SRGB).unwrap();
    let first = [0b1111_0000, 0, 0, 0b0000_1111, 0, 0];
    let mut second = first;
    TightSurface::replace_region(
        indexed,
        &mut second,
        indexed.region(8, 1, 8, 1).unwrap(),
        &[0b1010_1010],
    )
    .unwrap();
    assert_eq!(second[3], first[3]);
    assert_eq!(second[4], 0b1010_1010);
    sparse_raw_roundtrip(indexed, 8, 1, &first, &second);
}

#[test]
fn quantized_sparse_history_tracks_the_reconstructed_tiles() {
    let surface = SurfaceDescriptor::new(32, 16, SampleLayout::L8, ColorDescription::SRGB).unwrap();
    let sequence = FrameSequence::new(3, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(2)
        .unwrap();
    let profiles = FrameEncodingSet::lossless()
        .with_raw(false)
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false)
        .with_delta(false)
        .with_quantized_frequency(35)
        .unwrap();
    let first = core::array::from_fn::<_, 512, _>(|index| (index * 29 + 7) as u8);
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(profiles)
        .unwrap()
        .with_policy(FramePolicy::new(2).allow_lossy())
        .unwrap()
        .with_tiles(16, 8)
        .unwrap();
    encoder.push(&first).unwrap();
    let mut second = encoder.previous.clone();
    TightSurface::replace_region(
        surface,
        &mut second,
        surface.region(16, 8, 16, 8).unwrap(),
        &core::array::from_fn::<_, 128, _>(|index| (index * 47 + 13) as u8),
    )
    .unwrap();
    let report = encoder.push(&second).unwrap();
    assert_eq!(report.storage(), FrameStorage::Sparse);
    assert_eq!(
        report.encoding(),
        Some(FrameEncoding::FrequencyQuantized(35))
    );
    assert_ne!(encoder.previous, second);
    let reconstructed = encoder.previous.clone();
    assert_eq!(
        encoder.push(&reconstructed).unwrap().storage(),
        FrameStorage::Omitted
    );
}

#[test]
fn every_lossless_sparse_profile_replays_the_selected_tiles() {
    let surface =
        SurfaceDescriptor::new(64, 64, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let first: Vec<_> = (0..64 * 64 * 4)
        .map(|index| (index * 73 + index / 11 + 19) as u8)
        .collect();
    let mut second = first.clone();
    TightSurface::replace_region(
        surface,
        &mut second,
        surface.region(32, 16, 16, 16).unwrap(),
        &core::array::from_fn::<_, 1024, _>(|index| (index * 31 + 5) as u8),
    )
    .unwrap();

    for encoding in [
        FrameEncoding::Rle,
        FrameEncoding::Pixel,
        FrameEncoding::Lz4,
        FrameEncoding::FrequencyReversible,
        FrameEncoding::Delta,
    ] {
        let sequence = FrameSequence::new(2, 1_000, 40)
            .unwrap()
            .with_max_delta_frames(1)
            .unwrap();
        let mut encoder = FramesEncoder::new(sequence, surface)
            .unwrap()
            .with_profiles(raw_only_profiles())
            .unwrap()
            .with_tiles(16, 16)
            .unwrap();
        encoder.push(&first).unwrap();
        encoder.profiles = only_profile(encoding);
        let report = encoder.push(&second).unwrap();
        assert_eq!(report.storage(), FrameStorage::Sparse, "{encoding:?}");
        assert_eq!(report.encoding(), Some(encoding));
        let encoded = encoder.finish().unwrap();
        let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
        let mut slots = [None];
        let mut canvas = vec![0; second.len()];
        let mut workspace = vec![0; second.len()];
        let mut playback = frames
            .test_session(
                SurfaceRequirements::new(),
                &PayloadLimits::HOST,
                &mut slots,
                &mut canvas,
                &mut workspace,
                &mut [],
            )
            .unwrap();
        playback.present(0).unwrap();
        assert_eq!(tight_frame(playback.present(1).unwrap()), second);
    }
}

fn raw_only_profiles() -> FrameEncodingSet {
    FrameEncodingSet::lossless()
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false)
        .with_delta(false)
}

fn only_profile(encoding: FrameEncoding) -> FrameEncodingSet {
    FrameEncodingSet {
        raw: false,
        rle: encoding == FrameEncoding::Rle,
        pixel: encoding == FrameEncoding::Pixel,
        lz4: encoding == FrameEncoding::Lz4,
        frequency_reversible: encoding == FrameEncoding::FrequencyReversible,
        frequency_quality: None,
        delta: encoding == FrameEncoding::Delta,
    }
}

fn sparse_raw_roundtrip(
    surface: SurfaceDescriptor,
    tile_width: u32,
    tile_height: u32,
    first: &[u8],
    second: &[u8],
) {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(raw_only_profiles())
        .unwrap()
        .with_tiles(tile_width, tile_height)
        .unwrap();
    if let Some(entries) = surface.sample_layout().color_table_entries() {
        let mut rgba = vec![0; entries as usize * 4];
        for color in rgba.chunks_exact_mut(4) {
            color[3] = 255;
        }
        encoder = encoder.with_color_table(&rgba).unwrap();
    }
    encoder.push(first).unwrap();
    assert_eq!(
        encoder.push(second).unwrap().storage(),
        FrameStorage::Sparse
    );
    let encoded = encoder.finish().unwrap();
    let frames = FramesView::open(encoded.payload(), &PayloadLimits::HOST).unwrap();
    let mut slots = [None];
    let mut canvas = vec![0; second.len()];
    let mut workspace = vec![0; second.len()];
    let mut playback = frames
        .test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut slots,
            &mut canvas,
            &mut workspace,
            &mut [],
        )
        .unwrap();
    playback.present(0).unwrap();
    assert_eq!(tight_frame(playback.present(1).unwrap()), second);
}

fn tight_frame(view: crate::image::SurfaceView<'_>) -> Vec<u8> {
    view.planes()
        .flat_map(|plane| plane.rows().unwrap())
        .flatten()
        .copied()
        .collect()
}
