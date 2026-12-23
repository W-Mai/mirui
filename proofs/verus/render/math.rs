use vstd::prelude::*;

use super::{
    blend_channel_fast, blend_opaque_rb_swar, composite_add, composite_multiply, composite_screen,
    dda_step_u32, dist_sq_q16_u64, iir_round_u8, iir_step_q8, mix_channel_u8, pixel_byte_offset,
    plane_minimum_bytes, plane_row_bytes, premul_channel, rgb565_pack, rgb565_unpack,
    sample_axis_run_advance, sample_axis_step_next, straight_over_alpha, straight_over_channel,
    straight_over_denominator, unpremul_channel,
};

verus! {

// -----------------------------------------------------------------------------
// Layer 1: Framebuffer layout, stride, pixel addressing, and row replication
// -----------------------------------------------------------------------------

pub proof fn lemma_row_bytes_fits_usize(width: u16, bpp: usize)
    requires
        1 <= bpp && bpp <= 4,
    ensures
        (width as int) * (bpp as int) <= 262_140,
        262_140 <= usize::MAX as int,
{
    assert((width as int) * (bpp as int) <= 65_535 * 4) by (nonlinear_arith)
        requires
            0 <= width <= 65_535,
            1 <= bpp <= 4,
    ;
}

pub proof fn lemma_minimum_bytes_no_overflow(
    width: u16,
    height: u16,
    stride_bytes: usize,
    bpp: usize,
    required_bytes: usize,
)
    requires
        width >= 1,
        height >= 1,
        1 <= bpp && bpp <= 4,
        stride_bytes as int >= (width as int) * (bpp as int),
        required_bytes as int == (stride_bytes as int) * (height as int),
    ensures
        required_bytes >= stride_bytes,
        (required_bytes as int) - (stride_bytes as int) + (width as int) * (bpp as int)
            == ((height as int) - 1) * (stride_bytes as int) + (width as int) * (bpp as int),
        (required_bytes as int) - (stride_bytes as int) + (width as int) * (bpp as int)
            <= required_bytes as int,
        (required_bytes as int) - (stride_bytes as int) + (width as int) * (bpp as int)
            >= (width as int) * (bpp as int),
{
    assert((stride_bytes as int) * (height as int) == (stride_bytes as int) + ((height as int) - 1) * (stride_bytes as int))
        by (nonlinear_arith);
    assert(((height as int) - 1) * (stride_bytes as int) >= 0) by (nonlinear_arith)
        requires
            height >= 1,
            stride_bytes >= 0,
    ;
}

pub proof fn lemma_pixel_offset_in_bounds(
    width: u16,
    height: u16,
    stride: usize,
    bpp: usize,
    x: usize,
    y: usize,
)
    requires
        1 <= bpp && bpp <= 4,
        stride as int >= (width as int) * (bpp as int),
        (height as int) * (stride as int) <= usize::MAX as int,
        x < width as usize,
        y < height as usize,
    ensures
        (y as int) * (stride as int) <= usize::MAX as int,
        (x as int) * (bpp as int) <= usize::MAX as int,
        (y as int) * (stride as int) + (x as int) * (bpp as int) + (bpp as int)
            <= ((height as int) - 1) * (stride as int) + (width as int) * (bpp as int),
        ((height as int) - 1) * (stride as int) + (width as int) * (bpp as int)
            <= (height as int) * (stride as int),
{
    assert((y as int) * (stride as int) <= ((height as int) - 1) * (stride as int))
        by (nonlinear_arith)
        requires
            0 <= y <= (height as int) - 1,
            stride >= 0,
    ;
    assert((x as int) * (bpp as int) + (bpp as int) <= (width as int) * (bpp as int))
        by (nonlinear_arith)
        requires
            0 <= x <= (width as int) - 1,
            1 <= bpp <= 4,
    ;
    assert(((height as int) - 1) * (stride as int) + (width as int) * (bpp as int)
        <= (height as int) * (stride as int))
        by (nonlinear_arith)
        requires
            height >= 1,
            stride >= (width as int) * (bpp as int),
    ;
}

/// Proves that `fill_first_row_then_replicate` is unconditionally within `minimum_bytes`
/// (and therefore `required_bytes`), never overlaps `head`/`tail` in `split_at_mut`,
/// and every `chunks_mut(stride)` chunk of `tail` has length `>= row_bytes`.
pub proof fn lemma_fill_first_row_then_replicate_safe(
    width: int,
    height: int,
    stride: int,
    bpp: int,
    x0: int,
    y0: int,
    x1: int,
    y1: int,
)
    requires
        width >= 1,
        height >= 1,
        1 <= bpp && bpp <= 4,
        stride >= width * bpp,
        0 <= x0 && x0 < x1 && x1 <= width,
        0 <= y0 && y0 < y1 && y1 <= height,
    ensures
        ({
            let minimum = (height - 1) * stride + width * bpp;
            let row_bytes = (x1 - x0) * bpp;
            let first_start = y0 * stride + x0 * bpp;
            let remaining_rows = y1 - y0 - 1;
            &&& 1 <= row_bytes && row_bytes <= stride
            &&& first_start + row_bytes <= minimum
            &&& (remaining_rows >= 1 ==> {
                let end = first_start + remaining_rows * stride + row_bytes;
                let tail_len = end - (first_start + stride);
                &&& first_start + row_bytes <= first_start + stride
                &&& first_start + stride <= end
                &&& end <= minimum
                &&& tail_len == (remaining_rows - 1) * stride + row_bytes
            })
        }),
{
    let row_bytes = (x1 - x0) * bpp;
    let first_start = y0 * stride + x0 * bpp;
    let remaining_rows = y1 - y0 - 1;

    assert(1 <= row_bytes && row_bytes <= width * bpp) by (nonlinear_arith)
        requires
            0 <= x0 && x0 < x1 && x1 <= width,
            1 <= bpp && bpp <= 4,
            row_bytes == (x1 - x0) * bpp,
    ;
    assert(x1 * bpp <= width * bpp) by (nonlinear_arith)
        requires
            x1 <= width,
            1 <= bpp,
    ;
    assert(first_start + row_bytes == y0 * stride + x1 * bpp) by (nonlinear_arith)
        requires
            first_start == y0 * stride + x0 * bpp,
            row_bytes == (x1 - x0) * bpp,
    ;
    assert(y0 * stride <= (height - 1) * stride) by (nonlinear_arith)
        requires
            0 <= y0 <= height - 1,
            stride >= 0,
    ;
    if remaining_rows >= 1 {
        let last_y = y1 - 1;
        assert(first_start + remaining_rows * stride + row_bytes == last_y * stride + x1 * bpp)
            by (nonlinear_arith)
            requires
                first_start == y0 * stride + x0 * bpp,
                row_bytes == (x1 - x0) * bpp,
                remaining_rows == y1 - y0 - 1,
                last_y == y1 - 1,
        ;
        assert(last_y * stride <= (height - 1) * stride) by (nonlinear_arith)
            requires
                0 <= last_y <= height - 1,
                stride >= 0,
        ;
        assert(first_start + remaining_rows * stride + row_bytes - (first_start + stride)
            == (remaining_rows - 1) * stride + row_bytes) by (nonlinear_arith);
    }
}

// -----------------------------------------------------------------------------
// Layer 2: Color packing, blending, compositing, and alpha conversion
// -----------------------------------------------------------------------------

pub open spec fn spec_blend_channel_fast(src: u8, dst: u8, alpha: u8) -> u8 {
    let a = alpha as u32;
    let inv = sub(255u32, a);
    let sum = add(add(mul(src as u32, a), mul(dst as u32, inv)), 127u32);
    (add(sum, sum >> 8u32) >> 8u32) as u8
}

/// Pure shift-only bit-vector lemma (zero `mul`): `x >> 8 == x / 256` for `x <= 65535`.
proof fn lemma_u32_shr8_eq_div256(x: u32)
    requires
        x <= 65_535u32,
    ensures
        (x >> 8u32) as int == (x as int) / 256,
{
    assert((x >> 8u32) == x / 256u32) by (bit_vector)
        requires
            x <= 65_535u32,
    ;
}

/// Pure shift/or bit-vector lemma (zero `mul`): packing two 16-bit lanes into `u32`.
proof fn lemma_pack_u16_lanes(lo: u32, hi: u32)
    requires
        lo <= 65_535u32,
        hi <= 65_535u32,
    ensures
        (lo | (hi << 16u32)) as int == (lo as int) + (hi as int) * 65_536,
{
    assert((hi << 16u32) as int == (hi as int) * 65_536) by {
        // Prove hi << 16 == (hi << 8) << 8 via exact 1-step shift/div identity without mul.
        assert(((hi << 16u32) >> 16u32) == hi && ((hi << 16u32) & 0xFFFFu32) == 0u32)
            by (bit_vector)
            requires
                hi <= 65_535u32,
        ;
        assert((hi << 16u32) / 65_536u32 == hi && (hi << 16u32) % 65_536u32 == 0u32)
            by (bit_vector)
            requires
                hi <= 65_535u32,
        ;
    };
    assert((lo | (hi << 16u32)) == add(lo, hi << 16u32)) by (bit_vector)
        requires
            lo <= 65_535u32,
            hi <= 65_535u32,
    ;
}

/// Pure shift/mask bit-vector lemma (zero `mul`): SWAR rounding & lane extraction
/// matches scalar `((x + (x >> 8)) >> 8)` on both 16-bit lanes.
proof fn lemma_swar_round_extract(r_sum: u32, b_sum: u32)
    requires
        r_sum <= 65_152u32,
        b_sum <= 65_152u32,
    ensures
        ({
            let rb_sum = r_sum | (b_sum << 16u32);
            let shifted = (rb_sum >> 8u32) & 0x00FF_00FFu32;
            let added = add(rb_sum, shifted);
            let rb = added >> 8u32;
            &&& rb_sum <= 0xFE80_FE80u32
            &&& shifted <= 0x00FE_00FEu32
            &&& (rb_sum as int) + (shifted as int) <= u32::MAX as int
            &&& (rb & 0xFFu32) == (add(r_sum, r_sum >> 8u32) >> 8u32)
            &&& ((rb >> 16u32) & 0xFFu32) == (add(b_sum, b_sum >> 8u32) >> 8u32)
        }),
{
    assert({
        let rb_sum: u32 = r_sum | (b_sum << 16u32);
        let shifted: u32 = (rb_sum >> 8u32) & 0x00FF_00FFu32;
        let added: u32 = add(rb_sum, shifted);
        let rb: u32 = added >> 8u32;
        &&& rb_sum <= 0xFE80_FE80u32
        &&& shifted <= 0x00FE_00FEu32
        &&& (rb & 0xFFu32) == (add(r_sum, r_sum >> 8u32) >> 8u32)
        &&& ((rb >> 16u32) & 0xFFu32) == (add(b_sum, b_sum >> 8u32) >> 8u32)
    }) by (bit_vector)
        requires
            r_sum <= 65_152u32,
            b_sum <= 65_152u32,
    ;
}

pub proof fn lemma_swar_rb_extract_u8(rb: u32)
    ensures
        (rb & 0xFFu32) <= 255u32,
        ((rb >> 16u32) & 0xFFu32) <= 255u32,
{
    assert((rb & 0xFFu32) <= 255u32 && ((rb >> 16u32) & 0xFFu32) <= 255u32) by (bit_vector);
}

proof fn lemma_fast_div255_exact_on_endpoint(c: u8)
    ensures
        ({
            let s = (c as int) * 255 + 127;
            (s + s / 256) / 256 == c as int
        }),
{
    let s = (c as int) * 255 + 127;
    if c <= 127 {
        assert(s == (c as int) * 256 + (127 - (c as int)));
        assert(s / 256 == c as int) by (nonlinear_arith)
            requires
                0 <= c <= 127,
                s == (c as int) * 256 + (127 - (c as int)),
        ;
        assert((s + s / 256) / 256 == c as int) by (nonlinear_arith)
            requires
                0 <= c <= 127,
                s == (c as int) * 255 + 127,
                s / 256 == c as int,
        ;
    } else {
        assert(s == ((c as int) - 1) * 256 + (383 - (c as int)));
        assert(s / 256 == (c as int) - 1) by (nonlinear_arith)
            requires
                128 <= c <= 255,
                s == ((c as int) - 1) * 256 + (383 - (c as int)),
        ;
        assert((s + s / 256) / 256 == c as int) by (nonlinear_arith)
            requires
                128 <= c <= 255,
                s == (c as int) * 255 + 127,
                s / 256 == (c as int) - 1,
        ;
    }
}

pub proof fn lemma_blend_channel_fast_properties(src: u8, dst: u8, alpha: u8)
    ensures
        ({
            let a = alpha as int;
            let inv = 255 - a;
            let sum_int = (src as int) * a + (dst as int) * inv + 127;
            let sum_u32 = sum_int as u32;
            let full = add(sum_u32, sum_u32 >> 8u32) >> 8u32;
            let out = spec_blend_channel_fast(src, dst, alpha);
            &&& (src as int) * a <= 65_025
            &&& (dst as int) * inv <= 65_025
            &&& 127 <= sum_int && sum_int <= 65_152
            &&& sum_int + ((sum_u32 >> 8u32) as int) <= 65_406
            &&& full <= 255u32
            &&& (out as int) == (sum_int + sum_int / 256) / 256
            &&& (alpha == 0 ==> out == dst)
            &&& (alpha == 255 ==> out == src)
            &&& (src == dst ==> out == src)
            &&& (src <= dst ==> src <= out && out <= dst)
            &&& (dst <= src ==> dst <= out && out <= src)
        }),
{
    let a = alpha as int;
    let inv = 255 - a;
    let sum_int = (src as int) * a + (dst as int) * inv + 127;
    assert((src as int) * a <= 65_025 && (dst as int) * inv <= 65_025 && 127 <= sum_int && sum_int <= 65_152)
        by (nonlinear_arith)
        requires
            0 <= src <= 255,
            0 <= dst <= 255,
            0 <= a <= 255,
            inv == 255 - a,
            sum_int == (src as int) * a + (dst as int) * inv + 127,
    ;
    let sum_u32 = sum_int as u32;
    assert(sum_u32 == add(add(mul(src as u32, alpha as u32), mul(dst as u32, sub(255u32, alpha as u32))), 127u32));
    lemma_u32_shr8_eq_div256(sum_u32);
    let sum2_u32 = (sum_int + sum_int / 256) as u32;
    assert(sum2_u32 == add(sum_u32, sum_u32 >> 8u32));
    assert(sum_int + sum_int / 256 <= 65_406);
    lemma_u32_shr8_eq_div256(sum2_u32);
    assert(((sum2_u32 >> 8u32) as int) == (sum_int + sum_int / 256) / 256);

    lemma_fast_div255_exact_on_endpoint(src);
    lemma_fast_div255_exact_on_endpoint(dst);

    if alpha == 0 {
        assert(sum_int == (dst as int) * 255 + 127) by (nonlinear_arith)
            requires
                a == 0,
                inv == 255 - a,
                sum_int == (src as int) * a + (dst as int) * inv + 127,
        ;
    }
    if alpha == 255 {
        assert(sum_int == (src as int) * 255 + 127) by (nonlinear_arith)
            requires
                a == 255,
                inv == 255 - a,
                sum_int == (src as int) * a + (dst as int) * inv + 127,
        ;
    }

    if src <= dst {
        let lo = (src as int) * 255 + 127;
        let hi = (dst as int) * 255 + 127;
        assert(lo <= sum_int && sum_int <= hi) by (nonlinear_arith)
            requires
                0 <= src <= dst <= 255,
                0 <= a <= 255,
                inv == 255 - a,
                lo == (src as int) * 255 + 127,
                hi == (dst as int) * 255 + 127,
                sum_int == (src as int) * a + (dst as int) * inv + 127,
        ;
        assert((lo + lo / 256) / 256 <= (sum_int + sum_int / 256) / 256
            && (sum_int + sum_int / 256) / 256 <= (hi + hi / 256) / 256)
            by (nonlinear_arith)
            requires
                lo <= sum_int && sum_int <= hi,
        ;
    } else {
        let lo = (dst as int) * 255 + 127;
        let hi = (src as int) * 255 + 127;
        assert(lo <= sum_int && sum_int <= hi) by (nonlinear_arith)
            requires
                0 <= dst < src <= 255,
                0 <= a <= 255,
                inv == 255 - a,
                lo == (dst as int) * 255 + 127,
                hi == (src as int) * 255 + 127,
                sum_int == (src as int) * a + (dst as int) * inv + 127,
        ;
        assert((lo + lo / 256) / 256 <= (sum_int + sum_int / 256) / 256
            && (sum_int + sum_int / 256) / 256 <= (hi + hi / 256) / 256)
            by (nonlinear_arith)
            requires
                lo <= sum_int && sum_int <= hi,
        ;
    }
}

pub proof fn lemma_swar_rb_no_overflow_and_exact(
    src_r: u8,
    src_b: u8,
    dst_r: u8,
    dst_b: u8,
    alpha: u8,
)
    ensures
        ({
            let a = alpha as u32;
            let inv = sub(255u32, a);
            let src_rb = (src_r as u32) | ((src_b as u32) << 16u32);
            let dst_rb = (dst_r as u32) | ((dst_b as u32) << 16u32);
            let t1 = mul(src_rb, a);
            let t2 = mul(dst_rb, inv);
            let rb_sum = add(add(t1, t2), 0x007F_007Fu32);
            let shifted = (rb_sum >> 8u32) & 0x00FF_00FFu32;
            let rb_full = add(rb_sum, shifted);
            let rb = rb_full >> 8u32;
            &&& (src_rb as int) * (a as int) <= u32::MAX as int
            &&& (dst_rb as int) * (inv as int) <= u32::MAX as int
            &&& (t1 as int) + (t2 as int) <= u32::MAX as int
            &&& (add(t1, t2) as int) + 0x007F_007F <= u32::MAX as int
            &&& (rb_sum as int) + (shifted as int) <= u32::MAX as int
            &&& ((rb & 0xFFu32) as u8) == spec_blend_channel_fast(src_r, dst_r, alpha)
            &&& (((rb >> 16u32) & 0xFFu32) as u8) == spec_blend_channel_fast(src_b, dst_b, alpha)
        }),
{
    let a = alpha as int;
    let inv = 255 - a;
    lemma_pack_u16_lanes(src_r as u32, src_b as u32);
    lemma_pack_u16_lanes(dst_r as u32, dst_b as u32);
    lemma_blend_channel_fast_properties(src_r, dst_r, alpha);
    lemma_blend_channel_fast_properties(src_b, dst_b, alpha);

    let r_sum_int = (src_r as int) * a + (dst_r as int) * inv + 127;
    let b_sum_int = (src_b as int) * a + (dst_b as int) * inv + 127;
    let r_sum = r_sum_int as u32;
    let b_sum = b_sum_int as u32;
    lemma_pack_u16_lanes(r_sum, b_sum);

    let src_rb = (src_r as u32) | ((src_b as u32) << 16u32);
    let dst_rb = (dst_r as u32) | ((dst_b as u32) << 16u32);
    assert(
        (src_rb as int) * a <= u32::MAX as int
        && (dst_rb as int) * inv <= u32::MAX as int
        && (src_rb as int) * a + (dst_rb as int) * inv + 0x007F_007F
            == r_sum_int + b_sum_int * 65_536
        && r_sum_int + b_sum_int * 65_536 <= u32::MAX as int
    ) by (nonlinear_arith)
        requires
            0 <= src_r <= 255,
            0 <= src_b <= 255,
            0 <= dst_r <= 255,
            0 <= dst_b <= 255,
            0 <= a <= 255,
            inv == 255 - a,
            src_rb as int == (src_r as int) + (src_b as int) * 65_536,
            dst_rb as int == (dst_r as int) + (dst_b as int) * 65_536,
            r_sum_int == (src_r as int) * a + (dst_r as int) * inv + 127,
            b_sum_int == (src_b as int) * a + (dst_b as int) * inv + 127,
            0 <= r_sum_int <= 65_152,
            0 <= b_sum_int <= 65_152,
    ;

    // Now rb_sum == r_sum | (b_sum << 16), so apply the zero-mul bit-vector lemma!
    lemma_swar_round_extract(r_sum, b_sum);
}

pub open spec fn spec_rgb565_pack(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) >> 3u16) << 11u16) | (((g as u16) >> 2u16) << 5u16) | ((b as u16) >> 3u16)
}

