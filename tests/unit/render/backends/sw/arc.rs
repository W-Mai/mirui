use super::*;
use crate::render::canvas::Canvas;
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::render::texture::{AlphaMode, ColorFormat, Texture};

fn render_reference_analytic(
    w: u16,
    h: u16,
    format: ColorFormat,
    alpha_mode: AlphaMode,
    geom: &ArcGeometry,
    clip: Rect,
    color: &Color,
    effective_opa: u8,
) -> alloc::vec::Vec<u8> {
    let mut tex = Texture::owned(w, h, format).unwrap();
    tex.alpha_mode = alpha_mode;
    let bg = Color::rgba(16, 24, 36, 255);
    if format == ColorFormat::RGBA8888 && alpha_mode == AlphaMode::Blend {
        tex.pixels_mut().unwrap().bytes_mut().fill(0);
    } else {
        let mut pixels = tex.pixels_mut().unwrap();
        fill_axis_aligned(&mut pixels, 0, 0, i32::from(w), i32::from(h), &bg, 255);
    }
    let screen = Rect::new(0, 0, w, h);
    if let Some(clip_rect) = clip.intersect(&screen) {
        let (x0, y0, x1, y1) = clip_rect.pixel_bounds();
        let mut pixels = tex.pixels_mut().unwrap();
        for py in y0..y1 {
            let dy_raw64 = (((py as i64) << 8) + 128) - geom.cy_raw;
            let dy2 = (dy_raw64 * dy_raw64) as u64;
            if dy2 >= geom.r_out_aa_sq {
                continue;
            }
            rasterize_aa_span(
                &mut pixels,
                geom,
                py,
                dy_raw64 as i32,
                dy2,
                x0,
                x1,
                color,
                effective_opa,
            );
        }
    }
    tex.read_pixels().unwrap().bytes().to_vec()
}

