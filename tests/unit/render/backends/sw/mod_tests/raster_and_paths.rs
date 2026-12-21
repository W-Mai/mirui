use super::*;

#[test]
fn painter_forwards_path_and_stroke_methods() {
    use crate::render::painter::Painter;
    use crate::render::path::Path;

    let mut buf = vec![0u8; 32 * 32 * 4];
    let tex = Texture::new(&mut buf, 32, 32, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let clip = Rect::new(0, 0, 32, 32);

    {
        let mut painter = Painter::new(&mut backend);
        let path = Path::rect(
            Fixed::from_int(4),
            Fixed::from_int(4),
            Fixed::from_int(10),
            Fixed::from_int(10),
        );
        let paint = Paint::Color(Color::rgb(255, 0, 0).into());
        painter.fill_path(
            &path,
            &clip,
            &paint,
            255,
            crate::render::raster::FillRule::EvenOdd,
        );

        painter.draw_line(
            Point {
                x: Fixed::from_int(20),
                y: Fixed::from_int(20),
            },
            Point {
                x: Fixed::from_int(28),
                y: Fixed::from_int(28),
            },
            &clip,
            Fixed::from_int(2),
            &Color::rgb(0, 255, 0),
            255,
        );

        painter.draw_arc(
            Point {
                x: Fixed::from_int(24),
                y: Fixed::from_int(8),
            },
            Fixed::from_int(4),
            Fixed::from_int(0),
            Fixed::from_int(90),
            &clip,
            Fixed::from_int(2),
            &Color::rgb(0, 0, 255),
            255,
        );
    }

    assert_eq!(backend.target.read_pixels().unwrap().get_pixel(8, 8).r, 255);
    assert!(backend.target.read_pixels().unwrap().get_pixel(24, 24).g > 0);
    assert!(
        backend.target.read_pixels().unwrap().get_pixel(28, 8).b > 0
            || backend.target.read_pixels().unwrap().get_pixel(27, 8).b > 0
            || backend.target.read_pixels().unwrap().get_pixel(28, 9).b > 0,
    );
}
#[test]
fn painter_draw_glyph_run_forwards_to_backend() {
    use crate::render::painter::Painter;

    let mut buf = vec![0u8; 32 * 16 * 4];
    let tex = Texture::new(&mut buf, 32, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let clip = Rect::new(0, 0, 32, 16);

    {
        let font = crate::render::font::Font::default();
        let mut painter = Painter::new(&mut backend);
        let glyphs = [textflow::shaping::PositionedGlyph::new(
            crate::render::font::GlyphId::new(66),
            textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
        )];
        painter.draw_glyph_run(
            &Point {
                x: Fixed::from_int(1),
                y: Fixed::from_int(1),
            },
            &glyphs,
            &font,
            &clip,
            &Color::rgb(200, 100, 50),
            255,
        );
    }

    let mut found = false;
    for y in 0..16 {
        for x in 0..32 {
            if backend.target.read_pixels().unwrap().get_pixel(x, y).r > 0 {
                found = true;
                break;
            }
        }
    }
    assert!(found);
}
/// DDA and the divide-based slow path must land on the same src
/// sample for every dst pixel. Drive both on the same 4×4 → 7×5
/// non-integer scale and compare dst byte-for-byte.
#[test]
fn blit_dda_matches_generic_slow() {
    // Src: 4×4 ARGB with a distinct per-pixel red value so we can
    // tell which src pixel each dst pixel sampled.
    let mut src_buf = vec![0u8; 4 * 4 * 4];
    for y in 0..4 {
        for x in 0..4 {
            let i = (y * 4 + x) * 4;
            src_buf[i] = (y * 4 + x) as u8 * 16 + 1;
            src_buf[i + 3] = 255;
        }
    }
    let src = Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");

    // Dst: 8×6, draw 7×5 blit at (0,0). Two identical dst buffers.
    let mut dst_a = vec![0u8; 8 * 6 * 4];
    let mut dst_b = vec![0u8; 8 * 6 * 4];

    {
        let mut tex_a =
            Texture::new(&mut dst_a, 8, 6, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_generic_slow(
            &mut tex_a.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            0,
            0,
            7,
            5,
            0,
            0,
            8,
            6,
            255,
        );
    }
    {
        let mut tex_b =
            Texture::new(&mut dst_b, 8, 6, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_dda(
            &mut tex_b.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            0,
            0,
            7,
            5,
            0,
            0,
            8,
            6,
            255,
            None,
        );
    }

    assert_eq!(dst_a, dst_b, "dda sampling diverged from divide path");
}
/// 1× fast path should match the slow path exactly on α==0 and
/// α==255 pixels, and within ±1 per channel on partial-α blends
/// (slow path uses Fixed map_range, fast path uses integer
/// `(src * a + dst * (255 - a)) / 255` — the two differ by at
/// most one LSB per channel).
#[test]
fn blit_1to1_matches_generic_for_argb_to_argb() {
    let mut src_buf = vec![0u8; 4 * 4 * 4];
    for i in 0..16 {
        src_buf[i * 4] = 30 + i as u8;
        src_buf[i * 4 + 1] = 60 + i as u8;
        src_buf[i * 4 + 2] = 90 + i as u8;
        src_buf[i * 4 + 3] = match i {
            0 => 0,
            3 | 7 => 128,
            _ => 255,
        };
    }
    let src = Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_a = vec![0u8; 6 * 6 * 4];
    for (i, byte) in dst_a.iter_mut().enumerate() {
        *byte = (i * 3) as u8;
    }
    let mut dst_b = dst_a.clone();

    {
        let mut tex =
            Texture::new(&mut dst_a, 6, 6, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_generic_slow(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            4,
            4,
            0,
            0,
            6,
            6,
            255,
        );
    }
    {
        let mut tex =
            Texture::new(&mut dst_b, 6, 6, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_1to1_fast(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            0,
            0,
            6,
            6,
        );
    }
    for (i, (&a, &b)) in dst_a.iter().zip(dst_b.iter()).enumerate() {
        assert!(
            (a as i32 - b as i32).abs() <= 1,
            "byte {} diverged by more than 1: slow={} fast={}",
            i,
            a,
            b
        );
    }
}
#[test]
fn blit_1to1_matches_generic_for_argb_to_565sw() {
    let mut src_buf = vec![0u8; 4 * 4 * 4];
    for i in 0..16 {
        src_buf[i * 4] = 30 + i as u8 * 5;
        src_buf[i * 4 + 1] = 40 + i as u8 * 3;
        src_buf[i * 4 + 2] = 50 + i as u8 * 7;
        src_buf[i * 4 + 3] = if i == 0 { 0 } else { 255 };
    }
    let src = Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_a = vec![0u8; 6 * 6 * 2];
    for (i, byte) in dst_a.iter_mut().enumerate() {
        *byte = (i * 5) as u8;
    }
    let mut dst_b = dst_a.clone();

    {
        let mut tex = Texture::new(&mut dst_a, 6, 6, ColorFormat::RGB565Swapped)
            .expect("valid pixel storage");
        blit_generic_slow(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            4,
            4,
            0,
            0,
            6,
            6,
            255,
        );
    }
    {
        let mut tex = Texture::new(&mut dst_b, 6, 6, ColorFormat::RGB565Swapped)
            .expect("valid pixel storage");
        blit_1to1_fast(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            0,
            0,
            6,
            6,
        );
    }
    assert_eq!(dst_a, dst_b);
}
/// 2× integer-scale fast path must produce the same 2×2 block
/// pattern as the slow DDA path for each source pixel. Check
/// 565sw→565sw (pure copy) for exact parity.
#[test]
fn blit_2to2_565sw_matches_dda() {
    let mut src_buf = vec![0u8; 3 * 3 * 2];
    for i in 0..9 {
        src_buf[i * 2] = 0x12 + i as u8;
        src_buf[i * 2 + 1] = 0x34 + i as u8;
    }
    let src =
        Texture::new(&mut src_buf, 3, 3, ColorFormat::RGB565Swapped).expect("valid pixel storage");

    let mut dst_a = vec![0u8; 10 * 10 * 2];
    let mut dst_b = vec![0u8; 10 * 10 * 2];
    {
        let mut tex = Texture::new(&mut dst_a, 10, 10, ColorFormat::RGB565Swapped)
            .expect("valid pixel storage");
        blit_dda(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            3,
            3,
            1,
            1,
            6,
            6,
            0,
            0,
            10,
            10,
            255,
            None,
        );
    }
    {
        let mut tex = Texture::new(&mut dst_b, 10, 10, ColorFormat::RGB565Swapped)
            .expect("valid pixel storage");
        blit_2to2_fast(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            3,
            3,
            1,
            1,
            0,
            0,
            10,
            10,
        );
    }
    assert_eq!(dst_a, dst_b);
}
/// 2× clip that lands on odd boundaries triggers the fast path's
/// DDA fallback; verify the fallback still produces correct output.
#[test]
fn blit_2to2_odd_clip_falls_back_cleanly() {
    let mut src_buf = vec![0u8; 2 * 2 * 2];
    src_buf[0] = 0xAA;
    src_buf[1] = 0xBB;
    let src =
        Texture::new(&mut src_buf, 2, 2, ColorFormat::RGB565Swapped).expect("valid pixel storage");

    let mut dst = vec![0u8; 6 * 6 * 2];
    let mut tex =
        Texture::new(&mut dst, 6, 6, ColorFormat::RGB565Swapped).expect("valid pixel storage");
    // Clip starts at odd x=1: fast path 2×2 alignment broken → DDA fallback.
    blit_2to2_fast(
        &mut tex.pixels_mut().unwrap(),
        &src.read_pixels().unwrap(),
        0,
        0,
        2,
        2,
        0,
        0,
        1,
        0,
        6,
        6,
    );
    // Should not panic; column 0 stays zero, column 1+ has pixels.
    assert_eq!(dst[0], 0);
    assert_eq!(dst[1], 0);
    assert_ne!(dst[2], 0);
}
#[test]
fn fill_rect_transformed_90deg_rotation() {
    let mut buf = vec![0u8; 16 * 16 * 4];
    let mut dst =
        Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let rect = Rect::new(6, 6, 4, 4);
    let cx = rect.x + rect.w / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    let tf = Transform::translate(cx, cy)
        .compose(&Transform::rotate_deg(Fixed::from_int(90)))
        .compose(&Transform::translate(Fixed::ZERO - cx, Fixed::ZERO - cy));
    let red = Color::rgb(255, 0, 0);
    fill_rect_transformed(
        &mut dst.pixels_mut().unwrap(),
        rect,
        Rect::new(0, 0, 16, 16),
        &tf,
        &red,
        255,
    );

    let mut painted = 0;
    for y in 0..16 {
        for x in 0..16 {
            if dst.read_pixels().unwrap().get_pixel(x, y).r == 255 {
                painted += 1;
            }
        }
    }
    assert!(
        (12..=20).contains(&painted),
        "expected ~16 painted pixels, got {}",
        painted
    );
}
#[test]
fn renderer_transformed_fill_uses_logical_area_under_hidpi() {
    let mut buf = vec![0u8; 64 * 64 * 4];
    let tex = Texture::new(&mut buf, 64, 64, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut renderer = SwRenderer::new(tex);
    renderer.viewport = Viewport::new(32, 32, Fixed::from_int(2));

    renderer.draw(
        &DrawCommand::Fill {
            area: Rect::new(4, 4, 8, 8),
            transform: Transform::scale(Fixed::from_int(2), Fixed::from_int(2)),
            quad: None,
            color: Color::rgb(255, 0, 0),
            radius: Fixed::ZERO,
            opa: 255,
        },
        &Rect::new(0, 0, 32, 32),
    );

    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(20, 20).r,
        255
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(10, 10).r,
        0
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(50, 50).r,
        0
    );
}
#[test]
fn blit_1to1_with_clip_restricted() {
    let mut src_buf = vec![0u8; 4 * 4 * 4];
    for i in 0..16 {
        src_buf[i * 4] = 100 + i as u8;
        src_buf[i * 4 + 3] = 255;
    }
    let src = Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_a = vec![0u8; 8 * 8 * 4];
    let mut dst_b = vec![0u8; 8 * 8 * 4];

    // Clip covers only the right half of the blit rect.
    {
        let mut tex =
            Texture::new(&mut dst_a, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_generic_slow(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            4,
            4,
            3,
            0,
            8,
            8,
            255,
        );
    }
    {
        let mut tex =
            Texture::new(&mut dst_b, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_1to1_fast(
            &mut tex.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            3,
            0,
            8,
            8,
        );
    }
    assert_eq!(dst_a, dst_b);
}
/// Clip partially covering the dst rect must still produce the
/// same output as the divide-based slow path (every pixel outside
/// the clip untouched, every pixel inside matching src sampling).
#[test]
fn blit_dda_with_partial_clip() {
    let mut src_buf = vec![0u8; 4 * 4 * 4];
    for i in 0..16 {
        src_buf[i * 4] = (i * 16 + 1) as u8;
        src_buf[i * 4 + 3] = 255;
    }
    let src = Texture::new(&mut src_buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");

    let mut dst_a = vec![0u8; 10 * 10 * 4];
    let mut dst_b = vec![0u8; 10 * 10 * 4];
    // Clip covers columns 2..7 only.
    {
        let mut tex_a =
            Texture::new(&mut dst_a, 10, 10, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_generic_slow(
            &mut tex_a.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            8,
            8,
            2,
            0,
            7,
            10,
            255,
        );
    }
    {
        let mut tex_b =
            Texture::new(&mut dst_b, 10, 10, ColorFormat::RGBA8888).expect("valid pixel storage");
        blit_dda(
            &mut tex_b.pixels_mut().unwrap(),
            &src.read_pixels().unwrap(),
            0,
            0,
            4,
            4,
            1,
            1,
            8,
            8,
            2,
            0,
            7,
            10,
            255,
            None,
        );
    }
    assert_eq!(dst_a, dst_b);
}
#[test]
fn sw_renderer_supports_offscreen() {
    let mut buf = vec![0u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let backend = SwRenderer::new(tex);
    assert!(Renderer::supports_offscreen(&backend));
}
/// View `stride` must equal the framebuffer's so writing every
/// pixel of the borrowed view hits exactly the rect's pixels in
/// the underlying buffer.
#[test]
fn modify_target_region_writes_exact_rect() {
    let mut buf = vec![0u8; 16 * 16 * 4];
    let tex = Texture::new(&mut buf, 16, 16, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let rect = Rect::new(
        Fixed::from_int(4),
        Fixed::from_int(4),
        Fixed::from_int(6),
        Fixed::from_int(5),
    );
    let ran = backend.modify_target_region(&rect, &mut |view| {
        assert_eq!(view.width, 6);
        assert_eq!(view.height, 5);
        assert_eq!(view.stride, 16 * 4);
        for y in 0..view.height as i32 {
            for x in 0..view.width as i32 {
                view.pixels_mut()
                    .unwrap()
                    .set_pixel(x, y, &Color::rgb(255, 128, 64));
            }
        }
        Ok(())
    });
    assert_eq!(ran, Ok(true));

    let target = &backend.target;
    for py in 0..16i32 {
        for px in 0..16i32 {
            let p = target.read_pixels().unwrap().get_pixel(px, py);
            let in_rect = (4..10).contains(&px) && (4..9).contains(&py);
            if in_rect {
                assert_eq!((p.r, p.g, p.b), (255, 128, 64), "in-rect ({px},{py})");
            } else {
                assert_eq!((p.r, p.g, p.b), (0, 0, 0), "outside-rect ({px},{py})");
            }
        }
    }
}
#[test]
fn modify_target_region_propagates_callback_failure() {
    let mut backend =
        SwRenderer::new(Texture::owned(8, 8, ColorFormat::RGBA8888).expect("valid pixel storage"));
    let result = backend.modify_target_region(&Rect::new(0, 0, 4, 4), &mut |_| {
        Err(RenderError::ResourceLimit(RenderResource::Geometry))
    });
    assert_eq!(
        result,
        Err(RenderError::ResourceLimit(RenderResource::Geometry))
    );
    assert_eq!(backend.target.cache_revision, 1);
}
#[test]
fn region_writes_and_readback_share_checked_pixel_leases() {
    let mut bytes = [0x35; 44];
    let target = Texture::new(&mut bytes, 3, 3, ColorFormat::RGBA8888)
        .unwrap()
        .with_stride(16)
        .unwrap()
        .with_cache_revision(10);
    let mut renderer = SwRenderer::new(target);
    let mut copied = Texture::owned(1, 2, ColorFormat::RGBA8888)
        .unwrap()
        .with_cache_revision(20);
    let area = Rect::new(2, 1, 1, 2);
    let allocations = crate::test_support::tracked_allocations(|| {
        assert_eq!(
            renderer.modify_target_region(&area, &mut |view| {
                assert!(view.transient);
                let mut pixels = view.pixels_mut()?;
                assert_eq!(pixels.stride(), 16);
                assert_eq!(pixels.bytes().len(), 20);
                pixels.set_pixel(0, 0, &Color::rgb(255, 0, 0));
                pixels.set_pixel(0, 1, &Color::rgb(0, 255, 0));
                Ok(())
            }),
            Ok(true)
        );
        renderer.read_target_region(&area, &mut copied).unwrap();
    });
    assert_eq!(allocations, 0);
    assert_eq!(renderer.target.cache_revision, 11);
    assert_eq!(copied.cache_revision, 21);
    let pixels = copied.read_pixels().unwrap();
    assert_eq!(pixels.get_pixel(0, 0), Color::rgb(255, 0, 0));
    assert_eq!(pixels.get_pixel(0, 1), Color::rgb(0, 255, 0));
    let target = renderer.target.read_pixels().unwrap();
    assert!(target.bytes()[..24].iter().all(|byte| *byte == 0x35));
    assert!(target.bytes()[28..40].iter().all(|byte| *byte == 0x35));
}
#[test]
fn failed_source_cannot_be_read_back_or_modified_as_a_successful_frame() {
    let mut renderer = SwRenderer::new(Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap());
    renderer.failure = Some(RenderError::BackendFailure);
    let mut destination = Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap();
    let area = Rect::new(0, 0, 4, 4);
    assert_eq!(
        renderer.read_target_region(&area, &mut destination),
        Err(RenderError::BackendFailure)
    );
    assert!(matches!(
        renderer.sample_target_region(&area),
        Err(RenderError::BackendFailure)
    ));
    assert_eq!(
        renderer.modify_target_region(&area, &mut |_| panic!("failed frame callback")),
        Err(RenderError::BackendFailure)
    );
    assert_eq!(
        renderer.scroll_target_region(&area, Fixed::ZERO, Fixed::ONE),
        Err(RenderError::BackendFailure)
    );
    assert_eq!(renderer.target.cache_revision, 0);
    assert_eq!(destination.cache_revision, 0);
}
#[test]
fn raster_batches_advance_revision_without_pixel_allocations() {
    let target = Texture::owned(16, 16, ColorFormat::RGBA8888).unwrap();
    let mut renderer = SwRenderer::new(target);
    let area = Rect::new(0, 0, 16, 16);
    let fill = DrawCommand::Fill {
        area,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(30, 60, 90),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let blur = DrawCommand::ApplyBlur {
        alpha: Fixed::ONE / 2,
        region: area,
    };
    let allocations = crate::test_support::tracked_allocations(|| {
        for revision in 1..=4 {
            renderer
                .draw_request(&DrawRequest::new(&fill, area))
                .unwrap();
            assert_eq!(renderer.target.cache_revision, revision * 2 - 1);
            renderer
                .draw_request(&DrawRequest::new(&blur, area))
                .unwrap();
            assert_eq!(renderer.target.cache_revision, revision * 2);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(
        renderer.target.read_pixels().unwrap().get_pixel(8, 8),
        Color::rgb(30, 60, 90)
    );
}
#[test]
fn raster_writes_reject_readonly_targets_without_copying() {
    let bytes = [0u8; 16];
    let area = Rect::new(0, 0, 2, 2);
    let fill = DrawCommand::Fill {
        area,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(30, 60, 90),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let blur = DrawCommand::ApplyBlur {
        alpha: Fixed::ONE / 2,
        region: area,
    };
    for command in [&fill, &blur] {
        let texture = Texture::from_ref(&bytes, 2, 2, ColorFormat::RGBA8888).unwrap();
        let mut renderer = SwRenderer::new(texture);
        let allocations = crate::test_support::tracked_allocations(|| {
            assert_eq!(
                renderer.draw_request(&DrawRequest::new(command, area)),
                Err(RenderError::InvalidTexture)
            );
            assert_eq!(
                Canvas::flush(&mut renderer),
                Err(RenderError::InvalidTexture)
            );
        });
        assert_eq!(allocations, 0);
        assert_eq!(renderer.target.cache_revision, 0);
        assert_eq!(
            renderer.target.read_pixels().unwrap().bytes().as_ptr(),
            bytes.as_ptr()
        );
    }
}
#[test]
fn target_region_access_rejects_invalid_storage_before_writing() {
    let bytes = [0u8; 16];
    let mut renderer =
        SwRenderer::new(Texture::from_ref(&bytes, 2, 2, ColorFormat::RGBA8888).unwrap());
    let area = Rect::new(0, 0, 2, 2);
    assert_eq!(
        renderer.modify_target_region(&area, &mut |_| panic!("read-only target")),
        Err(RenderError::InvalidTexture)
    );
    assert_eq!(
        renderer.target.read_pixels().unwrap().bytes().as_ptr(),
        bytes.as_ptr()
    );
    let mut destination = Texture::owned(2, 2, ColorFormat::RGBA8888).unwrap();
    renderer.target.stride = 16;
    assert_eq!(
        renderer.read_target_region(&area, &mut destination),
        Err(RenderError::InvalidTexture)
    );
    assert_eq!(destination.cache_revision, 0);
    assert!(
        destination
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .all(|byte| *byte == 0)
    );
}
#[test]
fn scroll_target_region_shift_up_moves_rows_correctly() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    // Per-row red gradient (Y * 30) so each row is distinguishable.
    for y in 0..8 {
        for x in 0..8 {
            let off = (y * 8 + x) * 4;
            buf[off] = (y * 30) as u8;
            buf[off + 3] = 255;
        }
    }
    let tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(8),
        Fixed::from_int(8),
    );
    backend
        .scroll_target_region(&area, Fixed::ZERO, Fixed::from_int(-2))
        .unwrap();

    // Rows 0..6 should now hold pre-scroll rows 2..8; rows 6, 7
    // are the bottom strip the caller is meant to repaint, so
    // their post-shift contents are unspecified and not checked.
    for y in 0..6 {
        let src_y_before = y + 2;
        let p = backend.target.read_pixels().unwrap().get_pixel(0, y);
        assert_eq!(
            p.r,
            (src_y_before * 30) as u8,
            "row {y} should hold pre-scroll row {src_y_before}",
        );
    }
}
#[test]
fn scroll_target_region_shift_down_moves_rows_correctly() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    for y in 0..8 {
        for x in 0..8 {
            let off = (y * 8 + x) * 4;
            buf[off] = (y * 30) as u8;
            buf[off + 3] = 255;
        }
    }
    let tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(8),
        Fixed::from_int(8),
    );
    backend
        .scroll_target_region(&area, Fixed::ZERO, Fixed::from_int(2))
        .unwrap();

    for y in 2..8 {
        let src_y_before = y - 2;
        let p = backend.target.read_pixels().unwrap().get_pixel(0, y);
        assert_eq!(
            p.r,
            (src_y_before * 30) as u8,
            "row {y} should hold pre-scroll row {src_y_before}",
        );
    }
}
/// Sub-pixel dy truncates to zero physical pixels and is a no-op;
/// caller is expected to keep and re-submit the residue.
#[test]
fn scroll_target_region_sub_pixel_dy_is_noop() {
    let mut buf = vec![1u8; 4 * 4 * 4];
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        Fixed::from_int(4),
    );
    let half = Fixed::from_int(1) / Fixed::from_int(2);
    backend
        .scroll_target_region(&area, Fixed::ZERO, half)
        .unwrap();
    for px in backend.target.read_pixels().unwrap().bytes() {
        assert_eq!(*px, 1);
    }
}
/// Negative fractional movement must not round into a full-pixel transfer.
#[test]
fn scroll_target_region_negative_sub_pixel_dy_is_noop() {
    // Stripe the buf per-row so a 1-row shift would be visible.
    let mut buf = vec![0u8; 4 * 4 * 4];
    for y in 0..4 {
        for x in 0..4 {
            let off = (y * 4 + x) * 4;
            buf[off] = (y * 50) as u8;
            buf[off + 3] = 255;
        }
    }
    let snapshot = buf.clone();
    let tex = Texture::new(&mut buf, 4, 4, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(4),
        Fixed::from_int(4),
    );
    let neg_half = Fixed::ZERO - (Fixed::from_int(1) / Fixed::from_int(2));
    backend
        .scroll_target_region(&area, Fixed::ZERO, neg_half)
        .unwrap();
    assert_eq!(
        backend.target.read_pixels().unwrap().bytes(),
        snapshot.as_slice(),
        "negative sub-pixel dy must not modify the buffer"
    );
}
#[test]
fn scroll_target_region_shift_left_moves_columns_correctly() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    for y in 0..8 {
        for x in 0..8 {
            let off = (y * 8 + x) * 4;
            buf[off] = (x * 30) as u8;
            buf[off + 3] = 255;
        }
    }
    let tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(8),
        Fixed::from_int(8),
    );
    backend
        .scroll_target_region(&area, Fixed::from_int(-2), Fixed::ZERO)
        .unwrap();

    for x in 0..6 {
        let src_x_before = x + 2;
        let p = backend.target.read_pixels().unwrap().get_pixel(x, 3);
        assert_eq!(
            p.r,
            (src_x_before * 30) as u8,
            "col {x} should hold pre-scroll col {src_x_before}",
        );
    }
}
#[test]
fn scroll_target_region_shift_right_moves_columns_correctly() {
    let mut buf = vec![0u8; 8 * 8 * 4];
    for y in 0..8 {
        for x in 0..8 {
            let off = (y * 8 + x) * 4;
            buf[off] = (x * 30) as u8;
            buf[off + 3] = 255;
        }
    }
    let tex = Texture::new(&mut buf, 8, 8, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut backend = SwRenderer::new(tex);
    let area = Rect::new(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(8),
        Fixed::from_int(8),
    );
    backend
        .scroll_target_region(&area, Fixed::from_int(2), Fixed::ZERO)
        .unwrap();

    for x in 2..8 {
        let src_x_before = x - 2;
        let p = backend.target.read_pixels().unwrap().get_pixel(x, 3);
        assert_eq!(
            p.r,
            (src_x_before * 30) as u8,
            "col {x} should hold pre-scroll col {src_x_before}",
        );
    }
}
#[test]
fn opaque_mode_writes_full_alpha() {
    // Default mode (Opaque): every blend-pixel write must leave
    // dst.a = 255 regardless of source alpha. Regression guard
    // for the framebuffer path post-AlphaMode introduction.
    let mut buf = std::vec![0u8; 4 * 4];
    let mut tex = Texture::new(&mut buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.pixels_mut()
        .unwrap()
        .blend_pixel_int(0, 0, &Color::rgba(255, 0, 0, 100), 100);
    tex.pixels_mut()
        .unwrap()
        .blend_pixel_int(1, 0, &Color::rgba(0, 255, 0, 200), 200);
    assert_eq!(
        tex.read_pixels().unwrap().get_pixel(0, 0).a,
        255,
        "opaque mode: dst.a always 255"
    );
    assert_eq!(
        tex.read_pixels().unwrap().get_pixel(1, 0).a,
        255,
        "opaque mode: dst.a always 255"
    );
}
#[test]
fn blend_alpha_accumulates_on_clear_transparent() {
    // Blend mode + transparent dst (a=0): a single fill of partial
    // alpha must leave dst.a = src.a, not 255.
    let mut buf = std::vec![0u8; 4 * 4];
    let mut tex = Texture::new(&mut buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    tex.pixels_mut()
        .unwrap()
        .blend_pixel_int(0, 0, &Color::rgba(255, 0, 0, 128), 128);
    let p = tex.read_pixels().unwrap().get_pixel(0, 0);
    assert_eq!(
        p.a, 128,
        "blend mode + transparent dst: dst.a should equal src.a, got {}",
        p.a,
    );
}
#[test]
fn blend_alpha_blends_when_dst_partial() {
    // Two overlapping fills in Blend mode must compose alpha via
    //   out.a = src.a + dst.a * (255 − src.a) / 255
    // First fill leaves dst.a = 100; second fill src.a = 100 over
    // that should give roughly 100 + 100 × 155 / 255 = 161.
    let mut buf = std::vec![0u8; 4 * 4];
    let mut tex = Texture::new(&mut buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    tex.pixels_mut()
        .unwrap()
        .blend_pixel_int(0, 0, &Color::rgba(255, 0, 0, 100), 100);
    tex.pixels_mut()
        .unwrap()
        .blend_pixel_int(0, 0, &Color::rgba(0, 0, 255, 100), 100);
    let p = tex.read_pixels().unwrap().get_pixel(0, 0);
    // ±2 tolerance for u8 rounding in two-step source-over.
    let expected = 100 + (100 * 155) / 255;
    assert!(
        (p.a as i32 - expected).abs() <= 2,
        "blend mode source-over: expected ~{expected}, got {}",
        p.a,
    );
}
#[test]
fn blend_a_eq_255_writes_full_alpha_in_blend_mode() {
    // Source-over identity at a=255: fully opaque source covers
    // dst, so dst.a = 255 even in Blend mode. Pins the
    // short-circuit behaviour for the common case.
    let mut buf = std::vec![0u8; 4 * 4];
    let mut tex = Texture::new(&mut buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    tex.alpha_mode = AlphaMode::Blend;
    tex.pixels_mut()
        .unwrap()
        .blend_pixel_int(0, 0, &Color::rgba(255, 0, 0, 255), 255);
    assert_eq!(tex.read_pixels().unwrap().get_pixel(0, 0).a, 255);
}
