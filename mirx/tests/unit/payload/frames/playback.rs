use super::*;
use crate::{
    frames::{FrameComposition, FrameCompositionOverride, FrameSequence, FramesAsset, FramesView},
    image::{ColorDescription, CoverageBudget, SampleLayout, SurfaceDescriptor, UnitGroupRecord},
    media::{CodingRecord, UnitSelectionEncoding},
};

#[repr(align(64))]
struct Aligned<const N: usize>([u8; N]);

#[test]
fn independent_then_previous_frame_reuses_aligned_canvas_and_unit_workspace() {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let codings = [CodingRecord::RAW];
    let groups = [
        UnitGroupRecord::new(0, 0..2).unwrap(),
        UnitGroupRecord::new(0, 2..3)
            .unwrap()
            .with_tiles(1, 1)
            .with_selection(crate::image::GroupSelection::List(1))
            .with_reference(ReferenceMode::Previous),
    ];
    let mut index = [0; 4];
    UnitSelectionEncoding::List
        .encode_into(2, &[1], &mut index)
        .unwrap();
    let bytes = FramesAsset::from_records(
        sequence,
        surface,
        &codings,
        &groups,
        &[1, 1],
        &index,
        &[1, 2, 9],
    )
    .unwrap()
    .encode()
    .unwrap();
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let requirements = SurfaceRequirements::new()
        .with_base_alignment(crate::ByteAlignment::new(64).unwrap())
        .with_stride_multiple(64);
    let mut canvas = Aligned([0xad; 64]);
    let mut workspace = [0; 2];

    let mut slots = [None];
    let first = frames
        .groups_into(0, &mut slots, &mut CoverageBudget::new(100))
        .unwrap()
        .decode_plan(requirements, &PayloadLimits::HOST)
        .unwrap();
    assert!(first.initializes_canvas());
    assert_eq!(first.memory_plan().byte_len(), 64);
    assert_eq!(first.workspace_requirements().byte_len(), 2);
    {
        let decoded = first
            .decode_into(&mut canvas.0, &mut workspace, &mut [])
            .unwrap();
        assert_eq!(decoded.plane(0).unwrap().row(0).unwrap(), Some(&[1, 2][..]));
    }
    assert!(canvas.0[2..].iter().all(|&byte| byte == 0));

    let second = frames
        .groups_into(1, &mut slots, &mut CoverageBudget::new(100))
        .unwrap()
        .decode_plan(requirements, &PayloadLimits::HOST)
        .unwrap();
    assert!(!second.initializes_canvas());
    assert_eq!(second.workspace_requirements().byte_len(), 1);
    {
        let decoded = second
            .decode_into(&mut canvas.0, &mut workspace, &mut [])
            .unwrap();
        assert_eq!(decoded.plane(0).unwrap().row(0).unwrap(), Some(&[1, 9][..]));
    }
    assert!(canvas.0[2..].iter().all(|&byte| byte == 0));
}

fn composed_payload(disposal: DisposalMode) -> alloc::vec::Vec<u8> {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let surface =
        SurfaceDescriptor::new(1, 1, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let codings = [CodingRecord::RAW];
    let groups = [
        UnitGroupRecord::new(0, 0..4).unwrap(),
        UnitGroupRecord::new(0, 4..8)
            .unwrap()
            .with_reference(ReferenceMode::Previous),
    ];
    let composition = [FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::SourceOver, disposal),
    )];
    FramesAsset::from_records(
        sequence,
        surface,
        &codings,
        &groups,
        &[1, 1],
        &[],
        &[10, 20, 30, 255, 200, 0, 0, 128],
    )
    .unwrap()
    .with_composition(&composition)
    .unwrap()
    .encode()
    .unwrap()
}

