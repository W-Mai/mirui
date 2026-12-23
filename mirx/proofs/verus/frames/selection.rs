use vstd::prelude::*;

use super::{FrameCandidate, FrameChoice, FramePolicy, FrameSelector, FrameStorage};

verus! {

pub open(super) spec fn spec_sel_policy(sel: FrameSelector) -> FramePolicy {
    sel.policy
}

pub open(super) spec fn spec_sel_frame(sel: FrameSelector) -> u32 {
    sel.frame
}

pub open(super) spec fn spec_sel_delta(sel: FrameSelector) -> u16 {
    sel.delta_frames
}

pub open(super) spec fn spec_policy_max_delta(policy: FramePolicy) -> u16 {
    policy.max_delta_frames
}

pub open(super) spec fn spec_choice_frame(choice: FrameChoice) -> u32 {
    choice.frame
}

pub open(super) spec fn spec_choice_delta(choice: FrameChoice) -> u16 {
    choice.delta_frames
}

pub open(super) spec fn spec_choice_candidate(choice: FrameChoice) -> FrameCandidate {
    choice.candidate
}

pub open(super) spec fn spec_cand_storage(c: FrameCandidate) -> FrameStorage {
    c.storage
}

pub open(super) spec fn spec_storage_preference(storage: FrameStorage) -> u8 {
    match storage {
        FrameStorage::Keyframe => 0u8,
        FrameStorage::Omitted => 1u8,
        FrameStorage::Sparse => 2u8,
        FrameStorage::Delta => 3u8,
    }
}

pub open(super) spec fn spec_selection_key(c: FrameCandidate) -> (u64, bool, bool, u64, u64, u8, u16) {
    let coding = match c.coding {
        Some(id) => id.0,
        None => u16::MAX,
    };
    (
        c.stored_bytes,
        !matches!(c.storage, FrameStorage::Keyframe),
        !c.lossless,
        c.decode_work,
        c.workspace_bytes,
        spec_storage_preference(c.storage),
        coding,
    )
}

pub open spec fn spec_key_lt(
    a: (u64, bool, bool, u64, u64, u8, u16),
    b: (u64, bool, bool, u64, u64, u8, u16),
) -> bool {
    if a.0 != b.0 {
        a.0 < b.0
    } else if a.1 != b.1 {
        !a.1 && b.1
    } else if a.2 != b.2 {
        !a.2 && b.2
    } else if a.3 != b.3 {
        a.3 < b.3
    } else if a.4 != b.4 {
        a.4 < b.4
    } else if a.5 != b.5 {
        a.5 < b.5
    } else {
        a.6 < b.6
    }
}

pub open(super) spec fn spec_admissible(sel: FrameSelector, c: FrameCandidate) -> bool {
    let independent = matches!(c.storage, FrameStorage::Keyframe);
    (sel.frame != 0 || independent)
        && (independent || sel.delta_frames < sel.policy.max_delta_frames)
        && (c.lossless || sel.policy.allow_lossy)
        && c.stored_bytes <= sel.policy.max_stored_bytes
        && c.decode_work <= sel.policy.max_decode_work
        && c.workspace_bytes <= sel.policy.max_workspace_bytes
}

/// Every constructed `FrameCandidate` has `coding.is_none()` iff `storage == Omitted`.
pub open(super) spec fn spec_candidate_well_formed(c: FrameCandidate) -> bool {
    matches!(c.storage, FrameStorage::Omitted) <==> c.coding.is_none()
}

pub open(super) spec fn spec_best_in_prefix(
    sel: FrameSelector,
    candidates: &[FrameCandidate],
    selected: Option<FrameCandidate>,
    limit: usize,
) -> bool {
    match selected {
        Some(cur) => {
            spec_admissible(sel, cur)
                && (forall|j: int|
                    0 <= j < limit as int && spec_admissible(sel, #[trigger] candidates[j])
                        ==> !spec_key_lt(
                            spec_selection_key(candidates[j]),
                            spec_selection_key(cur),
                        ))
        },
        None => forall|j: int| 0 <= j < limit as int ==> !spec_admissible(sel, #[trigger] candidates[j]),
    }
}

/// `spec_key_lt` is a strict total order (irreflexive, asymmetric, transitive, trichotomous).
pub proof fn lemma_key_lt_strict_order(
    a: (u64, bool, bool, u64, u64, u8, u16),
    b: (u64, bool, bool, u64, u64, u8, u16),
    c: (u64, bool, bool, u64, u64, u8, u16),
)
    ensures
        !spec_key_lt(a, a),
        spec_key_lt(a, b) ==> !spec_key_lt(b, a),
        (spec_key_lt(a, b) && spec_key_lt(b, c)) ==> spec_key_lt(a, c),
        a == b || spec_key_lt(a, b) || spec_key_lt(b, a),
{
}

pub proof fn lemma_key_lt_transitive_all()
    ensures
        forall|a: (u64, bool, bool, u64, u64, u8, u16),
            b: (u64, bool, bool, u64, u64, u8, u16),
            c: (u64, bool, bool, u64, u64, u8, u16)|
            (spec_key_lt(a, b) && !spec_key_lt(c, b)) ==> !spec_key_lt(c, a),
{
}

/// `selection_key` is strictly injective on all well-formed `FrameCandidate`s,
/// so `FrameSelector::select` is 100% deterministic and permutation-invariant.
pub proof fn lemma_selection_key_injective(a: FrameCandidate, b: FrameCandidate)
    requires
        spec_candidate_well_formed(a),
        spec_candidate_well_formed(b),
        spec_selection_key(a) == spec_selection_key(b),
    ensures
        a == b,
{
    assert(a.storage == b.storage);
    assert(a.stored_bytes == b.stored_bytes);
    assert(a.decode_work == b.decode_work);
    assert(a.workspace_bytes == b.workspace_bytes);
    assert(a.lossless == b.lossless);
    match (a.coding, b.coding) {
        (Some(ca), Some(cb)) => {
            assert(ca.0 == cb.0);
            assert(ca == cb);
        }
        (None, None) => {}
        _ => {}
    }
}

} // verus!