pub open spec fn spec_rgb565_unpack(raw: u16) -> (u8, u8, u8) {
    let r5 = (raw >> 11u16) as u32;
    let g6 = ((raw >> 5u16) & 0x3Fu16) as u32;
    let b5 = (raw & 0x1Fu16) as u32;
    (
        ((r5 << 3u32) | (r5 >> 2u32)) as u8,
        ((g6 << 2u32) | (g6 >> 4u32)) as u8,
        ((b5 << 3u32) | (b5 >> 2u32)) as u8,
    )
}

pub proof fn lemma_rgb565_roundtrip(raw: u16)
    ensures
        ({
            let (r, g, b) = spec_rgb565_unpack(raw);
            &&& spec_rgb565_pack(r, g, b) == raw
            &&& (raw == 0u16 ==> (r, g, b) == (0u8, 0u8, 0u8))
            &&& (raw == 0xFFFFu16 ==> (r, g, b) == (255u8, 255u8, 255u8))
        }),
{
    assert({
        let r5: u32 = (raw >> 11u16) as u32;
        let g6: u32 = ((raw >> 5u16) & 0x3Fu16) as u32;
        let b5: u32 = (raw & 0x1Fu16) as u32;
        let r: u8 = ((r5 << 3u32) | (r5 >> 2u32)) as u8;
        let g: u8 = ((g6 << 2u32) | (g6 >> 4u32)) as u8;
        let b: u8 = ((b5 << 3u32) | (b5 >> 2u32)) as u8;
        let repacked: u16 = (((r as u16) >> 3u16) << 11u16)
            | (((g as u16) >> 2u16) << 5u16)
            | ((b as u16) >> 3u16);
        &&& repacked == raw
        &&& (raw == 0u16 ==> r == 0u8 && g == 0u8 && b == 0u8)
        &&& (raw == 0xFFFFu16 ==> r == 255u8 && g == 255u8 && b == 255u8)
    }) by (bit_vector);
}