#[test]
fn source_over_restore_and_clear_have_explicit_retained_lifetimes() {
    for disposal in [DisposalMode::RestorePrevious, DisposalMode::Clear] {
        let bytes = composed_payload(disposal);
        let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
        let mut slots = [None];
        let mut canvas = [0xad; 4];
        let mut workspace = [0; 4];
        frames
            .groups_into(0, &mut slots, &mut CoverageBudget::new(100))
            .unwrap()
            .decode_plan(SurfaceRequirements::new(), &PayloadLimits::HOST)
            .unwrap()
            .decode_into(&mut canvas, &mut workspace, &mut [])
            .unwrap();
        assert_eq!(canvas, [10, 20, 30, 255]);

        let plan = frames
            .groups_into(1, &mut slots, &mut CoverageBudget::new(100))
            .unwrap()
            .decode_plan(SurfaceRequirements::new(), &PayloadLimits::HOST)
            .unwrap();
        let expected_backup = if disposal == DisposalMode::RestorePrevious {
            4
        } else {
            0
        };
        assert_eq!(plan.backup_requirements().byte_len(), expected_backup);
        let mut backup = [0; 4];
        if disposal == DisposalMode::RestorePrevious {
            let before = canvas;
            assert!(matches!(
                plan.decode_into(&mut canvas, &mut workspace, &mut backup[..3]),
                Err(FrameDecodeError::Backup(BufferRequirementError::TooSmall {
                    needed: 4,
                    available: 3,
                }))
            ));
            assert_eq!(canvas, before);
        }
        plan.decode_into(&mut canvas, &mut workspace, &mut backup)
            .unwrap();
        assert_eq!(canvas, [105, 10, 15, 255]);
        plan.dispose_into(&mut canvas, &backup).unwrap();
        assert_eq!(
            canvas,
            if disposal == DisposalMode::RestorePrevious {
                [10, 20, 30, 255]
            } else {
                [0; 4]
            }
        );
    }
}

fn session_payload(index_keyframes: bool) -> alloc::vec::Vec<u8> {
    let sequence = FrameSequence::new(4, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(2)
        .unwrap();
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let codings = [CodingRecord::RAW];
    let groups = [
        UnitGroupRecord::new(0, 0..2).unwrap(),
        UnitGroupRecord::new(0, 2..3)
            .unwrap()
            .with_tiles(1, 1)
            .with_selection(crate::image::GroupSelection::List(1))
            .with_reference(ReferenceMode::Previous),
        UnitGroupRecord::new(0, 3..5).unwrap(),
    ];
    let mut index = [0; 4];
    UnitSelectionEncoding::List
        .encode_into(2, &[1], &mut index)
        .unwrap();
    let compositions = [FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::Replace, DisposalMode::Clear),
    )];
    let asset = FramesAsset::from_records(
        sequence,
        surface,
        &codings,
        &groups,
        &[1, 1, 0, 1],
        &index,
        &[1, 2, 9, 3, 4],
    )
    .unwrap()
    .with_composition(&compositions)
    .unwrap();
    if index_keyframes {
        asset.with_keyframes(&[0, 3]).unwrap().encode().unwrap()
    } else {
        asset.encode().unwrap()
    }
}

#[test]
fn session_sequences_disposal_and_bounded_random_access() {
    for index_keyframes in [false, true] {
        let bytes = session_payload(index_keyframes);
        let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
        assert_eq!(frames.recovery_frame(2), Some(0));
        assert_eq!(frames.recovery_frame(3), Some(3));
        assert_eq!(frames.recovery_frame(4), None);

        let mut slots = [None];
        let mut canvas = [0xad; 2];
        let mut workspace = [0; 2];
        let mut session = frames
            .test_session(
                SurfaceRequirements::new(),
                &PayloadLimits::HOST,
                &mut slots,
                &mut canvas,
                &mut workspace,
                &mut [],
            )
            .unwrap();

        assert_eq!(session.current_frame(), None);
        assert_eq!(session.group_workspace_len(), 1);
        assert_eq!(session.backup_requirements().byte_len(), 0);
        assert_eq!(
            session.present(0).unwrap().plane(0).unwrap().bytes(),
            &[1, 2]
        );
        assert_eq!(session.current_frame(), Some(0));
        assert_eq!(
            session.present(1).unwrap().plane(0).unwrap().bytes(),
            &[1, 9]
        );
        assert_eq!(
            session.present(2).unwrap().plane(0).unwrap().bytes(),
            &[1, 0]
        );
        assert_eq!(
            session.present(3).unwrap().plane(0).unwrap().bytes(),
            &[3, 4]
        );

        assert_eq!(
            session.present(1).unwrap().plane(0).unwrap().bytes(),
            &[1, 9]
        );
        assert_eq!(
            session.present(1).unwrap().plane(0).unwrap().bytes(),
            &[1, 9]
        );
        session.reset();
        assert_eq!(session.current_frame(), None);
        assert_eq!(
            session.present(2).unwrap().plane(0).unwrap().bytes(),
            &[1, 0]
        );
    }
}

