use super::mix_inplace;
use crate::render::scratch::{PlaneLayout, PlaneRequirements};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixels, TexturePixelsMut};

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
#[kani::unwind(5)]
fn proof_mix_inplace_endpoints_padding_and_mismatch_safety() {
    let format = any_format();
    let bpp = format.bytes_per_pixel();
    let w: u16 = 1;
    let h: u16 = 1;
    let pad = 2usize;
    let stride = usize::from(w) * bpp + pad;
    let a_layout = PlaneLayout::new(w, h, format, stride, PlaneRequirements::CPU).unwrap();
    let b_layout = PlaneLayout::packed(w, h, format).unwrap();
    let min_bytes = a_layout.minimum_bytes();

    let mut a_buf: [u8; 6] = kani::any();
    let sentinel = 0xC3u8;
    let pad_start = usize::from(w) * bpp;
    a_buf[pad_start] = sentinel;
    a_buf[pad_start + 1] = sentinel;
    let a_before = a_buf;

    let b_buf: [u8; 4] = kani::any();
    // Full 0..=255 mix arithmetic is proven unboundedly by Verus (`mix_channel_u8`);
    // representative values verify format-dispatch & padding safety in CBMC.
    let mix: u8 = match kani::any::<u8>() % 3 {
        0 => 0,
        1 => 128,
        _ => 255,
    };

    let b_px = TexturePixels::direct_for_kani(&b_buf[..b_layout.minimum_bytes()], b_layout);
    {
        let mut a_px =
            TexturePixelsMut::direct_for_kani(&mut a_buf[..min_bytes], a_layout, AlphaMode::Opaque);
        mix_inplace(&mut a_px, &b_px, mix);
    }

    assert_eq!(a_buf[pad_start], sentinel);
    assert_eq!(a_buf[pad_start + 1], sentinel);

    if mix == 0 {
        let idx: usize = kani::any();
        kani::assume(idx < min_bytes);
        assert_eq!(a_buf[idx], a_before[idx]);
    } else if mix == 255 {
        let a_after = TexturePixels::direct_for_kani(&a_buf[..min_bytes], a_layout);
        assert_eq!(a_after.get_pixel(0, 0), b_px.get_pixel(0, 0));
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_mix_inplace_mismatched_dimensions_or_format_is_noop() {
    let fmt_a = any_format();
    let fmt_b = any_format();
    let wb: u16 = if kani::any() { 1 } else { 2 };
    kani::assume(wb != 1 || fmt_a != fmt_b);

    let a_layout = PlaneLayout::packed(1, 1, fmt_a).unwrap();
    let b_layout = PlaneLayout::packed(wb, 1, fmt_b).unwrap();
    let a_len = a_layout.minimum_bytes();

    let mut a_buf: [u8; 4] = kani::any();
    let before = a_buf;
    let b_buf: [u8; 8] = kani::any();

    let mut a_px =
        TexturePixelsMut::direct_for_kani(&mut a_buf[..a_len], a_layout, AlphaMode::Opaque);
    let b_px = TexturePixels::direct_for_kani(&b_buf[..b_layout.minimum_bytes()], b_layout);
    mix_inplace(&mut a_px, &b_px, kani::any());
    for i in 0..4usize {
        if i < a_len {
            assert_eq!(a_buf[i], before[i]);
        }
    }
}
