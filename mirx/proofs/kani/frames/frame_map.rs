use super::FrameMap;

#[kani::proof]
#[kani::unwind(4)]
fn proof_frame_map_open_and_double_ended_iter_untrusted() {
    let raw: [u8; 4] = kani::any();
    let frame_count: u32 = 2;

    let Ok(map) = FrameMap::open(&raw, frame_count) else {
        return;
    };
    // Frame 0 must ALWAYS be non-empty.
    let first = map.get(0).unwrap();
    assert_eq!(first.start, 0);
    assert!(first.end >= 1);

    // Mixed front/back iteration must never cross, duplicate, or panic.
    let mut iter = map.iter();
    if kani::any() {
        let back = iter.next_back().unwrap();
        let front = iter.next().unwrap();
        assert_eq!(front.start, 0);
        assert_eq!(front.end, back.start);
        assert_eq!(back.end, map.group_count());
    } else {
        let front = iter.next().unwrap();
        let back = iter.next_back().unwrap();
        assert_eq!(front.start, 0);
        assert_eq!(front.end, back.start);
        assert_eq!(back.end, map.group_count());
    }
    assert_eq!(iter.len(), 0);
    assert_eq!(iter.next(), None);
    assert_eq!(iter.next_back(), None);

    // Oversized nth / nth_back must exhaust and remain fused.
    let mut skip_iter = map.iter();
    let huge: usize = kani::any();
    kani::assume(huge >= 2);
    assert_eq!(skip_iter.nth(huge), None);
    assert_eq!(skip_iter.len(), 0);
    assert_eq!(skip_iter.next_back(), None);
}
