use vstd::prelude::*;

use super::{Rle, RleDecodePlan};

verus! {

pub open(super) spec fn spec_element(codec: Rle) -> u8 {
    codec.element
}

pub open(super) spec fn spec_plan_decoded_len<'a>(plan: RleDecodePlan<'a>) -> usize {
    plan.decoded_len
}

pub open(super) spec fn spec_plan_codec<'a>(plan: RleDecodePlan<'a>) -> Rle {
    plan.codec
}

pub open(super) spec fn spec_plan_input<'a>(plan: RleDecodePlan<'a>) -> &'a [u8] {
    plan.input
}

pub proof fn lemma_rle_op_low7_bound(op: u8)
    ensures
        (op & 127u8) <= 127u8,
{
    assert((op & 127u8) <= 127u8) by (bit_vector);
}

pub proof fn lemma_product_in_bounds(
    index: usize,
    len: usize,
    count: usize,
    size: usize,
    input_len: usize,
)
    requires
        1 <= size && size <= 4,
        input_len % size == 0,
        count == input_len / size,
        index < count,
        1 <= len && len < count - index,
    ensures
        (index + len) * size <= input_len,
        (index + len + 1) * size <= input_len,
        (index + len) * size < (index + len + 1) * size,
{
    assert(count * size == input_len) by (nonlinear_arith)
        requires
            1 <= size && size <= 4,
            input_len % size == 0,
            count == input_len / size,
    ;
    assert(
        (index + len) * size < (index + len + 1) * size
            && (index + len + 1) * size <= count * size
    ) by (nonlinear_arith)
        requires
            1 <= size && size <= 4,
            index + len + 1 <= count,
    ;
}

} // verus!
