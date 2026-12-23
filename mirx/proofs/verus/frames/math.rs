use vstd::prelude::*;

verus! {

pub open spec fn spec_valid_keyframes(
    keys: Seq<u32>,
    frame_count: u32,
    max_delta: u16,
) -> bool {
    keys.len() >= 1
        && frame_count >= 1
        && keys[0] == 0u32
        && (forall|i: int| 0 <= i < keys.len() ==> #[trigger] keys[i] < frame_count)
        && (forall|i: int| 0 <= i < keys.len() - 1 ==> #[trigger] keys[i] < keys[i + 1])
        && (forall|i: int| 0 <= i < keys.len() - 1
            ==> (keys[i + 1] as int) - (#[trigger] keys[i] as int) - 1 <= max_delta as int)
        && (frame_count as int) - (keys[keys.len() - 1] as int) - 1 <= max_delta as int
}

/// Every frame in a validated `KeyframeIndex` lies within `max_delta` frames
/// after its nearest preceding keyframe (bounded random-access seek guarantee).
pub proof fn lemma_keyframe_seek_bounded(
    keys: Seq<u32>,
    frame_count: u32,
    max_delta: u16,
    frame: u32,
)
    requires
        spec_valid_keyframes(keys, frame_count, max_delta),
        frame < frame_count,
    ensures
        exists|idx: int|
            0 <= idx < keys.len()
                && #[trigger] keys[idx] <= frame
                && (idx + 1 == keys.len() || frame < keys[idx + 1])
                && (frame as int) - (keys[idx] as int) <= max_delta as int,
{
    lemma_find_keyframe_prefix(keys, frame_count, max_delta, frame, keys.len() - 1);
}

proof fn lemma_find_keyframe_prefix(
    keys: Seq<u32>,
    frame_count: u32,
    max_delta: u16,
    frame: u32,
    hi: int,
)
    requires
        spec_valid_keyframes(keys, frame_count, max_delta),
        frame < frame_count,
        0 <= hi < keys.len(),
        hi + 1 == keys.len() || frame < keys[hi + 1],
    ensures
        exists|idx: int|
            0 <= idx <= hi
                && #[trigger] keys[idx] <= frame
                && (idx + 1 == keys.len() || frame < keys[idx + 1])
                && (frame as int) - (keys[idx] as int) <= max_delta as int,
    decreases hi,
{
    if keys[hi] <= frame {
        if hi + 1 == keys.len() {
            assert((frame as int) - (keys[hi] as int) <= max_delta as int);
        } else {
            assert(frame < keys[hi + 1]);
            assert((keys[hi + 1] as int) - (keys[hi] as int) - 1 <= max_delta as int);
            assert((frame as int) - (keys[hi] as int) <= max_delta as int);
        }
    } else {
        assert(hi > 0);
        lemma_find_keyframe_prefix(keys, frame_count, max_delta, frame, hi - 1);
    }
}

} // verus!
