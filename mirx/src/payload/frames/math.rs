#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(is_sparse) => {
                    (override_count as int) <= u64::MAX as int
                        && (override_count as int) * 8 <= u64::MAX as int
                        && (is_sparse <==> (override_count as int) * 8 < (frame_count as int) * 4)
                },
                None => (override_count as int) * 8 > u64::MAX as int,
            },
))]
#[inline(always)]
pub(crate) const fn preferred_timing_is_sparse(
    frame_count: u32,
    override_count: usize,
) -> Option<bool> {
    let dense = (frame_count as u64) * 4;
    if override_count as u128 > u64::MAX as u128 {
        return None;
    }
    let Some(sparse) = (override_count as u64).checked_mul(8) else {
        return None;
    };
    Some(sparse < dense)
}

#[cfg(verus_keep_ghost)]
#[path = "../../../proofs/verus/frames/math.rs"]
mod verus_proofs;