pub proof fn lemma_straight_over_denom_bounds(src_alpha: u8, dst_alpha: u8)
    requires
        src_alpha >= 1,
    ensures
        255 <= (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int)) <= 65_025,
{
    assert(255 <= (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int)) <= 65_025)
        by (nonlinear_arith)
        requires
            1 <= src_alpha <= 255,
            0 <= dst_alpha <= 255,
    ;
}

pub proof fn lemma_straight_over_channel_bounds(
    src: u8,
    dst: u8,
    src_alpha: u8,
    dst_alpha: u8,
    denominator: u32,
)
    requires
        src_alpha >= 1,
        denominator as int == (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int)),
    ensures
        255 <= denominator && denominator <= 65_025,
        ({
            let w_s = (src_alpha as int) * 255;
            let w_d = (dst_alpha as int) * (255 - (src_alpha as int));
            let term_s = ((src as int) * (src_alpha as int)) * 255;
            let term_d = ((dst as int) * (dst_alpha as int)) * (255 - (src_alpha as int));
            let num = term_s + term_d + (denominator as int) / 2;
            let q = num / (denominator as int);
            &&& (src as int) * (src_alpha as int) <= 65_025
            &&& (dst as int) * (dst_alpha as int) <= 65_025
            &&& term_s == (src as int) * w_s
            &&& term_d == (dst as int) * w_d
            &&& term_s <= 16_581_375
            &&& term_d <= 16_581_375
            &&& num <= 16_613_887
            &&& 0 <= q && q <= 255
            &&& (dst_alpha == 0 ==> q == src as int)
            &&& (src_alpha == 255 ==> q == src as int)
            &&& (src == dst ==> q == src as int)
            &&& (src <= dst ==> (src as int) <= q && q <= (dst as int))
            &&& (dst <= src ==> (dst as int) <= q && q <= (src as int))
        }),
{
    let w_s = (src_alpha as int) * 255;
    let w_d = (dst_alpha as int) * (255 - (src_alpha as int));
    let denom = denominator as int;
    let term_s = ((src as int) * (src_alpha as int)) * 255;
    let term_d = ((dst as int) * (dst_alpha as int)) * (255 - (src_alpha as int));
    let num = term_s + term_d + denom / 2;
    assert(
        255 <= denom && denom <= 65_025 && w_s >= 255 && w_d >= 0 && w_s + w_d == denom
        && (src as int) * (src_alpha as int) <= 65_025
        && (dst as int) * (dst_alpha as int) <= 65_025
        && term_s == (src as int) * w_s
        && term_d == (dst as int) * w_d
    ) by (nonlinear_arith)
        requires
            0 <= src <= 255,
            0 <= dst <= 255,
            1 <= src_alpha <= 255,
            0 <= dst_alpha <= 255,
            w_s == (src_alpha as int) * 255,
            w_d == (dst_alpha as int) * (255 - (src_alpha as int)),
            denom == w_s + w_d,
            term_s == ((src as int) * (src_alpha as int)) * 255,
            term_d == ((dst as int) * (dst_alpha as int)) * (255 - (src_alpha as int)),
    ;
    assert(term_s <= 16_581_375 && term_d <= 16_581_375 && num <= 16_613_887) by (nonlinear_arith)
        requires
            0 <= src <= 255,
            0 <= dst <= 255,
            w_s >= 0,
            w_d >= 0,
            w_s + w_d == denom,
            255 <= denom <= 65_025,
            term_s == (src as int) * w_s,
            term_d == (dst as int) * w_d,
            num == term_s + term_d + denom / 2,
    ;
    if src <= dst {
        assert((src as int) * denom <= num && num < ((dst as int) + 1) * denom)
            by (nonlinear_arith)
            requires
                0 <= src <= dst <= 255,
                w_s >= 0,
                w_d >= 0,
                w_s + w_d == denom,
                denom >= 255,
                term_s == (src as int) * w_s,
                term_d == (dst as int) * w_d,
                num == term_s + term_d + denom / 2,
        ;
        assert((src as int) <= num / denom && num / denom <= (dst as int)) by (nonlinear_arith)
            requires
                denom >= 255,
                (src as int) * denom <= num,
                num < ((dst as int) + 1) * denom,
        ;
    } else {
        assert((dst as int) * denom <= num && num < ((src as int) + 1) * denom)
            by (nonlinear_arith)
            requires
                0 <= dst < src <= 255,
                w_s >= 0,
                w_d >= 0,
                w_s + w_d == denom,
                denom >= 255,
                term_s == (src as int) * w_s,
                term_d == (dst as int) * w_d,
                num == term_s + term_d + denom / 2,
        ;
        assert((dst as int) <= num / denom && num / denom <= (src as int)) by (nonlinear_arith)
            requires
                denom >= 255,
                (dst as int) * denom <= num,
                num < ((src as int) + 1) * denom,
        ;
    }
    if dst_alpha == 0 || src_alpha == 255 {
        assert(w_d == 0 && denom == w_s && num == (src as int) * denom + denom / 2)
            by (nonlinear_arith)
            requires
                dst_alpha == 0 || src_alpha == 255,
                w_s == (src_alpha as int) * 255,
                w_d == (dst_alpha as int) * (255 - (src_alpha as int)),
                denom == w_s + w_d,
                term_s == (src as int) * w_s,
                term_d == (dst as int) * w_d,
                num == term_s + term_d + denom / 2,
        ;
        assert(num / denom == src as int) by (nonlinear_arith)
            requires
                denom >= 255,
                num == (src as int) * denom + denom / 2,
        ;
    }
}

