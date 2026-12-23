use super::{
    alpha_for_radius, gaussian_alpha_for_radius, iir_blur_alpha_inplace, iir_blur_inplace,
};
use crate::render::scratch::{PlaneLayout, PlaneRequirements};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixelsMut};
use crate::types::{Fixed, Rect};

#[kani::proof]
fn proof_blur_alpha_tables_bounded_and_monotonic_full_domain() {
    let r1_bits: i32 = kani::any();
    let r2_bits: i32 = kani::any();
    kani::assume(r1_bits <= r2_bits);
    let r1 = Fixed::from_bits(r1_bits);
    let r2 = Fixed::from_bits(r2_bits);

    let a1 = alpha_for_radius(r1);
    let a2 = alpha_for_radius(r2);
    assert!(a1 >= Fixed::ZERO && a1 < Fixed::ONE);
    assert!(a2 >= Fixed::ZERO && a2 < Fixed::ONE);
    assert!(a1 <= a2);

    let g1 = gaussian_alpha_for_radius(r1);
    let g2 = gaussian_alpha_for_radius(r2);
    assert!(g1 >= Fixed::ZERO && g1 < Fixed::ONE);
    assert!(g2 >= Fixed::ZERO && g2 < Fixed::ONE);
    assert!(g1 <= g2);
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_iir_blur_inplace_constant_color_and_padding_safe() {
    let c: u8 = kani::any();
    let sentinel = 0x99u8;

    let stride = 4 + 2;
    let layout =
        PlaneLayout::new(1, 2, ColorFormat::RGBA8888, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = layout.minimum_bytes();
    let mut buf = [sentinel; 2 * 6];
    for y in 0..2usize {
        let off = y * stride;
        buf[off] = c;
        buf[off + 1] = c;
        buf[off + 2] = c;
        buf[off + 3] = c;
    }
    let expected = buf;

    let alpha = Fixed::from_bits(match kani::any::<u8>() % 5 {
        0 => -256,
        1 => 0,
        2 => 1,
        3 => 128,
        _ => 256,
    });
    {
        let mut px =
            TexturePixelsMut::direct_for_kani(&mut buf[..min_bytes], layout, AlphaMode::Opaque);
        iir_blur_inplace(&mut px, alpha, Rect::new(0, 0, 1, 2));
    }

    let check_i: usize = kani::any();
    kani::assume(check_i < min_bytes);
    assert_eq!(buf[check_i], expected[check_i]);
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_iir_blur_inplace_oob_regions_and_padding_safe() {
    let sentinel = 0x99u8;
    let stride = 4 + 2;
    let layout =
        PlaneLayout::new(1, 2, ColorFormat::RGBA8888, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = layout.minimum_bytes();
    let mut buf = [sentinel; 2 * 6];
    for y in 0..2usize {
        let off = y * stride;
        buf[off] = 0x40;
        buf[off + 1] = 0x80;
        buf[off + 2] = 0xC0;
        buf[off + 3] = 0xFF;
    }

    let alpha = Fixed::from_bits(if kani::any() { 0 } else { 128 });
    {
        let mut px =
            TexturePixelsMut::direct_for_kani(&mut buf[..min_bytes], layout, AlphaMode::Opaque);
        // Pass constant regions per arm so CBMC statically proves `rw < 16`
        // and prunes the 64-byte SIMD strip loop.
        match kani::any::<u8>() % 5 {
            0 => iir_blur_inplace(&mut px, alpha, Rect::new(0, 0, 1, 2)),
            1 => iir_blur_inplace(&mut px, alpha, Rect::new(0, 0, 1, 1)),
            2 => iir_blur_inplace(&mut px, alpha, Rect::new(-1, -1, 3, 4)),
            3 => iir_blur_inplace(&mut px, alpha, Rect::new(5, 5, 2, 2)),
            _ => iir_blur_inplace(&mut px, alpha, Rect::new(0, 0, 0, 2)),
        }
    }

    assert_eq!(buf[4], sentinel);
    assert_eq!(buf[5], sentinel);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_iir_blur_alpha_inplace_constant_alpha_and_padding_safe() {
    let c: u8 = kani::any();
    let sentinel = 0x99u8;
    let stride = 2 * 4 + 2;
    let layout =
        PlaneLayout::new(2, 2, ColorFormat::RGBA8888, stride, PlaneRequirements::CPU).unwrap();
    let min_bytes = layout.minimum_bytes();
    let mut buf = [sentinel; 2 * 10];
    for y in 0..2usize {
        for x in 0..2usize {
            let off = y * stride + x * 4;
            buf[off] = 11;
            buf[off + 1] = 22;
            buf[off + 2] = 33;
            buf[off + 3] = c;
        }
    }
    let expected = buf;

    let ax = Fixed::from_bits(match kani::any::<u8>() % 4 {
        0 => 0,
        1 => 1,
        2 => 128,
        _ => 256,
    });
    let ay = Fixed::from_bits(match kani::any::<u8>() % 4 {
        0 => 0,
        1 => 1,
        2 => 200,
        _ => 256,
    });
    let passes: u8 = if kani::any() { 0 } else { 1 };
    {
        let mut px =
            TexturePixelsMut::direct_for_kani(&mut buf[..min_bytes], layout, AlphaMode::Opaque);
        iir_blur_alpha_inplace(&mut px, ax, ay, passes);
    }

    let check_i: usize = kani::any();
    kani::assume(check_i < min_bytes);
    assert_eq!(buf[check_i], expected[check_i]);
}
