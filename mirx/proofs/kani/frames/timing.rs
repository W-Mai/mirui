use super::{FrameTiming, FrameTimingEncoding};

#[kani::proof]
#[kani::unwind(4)]
fn proof_frame_timing_untrusted_small() {
    let raw: [u8; 12] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());
    let frame_count: u32 = kani::any();
    kani::assume(frame_count <= 2);
    let default_duration: u32 = 8;

    let Ok(timing) = FrameTiming::open(&raw[..len], frame_count, default_duration) else {
        return;
    };
    let frame: u32 = kani::any();
    kani::assume(frame < frame_count);
    let d = timing.duration(frame).unwrap();
    assert!(d > 0);

    let cycle = timing.cycle_duration_ticks();
    assert!(cycle > 0);
    let tick: u64 = kani::any();
    kani::assume(tick <= cycle);
    match timing.locate(tick) {
        Some((f, offset)) => {
            assert!(tick < cycle);
            assert!(f < frame_count);
            assert!(offset < timing.duration(f).unwrap());
        }
        None => assert_eq!(tick, cycle),
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_frame_timing_sparse_u32_max() {
    let mut raw: [u8; 12] = kani::any();
    raw[0] = 1; // Sparse encoding
    raw[1] = 0;
    raw[2] = 0;
    raw[3] = 0;
    let default_duration: u32 = kani::any();
    kani::assume(default_duration >= 1);

    let Ok(timing) = FrameTiming::open(&raw, u32::MAX, default_duration) else {
        return;
    };
    assert_eq!(timing.encoding(), FrameTimingEncoding::Sparse);
    let frame: u32 = kani::any();
    kani::assume(frame < u32::MAX);
    assert!(timing.duration(frame).unwrap() > 0);
}