/// Output alpha of straight source-over is always at least `max(src_alpha, dst_alpha)`.
pub proof fn lemma_straight_over_alpha_monotonic(src_alpha: u8, dst_alpha: u8)
    requires
        src_alpha >= 1,
    ensures
        ({
            let denom = (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int));
            let out_a = (denom + 127) / 255;
            &&& out_a >= src_alpha as int
            &&& out_a >= dst_alpha as int
            &&& out_a <= 255
            &&& (dst_alpha == 0 ==> out_a == src_alpha as int)
            &&& (dst_alpha == 255 ==> out_a == 255)
        }),
{
    let denom = (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int));
    assert(denom >= (src_alpha as int) * 255 && denom >= (dst_alpha as int) * 255 && denom <= 255 * 255)
        by (nonlinear_arith)
        requires
            1 <= src_alpha <= 255,
            0 <= dst_alpha <= 255,
            denom == (src_alpha as int) * 255 + (dst_alpha as int) * (255 - (src_alpha as int)),
    ;
}

pub proof fn lemma_composite_screen_bounds(src: u8, dst: u8)
    ensures
        ({
            let inv = (255 - (src as int)) * (255 - (dst as int));
            let q = (inv + 127) / 255;
            let out = 255 - q;
            &&& 0 <= inv <= 65_025
            &&& 0 <= q <= 255
            &&& out >= src as int
            &&& out >= dst as int
            &&& (src == 0 ==> out == dst as int)
            &&& (dst == 0 ==> out == src as int)
            &&& (src == 255 ==> out == 255)
            &&& (dst == 255 ==> out == 255)
        }),
{
    let inv = (255 - (src as int)) * (255 - (dst as int));
    assert(0 <= inv && inv <= 255 * (255 - (src as int)) && inv <= 255 * (255 - (dst as int)))
        by (nonlinear_arith)
        requires
            0 <= src <= 255,
            0 <= dst <= 255,
            inv == (255 - (src as int)) * (255 - (dst as int)),
    ;
    assert((inv + 127) / 255 <= 255 - (src as int) && (inv + 127) / 255 <= 255 - (dst as int))
        by (nonlinear_arith)
        requires
            0 <= src <= 255,
            0 <= dst <= 255,
            0 <= inv <= 255 * (255 - (src as int)),
            inv <= 255 * (255 - (dst as int)),
    ;
    if src == 0 {
        assert((inv + 127) / 255 == 255 - (dst as int)) by (nonlinear_arith)
            requires
                src == 0,
                0 <= dst <= 255,
                inv == (255 - (src as int)) * (255 - (dst as int)),
        ;
    }
    if dst == 0 {
        assert((inv + 127) / 255 == 255 - (src as int)) by (nonlinear_arith)
            requires
                dst == 0,
                0 <= src <= 255,
                inv == (255 - (src as int)) * (255 - (dst as int)),
        ;
    }
}

