use super::*;

// opa=128, opaque red 4×4 src onto transparent target — dispatch
// must route through blit_dda (per-pixel blend), NOT the 1to1
// memcpy fast path, else opa would be silently ignored.
#[test]
fn blit_opa_128_midgray_red_source() {
    let mut tgt_buf = std::vec![0u8; 4 * 4 * 4];
    let tgt_tex =
        Texture::new(&mut tgt_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tgt_tex);

    let mut src_buf = std::vec![0u8; 4 * 4 * 4];
    for px in src_buf.chunks_exact_mut(4) {
        px[0] = 255;
        px[1] = 0;
        px[2] = 0;
        px[3] = 255;
    }
    let src_tex =
        Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let src_rect = Rect::new(0, 0, 4, 4);
    let dst = Point::new(Fixed::ZERO, Fixed::ZERO);
    let dst_size = Point::new(Fixed::from_int(4), Fixed::from_int(4));
    let clip = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::from_int(4),
        h: Fixed::from_int(4),
    };
    backend.blit(
        &src_tex,
        &src_rect,
        dst,
        dst_size,
        &clip,
        128,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );

    // effective_a = (255 * 128) / 255 = 128; source-over onto
    // transparent dst yields dst.rgb ≈ 128 red. Target is Opaque
    // mode by default so dst.a stays out of the compositing eqn.
    for y in 0..4 {
        for x in 0..4 {
            let p = backend.target.read_pixels().unwrap().get_pixel(x, y);
            assert!(
                p.r >= 120 && p.r <= 135,
                "({x},{y}) red channel {} not in [120,135]",
                p.r,
            );
            assert_eq!((p.g, p.b), (0, 0), "({x},{y}) green/blue must stay zero",);
        }
    }
}
// opa==0 short-circuits before any pixel write — worst-case
// group opacity must keep the fast path's no-op semantics.
#[test]
fn blit_opa_zero_skips_writes() {
    let mut tgt_buf = std::vec![0u8; 4 * 4 * 4];
    let tgt_tex =
        Texture::new(&mut tgt_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tgt_tex);

    let mut src_buf = std::vec![255u8; 4 * 4 * 4];
    let src_tex =
        Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let src_rect = Rect::new(0, 0, 4, 4);
    let dst = Point::new(Fixed::ZERO, Fixed::ZERO);
    let dst_size = Point::new(Fixed::from_int(4), Fixed::from_int(4));
    let clip = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::from_int(4),
        h: Fixed::from_int(4),
    };
    backend.blit(
        &src_tex,
        &src_rect,
        dst,
        dst_size,
        &clip,
        0,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );

    for y in 0..4 {
        for x in 0..4 {
            let p = backend.target.read_pixels().unwrap().get_pixel(x, y);
            assert_eq!((p.r, p.g, p.b, p.a), (0, 0, 0, 0));
        }
    }
}
// opa==255 must produce byte-identical output to the pre-opa
// fast path. 1to1 RGBA→RGBA path exploits `(src_a * 255) / 255
// == src_a`, the bit-exact identity the dispatch's `opa < 255`
// guard relies on.
#[test]
fn blit_opa_255_bit_exact_with_fast_path() {
    let make_target = || {
        let buf = std::vec![0u8; 4 * 4 * 4];
        (buf, Vec::<u8>::new())
    };
    let (mut tgt_buf_a, _) = make_target();
    let (mut tgt_buf_b, _) = make_target();

    let mut src_buf = std::vec![0u8; 4 * 4 * 4];
    for (i, px) in src_buf.chunks_exact_mut(4).enumerate() {
        px[0] = (i * 16) as u8;
        px[1] = (255 - i * 8) as u8;
        px[2] = (i * 4) as u8;
        px[3] = 255;
    }

    for (tgt, opa) in [(&mut tgt_buf_a, 255), (&mut tgt_buf_b, 255)] {
        let tgt_tex = Texture::new(tgt, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
        let mut backend = SwRenderer::new(tgt_tex);
        let src_tex =
            Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
        let src_rect = Rect::new(0, 0, 4, 4);
        let dst = Point::new(Fixed::ZERO, Fixed::ZERO);
        let dst_size = Point::new(Fixed::from_int(4), Fixed::from_int(4));
        let clip = Rect {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            w: Fixed::from_int(4),
            h: Fixed::from_int(4),
        };
        backend.blit(
            &src_tex,
            &src_rect,
            dst,
            dst_size,
            &clip,
            opa,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
    }

    assert_eq!(tgt_buf_a, tgt_buf_b, "opa==255 must be deterministic");
    assert_eq!(tgt_buf_a, src_buf, "opa==255 must equal source");
}
// FillPath under a scale transform used to panic (sw/sdl_gpu/wgpu
// draw_transformed had no FillPath arm). Icon widget needs this
// path to render a viewBox-units path scaled to physical pixels.
#[test]
fn fill_path_scale_transform_renders_without_panic() {
    use crate::render::command::DrawCommand;
    use crate::types::Transform;

    let mut buf = vec![0u8; 32 * 32 * 4];
    let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    // 4×4 unit square; scale(4,4) should fill a 16×16 region at origin.
    let path = crate::render::path::Path::rect(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        Fixed::from_int(4),
    );
    let clip = Rect::new(0, 0, 32, 32);
    let paint = Paint::Color(Color::rgb(0, 255, 0).into());
    let cmd = DrawCommand::FillPath {
        path: &path,
        transform: Transform::scale(Fixed::from_int(4), Fixed::from_int(4)),
        paint: &paint,
        opa: 255,
        fill_rule: crate::render::raster::FillRule::EvenOdd,
    };
    backend.draw(&cmd, &clip);

    let inside = backend.target.read_pixels().unwrap().get_pixel(8, 8);
    assert_eq!(inside.g, 255, "scaled rect interior should be green");
    let outside = backend.target.read_pixels().unwrap().get_pixel(20, 20);
    assert_eq!(outside.g, 0, "outside scaled rect must stay zero");
}
#[test]
fn composite_add_saturates_at_full_intensity() {
    let out = run_composite_blit([128, 0, 0, 255], [128, 0, 0, 255], CompositeMode::Add, 255);
    assert_eq!(out.r, 255);
}
#[test]
fn composite_screen_blends_half_on_half() {
    let out = run_composite_blit(
        [128, 0, 0, 255],
        [128, 0, 0, 255],
        CompositeMode::Screen,
        255,
    );
    assert!(
        (190..=192).contains(&out.r),
        "screen(128,128) = ~191; got {}",
        out.r
    );
}
#[test]
fn composite_multiply_halves_at_50_percent() {
    let out = run_composite_blit(
        [128, 0, 0, 255],
        [128, 0, 0, 255],
        CompositeMode::Multiply,
        255,
    );
    assert!(
        (63..=65).contains(&out.r),
        "multiply(128,128) = ~64; got {}",
        out.r
    );
}
#[test]
fn composite_darken_picks_smaller_channel() {
    let out = run_composite_blit(
        [64, 0, 0, 255],
        [192, 0, 0, 255],
        CompositeMode::Darken,
        255,
    );
    assert_eq!(out.r, 64);
}
#[test]
fn composite_lighten_picks_larger_channel() {
    let out = run_composite_blit(
        [64, 0, 0, 255],
        [192, 0, 0, 255],
        CompositeMode::Lighten,
        255,
    );
    assert_eq!(out.r, 192);
}
#[test]
fn composite_difference_is_absolute_diff() {
    let out = run_composite_blit(
        [192, 0, 0, 255],
        [64, 0, 0, 255],
        CompositeMode::Difference,
        255,
    );
    assert_eq!(out.r, 128);
}
#[test]
fn composite_with_zero_src_alpha_preserves_dst() {
    for mode in [
        CompositeMode::Add,
        CompositeMode::Screen,
        CompositeMode::Multiply,
        CompositeMode::Darken,
        CompositeMode::Lighten,
        CompositeMode::Difference,
    ] {
        let out = run_composite_blit([255, 255, 255, 0], [50, 80, 110, 255], mode, 255);
        assert_eq!(
            (out.r, out.g, out.b),
            (50, 80, 110),
            "mode {mode:?} clobbered dst"
        );
    }
}
#[test]
fn composite_half_alpha_src_blends_mode_against_dst() {
    let out = run_composite_blit([128, 0, 0, 128], [128, 0, 0, 255], CompositeMode::Add, 255);
    assert!(
        (190..=192).contains(&out.r),
        "Add half-alpha = ~191; got {}",
        out.r
    );
}
#[test]
fn blit_radius_mask_clips_corner_pixels() {
    let mut src_buf = vec![255u8; 8 * 8 * 4];
    let src_tex =
        Texture::new(&mut src_buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_buf = vec![0u8; 8 * 8 * 4];
    let mut backend = SwRenderer::new(
        Texture::new(&mut dst_buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    backend.viewport = Viewport::new(8, 8, Fixed::ONE);

    let cmd = DrawCommand::Blit {
        pos: Point::ZERO,
        size: Point {
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        },
        transform: Transform::IDENTITY,
        quad: None,
        texture: &src_tex,
        src_rect: None,
        opa: 255,
        radius: Fixed::from_int(3),
        composite: CompositeMode::SourceOver,
    };
    backend.draw(&cmd, &Rect::new(0, 0, 8, 8));

    let corner = backend.target.read_pixels().unwrap().get_pixel(0, 0);
    assert_eq!(corner.r, 0, "rounded corner must clip top-left pixel");
    let center = backend.target.read_pixels().unwrap().get_pixel(4, 4);
    assert_eq!(center.r, 255, "rect interior unaffected by mask");
}
#[test]
fn blit_zero_radius_matches_unmasked_path() {
    let mut src_buf = vec![200u8; 4 * 4 * 4];
    let src_tex =
        Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_no_radius = vec![0u8; 4 * 4 * 4];
    let mut dst_zero_radius = vec![0u8; 4 * 4 * 4];

    for (buf, radius) in [
        (&mut dst_no_radius, Fixed::ZERO),
        (&mut dst_zero_radius, Fixed::ZERO),
    ] {
        let mut backend = SwRenderer::new(
            Texture::new(buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage"),
        );
        backend.viewport = Viewport::new(4, 4, Fixed::ONE);
        let cmd = DrawCommand::Blit {
            pos: Point::ZERO,
            size: Point {
                x: Fixed::from_int(4),
                y: Fixed::from_int(4),
            },
            transform: Transform::IDENTITY,
            quad: None,
            texture: &src_tex,
            src_rect: None,
            opa: 255,
            radius,
            composite: CompositeMode::SourceOver,
        };
        backend.draw(&cmd, &Rect::new(0, 0, 4, 4));
    }

    assert_eq!(dst_no_radius, dst_zero_radius);
}
#[test]
fn fractional_quad_blit_preserves_coverage_under_quarter_turns_and_reflections() {
    let source = [240u8, 80, 20, 255];
    let texture =
        Texture::from_ref(&source, 1, 1, ColorFormat::RGBA8888).expect("valid pixel storage");
    // The same quarter-pixel footprint is sampled under either axis edge order.
    let corners = [
        Point::new(Fixed::from_ratio(11, 8), Fixed::ONE),
        Point::new(Fixed::from_ratio(13, 8), Fixed::ONE),
        Point::new(Fixed::from_ratio(13, 8), Fixed::from_int(2)),
        Point::new(Fixed::from_ratio(11, 8), Fixed::from_int(2)),
    ];
    for opa in [255, 128] {
        let unrounded_alpha = if opa == 255 { 63 } else { 32 };
        for radius in [Fixed::ZERO, Fixed::HALF] {
            let mut reference = None;
            for turn in 0..4 {
                for reflected in [false, true] {
                    let quad = core::array::from_fn(|index| {
                        let offset = if reflected { 4 - index } else { index };
                        corners[(turn + offset) % 4]
                    });
                    let mut pixels = [0u8; 3 * 3 * 4];
                    let mut target = Texture::new(&mut pixels, 3, 3, ColorFormat::RGBA8888)
                        .expect("valid pixel storage");
                    target.alpha_mode = AlphaMode::Blend;
                    let mut renderer = SwRenderer::new(target);
                    let command = DrawCommand::Blit {
                        pos: Point::new(corners[0].x, corners[0].y),
                        size: Point::new(1, 1),
                        transform: Transform::IDENTITY,
                        quad: Some(quad),
                        texture: &texture,
                        src_rect: None,
                        opa,
                        radius,
                        composite: CompositeMode::SourceOver,
                    };
                    assert_eq!(
                        renderer.draw_request(&DrawRequest::new(&command, Rect::new(0, 0, 3, 3))),
                        Ok(())
                    );
                    let edge = renderer.target.read_pixels().unwrap().get_pixel(1, 1);
                    assert_eq!((edge.r, edge.g, edge.b), (240, 80, 20));
                    assert!(edge.a > 0, "turn {turn}, reflected {reflected}");
                    if radius == Fixed::ZERO {
                        assert_eq!(edge.a, unrounded_alpha);
                    } else {
                        assert!(edge.a < unrounded_alpha, "rounded mask must remain active");
                    }
                    let result: [Color; 9] = core::array::from_fn(|index| {
                        renderer
                            .target
                            .read_pixels()
                            .unwrap()
                            .get_pixel((index % 3) as i32, (index / 3) as i32)
                    });
                    if let Some(expected) = reference {
                        assert_eq!(result, expected, "turn {turn}, reflected {reflected}");
                    } else {
                        reference = Some(result);
                    }
                    for (index, pixel) in result.iter().enumerate() {
                        if index != 4 {
                            assert_eq!(pixel.a, 0, "pixel {index} is outside the footprint");
                        }
                    }
                }
            }
        }
    }
}
#[test]
fn projected_quad_blit_preserves_radius_opacity_and_composite() {
    let src = [255u8, 0, 0, 255].repeat(16);
    let texture =
        Texture::from_ref(&src, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut pixels = [0u8, 0, 255, 255].repeat(12 * 12);
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 12, 12, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let command = DrawCommand::Blit {
        pos: Point::new(2, 2),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: Some([
            Point::new(2, 2),
            Point::new(10, 2),
            Point::new(10, 10),
            Point::new(2, 10),
        ]),
        texture: &texture,
        src_rect: None,
        opa: 128,
        radius: Fixed::from_int(2),
        composite: CompositeMode::Difference,
    };
    let clip = Rect::new(0, 0, 12, 12);

    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&command, clip)),
        Ok(())
    );
    let corner = renderer.target.read_pixels().unwrap().get_pixel(2, 2);
    let center = renderer.target.read_pixels().unwrap().get_pixel(6, 6);
    assert!(center.r > 0 && center.b > 0);
    assert!(corner.r < center.r);
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(0, 0),
        Color::rgb(0, 0, 255)
    );
}
#[test]
fn projective_blit_accepts_effects_without_intermediate_storage() {
    let src = [255u8, 0, 0, 255].repeat(16);
    let texture =
        Texture::from_ref(&src, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut pixels = [0u8, 0, 255, 255].repeat(12 * 12);
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 12, 12, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let command = DrawCommand::Blit {
        pos: Point::new(2, 2),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &texture,
        src_rect: None,
        opa: 128,
        radius: Fixed::from_int(2),
        composite: CompositeMode::Difference,
    };
    let clip = Rect::new(0, 0, 12, 12);
    let projection = Transform3D::rotate_y_perspective(Fixed::from_int(10), Fixed::from_int(400));

    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&command, clip).with_projective(projection)),
        Ok(())
    );
    let center = renderer.target.read_pixels().unwrap().get_pixel(6, 6);
    assert!(center.r > 0 && center.b > 0);
}
#[test]
fn projected_blit_corner_radius_tracks_local_geometry() {
    let source = [255u8, 0, 0, 255].repeat(16);
    let texture =
        Texture::from_ref(&source, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let quad = [
        Point::new(2, 2),
        Point::new(22, 2),
        Point::new(16, 22),
        Point::new(8, 22),
    ];
    let mut first = [0u8; 24 * 24 * 4];
    let mut second = [0u8; 24 * 24 * 4];
    for (pixels, size, radius) in [
        (&mut first, Point::new(20, 20), Fixed::from_int(4)),
        (&mut second, Point::new(40, 40), Fixed::from_int(8)),
    ] {
        let mut target =
            Texture::new(pixels, 24, 24, ColorFormat::RGBA8888).expect("valid pixel storage");
        target.alpha_mode = AlphaMode::Blend;
        blit_quad(
            &mut target.pixels_mut().unwrap(),
            &texture.read_pixels().unwrap(),
            Rect::new(0, 0, texture.width, texture.height),
            &quad,
            Rect::new(0, 0, 24, 24),
            size,
            radius,
            255,
            CompositeMode::SourceOver,
            None,
        );
    }
    for y in 7..22 {
        for x in 2..22 {
            let offset = (y * 24 + x) * 4;
            assert_eq!(first[offset] > 0, second[offset] > 0, "pixel ({x}, {y})");
        }
    }
    assert!(first[(20 * 24 + 9) * 4] > 0);
}
#[test]
fn projected_quads_combine_the_active_path_clip() {
    const WIDTH: usize = 16;
    const HEIGHT: usize = 8;
    let quad = [
        Point::new(0, 0),
        Point::new(WIDTH as i32, 0),
        Point::new(WIDTH as i32, HEIGHT as i32),
        Point::new(0, HEIGHT as i32),
    ];
    let clip = Rect::new(0, 0, WIDTH as i32, HEIGHT as i32);
    let mut mask = [0u8; WIDTH * HEIGHT];
    for row in mask.chunks_exact_mut(WIDTH) {
        row[..WIDTH / 2].fill(255);
    }

    let mut fill_pixels = [0u8; WIDTH * HEIGHT * 4];
    let mut fill_target = Texture::new(
        &mut fill_pixels,
        WIDTH as u16,
        HEIGHT as u16,
        ColorFormat::RGBA8888,
    )
    .expect("valid pixel storage");
    fill_rect_quad(
        &mut fill_target.pixels_mut().unwrap(),
        &quad,
        clip,
        &Color::rgb(220, 20, 30),
        Fixed::ZERO,
        Fixed::from_int(WIDTH as i32),
        Fixed::from_int(HEIGHT as i32),
        255,
        Some(&mask),
    );
    assert_eq!(fill_target.read_pixels().unwrap().get_pixel(4, 4).r, 220);
    assert_eq!(fill_target.read_pixels().unwrap().get_pixel(12, 4).a, 0);

    let source_pixels = [255u8; WIDTH * HEIGHT * 4];
    let source = Texture::from_ref(
        &source_pixels,
        WIDTH as u16,
        HEIGHT as u16,
        ColorFormat::RGBA8888,
    )
    .expect("valid pixel storage");
    let mut blit_pixels = [0u8; WIDTH * HEIGHT * 4];
    let mut blit_target = Texture::new(
        &mut blit_pixels,
        WIDTH as u16,
        HEIGHT as u16,
        ColorFormat::RGBA8888,
    )
    .expect("valid pixel storage");
    blit_quad(
        &mut blit_target.pixels_mut().unwrap(),
        &source.read_pixels().unwrap(),
        Rect::new(0, 0, source.width, source.height),
        &quad,
        clip,
        Point::new(WIDTH as i32, HEIGHT as i32),
        Fixed::ZERO,
        255,
        CompositeMode::SourceOver,
        Some(&mask),
    );
    assert_eq!(blit_target.read_pixels().unwrap().get_pixel(4, 4).a, 255);
    assert_eq!(blit_target.read_pixels().unwrap().get_pixel(12, 4).a, 0);

    let mut stroke_pixels = [0u8; WIDTH * HEIGHT * 4];
    let mut stroke_target = Texture::new(
        &mut stroke_pixels,
        WIDTH as u16,
        HEIGHT as u16,
        ColorFormat::RGBA8888,
    )
    .expect("valid pixel storage");
    stroke_rect_quad(
        &mut stroke_target.pixels_mut().unwrap(),
        &quad,
        clip,
        &Color::rgb(20, 220, 30),
        Fixed::from_int(2),
        Fixed::ZERO,
        255,
        Some(&mask),
    );
    assert!(stroke_target.read_pixels().unwrap().get_pixel(4, 0).g > 0);
    assert_eq!(stroke_target.read_pixels().unwrap().get_pixel(12, 0).a, 0);
}
#[test]
fn projective_glyph_run_renders_without_an_intermediate_surface() {
    let mut pixels = vec![0u8; 32 * 16 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 32, 16, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let font = crate::render::font::Font::default();
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        crate::render::font::GlyphId::new(65),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    let command = DrawCommand::GlyphRun {
        pos: Point::new(8, 4),
        transform: Transform::IDENTITY,
        glyphs: &glyphs,
        font: &font,
        color: Color::rgb(255, 255, 255),
        style: crate::render::GlyphStyle::PLAIN,
        opa: 255,
    };
    let projective = Transform3D::rotate_y_perspective(Fixed::from_int(18), Fixed::from_int(400));

    assert_eq!(
        renderer.draw_projective(&command, &Rect::new(0, 0, 32, 16), &projective),
        Ok(())
    );
    assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] != 0));
}
#[test]
fn projective_glyph_run_rejects_ink_behind_near_plane() {
    let mut pixels = vec![0u8; 16 * 16 * 4];
    let before = pixels.clone();
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let font = crate::render::font::Font::default();
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        crate::render::font::GlyphId::new(65),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    let command = DrawCommand::GlyphRun {
        pos: Point::ZERO,
        transform: Transform::IDENTITY,
        glyphs: &glyphs,
        font: &font,
        color: Color::rgb(255, 255, 255),
        style: crate::render::GlyphStyle::PLAIN,
        opa: 255,
    };
    let projective = Transform3D {
        m20: crate::types::Fixed64::ONE,
        m22: crate::types::Fixed64::from_int(-4),
        ..Transform3D::IDENTITY
    };

    assert_eq!(
        renderer.draw_projective(&command, &Rect::new(0, 0, 16, 16), &projective),
        Err(RenderError::InvalidGeometry)
    );
    assert_eq!(pixels, before);
}
#[test]
fn projective_fill_rejects_singular_geometry_before_writing() {
    let mut pixels = vec![0u8; 8 * 8 * 4];
    let before = pixels.clone();
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let command = DrawCommand::Fill {
        area: Rect::new(0, 0, 8, 8),
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(255, 255, 255),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let projective = Transform3D {
        m22: crate::types::Fixed64::ZERO,
        ..Transform3D::IDENTITY
    };

    assert_eq!(
        renderer.draw_projective(&command, &Rect::new(0, 0, 8, 8), &projective),
        Err(RenderError::InvalidGeometry)
    );
    assert_eq!(pixels, before);
}
#[test]
fn projective_solid_path_flattens_into_the_software_target() {
    let mut pixels = vec![0u8; 8 * 8 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let path = Path::rect(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        Fixed::from_int(4),
    );
    let paint = Paint::Color(Color::rgb(255, 255, 255).into());
    let command = DrawCommand::FillPath {
        path: &path,
        transform: Transform::IDENTITY,
        paint: &paint,
        opa: 255,
        fill_rule: crate::render::raster::FillRule::NonZero,
    };

    assert_eq!(
        renderer.draw_projective(
            &command,
            &Rect::new(0, 0, 8, 8),
            &Transform3D::translate(Fixed::from_int(2), Fixed::ONE),
        ),
        Ok(())
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(3, 2),
        Color::rgb(255, 255, 255)
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(1, 2),
        Color::rgba(0, 0, 0, 0)
    );
}
#[test]
fn projective_gradient_path_samples_back_in_paint_space() {
    use crate::render::paint::{GradientStop, GradientUnits, LinearGradient, SpreadMode};
    use alloc::borrow::Cow;

    let mut pixels = vec![0u8; 16 * 8 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 16, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let path = Path::rect(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(8),
        Fixed::from_int(4),
    );
    let paint = Paint::LinearGradient(LinearGradient {
        start: crate::types::Point::new(crate::types::Fixed::ZERO, crate::types::Fixed::ZERO),
        end: crate::types::Point::new(crate::types::Fixed::ONE, crate::types::Fixed::ZERO),
        stops: Cow::Owned(vec![
            GradientStop {
                offset: crate::types::Fixed::ZERO,
                color: crate::types::Color::rgb(0, 20, 240),
            },
            GradientStop {
                offset: crate::types::Fixed::ONE,
                color: crate::types::Color::rgb(240, 20, 0),
            },
        ]),
        spread: SpreadMode::Pad,
        units: GradientUnits::ObjectBoundingBox,
        transform: crate::types::Transform::IDENTITY,
    });
    let command = DrawCommand::FillPath {
        path: &path,
        transform: Transform::IDENTITY,
        paint: &paint,
        opa: 255,
        fill_rule: crate::render::raster::FillRule::NonZero,
    };
    let clip = Rect::new(0, 0, 16, 8);
    let projection = Transform3D::translate(Fixed::from_int(3), Fixed::from_int(2));

    assert_eq!(
        renderer.route(&DrawRequest::new(&command, clip).with_projective(projection)),
        Ok(RenderRoute::Native)
    );
    renderer
        .draw_request(&DrawRequest::new(&command, clip).with_projective(projection))
        .unwrap();
    let left = renderer.target.read_pixels().unwrap().get_pixel(4, 3);
    let right = renderer.target.read_pixels().unwrap().get_pixel(9, 3);
    assert!(left.b > left.r);
    assert!(right.r > right.b);
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(1, 3),
        Color::rgba(0, 0, 0, 0)
    );
}
#[test]
fn projective_solid_stroke_uses_the_retained_outline() {
    let mut pixels = vec![0u8; 12 * 8 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 12, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let mut path = Path::new();
    path.move_to(Point::new(1, 2)).line_to(Point::new(7, 2));
    let paint = Paint::Color(Color::rgb(240, 120, 40).into());
    let command = DrawCommand::StrokePath {
        path: &path,
        transform: Transform::IDENTITY,
        paint: &paint,
        width: Fixed::from_int(2),
        opa: 255,
        line_cap: crate::render::raster::LineCap::Butt,
        line_join: crate::render::raster::LineJoin::Miter,
        miter_limit: Fixed::from_int(4),
        dash: &[],
    };
    let projection = Transform3D::translate(Fixed::from_int(2), Fixed::ONE);

    assert_eq!(
        renderer.draw_projective(&command, &Rect::new(0, 0, 12, 8), &projection),
        Ok(())
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(5, 3),
        Color::rgb(240, 120, 40)
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(1, 3),
        Color::rgba(0, 0, 0, 0)
    );
}
#[test]
fn projective_gradient_stroke_preserves_its_color_axis() {
    use crate::render::paint::{GradientStop, GradientUnits, LinearGradient, SpreadMode};
    use alloc::borrow::Cow;

    let mut pixels = vec![0u8; 16 * 8 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 16, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let mut path = Path::new();
    path.move_to(Point::new(1, 3)).line_to(Point::new(9, 3));
    let paint = Paint::LinearGradient(LinearGradient {
        start: crate::types::Point::new(crate::types::Fixed::ZERO, crate::types::Fixed::ZERO),
        end: crate::types::Point::new(crate::types::Fixed::ONE, crate::types::Fixed::ZERO),
        stops: Cow::Owned(vec![
            GradientStop {
                offset: crate::types::Fixed::ZERO,
                color: crate::types::Color::rgb(10, 240, 40),
            },
            GradientStop {
                offset: crate::types::Fixed::ONE,
                color: crate::types::Color::rgb(240, 20, 180),
            },
        ]),
        spread: SpreadMode::Pad,
        units: GradientUnits::ObjectBoundingBox,
        transform: crate::types::Transform::IDENTITY,
    });
    let command = DrawCommand::StrokePath {
        path: &path,
        transform: Transform::IDENTITY,
        paint: &paint,
        width: Fixed::from_int(2),
        opa: 255,
        line_cap: crate::render::raster::LineCap::Butt,
        line_join: crate::render::raster::LineJoin::Miter,
        miter_limit: Fixed::from_int(4),
        dash: &[],
    };
    let clip = Rect::new(0, 0, 16, 8);
    let projection = Transform3D::translate(Fixed::from_int(3), Fixed::ONE);

    renderer
        .draw_request(&DrawRequest::new(&command, clip).with_projective(projection))
        .unwrap();
    let left = renderer.target.read_pixels().unwrap().get_pixel(5, 4);
    let right = renderer.target.read_pixels().unwrap().get_pixel(10, 4);
    assert!(left.g > left.r);
    assert!(right.r > right.g);
}
#[test]
fn projective_line_uses_stroke_geometry_without_a_path_allocation() {
    let mut pixels = vec![0u8; 12 * 8 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 12, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let command = DrawCommand::Line {
        p1: Point::new(1, 2),
        p2: Point::new(7, 2),
        transform: Transform::IDENTITY,
        color: Color::rgb(80, 180, 250),
        width: Fixed::from_int(2),
        opa: 255,
    };
    let clip = Rect::new(0, 0, 12, 8);
    let projection = Transform3D::translate(Fixed::from_int(2), Fixed::ONE);

    assert_eq!(
        renderer.route(&DrawRequest::new(&command, clip).with_projective(projection)),
        Ok(RenderRoute::Native)
    );
    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&command, clip).with_projective(projection)),
        Ok(())
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(5, 3),
        Color::rgb(80, 180, 250)
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(1, 3),
        Color::rgba(0, 0, 0, 0)
    );
}
#[test]
fn projective_arc_reuses_primitive_path_storage() {
    let mut pixels = vec![0u8; 16 * 16 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let command = DrawCommand::Arc {
        center: Point::new(6, 6),
        transform: Transform::IDENTITY,
        radius: Fixed::from_int(4),
        start_angle: Fixed::ZERO,
        end_angle: Fixed::from_int(180),
        color: Color::rgb(250, 190, 70),
        width: Fixed::from_int(2),
        opa: 255,
    };
    let clip = Rect::new(0, 0, 16, 16);
    let projection = Transform3D::translate(Fixed::ONE, Fixed::from_int(2));

    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&command, clip).with_projective(projection)),
        Ok(())
    );
    let capacity = renderer
        .scratch
        .path
        .as_deref()
        .expect("path scratch allocated")
        .primitive_path
        .command_capacity();
    assert!(capacity >= 3);
    assert!(
        renderer
            .target
            .read_pixels()
            .unwrap()
            .bytes()
            .chunks_exact(4)
            .any(|pixel| pixel[3] != 0)
    );

    renderer.target.pixels_mut().unwrap().bytes_mut().fill(0);
    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&command, clip).with_projective(projection)),
        Ok(())
    );
    assert_eq!(
        renderer
            .scratch
            .path
            .as_deref()
            .expect("path scratch allocated")
            .primitive_path
            .command_capacity(),
        capacity
    );
}
#[test]
fn projective_clip_masks_following_draws() {
    let mut pixels = vec![0u8; 8 * 8 * 4];
    let mut renderer = SwRenderer::new(
        Texture::new(&mut pixels, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let path = Path::rect(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        Fixed::from_int(4),
    );
    let clip = Rect::new(0, 0, 8, 8);
    let push = DrawCommand::PushClip {
        path: &path,
        transform: Transform::translate(Fixed::ONE, Fixed::ONE),
        fill_rule: crate::render::raster::FillRule::NonZero,
    };
    let fill = DrawCommand::Fill {
        area: clip,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(120, 180, 240),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let projection = Transform3D::translate(Fixed::ONE, Fixed::ZERO);

    renderer
        .draw_request(&DrawRequest::new(&push, clip).with_projective(projection))
        .unwrap();
    renderer
        .draw_request(&DrawRequest::new(&fill, clip))
        .unwrap();
    renderer
        .draw_request(&DrawRequest::new(&DrawCommand::PopClip, clip).with_projective(projection))
        .unwrap();

    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(3, 2),
        Color::rgb(120, 180, 240)
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(1, 2),
        Color::rgba(0, 0, 0, 0)
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(6, 2),
        Color::rgba(0, 0, 0, 0)
    );
}
#[test]
fn affine_line_and_border_match_stroked_and_inward_ring_paths() {
    let transform = Transform::rotate_deg(Fixed::from_int(15));
    let color = Color::rgb(80, 220, 150);
    let paint = Paint::Color(color.into());
    let width = Fixed::from_int(2);
    let p1 = Point::new(16, 8);
    let p2 = Point::new(36, 26);
    let mut segment = Path::new();
    segment.move_to(p1).line_to(p2);
    let render = |cmd: &DrawCommand<'_>| {
        let mut pixels = vec![0; 48 * 48 * 4];
        let mut sw =
            SwRenderer::new(Texture::new(&mut pixels, 48, 48, ColorFormat::RGBA8888).unwrap());
        sw.draw_request(&DrawRequest::new(cmd, Rect::new(8, 8, 24, 27)))
            .unwrap();
        pixels
    };
    let expected_line = render(&DrawCommand::StrokePath {
        path: &segment,
        transform,
        paint: &paint,
        width,
        opa: 210,
        line_cap: crate::render::raster::LineCap::Butt,
        line_join: crate::render::raster::LineJoin::Miter,
        miter_limit: Fixed::from_int(4),
        dash: &[],
    });
    assert!(expected_line.iter().any(|&b| b != 0));
    assert_eq!(
        render(&DrawCommand::Line {
            p1,
            p2,
            color,
            width,
            transform,
            opa: 210,
        }),
        expected_line
    );

    let area = Rect::new(16, 8, 24, 22);
    let radius = Fixed::from_int(6);
    let ring = Path::from_owned(
        crate::render::path::inward_border_ring_commands(area, width, radius)
            .unwrap()
            .commands()
            .to_vec(),
    );
    let expected_border = render(&DrawCommand::FillPath {
        path: &ring,
        transform,
        paint: &paint,
        opa: 210,
        fill_rule: crate::render::raster::FillRule::EvenOdd,
    });
    assert!(expected_border.iter().any(|&b| b != 0));
    assert_eq!(
        render(&DrawCommand::Border {
            area,
            radius,
            color,
            width,
            transform,
            quad: None,
            opa: 210,
        }),
        expected_border
    );

    // Zero/negative width is a no-op; `width * 2 >= min(w, h)` matches solid fill.
    assert!(
        render(&DrawCommand::Border {
            area,
            radius,
            color,
            width: Fixed::ZERO,
            transform,
            quad: None,
            opa: 255,
        })
        .iter()
        .all(|&b| b == 0)
    );
    let outer_path = Path::rounded_rect(area.x, area.y, area.w, area.h, radius);
    let full_fill = render(&DrawCommand::FillPath {
        path: &outer_path,
        paint: &paint,
        transform,
        opa: 255,
        fill_rule: crate::render::raster::FillRule::EvenOdd,
    });
    assert_eq!(
        render(&DrawCommand::Border {
            area,
            radius,
            color,
            width: Fixed::from_int(12),
            transform,
            quad: None,
            opa: 255,
        }),
        full_fill
    );

    // Verify stack-allocated quad border ring helper across normal, thick, and zero widths.
    let q = [
        Point::new(0, 0),
        Point::new(20, 0),
        Point::new(20, 12),
        Point::new(0, 12),
    ];
    assert!(
        crate::render::path::inward_quad_border_ring_commands(&q, Fixed::ZERO, Fixed::ZERO)
            .is_none()
    );
    let hollow =
        crate::render::path::inward_quad_border_ring_commands(&q, Fixed::from_int(2), Fixed::ZERO)
            .unwrap();
    assert_eq!(hollow.commands().len(), 10);
    let solid =
        crate::render::path::inward_quad_border_ring_commands(&q, Fixed::from_int(8), Fixed::ZERO)
            .unwrap();
    assert_eq!(solid.commands().len(), 5);
}
#[test]
fn affine_factory_preserves_quads_and_rejects_projection_before_writes() {
    use crate::render::{FullFrameFactory, SwRendererFactory};
    use crate::surface::framebuf::FramebufSurface;

    let mut surface = FramebufSurface::new(24, 24, |_, _| {});
    let viewport = Viewport::new(24, 24, Fixed::ONE);
    let area = Rect::new(5, 5, 10, 10);
    let clip = Rect::new(0, 0, 24, 24);
    let transform = Transform::rotate_deg(Fixed::from_int(12));
    let color = Color::rgb(90, 40, 10);
    let mut factory = SwRendererFactory::affine();
    let mut sw = factory.make(&mut surface, &viewport);
    assert!(!sw.software_rasterizer().supports_projective());
    let mut full = SwRenderer::new(Texture::owned(24, 24, ColorFormat::RGBA8888).unwrap());
    assert!(full.software_rasterizer().supports_projective());
    for quad in [None, Some(transform.apply_rect(area))] {
        let command = DrawCommand::Fill {
            area,
            transform,
            quad,
            color,
            radius: Fixed::ONE,
            opa: 255,
        };
        let request = DrawRequest::new(&command, clip);
        full.draw_request(&request).unwrap();
        sw.draw_request(&request).unwrap();
        assert_eq!(sw.target.read_pixels().unwrap().get_pixel(9, 9), color);
        assert_eq!(
            sw.target.read_pixels().unwrap().bytes(),
            full.target.read_pixels().unwrap().bytes()
        );
    }
    let cmd = DrawCommand::Fill {
        area,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(5, 10, 200),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let request = DrawRequest::new(&cmd, clip)
        .with_projective(Transform3D::translate(Fixed::ONE, Fixed::ONE));
    let rejected = RenderError::Unsupported(RenderFeature::ProjectiveGeometry);
    assert_eq!(sw.route(&request), Err(rejected));
    assert_eq!(sw.draw_request(&request), Err(rejected));
    let region = sw.plan_scope(&clip).unwrap();
    assert_eq!(
        sw.render_scope(region, &mut |inner| {
            assert!(!inner.software_rasterizer().supports_projective());
            inner.draw_request(&request)
        }),
        Err(rejected)
    );
    assert_eq!(
        sw.target.read_pixels().unwrap().bytes(),
        full.target.read_pixels().unwrap().bytes()
    );
    full.draw_request(&request).unwrap();
    assert_eq!(
        full.target.read_pixels().unwrap().get_pixel(9, 9),
        Color::rgb(5, 10, 200)
    );
}

#[test]
fn axis_aligned_scaled_quad_blit_matches_direct_blit_across_qualities_and_formats() {
    let mut src_rgba = std::vec![0u8; 32 * 16 * 4];
    for y in 0..16 {
        for x in 0..32 {
            let i = (y * 32 + x) * 4;
            src_rgba[i] = (40 + x * 6) as u8;
            src_rgba[i + 1] = (30 + y * 12) as u8;
            src_rgba[i + 2] = (200 - x * 3) as u8;
            src_rgba[i + 3] = if (x < 2 || x >= 30) && (y < 2 || y >= 14) {
                0
            } else if x == 2 || x == 29 {
                128
            } else {
                255
            };
        }
    }
    let area = Rect::new(
        Fixed::from_int(4),
        Fixed::from_int(6),
        Fixed::from_int(16),
        Fixed::from_int(8),
    );
    let clip = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(32),
        Fixed::from_int(24),
    );
    let viewport = Viewport::new(64, 48, Fixed::from_int(2));

    for (fmt, quality) in [
        (ColorFormat::RGB565, SwQuality::CRISP),
        (ColorFormat::RGBA8888, SwQuality::STANDARD),
    ] {
        for radius in [Fixed::ZERO, Fixed::from_int(3)] {
            for target_origin in [(0u16, 0u16), (4u16, 6u16)] {
                for (scale_num, tx_num, ty_num, opa) in [
                    (240, 64, 96, 150u8),  // 0.9375x + fractional slide + fade
                    (264, 128, 32, 210u8), // 1.03125x spring overshoot + fade
                    (256, 80, 144, 255u8), // 1.0x fractional slide opaque
                ] {
                    let tf =
                        Transform::translate(Fixed::from_bits(tx_num), Fixed::from_bits(ty_num))
                            .compose(&Transform::scale(
                                Fixed::from_bits(scale_num),
                                Fixed::from_bits(scale_num),
                            ));
                    let corners = tf.apply_rect(area);
                    let direct_pos = corners[0];
                    let direct_size =
                        Point::new(corners[1].x - corners[0].x, corners[2].y - corners[0].y);
                    let scale_factor = crate::types::Fixed64::from_fixed(direct_size.x)
                        / crate::types::Fixed64::from_fixed(area.w);
                    let direct_radius =
                        (crate::types::Fixed64::from_fixed(radius.min(area.w / 2).min(area.h / 2))
                            * scale_factor)
                            .to_fixed()
                            .min(direct_size.x / 2)
                            .min(direct_size.y / 2);

                    let mut quad_buf = std::vec![0x33u8; 64 * 48 * fmt.bytes_per_pixel()];
                    let mut direct_buf = quad_buf.clone();
                    {
                        let quad_surf =
                            Texture::new(&mut quad_buf, 64, 48, fmt).expect("quad target");
                        let direct_surf =
                            Texture::new(&mut direct_buf, 64, 48, fmt).expect("direct target");
                        let rast = SwRasterizer::AFFINE.with_quality(quality);
                        let mut rq = rast.renderer(quad_surf);
                        rq.viewport = viewport;
                        rq.target_origin = target_origin;
                        let mut rd = rast.renderer(direct_surf);
                        rd.viewport = viewport;
                        rd.target_origin = target_origin;

                        let src_tex =
                            Texture::from_ref(&src_rgba, 32, 16, ColorFormat::RGBA8888).unwrap();
                        let cmd_quad = DrawCommand::Blit {
                            pos: Point::new(area.x, area.y),
                            size: Point::new(area.w, area.h),
                            transform: tf,
                            quad: Some(corners),
                            texture: &src_tex,
                            src_rect: None,
                            opa,
                            radius,
                            composite: CompositeMode::SourceOver,
                        };
                        let cmd_direct = DrawCommand::Blit {
                            pos: direct_pos,
                            size: direct_size,
                            transform: Transform::IDENTITY,
                            quad: None,
                            texture: &src_tex,
                            src_rect: None,
                            opa,
                            radius: direct_radius,
                            composite: CompositeMode::SourceOver,
                        };
                        let allocs = crate::test_support::tracked_allocations(|| {
                            rq.draw_request(&DrawRequest::new(&cmd_quad, clip)).unwrap();
                        });
                        assert_eq!(allocs, 0);
                        rd.draw_request(&DrawRequest::new(&cmd_direct, clip))
                            .unwrap();
                    }
                    assert_eq!(
                        quad_buf, direct_buf,
                        "axis-aligned quad blit must match direct blit for {fmt:?} quality={quality:?} r={radius} origin={target_origin:?} scale={scale_num} opa={opa}"
                    );
                }
            }
        }
    }
}

#[test]
fn blit_quad_affine_stepper_and_fractional_interior_match_scalar_reference() {
    let mut src_rgba = std::vec![0u8; 20 * 14 * 4];
    for y in 0..14 {
        for x in 0..20 {
            let i = (y * 20 + x) * 4;
            src_rgba[i] = (30 + x * 10) as u8;
            src_rgba[i + 1] = (20 + y * 15) as u8;
            src_rgba[i + 2] = (240 - x * 6) as u8;
            src_rgba[i + 3] = if x == 0 && y == 0 {
                0
            } else if x == 19 {
                140
            } else {
                255
            };
        }
    }
    let src_tex = Texture::from_ref(&src_rgba, 20, 14, ColorFormat::RGBA8888).unwrap();
    let src = src_tex.read_pixels().unwrap();
    let src_rect = Rect::new(0, 0, 20, 14);
    let local_size = Point::new(Fixed::from_int(20), Fixed::from_int(14));
    let clip = Rect::new(0, 0, 48, 48);
    let all_opaque_mask = std::vec![255u8; 48 * 48];

    // 1) Rotated affine quad (exercises HoistedInvW AffineRowStepper)
    let rot = Transform::translate(Fixed::from_int(24), Fixed::from_int(24))
        .compose(&Transform::rotate_deg(Fixed::from_int(21)))
        .compose(&Transform::scale(
            Fixed::from_f32(1.15),
            Fixed::from_f32(0.92),
        ))
        .compose(&Transform::translate(
            Fixed::from_int(-10),
            Fixed::from_int(-7),
        ));
    let rotated_q = rot.apply_rect(Rect::new(0, 0, 20, 14));

    // 2) Fractional axis-aligned quad (exercises fractional_axis_rect fast interior span)
    let frac_q = [
        Point::new(
            Fixed::from_bits(7 * 256 + 96),
            Fixed::from_bits(9 * 256 + 160),
        ),
        Point::new(
            Fixed::from_bits(29 * 256 + 48),
            Fixed::from_bits(9 * 256 + 160),
        ),
        Point::new(
            Fixed::from_bits(29 * 256 + 48),
            Fixed::from_bits(24 * 256 + 208),
        ),
        Point::new(
            Fixed::from_bits(7 * 256 + 96),
            Fixed::from_bits(24 * 256 + 208),
        ),
    ];

    // 3) 180-deg + tilt quad (exercises negative step_x / step_y in AffineRowStepper)
    let rot_neg = Transform::translate(Fixed::from_int(24), Fixed::from_int(24))
        .compose(&Transform::rotate_deg(Fixed::from_int(157)))
        .compose(&Transform::translate(
            Fixed::from_int(-10),
            Fixed::from_int(-7),
        ));
    let rotated_neg_q = rot_neg.apply_rect(Rect::new(0, 0, 20, 14));

    // 4) Sub-1px degenerate fractional rect (fx0 > fx1 / fy0 > fy1 guard)
    let tiny_frac_q = [
        Point::new(
            Fixed::from_bits(12 * 256 + 64),
            Fixed::from_bits(14 * 256 + 80),
        ),
        Point::new(
            Fixed::from_bits(12 * 256 + 220),
            Fixed::from_bits(14 * 256 + 80),
        ),
        Point::new(
            Fixed::from_bits(12 * 256 + 220),
            Fixed::from_bits(14 * 256 + 210),
        ),
        Point::new(
            Fixed::from_bits(12 * 256 + 64),
            Fixed::from_bits(14 * 256 + 210),
        ),
    ];

    for fmt in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        for (q_name, q) in [
            ("rotated", &rotated_q),
            ("rotated_neg", &rotated_neg_q),
            ("fractional_axis", &frac_q),
            ("tiny_frac", &tiny_frac_q),
        ] {
            for opa in [160u8, 255] {
                let mut fast_buf = std::vec![0x2Au8; 48 * 48 * fmt.bytes_per_pixel()];
                let mut ref_buf = fast_buf.clone();
                {
                    let mut fast_tex = Texture::new(&mut fast_buf, 48, 48, fmt).unwrap();
                    let mut ref_tex = Texture::new(&mut ref_buf, 48, 48, fmt).unwrap();
                    // `clip_mask: None` exercises the fast `blit_quad_interior_span` + `AffineRowStepper`;
                    // `clip_mask: Some(&all_opaque_mask)` forces the scalar `blit_quad_edge_pixels` oracle.
                    blit_quad(
                        &mut fast_tex.pixels_mut().unwrap(),
                        &src,
                        src_rect,
                        q,
                        clip,
                        local_size,
                        Fixed::ZERO,
                        opa,
                        CompositeMode::SourceOver,
                        None,
                    );
                    blit_quad(
                        &mut ref_tex.pixels_mut().unwrap(),
                        &src,
                        src_rect,
                        q,
                        clip,
                        local_size,
                        Fixed::ZERO,
                        opa,
                        CompositeMode::SourceOver,
                        Some(&all_opaque_mask),
                    );
                }
                assert_eq!(
                    fast_buf, ref_buf,
                    "blit_quad fast interior must be bit-exact with scalar oracle ({fmt:?}, {q_name}, opa={opa})"
                );
            }
        }
    }
}

