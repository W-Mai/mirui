use super::*;

#[test]
fn first_frame_and_recovery_bound_force_keyframes() {
    let mut selector = FrameSelector::new(FramePolicy::new(2));
    let delta = FrameCandidate::delta(1);
    assert_eq!(
        selector.admission(delta),
        Err(CandidateRejection::FirstFrameNeedsKeyframe)
    );
    assert_eq!(
        selector.select(&[delta]),
        Err(FrameSelectionError::NoCandidate { frame: 0 })
    );
    assert_eq!((selector.frame(), selector.delta_frames()), (0, 0));

    let keyframe = FrameCandidate::keyframe(CodingId::LZ4, 20);
    assert_eq!(
        selector.select(&[delta, keyframe]).unwrap().candidate(),
        keyframe
    );
    assert_eq!(
        selector.select(&[delta, keyframe]).unwrap().candidate(),
        delta
    );
    assert_eq!(
        selector.select(&[delta, keyframe]).unwrap().candidate(),
        delta
    );
    assert_eq!(
        selector.admission(delta),
        Err(CandidateRejection::DeltaBound { limit: 2 })
    );
    assert_eq!(
        selector.select(&[delta, keyframe]).unwrap().candidate(),
        keyframe
    );
}

#[test]
fn complete_bytes_win_and_ties_improve_recovery_then_runtime_cost() {
    let mut selector = FrameSelector::new(FramePolicy::new(8));
    selector
        .select(&[FrameCandidate::keyframe(CodingId::RAW, 1)])
        .unwrap();
    let cheap_delta = FrameCandidate::delta(9).with_decode_cost(20, 5);
    let expensive_keyframe = FrameCandidate::keyframe(CodingId::RLE, 10).with_decode_cost(1, 1);
    assert_eq!(
        selector
            .select(&[expensive_keyframe, cheap_delta])
            .unwrap()
            .candidate(),
        cheap_delta
    );

    let delta = FrameCandidate::delta(10).with_decode_cost(1, 1);
    assert_eq!(
        selector
            .select(&[delta, expensive_keyframe])
            .unwrap()
            .candidate(),
        expensive_keyframe
    );

    let sparse_high_work = FrameCandidate::sparse(CodingId::PIXEL, 10).with_decode_cost(4, 1);
    let sparse_low_work = FrameCandidate::sparse(CodingId::LZ4, 10).with_decode_cost(3, 2);
    assert_eq!(
        selector
            .select(&[sparse_high_work, sparse_low_work])
            .unwrap()
            .candidate(),
        sparse_low_work
    );
}

#[test]
fn policy_rejections_are_independent_and_visible() {
    let policy = FramePolicy::new(1)
        .with_max_stored_bytes(10)
        .with_max_decode_work(20)
        .with_max_workspace_bytes(30);
    let selector = FrameSelector {
        policy,
        frame: 1,
        delta_frames: 0,
    };
    assert_eq!(
        selector.admission(FrameCandidate::keyframe(CodingId::RAW, 1).lossy()),
        Err(CandidateRejection::LossyNotAllowed)
    );
    assert_eq!(
        selector.admission(FrameCandidate::delta(11)),
        Err(CandidateRejection::StoredBytes {
            needed: 11,
            limit: 10
        })
    );
    assert_eq!(
        selector.admission(FrameCandidate::delta(1).with_decode_cost(21, 1)),
        Err(CandidateRejection::DecodeWork {
            needed: 21,
            limit: 20
        })
    );
    assert_eq!(
        selector.admission(FrameCandidate::delta(1).with_decode_cost(1, 31)),
        Err(CandidateRejection::Workspace {
            needed: 31,
            limit: 30
        })
    );
    assert!(
        FrameSelector::new(policy.allow_lossy())
            .admission(FrameCandidate::keyframe(CodingId::RAW, 1).lossy())
            .is_ok()
    );
}

#[test]
fn ties_prefer_lossless_over_lossy_independent_of_candidate_order() {
    let lossless =
        FrameCandidate::keyframe(CodingId::FREQUENCY_REVERSIBLE, 100).with_decode_cost(10, 64);
    let lossy = lossless.lossy();
    let policy = FramePolicy::new(4).allow_lossy();

    let first = FrameSelector::new(policy)
        .select(&[lossy, lossless])
        .unwrap()
        .candidate();
    let second = FrameSelector::new(policy)
        .select(&[lossless, lossy])
        .unwrap()
        .candidate();
    assert_eq!(first, lossless);
    assert_eq!(second, lossless);
}
