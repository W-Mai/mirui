use super::{
    fill_axis_aligned, overwrite_rect, pixel_axis_coverage, rounded_rect_coverage,
    rounded_row_spans,
};
use crate::render::scratch::{PlaneLayout, PlaneRequirements};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixelsMut};
use crate::types::{Color, Fixed, Rect};

fn any_format() -> ColorFormat {
    match kani::any::<u8>() % 5 {
        0 => ColorFormat::RGB565,
        1 => ColorFormat::RGB565Swapped,
        2 => ColorFormat::RGB888,
        3 => ColorFormat::RGBA8888,
        _ => ColorFormat::BGRA8888,
    }
}

#[kani::proof]
fn proof_pixel_axis_coverage_bounds_and_cases() {
    let s_bits: i16 = kani::any();
    let e_bits: i16 = kani::any();
    let px: i16 = kani::any();
    kani::assume((-100..=100).contains(&px));
    let start = Fixed::from_bits(i32::from(s_bits));
    let end = Fixed::from_bits(i32::from(e_bits));

    let cov = pixel_axis_coverage(start, end, i32::from(px));
    assert!(cov >= Fixed::ZERO && cov <= Fixed::ONE);

    let p0 = Fixed::from_int(i32::from(px));
    let p1 = p0 + Fixed::ONE;
    if end <= start || p1 <= start || p0 >= end {
        assert_eq!(cov, Fixed::ZERO);
    } else if start <= p0 && p1 <= end {
        assert_eq!(cov, Fixed::ONE);
    }
}

#[kani::proof]
fn proof_rounded_rect_coverage_large_radius_no_overflow() {
    let r_int: i32 = match kani::any::<u8>() % 4 {
        0 => 2048,
        1 => 3000,
        2 => 4096,
        _ => 8192,
    };
    let w_int = r_int * 2;
    let h_int = r_int * 2;
    let px_int: i32 = match kani::any::<u8>() % 5 {
        0 => 0,
        1 => 1,
        2 => r_int - 1,
        3 => w_int - 2,
        _ => w_int - 1,
    };
    let py_int: i32 = match kani::any::<u8>() % 5 {
        0 => 0,
        1 => 1,
        2 => r_int - 1,
        3 => h_int - 2,
        _ => h_int - 1,
    };

    let w = Fixed::from_int(w_int);
    let h = Fixed::from_int(h_int);
    let r = Fixed::from_int(r_int);
    let cov = rounded_rect_coverage(Fixed::from_int(px_int), Fixed::from_int(py_int), w, h, r);
    assert!(cov >= Fixed::ZERO && cov <= Fixed::ONE);
    if (px_int == 0 || px_int == w_int - 1) && (py_int == 0 || py_int == h_int - 1) {
        assert_eq!(cov, Fixed::ZERO);
    }
    if px_int == r_int - 1 && py_int == r_int - 1 {
        assert_eq!(cov, Fixed::ONE);
    }
}

#[kani::proof]
fn proof_rounded_rect_coverage_four_corner_symmetry() {
    let (w_int, h_int, r_int): (i32, i32, i32) = match kani::any::<u8>() % 3 {
        0 => (4, 4, 2),
        1 => (6, 4, 2),
        _ => (6, 6, 1),
    };

    let px_int: i32 = kani::any();
    let py_int: i32 = kani::any();
    kani::assume(px_int >= 0 && px_int < w_int && py_int >= 0 && py_int < h_int);

    let w = Fixed::from_int(w_int);
    let h = Fixed::from_int(h_int);
    let r = Fixed::from_int(r_int);
    let px = Fixed::from_int(px_int);
    let py = Fixed::from_int(py_int);

    let cov = rounded_rect_coverage(px, py, w, h, r);
    assert!(cov >= Fixed::ZERO && cov <= Fixed::ONE);
    if kani::any() {
        let mx = Fixed::from_int(w_int - 1 - px_int);
        assert_eq!(cov, rounded_rect_coverage(mx, py, w, h, r));
    } else {
        let my = Fixed::from_int(h_int - 1 - py_int);
        assert_eq!(cov, rounded_rect_coverage(px, my, w, h, r));
    }
}

