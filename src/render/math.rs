//! Pure software-rendering micro-kernels verified unboundedly by Verus
//! (`proofs/verus/render/math.rs`).
//!
//! Covers framebuffer addressing, pixel packing/blending/compositing, Q24.8
//! rounded-corner squared distances, exact DDA/rational sampling steps, and
//! Q8 IIR exponential blur recurrence. Zero `alloc`, zero `std`, zero proc macros.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

// -----------------------------------------------------------------------------
// Layer 1: Framebuffer layout, stride, and pixel addressing
// -----------------------------------------------------------------------------

/// Packed row length in bytes for `width` pixels at `bpp` bytes per pixel.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            1 <= bpp && bpp <= 4,
        ensures
            ret as int == (width as int) * (bpp as int),
            ret <= 262_140usize,
))]
#[inline(always)]
pub(crate) const fn plane_row_bytes(width: u16, bpp: usize) -> usize {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_row_bytes_fits_usize(width, bpp);
    }
    (width as usize) * bpp
}

/// Minimum contiguous bytes covering every pixel `(0..width, 0..height)` when
/// rows are spaced by `stride_bytes` (excluding trailing padding on the final row).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            width >= 1,
            height >= 1,
            1 <= bpp && bpp <= 4,
            stride_bytes as int >= (width as int) * (bpp as int),
            required_bytes as int == (stride_bytes as int) * (height as int),
        ensures
            ret as int == ((height as int) - 1) * (stride_bytes as int) + (width as int) * (bpp as int),
            ret <= required_bytes,
            ret as int >= (width as int) * (bpp as int),
))]
#[inline(always)]
pub(crate) const fn plane_minimum_bytes(
    width: u16,
    height: u16,
    stride_bytes: usize,
    bpp: usize,
    required_bytes: usize,
) -> usize {
    let _ = height;
    let row = plane_row_bytes(width, bpp);
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_minimum_bytes_no_overflow(width, height, stride_bytes, bpp, required_bytes);
    }
    required_bytes - stride_bytes + row
}

/// Checked byte offset of integer pixel `(x, y)` within a `(width, height, stride, bpp)` plane.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            1 <= bpp && bpp <= 4,
            stride as int >= (width as int) * (bpp as int),
            (height as int) * (stride as int) <= usize::MAX as int,
        ensures
            match ret {
                None => x < 0 || y < 0 || x >= width as i32 || y >= height as i32,
                Some(off) =>
                    0 <= x && x < width as i32
                    && 0 <= y && y < height as i32
                    && off as int == (y as int) * (stride as int) + (x as int) * (bpp as int)
                    && off as int + (bpp as int)
                        <= ((height as int) - 1) * (stride as int) + (width as int) * (bpp as int),
            },
))]
#[inline(always)]
pub(crate) const fn pixel_byte_offset(
    width: u16,
    height: u16,
    stride: usize,
    bpp: usize,
    x: i32,
    y: i32,
) -> Option<usize> {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return None;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_pixel_offset_in_bounds(width, height, stride, bpp, x as usize, y as usize);
    }
    Some((y as usize) * stride + (x as usize) * bpp)
}

// -----------------------------------------------------------------------------
// Layer 2: Color packing, blending, compositing, and alpha conversion
// -----------------------------------------------------------------------------

/// Fast opaque-target channel blend `(src * alpha + dst * (255 - alpha)) / 255`
/// using the exact division-free rounding approximation `((sum + (sum >> 8)) >> 8)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret == verus_proofs::spec_blend_channel_fast(src, dst, alpha),
            alpha == 0 ==> ret == dst,
            alpha == 255 ==> ret == src,
            src == dst ==> ret == src,
            src <= dst ==> src <= ret && ret <= dst,
            dst <= src ==> dst <= ret && ret <= src,
))]
#[inline(always)]
pub(crate) const fn blend_channel_fast(src: u8, dst: u8, alpha: u8) -> u8 {
    let a = alpha as u32;
    let inv = 255 - a;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_blend_channel_fast_properties(src, dst, alpha);
    }
    let sum = (src as u32) * a + (dst as u32) * inv + 127;
    ((sum + (sum >> 8)) >> 8) as u8
}