#[test]
fn affine_row_stepper_wide_fallback_avoids_wrap_and_mul_overflow() {
    use super::quad::{AffineRowStepper, BlitAffine};
    use crate::types::Fixed64;

    // 1) UnitW with bx = 2^32 (triggers Wide fallback): must NEVER wrap modulo 2^32 to sx = 0!
    let mut s_pos = AffineRowStepper::new(
        Fixed64::from_int(1i64 << 32),
        Fixed64::from_int(3),
        Fixed64::ONE,
        Fixed64::ZERO,
        BlitAffine::UnitW,
        4,
    );
    assert!(matches!(s_pos, AffineRowStepper::Wide { .. }));
    assert_eq!(s_pos.next_coords(16, 16, false), None);
    assert_eq!(s_pos.next_coords(16, 16, true), Some((15, 3)));

    // 2) UnitW with negative huge bx = -(2^32): must return None un-clamped and 0 clamped.
    let mut s_neg = AffineRowStepper::new(
        Fixed64::from_int(-(1i64 << 32)),
        Fixed64::from_int(5),
        Fixed64::ONE,
        Fixed64::ZERO,
        BlitAffine::UnitW,
        4,
    );
    assert!(matches!(s_neg, AffineRowStepper::Wide { .. }));
    assert_eq!(s_neg.next_coords(16, 16, false), None);
    assert_eq!(s_neg.next_coords(16, 16, true), Some((0, 5)));

    // 3) HoistedInvW where `bx * inv_w` overflows plain i64 (`Fixed64::mul`):
    //    must not panic in debug or wrap in release!
    let huge_inv_w = Fixed64::from_int(1i64 << 24);
    let mut s_mul = AffineRowStepper::new(
        Fixed64::from_int(1i64 << 24),
        Fixed64::from_int(1),
        Fixed64::ONE,
        Fixed64::ZERO,
        BlitAffine::HoistedInvW(huge_inv_w),
        4,
    );
    assert!(matches!(s_mul, AffineRowStepper::Wide { .. }));
    assert_eq!(s_mul.next_coords(16, 16, false), None);
    assert_eq!(s_mul.next_coords(16, 16, true), Some((15, 15)));

    // 4) HoistedInvW whose initial coordinate is in-bounds (2, 4) while x_end overflows i64:
    //    enters Wide and still returns the exact in-bounds coordinate on the first sample.
    let mut s_in_bounds = AffineRowStepper::new(
        Fixed64::from_int(2),
        Fixed64::from_int(4),
        Fixed64::from_int(1i64 << 31),
        Fixed64::ZERO,
        BlitAffine::HoistedInvW(Fixed64::ONE),
        4,
    );
    assert!(matches!(s_in_bounds, AffineRowStepper::Wide { .. }));
    assert_eq!(s_in_bounds.next_coords(16, 16, false), Some((2, 4)));
    assert_eq!(s_in_bounds.next_coords(16, 16, false), None);
}