#[test]
fn playback_plan_reports_exact_reusable_storage_and_binds_it() {
    let bytes = session_payload(false);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    assert_eq!(frames.group_workspace_len(), 1);
    let mut planning_slots = [None];
    let plan = frames
        .playback_plan(
            SurfaceRequirements::new().with_base_alignment(crate::ByteAlignment::new(2).unwrap()),
            &PayloadLimits::HOST,
            &mut planning_slots,
        )
        .unwrap();

    assert_eq!(plan.group_workspace_len(), 1);
    assert_eq!(plan.canvas_requirements().byte_len(), 2);
    assert_eq!(plan.canvas_requirements().base_alignment(), 2);
    assert_eq!(plan.workspace_requirements().byte_len(), 2);
    assert_eq!(plan.backup_requirements().byte_len(), 0);

    let mut slots = [None];
    let mut canvas = [0xad; 2];
    let mut workspace = [0; 2];
    let mut session = plan
        .bind(PlaybackStorage {
            groups: &mut slots,
            canvas: &mut canvas,
            workspace: &mut workspace,
            backup: &mut [],
        })
        .unwrap();
    assert_eq!(
        session.present(1).unwrap().plane(0).unwrap().bytes(),
        &[1, 9]
    );
}

#[test]
fn retained_playback_rejects_another_copy_and_keeps_the_original_owner_alive() {
    let bytes = alloc::rc::Rc::new(session_payload(false));
    let weak = alloc::rc::Rc::downgrade(&bytes);
    struct Owner(alloc::rc::Rc<alloc::vec::Vec<u8>>);
    impl AsRef<[u8]> for Owner {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let plan = frames
        .playback_plan(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut [None],
        )
        .unwrap();
    assert!(matches!(
        plan.retain(bytes.as_ref().clone()),
        Err(FrameDecodeError::PayloadChanged)
    ));
    let kept = plan.retain(Owner(bytes.clone())).unwrap();
    assert_eq!(kept.frame_count(), 4);
    assert_eq!(kept.group_workspace_len(), 1);
    assert_eq!(kept.canvas_requirements().byte_len(), 2);
    drop(bytes);
    assert_eq!(weak.strong_count(), 1);
    let mut slots = [FrameGroupSlot::default()];
    let mut canvas = [0; 2];
    let mut workspace = [0; 2];
    let mut session = kept
        .bind(
            OwnedPlaybackStorage {
                groups: &mut slots,
                canvas: &mut canvas,
                workspace: &mut workspace,
                backup: &mut [],
            },
            &FrameCursor::default(),
        )
        .unwrap();
    assert_eq!(
        session.present(1).unwrap().plane(0).unwrap().bytes(),
        &[1, 9]
    );
    drop(kept);
    assert_eq!(weak.strong_count(), 0);
}

#[test]
fn playback_plan_includes_restore_previous_backup() {
    let bytes = composed_payload(DisposalMode::RestorePrevious);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let mut planning_slots = [None];
    let plan = frames
        .playback_plan(
            SurfaceRequirements::new().with_base_alignment(crate::ByteAlignment::new(4).unwrap()),
            &PayloadLimits::HOST,
            &mut planning_slots,
        )
        .unwrap();

    assert_eq!(plan.canvas_requirements().byte_len(), 4);
    assert_eq!(plan.backup_requirements(), plan.canvas_requirements());
    let mut slots = [None];
    let mut canvas = [0xad; 4];
    let mut workspace = [0; 4];
    let mut short_backup = [0; 3];
    assert!(matches!(
        plan.bind(PlaybackStorage {
            groups: &mut slots,
            canvas: &mut canvas,
            workspace: &mut workspace,
            backup: &mut short_backup,
        }),
        Err(FrameDecodeError::Backup(BufferRequirementError::TooSmall {
            needed: 4,
            available: 3,
        }))
    ));
    assert_eq!(canvas, [0xad; 4]);
}

#[test]
fn playback_contract_covers_canvas_workspace_backup_and_encoded_input() {
    let bytes = composed_payload(DisposalMode::RestorePrevious);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let request = DecodeRequest::new(
        SurfaceRequirements::new()
            .with_base_alignment(crate::ByteAlignment::new(64).unwrap())
            .with_stride_multiple(64),
    )
    .with_input(crate::image::MemoryPlacement::Flash)
    .with_output(crate::image::MemoryPlacement::SharedNoncoherent)
    .with_workspace(crate::image::MemoryPlacement::SharedCoherent)
    .with_workspace_alignment(crate::ByteAlignment::new(64).unwrap());
    let mut planning_slots = [None];
    let plan = frames
        .playback_plan_for(request, &PayloadLimits::HOST, &mut planning_slots)
        .unwrap();

    assert_eq!(plan.request(), request);
    assert_eq!(plan.input_sync(), CacheSync::None);
    assert_eq!(plan.output_sync(), CacheSync::CleanAfterWrite);
    assert_eq!(plan.canvas_requirements().base_alignment(), 64);
    assert_eq!(plan.workspace_requirements().base_alignment(), 64);
    assert_eq!(plan.backup_requirements().base_alignment(), 64);
    assert_eq!(plan.input_alignment(), 1);
    assert!(plan.input_addresses_are_aligned());

    let mut slots = [None];
    let mut canvas = Aligned([0xad; 64]);
    let mut workspace = Aligned([0; 64]);
    let mut backup = Aligned([0; 64]);
    let mut session = plan
        .bind(PlaybackStorage {
            groups: &mut slots,
            canvas: &mut canvas.0,
            workspace: &mut workspace.0,
            backup: &mut backup.0,
        })
        .unwrap();
    assert_eq!(session.request(), request);
    assert_eq!(session.output_sync(), CacheSync::CleanAfterWrite);
    assert_eq!(
        session.present(1).unwrap().plane(0).unwrap().row(0),
        Ok(Some(&[105, 10, 15, 255][..]))
    );

    assert_eq!(
        frames
            .playback_plan_for(
                DecodeRequest::default()
                    .with_execution(crate::image::DecodeExecution::DirectUpload),
                &PayloadLimits::HOST,
                &mut [],
            )
            .unwrap_err(),
        FrameDecodeError::Request(DecodeRequestError::UnsupportedExecution(
            crate::image::DecodeExecution::DirectUpload
        ))
    );
}

#[test]
fn planning_and_binding_reject_every_failure_before_mutating_canvas() {
    let bytes = session_payload(false);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let mut no_slots = [];
    let mut canvas = [0xad; 2];
    let mut workspace = [0; 2];
    assert!(matches!(
        frames.test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut no_slots,
            &mut canvas,
            &mut workspace,
            &mut [],
        ),
        Err(FrameDecodeError::GroupWorkspaceTooSmall {
            needed: 1,
            available: 0,
        })
    ));
    assert_eq!(canvas, [0xad; 2]);

    let mut slots = [None];
    let mut canvas = [0xad; 2];
    let mut short_workspace = [0; 1];
    assert!(matches!(
        frames.test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut slots,
            &mut canvas,
            &mut short_workspace,
            &mut [],
        ),
        Err(FrameDecodeError::Workspace(
            BufferRequirementError::TooSmall {
                needed: 2,
                available: 1,
            }
        ))
    ));
    assert_eq!(canvas, [0xad; 2]);

    let mut slots = [None];
    let mut canvas = [0xad; 2];
    let mut workspace = [0; 2];
    assert!(
        frames
            .test_session(
                SurfaceRequirements::new(),
                &PayloadLimits::HOST.with_max_raster_work(0),
                &mut slots,
                &mut canvas,
                &mut workspace,
                &mut [],
            )
            .is_err()
    );
    assert_eq!(canvas, [0xad; 2]);

    let bytes = composed_payload(DisposalMode::RestorePrevious);
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let mut slots = [None];
    let mut canvas = [0xad; 4];
    let mut workspace = [0; 4];
    let mut short_backup = [0; 3];
    assert!(matches!(
        frames.test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut slots,
            &mut canvas,
            &mut workspace,
            &mut short_backup,
        ),
        Err(FrameDecodeError::Backup(BufferRequirementError::TooSmall {
            needed: 4,
            available: 3,
        }))
    ));
    assert_eq!(canvas, [0xad; 4]);
}