/// Packed two-lane (R in bits 0..15, B in bits 16..31) SWAR channel blend.
/// Bit-exact with scalar [`blend_channel_fast`] on both lanes with zero cross-lane carry.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret.0 == verus_proofs::spec_blend_channel_fast(src_r, dst_r, alpha),
            ret.1 == verus_proofs::spec_blend_channel_fast(src_b, dst_b, alpha),
))]
#[inline(always)]
pub(crate) const fn blend_opaque_rb_swar(
    src_r: u8,
    src_b: u8,
    dst_r: u8,
    dst_b: u8,
    alpha: u8,
) -> (u8, u8) {
    let a = alpha as u32;
    let inv = 255 - a;
    let src_rb = (src_r as u32) | ((src_b as u32) << 16);
    let dst_rb = (dst_r as u32) | ((dst_b as u32) << 16);
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_swar_rb_no_overflow_and_exact(src_r, src_b, dst_r, dst_b, alpha);
    }
    let rb_sum = src_rb * a + dst_rb * inv + 0x007F_007F;
    let rb = (rb_sum + ((rb_sum >> 8) & 0x00FF_00FF)) >> 8;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_swar_rb_extract_u8(rb);
    }
    ((rb & 0xFF) as u8, ((rb >> 16) & 0xFF) as u8)
}

/// Pack 8-bit `(r, g, b)` channels into a native-endian RGB565 `u16`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret == verus_proofs::spec_rgb565_pack(r, g, b),
))]
#[inline(always)]
pub(crate) const fn rgb565_pack(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) >> 3) << 11) | (((g as u16) >> 2) << 5) | ((b as u16) >> 3)
}

/// Unpack a native-endian RGB565 `u16` to full-range 8-bit `(r, g, b)` via top-bit replication.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret == verus_proofs::spec_rgb565_unpack(raw),
            verus_proofs::spec_rgb565_pack(ret.0, ret.1, ret.2) == raw,
            raw == 0u16 ==> ret == (0u8, 0u8, 0u8),
            raw == 0xFFFFu16 ==> ret == (255u8, 255u8, 255u8),
))]
#[inline(always)]
pub(crate) const fn rgb565_unpack(raw: u16) -> (u8, u8, u8) {
    let r5 = (raw >> 11) as u32;
    let g6 = ((raw >> 5) & 0x3F) as u32;
    let b5 = (raw & 0x1F) as u32;
    let out = (
        ((r5 << 3) | (r5 >> 2)) as u8,
        ((g6 << 2) | (g6 >> 4)) as u8,
        ((b5 << 3) | (b5 >> 2)) as u8,
    );
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_rgb565_roundtrip(raw);
    }
    out
}

/// Straight-alpha source-over denominator `src_alpha * 255 + dst_alpha * (255 - src_alpha)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            src_alpha >= 1,
        ensures
            255 <= ret && ret <= 65_025,
            ret as int == (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int)),
))]
#[inline(always)]
pub(crate) const fn straight_over_denominator(src_alpha: u8, dst_alpha: u8) -> u32 {
    let sa = src_alpha as u32;
    let inv = 255 - sa;
    let da = dst_alpha as u32;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_straight_over_denom_bounds(src_alpha, dst_alpha);
    }
    sa * 255 + da * inv
}

/// Straight-alpha source-over channel value rounded to nearest `u8`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            src_alpha >= 1,
            denominator as int
                == (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int)),
        ensures
            dst_alpha == 0 ==> ret == src,
            src_alpha == 255 ==> ret == src,
            src == dst ==> ret == src,
            src <= dst ==> src <= ret && ret <= dst,
            dst <= src ==> dst <= ret && ret <= src,
))]
#[inline(always)]
pub(crate) const fn straight_over_channel(
    src: u8,
    dst: u8,
    src_alpha: u8,
    dst_alpha: u8,
    denominator: u32,
) -> u8 {
    let sa = src_alpha as u32;
    let inv = 255 - sa;
    let da = dst_alpha as u32;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_straight_over_channel_bounds(src, dst, src_alpha, dst_alpha, denominator);
    }
    let num = (src as u32) * sa * 255 + (dst as u32) * da * inv + denominator / 2;
    (num / denominator) as u8
}

/// Straight-alpha source-over output alpha from `denominator <= 65025`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            denominator <= 65_025,
        ensures
            ret as int == ((denominator as int) + 127) / 255,
            denominator == 65_025 ==> ret == 255,
))]
#[inline(always)]
pub(crate) const fn straight_over_alpha(denominator: u32) -> u8 {
    ((denominator + 127) / 255) as u8
}