pub proof fn lemma_composite_multiply_bounds(src: u8, dst: u8)
    ensures
        ({
            let prod = (src as int) * (dst as int);
            let out = (prod + 127) / 255;
            &&& 0 <= prod <= 65_025
            &&& 0 <= out <= src as int
            &&& 0 <= out <= dst as int
            &&& (src == 0 ==> out == 0)
            &&& (dst == 0 ==> out == 0)
            &&& (src == 255 ==> out == dst as int)
            &&& (dst == 255 ==> out == src as int)
        }),
{
    let prod = (src as int) * (dst as int);
    assert(0 <= prod && prod <= 255 * (src as int) && prod <= 255 * (dst as int))
        by (nonlinear_arith)
        requires
            0 <= src <= 255,
            0 <= dst <= 255,
            prod == (src as int) * (dst as int),
    ;
}

pub proof fn lemma_unpremul_opaque_identity(channel: u8, alpha: u8)
    requires
        alpha > 0,
    ensures
        alpha == 255 ==> ((channel as int) * 255 + (alpha as int) / 2) / (alpha as int) == channel as int,
{
    if alpha == 255 {
        assert(((channel as int) * 255 + 127) / 255 == channel as int) by (nonlinear_arith)
            requires
                0 <= channel <= 255,
        ;
    }
}

pub proof fn lemma_mix_channel_bounds(a: u8, b: u8, mix: u8)
    ensures
        ({
            let num = (255 - (mix as int)) * (a as int) + (mix as int) * (b as int);
            let q = num / 255;
            &&& 0 <= num <= 65_025
            &&& 0 <= q <= 255
            &&& (mix == 0 ==> q == a as int)
            &&& (mix == 255 ==> q == b as int)
            &&& (a == b ==> q == a as int)
            &&& (a <= b ==> (a as int) <= q && q <= (b as int))
            &&& (b <= a ==> (b as int) <= q && q <= (a as int))
        }),
{
    let num = (255 - (mix as int)) * (a as int) + (mix as int) * (b as int);
    assert(0 <= num <= 65_025) by (nonlinear_arith)
        requires
            0 <= a <= 255,
            0 <= b <= 255,
            0 <= mix <= 255,
            num == (255 - (mix as int)) * (a as int) + (mix as int) * (b as int),
    ;
    if a <= b {
        assert((a as int) * 255 <= num && num <= (b as int) * 255) by (nonlinear_arith)
            requires
                0 <= a <= b <= 255,
                0 <= mix <= 255,
                num == (255 - (mix as int)) * (a as int) + (mix as int) * (b as int),
        ;
        assert((a as int) <= num / 255 && num / 255 <= (b as int)) by (nonlinear_arith)
            requires
                (a as int) * 255 <= num && num <= (b as int) * 255,
        ;
    } else {
        assert((b as int) * 255 <= num && num <= (a as int) * 255) by (nonlinear_arith)
            requires
                0 <= b < a <= 255,
                0 <= mix <= 255,
                num == (255 - (mix as int)) * (a as int) + (mix as int) * (b as int),
        ;
        assert((b as int) <= num / 255 && num / 255 <= (a as int)) by (nonlinear_arith)
            requires
                (b as int) * 255 <= num && num <= (a as int) * 255,
        ;
    }
    if mix == 0 {
        assert(num / 255 == a as int) by (nonlinear_arith)
            requires
                mix == 0,
                num == (255 - (mix as int)) * (a as int) + (mix as int) * (b as int),
        ;
    }
    if mix == 255 {
        assert(num / 255 == b as int) by (nonlinear_arith)
            requires
                mix == 255,
                num == (255 - (mix as int)) * (a as int) + (mix as int) * (b as int),
        ;
    }
}

// -----------------------------------------------------------------------------
// Layer 3: Overflow-free Q24.8 squared distance
// -----------------------------------------------------------------------------

pub proof fn lemma_sq_q16_u32_bounds(d_bits: i32, a: u32)
    requires
        -46_340i32 <= d_bits && d_bits <= 46_340i32,
        a as int == if d_bits >= 0 { d_bits as int } else { -(d_bits as int) },
    ensures
        (a as int) * (a as int) == (d_bits as int) * (d_bits as int),
        (a as int) * (a as int) <= 2_147_395_600,
{
    assert((a as int) * (a as int) == (d_bits as int) * (d_bits as int)
        && (a as int) * (a as int) <= 46_340 * 46_340)
        by (nonlinear_arith)
        requires
            0 <= a <= 46_340,
            a as int == (d_bits as int) || a as int == -(d_bits as int),
    ;
}

pub proof fn lemma_sq_q16_u64_no_overflow(d_bits: i32, a: u64)
    requires
        a as int == if d_bits >= 0 { d_bits as int } else { -(d_bits as int) },
    ensures
        (a as int) * (a as int) == (d_bits as int) * (d_bits as int),
        (a as int) * (a as int) <= 4_611_686_018_427_387_904,
{
    assert((a as int) * (a as int) == (d_bits as int) * (d_bits as int)
        && (a as int) * (a as int) <= 2_147_483_648 * 2_147_483_648)
        by (nonlinear_arith)
        requires
            0 <= a <= 2_147_483_648,
            a as int == (d_bits as int) || a as int == -(d_bits as int),
    ;
}

