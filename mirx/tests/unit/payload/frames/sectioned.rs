use alloc::{vec, vec::Vec};

use super::super::frame_map::FrameMapAsset;
use super::*;
use crate::{
    coding::CodingId,
    frames::{BlendMode, DisposalMode, FrameCompositionOverride},
    image::{ColorDescription, CoverageError, SampleLayout, UnitGroup, UnitGroupRecord},
    media::{
        CodingRecord, DataIntegrity, MEDIA_HEADER_LEN, MEDIA_SECTION_LEN, MEDIA_VERSION,
        MediaSectionKind, output::PayloadOutput,
    },
    wire::write_u16_le,
};

fn payload(references: [ReferenceMode; 2]) -> Vec<u8> {
    payload_with_map(references, &[1, 2, 2])
}

fn payload_with_map(references: [ReferenceMode; 2], frame_ends: &[u32]) -> Vec<u8> {
    let sequence = FrameSequence::new(3, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(2)
        .unwrap();
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let records = [
        UnitGroupRecord::new(0, 0..1)
            .unwrap()
            .with_reference(references[0]),
        UnitGroupRecord::new(0, 1..2)
            .unwrap()
            .with_reference(references[1]),
    ];
    let map = FrameMapAsset::new(frame_ends).unwrap();
    let durations = FrameTimingAsset::new(&[40, 80, 40], 40).unwrap();
    let compositions = [FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::SourceOver, DisposalMode::Keep),
    )];
    let compositions = FrameCompositionAsset::new(&compositions, sequence, surface).unwrap();
    let keyframes = [0];
    let keyframes = KeyframeIndexAsset::new(&keyframes, sequence).unwrap();
    let coding = [CodingRecord::new(CodingId::new(42), 1, &[])];
    let coding_len = CodingTable::encoded_len(&coding).unwrap();
    let section_count = 9usize;
    let directory_end = MEDIA_HEADER_LEN + section_count * MEDIA_SECTION_LEN;
    let sequence_offset = directory_end;
    let surface_offset = sequence_offset + FRAME_SEQUENCE_RECORD_LEN;
    let coding_offset = surface_offset + SURFACE_RECORD_LEN;
    let groups_offset = coding_offset + coding_len;
    let map_offset = groups_offset + records.len() * UNIT_GROUP_RECORD_LEN;
    let timing_offset = map_offset + map.encoded_len();
    let composition_offset = timing_offset + durations.encoded_len();
    let keyframes_offset = composition_offset + compositions.encoded_len();
    let data_offset = keyframes_offset + keyframes.encoded_len();
    let payload_len = data_offset + 2 + 4;
    let mut bytes = vec![0; payload_len];
    let mut output = PayloadOutput::buffer(&mut bytes);
    let mut header = [0; MEDIA_HEADER_LEN];
    header[0] = MEDIA_VERSION;
    write_u16_le(&mut header, 2, section_count as u16);
    output.header(&header);
    for (kind, offset, size) in [
        (
            MediaSectionKind::SEQUENCE,
            sequence_offset,
            FRAME_SEQUENCE_RECORD_LEN,
        ),
        (
            MediaSectionKind::SURFACE,
            surface_offset,
            SURFACE_RECORD_LEN,
        ),
        (MediaSectionKind::CODINGS, coding_offset, coding_len),
        (
            MediaSectionKind::UNIT_GROUPS,
            groups_offset,
            records.len() * UNIT_GROUP_RECORD_LEN,
        ),
        (MediaSectionKind::FRAME_MAP, map_offset, map.encoded_len()),
        (
            MediaSectionKind::FRAME_TIMING,
            timing_offset,
            durations.encoded_len(),
        ),
        (
            MediaSectionKind::FRAME_COMPOSITION,
            composition_offset,
            compositions.encoded_len(),
        ),
        (
            MediaSectionKind::KEYFRAME_INDEX,
            keyframes_offset,
            keyframes.encoded_len(),
        ),
        (MediaSectionKind::DATA, data_offset, 2),
    ] {
        output.section(kind, offset, size);
    }
    output.write(&sequence.encode_record());
    let surface_bytes = surface.encode_record();
    output.write(&surface_bytes);
    let mut coding_bytes = vec![0; coding_len];
    CodingTable::encode_into(&coding, &mut coding_bytes).unwrap();
    output.write(&coding_bytes);
    for record in records {
        output.write(&record.encode_record().unwrap());
    }
    let mut map_bytes = vec![0; map.encoded_len()];
    map.encode_into(&mut map_bytes);
    output.write(&map_bytes);
    let mut timing_bytes = vec![0; durations.encoded_len()];
    durations.encode_into(&mut timing_bytes);
    output.write(&timing_bytes);
    let mut composition_bytes = vec![0; compositions.encoded_len()];
    compositions.encode_into(&mut composition_bytes);
    output.write(&composition_bytes);
    let mut keyframe_bytes = vec![0; keyframes.encoded_len()];
    keyframes.encode_into(&mut keyframe_bytes);
    output.write(&keyframe_bytes);
    output.begin_data(DataIntegrity::Whole);
    output.write(&[0xaa, 0xbb]);
    assert!(output.finish());
    bytes
}