/// Saturating additive composite channel `min(src + dst, 255)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret >= src && ret >= dst,
            ret as int == if (src as int) + (dst as int) > 255 { 255 } else { (src as int) + (dst as int) },
))]
#[inline(always)]
pub(crate) const fn composite_add(src: u8, dst: u8) -> u8 {
    let sum = (src as u32) + (dst as u32);
    if sum > 255 { 255 } else { sum as u8 }
}

/// Screen composite channel `255 - round((255 - src) * (255 - dst) / 255)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret >= src && ret >= dst,
            src == 0 ==> ret == dst,
            dst == 0 ==> ret == src,
            src == 255 ==> ret == 255,
            dst == 255 ==> ret == 255,
            ret as int == 255 - ((((255 - (src as int)) * (255 - (dst as int))) + 127) / 255),
))]
#[inline(always)]
pub(crate) const fn composite_screen(src: u8, dst: u8) -> u8 {
    let s = src as u32;
    let d = dst as u32;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_composite_screen_bounds(src, dst);
    }
    let inv = (255 - s) * (255 - d);
    (255 - ((inv + 127) / 255)) as u8
}

/// Multiply composite channel `round(src * dst / 255)`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret <= src && ret <= dst,
            src == 0 ==> ret == 0,
            dst == 0 ==> ret == 0,
            src == 255 ==> ret == dst,
            dst == 255 ==> ret == src,
            ret as int == (((src as int) * (dst as int)) + 127) / 255,
))]
#[inline(always)]
pub(crate) const fn composite_multiply(src: u8, dst: u8) -> u8 {
    let s = src as u32;
    let d = dst as u32;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_composite_multiply_bounds(src, dst);
    }
    ((s * d + 127) / 255) as u8
}

/// Convert a straight RGB channel to premultiplied form.
#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "wgpu", not(target_arch = "wasm32")),
    test,
    verus_keep_ghost
))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret <= channel && ret <= alpha,
            alpha == 0 ==> ret == 0,
            alpha == 255 ==> ret == channel,
))]
#[inline(always)]
pub(crate) const fn premul_channel(channel: u8, alpha: u8) -> u8 {
    composite_multiply(channel, alpha)
}

/// Convert a premultiplied RGB channel back to straight form, clamping out-of-gamut values.
#[cfg(any(
    feature = "sdl-gpu",
    all(feature = "wgpu", not(target_arch = "wasm32")),
    test,
    verus_keep_ghost
))]
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            alpha == 0 ==> ret == 0,
            alpha == 255 ==> ret == channel,
            alpha > 0 ==> ret as int == if ((channel as int) * 255 + (alpha as int) / 2) / (alpha as int) > 255 {
                255
            } else {
                ((channel as int) * 255 + (alpha as int) / 2) / (alpha as int)
            },
))]
#[inline(always)]
pub(crate) const fn unpremul_channel(channel: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let a = alpha as u32;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_unpremul_opaque_identity(channel, alpha);
    }
    let raw = ((channel as u32) * 255 + a / 2) / a;
    if raw > 255 { 255 } else { raw as u8 }
}

/// Linear channel mix `((255 - mix) * a + mix * b) / 255`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            mix == 0 ==> ret == a,
            mix == 255 ==> ret == b,
            a == b ==> ret == a,
            a <= b ==> a <= ret && ret <= b,
            b <= a ==> b <= ret && ret <= a,
            ret as int == ((255 - (mix as int)) * (a as int) + (mix as int) * (b as int)) / 255,
))]
#[inline(always)]
pub(crate) const fn mix_channel_u8(a: u8, b: u8, mix: u8) -> u8 {
    let m = mix as u32;
    let inv = 255 - m;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_mix_channel_bounds(a, b, mix);
    }
    ((inv * (a as u32) + m * (b as u32)) / 255) as u8
}

// -----------------------------------------------------------------------------
// Layer 3: Overflow-free Q24.8 squared distance for rounded-rect corners
// -----------------------------------------------------------------------------

/// Maximum raw Q24.8 signed coordinate magnitude whose squared sum `dx² + dy²`
/// is guaranteed to fit in `u32` (`2 * 46_340² = 4_294_791_200 <= u32::MAX`).
pub(crate) const DIST_SQ_U32_MAX_ABS: i32 = 46_340;

