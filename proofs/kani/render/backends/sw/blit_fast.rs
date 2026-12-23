use super::{blit_1to1_fast, blit_2to2_fast, blit_composite_dda, blit_dda, blit_generic_slow};
use crate::render::command::CompositeMode;
use crate::render::scratch::{PlaneLayout, PlaneRequirements};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixels, TexturePixelsMut};
use crate::types::Fixed;

const fn fast_format_from_tag(tag: u8) -> ColorFormat {
    match tag {
        0 => ColorFormat::RGBA8888,
        1 => ColorFormat::RGB565,
        _ => ColorFormat::RGB565Swapped,
    }
}

fn any_extreme_coord() -> i32 {
    match kani::any::<u8>() % 6 {
        0 => i32::MIN,
        1 => -100,
        2 => -1,
        3 => 0,
        4 => 1,
        _ => i32::MAX,
    }
}

fn verify_blit_1to1_for_format<const FMT: u8>() {
    let dst_fmt = fast_format_from_tag(FMT);
    let src_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let alpha = match kani::any::<u8>() % 3 {
        0 => 0,
        1 => 128,
        _ => 255,
    };
    let src_bytes = [0xB4u8, 0x7A, 0x31, alpha];
    let src_px = TexturePixels::direct_for_kani(&src_bytes, src_layout);

    let dst_bpp = dst_fmt.bytes_per_pixel();
    let pad = 2usize;
    let dst_stride = dst_bpp + pad;
    let dst_layout = PlaneLayout::new(1, 2, dst_fmt, dst_stride, PlaneRequirements::CPU).unwrap();
    let dst_min = dst_layout.minimum_bytes();
    let sentinel = 0x6Bu8;
    let mut actual_buf = [sentinel; 2 * 6];
    let mut expected_buf = actual_buf;

    let sx0: i8 = kani::any();
    let sy0: i8 = kani::any();
    let dx0: i8 = kani::any();
    let dy0: i8 = kani::any();
    let cx0: i8 = kani::any();
    let cy0: i8 = kani::any();
    let cx1: i8 = kani::any();
    let cy1: i8 = kani::any();
    kani::assume((-1..=1).contains(&sx0) && (-1..=1).contains(&sy0));
    kani::assume((-1..=1).contains(&dx0) && (-1..=1).contains(&dy0));
    kani::assume((-1..=1).contains(&cx0) && (-1..=1).contains(&cy0));
    kani::assume((0..=2).contains(&cx1) && (0..=2).contains(&cy1));

    {
        let mut actual_px = TexturePixelsMut::direct_for_kani(
            &mut actual_buf[..dst_min],
            dst_layout,
            AlphaMode::Opaque,
        );
        let mut expected_px = TexturePixelsMut::direct_for_kani(
            &mut expected_buf[..dst_min],
            dst_layout,
            AlphaMode::Opaque,
        );
        blit_1to1_fast(
            &mut actual_px,
            &src_px,
            i32::from(sx0),
            i32::from(sy0),
            1,
            1,
            i32::from(dx0),
            i32::from(dy0),
            i32::from(cx0),
            i32::from(cy0),
            i32::from(cx1),
            i32::from(cy1),
        );
        blit_generic_slow(
            &mut expected_px,
            &src_px,
            i32::from(sx0),
            i32::from(sy0),
            1,
            1,
            i32::from(dx0),
            i32::from(dy0),
            1,
            1,
            i32::from(cx0),
            i32::from(cy0),
            i32::from(cx1),
            i32::from(cy1),
            255,
        );
    }

    let check_i: usize = kani::any();
    kani::assume(check_i < dst_min);
    assert_eq!(actual_buf[check_i], expected_buf[check_i]);
    assert_eq!(actual_buf[dst_bpp], sentinel);
    assert_eq!(actual_buf[dst_bpp + 1], sentinel);
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_blit_1to1_fast_matches_generic_and_clamps_oob() {
    match kani::any::<u8>() % 3 {
        0 => verify_blit_1to1_for_format::<0>(),
        1 => verify_blit_1to1_for_format::<1>(),
        _ => verify_blit_1to1_for_format::<2>(),
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_blit_2to2_fast_clamps_oob_and_odd_clips_safely() {
    let dst_fmt = ColorFormat::RGB565;
    let src_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let src_bytes = [0xB4u8, 0x7A, 0x31, 255];
    let src_px = TexturePixels::direct_for_kani(&src_bytes, src_layout);

    let dst_layout = PlaneLayout::packed(2, 2, dst_fmt).unwrap();
    let mut dst_bytes = [0x33u8; 2 * 2 * 2];
    let mut dst_px =
        TexturePixelsMut::direct_for_kani(&mut dst_bytes, dst_layout, AlphaMode::Opaque);

    let sx0: i8 = kani::any();
    let sy0: i8 = kani::any();
    let dx0: i8 = kani::any();
    let dy0: i8 = kani::any();
    let cx0: i8 = kani::any();
    let cy0: i8 = kani::any();
    let cx1: i8 = kani::any();
    let cy1: i8 = kani::any();
    kani::assume((-1..=1).contains(&sx0) && (-1..=1).contains(&sy0));
    kani::assume((-1..=1).contains(&dx0) && (-1..=1).contains(&dy0));
    kani::assume((-1..=2).contains(&cx0) && (-1..=2).contains(&cy0));
    kani::assume((0..=3).contains(&cx1) && (0..=3).contains(&cy1));

    blit_2to2_fast(
        &mut dst_px,
        &src_px,
        i32::from(sx0),
        i32::from(sy0),
        1,
        1,
        i32::from(dx0),
        i32::from(dy0),
        i32::from(cx0),
        i32::from(cy0),
        i32::from(cx1),
        i32::from(cy1),
    );
}

fn verify_blit_2to2_translucent<const FMT: u8>() {
    let dst_fmt = fast_format_from_tag(FMT);
    let src_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let src_bytes = [0xB4u8, 0x7A, 0x31, 128];
    let src_px = TexturePixels::direct_for_kani(&src_bytes, src_layout);

    let dst_layout = PlaneLayout::packed(2, 2, dst_fmt).unwrap();
    let min_bytes = dst_layout.minimum_bytes();
    let mut actual_buf = [0x33u8; 2 * 2 * 4];
    let mut expected_buf = actual_buf;
    {
        let mut actual_px = TexturePixelsMut::direct_for_kani(
            &mut actual_buf[..min_bytes],
            dst_layout,
            AlphaMode::Opaque,
        );
        let mut expected_px = TexturePixelsMut::direct_for_kani(
            &mut expected_buf[..min_bytes],
            dst_layout,
            AlphaMode::Opaque,
        );
        blit_2to2_fast(&mut actual_px, &src_px, 0, 0, 1, 1, 0, 0, 0, 0, 2, 2);
        blit_generic_slow(
            &mut expected_px,
            &src_px,
            0,
            0,
            1,
            1,
            0,
            0,
            2,
            2,
            0,
            0,
            2,
            2,
            255,
        );
    }
    let check_i: usize = kani::any();
    kani::assume(check_i < min_bytes);
    assert_eq!(actual_buf[check_i], expected_buf[check_i]);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_blit_2to2_fast_translucent_aligned_matches_generic() {
    match kani::any::<u8>() % 3 {
        0 => verify_blit_2to2_translucent::<0>(),
        1 => verify_blit_2to2_translucent::<1>(),
        _ => verify_blit_2to2_translucent::<2>(),
    }
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_blit_dda_zero_panic_extreme_clips_and_masks() {
    let src_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let alpha = match kani::any::<u8>() % 3 {
        0 => 0,
        1 => 128,
        _ => 255,
    };
    let src_bytes = [0xB4u8, 0x7A, 0x31, alpha];
    let src_px = TexturePixels::direct_for_kani(&src_bytes, src_layout);

    let dst_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let mut dst_bytes = [0x17u8; 4];
    let mut dst_px =
        TexturePixelsMut::direct_for_kani(&mut dst_bytes, dst_layout, AlphaMode::Opaque);

    let dx0 = any_extreme_coord();
    let dy0 = any_extreme_coord();
    let dw: i32 = match kani::any::<u8>() % 4 {
        0 => -2,
        1 => 0,
        2 => 1,
        _ => 2,
    };
    let dh: i32 = match kani::any::<u8>() % 4 {
        0 => -2,
        1 => 0,
        2 => 1,
        _ => 2,
    };
    let cx0: i32 = kani::any();
    let cy0: i32 = kani::any();
    let cx1: i32 = kani::any();
    let cy1: i32 = kani::any();
    let opa: u8 = match kani::any::<u8>() % 3 {
        0 => 0,
        1 => 128,
        _ => 255,
    };
    let full_mask: [u8; 1] = [128];
    let empty_mask: [u8; 0] = [];
    let clip_mask = match kani::any::<u8>() % 3 {
        0 => None,
        1 => Some(full_mask.as_slice()),
        _ => Some(empty_mask.as_slice()),
    };

    blit_dda(
        &mut dst_px,
        &src_px,
        0,
        0,
        1,
        1,
        dx0,
        dy0,
        dw,
        dh,
        cx0,
        cy0,
        cx1,
        cy1,
        opa,
        clip_mask,
    );
}

#[kani::proof]
#[kani::unwind(2)]
fn proof_blit_composite_dda_zero_panic_all_modes_and_clips() {
    let src_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let alpha = if kani::any() { 255 } else { 128 };
    let src_bytes = [0xB4u8, 0x7A, 0x31, alpha];
    let src_px = TexturePixels::direct_for_kani(&src_bytes, src_layout);

    let dst_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let mut dst_bytes = [0x17u8; 4];
    let mut dst_px =
        TexturePixelsMut::direct_for_kani(&mut dst_bytes, dst_layout, AlphaMode::Opaque);

    let dx0 = any_extreme_coord();
    let dy0 = any_extreme_coord();
    let dw: i32 = match kani::any::<u8>() % 4 {
        0 => -2,
        1 => 0,
        2 => 1,
        _ => 2,
    };
    let dh: i32 = match kani::any::<u8>() % 4 {
        0 => -2,
        1 => 0,
        2 => 1,
        _ => 2,
    };
    let cx0: i32 = kani::any();
    let cy0: i32 = kani::any();
    let cx1: i32 = kani::any();
    let cy1: i32 = kani::any();
    let opa: u8 = match kani::any::<u8>() % 3 {
        0 => 0,
        1 => 128,
        _ => 255,
    };
    // Unrounded `SourceOver` delegates directly to `blit_dda` (verified above);
    // verify all 6 non-SourceOver blend modes across extreme coords and clip masks.
    let mode = match kani::any::<u8>() % 6 {
        0 => CompositeMode::Add,
        1 => CompositeMode::Screen,
        2 => CompositeMode::Multiply,
        3 => CompositeMode::Darken,
        4 => CompositeMode::Lighten,
        _ => CompositeMode::Difference,
    };
    let phys_radius = if kani::any() {
        Fixed::from_int(-2)
    } else {
        Fixed::ZERO
    };
    let full_mask: [u8; 1] = [128];
    let empty_mask: [u8; 0] = [];
    let clip_mask = match kani::any::<u8>() % 3 {
        0 => None,
        1 => Some(full_mask.as_slice()),
        _ => Some(empty_mask.as_slice()),
    };

    blit_composite_dda(
        &mut dst_px,
        &src_px,
        0,
        0,
        1,
        1,
        dx0,
        dy0,
        dw,
        dh,
        cx0,
        cy0,
        cx1,
        cy1,
        opa,
        mode,
        phys_radius,
        clip_mask,
    );
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_blit_composite_dda_rounded_zero_panic_all_modes_and_masks() {
    let src_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let alpha = if kani::any() { 255 } else { 128 };
    let src_bytes = [0xB4u8, 0x7A, 0x31, alpha];
    let src_px = TexturePixels::direct_for_kani(&src_bytes, src_layout);

    let dst_layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let mut dst_bytes = [0x17u8; 4];
    let mut dst_px =
        TexturePixelsMut::direct_for_kani(&mut dst_bytes, dst_layout, AlphaMode::Opaque);

    let mode = match kani::any::<u8>() % 7 {
        0 => CompositeMode::SourceOver,
        1 => CompositeMode::Add,
        2 => CompositeMode::Screen,
        3 => CompositeMode::Multiply,
        4 => CompositeMode::Darken,
        5 => CompositeMode::Lighten,
        _ => CompositeMode::Difference,
    };
    let phys_radius = if kani::any() {
        Fixed::from_int(1)
    } else {
        Fixed::from_int(5)
    };
    let opa: u8 = if kani::any() { 128 } else { 255 };
    let full_mask: [u8; 1] = [128];
    let empty_mask: [u8; 0] = [];
    let clip_mask = match kani::any::<u8>() % 3 {
        0 => None,
        1 => Some(full_mask.as_slice()),
        _ => Some(empty_mask.as_slice()),
    };

    // Constant 1x1 visible bounds let CBMC unroll outer loops once while
    // unwinding `rounded_rect_coverage`'s 4x4 supersampling loop cleanly.
    blit_composite_dda(
        &mut dst_px,
        &src_px,
        0,
        0,
        1,
        1,
        0,
        0,
        1,
        1,
        0,
        0,
        1,
        1,
        opa,
        mode,
        phys_radius,
        clip_mask,
    );
}
