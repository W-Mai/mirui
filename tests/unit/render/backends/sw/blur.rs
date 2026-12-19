use super::*;

#[test]
fn alpha_for_radius_zero_is_zero() {
    assert_eq!(alpha_for_radius(Fixed::ZERO), Fixed::ZERO);
}

#[test]
fn alpha_for_radius_is_nondecreasing_and_bounded() {
    let mut prev = Fixed::ZERO;
    for r in 1..=64i32 {
        let a = alpha_for_radius(Fixed::from_int(r));
        assert!(a >= prev, "alpha at r={} regressed", r);
        assert!(a < Fixed::ONE, "alpha at r={} reached 1", r);
        prev = a;
    }
}

#[test]
fn alpha_for_radius_fractional_interpolates_between_neighbours() {
    // r=4.5 should land between integer 4 and 5, not snap to either.
    let a4 = alpha_for_radius(Fixed::from_int(4));
    let a5 = alpha_for_radius(Fixed::from_int(5));
    let a4_5 = alpha_for_radius(Fixed::from_int(4) + Fixed::ONE / 2);
    assert!(
        a4 < a4_5 && a4_5 < a5,
        "got a4={a4:?} a4.5={a4_5:?} a5={a5:?}"
    );
}

#[test]
fn iir_blur_noop_on_zero_alpha() {
    let mut buf = alloc::vec![0u8; 4 * 4 * 4];
    for (i, b) in buf.iter_mut().enumerate() {
        *b = i as u8;
    }
    let original = buf.clone();
    let mut tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    {
        let r = Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(tex.width as i32),
            Fixed::from_int(tex.height as i32),
        );
        iir_blur_inplace(&mut tex.pixels_mut().unwrap(), Fixed::ZERO, r);
    }
    assert_eq!(tex.read_pixels().unwrap().bytes(), original.as_slice());
}

#[test]
fn iir_blur_constant_input_stays_constant() {
    // A field of solid red should stay solid red after blurring,
    // because every neighbourhood is identical.
    let mut buf = alloc::vec![0u8; 8 * 8 * 4];
    for px in buf.chunks_exact_mut(4) {
        px[0] = 200;
        px[1] = 100;
        px[2] = 50;
        px[3] = 255;
    }
    let mut tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    {
        let r = Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(tex.width as i32),
            Fixed::from_int(tex.height as i32),
        );
        iir_blur_inplace(
            &mut tex.pixels_mut().unwrap(),
            alpha_for_radius(Fixed::from_int(4)),
            r,
        );
    }
    for px in tex.read_pixels().unwrap().bytes().chunks_exact(4) {
        assert!((px[0] as i32 - 200).abs() <= 1, "r drifted: {}", px[0]);
        assert!((px[1] as i32 - 100).abs() <= 1, "g drifted: {}", px[1]);
        assert!((px[2] as i32 - 50).abs() <= 1, "b drifted: {}", px[2]);
    }
}

#[test]
fn iir_blur_spreads_a_single_bright_pixel() {
    let mut buf = alloc::vec![0u8; 9 * 9 * 4];
    let centre = (4 * 9 + 4) * 4;
    buf[centre] = 255;
    buf[centre + 1] = 255;
    buf[centre + 2] = 255;
    buf[centre + 3] = 255;
    let total_before: u64 = buf
        .chunks_exact(4)
        .map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64)
        .sum();
    let mut tex = Texture::new(&mut buf, 9, 9, ColorFormat::RGBA8888).expect("valid pixel storage");
    {
        let r = Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(tex.width as i32),
            Fixed::from_int(tex.height as i32),
        );
        iir_blur_inplace(
            &mut tex.pixels_mut().unwrap(),
            alpha_for_radius(Fixed::from_int(2)),
            r,
        );
    }
    let pixels = tex.read_pixels().unwrap();
    let after = pixels.bytes();
    let centre_after = after[centre] as i32;
    assert!(centre_after < 255, "centre should have dimmed");
    let total_after: u64 = after
        .chunks_exact(4)
        .map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64)
        .sum();
    // IIR doesn't strictly conserve energy (fixed-point round-off
    // and edge handling drift) but should stay within an order of
    // magnitude of the input.
    assert!(total_after > total_before / 4, "energy collapsed");
    assert!(total_after < total_before * 4, "energy exploded");
}

#[test]
fn iir_blur_rgb565_constant_red_stays_red() {
    let mut buf = alloc::vec::Vec::with_capacity(8 * 8 * 2);
    for _ in 0..(8 * 8) {
        buf.push(0x00);
        buf.push(0xF8);
    }
    let mut tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGB565).expect("valid pixel storage");
    {
        let r = Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(tex.width as i32),
            Fixed::from_int(tex.height as i32),
        );
        iir_blur_inplace(
            &mut tex.pixels_mut().unwrap(),
            alpha_for_radius(Fixed::from_int(3)),
            r,
        );
    }
    for px in tex.read_pixels().unwrap().bytes().chunks_exact(2) {
        let pixel = ((px[1] as u16) << 8) | (px[0] as u16);
        let r5 = (pixel >> 11) & 0x1F;
        let g6 = (pixel >> 5) & 0x3F;
        let b5 = pixel & 0x1F;
        // 8-bit roundtrip allows ±1 here (31 → 30 acceptable).
        assert!(r5 >= 30, "r5 dropped: pixel=0x{pixel:04X}");
        assert!(g6 <= 1, "g6 leaked: pixel=0x{pixel:04X}");
        assert!(b5 <= 1, "b5 leaked: pixel=0x{pixel:04X}");
    }
}