#[test]
fn sectioned_metadata_resolves_defaults_overrides_references_and_noop_frames() {
    let bytes = payload([ReferenceMode::Independent, ReferenceMode::Previous]);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    assert_eq!(frames.sequence().frame_count(), 3);
    assert_eq!(frames.surface().width(), 2);
    assert_eq!(frames.group_count(), 2);
    assert_eq!(frames.frame(0).unwrap().groups(), 0..1);
    assert_eq!(frames.frame(0).unwrap().duration_ticks(), 40);
    assert_eq!(frames.frame(1).unwrap().duration_ticks(), 80);
    assert_eq!(
        frames.frame(1).unwrap().composition().blend(),
        BlendMode::SourceOver
    );
    assert!(frames.frame(2).unwrap().is_noop());
    assert_eq!(frames.keyframes().unwrap().previous(2), Some(0));
    let mut empty = [];
    assert!(matches!(
        frames.groups_into(1, &mut empty, &mut CoverageBudget::new(100)),
        Err(FramesError::WorkspaceTooSmall {
            needed: 1,
            available: 0,
        })
    ));
    let mut slots = [None];
    let groups = frames
        .groups_into(1, &mut slots, &mut CoverageBudget::new(100))
        .unwrap();
    assert_eq!(groups.presentation().index(), 1);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups.iter().len(), 1);
    assert_eq!(groups.get(0).unwrap().reference(), ReferenceMode::Previous);
    assert_eq!(groups.validate_unit(0, 0).unwrap(), 2);
    frames.validate_data().unwrap();
}

