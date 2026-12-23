#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            verus_proofs::spec_zigzag(value) == ret,
))]
#[inline(always)]
pub(crate) const fn zigzag(value: i32) -> u32 {
    ((value as u32) << 1) ^ ((value >> 31) as u32)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            verus_proofs::spec_unzigzag(value) == ret,
))]
#[inline(always)]
pub(crate) const fn unzigzag(value: u32) -> i32 {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_unzigzag_safe(value);
    }
    ((value >> 1) as i32) ^ -((value & 1) as i32)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -0x0004_0000_0000_0000i64 <= a && a <= 0x0004_0000_0000_0000i64,
            -0x0004_0000_0000_0000i64 <= b && b <= 0x0004_0000_0000_0000i64,
        ensures
            ret.1 == a - b,
            ret.0 == b + (ret.1 >> 1),
            -0x0008_0000_0000_0000i64 <= ret.0 && ret.0 <= 0x0008_0000_0000_0000i64,
            -0x0008_0000_0000_0000i64 <= ret.1 && ret.1 <= 0x0008_0000_0000_0000i64,
))]
#[inline(always)]
pub(crate) const fn lift_pair_forward(a: i64, b: i64) -> (i64, i64) {
    let high = a - b;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_shr1_bounds_i64(high, 0x0008_0000_0000_0000i64);
    }
    let low = b + (high >> 1);
    (low, high)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -0x0100_0000_0000_0000i64 <= low && low <= 0x0100_0000_0000_0000i64,
            -0x0100_0000_0000_0000i64 <= high && high <= 0x0100_0000_0000_0000i64,
        ensures
            ret.1 == low - (high >> 1),
            ret.0 == high + ret.1,
            -0x0300_0000_0000_0000i64 <= ret.0 && ret.0 <= 0x0300_0000_0000_0000i64,
            -0x0200_0000_0000_0000i64 <= ret.1 && ret.1 <= 0x0200_0000_0000_0000i64,
))]
#[inline(always)]
pub(crate) const fn lift_pair_inverse(low: i64, high: i64) -> (i64, i64) {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_shr1_bounds_i64(high, 0x0100_0000_0000_0000i64);
    }
    let b = low - (high >> 1);
    let a = high + b;
    (a, b)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            -128i64 <= ret.0 && ret.0 <= 127i64,
            -255i64 <= ret.1 && ret.1 <= 255i64,
            -255i64 <= ret.2 && ret.2 <= 255i64,
            ret.1 == (r as i64) - (b as i64),
            ret.2 == (g as i64) - ((b as i64) + (ret.1 >> 1)),
            ret.0 == ((b as i64) + (ret.1 >> 1)) + (ret.2 >> 1) - 128i64,
))]
#[inline(always)]
pub(crate) const fn ycocg_r_forward(r: u8, g: u8, b: u8) -> (i64, i64, i64) {
    let r = r as i64;
    let g = g as i64;
    let b = b as i64;
    let co = r - b;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_shr1_bounds_i64(co, 255i64);
    }
    let temporary = b + (co >> 1);
    let cg = g - temporary;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_ycocg_forward_ranges(r, g, b, co, temporary, cg);
    }
    let y = temporary + (cg >> 1);
    (y - 128, co, cg)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -0x0100_0000_0000_0000i64 <= y_centered && y_centered <= 0x0100_0000_0000_0000i64,
            -0x0100_0000_0000_0000i64 <= co && co <= 0x0100_0000_0000_0000i64,
            -0x0100_0000_0000_0000i64 <= cg && cg <= 0x0100_0000_0000_0000i64,
        ensures
            ({
                let y = y_centered + 128i64;
                let temporary = y - (cg >> 1);
                let g = cg + temporary;
                let b = temporary - (co >> 1);
                let r = b + co;
                ret.0 == r && ret.1 == g && ret.2 == b
            }),
))]
#[inline(always)]
pub(crate) const fn ycocg_r_inverse(y_centered: i64, co: i64, cg: i64) -> (i64, i64, i64) {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_shr1_bounds_i64(cg, 0x0100_0000_0000_0000i64);
        verus_proofs::lemma_shr1_bounds_i64(co, 0x0100_0000_0000_0000i64);
    }
    let y = y_centered + 128;
    let temporary = y - (cg >> 1);
    let g = cg + temporary;
    let b = temporary - (co >> 1);
    let r = b + co;
    (r, g, b)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            1u8 <= quality && quality <= 100u8,
            index < 64usize,
        ensures
            1u16 <= ret && ret <= 26u16,
))]
#[inline(always)]
#[allow(clippy::manual_div_ceil)]
pub(crate) const fn quantize_step(quality: u8, index: usize, is_chroma: bool) -> u16 {
    let x = index % 8;
    let y = index / 8;
    let extent = if x >= y { x } else { y };
    let band_weight = if extent <= 1 {
        1u16
    } else if extent <= 3 {
        2u16
    } else {
        4u16
    };
    let component_weight = if is_chroma { 2u16 } else { 1u16 };
    let loss = (101u8 - quality) as u16;
    1u16 + (loss * band_weight * component_weight + 31u16) / 32u16
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret < 64usize,
))]
#[inline(always)]
pub(crate) const fn pixel_cache_slot(value: [u8; 4]) -> usize {
    let sum = (value[0] as usize) * 3
        + (value[1] as usize) * 5
        + (value[2] as usize) * 7
        + (value[3] as usize) * 11;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_and_63_lt_64(sum);
    }
    sum & 63
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(bound) => {
                    bytes <= u32::MAX as usize
                        && bound as int == bytes as int + (bytes as int) / 255 + 16
                        && bound >= bytes + 16
                },
                None => {
                    bytes > u32::MAX as usize
                        || bytes as int + (bytes as int) / 255 + 16 > usize::MAX as int
                },
            },
))]
#[inline(always)]
pub(crate) const fn lz4_encoded_bound(bytes: usize) -> Option<usize> {
    if bytes > u32::MAX as usize {
        return None;
    }
    let Some(with_overhead) = bytes.checked_add(bytes / 255) else {
        return None;
    };
    with_overhead.checked_add(16)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(bound) => {
                    bound as int == byte_len as int + (byte_len as int + 63) / 64
                        && bound >= byte_len
                },
                None => {
                    byte_len as int + 63 > usize::MAX as int
                        || byte_len as int + (byte_len as int + 63) / 64 > usize::MAX as int
                },
            },
))]
#[inline(always)]
pub(crate) const fn frame_delta_encoded_bound(byte_len: usize) -> Option<usize> {
    let Some(sum) = byte_len.checked_add(63) else {
        return None;
    };
    let controls = sum / 64;
    byte_len.checked_add(controls)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret as int == ((current as int) - (reference as int) + 256) % 256,
))]
#[inline(always)]
pub(crate) const fn frame_delta_residual(reference: u8, current: u8) -> u8 {
    current.wrapping_sub(reference)
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret as int == ((reference as int) + (residual as int)) % 256,
))]
#[inline(always)]
pub(crate) const fn frame_delta_apply(reference: u8, residual: u8) -> u8 {
    reference.wrapping_add(residual)
}

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/coding/math.rs"]
mod verus_proofs;