#[test]
fn session_reconstructs_chained_frame_delta_units() {
    let codec = crate::coding::FrameDelta::new();
    let root = [250, 2];
    let next = [5, 2];
    let last = [5, 9];
    let mut first_delta = [0; 4];
    let first_len = codec.encode_into(&root, &next, &mut first_delta).unwrap();
    let mut second_delta = [0; 4];
    let second_len = codec.encode_into(&next, &last, &mut second_delta).unwrap();
    let mut data = alloc::vec::Vec::from(root);
    data.extend_from_slice(&first_delta[..first_len]);
    data.extend_from_slice(&second_delta[..second_len]);
    let first_end = root.len() as u32 + first_len as u32;
    let groups = [
        UnitGroupRecord::new(0, 0..root.len() as u32).unwrap(),
        UnitGroupRecord::new(1, root.len() as u32..first_end)
            .unwrap()
            .with_reference(ReferenceMode::Previous),
        UnitGroupRecord::new(1, first_end..data.len() as u32)
            .unwrap()
            .with_reference(ReferenceMode::Previous),
    ];
    let sequence = FrameSequence::new(3, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(2)
        .unwrap();
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let codings = [CodingRecord::RAW, codec.record()];
    let bytes =
        FramesAsset::from_records(sequence, surface, &codings, &groups, &[1, 1, 1], &[], &data)
            .unwrap()
            .encode()
            .unwrap();
    let frames = FramesView::open(&bytes, &PayloadLimits::HOST).unwrap();
    let data_offset = frames
        .media()
        .section(crate::media::MediaSectionKind::DATA)
        .unwrap()
        .descriptor()
        .offset() as usize;
    let mut slots = [None];
    let mut canvas = [0xad; 2];
    let mut workspace = [0; 2];
    {
        let mut session = frames
            .test_session(
                SurfaceRequirements::new(),
                &PayloadLimits::HOST,
                &mut slots,
                &mut canvas,
                &mut workspace,
                &mut [],
            )
            .unwrap();
        assert_eq!(session.present(0).unwrap().plane(0).unwrap().bytes(), &root);
        assert_eq!(session.present(1).unwrap().plane(0).unwrap().bytes(), &next);
        assert_eq!(session.present(2).unwrap().plane(0).unwrap().bytes(), &last);
        session.reset();
        assert_eq!(session.present(2).unwrap().plane(0).unwrap().bytes(), &last);
    }

    let mut corrupted = bytes.clone();
    corrupted[data_offset + data.len() - 1] ^= 1;
    let frames = FramesView::open(&corrupted, &PayloadLimits::HOST).unwrap();
    canvas = [0xad; 2];
    assert!(matches!(
        frames.test_session(
            SurfaceRequirements::new(),
            &PayloadLimits::HOST,
            &mut slots,
            &mut canvas,
            &mut workspace,
            &mut [],
        ),
        Err(FrameDecodeError::Frames(FramesError::Media(
            crate::media::MediaPayloadError::DataCrcMismatch { .. }
        )))
    ));
    assert_eq!(canvas, [0xad; 2]);
}