#[test]
fn canonical_asset_roundtrips_every_optional_column() {
    let sequence = FrameSequence::new(3, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(2)
        .unwrap();
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let codings = [CodingRecord::new(CodingId::new(42), 1, &[])];
    let groups = [
        UnitGroupRecord::new(0, 0..1).unwrap(),
        UnitGroupRecord::new(0, 1..2)
            .unwrap()
            .with_reference(ReferenceMode::Previous),
    ];
    let durations = [40, 80, 40];
    let compositions = [FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::SourceOver, DisposalMode::Keep),
    )];
    let keyframes = [0];
    let asset = FramesAsset::from_records(
        sequence,
        surface,
        &codings,
        &groups,
        &[1, 1, 0],
        &[],
        &[0xaa, 0xbb],
    )
    .unwrap()
    .with_durations(&durations)
    .unwrap()
    .with_composition(&compositions)
    .unwrap()
    .with_keyframes(&keyframes)
    .unwrap();
    let needed = asset.encoded_len().unwrap();
    let mut short = vec![0x5a; needed - 1];
    assert_eq!(
        asset.encode_into(&mut short),
        Err(FramesEncodeError::BufferTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert!(short.iter().all(|&byte| byte == 0x5a));

    let bytes = asset.encode().unwrap();
    assert_eq!(bytes.len(), needed);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    assert_eq!(frames.sequence(), sequence);
    assert_eq!(frames.surface(), surface);
    assert_eq!(frames.frame(1).unwrap().duration_ticks(), 80);
    assert_eq!(
        frames.frame(1).unwrap().composition().blend(),
        BlendMode::SourceOver
    );
    assert!(frames.frame(2).unwrap().is_noop());
    assert_eq!(frames.keyframes().unwrap().previous(2), Some(0));
    frames.validate_data().unwrap();
}

#[test]
fn authoring_aligns_data_and_integrity_covers_inter_group_padding() {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let coding = CodingRecord::new(CodingId::new(42), 1, &[]);
    let first = [1];
    let second = [2];
    let groups = [
        UnitGroup::builder(surface, coding, &first)
            .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
            .build()
            .unwrap(),
        UnitGroup::builder(surface, coding, &second)
            .with_reference(ReferenceMode::Previous)
            .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
            .build()
            .unwrap(),
    ];
    let integrity_ends = [1, 64, 65];
    let asset = FramesAsset::new(sequence, surface, &groups, &[1, 1])
        .unwrap()
        .with_integrity(DataIntegrity::Indexed(&integrity_ends));
    let mut bytes = asset.encode().unwrap();
    let media = MediaPayload::open(&bytes).unwrap();
    let data_offset = media
        .section(MediaSectionKind::DATA)
        .unwrap()
        .descriptor()
        .offset();
    assert_eq!(data_offset % 64, 0);
    assert_eq!(media.section(MediaSectionKind::DATA).unwrap().bytes()[0], 1);
    assert!(
        media.section(MediaSectionKind::DATA).unwrap().bytes()[1..64]
            .iter()
            .all(|byte| *byte == 0)
    );
    assert_eq!(
        media.section(MediaSectionKind::DATA).unwrap().bytes()[64],
        2
    );
    let frames = FramesView::open_at(&bytes, 64, &PayloadLimits::HOST).unwrap();
    assert_eq!(frames.codings().len(), 1);
    frames.validate_data().unwrap();

    bytes[data_offset as usize + 32] ^= 1;
    let frames = FramesView::open_at(&bytes, 64, &PayloadLimits::HOST).unwrap();
    assert!(frames.validate_data().is_err());
}

#[test]
fn first_frame_and_per_frame_reference_modes_are_strict() {
    let first = payload([ReferenceMode::Previous, ReferenceMode::Previous]);
    assert_eq!(
        FramesView::open(&first, &PayloadLimits::HOST),
        Err(FramesError::FirstFrameDependsOnPrevious)
    );
    let mixed = payload([ReferenceMode::Independent, ReferenceMode::Independent]);
    let frames = FramesView::open(&mixed, &PayloadLimits::HOST).unwrap();
    assert_eq!(frames.frame(1).unwrap().groups(), 1..2);
}

#[test]
fn frame_and_group_limits_apply_before_runtime_materialization() {
    let bytes = payload([ReferenceMode::Independent, ReferenceMode::Previous]);
    assert_eq!(
        FramesView::open(&bytes, &PayloadLimits::HOST.with_max_frame_records(2),),
        Err(FramesError::TooManyFrames { count: 3, limit: 2 })
    );
    assert_eq!(
        FramesView::open(&bytes, &PayloadLimits::HOST.with_max_raster_groups(1),),
        Err(FramesError::TooManyGroups { count: 2, limit: 1 })
    );
    assert_eq!(
        FramesView::open(&bytes, &PayloadLimits::HOST.with_max_raster_work(0),),
        Err(FramesError::Storage(EncodedImageError::Coverage(
            CoverageError::BudgetExceeded
        )))
    );
}

#[test]
fn every_independent_frame_must_cover_the_surface_exactly() {
    let bytes = payload_with_map(
        [ReferenceMode::Independent, ReferenceMode::Independent],
        &[2, 2, 2],
    );
    assert_eq!(
        FramesView::open(&bytes, &PayloadLimits::HOST),
        Err(FramesError::Storage(EncodedImageError::Coverage(
            CoverageError::AreaMismatch {
                plane: 0,
                expected: 2,
                actual: 4,
            }
        )))
    );
}