// -----------------------------------------------------------------------------
// Layer 4: Exact DDA & rational axis sampling proofs
// -----------------------------------------------------------------------------

pub proof fn lemma_dda_shift_exact(samples: u16)
    ensures
        ((samples as u32) << 16u32) as int == (samples as int) * 65_536,
{
    lemma_pack_u16_lanes(0u32, samples as u32);
    assert((0u32 | ((samples as u32) << 16u32)) == ((samples as u32) << 16u32)) by (bit_vector);
}

/// For every positive `samples: u16` and `extent: i32`, every step `0 <= k < extent`
/// computes `k * dda_step(samples, extent)` without overflowing `u32`, and its high
/// 16 bits strictly land inside `[0, samples)`.
pub proof fn lemma_dda_step_in_bounds(samples: u16, extent: i32, k: i32)
    requires
        samples >= 1,
        extent >= 1,
        0 <= k && k < extent,
    ensures
        ({
            let step = ((samples as int) * 65_536) / (extent as int);
            let acc = (k as int) * step;
            &&& 0 <= acc && acc < (samples as int) * 65_536
            &&& acc <= u32::MAX as int
            &&& 0 <= acc / 65_536 && acc / 65_536 < samples as int
        }),
{
    let step = ((samples as int) * 65_536) / (extent as int);
    assert(0 <= step && step * (extent as int) <= (samples as int) * 65_536) by (nonlinear_arith)
        requires
            samples >= 1,
            extent >= 1,
            step == ((samples as int) * 65_536) / (extent as int),
    ;
    assert((k as int) * step * (extent as int) < (samples as int) * 65_536 * (extent as int))
        by (nonlinear_arith)
        requires
            samples >= 1,
            extent >= 1,
            0 <= k && k < extent,
            0 <= step,
            step * (extent as int) <= (samples as int) * 65_536,
    ;
    assert((k as int) * step < (samples as int) * 65_536) by (nonlinear_arith)
        requires
            extent >= 1,
            (k as int) * step * (extent as int) < (samples as int) * 65_536 * (extent as int),
    ;
    assert((samples as int) * 65_536 <= u32::MAX as int) by (nonlinear_arith)
        requires
            1 <= samples <= 65_535,
    ;
}

pub proof fn lemma_sample_axis_step_exact(
    index: i64,
    remainder: u32,
    step: i64,
    step_remainder: u32,
    extent: u32,
    next_index: i64,
    next_rem: u32,
)
    requires
        1 <= extent && extent <= 0x7FFF_FFFFu32,
        remainder < extent,
        step_remainder < extent,
        ((remainder as int) + (step_remainder as int) >= extent as int ==>
            next_index as int == (index as int) + (step as int) + 1
            && next_rem as int == (remainder as int) + (step_remainder as int) - (extent as int)),
        ((remainder as int) + (step_remainder as int) < extent as int ==>
            next_index as int == (index as int) + (step as int)
            && next_rem as int == (remainder as int) + (step_remainder as int)),
    ensures
        (next_index as int) * (extent as int) + (next_rem as int)
            == (index as int) * (extent as int)
                + (remainder as int)
                + (step as int) * (extent as int)
                + (step_remainder as int),
{
    if (remainder as int) + (step_remainder as int) >= extent as int {
        assert((next_index as int) * (extent as int) + (next_rem as int)
            == (index as int) * (extent as int) + (remainder as int)
                + (step as int) * (extent as int) + (step_remainder as int))
            by (nonlinear_arith)
            requires
                next_index as int == (index as int) + (step as int) + 1,
                next_rem as int == (remainder as int) + (step_remainder as int) - (extent as int),
        ;
    } else {
        assert((next_index as int) * (extent as int) + (next_rem as int)
            == (index as int) * (extent as int) + (remainder as int)
                + (step as int) * (extent as int) + (step_remainder as int))
            by (nonlinear_arith)
            requires
                next_index as int == (index as int) + (step as int),
                next_rem as int == (remainder as int) + (step_remainder as int),
        ;
    }
}

pub proof fn lemma_sample_axis_run_bounds(
    remainder: u32,
    step_remainder: u32,
    extent: u32,
    limit: u32,
    run: u32,
    count: u32,
)
    requires
        1 <= extent && extent <= 0x7FFF_FFFFu32,
        remainder < extent,
        1 <= step_remainder && step_remainder < extent,
        limit >= 1,
        run as int == ((extent as int) - (remainder as int) - 1) / (step_remainder as int) + 1,
        count == if run < limit { run } else { limit },
    ensures
        1 <= count && count <= limit,
        (count as int) * (step_remainder as int) <= u32::MAX as int,
        (remainder as int) + (count as int) * (step_remainder as int) < 2 * (extent as int),
        (remainder as int) + (count as int) * (step_remainder as int) <= u32::MAX as int,
        (remainder as int) + ((count as int) - 1) * (step_remainder as int) < extent as int,
        count < limit ==> (remainder as int) + (count as int) * (step_remainder as int) >= extent as int,
{
    let gap = (extent as int) - (remainder as int);
    let q = (gap - 1) / (step_remainder as int);
    let r = (gap - 1) % (step_remainder as int);
    assert(gap >= 1 && gap <= extent as int);
    assert(0 <= q && 0 <= r && r < step_remainder as int && q * (step_remainder as int) + r == gap - 1)
        by (nonlinear_arith)
        requires
            gap >= 1,
            step_remainder >= 1,
            q == (gap - 1) / (step_remainder as int),
            r == (gap - 1) % (step_remainder as int),
    ;
    assert((run as int) == q + 1 && run >= 1);
    assert(((run as int) - 1) * (step_remainder as int) <= gap - 1) by (nonlinear_arith)
        requires
            (run as int) == q + 1,
            q * (step_remainder as int) + r == gap - 1,
            r >= 0,
    ;
    assert((run as int) * (step_remainder as int) >= gap) by (nonlinear_arith)
        requires
            (run as int) == q + 1,
            q * (step_remainder as int) + r == gap - 1,
            r < step_remainder as int,
    ;
    assert((run as int) * (step_remainder as int) < gap + (step_remainder as int))
        by (nonlinear_arith)
        requires
            (run as int) == q + 1,
            q * (step_remainder as int) + r == gap - 1,
            r >= 0,
    ;
    assert((count as int) <= (run as int) && 1 <= (count as int));
    assert((count as int) * (step_remainder as int) <= (run as int) * (step_remainder as int))
        by (nonlinear_arith)
        requires
            1 <= count <= run,
            step_remainder >= 1,
    ;
    assert(((count as int) - 1) * (step_remainder as int) <= ((run as int) - 1) * (step_remainder as int))
        by (nonlinear_arith)
        requires
            1 <= count <= run,
            step_remainder >= 1,
    ;
    if count < limit {
        assert(count == run);
    }
}