/// Maximum Q24.8 corner radius bits for which every pixel on the 4×4 AA ring
/// (`|d| < r + 1.5 px`) stays within [`DIST_SQ_U32_MAX_ABS`] (`45_800 + 384 = 46_184 <= 46_340`).
pub(crate) const DIST_SQ_U32_MAX_RADIUS_BITS: u32 = 45_800;

/// Exact Q48.16 square `d²` in `u32` when `|d| <= 46_340`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -46_340i32 <= d_bits && d_bits <= 46_340i32,
        ensures
            ret as int == (d_bits as int) * (d_bits as int),
            ret <= 2_147_395_600u32,
))]
#[inline(always)]
pub(crate) const fn sq_q16_u32(d_bits: i32) -> u32 {
    let a = if d_bits >= 0 {
        d_bits as u32
    } else {
        (-d_bits) as u32
    };
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_sq_q16_u32_bounds(d_bits, a);
    }
    a * a
}

/// Exact Q48.16 squared distance `dx² + dy²` in pure 32-bit `u32` when
/// `|dx_bits|, |dy_bits| <= 46_340` (`r <= 178.9 px` covers all standard UI
/// corners up to 357×357 circles without 64-bit multiplies).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            -46_340i32 <= dx_bits && dx_bits <= 46_340i32,
            -46_340i32 <= dy_bits && dy_bits <= 46_340i32,
        ensures
            ret as int == (dx_bits as int) * (dx_bits as int) + (dy_bits as int) * (dy_bits as int),
            ret <= 4_294_791_200u32,
))]
#[inline(always)]
pub(crate) const fn dist_sq_q16_u32(dx_bits: i32, dy_bits: i32) -> u32 {
    sq_q16_u32(dx_bits) + sq_q16_u32(dy_bits)
}

/// Exact Q48.16 square `d²` in `u64` from any signed Q24.8 delta `d_bits: i32`.
/// Uses a `u32` magnitude so 32-bit MCUs emit a single widening `32×32 -> 64` multiply.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret as int == (d_bits as int) * (d_bits as int),
            ret <= 4_611_686_018_427_387_904u64,
))]
#[inline(always)]
pub(crate) const fn sq_q16_u64(d_bits: i32) -> u64 {
    let a32 = if d_bits >= 0 {
        d_bits as u32
    } else {
        (-(d_bits as i64)) as u32
    };
    let a = a32 as u64;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_sq_q16_u64_no_overflow(d_bits, a);
    }
    a * a
}

/// Exact Q48.16 squared distance `dx² + dy²` in `u64` from raw Q24.8 signed deltas.
/// Never overflows across the entire `i32` domain (`<= 2^63 <= u64::MAX`).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            ret as int == (dx_bits as int) * (dx_bits as int) + (dy_bits as int) * (dy_bits as int),
            ret <= 9_223_372_036_854_775_808u64,
))]
#[inline(always)]
pub(crate) const fn dist_sq_q16_u64(dx_bits: i32, dy_bits: i32) -> u64 {
    sq_q16_u64(dx_bits) + sq_q16_u64(dy_bits)
}

// -----------------------------------------------------------------------------
// Layer 4: Exact Q16.16 DDA & rational axis sampling kernels
// -----------------------------------------------------------------------------

/// Fixed-point Q16.16 DDA step `(samples << 16) / extent` for positive `extent`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            extent >= 1,
        ensures
            ret as int == ((samples as int) * 65_536) / (extent as int),
))]
#[inline(always)]
pub(crate) const fn dda_step_u32(samples: u16, extent: i32) -> u32 {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_dda_shift_exact(samples);
    }
    ((samples as u32) << 16) / (extent as u32)
}

/// One rational step of `SampleAxis::next`: advances `index + remainder / extent`
/// by `step + step_remainder / extent` while maintaining `0 <= remainder < extent`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            1 <= extent && extent <= 0x7FFF_FFFFu32,
            remainder < extent,
            step_remainder < extent,
            -1_000_000_000_000i64 <= index && index <= 1_000_000_000_000i64,
            0 <= step && step <= 1_000_000_000_000i64,
        ensures
            ret.1 < extent,
            ret.0 >= index,
            (ret.0 as int) * (extent as int) + (ret.1 as int)
                == (index as int) * (extent as int)
                    + (remainder as int)
                    + (step as int) * (extent as int)
                    + (step_remainder as int),
))]
#[inline(always)]
pub(crate) const fn sample_axis_step_next(
    index: i64,
    remainder: u32,
    step: i64,
    step_remainder: u32,
    extent: u32,
) -> (i64, u32) {
    let mut next_index = index + step;
    let mut next_rem = remainder + step_remainder;
    if next_rem >= extent {
        next_rem -= extent;
        next_index += 1;
    }
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_sample_axis_step_exact(
            index, remainder, step, step_remainder, extent, next_index, next_rem,
        );
    }
    (next_index, next_rem)
}