#[kani::proof]
fn proof_rounded_row_spans_conservative_soundness() {
    let ax: i8 = kani::any();
    let ay: i8 = kani::any();
    let aw: i8 = kani::any();
    let ah: i8 = kani::any();
    kani::assume((-4..=4).contains(&ax) && (-4..=4).contains(&ay));
    kani::assume((2..=12).contains(&aw) && (2..=12).contains(&ah));
    let r_int: i8 = kani::any();
    kani::assume(r_int >= 0 && r_int <= aw / 2 && r_int <= ah / 2);

    let area = Rect::new(i32::from(ax), i32::from(ay), i32::from(aw), i32::from(ah));
    let r = Fixed::from_int(i32::from(r_int));
    let py: i32 = kani::any();
    kani::assume(py >= i32::from(ay) && py < i32::from(ay) + i32::from(ah));

    let (ox0, sx0, sx1, ox1) = rounded_row_spans(area, r, py);
    assert!(ox0 <= sx0 && sx0 <= sx1 && sx1 <= ox1);

    let px: i32 = kani::any();
    kani::assume(px >= i32::from(ax) && px < i32::from(ax) + i32::from(aw));
    let cov = rounded_rect_coverage(
        Fixed::from_int(px) - area.x,
        Fixed::from_int(py) - area.y,
        area.w,
        area.h,
        r,
    );
    if px < ox0 || px >= ox1 {
        assert_eq!(cov, Fixed::ZERO);
    } else if px >= sx0 && px < sx1 {
        assert_eq!(cov, Fixed::ONE);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_overwrite_rect_zero_oob_and_padding_safe() {
    let format = any_format();
    let bpp = format.bytes_per_pixel();
    let w: u16 = 1;
    let h: u16 = 2;
    let pad = 2usize;
    let stride = usize::from(w) * bpp + pad;
    let layout = PlaneLayout::new(w, h, format, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = layout.minimum_bytes();

    let sentinel = 0x5Du8;
    let mut buf = [sentinel; 2 * 6];
    let x0: i32 = kani::any();
    let y0: i32 = kani::any();
    let x1: i32 = kani::any();
    let y1: i32 = kani::any();
    let color = Color::rgba(kani::any(), kani::any(), kani::any(), kani::any());

    {
        let mut px =
            TexturePixelsMut::direct_for_kani(&mut buf[..min_bytes], layout, AlphaMode::Opaque);
        overwrite_rect(&mut px, x0, y0, x1, y1, &color);
    }

    let pad_start = usize::from(w) * bpp;
    assert_eq!(buf[pad_start], sentinel);
    assert_eq!(buf[pad_start + 1], sentinel);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_fill_axis_aligned_zero_oob_and_padding_safe() {
    let format = any_format();
    let bpp = format.bytes_per_pixel();
    let w: u16 = 1;
    let h: u16 = 2;
    let pad = 2usize;
    let stride = usize::from(w) * bpp + pad;
    let layout = PlaneLayout::new(w, h, format, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = layout.minimum_bytes();

    let sentinel = 0x5Du8;
    let mut buf = [sentinel; 2 * 6];
    let x0: i32 = kani::any();
    let y0: i32 = kani::any();
    let x1: i32 = kani::any();
    let y1: i32 = kani::any();
    let color = Color::rgba(0xB4, 0x7A, 0x31, 0xE0);
    // Blended span path (`opa == 255` delegates to `overwrite_rect`, verified above;
    // all symbolic `opa` and `color` blending values are verified in `pixels.rs`).
    let opa: u8 = 128;

    {
        let mut px =
            TexturePixelsMut::direct_for_kani(&mut buf[..min_bytes], layout, AlphaMode::Opaque);
        fill_axis_aligned(&mut px, x0, y0, x1, y1, &color, opa);
    }

    let pad_start = usize::from(w) * bpp;
    assert_eq!(buf[pad_start], sentinel);
    assert_eq!(buf[pad_start + 1], sentinel);
}
