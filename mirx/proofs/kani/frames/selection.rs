use super::{FrameCandidate, FramePolicy, FrameSelector};
use crate::coding::CodingId;

fn any_candidate() -> FrameCandidate {
    let kind: u8 = kani::any();
    kani::assume(kind < 4);
    let coding = CodingId::new(kani::any());
    let stored: u64 = kani::any();
    let mut c = match kind {
        0 => FrameCandidate::omitted(),
        1 => FrameCandidate::keyframe(coding, stored),
        2 => FrameCandidate::sparse(coding, stored),
        _ => FrameCandidate::delta(stored),
    };
    c = c.with_decode_cost(kani::any(), kani::any());
    if kani::any() {
        c = c.lossy();
    }
    c
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_frame_selector_permutation_invariant_and_bounded() {
    let mut policy = FramePolicy::new(kani::any())
        .with_max_stored_bytes(kani::any())
        .with_max_decode_work(kani::any())
        .with_max_workspace_bytes(kani::any());
    if kani::any() {
        policy = policy.allow_lossy();
    }

    let frame: u32 = kani::any();
    let delta_frames: u16 = kani::any();
    kani::assume(delta_frames <= policy.max_delta_frames());
    let mut s1 = FrameSelector {
        policy,
        frame,
        delta_frames,
    };
    let mut s2 = s1;

    let a = any_candidate();
    let b = any_candidate();
    let r1 = s1.select(&[a, b]);
    let r2 = s2.select(&[b, a]);

    assert_eq!(r1, r2);
    assert_eq!(s1, s2);
    assert!(s1.delta_frames() <= policy.max_delta_frames());
    if let Ok(choice) = r1 {
        assert!(choice.delta_frames() <= policy.max_delta_frames());
        if frame == 0 {
            assert!(choice.candidate().storage().is_independent());
        }
    }
}