#[test]
fn iir_blur_rgb565_centre_pixel_spreads() {
    let mut buf = alloc::vec![0; 9 * 9 * 2];
    let centre_x = 4;
    let centre_y = 4;
    let i = (centre_y * 9 + centre_x) * 2;
    buf[i] = 0xFF;
    buf[i + 1] = 0xFF;
    let mut tex = Texture::new(&mut buf, 9, 9, ColorFormat::RGB565).expect("valid pixel storage");
    {
        let r = Rect::new(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(tex.width as i32),
            Fixed::from_int(tex.height as i32),
        );
        iir_blur_inplace(
            &mut tex.pixels_mut().unwrap(),
            alpha_for_radius(Fixed::from_int(2)),
            r,
        );
    }
    let pixels = tex.read_pixels().unwrap();
    let after = pixels.bytes();
    let centre_pixel = ((after[i + 1] as u16) << 8) | (after[i] as u16);
    let centre_r5 = (centre_pixel >> 11) & 0x1F;
    assert!(
        centre_r5 < 31,
        "centre pixel should have dimmed, r5={centre_r5}"
    );
    let total: u64 = after
        .chunks_exact(2)
        .map(|p| {
            let pixel = ((p[1] as u16) << 8) | (p[0] as u16);
            let r5 = (pixel >> 11) & 0x1F;
            let g6 = (pixel >> 5) & 0x3F;
            let b5 = pixel & 0x1F;
            r5 as u64 + g6 as u64 + b5 as u64
        })
        .sum();
    assert!(total > 5, "blur sapped all energy");
}

#[test]
fn gaussian_alpha_three_pass_decays_to_zero_at_two_radii_without_hard_edge() {
    let radius = 8usize;
    let pad = radius * 2;
    let src_w = 32usize;
    let src_h = 32usize;
    let w = src_w + pad * 2;
    let h = src_h + pad * 2;
    let mut buf = alloc::vec![0u8; w * h * 4];
    for y in pad..(pad + src_h) {
        for x in pad..(pad + src_w) {
            buf[(y * w + x) * 4 + 3] = 255;
        }
    }
    let mut tex =
        Texture::new(&mut buf, w as u16, h as u16, ColorFormat::RGBA8888).expect("valid texture");
    let a = gaussian_alpha_for_radius(Fixed::from_int(radius as i32));
    assert!(a > Fixed::ZERO && a < Fixed::ONE);
    iir_blur_alpha_inplace(&mut tex.pixels_mut().unwrap(), a, a, 3);
    let pixels = tex.read_pixels().unwrap();
    let bytes = pixels.bytes();
    // Center stays solid, near-edge fades smoothly, and outer border decays to 0 (no rectangular box).
    let center_a = bytes[((pad + src_h / 2) * w + (pad + src_w / 2)) * 4 + 3];
    let outer_edge_a = bytes[((pad + src_h / 2) * w) * 4 + 3];
    let mid_tail_a = bytes[((pad + src_h / 2) * w + (pad - 4)) * 4 + 3];
    assert!(center_a >= 245, "center alpha collapsed: {center_a}");
    assert!(
        mid_tail_a > 20 && mid_tail_a < 180,
        "mid-tail alpha unexpected: {mid_tail_a}"
    );
    assert_eq!(
        outer_edge_a, 0,
        "outer border must fade cleanly to 0, got {outer_edge_a}"
    );
}

#[test]
fn iir_blur_rgba8888_matches_scalar_reference_bit_for_bit_without_allocating() {
    for (w, h, x0, y0, rw, rh, pad) in [
        (37u16, 25u16, 0usize, 0usize, 37usize, 25usize, 0usize),
        (51u16, 19u16, 3usize, 2usize, 43usize, 15usize, 12usize),
        (16u16, 16u16, 0usize, 0usize, 16usize, 16usize, 0usize),
        (1u16, 7u16, 0usize, 0usize, 1usize, 7usize, 4usize),
        (7u16, 1u16, 0usize, 0usize, 7usize, 1usize, 4usize),
    ] {
        let stride = usize::from(w) * 4 + pad;
        let mut actual = alloc::vec![0u8; stride * usize::from(h)];
        for (i, b) in actual.iter_mut().enumerate() {
            *b = ((i.wrapping_mul(73) ^ (i >> 3).wrapping_mul(29)) & 0xFF) as u8;
        }
        let mut expected = actual.clone();

        let alpha = alpha_for_radius(Fixed::from_int(8));
        let alpha_q = (alpha * Fixed::from_int(256)).to_int().clamp(0, 256);
        let one_minus_q = 256 - alpha_q;
        let region = Rect::new(x0 as i32, y0 as i32, rw as i32, rh as i32);

        let mut tex = Texture::new(&mut actual, w, h, ColorFormat::RGBA8888)
            .unwrap()
            .with_stride(stride)
            .unwrap();
        let allocs = crate::test_support::tracked_allocations(|| {
            iir_blur_inplace(&mut tex.pixels_mut().unwrap(), alpha, region);
        });
        assert_eq!(allocs, 0);

        for y in 0..rh {
            let row_off = (y0 + y) * stride + x0 * 4;
            for ch in 0..4 {
                iir_pass(&mut expected, row_off + ch, rw, 4, alpha_q, one_minus_q);
            }
        }
        for x in 0..rw {
            let col_off = (x0 + x) * 4 + y0 * stride;
            for ch in 0..4 {
                iir_pass(
                    &mut expected,
                    col_off + ch,
                    rh,
                    stride,
                    alpha_q,
                    one_minus_q,
                );
            }
        }

        assert_eq!(
            tex.read_pixels().unwrap().bytes(),
            expected.as_slice(),
            "mismatch for {w}x{h} region=({x0},{y0},{rw},{rh}) pad={pad}"
        );
    }
}
