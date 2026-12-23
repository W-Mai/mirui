use vstd::arithmetic::div_mod::{
    lemma_fundamental_div_mod, lemma_fundamental_div_mod_converse_mod, lemma_mod_multiples_basic,
    lemma_small_mod,
};
use vstd::prelude::*;
use vstd::std_specs::bits::{axiom_u32_trailing_zeros, u32_trailing_zeros};

verus! {

pub open spec fn is_pow2_u32(n: u32) -> bool {
    n != 0 && (n & sub(n, 1)) == 0
}

proof fn lemma_pow2_exists_shift(a: u32)
    requires
        is_pow2_u32(a),
    ensures
        u32_trailing_zeros(a) < 32u32,
        a == (1u32 << u32_trailing_zeros(a)),
{
    axiom_u32_trailing_zeros(a);
    let tz = u32_trailing_zeros(a);
    assert(tz < 32u32 && (1u32 << tz) == a) by (bit_vector)
        requires
            a > 0u32,
            (a & sub(a, 1u32)) == 0u32,
            tz < 32u32,
            (a >> tz) & 1u32 == 1u32,
    ;
}

proof fn lemma_pow2_bitmask_eq_mod(x: u32, k: u32)
    requires
        k < 32u32,
    ensures
        ((x & sub(1u32 << k, 1u32)) as int) == (x as int) % ((1u32 << k) as int),
    decreases k,
{
    if k == 0 {
        assert((x & sub(1u32 << 0u32, 1u32)) == 0u32) by (bit_vector);
        assert((1u32 << 0u32) == 1u32) by (bit_vector);
    } else {
        let kp: u32 = sub(k, 1u32);
        let half_x: u32 = x >> 1u32;
        let low_bit: u32 = x & 1u32;
        lemma_pow2_bitmask_eq_mod(half_x, kp);
        let p: u32 = 1u32 << kp;
        let p2: u32 = 1u32 << k;
        assert(
            (k > 0u32 && k < 32u32 && kp == sub(k, 1u32)
                && p == (1u32 << kp) && p2 == (1u32 << k)
                && half_x == (x >> 1u32) && low_bit == (x & 1u32))
                ==> (
                    p > 0u32
                        && (p2 as u64) == add(p as u64, p as u64)
                        && (x as u64) == add(add(half_x as u64, half_x as u64), low_bit as u64)
                        && low_bit <= 1u32
                        && ((x & sub(p2, 1u32)) as u64)
                            == add(
                                add((half_x & sub(p, 1u32)) as u64, (half_x & sub(p, 1u32)) as u64),
                                low_bit as u64,
                            )
                )
        ) by (bit_vector);
        let r_half = (half_x & sub(p, 1u32)) as int;
        let q_half = (half_x as int) / (p as int);
        lemma_fundamental_div_mod(half_x as int, p as int);
        let r_full = r_half * 2 + (low_bit as int);
        assert(x as int == q_half * (p2 as int) + r_full && 0 <= r_full < (p2 as int))
            by (nonlinear_arith)
            requires
                p2 as int == 2 * (p as int),
                x as int == 2 * (half_x as int) + (low_bit as int),
                half_x as int == q_half * (p as int) + r_half,
                0 <= r_half < (p as int),
                0 <= low_bit <= 1,
                r_full == r_half * 2 + (low_bit as int),
        ;
        lemma_fundamental_div_mod_converse_mod(x as int, p2 as int, q_half, r_full);
    }
}

pub proof fn lemma_align_up_pad_exact(offset: u32, a: u32, neg: u32, pad: u32)
    requires
        is_pow2_u32(a),
        neg as int == (if offset == 0u32 { 0int } else { 0x1_0000_0000int - (offset as int) }),
        pad == (neg & sub(a, 1u32)),
    ensures
        pad < a,
        pad as int == ((a as int) - (offset as int) % (a as int)) % (a as int),
        ((offset as int) + (pad as int)) % (a as int) == 0,
        ((offset as int) % (a as int) == 0 ==> pad == 0u32),
{
    lemma_pow2_exists_shift(a);
    let k: u32 = u32_trailing_zeros(a);
    let rem: u32 = offset & sub(a, 1u32);
    lemma_pow2_bitmask_eq_mod(offset, k);
    assert(neg == sub(0u32, offset)) by (bit_vector)
        requires
            (offset == 0u32 ==> neg == 0u32),
            (offset != 0u32 ==> add(neg as u64, offset as u64) == 0x1_0000_0000u64),
    ;
    assert(
        (a != 0u32 && (a & sub(a, 1u32)) == 0u32
            && rem == (offset & sub(a, 1u32))
            && pad == (sub(0u32, offset) & sub(a, 1u32)))
            ==> (
                rem < a && pad < a
                    && (rem == 0u32 ==> pad == 0u32)
                    && (rem != 0u32 ==> add(pad as u64, rem as u64) == (a as u64))
            )
    ) by (bit_vector);
    assert(rem as int == (offset as int) % (a as int));
    if rem == 0 {
        assert(pad == 0u32);
        lemma_mod_multiples_basic(1int, a as int);
    } else {
        assert(pad as int == (a as int) - (rem as int));
        lemma_small_mod(pad as nat, a as nat);
        let q = (offset as int) / (a as int);
        lemma_fundamental_div_mod(offset as int, a as int);
        assert(((offset as int) + (pad as int)) == (q + 1) * (a as int)) by (nonlinear_arith)
            requires
                (offset as int) == (a as int) * q + (rem as int),
                (pad as int) == (a as int) - (rem as int),
        ;
        lemma_mod_multiples_basic(q + 1, a as int);
    }
}

/// Every unit in a validated fixed-stride `UnitIndex` stays within `byte_len`,
/// starts on an `alignment` boundary, and is strictly disjoint from the next unit.
pub proof fn lemma_unit_index_fixed_ranges_disjoint(
    count: u32,
    unit_bytes: u32,
    alignment: u32,
    step: u32,
    byte_len: u32,
    i: u32,
)
    requires
        count > 1,
        alignment > 0,
        step >= unit_bytes,
        (step as int) % (alignment as int) == 0,
        ((count - 1) as int) * (step as int) + (unit_bytes as int) == byte_len as int,
        i < count,
    ensures
        (i as int) * (step as int) + (unit_bytes as int) <= byte_len as int,
        ((i as int) * (step as int)) % (alignment as int) == 0,
        (i + 1 < count ==> (i as int) * (step as int) + (unit_bytes as int)
            <= ((i + 1) as int) * (step as int)),
{
    assert((i as int) * (step as int) <= ((count - 1) as int) * (step as int)) by (nonlinear_arith)
        requires
            i <= count - 1,
            step >= 0,
    ;
    lemma_fundamental_div_mod(step as int, alignment as int);
    let q = (step as int) / (alignment as int);
    assert((i as int) * (step as int) == ((i as int) * q) * (alignment as int)) by (nonlinear_arith)
        requires
            step as int == (alignment as int) * q,
    ;
    lemma_mod_multiples_basic((i as int) * q, alignment as int);
    if i + 1 < count {
        assert((i as int) * (step as int) + (unit_bytes as int) <= ((i + 1) as int) * (step as int))
            by (nonlinear_arith)
            requires
                step >= unit_bytes,
        ;
    }
}

} // verus!
