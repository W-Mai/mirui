use super::{FrameSequence, KeyframeIndex};

#[kani::proof]
#[kani::unwind(4)]
fn proof_keyframe_index_open_and_previous_bounded() {
    let frame_count: u32 = kani::any();
    kani::assume(frame_count >= 1 && frame_count <= 6);
    let max_delta: u16 = kani::any();
    kani::assume(u32::from(max_delta) < frame_count);
    let seq = FrameSequence::new(frame_count, 60, 1)
        .unwrap()
        .with_max_delta_frames(max_delta)
        .unwrap();

    let raw: [u8; 6] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());

    let Ok(index) = KeyframeIndex::open(&raw[..len], seq) else {
        return;
    };
    assert_eq!(index.get(0), Some(0));

    let frame: u32 = kani::any();
    kani::assume(frame < frame_count);
    let prev = index.previous(frame).unwrap();
    assert!(prev <= frame);
    assert!(frame - prev <= u32::from(max_delta));
    assert_eq!(index.previous(frame_count), None);
}
