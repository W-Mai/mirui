use vstd::prelude::*;
use vstd::std_specs::bits::{axiom_u32_trailing_zeros, u32_trailing_zeros};

use super::ByteAlignment;

verus! {

pub open(super) spec fn spec_bytes(a: ByteAlignment) -> u32 {
    a.0
}

pub open spec fn is_pow2_u32(v: u32) -> bool {
    v > 0 && (v & sub(v, 1)) == 0
}

pub assume_specification[ u32::is_power_of_two ](v: u32) -> (ret: bool)
    ensures
        ret == is_pow2_u32(v),
;

pub proof fn lemma_pow2_trailing_zeros(v: u32)
    requires
        is_pow2_u32(v),
    ensures
        u32_trailing_zeros(v) < 32,
        (1u32 << u32_trailing_zeros(v)) == v,
    decreases v,
{
    axiom_u32_trailing_zeros(v);
    let tz = u32_trailing_zeros(v);
    assert(tz < 32 && (1u32 << tz) == v) by (bit_vector)
        requires
            v > 0u32,
            (v & sub(v, 1u32)) == 0u32,
            tz < 32u32,
            (v >> tz) & 1u32 == 1u32,
    ;
}

pub proof fn lemma_max_preserves_pow2(a: ByteAlignment, b: ByteAlignment)
    requires
        is_pow2_u32(spec_bytes(a)),
        is_pow2_u32(spec_bytes(b)),
    ensures
        is_pow2_u32(if spec_bytes(a) >= spec_bytes(b) { spec_bytes(a) } else { spec_bytes(b) }),
        (if spec_bytes(a) >= spec_bytes(b) { spec_bytes(a) } else { spec_bytes(b) })
            == (if spec_bytes(b) >= spec_bytes(a) { spec_bytes(b) } else { spec_bytes(a) }),
{
}

} // verus!