#[test]
fn span_accelerated_arc_is_bit_exact_with_analytic_reference_across_boundary_cases() {
    let cases: &[(&str, Point, f32, f32, f32, f32, u8)] = &[
        (
            "quadrant_90",
            Point::new(32, 32),
            20.0,
            270.0,
            360.0,
            6.0,
            255,
        ),
        (
            "slanted_convex",
            Point::new(32, 32),
            18.0,
            23.0,
            137.0,
            5.0,
            220,
        ),
        (
            "semicircle_180",
            Point::new(32, 32),
            18.0,
            45.0,
            225.0,
            6.0,
            255,
        ),
        ("reflex_270", Point::new(32, 32), 20.0, 0.0, 270.0, 8.0, 255),
        (
            "reflex_350_wrap",
            Point::new(32, 32),
            20.0,
            300.0,
            650.0,
            6.0,
            200,
        ),
        (
            "negative_sweep",
            Point::new(32, 32),
            18.0,
            90.0,
            -45.0,
            6.0,
            255,
        ),
        (
            "wrap_300_to_90",
            Point::new(32, 32),
            18.0,
            300.0,
            90.0,
            4.0,
            255,
        ),
        (
            "full_circle_360",
            Point::new(32, 32),
            18.0,
            0.0,
            360.0,
            6.0,
            255,
        ),
        (
            "full_circle_over_360",
            Point::new(32, 32),
            16.0,
            45.0,
            -400.0,
            5.0,
            180,
        ),
        (
            "solid_sector_w_eq_2r",
            Point::new(32, 32),
            12.0,
            315.0,
            405.0,
            24.0,
            255,
        ),
        (
            "solid_disk_w_eq_2r",
            Point::new(32, 32),
            12.0,
            0.0,
            360.0,
            24.0,
            255,
        ),
        ("thin_1px", Point::new(32, 32), 18.0, 15.0, 165.0, 1.0, 255),
        (
            "thin_subpx",
            Point::new(32, 32),
            18.0,
            30.0,
            260.0,
            0.5,
            255,
        ),
        (
            "subpixel_center",
            Point {
                x: Fixed::from_f32(31.35),
                y: Fixed::from_f32(32.65),
            },
            17.5,
            10.0,
            310.0,
            5.5,
            210,
        ),
    ];

    let clip = Rect::new(4, 6, 56, 52);
    let color = Color::rgba(235, 140, 48, 220);

    for (format, alpha_mode) in [
        (ColorFormat::RGBA8888, AlphaMode::Opaque),
        (ColorFormat::RGBA8888, AlphaMode::Blend),
        (ColorFormat::RGB565, AlphaMode::Opaque),
        (ColorFormat::RGB565Swapped, AlphaMode::Opaque),
    ] {
        for &(name, center, r, start, end, width, opa) in cases {
            let mut tex = Texture::owned(64, 64, format).unwrap();
            tex.alpha_mode = alpha_mode;
            if format == ColorFormat::RGBA8888 && alpha_mode == AlphaMode::Blend {
                tex.pixels_mut().unwrap().bytes_mut().fill(0);
            } else {
                let bg = Color::rgba(16, 24, 36, 255);
                let mut pixels = tex.pixels_mut().unwrap();
                fill_axis_aligned(&mut pixels, 0, 0, 64, 64, &bg, 255);
            }
            let mut sw = SwRenderer::new(tex);
            let allocs = crate::test_support::tracked_allocations(|| {
                sw.draw_arc(
                    center,
                    Fixed::from_f32(r),
                    Fixed::from_f32(start),
                    Fixed::from_f32(end),
                    &clip,
                    Fixed::from_f32(width),
                    &color,
                    opa,
                );
            });
            assert_eq!(allocs, 0, "analytic arc allocated on cold case {name}");

            let geom = prepare_arc_geometry(
                center,
                Fixed::from_f32(r),
                Fixed::from_f32(start),
                Fixed::from_f32(end),
                &Transform::IDENTITY,
                Fixed::from_f32(width),
                true,
                false,
            )
            .expect("case must use analytic geometry");
            let effective_opa = ((color.a as u16 * opa as u16) / 255) as u8;
            let expected = render_reference_analytic(
                64,
                64,
                format,
                alpha_mode,
                &geom,
                clip,
                &color,
                effective_opa,
            );
            assert_eq!(
                sw.target.read_pixels().unwrap().bytes(),
                expected.as_slice(),
                "span vs pixel mismatch on {name} ({format:?}, {alpha_mode:?})"
            );
        }
    }
}

#[test]
fn clip_mask_and_non_uniform_scale_and_overwide_arc_fall_back_cleanly() {
    let color = Color::rgb(90, 210, 140);
    let clip = Rect::new(0, 0, 64, 64);

    // 1. Active clip_stack must fall back to path stroke and respect the clip mask.
    let mut sw = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
    let mask_path = Path::rounded_rect(
        Fixed::from_int(32),
        Fixed::ZERO,
        Fixed::from_int(32),
        Fixed::from_int(64),
        Fixed::ZERO,
    );
    sw.push_clip(&mask_path, &Transform::IDENTITY, FillRule::NonZero);
    sw.draw_arc(
        Point::new(32, 32),
        Fixed::from_int(20),
        Fixed::ZERO,
        Fixed::from_int(360),
        &clip,
        Fixed::from_int(6),
        &color,
        255,
    );
    sw.pop_clip();
    let pixels = sw.target.read_pixels().unwrap();
    let bytes = pixels.bytes();
    // Left half (x < 32) must stay completely untouched by the masked arc.
    for py in 0..64usize {
        for px in 0..32usize {
            let off = (py * 64 + px) * 4;
            assert_eq!(
                bytes[off..off + 4],
                [0, 0, 0, 0],
                "clip mask leaked at ({px},{py})"
            );
        }
    }

    // 2. Non-uniform scale must match explicit path fallback bit-for-bit.
    let mut actual = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
    let mut expected = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
    let tf = Transform::scale(Fixed::from_f32(1.5), Fixed::from_f32(0.75));
    actual.draw_arc_transformed(
        Point::new(20, 32),
        Fixed::from_int(12),
        Fixed::from_int(15),
        Fixed::from_int(200),
        clip,
        &tf,
        Fixed::from_int(4),
        &color,
        255,
    );
    expected.draw_arc_path_fallback(
        Point::new(20, 32),
        Fixed::from_int(12),
        Fixed::from_int(15),
        Fixed::from_int(200),
        clip,
        &tf,
        Fixed::from_int(4),
        &color,
        255,
    );
    assert_eq!(
        actual.target.read_pixels().unwrap().bytes(),
        expected.target.read_pixels().unwrap().bytes()
    );

    // 3. Over-wide stroke (width > 2 * radius) falls back cleanly without panicking.
    let mut wide = SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
    wide.draw_arc(
        Point::new(32, 32),
        Fixed::from_int(8),
        Fixed::from_int(20),
        Fixed::from_int(140),
        &clip,
        Fixed::from_int(22),
        &color,
        255,
    );
    assert!(
        wide.target
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .any(|&b| b != 0)
    );
}

