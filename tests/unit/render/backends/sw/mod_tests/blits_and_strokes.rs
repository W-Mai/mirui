use super::*;

#[test]
fn unreadable_blits_preserve_the_target_and_fail_the_frame() {
    let source_bytes = [255u8; 16];
    let mut source = Texture::from_ref(&source_bytes, 2, 2, ColorFormat::RGBA8888).unwrap();
    source.stride = 16;
    let clip = Rect::new(0, 0, 8, 8);
    for transform in [
        Transform::IDENTITY,
        Transform::rotate_deg(Fixed::from_int(15)),
    ] {
        for quad in [
            None,
            Some([
                Point::new(0, 0),
                Point::new(8, 0),
                Point::new(8, 8),
                Point::new(0, 8),
            ]),
        ] {
            let mut renderer =
                SwRenderer::new(Texture::owned(8, 8, ColorFormat::RGBA8888).unwrap());
            let command = DrawCommand::Blit {
                pos: Point::ZERO,
                size: Point {
                    x: Fixed::from_int(4),
                    y: Fixed::from_int(4),
                },
                transform,
                quad,
                texture: &source,
                src_rect: None,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            };
            renderer.draw(&command, &clip);
            assert_eq!(
                Canvas::flush(&mut renderer),
                Err(RenderError::InvalidTexture)
            );
            assert_eq!(
                renderer.draw_request(&DrawRequest::new(&command, clip)),
                Err(RenderError::InvalidTexture)
            );
            assert!(
                renderer
                    .target
                    .read_pixels()
                    .unwrap()
                    .bytes()
                    .iter()
                    .all(|byte| *byte == 0)
            );
            assert_eq!(
                Canvas::flush(&mut renderer),
                Err(RenderError::InvalidTexture)
            );
        }
    }
}
#[test]
fn direct_canvas_blit_reports_invalid_source_on_flush() {
    let bytes = [0u8; 4];
    let mut source = Texture::from_ref(&bytes, 1, 1, ColorFormat::RGBA8888).unwrap();
    source.width = 2;
    let mut renderer = SwRenderer::new(Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap());
    renderer.blit(
        &source,
        &Rect::new(0, 0, 2, 1),
        Point::ZERO,
        Point {
            x: Fixed::from_int(2),
            y: Fixed::ONE,
        },
        &Rect::new(0, 0, 4, 4),
        255,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );
    assert_eq!(
        Canvas::flush(&mut renderer),
        Err(RenderError::InvalidTexture)
    );
    assert!(
        renderer
            .target
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .all(|byte| *byte == 0)
    );
}
#[test]
fn route_rejects_software_draws_that_drop_requested_semantics() {
    let mut renderer = SwRenderer::new(
        Texture::owned(16, 16, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let clip = Rect::new(0, 0, 16, 16);
    let affine = Transform::rotate_deg(Fixed::from_int(20));
    let texture = Texture::owned(2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    let blit = DrawCommand::Blit {
        pos: Point::ZERO,
        size: Point::new(2, 2),
        transform: affine,
        quad: None,
        texture: &texture,
        src_rect: None,
        opa: 128,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };
    assert_eq!(
        renderer.route(&DrawRequest::new(&blit, clip)),
        Err(RenderError::Unsupported(RenderFeature::BlitOpacity))
    );
    assert_eq!(
        renderer.submit_raw(&DrawRequest::new(&blit, clip)),
        Err(RenderError::Unsupported(RenderFeature::BlitOpacity))
    );
    assert!(
        renderer
            .target
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .all(|byte| *byte == 0)
    );

    let blur = DrawCommand::ApplyBlur {
        alpha: Fixed::from_ratio(1, 2),
        region: clip,
    };
    let projective = Transform3D::rotate_y_perspective(Fixed::from_int(18), Fixed::from_int(400));
    assert_eq!(
        renderer.route(&DrawRequest::new(&blur, clip).with_projective(projective)),
        Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))
    );
    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&blur, clip).with_projective(projective)),
        Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))
    );
}
#[test]
fn submit_draws_plain_commands() {
    let mut renderer = SwRenderer::new(
        Texture::owned(16, 16, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let clip = Rect::new(0, 0, 16, 16);
    let fill = DrawCommand::Fill {
        area: Rect::new(2, 3, 4, 5),
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(20, 30, 40),
        radius: Fixed::ZERO,
        opa: 255,
    };
    renderer
        .draw_request(&DrawRequest::new(&fill, clip))
        .unwrap();
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(3, 4),
        Color::rgb(20, 30, 40)
    );
}
#[test]
fn affine_rounded_fills_preserve_quad_semantics_in_region_scopes() {
    use crate::render::Renderer;

    let clip = Rect::new(4, 4, 24, 24);
    let area = Rect::new(0, 0, 12, 8);
    for scale in [Fixed::ONE, Fixed::from_int(2)] {
        for transform in [
            Transform::translate(Fixed::from_int(8), Fixed::from_int(8)).compose(
                &Transform::scale(Fixed::from_ratio(3, 2), Fixed::from_ratio(5, 4)),
            ),
            Transform::translate(Fixed::from_int(12), Fixed::from_int(8))
                .compose(&Transform::rotate_deg(Fixed::from_int(25))),
        ] {
            for opacity in [128, 255] {
                let command = DrawCommand::Fill {
                    area,
                    transform,
                    quad: None,
                    color: Color::rgba(200, 80, 40, 180),
                    radius: Fixed::from_int(3),
                    opa: opacity,
                };
                let mut expected =
                    SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
                expected.viewport = Viewport::new(64, 64, scale);
                let mut explicit = command;
                if let DrawCommand::Fill {
                    transform: tf,
                    quad,
                    ..
                } = &mut explicit
                {
                    *tf = Transform::IDENTITY;
                    *quad = Some(transform.apply_rect(area));
                }
                expected
                    .draw_request(&DrawRequest::new(&explicit, clip))
                    .unwrap();
                assert!(
                    expected
                        .target
                        .read_pixels()
                        .unwrap()
                        .bytes()
                        .iter()
                        .any(|b| *b != 0)
                );
                for scoped in [false, true] {
                    let mut actual =
                        SwRenderer::new(Texture::owned(64, 64, ColorFormat::RGBA8888).unwrap());
                    actual.viewport = expected.viewport;
                    assert_eq!(
                        actual.route(&DrawRequest::new(&command, clip)),
                        Ok(RenderRoute::Native)
                    );
                    if scoped {
                        let region = actual.plan_scope(&clip).unwrap();
                        actual
                            .render_scope(region, &mut |local| {
                                local.draw_request(&DrawRequest::new(&command, clip))
                            })
                            .unwrap();
                    } else {
                        let allocations = crate::test_support::tracked_allocations(|| {
                            actual
                                .draw_request(&DrawRequest::new(&command, clip))
                                .unwrap();
                        });
                        assert_eq!(allocations, 0);
                    }
                    assert_eq!(
                        actual.target.read_pixels().unwrap().bytes(),
                        expected.target.read_pixels().unwrap().bytes()
                    );
                }
            }
        }
    }
}
/// Blit dst origin at a negative x — common when an OffscreenRender
/// entity's WidgetTransform translates the buffer off the left
/// edge — must not write to wrong target rows. Pre-fix, blit_inner
/// passed `dx0=-N` straight to the path that did `dx0 as usize * 4`
/// for the row offset, wrapping into a far positive byte index and
/// scribbling the source texture into a different row of the
/// target.
#[test]
fn blit_at_negative_x_does_not_wrap_into_wrong_rows() {
    let mut tgt_buf = vec![0u8; 64 * 64 * 4];
    let tgt_tex =
        Texture::new(&mut tgt_buf, 64, 64, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tgt_tex);

    let mut src_buf = vec![0u8; 32 * 32 * 4];
    for px in src_buf.chunks_exact_mut(4) {
        px[0] = 200;
        px[1] = 100;
        px[2] = 50;
        px[3] = 255;
    }
    let src_tex =
        Texture::new(&mut src_buf, 32, 32, ColorFormat::RGBA8888).expect("valid pixel storage");
    let src_rect = Rect::new(0, 0, 32, 32);

    let dst = Point::new(Fixed::from_int(-24), Fixed::from_int(8));
    let dst_size = Point::new(Fixed::from_int(32), Fixed::from_int(32));
    let clip = Rect {
        x: Fixed::from_int(-24),
        y: Fixed::from_int(0),
        w: Fixed::from_int(80),
        h: Fixed::from_int(64),
    };
    backend.blit(
        &src_tex,
        &src_rect,
        dst,
        dst_size,
        &clip,
        255,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );

    for y in 8..40 {
        for x in 0..8 {
            let p = backend.target.read_pixels().unwrap().get_pixel(x, y);
            assert_eq!(
                (p.r, p.g, p.b),
                (200, 100, 50),
                "visible pixel ({},{}) should be source colour",
                x,
                y
            );
        }
    }
    // Anywhere outside the visible band must stay zeroed; the
    // pre-fix bug wrote source colour into row 8 columns ~40-64
    // because dx0=-24 cast to usize wrapped the row offset.
    for y in 0..64 {
        for x in 0..64 {
            let in_visible = (8..40).contains(&y) && x < 8;
            if in_visible {
                continue;
            }
            let p = backend.target.read_pixels().unwrap().get_pixel(x, y);
            assert_eq!(
                (p.r, p.g, p.b, p.a),
                (0, 0, 0, 0),
                "out-of-visible pixel ({},{}) was written",
                x,
                y
            );
        }
    }
}
/// Same negative-x guard as the RGBA8888 case but exercising the
/// RGB565Swapped → RGB565Swapped fast path, which has its own
/// `dx0 as usize * 2` byte-offset arithmetic.
#[test]
fn blit_at_negative_x_rgb565_swapped_does_not_wrap() {
    let mut tgt_buf = vec![0u8; 64 * 64 * 2];
    let tgt_tex = Texture::new(&mut tgt_buf, 64, 64, ColorFormat::RGB565Swapped)
        .expect("valid pixel storage");
    let mut backend = SwRenderer::new(tgt_tex);

    let mut src_buf = vec![0u8; 32 * 32 * 2];
    for px in src_buf.chunks_exact_mut(2) {
        // RGB565Swapped: hi byte first. Pack red = 0xF800,
        // wire bytes [0xF8, 0x00].
        px[0] = 0xF8;
        px[1] = 0x00;
    }
    let src_tex = Texture::new(&mut src_buf, 32, 32, ColorFormat::RGB565Swapped)
        .expect("valid pixel storage");
    let src_rect = Rect::new(0, 0, 32, 32);

    let dst = Point::new(Fixed::from_int(-24), Fixed::from_int(8));
    let dst_size = Point::new(Fixed::from_int(32), Fixed::from_int(32));
    let clip = Rect {
        x: Fixed::from_int(-24),
        y: Fixed::from_int(0),
        w: Fixed::from_int(80),
        h: Fixed::from_int(64),
    };
    backend.blit(
        &src_tex,
        &src_rect,
        dst,
        dst_size,
        &clip,
        255,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );

    for y in 8..40 {
        for x in 0..8 {
            let p = backend.target.read_pixels().unwrap().get_pixel(x, y);
            assert_eq!(p.r, 255, "visible pixel ({},{}) should be red", x, y);
        }
    }
    for y in 0..64 {
        for x in 0..64 {
            let in_visible = (8..40).contains(&y) && x < 8;
            if in_visible {
                continue;
            }
            let off = (y as usize * 64 + x as usize) * 2;
            assert_eq!(
                (
                    backend.target.read_pixels().unwrap().bytes()[off],
                    backend.target.read_pixels().unwrap().bytes()[off + 1]
                ),
                (0, 0),
                "out-of-visible pixel ({},{}) was written",
                x,
                y
            );
        }
    }
}
#[test]
fn fill_rect_basic() {
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let rect = Rect::new(2, 2, 4, 4);
    let clip = Rect::new(0, 0, 16, 16);
    backend.fill_rect(&rect, &clip, &Color::rgb(255, 0, 0), Fixed::ZERO, 255);

    let c = backend.target.read_pixels().unwrap().get_pixel(3, 3);
    assert_eq!(c.r, 255);
    assert_eq!(c.g, 0);
    assert_eq!(c.b, 0);

    let c = backend.target.read_pixels().unwrap().get_pixel(0, 0);
    assert_eq!(c.r, 0);
}
#[test]
fn clear_fills_area() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    let tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    backend.clear(
        &crate::types::PhysicalRect::from_size(8, 8),
        &Color::rgb(50, 100, 150),
    );

    let c = backend.target.read_pixels().unwrap().get_pixel(4, 4);
    assert_eq!(c.r, 50);
    assert_eq!(c.g, 100);
    assert_eq!(c.b, 150);
}
#[test]
fn clear_preserves_padding_and_matches_pixel_replacement_in_every_format() {
    use crate::types::PhysicalRect;
    for format in [
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
        ColorFormat::RGB888,
        ColorFormat::RGBA8888,
        ColorFormat::BGRA8888,
    ] {
        for color in [Color::rgba(0, 0, 0, 0), Color::rgba(193, 79, 37, 128)] {
            for area in [
                PhysicalRect::EMPTY,
                PhysicalRect::from_size(4, 3),
                PhysicalRect::new(1, 1, 9, 9).unwrap(),
                PhysicalRect::new(3, 2, 1, 1).unwrap(),
                PhysicalRect::new(4, 3, 2, 2).unwrap(),
            ] {
                let stride = 4 * format.bytes_per_pixel() + 5;
                let mut actual = [0xa5; 96];
                let mut expected = actual;
                let texture = Texture::new(&mut actual, 4, 3, format)
                    .unwrap()
                    .with_stride(stride)
                    .unwrap();
                let mut renderer = SwRenderer::new(texture);
                renderer.clear(&area, &color);
                assert_eq!(renderer.flush(), Ok(()));
                drop(renderer);
                let mut reference = Texture::new(&mut expected, 4, 3, format)
                    .unwrap()
                    .with_stride(stride)
                    .unwrap();
                if let Some(clipped) = area.intersection(PhysicalRect::from_size(4, 3)) {
                    let mut pixels = reference.pixels_mut().unwrap();
                    for y in clipped.y()..clipped.bottom() {
                        for x in clipped.x()..clipped.right() {
                            pixels.set_pixel(i32::from(x), i32::from(y), &color);
                        }
                    }
                }
                drop(reference);
                assert_eq!(actual, expected, "{format:?} {area:?} {color:?}");
            }
        }
    }
}
#[test]
fn clear_replaces_physical_pixels_without_scaling_or_blending() {
    use crate::types::PhysicalRect;
    let mut bytes = [0_u8; 4 * 3 * 4];
    let texture = Texture::new(&mut bytes, 4, 3, ColorFormat::RGBA8888).unwrap();
    let mut renderer = SwRenderer::new(texture);
    renderer.viewport = crate::types::Viewport::new(4, 3, Fixed::from_f32(1.5));
    let background = Color::rgb(13, 29, 47);
    renderer.clear(&PhysicalRect::from_size(4, 3), &background);
    let partial = Color::rgba(200, 100, 50, 128);
    let area = PhysicalRect::new(1, 1, 9, 9).unwrap();
    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..4 {
            renderer.clear(&area, &partial);
            renderer.clear(
                &PhysicalRect::new(2, 1, 1, 1).unwrap(),
                &Color::rgba(0, 0, 0, 0),
            );
            renderer.clear(&PhysicalRect::EMPTY, &background);
        }
    });
    assert_eq!(allocations, 0);
    let pixels = renderer.target.read_pixels().unwrap();
    for y in 0..3 {
        for x in 0..4 {
            let expected = if x == 2 && y == 1 {
                Color::rgba(0, 0, 0, 0)
            } else if x >= 1 && y >= 1 {
                partial
            } else {
                background
            };
            assert_eq!(pixels.get_pixel(x, y), expected);
        }
    }
}
#[test]
fn fill_path_rect_matches_fill_rect() {
    // A rectangular Path should produce the same interior pixels as fill_rect.
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let path = crate::render::path::Path::rect(
        Fixed::from_int(2),
        Fixed::from_int(2),
        Fixed::from_int(8),
        Fixed::from_int(8),
    );
    let clip = Rect::new(0, 0, 16, 16);
    let paint = Paint::Color(Color::rgb(0, 0, 255).into());
    backend.fill_path(
        &path,
        &clip,
        &paint,
        255,
        crate::render::raster::FillRule::EvenOdd,
    );

    let c = backend.target.read_pixels().unwrap().get_pixel(5, 5);
    assert_eq!(c.b, 255);
    assert_eq!(c.r, 0);
    let c = backend.target.read_pixels().unwrap().get_pixel(0, 0);
    assert_eq!(c.b, 0);
}
#[test]
fn fill_path_empty_is_noop() {
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let path = crate::render::path::Path::new();
    let clip = Rect::new(0, 0, 4, 4);
    let paint = Paint::Color(Color::rgb(255, 255, 255).into());
    backend.fill_path(
        &path,
        &clip,
        &paint,
        255,
        crate::render::raster::FillRule::EvenOdd,
    );

    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(backend.target.read_pixels().unwrap().get_pixel(x, y).r, 0);
        }
    }
}
#[test]
fn fill_path_zero_opa_is_noop() {
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let path = crate::render::path::Path::rect(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        Fixed::from_int(4),
    );
    let clip = Rect::new(0, 0, 4, 4);
    let paint = Paint::Color(Color::rgb(255, 0, 0).into());
    backend.fill_path(
        &path,
        &clip,
        &paint,
        0,
        crate::render::raster::FillRule::EvenOdd,
    );

    assert_eq!(backend.target.read_pixels().unwrap().get_pixel(2, 2).r, 0);
}
#[test]
fn fill_path_triangle_interior_vs_exterior() {
    // Right triangle with vertices (0,0), (10,0), (0,10). Probe interior
    // point (2,2) vs exterior point (8,8).
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let mut path = crate::render::path::Path::new();
    path.move_to(Point {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    })
    .line_to(Point {
        x: Fixed::from_int(10),
        y: Fixed::ZERO,
    })
    .line_to(Point {
        x: Fixed::ZERO,
        y: Fixed::from_int(10),
    })
    .close();

    let clip = Rect::new(0, 0, 16, 16);
    let paint = Paint::Color(Color::rgb(0, 200, 0).into());
    backend.fill_path(
        &path,
        &clip,
        &paint,
        255,
        crate::render::raster::FillRule::EvenOdd,
    );

    assert_eq!(backend.target.read_pixels().unwrap().get_pixel(2, 2).g, 200);
    assert_eq!(backend.target.read_pixels().unwrap().get_pixel(8, 8).g, 0);
}
#[test]
fn draw_glyph_run_is_reachable_via_trait() {
    let mut buf = vec![0u8; 32 * 16 * 4];
    let tex = Texture::new(&mut buf, 32, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let pos = Point {
        x: Fixed::from_int(1),
        y: Fixed::from_int(1),
    };
    let clip = Rect::new(0, 0, 32, 16);
    let font = crate::render::font::Font::default();
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        crate::render::font::GlyphId::new(65),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    Canvas::draw_glyph_run(
        &mut backend,
        &pos,
        &glyphs,
        &font,
        &clip,
        &Color::rgb(255, 0, 0),
        255,
    );

    let mut found = false;
    for y in 0..16 {
        for x in 0..32 {
            if backend.target.read_pixels().unwrap().get_pixel(x, y).r > 0 {
                found = true;
                break;
            }
        }
    }
    assert!(found, "expected at least one red pixel from glyph");
}
#[test]
fn renderer_routes_affine_glyph_runs() {
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(tex);
    let font = crate::render::font::Font::default();
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        crate::render::font::GlyphId::new(u16::from(b'A')),
        textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
    )];
    let transform = Transform::translate(Fixed::from_int(12), Fixed::from_int(1))
        .compose(&Transform::rotate_deg(Fixed::from_int(90)));

    renderer.draw(
        &DrawCommand::GlyphRun {
            pos: Point::ZERO,
            transform,
            glyphs: &glyphs,
            font: &font,
            color: Color::rgb(255, 0, 0),
            style: crate::render::GlyphStyle::PLAIN,
            opa: 255,
        },
        &Rect::new(0, 0, 16, 16),
    );

    assert!(buf.chunks_exact(4).any(|pixel| pixel[0] != 0));
}
#[test]
fn stroke_path_line_colors_interior_and_skips_far_pixels() {
    // Horizontal line from (2,8) to (14,8), width=2. Interior pixels
    // around y=8 should be colored; pixels several rows away must not.
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let mut path = crate::render::path::Path::new();
    path.move_to(Point {
        x: Fixed::from_int(2),
        y: Fixed::from_int(8),
    })
    .line_to(Point {
        x: Fixed::from_int(14),
        y: Fixed::from_int(8),
    });

    let clip = Rect::new(0, 0, 16, 16);
    let paint = Paint::Color(Color::rgb(255, 0, 0).into());
    backend.stroke_path(
        &path,
        &clip,
        Fixed::from_int(2),
        &paint,
        255,
        crate::render::raster::LineCap::Butt,
        crate::render::raster::LineJoin::Miter,
        Fixed::from_int(4),
        &[],
    );

    assert!(backend.target.read_pixels().unwrap().get_pixel(8, 8).r > 0);
    assert_eq!(backend.target.read_pixels().unwrap().get_pixel(8, 0).r, 0);
    assert_eq!(backend.target.read_pixels().unwrap().get_pixel(8, 15).r, 0);
}
#[test]
fn renderer_dispatches_line_command() {
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let cmd = DrawCommand::Line {
        p1: Point {
            x: Fixed::from_int(2),
            y: Fixed::from_int(8),
        },
        p2: Point {
            x: Fixed::from_int(14),
            y: Fixed::from_int(8),
        },
        transform: crate::types::Transform::IDENTITY,
        color: Color::rgb(255, 0, 0),
        width: Fixed::from_int(2),
        opa: 255,
    };
    let clip = Rect::new(0, 0, 16, 16);
    backend.draw_request(&DrawRequest::new(&cmd, clip)).unwrap();

    assert!(backend.target.read_pixels().unwrap().get_pixel(8, 8).r > 0);
}
#[test]
fn renderer_dispatches_arc_command() {
    let mut buf = vec![0u8; 32 * 32 * 4];
    let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let cmd = DrawCommand::Arc {
        center: Point {
            x: Fixed::from_int(16),
            y: Fixed::from_int(16),
        },
        transform: crate::types::Transform::IDENTITY,
        radius: Fixed::from_int(10),
        start_angle: Fixed::from_int(0),
        end_angle: Fixed::from_int(90),
        color: Color::rgb(0, 255, 0),
        width: Fixed::from_int(2),
        opa: 255,
    };
    let clip = Rect::new(0, 0, 32, 32);
    backend.draw_request(&DrawRequest::new(&cmd, clip)).unwrap();

    let hit = backend.target.read_pixels().unwrap().get_pixel(26, 16).g > 0
        || backend.target.read_pixels().unwrap().get_pixel(25, 16).g > 0;
    assert!(hit);
}
#[test]
fn draw_line_matches_two_command_path() {
    let cases = [
        (Point::new(2, 8), Point::new(14, 8), Rect::new(0, 0, 24, 24)),
        (
            Point::new(2, 3),
            Point::new(18, 19),
            Rect::new(0, 0, 24, 24),
        ),
        (
            Point::new(0, 12),
            Point::new(23, 12),
            Rect::new(4, 4, 16, 16),
        ),
    ];
    for (p1, p2, clip) in cases {
        let mut line = SwRenderer::new(
            Texture::owned(24, 24, ColorFormat::RGBA8888).expect("valid pixel storage"),
        );
        let mut path_renderer = SwRenderer::new(
            Texture::owned(24, 24, ColorFormat::RGBA8888).expect("valid pixel storage"),
        );
        let color = Color::rgb(255, 0, 0);
        let width = Fixed::from_int(2);
        line.draw_line(p1, p2, &clip, width, &color, 180);

        let mut path = Path::new();
        path.move_to(p1).line_to(p2);
        assert_eq!(path.commands().len(), 2);
        path_renderer.stroke_path(
            &path,
            &clip,
            width,
            &Paint::Color(color.into()),
            180,
            crate::render::raster::LineCap::Butt,
            crate::render::raster::LineJoin::Miter,
            Fixed::from_int(4),
            &[],
        );
        assert_eq!(
            line.target.read_pixels().unwrap().bytes(),
            path_renderer.target.read_pixels().unwrap().bytes()
        );
    }
}
#[test]
fn repeated_draw_line_keeps_stroke_scratch_capacity() {
    let mut renderer = SwRenderer::new(
        Texture::owned(24, 24, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let clip = Rect::new(0, 0, 24, 24);
    let color = Color::rgb(255, 0, 0);
    let draw = |renderer: &mut SwRenderer<'_>| {
        renderer.draw_line(
            Point::new(2, 8),
            Point::new(20, 8),
            &clip,
            Fixed::from_int(2),
            &color,
            255,
        );
    };
    draw(&mut renderer);
    let capacities = renderer.scratch.path.as_deref().map_or((0, 0, 0, 0), |p| {
        (
            p.flatten_buf.capacity(),
            p.stroke_outline.command_capacity(),
            p.stroke_normals.capacity(),
            p.scanline_crossings.capacity(),
        )
    });
    for _ in 0..8 {
        renderer.target.pixels_mut().unwrap().bytes_mut().fill(0);
        draw(&mut renderer);
        assert_eq!(
            renderer.scratch.path.as_deref().map_or((0, 0, 0, 0), |p| {
                (
                    p.flatten_buf.capacity(),
                    p.stroke_outline.command_capacity(),
                    p.stroke_normals.capacity(),
                    p.scanline_crossings.capacity(),
                )
            }),
            capacities,
        );
    }
}
#[test]
fn draw_arc_strokes_pixels() {
    let mut buf = vec![0u8; 32 * 32 * 4];
    let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let center = Point {
        x: Fixed::from_int(16),
        y: Fixed::from_int(16),
    };
    let clip = Rect::new(0, 0, 32, 32);
    backend.draw_arc(
        center,
        Fixed::from_int(10),
        Fixed::from_int(0),
        Fixed::from_int(90),
        &clip,
        Fixed::from_int(2),
        &Color::rgb(0, 255, 0),
        255,
    );

    // The 0°→90° arc runs from (+radius, 0) to (0, +radius) relative to
    // center. Sample a point on the arc and verify green is present.
    assert!(
        backend.target.read_pixels().unwrap().get_pixel(26, 16).g > 0
            || backend.target.read_pixels().unwrap().get_pixel(25, 16).g > 0
    );
}
#[test]
fn draw_arc_matches_explicit_path_across_sweeps_clips_and_scale() {
    let center = Point::new(16, 14);
    let radius = Fixed::from_int(10);
    let color = Color::rgb(18, 211, 93);
    let cases = [
        (0, 90, Rect::new(0, 0, 64, 64), 1, 2, 255),
        (45, 290, Rect::new(5, 3, 25, 19), 1, 3, 167),
        (270, -90, Rect::new(1, 2, 28, 28), 2, 1, 255),
        (0, 0, Rect::new(0, 0, 64, 64), 1, 2, 255),
    ];

    for (start, end, clip, scale, width, opacity) in cases {
        let start = Fixed::from_int(start);
        let end = Fixed::from_int(end);
        let width = Fixed::from_int(width);
        let mut actual = SwRenderer::new(
            Texture::owned(64, 64, ColorFormat::RGBA8888).expect("valid pixel storage"),
        );
        let mut expected = SwRenderer::new(
            Texture::owned(64, 64, ColorFormat::RGBA8888).expect("valid pixel storage"),
        );
        let viewport = Viewport::new(64, 64, Fixed::from_int(scale));
        actual.viewport = viewport;
        expected.viewport = viewport;

        actual.draw_arc(center, radius, start, end, &clip, width, &color, opacity);
        let path = Path::arc(center, radius, start, end);
        expected.stroke_path(
            &path,
            &clip,
            width,
            &Paint::Color(color.into()),
            opacity,
            crate::render::raster::LineCap::Butt,
            crate::render::raster::LineJoin::Miter,
            Fixed::from_int(4),
            &[],
        );

        let actual_px = actual.target.read_pixels().unwrap();
        let expected_px = expected.target.read_pixels().unwrap();
        let actual_bytes = actual_px.bytes();
        let expected_bytes = expected_px.bytes();
        if start == end {
            assert_eq!(actual_bytes, expected_bytes);
            continue;
        }
        let phys_clip = viewport.rect_to_physical(clip);
        let (cx0, cy0, cx1, cy1) = phys_clip.pixel_bounds();
        let mut actual_sum = 0u64;
        let mut expected_sum = 0u64;
        let mut diff_sum = 0u64;
        let mut max_diff = 0u8;
        let mut solid_actual = 0usize;
        let mut solid_expected = 0usize;
        let mut solid_overlap = 0usize;
        for py in 0..64i32 {
            for px in 0..64i32 {
                let off = ((py as usize) * 64 + (px as usize)) * 4;
                let a = &actual_bytes[off..off + 4];
                let e = &expected_bytes[off..off + 4];
                if px < cx0 || px >= cx1 || py < cy0 || py >= cy1 {
                    assert_eq!(a, &[0, 0, 0, 0], "arc leaked outside clip at ({px},{py})");
                }
                let a_lum = u64::from(a[0]) + u64::from(a[1]) + u64::from(a[2]);
                let e_lum = u64::from(e[0]) + u64::from(e[1]) + u64::from(e[2]);
                actual_sum += a_lum;
                expected_sum += e_lum;
                for c in 0..4 {
                    let d = a[c].abs_diff(e[c]);
                    diff_sum += u64::from(d);
                    max_diff = max_diff.max(d);
                }
                if a[1] >= 120 {
                    solid_actual += 1;
                }
                if e[1] >= 120 {
                    solid_expected += 1;
                }
                if a[1] >= 120 && e[1] >= 120 {
                    solid_overlap += 1;
                }
            }
        }
        // Analytic radial SDF and cubic-Bezier flattened stroke must agree closely on
        // silhouette, total coverage mass, and lit interior pixels across all sweeps/scales.
        let mass_delta = actual_sum.abs_diff(expected_sum);
        assert!(
            mass_delta * 20 <= expected_sum.max(1),
            "coverage mass diverged: actual={actual_sum} expected={expected_sum} max_diff={max_diff} diff_sum={diff_sum} solid=({solid_actual},{solid_expected},{solid_overlap}) for ({start:?}..{end:?}, scale={scale}, w={width:?})"
        );
        let union = (solid_actual + solid_expected - solid_overlap).max(1);
        assert!(
            solid_overlap * 100 >= union * 85,
            "silhouette IoU too low: overlap={solid_overlap} union={union} actual={solid_actual} expected={solid_expected} max_diff={max_diff} for ({start:?}..{end:?}, scale={scale}, w={width:?})"
        );
    }
}
#[test]
fn affine_arc_matches_explicit_path_and_retains_path_storage() {
    let mut actual = SwRenderer::new(
        Texture::owned(64, 64, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let mut expected = SwRenderer::new(
        Texture::owned(64, 64, ColorFormat::RGBA8888).expect("valid pixel storage"),
    );
    let center = Point::new(24, 16);
    let radius = Fixed::from_int(12);
    let start = Fixed::from_int(30);
    let end = Fixed::from_int(250);
    let color = Color::rgb(220, 100, 30);
    let width = Fixed::from_int(2);
    let opacity = 192;
    let clip = Rect::new(0, 0, 64, 64);
    let transform = Transform::rotate_deg(Fixed::from_int(12));
    let physical_transform = actual.viewport.as_transform().compose(&transform);
    let command = DrawCommand::Arc {
        center,
        transform,
        radius,
        start_angle: start,
        end_angle: end,
        color,
        width,
        opa: opacity,
    };

    assert_eq!(
        actual.draw_request(&DrawRequest::new(&command, clip)),
        Ok(())
    );
    let path = Path::arc(center, radius, start, end);
    expected.stroke_commands_transformed(
        path.commands(),
        clip,
        &physical_transform,
        width,
        &Paint::Color(color.into()),
        opacity,
        crate::render::raster::LineCap::Butt,
        crate::render::raster::LineJoin::Miter,
        Fixed::from_int(4),
        &[],
    );
    assert_eq!(
        actual.target.read_pixels().unwrap().bytes(),
        expected.target.read_pixels().unwrap().bytes()
    );

    let capacity = actual
        .scratch
        .path
        .as_deref()
        .expect("path scratch allocated")
        .primitive_path
        .command_capacity();
    assert!(capacity >= path.commands().len());
    actual.target.pixels_mut().unwrap().bytes_mut().fill(0);
    assert_eq!(
        actual.draw_request(&DrawRequest::new(&command, clip)),
        Ok(())
    );
    assert_eq!(
        actual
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
fn stroke_path_zero_width_is_noop() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    let tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    let mut path = crate::render::path::Path::new();
    path.move_to(Point {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    })
    .line_to(Point {
        x: Fixed::from_int(8),
        y: Fixed::ZERO,
    });

    let clip = Rect::new(0, 0, 8, 8);
    let paint = Paint::Color(Color::rgb(255, 0, 0).into());
    backend.stroke_path(
        &path,
        &clip,
        Fixed::ZERO,
        &paint,
        255,
        crate::render::raster::LineCap::Butt,
        crate::render::raster::LineJoin::Miter,
        Fixed::from_int(4),
        &[],
    );

    for y in 0..8 {
        for x in 0..8 {
            assert_eq!(backend.target.read_pixels().unwrap().get_pixel(x, y).r, 0);
        }
    }
}
#[test]
fn painter_fill_rect_with_backend() {
    use crate::render::painter::Painter;

    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);

    {
        let mut painter = Painter::new(&mut backend);
        let rect = Rect::new(1, 1, 6, 6);
        let clip = Rect::new(0, 0, 16, 16);
        painter.fill_rect(&rect, &clip, &Color::rgb(0, 255, 0), Fixed::ZERO, 255);
    }

    let c = backend.target.read_pixels().unwrap().get_pixel(3, 3);
    assert_eq!(c.r, 0);
    assert_eq!(c.g, 255);
    assert_eq!(c.b, 0);
}