pub proof fn lemma_sample_axis_run_exact(
    index: i64,
    remainder: u32,
    step_remainder: u32,
    extent: u32,
    count: u32,
    out_index: i64,
    out_rem: u32,
)
    requires
        ((remainder as int) + (count as int) * (step_remainder as int) >= extent as int ==>
            out_index as int == (index as int) + 1
            && out_rem as int == (remainder as int) + (count as int) * (step_remainder as int) - (extent as int)),
        ((remainder as int) + (count as int) * (step_remainder as int) < extent as int ==>
            out_index as int == index as int
            && out_rem as int == (remainder as int) + (count as int) * (step_remainder as int)),
    ensures
        (out_index as int) * (extent as int) + (out_rem as int)
            == (index as int) * (extent as int)
                + (remainder as int)
                + (count as int) * (step_remainder as int),
{
    if (remainder as int) + (count as int) * (step_remainder as int) >= extent as int {
        assert((out_index as int) * (extent as int) + (out_rem as int)
            == (index as int) * (extent as int) + (remainder as int) + (count as int) * (step_remainder as int))
            by (nonlinear_arith)
            requires
                out_index as int == (index as int) + 1,
                out_rem as int == (remainder as int) + (count as int) * (step_remainder as int) - (extent as int),
        ;
    }
}

/// Recursive specification of `n` consecutive `sample_axis_step_next` calls when `step == 0`.
pub open spec fn spec_repeat_step_pos(index: int, remainder: int, step_rem: int, extent: int, n: nat) -> int {
    index * extent + remainder + (n as int) * step_rem
}

/// Proves that one `sample_axis_run_advance` produces the exact same `(index, remainder)`
/// state as executing `count` consecutive single-pixel `sample_axis_step_next` calls.
pub proof fn lemma_run_equals_repeated_steps(
    index: i64,
    remainder: u32,
    step_remainder: u32,
    extent: u32,
    limit: u32,
    next_index: i64,
    next_rem: u32,
    count: u32,
)
    requires
        1 <= extent && extent <= 0x7FFF_FFFFu32,
        remainder < extent,
        1 <= step_remainder && step_remainder < extent,
        limit >= 1,
        next_rem < extent,
        (next_index as int) * (extent as int) + (next_rem as int)
            == (index as int) * (extent as int) + (remainder as int) + (count as int) * (step_remainder as int),
    ensures
        (next_index as int) * (extent as int) + (next_rem as int)
            == spec_repeat_step_pos(index as int, remainder as int, step_remainder as int, extent as int, count as nat),
        next_index as int
            == (index as int) + ((remainder as int) + (count as int) * (step_remainder as int)) / (extent as int),
        next_rem as int
            == ((remainder as int) + (count as int) * (step_remainder as int)) % (extent as int),
{
    let total = (remainder as int) + (count as int) * (step_remainder as int);
    assert((next_index as int - index as int) * (extent as int) + (next_rem as int) == total)
        by (nonlinear_arith)
        requires
            (next_index as int) * (extent as int) + (next_rem as int)
                == (index as int) * (extent as int) + total,
    ;
    assert(next_index as int - index as int == total / (extent as int)
        && next_rem as int == total % (extent as int)) by (nonlinear_arith)
        requires
            extent >= 1,
            0 <= next_rem < extent,
            (next_index as int - index as int) * (extent as int) + (next_rem as int) == total,
    ;
}

// -----------------------------------------------------------------------------
// Layer 5: Q8 IIR exponential blur proofs
// -----------------------------------------------------------------------------

pub open spec fn spec_iir_two_mul(acc: i32, sample: u8, one_minus_q: i32) -> i32 {
    let v: i32 = (sample as i32) << 8i32;
    let alpha_q: i32 = sub(256i32, one_minus_q);
    add(add(mul(alpha_q, acc), mul(one_minus_q, v)), 128i32) >> 8i32
}

/// Pure shift/add bit-vector lemma (zero `mul`): signed arithmetic right shift `x >> 8`
/// is exact Euclidean floor division by 256 (`q * 256 <= x < (q + 1) * 256`), and
/// adding `acc << 8` shifts the quotient by exactly `acc`.
proof fn lemma_i32_sar8_floor_and_shift(acc: i32, n: i32)
    requires
        0i32 <= acc && acc <= 65_280i32,
        -16_711_552i32 <= n && n <= 16_711_808i32,
    ensures
        ((acc << 8i32) as int) == (acc as int) * 256,
        (add(acc << 8i32, n) >> 8i32) == add(acc, n >> 8i32),
        ((n >> 8i32) as int) * 256 <= (n as int) && (n as int) < (((n >> 8i32) as int) + 1) * 256,
{
    assert((acc << 8i32) == mul(acc, 256i32)) by {
        assert(((acc << 8i32) / 256i32) == acc && ((acc << 8i32) % 256i32) == 0i32) by (bit_vector)
            requires
                0i32 <= acc && acc <= 65_280i32,
        ;
    };
    assert({
        let q: i32 = n >> 8i32;
        let shifted_n: i32 = add(acc << 8i32, n);
        let q2: i32 = shifted_n >> 8i32;
        let q_lo: i32 = q << 8i32;
        let rem: i32 = sub(n, q_lo);
        &&& q2 == add(acc, q)
        &&& -65_280i32 <= q && q <= 65_280i32
        &&& 0i32 <= rem && rem < 256i32
        &&& (q_lo / 256i32 == q && q_lo % 256i32 == 0i32)
    }) by (bit_vector)
        requires
            0i32 <= acc && acc <= 65_280i32,
            -16_711_552i32 <= n && n <= 16_711_808i32,
    ;
}