/// Advance `SampleAxis::next_run` across a maximal run of `1 <= count <= limit`
/// destination pixels that all land on the same source index (when `step == 0`
/// and `0 < step_remainder < extent`).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            1 <= extent && extent <= 0x7FFF_FFFFu32,
            remainder < extent,
            1 <= step_remainder && step_remainder < extent,
            limit >= 1,
            -1_000_000_000_000i64 <= index && index <= 1_000_000_000_000i64,
        ensures
            1 <= ret.2 && ret.2 <= limit,
            ret.1 < extent,
            ret.0 == index || ret.0 == index + 1,
            (ret.0 as int) * (extent as int) + (ret.1 as int)
                == (index as int) * (extent as int)
                    + (remainder as int)
                    + (ret.2 as int) * (step_remainder as int),
            // Every pixel 0..count stays inside the current texel `index`:
            (remainder as int) + ((ret.2 as int) - 1) * (step_remainder as int) < extent as int,
            // If not capped by `limit`, the run ends at the exact boundary to `index + 1`:
            ret.2 < limit ==> ret.0 == index + 1,
))]
#[inline(always)]
pub(crate) const fn sample_axis_run_advance(
    index: i64,
    remainder: u32,
    step_remainder: u32,
    extent: u32,
    limit: u32,
) -> (i64, u32, u32) {
    let gap = extent - remainder;
    let run = (gap - 1) / step_remainder + 1;
    let count = if run < limit { run } else { limit };
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_sample_axis_run_bounds(remainder, step_remainder, extent, limit, run, count);
    }
    let next_rem = remainder + count * step_remainder;
    let (out_index, out_rem) = if next_rem >= extent {
        (index + 1, next_rem - extent)
    } else {
        (index, next_rem)
    };
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_sample_axis_run_exact(
            index, remainder, step_remainder, extent, count, out_index, out_rem,
        );
    }
    (out_index, out_rem, count)
}

// -----------------------------------------------------------------------------
// Layer 5: Q8 IIR exponential blur recurrence
// -----------------------------------------------------------------------------

/// Single Q8 IIR filter step: `acc + ((one_minus_q * ((sample << 8) - acc) + 128) >> 8)`.
/// Preserves `[0, 65280]` across unbounded iterations and equals the 2-multiply
/// formula `((256 - one_minus_q) * acc + one_minus_q * (sample << 8) + 128) >> 8`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            0 <= acc && acc <= 65_280,
            0 <= one_minus_q && one_minus_q <= 256,
        ensures
            0 <= ret && ret <= 65_280,
            ret == verus_proofs::spec_iir_two_mul(acc, sample, one_minus_q),
            acc == (sample as int) * 256 ==> ret == acc,
            acc <= (sample as int) * 256 ==> acc <= ret && ret <= (sample as int) * 256,
            acc >= (sample as int) * 256 ==> (sample as int) * 256 <= ret && ret <= acc,
))]
#[inline(always)]
pub(crate) const fn iir_step_q8(acc: i32, sample: u8, one_minus_q: i32) -> i32 {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_iir_step_q8_bounds_and_identity(acc, sample, one_minus_q);
    }
    let v = (sample as i32) << 8;
    let delta = (one_minus_q * (v - acc) + 128) >> 8;
    acc + delta
}

/// Round a Q8 IIR accumulator in `[0, 65280]` back to `u8` with zero overflow or clamp.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        requires
            0 <= acc && acc <= 65_280,
        ensures
            ret as int == ((acc as int) + 128) / 256,
            (acc % 256 == 0) ==> (ret as int) * 256 == acc,
))]
#[inline(always)]
pub(crate) const fn iir_round_u8(acc: i32) -> u8 {
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_iir_round_u8_bounds(acc);
    }
    ((acc + 128) >> 8) as u8
}

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/render/math.rs"]
mod verus_proofs;
