use super::{
    AlphaMode, COV4_A5, ColorFormat, blend_565_pixel, blend_565_pixel_fast, blend_565_span_fast,
    blend_565_u16_fast_a5, blend_straight_source_over, pack_565, pixel_offset,
};
use crate::render::command::CompositeMode;
use crate::render::scratch::{PlaneLayout, PlaneRequirements};
use crate::render::texture::{Region, TexturePixels, TexturePixelsMut};
use crate::types::Color;

fn any_format() -> ColorFormat {
    match kani::any::<u8>() % 5 {
        0 => ColorFormat::RGB565,
        1 => ColorFormat::RGB565Swapped,
        2 => ColorFormat::RGB888,
        3 => ColorFormat::RGBA8888,
        _ => ColorFormat::BGRA8888,
    }
}

fn any_color() -> Color {
    Color::rgba(kani::any(), kani::any(), kani::any(), kani::any())
}

#[kani::proof]
fn proof_write_read_pixel_roundtrip_and_surrounding_bytes() {
    let format = any_format();
    let color = any_color();
    let bpp = format.bytes_per_pixel();
    let sentinel: u8 = kani::any();
    let mut buf = [sentinel; 8];
    let off = 2usize;

    format.write_pixel(&mut buf, off, &color);

    assert_eq!(buf[0], sentinel);
    assert_eq!(buf[1], sentinel);
    for i in 0..8usize {
        if i >= off + bpp {
            assert_eq!(buf[i], sentinel);
        }
    }

    let packed = format.pack(&color).to_le_bytes();
    for i in 0..4usize {
        if i < bpp {
            assert_eq!(buf[off + i], packed[i]);
        }
    }

    let read = format.read_pixel(&buf, off);
    match format {
        ColorFormat::RGBA8888 | ColorFormat::BGRA8888 => {
            assert_eq!(read, color);
        }
        ColorFormat::RGB888 => {
            assert_eq!(read, Color::rgb(color.r, color.g, color.b));
        }
        ColorFormat::RGB565 | ColorFormat::RGB565Swapped => {
            assert_eq!(read.a, 255);
            assert_eq!(format.pack(&read), format.pack(&color));
            let pair = pack_565(&color, format == ColorFormat::RGB565Swapped);
            assert_eq!(buf[off], pair[0]);
            assert_eq!(buf[off + 1], pair[1]);
        }
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_blend_solid_span_matches_scalar_blend_pixel_all_formats() {
    let format = any_format();
    let color = any_color();
    let alpha: u8 = match kani::any::<u8>() % 5 {
        0 => 0,
        1 => 1,
        2 => 128,
        3 => 254,
        _ => 255,
    };
    let bpp = format.bytes_per_pixel();
    let tail: usize = kani::any();
    kani::assume(tail < bpp);
    let len = bpp + tail;

    let mut actual: [u8; 7] = kani::any();
    let mut expected = actual;

    format.blend_solid_span(&mut actual[..len], &color, alpha, AlphaMode::Opaque);
    format.blend_pixel(&mut expected[..len], 0, &color, alpha, AlphaMode::Opaque);

    let check_i: usize = kani::any();
    kani::assume(check_i < 7);
    assert_eq!(actual[check_i], expected[check_i]);
}

#[kani::proof]
fn proof_blend_565_pixel_matches_blend_pixel_both_endiannesses() {
    let swapped: bool = kani::any();
    let format = if swapped {
        ColorFormat::RGB565Swapped
    } else {
        ColorFormat::RGB565
    };
    let color = any_color();
    let alpha: u8 = kani::any();
    kani::assume(alpha > 0);
    let mut actual: [u8; 2] = kani::any();
    let mut expected = actual;

    blend_565_pixel(&mut actual, &color, alpha, swapped);
    format.blend_pixel(&mut expected, 0, &color, alpha, AlphaMode::Opaque);
    assert_eq!(actual[0], expected[0]);
    assert_eq!(actual[1], expected[1]);
}

#[kani::proof]
fn proof_composite_modes_all_seven_invariants() {
    let sc: u8 = kani::any();
    let dc: u8 = kani::any();
    let mode = match kani::any::<u8>() % 7 {
        0 => CompositeMode::SourceOver,
        1 => CompositeMode::Add,
        2 => CompositeMode::Screen,
        3 => CompositeMode::Multiply,
        4 => CompositeMode::Darken,
        5 => CompositeMode::Lighten,
        _ => CompositeMode::Difference,
    };
    let c = mode.blend_channel(sc, dc);
    match mode {
        CompositeMode::SourceOver => {
            assert_eq!(c, sc);
        }
        CompositeMode::Add => {
            assert!(c >= sc && c >= dc);
        }
        CompositeMode::Screen => {
            assert!(c >= sc && c >= dc);
        }
        CompositeMode::Multiply => {
            assert!(c <= sc && c <= dc);
        }
        CompositeMode::Darken => {
            assert_eq!(c, sc.min(dc));
        }
        CompositeMode::Lighten => {
            assert_eq!(c, sc.max(dc));
        }
        CompositeMode::Difference => {
            assert_eq!(c == 0, sc == dc);
        }
    }
}

#[kani::proof]
fn proof_straight_source_over_endpoints_and_monotonicity() {
    let sc: u8 = kani::any();
    let dc: u8 = kani::any();
    let alpha: u8 = match kani::any::<u8>() % 5 {
        0 => 0,
        1 => 1,
        2 => 128,
        3 => 254,
        _ => 255,
    };
    let dst_a: u8 = match kani::any::<u8>() % 4 {
        0 => 0,
        1 => 1,
        2 => 128,
        _ => 255,
    };
    let src = Color::rgba(sc, sc, sc, alpha);
    let dst = Color::rgba(dc, dc, dc, dst_a);

    let out = blend_straight_source_over(&src, &dst, alpha);
    if alpha == 0 {
        assert_eq!(out, dst);
    } else if alpha == 255 {
        assert_eq!(out, Color { a: 255, ..src });
    } else {
        assert!(out.a >= alpha && out.a >= dst.a);
        assert_eq!(out.r, out.g);
        assert_eq!(out.r, out.b);
        if dst.a == 0 {
            assert_eq!(out.r, src.r);
            assert_eq!(out.a, alpha);
        }
    }
}

#[kani::proof]
fn proof_texture_pixels_mut_oob_and_padding_safe() {
    let format = any_format();
    let bpp = format.bytes_per_pixel();
    let w: u16 = 2;
    let h: u16 = 2;
    let pad = 2usize;
    let stride = usize::from(w) * bpp + pad;
    let layout = PlaneLayout::new(w, h, format, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = layout.minimum_bytes();

    let qx: i32 = kani::any();
    let qy: i32 = kani::any();
    match pixel_offset(w, h, stride, format, qx, qy) {
        Some(off) => {
            assert!(qx >= 0 && qx < i32::from(w) && qy >= 0 && qy < i32::from(h));
            assert!(off + bpp <= min_bytes);
        }
        None => {
            assert!(qx < 0 || qy < 0 || qx >= i32::from(w) || qy >= i32::from(h));
        }
    }

    let sentinel = 0xA5u8;
    let mut dst_buf = [sentinel; 2 * 10];
    let color = any_color();
    let op: u8 = kani::any::<u8>() % 4;
    let alpha: u8 = if kani::any() { 128 } else { 255 };
    {
        let mut px =
            TexturePixelsMut::direct_for_kani(&mut dst_buf[..min_bytes], layout, AlphaMode::Opaque);
        match op {
            0 => {
                let _ = px.get_pixel(qx, qy);
            }
            1 => px.set_pixel(qx, qy, &color),
            2 => px.blend_pixel_int(qx, qy, &color, alpha),
            _ => {
                let mode = match kani::any::<u8>() % 7 {
                    0 => CompositeMode::SourceOver,
                    1 => CompositeMode::Add,
                    2 => CompositeMode::Screen,
                    3 => CompositeMode::Multiply,
                    4 => CompositeMode::Darken,
                    5 => CompositeMode::Lighten,
                    _ => CompositeMode::Difference,
                };
                px.composite_pixel_int(qx, qy, &color, alpha, mode);
            }
        }
    }
    let pad_start = usize::from(w) * bpp;
    assert_eq!(dst_buf[pad_start], sentinel);
    assert_eq!(dst_buf[pad_start + 1], sentinel);
    if qx < 0 || qy < 0 || qx >= i32::from(w) || qy >= i32::from(h) {
        for i in 0..20usize {
            assert_eq!(dst_buf[i], sentinel);
        }
    }
}

const fn format_from_tag(tag: u8) -> ColorFormat {
    match tag {
        0 => ColorFormat::RGBA8888,
        1 => ColorFormat::RGB565,
        _ => ColorFormat::RGB565Swapped,
    }
}

fn verify_copy_region_pair<const DST_TAG: u8, const SRC_TAG: u8>() {
    let dst_format = format_from_tag(DST_TAG);
    let src_format = format_from_tag(SRC_TAG);
    let bpp = dst_format.bytes_per_pixel();
    let pad = 2usize;
    let stride = bpp + pad;
    let dst_layout = PlaneLayout::new(1, 2, dst_format, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = dst_layout.minimum_bytes();
    let sentinel = 0xA5u8;
    let mut dst_buf = [sentinel; 2 * 6];

    let src_layout = PlaneLayout::packed(1, 1, src_format).unwrap();
    let src_buf = [0x3Cu8; 4];
    let src_px = TexturePixels::direct_for_kani(&src_buf[..src_layout.minimum_bytes()], src_layout);

    let rx: u8 = kani::any();
    let ry: u8 = kani::any();
    let rw: u8 = kani::any();
    let rh: u8 = kani::any();
    kani::assume(rx <= 2 && ry <= 1 && rw <= 2 && rh <= 2);
    let dx: u16 = kani::any();
    let dy: u16 = kani::any();
    kani::assume(dx <= 2 && dy <= 2);

    if let Ok(region) = Region::new(u32::from(rx), u32::from(ry), u32::from(rw), u32::from(rh)) {
        let mut px = TexturePixelsMut::direct_for_kani(
            &mut dst_buf[..min_bytes],
            dst_layout,
            AlphaMode::Opaque,
        );
        let res = px.copy_region_from(&src_px, region, [dx, dy]);
        let in_bounds = u32::from(rx) + u32::from(rw) <= 1
            && u32::from(ry) + u32::from(rh) <= 1
            && u32::from(dx) + u32::from(rw) <= 1
            && u32::from(dy) + u32::from(rh) <= 2;
        assert_eq!(res.is_ok(), in_bounds);
    }
    assert_eq!(dst_buf[bpp], sentinel);
    assert_eq!(dst_buf[bpp + 1], sentinel);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_texture_copy_region_from_bounds_and_padding_safe() {
    // Monomorphize format pairs so CBMC prunes dead format-conversion arms
    // statically instead of unwinding all 25 format combinations.
    match kani::any::<u8>() % 5 {
        0 => verify_copy_region_pair::<0, 0>(),
        1 => verify_copy_region_pair::<1, 0>(),
        2 => verify_copy_region_pair::<2, 0>(),
        3 => verify_copy_region_pair::<1, 1>(),
        _ => verify_copy_region_pair::<2, 2>(),
    }
}

#[inline]
fn assert_within_one_of_floor_div(actual: u32, num: u32, den: u32) {
    // Equivalent to `actual.abs_diff(num / den) <= 1` without a SAT divider circuit:
    // `q = floor(num / den)` satisfies `den * q <= num < den * (q + 1)`, so
    // `q - 1 <= actual <= q + 1` iff `(actual == 0 || den * (actual - 1) <= num) && num < den * (actual + 2)`.
    if actual > 0 {
        assert!(den * (actual - 1) <= num);
    }
    assert!(num < den * (actual + 2));
}

#[kani::proof]
fn proof_blend_565_fast_invariants_and_exact_bounds() {
    let dst_le: u16 = kani::any();
    let src_le: u16 = kani::any();
    let alpha: u8 = kani::any();
    let a5 = (u32::from(alpha) + 4) >> 3;

    // Endpoints and identity.
    assert_eq!(blend_565_u16_fast_a5(dst_le, src_le, 0), dst_le);
    assert_eq!(blend_565_u16_fast_a5(dst_le, src_le, 32), src_le);
    assert_eq!(blend_565_u16_fast_a5(dst_le, dst_le, a5), dst_le);

    let out = blend_565_u16_fast_a5(dst_le, src_le, a5);
    let (dr, dg, db) = (
        u32::from((dst_le >> 11) & 0x1F),
        u32::from((dst_le >> 5) & 0x3F),
        u32::from(dst_le & 0x1F),
    );
    let (sr, sg, sb) = (
        u32::from((src_le >> 11) & 0x1F),
        u32::from((src_le >> 5) & 0x3F),
        u32::from(src_le & 0x1F),
    );
    let (or, og, ob) = (
        u32::from((out >> 11) & 0x1F),
        u32::from((out >> 5) & 0x3F),
        u32::from(out & 0x1F),
    );

    // 1. Exact 565-domain rounded reference: <= 1 LSB across all 3 channels.
    let a = u32::from(alpha);
    let inv = 255 - a;
    assert_within_one_of_floor_div(or, sr * a + dr * inv + 127, 255);
    assert_within_one_of_floor_div(og, sg * a + dg * inv + 127, 255);
    assert_within_one_of_floor_div(ob, sb * a + db * inv + 127, 255);

    // 2. Monotonicity between two alpha steps.
    let a5_hi: u32 = kani::any();
    kani::assume(a5_hi >= a5 && a5_hi <= 32);
    let out_hi = blend_565_u16_fast_a5(dst_le, src_le, a5_hi);
    let (or_hi, og_hi, ob_hi) = (
        u32::from((out_hi >> 11) & 0x1F),
        u32::from((out_hi >> 5) & 0x3F),
        u32::from(out_hi & 0x1F),
    );
    if sr >= dr {
        assert!(or <= or_hi && or_hi <= sr);
    } else {
        assert!(sr <= or_hi && or_hi <= or);
    }
    if sg >= dg {
        assert!(og <= og_hi && og_hi <= sg);
    } else {
        assert!(sg <= og_hi && og_hi <= og);
    }
    if sb >= db {
        assert!(ob <= ob_hi && ob_hi <= sb);
    } else {
        assert!(sb <= ob_hi && ob_hi <= ob);
    }
}

#[kani::proof]
fn proof_blend_565_fast_matches_8bit_error_bounds() {
    let dst_le: u16 = kani::any();
    let src_le: u16 = kani::any();
    let alpha: u8 = kani::any();
    let a5 = (u32::from(alpha) + 4) >> 3;

    let out = blend_565_u16_fast_a5(dst_le, src_le, a5);
    let (or, og, ob) = (
        u32::from((out >> 11) & 0x1F),
        u32::from((out >> 5) & 0x3F),
        u32::from(out & 0x1F),
    );

    // 8-bit truncating blend_565_pixel bound: R,B <= 1 LSB, G <= 2 LSB.
    let (sr8, sg8, sb8) = crate::render::math::rgb565_unpack(src_le);
    let mut ref_px = dst_le.to_le_bytes();
    blend_565_pixel(&mut ref_px, &Color::rgb(sr8, sg8, sb8), alpha, false);
    let ref_le = u16::from_le_bytes(ref_px);
    let (rr, rg, rb) = (
        u32::from((ref_le >> 11) & 0x1F),
        u32::from((ref_le >> 5) & 0x3F),
        u32::from(ref_le & 0x1F),
    );
    assert!(or.abs_diff(rr) <= 1);
    assert!(og.abs_diff(rg) <= 2);
    assert!(ob.abs_diff(rb) <= 1);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_blend_565_span_fast_and_cov4_table_exact() {
    let swapped: bool = kani::any();
    let color = any_color();
    let alpha: u8 = kani::any();
    let mut span_buf: [u8; 4] = kani::any();
    let mut pixel_buf = span_buf;

    blend_565_span_fast(&mut span_buf, &color, alpha, swapped);
    blend_565_pixel_fast(&mut pixel_buf[0..2], &color, alpha, swapped);
    blend_565_pixel_fast(&mut pixel_buf[2..4], &color, alpha, swapped);
    assert_eq!(span_buf[0], pixel_buf[0]);
    assert_eq!(span_buf[1], pixel_buf[1]);
    assert_eq!(span_buf[2], pixel_buf[2]);
    assert_eq!(span_buf[3], pixel_buf[3]);

    let n: usize = kani::any();
    kani::assume(n < 16);
    assert_eq!(COV4_A5[n], ((n as u32) * 17 + 4) >> 3);
    let dst_le: u16 = kani::any();
    let src_le: u16 = kani::any();
    let out = blend_565_u16_fast_a5(dst_le, src_le, COV4_A5[n]);
    let n32 = n as u32;
    let inv15 = 15 - n32;
    assert_within_one_of_floor_div(
        u32::from((out >> 11) & 0x1F),
        u32::from((src_le >> 11) & 0x1F) * n32 + u32::from((dst_le >> 11) & 0x1F) * inv15 + 7,
        15,
    );
    assert_within_one_of_floor_div(
        u32::from((out >> 5) & 0x3F),
        u32::from((src_le >> 5) & 0x3F) * n32 + u32::from((dst_le >> 5) & 0x3F) * inv15 + 7,
        15,
    );
    assert_within_one_of_floor_div(
        u32::from(out & 0x1F),
        u32::from(src_le & 0x1F) * n32 + u32::from(dst_le & 0x1F) * inv15 + 7,
        15,
    );
}
