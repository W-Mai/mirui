use super::*;
use crate::render::{
    canvas::{Canvas, Paint},
    path::PathCmd,
    raster::{LineCap, LineJoin},
    texture::{AlphaMode, ColorFormat, Texture},
};
use crate::types::Viewport;

#[test]
fn aligned_lines_match_stroke_rasterization_across_alpha_clips_and_scales() {
    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        for mode in [AlphaMode::Opaque, AlphaMode::Blend] {
            for scale in [Fixed::ONE, Fixed::from_ratio(3, 2), Fixed::from_int(2)] {
                for width in [
                    Fixed::ZERO,
                    Fixed::ONE,
                    Fixed::from_int(2),
                    Fixed::from_int(3),
                    Fixed::from_ratio(3, 2),
                ] {
                    for (p1, p2) in [
                        (Point::new(2, 8), Point::new(18, 8)),
                        (Point::new(18, 8), Point::new(2, 8)),
                        (Point::new(8, 2), Point::new(8, 18)),
                        (Point::new(8, 18), Point::new(8, 2)),
                        (Point::new(-2, 8), Point::new(18, 8)),
                        (Point::new(8, 8), Point::new(8, 8)),
                        (
                            Point::new(Fixed::from_ratio(17, 2), 2),
                            Point::new(Fixed::from_ratio(17, 2), 18),
                        ),
                        (Point::new(2, 2), Point::new(18, 18)),
                    ] {
                        for alpha in [0, 1, 127, 255] {
                            for opacity in [0, 1, 127, 180, 255] {
                                let mut actual =
                                    SwRenderer::new(Texture::owned(24, 24, format).unwrap());
                                let mut expected =
                                    SwRenderer::new(Texture::owned(24, 24, format).unwrap());
                                actual.viewport = Viewport::new(24, 24, scale);
                                expected.viewport = actual.viewport;
                                actual.target.alpha_mode = mode;
                                expected.target.alpha_mode = mode;
                                for renderer in [&mut actual, &mut expected] {
                                    for (i, byte) in renderer
                                        .target
                                        .pixels_mut()
                                        .unwrap()
                                        .bytes_mut()
                                        .iter_mut()
                                        .enumerate()
                                    {
                                        *byte = (i as u8).wrapping_mul(73).wrapping_add(11);
                                    }
                                }
                                let clip = Rect::new(1, 3, 16, 14);
                                let color = Color::rgba(37, 113, 219, alpha);
                                actual.draw_line(p1, p2, &clip, width, &color, opacity);
                                expected.stroke_commands_inner(
                                    &[PathCmd::MoveTo(p1), PathCmd::LineTo(p2)],
                                    &clip,
                                    width,
                                    &Paint::Color(color.into()),
                                    opacity,
                                    LineCap::Butt,
                                    LineJoin::Miter,
                                    Fixed::from_int(4),
                                    &[],
                                );
                                assert!(
                                    actual.target.read_pixels().unwrap().bytes()
                                        == expected.target.read_pixels().unwrap().bytes(),
                                    "{format:?} {mode:?} {scale:?} {width:?} {p1:?} {p2:?} {alpha} {opacity}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn aligned_lines_do_not_allocate_stroke_workspaces() {
    let mut renderer = SwRenderer::new(Texture::owned(24, 24, ColorFormat::RGBA8888).unwrap());
    let draw = || {
        renderer.draw_line(
            Point::new(2, 8),
            Point::new(18, 8),
            &Rect::new(0, 0, 24, 24),
            2.into(),
            &Color::rgb(35, 77, 219),
            180,
        )
    };
    assert_eq!(crate::test_support::tracked_allocations(draw), 0);
    assert!(renderer.scratch.path.is_none());
}

#[test]
fn path_masked_lines_keep_stroke_coverage_and_clip_rounding() {
    let mut actual = SwRenderer::new(Texture::owned(24, 24, ColorFormat::RGBA8888).unwrap());
    let mut expected = SwRenderer::new(Texture::owned(24, 24, ColorFormat::RGBA8888).unwrap());
    for renderer in [&mut actual, &mut expected] {
        renderer.target.pixels_mut().unwrap().bytes_mut().fill(73);
        renderer
            .scratch
            .clip_mut()
            .clip_stack
            .push(super::super::ClipMask {
                alpha: (0..24 * 24).map(|i| (i as u8).wrapping_mul(31)).collect(),
            });
    }
    let p1 = Point::new(2, 8);
    let p2 = Point::new(18, 8);
    let clip = Rect::new(0, 0, 24, 24);
    let color = Color::rgba(37, 113, 219, 127);
    assert!(!actual.try_aligned_line(p1, p2, &clip, 2.into(), &color, 180));
    actual.draw_line(p1, p2, &clip, 2.into(), &color, 180);
    expected.stroke_commands_inner(
        &[PathCmd::MoveTo(p1), PathCmd::LineTo(p2)],
        &clip,
        2.into(),
        &Paint::Color(color.into()),
        180,
        LineCap::Butt,
        LineJoin::Miter,
        Fixed::from_int(4),
        &[],
    );
    assert_eq!(
        actual.target.read_pixels().unwrap().bytes(),
        expected.target.read_pixels().unwrap().bytes()
    );
}

#[test]
fn crisp_lines_rasterize_diagonals_without_allocating_and_respect_clip() {
    use crate::render::backends::sw::SwQuality;

    // With path_aa enabled (HIGH), try_crisp_line declines so AA stroke path runs.
    let mut aa_renderer = SwRenderer::new(Texture::owned(24, 24, ColorFormat::RGB565).unwrap());
    assert!(!aa_renderer.try_crisp_line(
        Point::new(2, 2),
        Point::new(20, 20),
        &Rect::new(0, 0, 24, 24),
        Fixed::from_int(2),
        &Color::rgb(255, 0, 0),
        255,
    ));

    // With a clip mask active under CRISP, try_crisp_line also declines.
    let mut masked = SwRenderer::new(Texture::owned(24, 24, ColorFormat::RGB565).unwrap());
    masked.rasterizer = masked.rasterizer.with_quality(SwQuality::CRISP);
    masked
        .scratch
        .clip_mut()
        .clip_stack
        .push(super::super::ClipMask {
            alpha: alloc::vec![128; 24 * 24],
        });
    assert!(!masked.try_crisp_line(
        Point::new(2, 2),
        Point::new(20, 20),
        &Rect::new(0, 0, 24, 24),
        Fixed::from_int(2),
        &Color::rgb(255, 0, 0),
        255,
    ));

    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        for (alpha, opacity) in [(255u8, 255u8), (180u8, 200u8)] {
            let mut renderer = SwRenderer::new(Texture::owned(32, 32, format).unwrap());
            renderer.rasterizer = renderer.rasterizer.with_quality(SwQuality::CRISP);
            renderer.target.pixels_mut().unwrap().bytes_mut().fill(0x21);
            let baseline = renderer.target.read_pixels().unwrap().bytes().to_vec();
            let clip = Rect::new(6, 6, 16, 16);
            let color = Color::rgba(220, 48, 96, alpha);

            let allocs = crate::test_support::tracked_allocations(|| {
                renderer.draw_line(
                    Point::new(2, 2),
                    Point::new(28, 28),
                    &clip,
                    Fixed::from_int(3),
                    &color,
                    opacity,
                );
            });
            assert_eq!(allocs, 0, "{format:?} alpha={alpha} opacity={opacity}");
            assert!(renderer.scratch.path.is_none());

            let out = renderer.target.read_pixels().unwrap();
            let bpp = format.bytes_per_pixel();
            let stride = out.stride();
            let bytes = out.bytes();
            let mut changed_inside = 0usize;
            for y in 0..32usize {
                for x in 0..32usize {
                    let off = y * stride + x * bpp;
                    let pixel_changed = bytes[off..off + bpp] != baseline[off..off + bpp];
                    let inside_clip = (6..22).contains(&x) && (6..22).contains(&y);
                    if inside_clip {
                        if pixel_changed {
                            changed_inside += 1;
                        }
                    } else {
                        assert!(
                            !pixel_changed,
                            "crisp line leaked outside clip at ({x}, {y}) for {format:?}"
                        );
                    }
                }
            }
            assert!(
                changed_inside > 16,
                "expected diagonal pixels inside clip for {format:?}, got {changed_inside}"
            );
            // Midpoint (14, 14) lies directly on the diagonal inside clip.
            let mid_off = 14 * stride + 14 * bpp;
            assert_ne!(
                bytes[mid_off..mid_off + bpp],
                baseline[mid_off..mid_off + bpp]
            );
        }
    }
}