#[test]
fn non_aa_reflex_and_large_circles_match_exact_geometry_without_aa_bleed() {
    use crate::render::SwQuality;
    let color = Color::rgb(240, 120, 40);
    let clip = Rect::new(0, 0, 128, 128);

    // 1. Reflex arc with `arc_aa = false` must NOT write any AA fringe pixels (fixes missing `geom.aa &&`).
    let bg = Color::rgb(16, 24, 36);
    let mut tex = Texture::owned(128, 128, ColorFormat::RGB565Swapped).unwrap();
    {
        let mut px = tex.pixels_mut().unwrap();
        fill_axis_aligned(&mut px, 0, 0, 128, 128, &bg, 255);
    }
    let mut sw = SwRenderer::new(tex);
    sw.rasterizer.quality = SwQuality::STANDARD.with_arc_aa(false);
    sw.draw_arc(
        Point::new(64, 64),
        Fixed::from_int(40),
        Fixed::from_int(20),
        Fixed::from_int(290),
        &clip,
        Fixed::from_int(6),
        &color,
        255,
    );
    let bg_px = pack_565(&bg, true);
    let fg_px = pack_565(&color, true);
    let bytes = sw.target.read_pixels().unwrap();
    let mut fg_count = 0usize;
    for chunk in bytes.bytes().chunks_exact(2) {
        assert!(
            chunk == bg_px || chunk == fg_px,
            "non-AA reflex arc wrote partial AA pixel {chunk:?}"
        );
        if chunk == fg_px {
            fg_count += 1;
        }
    }
    assert!(fg_count > 100);

    // 2. Large circle ring (mid-band monotonic cursor) matches exact per-pixel reference bit-for-bit.
    let mut big_tex = Texture::owned(128, 128, ColorFormat::RGB565Swapped).unwrap();
    {
        let mut px = big_tex.pixels_mut().unwrap();
        fill_axis_aligned(&mut px, 0, 0, 128, 128, &bg, 255);
    }
    let mut big_sw = SwRenderer::new(big_tex);
    big_sw.draw_arc(
        Point::new(64, 64),
        Fixed::from_int(48),
        Fixed::ZERO,
        Fixed::from_int(360),
        &Rect::new(10, 8, 108, 112),
        Fixed::from_int(8),
        &color,
        200,
    );
    let geom = prepare_arc_geometry(
        Point::new(64, 64),
        Fixed::from_int(48),
        Fixed::ZERO,
        Fixed::from_int(360),
        &Transform::IDENTITY,
        Fixed::from_int(8),
        true,
        false,
    )
    .unwrap();
    let expected = render_reference_analytic(
        128,
        128,
        ColorFormat::RGB565Swapped,
        AlphaMode::Opaque,
        &geom,
        Rect::new(10, 8, 108, 112),
        &color,
        200,
    );
    assert_eq!(
        big_sw.target.read_pixels().unwrap().bytes(),
        expected.as_slice()
    );
}