#[test]
fn fill_and_stroke_quad_fast_interiors_are_bit_exact_with_scalar_reference() {
    let clip = Rect::new(0, 0, 80, 80);
    let all_opaque_mask = std::vec![255u8; 80 * 80];
    let color = Color::rgba(72, 168, 245, 220);

    // Perspective trapezoid + rotated diamond covering non-axis edges and corner wedges.
    let persp_q = [
        Point::new(Fixed::from_f32(14.3), Fixed::from_f32(10.6)),
        Point::new(Fixed::from_f32(66.8), Fixed::from_f32(16.2)),
        Point::new(Fixed::from_f32(72.4), Fixed::from_f32(69.5)),
        Point::new(Fixed::from_f32(8.7), Fixed::from_f32(62.1)),
    ];
    let diamond_q = [
        Point::new(Fixed::from_f32(40.0), Fixed::from_f32(6.5)),
        Point::new(Fixed::from_f32(73.5), Fixed::from_f32(40.0)),
        Point::new(Fixed::from_f32(40.0), Fixed::from_f32(73.5)),
        Point::new(Fixed::from_f32(6.5), Fixed::from_f32(40.0)),
    ];

    for fmt in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        for (name, q) in [("persp", &persp_q), ("diamond", &diamond_q)] {
            for radius in [Fixed::ZERO, Fixed::from_int(8), Fixed::from_int(26)] {
                for opa in [140u8, 255] {
                    // 1. fill_rect_quad: clip_mask=None (fast span) vs Some(255) (scalar oracle).
                    let mut fast_fill = std::vec![0x1Cu8; 80 * 80 * fmt.bytes_per_pixel()];
                    let mut ref_fill = fast_fill.clone();
                    {
                        let mut ft = Texture::new(&mut fast_fill, 80, 80, fmt).unwrap();
                        let mut rt = Texture::new(&mut ref_fill, 80, 80, fmt).unwrap();
                        fill_rect_quad(
                            &mut ft.pixels_mut().unwrap(),
                            q,
                            clip,
                            &color,
                            radius,
                            Fixed::from_int(52),
                            Fixed::from_int(52),
                            opa,
                            None,
                        );
                        fill_rect_quad(
                            &mut rt.pixels_mut().unwrap(),
                            q,
                            clip,
                            &color,
                            radius,
                            Fixed::from_int(52),
                            Fixed::from_int(52),
                            opa,
                            Some(&all_opaque_mask),
                        );
                    }
                    assert_eq!(
                        fast_fill, ref_fill,
                        "fill_rect_quad fast interior must be bit-exact ({fmt:?}, {name}, r={radius:?}, opa={opa})"
                    );

                    // 2. stroke_rect_quad: O(perimeter) skip must match scalar pixel-for-pixel.
                    let mut fast_stroke = std::vec![0x1Cu8; 80 * 80 * fmt.bytes_per_pixel()];
                    let mut ref_stroke = fast_stroke.clone();
                    {
                        let mut ft = Texture::new(&mut fast_stroke, 80, 80, fmt).unwrap();
                        let mut rt = Texture::new(&mut ref_stroke, 80, 80, fmt).unwrap();
                        stroke_rect_quad(
                            &mut ft.pixels_mut().unwrap(),
                            q,
                            clip,
                            &color,
                            Fixed::from_f32(2.5),
                            radius,
                            opa,
                            None,
                        );
                        stroke_rect_quad(
                            &mut rt.pixels_mut().unwrap(),
                            q,
                            clip,
                            &color,
                            Fixed::from_f32(2.5),
                            radius,
                            opa,
                            Some(&all_opaque_mask),
                        );
                    }
                    assert_eq!(
                        fast_stroke, ref_stroke,
                        "stroke_rect_quad skip must be bit-exact ({fmt:?}, {name}, r={radius:?}, opa={opa})"
                    );
                }
            }
        }
    }
}