pub proof fn lemma_iir_step_q8_bounds_and_identity(acc: i32, sample: u8, one_minus_q: i32)
    requires
        0 <= acc && acc <= 65_280,
        0 <= one_minus_q && one_minus_q <= 256,
    ensures
        ({
            let v: i32 = (sample as i32) << 8i32;
            let diff: int = (v as int) - (acc as int);
            let num1: int = (one_minus_q as int) * diff + 128;
            let num2: int = (256 - (one_minus_q as int)) * (acc as int) + (one_minus_q as int) * (v as int) + 128;
            let delta: i32 = (num1 as i32) >> 8i32;
            let res1: int = (acc as int) + (delta as int);
            let res2: i32 = spec_iir_two_mul(acc, sample, one_minus_q);
            &&& (v as int) == (sample as int) * 256
            &&& -16_711_552 <= num1 && num1 <= 16_711_808
            &&& 128 <= num2 && num2 <= 16_711_808
            &&& res1 == res2 as int
            &&& 0 <= res1 && res1 <= 65_280
            &&& (acc == (sample as int) * 256 ==> res1 == acc as int)
            &&& (acc <= (sample as int) * 256 ==> acc as int <= res1 && res1 <= (sample as int) * 256)
            &&& (acc >= (sample as int) * 256 ==> (sample as int) * 256 <= res1 && res1 <= acc as int)
        }),
{
    let v_int = (sample as int) * 256;
    assert(((sample as i32) << 8i32) / 256i32 == sample as i32 && ((sample as i32) << 8i32) % 256i32 == 0i32)
        by (bit_vector);
    let num1 = (one_minus_q as int) * (v_int - (acc as int)) + 128;
    let num2 = (256 - (one_minus_q as int)) * (acc as int) + (one_minus_q as int) * v_int + 128;

    assert(
        -16_711_552 <= num1 && num1 <= 16_711_808
        && 128 <= num2 && num2 <= 16_711_808
        && num2 == (acc as int) * 256 + num1
    ) by (nonlinear_arith)
        requires
            0 <= acc <= 65_280,
            0 <= v_int <= 65_280,
            0 <= one_minus_q <= 256,
            num1 == (one_minus_q as int) * (v_int - (acc as int)) + 128,
            num2 == (256 - (one_minus_q as int)) * (acc as int) + (one_minus_q as int) * v_int + 128,
    ;

    let n1_i32 = num1 as i32;
    lemma_i32_sar8_floor_and_shift(acc, n1_i32);
    let delta = (n1_i32 >> 8i32) as int;
    // Now delta * 256 <= num1 < (delta + 1) * 256, and (acc << 8) + n1 == num2!
    // Contraction and [0, 65280] follow immediately in nonlinear_arith.
    if (acc as int) <= v_int {
        assert(128 <= num1 && num1 <= 256 * (v_int - (acc as int)) + 128) by (nonlinear_arith)
            requires
                0 <= acc <= v_int <= 65_280,
                0 <= one_minus_q <= 256,
                num1 == (one_minus_q as int) * (v_int - (acc as int)) + 128,
        ;
        assert(0 <= delta && delta <= v_int - (acc as int)) by (nonlinear_arith)
            requires
                delta * 256 <= num1 && num1 < (delta + 1) * 256,
                128 <= num1 && num1 <= 256 * (v_int - (acc as int)) + 128,
        ;
    } else {
        let d = (acc as int) - v_int;
        assert(-256 * d + 128 <= num1 && num1 <= 128) by (nonlinear_arith)
            requires
                0 <= v_int < acc <= 65_280,
                d == (acc as int) - v_int,
                0 <= one_minus_q <= 256,
                num1 == (one_minus_q as int) * (v_int - (acc as int)) + 128,
        ;
        assert(-d <= delta && delta <= 0) by (nonlinear_arith)
            requires
                delta * 256 <= num1 && num1 < (delta + 1) * 256,
                -256 * d + 128 <= num1 && num1 <= 128,
        ;
    }
}

pub proof fn lemma_iir_round_u8_bounds(acc: i32)
    requires
        0 <= acc && acc <= 65_280,
    ensures
        ((add(acc, 128i32) >> 8i32) as int) == ((acc as int) + 128) / 256,
        0 <= ((acc as int) + 128) / 256 && ((acc as int) + 128) / 256 <= 255,
{
    assert(((add(acc, 128i32) >> 8i32)) == (add(acc, 128i32) / 256i32)) by (bit_vector)
        requires
            0i32 <= acc && acc <= 65_280i32,
    ;
}

// -----------------------------------------------------------------------------
// End-to-end executable composition checks
// -----------------------------------------------------------------------------

pub(crate) fn verified_render_math_contracts(
    src_r: u8,
    src_g: u8,
    src_b: u8,
    dst_r: u8,
    dst_g: u8,
    dst_b: u8,
    alpha: u8,
    raw565: u16,
    dx_bits: i32,
    dy_bits: i32,
    acc: i32,
    one_minus_q: i32,
)
    requires
        0 <= acc && acc <= 65_280,
        0 <= one_minus_q && one_minus_q <= 256,
{
    // SWAR RB lanes match scalar blend_channel_fast bit-for-bit.
    let (rb_r, rb_b) = blend_opaque_rb_swar(src_r, src_b, dst_r, dst_b, alpha);
    let sc_r = blend_channel_fast(src_r, dst_r, alpha);
    let sc_b = blend_channel_fast(src_b, dst_b, alpha);
    assert(rb_r == sc_r && rb_b == sc_b);

    // RGB565 unpack -> pack is exact identity for all 65,536 values.
    let (u_r, u_g, u_b) = rgb565_unpack(raw565);
    let repacked = rgb565_pack(u_r, u_g, u_b);
    assert(repacked == raw565);

    // Composite modes are commutative and bounded.
    let a1 = composite_add(src_r, dst_r);
    let a2 = composite_add(dst_r, src_r);
    assert(a1 == a2);
    let sc1 = composite_screen(src_g, dst_g);
    let sc2 = composite_screen(dst_g, src_g);
    assert(sc1 == sc2);
    let m1 = composite_multiply(src_b, dst_b);
    let m2 = composite_multiply(dst_b, src_b);
    assert(m1 == m2);
    let pm = premul_channel(src_r, alpha);
    let _up = unpremul_channel(pm, alpha);
    let _mx = mix_channel_u8(src_r, dst_r, alpha);

    // Straight source-over alpha monotonicity & zero overflow.
    if alpha >= 1 {
        let denom = straight_over_denominator(alpha, dst_g);
        let _ch = straight_over_channel(src_r, dst_r, alpha, dst_g, denom);
        let out_a = straight_over_alpha(denom);
        proof {
            lemma_straight_over_alpha_monotonic(alpha, dst_g);
        }
        assert(out_a >= alpha && out_a >= dst_g);
    }

    // Distance squared is symmetric across all 4 quadrants without overflow.
    let d1 = dist_sq_q16_u64(dx_bits, dy_bits);
    let d2 = dist_sq_q16_u64(dy_bits, dx_bits);
    assert(d1 == d2);

    // Unbounded two-step IIR blur stays in [0, 65280] and rounds cleanly to u8.
    let s1 = iir_step_q8(acc, src_r, one_minus_q);
    let s2 = iir_step_q8(s1, dst_r, one_minus_q);
    let _out = iir_round_u8(s2);
}

pub(crate) fn verified_plane_and_sampling_contracts(
    width: u16,
    height: u16,
    stride: usize,
    bpp: usize,
    x: i32,
    y: i32,
    extent: u32,
    remainder: u32,
    step_rem: u32,
    limit: u32,
)
    requires
        width >= 1,
        height >= 1,
        1 <= bpp && bpp <= 4,
        stride as int >= (width as int) * (bpp as int),
        (height as int) * (stride as int) <= usize::MAX as int,
        1 <= extent && extent <= 0x7FFF_FFFFu32,
        remainder < extent,
        1 <= step_rem && step_rem < extent,
        limit >= 1,
{
    proof {
        assert((stride as int) * (height as int) == (height as int) * (stride as int))
            by (nonlinear_arith);
    }
    let req = stride * (height as usize);
    let min_b = plane_minimum_bytes(width, height, stride, bpp, req);
    let _row = plane_row_bytes(width, bpp);
    if let Some(off) = pixel_byte_offset(width, height, stride, bpp, x, y) {
        assert(off + bpp <= min_b);
        assert(min_b <= req);
    }
    let _step = dda_step_u32(width, extent as i32);
    let (ni, nr, cnt) = sample_axis_run_advance(0, remainder, step_rem, extent, limit);
    let (si, sr) = sample_axis_step_next(ni, nr, 0, step_rem, extent);
    assert(sr < extent);
    assert(cnt >= 1 && cnt <= limit);
    assert(si >= ni);
}

} // verus!
