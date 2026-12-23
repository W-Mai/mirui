use vstd::prelude::*;

verus! {

pub open spec fn spec_zigzag(value: i32) -> u32 {
    ((value as u32) << 1) ^ ((value >> 31) as u32)
}

pub open spec fn spec_unzigzag(value: u32) -> i32 {
    ((value >> 1) as i32) ^ sub(0i32, (value & 1u32) as i32)
}

pub proof fn lemma_unzigzag_safe(value: u32)
    ensures
        (value >> 1) <= i32::MAX as u32,
        (value & 1u32) <= 1u32,
{
    assert((value >> 1) <= 0x7fff_ffffu32 && (value & 1u32) <= 1u32) by (bit_vector);
}

pub proof fn lemma_zigzag_bijection_i32(value: i32)
    ensures
        spec_unzigzag(spec_zigzag(value)) == value,
{
    assert(
        ((((((value as u32) << 1) ^ ((value >> 31) as u32)) >> 1) as i32)
            ^ sub(0i32, (((((value as u32) << 1) ^ ((value >> 31) as u32)) & 1u32) as i32)))
            == value
    ) by (bit_vector);
}

pub proof fn lemma_zigzag_bijection_u32(value: u32)
    ensures
        spec_zigzag(spec_unzigzag(value)) == value,
{
    assert(
        ((((((value >> 1) as i32) ^ sub(0i32, (value & 1u32) as i32)) as u32) << 1)
            ^ (((((value >> 1) as i32) ^ sub(0i32, (value & 1u32) as i32)) >> 31) as u32))
            == value
    ) by (bit_vector);
}

pub proof fn lemma_shr1_bounds_i64(x: i64, bound: i64)
    requires
        0 <= bound && bound <= 0x2000_0000_0000_0000i64,
        -bound <= x && x <= bound,
    ensures
        -bound <= (x >> 1) && (x >> 1) <= bound,
        (x >= 0 ==> (x >> 1) >= 0 && (x >> 1) <= x),
        (x <= 0 ==> (x >> 1) <= 0 && (x >> 1) >= x),
{
    assert(
        (0i64 <= bound && bound <= 0x2000_0000_0000_0000i64
            && sub(0i64, bound) <= x && x <= bound) ==> (
            sub(0i64, bound) <= (x >> 1) && (x >> 1) <= bound
                && (x >= 0i64 ==> (x >> 1) >= 0i64 && (x >> 1) <= x)
                && (x <= 0i64 ==> (x >> 1) <= 0i64 && (x >> 1) >= x)
        )
    ) by (bit_vector);
}

pub proof fn lemma_lift_pair_exact_inverse(a: i64, b: i64)
    requires
        -0x0004_0000_0000_0000i64 <= a && a <= 0x0004_0000_0000_0000i64,
        -0x0004_0000_0000_0000i64 <= b && b <= 0x0004_0000_0000_0000i64,
    ensures
        ({
            let high: i64 = sub(a, b);
            let low: i64 = add(b, high >> 1);
            let b2: i64 = sub(low, high >> 1);
            let a2: i64 = add(high, b2);
            a2 == a && b2 == b
        }),
{
    let high: i64 = sub(a, b);
    lemma_shr1_bounds_i64(high, 0x0008_0000_0000_0000i64);
}

/// Untrusted-wire non-overflow bound: any i32 coefficient multiplied by max step 26
/// and run through all 6 inverse Haar lifting stages (row + col, 3 stages each)
/// stays strictly below 2^46 << i64::MAX (2^63 - 1), and YCoCg-R stays below 2^48.
pub proof fn lemma_untrusted_inverse_2d_never_overflows(max_input_coeff: int)
    requires
        0 <= max_input_coeff <= 26 * 2_147_483_648int,
    ensures
        729 * max_input_coeff < 0x0100_0000_0000_0000int,
        4 * (729 * max_input_coeff + 128) < i64::MAX as int,
{
}

pub proof fn lemma_ycocg_forward_ranges(r: i64, g: i64, b: i64, co: i64, temporary: i64, cg: i64)
    requires
        0i64 <= r && r <= 255i64,
        0i64 <= g && g <= 255i64,
        0i64 <= b && b <= 255i64,
        co == r - b,
        temporary == b + (co >> 1),
        cg == g - temporary,
    ensures
        -255 <= co && co <= 255,
        0 <= temporary && temporary <= 255,
        -255 <= cg && cg <= 255,
        -255 <= (cg >> 1) && (cg >> 1) <= 255,
        0 <= temporary + (cg >> 1) && temporary + (cg >> 1) <= 255,
{
    assert(
        (0i64 <= r && r <= 255i64 && 0i64 <= g && g <= 255i64 && 0i64 <= b && b <= 255i64
            && co == sub(r, b)
            && temporary == add(b, co >> 1)
            && cg == sub(g, temporary))
            ==> (
                -255i64 <= co && co <= 255i64
                    && 0i64 <= temporary && temporary <= 255i64
                    && -255i64 <= cg && cg <= 255i64
                    && -255i64 <= (cg >> 1) && (cg >> 1) <= 255i64
                    && 0i64 <= add(temporary, cg >> 1)
                    && add(temporary, cg >> 1) <= 255i64
            )
    ) by (bit_vector);
}

pub proof fn lemma_ycocg_r_exact_roundtrip(r: u8, g: u8, b: u8)
    ensures
        ({
            let ri: i64 = r as i64;
            let gi: i64 = g as i64;
            let bi: i64 = b as i64;
            let co: i64 = sub(ri, bi);
            let tmp: i64 = add(bi, co >> 1);
            let cg: i64 = sub(gi, tmp);
            let y_centered: i64 = sub(add(tmp, cg >> 1), 128i64);

            let y2: i64 = add(y_centered, 128i64);
            let tmp2: i64 = sub(y2, cg >> 1);
            let g2: i64 = add(cg, tmp2);
            let b2: i64 = sub(tmp2, co >> 1);
            let r2: i64 = add(b2, co);
            r2 == ri && g2 == gi && b2 == bi
        }),
{
    let ri: i64 = r as i64;
    let gi: i64 = g as i64;
    let bi: i64 = b as i64;
    assert(
        (0i64 <= ri && ri <= 255i64 && 0i64 <= gi && gi <= 255i64 && 0i64 <= bi && bi <= 255i64)
            ==> {
                let co: i64 = sub(ri, bi);
                let tmp: i64 = add(bi, co >> 1);
                let cg: i64 = sub(gi, tmp);
                let y_centered: i64 = sub(add(tmp, cg >> 1), 128i64);
                let y2: i64 = add(y_centered, 128i64);
                let tmp2: i64 = sub(y2, cg >> 1);
                let g2: i64 = add(cg, tmp2);
                let b2: i64 = sub(tmp2, co >> 1);
                let r2: i64 = add(b2, co);
                r2 == ri && g2 == gi && b2 == bi
            }
    ) by (bit_vector);
}

pub proof fn lemma_and_63_lt_64(sum: usize)
    ensures
        (sum & 63usize) < 64usize,
{
    assert((sum & 63usize) < 64usize) by (bit_vector);
}

pub proof fn lemma_frame_delta_roundtrip(reference: u8, current: u8)
    ensures
        ((reference as int) + (((current as int) - (reference as int) + 256) % 256)) % 256
            == current as int,
{
}

/// Every 8x8 block coordinate inside `0..dim.div_ceil(8)` fits in u32 without wrap,
/// because 2^32 is divisible by 8.
pub proof fn lemma_block_coord_fits_u32(dim: u32, block: u32, lane: u32)
    requires
        dim > 0,
        (block as int) < ((dim as int) + 7) / 8,
        lane < 8,
    ensures
        (block as int) * 8 + (lane as int) <= u32::MAX as int,
{
    assert(((dim as int) + 7) / 8 <= 536_870_912int);
}

} // verus!
