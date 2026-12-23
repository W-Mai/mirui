#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            alignment != 0 && verus_proofs::is_pow2_u32(alignment),
        ensures
            match ret {
                Some(aligned) => {
                    aligned >= offset
                        && (aligned as int) % (alignment as int) == 0
                        && (aligned as int) - (offset as int) < (alignment as int)
                        && ((offset as int) % (alignment as int) == 0 ==> aligned == offset)
                },
                None => {
                    let a = alignment as int;
                    let pad = (a - (offset as int) % a) % a;
                    (offset as int) + pad > u32::MAX as int
                },
            },
))]
#[inline(always)]
pub(crate) const fn align_up_u32(offset: u32, alignment: u32) -> Option<u32> {
    let neg = 0u32.wrapping_sub(offset);
    let pad = neg & (alignment - 1);
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_align_up_pad_exact(offset, alignment, neg, pad);
    }
    offset.checked_add(pad)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            alignment != 0 && verus_proofs::is_pow2_u32(alignment),
        ensures
            match ret {
                Some((step, byte_len)) => {
                    if count == 0 {
                        step == unit_bytes && byte_len == 0
                    } else if count == 1 {
                        step == unit_bytes && byte_len == unit_bytes
                    } else {
                        step >= unit_bytes
                            && (step as int) % (alignment as int) == 0
                            && (step as int) - (unit_bytes as int) < (alignment as int)
                            && ((count - 1) as int) * (step as int) + (unit_bytes as int)
                                == byte_len as int
                    }
                },
                None => true,
            },
))]
#[inline(always)]
pub(crate) const fn unit_index_fixed_layout(
    count: u32,
    unit_bytes: u32,
    alignment: u32,
) -> Option<(u32, u32)> {
    let step = if count > 1 {
        let Some(aligned) = align_up_u32(unit_bytes, alignment) else {
            return None;
        };
        aligned
    } else {
        unit_bytes
    };
    let byte_len = if count == 0 {
        0
    } else {
        let Some(prefix) = (count - 1).checked_mul(step) else {
            return None;
        };
        let Some(total) = prefix.checked_add(unit_bytes) else {
            return None;
        };
        total
    };
    Some((step, byte_len))
}

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/media/math.rs"]
mod verus_proofs;