#[test]
fn projective_blit_quad_subdivided_interior_matches_scalar_reference() {
    let mut src_rgba = std::vec![0u8; 48 * 48 * 4];
    for y in 0..48 {
        for x in 0..48 {
            let i = (y * 48 + x) * 4;
            src_rgba[i] = (x * 5) as u8;
            src_rgba[i + 1] = (y * 5) as u8;
            src_rgba[i + 2] = 180;
            src_rgba[i + 3] = 255;
        }
    }
    let src_tex = Texture::from_ref(&src_rgba, 48, 48, ColorFormat::RGBA8888).unwrap();
    let src = src_tex.read_pixels().unwrap();
    let src_rect = Rect::new(0, 0, 48, 48);
    let local_size = Point::new(Fixed::from_int(48), Fixed::from_int(48));
    let clip = Rect::new(0, 0, 96, 96);
    let all_opaque_mask = std::vec![255u8; 96 * 96];

    // Moderate 3D tilt (comparable to studio 3D exploded view).
    let persp_q = [
        Point::new(Fixed::from_f32(16.0), Fixed::from_f32(12.0)),
        Point::new(Fixed::from_f32(82.0), Fixed::from_f32(18.0)),
        Point::new(Fixed::from_f32(76.0), Fixed::from_f32(84.0)),
        Point::new(Fixed::from_f32(10.0), Fixed::from_f32(76.0)),
    ];

    for radius in [Fixed::ZERO, Fixed::from_int(12), Fixed::from_int(24)] {
        for opa in [235u8, 255] {
            let mut fast_buf = std::vec![0x14u8; 96 * 96 * 4];
            let mut ref_buf = fast_buf.clone();
            {
                let mut ft = Texture::new(&mut fast_buf, 96, 96, ColorFormat::RGBA8888).unwrap();
                let mut rt = Texture::new(&mut ref_buf, 96, 96, ColorFormat::RGBA8888).unwrap();
                blit_quad(
                    &mut ft.pixels_mut().unwrap(),
                    &src,
                    src_rect,
                    &persp_q,
                    clip,
                    local_size,
                    radius,
                    opa,
                    CompositeMode::SourceOver,
                    None,
                );
                blit_quad(
                    &mut rt.pixels_mut().unwrap(),
                    &src,
                    src_rect,
                    &persp_q,
                    clip,
                    local_size,
                    radius,
                    opa,
                    CompositeMode::SourceOver,
                    Some(&all_opaque_mask),
                );
            }
            // Smooth gradient (5 units/texel): 16px projective subdivision must match
            // exact per-pixel divide within <= 1 texel (<= 8 RGB levels) at every pixel.
            let mut max_diff = 0u8;
            for (&a, &b) in fast_buf.iter().zip(ref_buf.iter()) {
                max_diff = max_diff.max(a.abs_diff(b));
            }
            assert!(
                max_diff <= 8,
                "projective blit fast path diverged by {max_diff} (r={radius:?}, opa={opa})"
            );
        }
    }
}
