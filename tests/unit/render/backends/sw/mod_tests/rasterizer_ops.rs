use super::*;
use crate::render::font::{
    Font, FontFaceId, FontMetrics, FontProvider, FontSurfaceId, GlyphId, GlyphSurface, RasterGlyph,
    StaticBitmapFont, StaticBitmapFormat, StaticBitmapGlyph,
};
use crate::render::paint::{GradientStop, GradientUnits, LinearGradient, SpreadMode};
use crate::render::raster::{FillRule, LineCap, LineJoin};
use crate::render::scene::replay::{
    ReplayError, ReplayFrame, ReplayPlan, ReplayScopePlan, ReplayScratch, SceneResolver,
    replay_scene_with_scratch,
};
use crate::render::scene::{ResourceRef, SceneOp};
use crate::render::{PosedGlyphs, PreparedDraw};
use crate::types::PhysicalRect;
use alloc::borrow::Cow;
use alloc::vec;
use textflow::placement::GlyphFrame;
use textflow::shaping::{FlowPoint, PositionedGlyph};

static TEST_BITMAP_BYTES: [u8; 4] = [0xF0, 0xF0, 0xF0, 0xF0];
static TEST_BITMAP_ASCII: [StaticBitmapGlyph; 34] = {
    let mut table = [StaticBitmapGlyph::MISSING; 34];
    // Slot 33 is 'A' (0x41 - 0x20 = 33).
    table[33] = StaticBitmapGlyph::new(0, 4, 4, 0, 4, 5);
    table
};
static TEST_BITMAP_FONT: StaticBitmapFont = StaticBitmapFont::new(
    "test-bitmap",
    8,
    6,
    -2,
    8,
    StaticBitmapFormat::A1,
    &TEST_BITMAP_BYTES,
    &TEST_BITMAP_ASCII,
);

struct StaticSdfTestProvider;

static TEST_SDF_SAMPLES: [u8; 16] = [
    0, 0, 0, 0, //
    0, 255, 255, 0, //
    0, 255, 255, 0, //
    0, 0, 0, 0, //
];

static TEST_SDF_PROVIDER: StaticSdfTestProvider = StaticSdfTestProvider;

impl FontProvider for StaticSdfTestProvider {
    fn face_id(&self) -> FontFaceId {
        FontFaceId::new(0x4000_0000_0000_0042)
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        (ch == 'A').then_some(GlyphId::new(1))
    }

    fn glyph_advance(&self, glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
        (glyph == GlyphId::new(1)).then_some(Fixed::from_int(6))
    }

    fn raster(
        &self,
        glyph: GlyphId,
        _layout_ppem: u16,
        _output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        if glyph != GlyphId::new(1) {
            return None;
        }
        let surface = GlyphSurface::new(
            &TEST_SDF_SAMPLES,
            4,
            4,
            4,
            ::mirx::image::SampleLayout::A8,
            ::mirx::types::ByteAlignment::ONE,
            FontSurfaceId::new(0x4000_0000_0000_0043),
        )
        .ok()?;
        let region = ::mirx::image::Region::new(0, 0, 4, 4).ok()?;
        let representation =
            ::mirx::font::FontRepresentation::signed_distance(8, 2, 8, 4, 64, 16).ok()?;
        Some(RasterGlyph {
            surface,
            region: Some(region),
            offset_x: Fixed::ZERO,
            offset_y: Fixed::from_int(4),
            representation,
        })
    }

    fn metrics(&self, _ppem: u16) -> FontMetrics {
        FontMetrics {
            ascender: Fixed::from_int(6),
            descender: Fixed::from_int(-2),
            line_height: Fixed::from_int(8),
        }
    }

    fn memory_bytes(&self) -> usize {
        0
    }
}

fn bitmap_font() -> Font {
    Font::from_static_bitmap(&TEST_BITMAP_FONT)
}

fn sdf_font() -> Font {
    Font::from_static_provider("test-sdf", 8, &TEST_SDF_PROVIDER)
}

static SAMPLE_GRADIENT_STOPS: [GradientStop; 2] = [
    GradientStop::new(Fixed::ZERO, Color::rgb(255, 0, 0)),
    GradientStop::new(Fixed::ONE, Color::rgb(0, 0, 255)),
];

fn sample_linear_gradient() -> Paint {
    Paint::LinearGradient(LinearGradient {
        start: Point::ZERO,
        end: Point::new(1, 0),
        stops: Cow::Borrowed(&SAMPLE_GRADIENT_STOPS),
        spread: SpreadMode::Pad,
        units: GradientUnits::ObjectBoundingBox,
        transform: Transform::IDENTITY,
    })
}

fn make_renderer<'a>(
    rasterizer: SwRasterizer,
    buf: &'a mut [u8],
    w: u16,
    h: u16,
) -> SwRenderer<'a> {
    let tex = Texture::new(buf, w, h, ColorFormat::RGBA8888).expect("valid RGBA8888 storage");
    rasterizer.renderer(tex)
}

#[test]
fn rasterizer_presets_builders_queries_and_layout_sizes() {
    assert!(!SwRasterizer::BASIC.supports_projective());
    assert!(!SwRasterizer::BASIC.supports_path());
    assert!(!SwRasterizer::BASIC.supports_arc());
    assert!(!SwRasterizer::BASIC.supports_gradient());
    assert!(!SwRasterizer::BASIC.supports_transformed());
    assert!(!SwRasterizer::BASIC.supports_blur());
    assert!(!SwRasterizer::BASIC.supports_sdf_font());
    assert_eq!(SwRasterizer::BASIC.quality(), SwQuality::STANDARD);

    assert!(!SwRasterizer::AFFINE.supports_projective());
    assert!(SwRasterizer::AFFINE.supports_path());
    assert!(SwRasterizer::AFFINE.supports_arc());
    assert!(SwRasterizer::AFFINE.supports_gradient());
    assert!(SwRasterizer::AFFINE.supports_transformed());
    assert!(SwRasterizer::AFFINE.supports_blur());
    assert!(SwRasterizer::AFFINE.supports_sdf_font());

    assert!(SwRasterizer::PROJECTIVE.supports_projective());
    assert!(SwRasterizer::PROJECTIVE.supports_path());
    assert!(SwRasterizer::PROJECTIVE.supports_arc());
    assert!(SwRasterizer::PROJECTIVE.supports_gradient());
    assert!(SwRasterizer::PROJECTIVE.supports_transformed());
    assert!(SwRasterizer::PROJECTIVE.supports_blur());
    assert!(SwRasterizer::PROJECTIVE.supports_sdf_font());

    const CUSTOM: SwRasterizer = SwRasterizer::BASIC
        .with_arc()
        .with_quality(SwQuality::CRISP);
    assert!(CUSTOM.supports_arc());
    assert!(!CUSTOM.supports_path());
    assert!(!CUSTOM.supports_gradient());
    assert!(!CUSTOM.supports_transformed());
    assert!(!CUSTOM.supports_blur());
    assert!(!CUSTOM.supports_sdf_font());
    assert!(!CUSTOM.supports_projective());
    assert_eq!(CUSTOM.quality(), SwQuality::CRISP);

    const STRIPPED: SwRasterizer = SwRasterizer::PROJECTIVE
        .without_projective()
        .without_path()
        .without_arc()
        .without_gradient()
        .without_transformed()
        .without_blur()
        .without_sdf_font();
    assert!(!STRIPPED.supports_projective());
    assert!(!STRIPPED.supports_path());
    assert!(!STRIPPED.supports_arc());
    assert!(!STRIPPED.supports_gradient());
    assert!(!STRIPPED.supports_transformed());
    assert!(!STRIPPED.supports_blur());
    assert!(!STRIPPED.supports_sdf_font());

    // Exact compact value sizes: SwScratch holds 3 boxed optional scratch/cache
    // slots + readback Vec (24 B on 32-bit, 48 B on 64-bit), and SwRasterizer
    // holds 7 niche-optimized static pointers + SwQuality (36 B on 32-bit).
    assert_eq!(
        core::mem::size_of::<SwScratch>(),
        3 * core::mem::size_of::<usize>() + core::mem::size_of::<alloc::vec::Vec<u8>>()
    );
    assert!(core::mem::size_of::<SwRasterizer>() <= 7 * core::mem::size_of::<usize>() + 8);
}

#[test]
fn basic_rasterizer_fails_closed_for_all_gated_features() {
    let clip = Rect::new(0, 0, 24, 24);
    let path = Path::rect(2.into(), 2.into(), 12.into(), 12.into());
    let solid = Paint::Color(Color::rgb(255, 0, 0));
    let src_bytes = [255u8; 4 * 4 * 4];
    let src_tex = Texture::from_ref(&src_bytes, 4, 4, ColorFormat::RGBA8888).unwrap();
    let quad = [
        Point::new(2, 2),
        Point::new(10, 2),
        Point::new(10, 10),
        Point::new(2, 10),
    ];
    let rot = Transform::rotate_deg(Fixed::from_int(30));
    let bmp_font = bitmap_font();
    let bmp_glyphs = [PositionedGlyph::new(
        bmp_font.map_char('A').unwrap(),
        FlowPoint { x: 0, y: 0 },
    )];
    let posed_frames = [GlyphFrame::default()];
    let posed = PosedGlyphs::new(&bmp_glyphs, &posed_frames).unwrap();
    let sdf = sdf_font();
    let sdf_glyphs = [PositionedGlyph::new(
        sdf.map_char('A').unwrap(),
        FlowPoint { x: 0, y: 0 },
    )];

    let cases: [(&str, DrawCommand<'_>, RenderFeature); 14] = [
        (
            "fill_path",
            DrawCommand::FillPath {
                path: &path,
                transform: Transform::IDENTITY,
                paint: &solid,
                opa: 255,
                fill_rule: FillRule::NonZero,
            },
            RenderFeature::PathFill,
        ),
        (
            "stroke_path",
            DrawCommand::StrokePath {
                path: &path,
                transform: Transform::IDENTITY,
                paint: &solid,
                width: Fixed::from_int(2),
                opa: 255,
                line_cap: LineCap::Butt,
                line_join: LineJoin::Miter,
                miter_limit: Fixed::from_int(4),
                dash: &[],
            },
            RenderFeature::PathStroke,
        ),
        (
            "push_clip",
            DrawCommand::PushClip {
                path: &path,
                transform: Transform::IDENTITY,
                fill_rule: FillRule::EvenOdd,
            },
            RenderFeature::PathClip,
        ),
        (
            "diagonal_line",
            DrawCommand::Line {
                p1: Point::new(2, 2),
                p2: Point::new(14, 10),
                transform: Transform::IDENTITY,
                color: Color::rgb(255, 255, 255),
                width: Fixed::from_int(2),
                opa: 255,
            },
            RenderFeature::PathStroke,
        ),
        (
            "subpixel_aligned_line",
            DrawCommand::Line {
                p1: Point::new(Fixed::from_ratio(9, 4), Fixed::from_int(2)),
                p2: Point::new(Fixed::from_ratio(9, 4), Fixed::from_int(14)),
                transform: Transform::IDENTITY,
                color: Color::rgb(255, 255, 255),
                width: Fixed::ONE,
                opa: 255,
            },
            RenderFeature::PathStroke,
        ),
        (
            "arc",
            DrawCommand::Arc {
                center: Point::new(12, 12),
                transform: Transform::IDENTITY,
                radius: Fixed::from_int(6),
                start_angle: Fixed::ZERO,
                end_angle: Fixed::from_int(180),
                color: Color::rgb(0, 255, 0),
                width: Fixed::from_int(2),
                opa: 255,
            },
            RenderFeature::Arc,
        ),
        (
            "apply_blur",
            DrawCommand::ApplyBlur {
                alpha: Fixed::HALF,
                region: clip,
            },
            RenderFeature::Blur,
        ),
        (
            "fill_quad",
            DrawCommand::Fill {
                area: Rect::new(2, 2, 8, 8),
                transform: Transform::IDENTITY,
                quad: Some(quad),
                color: Color::rgb(255, 0, 0),
                radius: Fixed::ZERO,
                opa: 255,
            },
            RenderFeature::AffineGeometry,
        ),
        (
            "border_quad",
            DrawCommand::Border {
                area: Rect::new(2, 2, 8, 8),
                transform: Transform::IDENTITY,
                quad: Some(quad),
                color: Color::rgb(255, 0, 0),
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 255,
            },
            RenderFeature::AffineGeometry,
        ),
        (
            "blit_quad",
            DrawCommand::Blit {
                pos: Point::new(2, 2),
                size: Point::new(8, 8),
                transform: Transform::IDENTITY,
                quad: Some(quad),
                texture: &src_tex,
                src_rect: None,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            RenderFeature::AffineGeometry,
        ),
        (
            "rotated_fill",
            DrawCommand::Fill {
                area: Rect::new(2, 2, 8, 8),
                transform: rot,
                quad: None,
                color: Color::rgb(255, 0, 0),
                radius: Fixed::ZERO,
                opa: 255,
            },
            RenderFeature::AffineGeometry,
        ),
        (
            "rotated_blit",
            DrawCommand::Blit {
                pos: Point::new(2, 2),
                size: Point::new(4, 4),
                transform: rot,
                quad: None,
                texture: &src_tex,
                src_rect: None,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            RenderFeature::AffineGeometry,
        ),
        (
            "posed_glyph_run",
            DrawCommand::PosedGlyphRun {
                pos: Point::new(2, 2),
                transform: Transform::IDENTITY,
                glyphs: posed,
                font: &bmp_font,
                color: Color::rgb(255, 255, 255),
                style: crate::render::GlyphStyle::PLAIN,
                opa: 255,
            },
            RenderFeature::AffineGeometry,
        ),
        (
            "sdf_glyph_run",
            DrawCommand::GlyphRun {
                pos: Point::new(2, 2),
                transform: Transform::IDENTITY,
                glyphs: &sdf_glyphs,
                font: &sdf,
                color: Color::rgb(255, 255, 255),
                style: crate::render::GlyphStyle::PLAIN,
                opa: 255,
            },
            RenderFeature::SdfFont,
        ),
    ];

    for (name, cmd, expected) in cases {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut renderer = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        let req = DrawRequest::new(&cmd, clip);
        assert_eq!(
            Renderer::route(&renderer, &req),
            Err(RenderError::Unsupported(expected)),
            "route mismatch for {name}"
        );
        assert_eq!(
            renderer.draw_request(&req),
            Err(RenderError::Unsupported(expected)),
            "draw_request mismatch for {name}"
        );
        // Direct SwRenderer::draw also latches the exact same Unsupported error.
        let mut buf2 = vec![0u8; 24 * 24 * 4];
        let mut direct = make_renderer(SwRasterizer::BASIC, &mut buf2, 24, 24);
        direct.draw(&cmd, &clip);
        assert_eq!(
            Canvas::flush(&mut direct),
            Err(RenderError::Unsupported(expected)),
            "direct draw flush mismatch for {name}"
        );
    }

    // Canvas methods latch the matching Unsupported error as well.
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.fill_path(&path, &clip, &solid, 255, FillRule::NonZero);
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::PathFill))
        );
    }
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.stroke_path(
            &path,
            &clip,
            Fixed::ONE,
            &solid,
            255,
            LineCap::Butt,
            LineJoin::Miter,
            Fixed::from_int(4),
            &[],
        );
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
    }
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.push_clip(&path, &Transform::IDENTITY, FillRule::EvenOdd);
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::PathClip))
        );
    }
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.draw_line(
            Point::new(1, 1),
            Point::new(10, 8),
            &clip,
            Fixed::ONE,
            &Color::rgb(255, 0, 0),
            255,
        );
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
    }
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.draw_arc(
            Point::new(12, 12),
            Fixed::from_int(6),
            Fixed::ZERO,
            Fixed::from_int(90),
            &clip,
            Fixed::from_int(2),
            &Color::rgb(255, 0, 0),
            255,
        );
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::Arc))
        );
    }
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.draw_posed_glyph_run(
            &Point::new(2, 2),
            posed,
            &bmp_font,
            &clip,
            &Color::rgb(255, 255, 255),
            255,
        );
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::AffineGeometry))
        );
    }
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        r.draw_glyph_run(
            &Point::new(2, 2),
            &sdf_glyphs,
            &sdf,
            &clip,
            &Color::rgb(255, 255, 255),
            255,
        );
        assert_eq!(
            Canvas::flush(&mut r),
            Err(RenderError::Unsupported(RenderFeature::SdfFont))
        );
    }

    // Renderer::blur_target_region routes via software_rasterizer() on both SwRenderer and SwBandRenderer.
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        assert_eq!(
            r.blur_target_region(Fixed::HALF, &clip),
            Err(RenderError::Unsupported(RenderFeature::Blur))
        );
        assert_eq!(r.blur_target_region(Fixed::ZERO, &clip), Ok(()));
    }
    {
        let mut buf = vec![0u8; 24 * 8 * 4];
        let sw = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 8);
        let viewport = Viewport::new(24, 24, Fixed::ONE);
        let band_area = PhysicalRect::new(0, 0, 24, 8).unwrap();
        let mut band = SwBandRenderer::new(sw, band_area, viewport);
        assert!(!band.software_rasterizer().supports_blur());
        assert_eq!(
            band.blur_target_region(Fixed::HALF, &Rect::new(0, 0, 24, 8)),
            Err(RenderError::Unsupported(RenderFeature::Blur))
        );
    }

    // PreparedDraw::submit on BASIC rejects explicit-quad, transformed, and projective blits.
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        let waker = core::task::Waker::noop();
        let mut cx = core::task::Context::from_waker(waker);

        let quad_cmd = DrawCommand::Blit {
            pos: Point::new(2, 2),
            size: Point::new(4, 4),
            transform: Transform::IDENTITY,
            quad: Some(quad),
            texture: &src_tex,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        };
        let core::task::Poll::Ready(Ok(prepared)) = PreparedDraw::poll_cpu(
            DrawRequest::new(&quad_cmd, clip),
            RenderRoute::Native,
            Fixed::ONE,
            &mut cx,
        ) else {
            panic!("prepared quad blit");
        };
        assert_eq!(
            Renderer::submit(&mut r, &prepared),
            Err(RenderError::Unsupported(RenderFeature::AffineGeometry))
        );

        let proj_cmd = DrawCommand::Blit {
            pos: Point::new(2, 2),
            size: Point::new(4, 4),
            transform: Transform::IDENTITY,
            quad: None,
            texture: &src_tex,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        };
        let proj = Transform3D::translate(Fixed::ONE, Fixed::ONE);
        let core::task::Poll::Ready(Ok(prepared_proj)) = PreparedDraw::poll_cpu(
            DrawRequest::new(&proj_cmd, clip).with_projective(proj),
            RenderRoute::Native,
            Fixed::ONE,
            &mut cx,
        ) else {
            panic!("prepared projective blit");
        };
        assert_eq!(
            Renderer::submit(&mut r, &prepared_proj),
            Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry))
        );
    }
}

#[test]
fn basic_degenerate_lines_and_crisp_circular_border_fallback_succeed() {
    let clip = Rect::new(0, 0, 32, 32);
    let mut buf = vec![0u8; 32 * 32 * 4];
    let mut renderer = make_renderer(
        SwRasterizer::BASIC.with_quality(SwQuality::CRISP),
        &mut buf,
        32,
        32,
    );

    // Zero-width, zero-length, and zero-opacity lines are no-ops even on BASIC (never PathStroke).
    let degenerate_lines = [
        (Point::new(2, 2), Point::new(14, 10), Fixed::ZERO, 255),
        (Point::new(5, 5), Point::new(5, 5), Fixed::from_int(3), 255),
        (Point::new(2, 2), Point::new(14, 10), Fixed::from_int(2), 0),
    ];
    for (p1, p2, width, opa) in degenerate_lines {
        let cmd = DrawCommand::Line {
            p1,
            p2,
            transform: Transform::IDENTITY,
            color: Color::rgb(255, 0, 0),
            width,
            opa,
        };
        let req = DrawRequest::new(&cmd, clip);
        assert_eq!(Renderer::route(&renderer, &req), Ok(RenderRoute::Native));
        assert_eq!(renderer.draw_request(&req), Ok(()));
        renderer.draw_line(p1, p2, &clip, width, &Color::rgb(255, 0, 0), opa);
        assert_eq!(Canvas::flush(&mut renderer), Ok(()));
    }
    assert!(
        renderer
            .target
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .all(|&b| b == 0)
    );

    // Circular Border under SwQuality::CRISP (analytic_circle_border = true) with arc: None
    // falls through cleanly to the general rounded border rasterizer.
    let circle_border = DrawCommand::Border {
        area: Rect::new(4, 4, 20, 20),
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(40, 200, 120),
        width: Fixed::from_int(2),
        radius: Fixed::from_int(10),
        opa: 255,
    };
    assert_eq!(
        renderer.draw_request(&DrawRequest::new(&circle_border, clip)),
        Ok(())
    );
    let px = renderer.target.read_pixels().unwrap();
    // Ring edge is painted; hollow interior center (14, 14) stays empty.
    assert!(px.get_pixel(14, 5).g > 150);
    assert_eq!(px.get_pixel(14, 14), Color::rgba(0, 0, 0, 0));
}

#[test]
fn incremental_opt_ins_enforce_cross_ops_boundaries() {
    let clip = Rect::new(0, 0, 32, 32);

    // 1. BASIC.with_arc() without path: analytic arcs succeed, thick fallback arcs fail closed with PathStroke.
    {
        let mut buf = vec![0u8; 32 * 32 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC.with_arc(), &mut buf, 32, 32);

        let analytic = DrawCommand::Arc {
            center: Point::new(16, 16),
            transform: Transform::IDENTITY,
            radius: Fixed::from_int(10),
            start_angle: Fixed::ZERO,
            end_angle: Fixed::from_int(90),
            color: Color::rgb(0, 220, 80),
            width: Fixed::from_int(2),
            opa: 255,
        };
        assert_eq!(r.draw_request(&DrawRequest::new(&analytic, clip)), Ok(()));
        assert!(
            r.target
                .read_pixels()
                .unwrap()
                .bytes()
                .chunks_exact(4)
                .any(|p| p[1] > 100)
        );

        let degenerate = DrawCommand::Arc {
            center: Point::new(16, 16),
            transform: Transform::IDENTITY,
            radius: Fixed::from_int(10),
            start_angle: Fixed::from_int(45),
            end_angle: Fixed::from_int(45),
            color: Color::rgb(0, 220, 80),
            width: Fixed::from_int(2),
            opa: 255,
        };
        assert_eq!(r.draw_request(&DrawRequest::new(&degenerate, clip)), Ok(()));

        // width/2 > radius triggers the non-analytic path fallback -> PathStroke when path: None.
        let thick_fallback = DrawCommand::Arc {
            center: Point::new(16, 16),
            transform: Transform::IDENTITY,
            radius: Fixed::from_int(3),
            start_angle: Fixed::ZERO,
            end_angle: Fixed::from_int(180),
            color: Color::rgb(255, 80, 0),
            width: Fixed::from_int(10),
            opa: 255,
        };
        assert_eq!(
            Renderer::route(&r, &DrawRequest::new(&thick_fallback, clip)),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(
            r.draw_request(&DrawRequest::new(&thick_fallback, clip)),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );

        let mut buf2 = vec![0u8; 32 * 32 * 4];
        let mut r2 = make_renderer(
            SwRasterizer::BASIC.with_arc().with_path(),
            &mut buf2,
            32,
            32,
        );
        assert_eq!(
            r2.draw_request(&DrawRequest::new(&thick_fallback, clip)),
            Ok(())
        );
    }

    // 2. BASIC.with_path() without gradient: solid paths & clips succeed, gradient paths fail with GradientPaint.
    {
        let path = Path::rect(4.into(), 4.into(), 16.into(), 16.into());
        let solid = Paint::Color(Color::rgb(30, 120, 240));
        let grad = sample_linear_gradient();

        let mut buf = vec![0u8; 32 * 32 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC.with_path(), &mut buf, 32, 32);

        let solid_fill = DrawCommand::FillPath {
            path: &path,
            transform: Transform::IDENTITY,
            paint: &solid,
            opa: 255,
            fill_rule: FillRule::NonZero,
        };
        assert_eq!(r.draw_request(&DrawRequest::new(&solid_fill, clip)), Ok(()));
        assert_eq!(
            r.target.read_pixels().unwrap().get_pixel(10, 10),
            Color::rgb(30, 120, 240)
        );

        let grad_fill = DrawCommand::FillPath {
            path: &path,
            transform: Transform::IDENTITY,
            paint: &grad,
            opa: 255,
            fill_rule: FillRule::NonZero,
        };
        assert_eq!(
            Renderer::route(&r, &DrawRequest::new(&grad_fill, clip)),
            Err(RenderError::Unsupported(RenderFeature::GradientPaint))
        );
        assert_eq!(
            r.draw_request(&DrawRequest::new(&grad_fill, clip)),
            Err(RenderError::Unsupported(RenderFeature::GradientPaint))
        );

        let grad_stroke = DrawCommand::StrokePath {
            path: &path,
            transform: Transform::IDENTITY,
            paint: &grad,
            width: Fixed::from_int(2),
            opa: 255,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: Fixed::from_int(4),
            dash: &[],
        };
        assert_eq!(
            Renderer::route(&r, &DrawRequest::new(&grad_stroke, clip)),
            Err(RenderError::Unsupported(RenderFeature::GradientPaint))
        );

        // Opting into gradient enables both gradient fill and gradient stroke.
        let mut buf2 = vec![0u8; 32 * 32 * 4];
        let mut r2 = make_renderer(
            SwRasterizer::BASIC.with_path().with_gradient(),
            &mut buf2,
            32,
            32,
        );
        assert_eq!(r2.draw_request(&DrawRequest::new(&grad_fill, clip)), Ok(()));
        assert_eq!(
            r2.draw_request(&DrawRequest::new(&grad_stroke, clip)),
            Ok(())
        );
    }

    // 3. BASIC.with_transformed() enforces secondary checks inside draw_transformed.
    {
        let rot = Transform::rotate_deg(Fixed::from_int(25));
        let path = Path::rect(4.into(), 4.into(), 12.into(), 12.into());
        let solid = Paint::Color(Color::rgb(200, 50, 50));
        let sdf = sdf_font();
        let sdf_glyphs = [PositionedGlyph::new(
            sdf.map_char('A').unwrap(),
            FlowPoint { x: 0, y: 0 },
        )];

        let mut buf = vec![0u8; 32 * 32 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC.with_transformed(), &mut buf, 32, 32);

        let rot_fill = DrawCommand::Fill {
            area: Rect::new(8, 8, 12, 12),
            transform: rot,
            quad: None,
            color: Color::rgb(200, 50, 50),
            radius: Fixed::ZERO,
            opa: 255,
        };
        assert_eq!(r.draw_request(&DrawRequest::new(&rot_fill, clip)), Ok(()));

        let rot_border = DrawCommand::Border {
            area: Rect::new(8, 8, 12, 12),
            transform: rot,
            quad: None,
            color: Color::rgb(200, 50, 50),
            width: Fixed::from_int(2),
            radius: Fixed::ZERO,
            opa: 255,
        };
        assert_eq!(
            r.draw_request(&DrawRequest::new(&rot_border, clip)),
            Err(RenderError::Unsupported(RenderFeature::PathFill))
        );

        let rot_path = DrawCommand::FillPath {
            path: &path,
            transform: rot,
            paint: &solid,
            opa: 255,
            fill_rule: FillRule::NonZero,
        };
        assert_eq!(
            r.draw_request(&DrawRequest::new(&rot_path, clip)),
            Err(RenderError::Unsupported(RenderFeature::PathFill))
        );

        let rot_arc = DrawCommand::Arc {
            center: Point::new(16, 16),
            transform: rot,
            radius: Fixed::from_int(6),
            start_angle: Fixed::ZERO,
            end_angle: Fixed::from_int(90),
            color: Color::rgb(200, 50, 50),
            width: Fixed::from_int(2),
            opa: 255,
        };
        assert_eq!(
            r.draw_request(&DrawRequest::new(&rot_arc, clip)),
            Err(RenderError::Unsupported(RenderFeature::Arc))
        );

        let rot_sdf = DrawCommand::GlyphRun {
            pos: Point::new(8, 8),
            transform: rot,
            glyphs: &sdf_glyphs,
            font: &sdf,
            color: Color::rgb(255, 255, 255),
            style: crate::render::GlyphStyle::PLAIN,
            opa: 255,
        };
        assert_eq!(
            r.draw_request(&DrawRequest::new(&rot_sdf, clip)),
            Err(RenderError::Unsupported(RenderFeature::SdfFont))
        );
    }

    // 4. BASIC.with_blur() and BASIC.with_sdf_font() work independently.
    {
        let mut buf = vec![0u8; 16 * 16 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC.with_blur(), &mut buf, 16, 16);
        r.fill_rect(
            &Rect::new(4, 4, 8, 8),
            &Rect::new(0, 0, 16, 16),
            &Color::rgb(255, 255, 255),
            Fixed::ZERO,
            255,
        );
        let blur_cmd = DrawCommand::ApplyBlur {
            alpha: Fixed::HALF,
            region: Rect::new(0, 0, 16, 16),
        };
        assert_eq!(
            r.draw_request(&DrawRequest::new(&blur_cmd, Rect::new(0, 0, 16, 16))),
            Ok(())
        );
        assert!(r.target.read_pixels().unwrap().get_pixel(3, 8).r > 0);
    }
    {
        let sdf = sdf_font();
        let sdf_glyphs = [PositionedGlyph::new(
            sdf.map_char('A').unwrap(),
            FlowPoint { x: 0, y: 0 },
        )];
        let mut buf = vec![0u8; 16 * 16 * 4];
        let mut r = make_renderer(SwRasterizer::BASIC.with_sdf_font(), &mut buf, 16, 16);
        let cmd = DrawCommand::GlyphRun {
            pos: Point::new(4, 2),
            transform: Transform::IDENTITY,
            glyphs: &sdf_glyphs,
            font: &sdf,
            color: Color::rgb(255, 255, 255),
            style: crate::render::GlyphStyle::PLAIN,
            opa: 255,
        };
        assert_eq!(
            r.draw_request(&DrawRequest::new(&cmd, Rect::new(0, 0, 16, 16))),
            Ok(())
        );
        assert!(
            r.target
                .read_pixels()
                .unwrap()
                .bytes()
                .chunks_exact(4)
                .any(|p| p[0] > 0)
        );
    }
}

#[test]
fn scene_replay_blur_fails_closed_under_basic_rasterizer() {
    let ops = [
        SceneOp::GroupBegin {
            transform: None,
            projective: None,
            opacity: None,
            clip: None,
            mask: None,
            filter: Some(ResourceRef::Token("blur:2".into())),
            disjoint_hint: false,
        },
        SceneOp::FillRect {
            area: Rect::new(4, 4, 8, 8),
            transform: Transform::IDENTITY,
            quad: None,
            color: Color::rgb(255, 0, 0),
            radius: Fixed::ZERO,
            opa: 255,
        },
        SceneOp::GroupEnd,
    ];

    struct EmptyResolver;
    impl SceneResolver for EmptyResolver {
        fn font(&self, _: &ResourceRef) -> Option<&Font> {
            None
        }
        fn texture(&self, _: &ResourceRef) -> Option<&Texture<'_>> {
            None
        }
    }

    let mut buf = vec![0u8; 24 * 24 * 4];
    let mut renderer = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
    let mut frames = [ReplayFrame::EMPTY; 8];
    let mut routes = [ReplayPlan::EMPTY; 8];
    let mut scopes = [ReplayScopePlan::EMPTY; 8];
    let mut rgba = vec![0u8; 24 * 24 * 4];
    let scratch = ReplayScratch::new(&mut frames, &mut routes, &mut scopes).with_rgba(&mut rgba);
    assert_eq!(
        replay_scene_with_scratch(
            &ops,
            &mut renderer,
            &Rect::new(0, 0, 24, 24),
            &EmptyResolver,
            scratch,
        ),
        Err(ReplayError::Render(RenderError::Unsupported(
            RenderFeature::Blur
        )))
    );
}

#[test]
fn sw_scratch_allocates_zero_heap_under_basic_and_basic_with_arc() {
    let mut scratch = SwScratch::new();
    assert!(scratch.path.is_none());
    assert!(scratch.clip.is_none());
    assert!(scratch.has_no_retained_buffers());

    // Setting a zero clip hint must not allocate SwClipScratch.
    scratch.set_clip_mask_reserve_hint(0);
    assert!(scratch.clip.is_none());

    let mut target_buf = vec![0u8; 32 * 32 * 4];
    let src_bytes = [200u8; 4 * 4 * 4];
    let src_tex = Texture::from_ref(&src_bytes, 4, 4, ColorFormat::RGBA8888).unwrap();
    let font = bitmap_font();
    let glyphs = [PositionedGlyph::new(
        font.map_char('A').unwrap(),
        FlowPoint { x: 0, y: 0 },
    )];
    let clip = Rect::new(0, 0, 32, 32);

    let allocs = crate::test_support::tracked_allocations(|| {
        let tex = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRasterizer::BASIC
            .with_arc()
            .with_quality(SwQuality::CRISP)
            .with_scratch(tex, &mut scratch);
        r.clear(
            &PhysicalRect::new(0, 0, 32, 32).unwrap(),
            &Color::rgb(10, 20, 30),
        );
        r.fill_rect(
            &Rect::new(2, 2, 12, 10),
            &clip,
            &Color::rgb(200, 60, 40),
            Fixed::from_int(3),
            255,
        );
        r.stroke_rect(
            &Rect::new(2, 2, 12, 10),
            &clip,
            Fixed::ONE,
            &Color::rgb(255, 255, 255),
            Fixed::from_int(3),
            255,
        );
        r.draw_line(
            Point::new(2, 16),
            Point::new(28, 16),
            &clip,
            Fixed::from_int(2),
            &Color::rgb(80, 200, 120),
            255,
        );
        r.blit(
            &src_tex,
            &Rect::new(0, 0, 4, 4),
            Point::new(20, 2),
            Point::new(4, 4),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        r.draw_glyph_run(
            &Point::new(2, 20),
            &glyphs,
            &font,
            &clip,
            &Color::rgb(255, 255, 255),
            255,
        );
        r.draw_arc(
            Point::new(22, 22),
            Fixed::from_int(6),
            Fixed::ZERO,
            Fixed::from_int(180),
            &clip,
            Fixed::from_int(2),
            &Color::rgb(100, 180, 255),
            255,
        );
        r.pop_clip();
        assert_eq!(Canvas::flush(&mut r), Ok(()));
    });

    assert_eq!(allocs, 0);
    assert!(scratch.path.is_none());
    assert!(scratch.clip.is_none());
    assert!(scratch.has_no_retained_buffers());
}

#[test]
fn basic_rasterizer_renders_rgb888_primitives_accurately() {
    let w = 24u16;
    let h = 24u16;
    let clip = Rect::new(0, 0, i32::from(w), i32::from(h));
    let mut rgb888_buf = vec![0u8; usize::from(w) * usize::from(h) * 3];
    let mut rgba_buf = vec![0u8; usize::from(w) * usize::from(h) * 4];
    let src_rgb = [10u8, 180, 90, 20, 170, 80, 30, 160, 70, 40, 150, 60];
    let src_tex = Texture::from_ref(&src_rgb, 2, 2, ColorFormat::RGB888).unwrap();
    let font = bitmap_font();
    let glyphs = [PositionedGlyph::new(
        font.map_char('A').unwrap(),
        FlowPoint { x: 0, y: 0 },
    )];

    let render_all = |buf: &mut [u8], format: ColorFormat| {
        let tex = Texture::new(buf, w, h, format).unwrap();
        let mut r = SwRasterizer::BASIC.renderer(tex);
        r.clear(
            &PhysicalRect::new(0, 0, w, h).unwrap(),
            &Color::rgb(12, 34, 56),
        );
        r.fill_rect(
            &Rect::new(2, 2, 8, 6),
            &clip,
            &Color::rgb(220, 60, 40),
            Fixed::from_int(2),
            200,
        );
        r.stroke_rect(
            &Rect::new(12, 2, 10, 8),
            &clip,
            Fixed::ONE,
            &Color::rgb(40, 210, 90),
            Fixed::from_int(2),
            255,
        );
        r.draw_line(
            Point::new(2, 12),
            Point::new(20, 12),
            &clip,
            Fixed::from_int(2),
            &Color::rgb(250, 200, 30),
            255,
        );
        r.blit(
            &src_tex,
            &Rect::new(0, 0, 2, 2),
            Point::new(18, 16),
            Point::new(2, 2),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        r.draw_glyph_run(
            &Point::new(2, 15),
            &glyphs,
            &font,
            &clip,
            &Color::rgb(240, 240, 250),
            255,
        );
        assert_eq!(Canvas::flush(&mut r), Ok(()));
    };

    render_all(&mut rgb888_buf, ColorFormat::RGB888);
    render_all(&mut rgba_buf, ColorFormat::RGBA8888);

    // Every pixel's R, G, B channels in RGB888 must match RGBA8888 bit-for-bit.
    for y in 0..usize::from(h) {
        for x in 0..usize::from(w) {
            let i3 = (y * usize::from(w) + x) * 3;
            let i4 = (y * usize::from(w) + x) * 4;
            assert_eq!(
                &rgb888_buf[i3..i3 + 3],
                &rgba_buf[i4..i4 + 3],
                "RGB888 mismatch at ({x}, {y})"
            );
        }
    }
    // Sanity-check background, line, blit, and glyph pixels were actually written.
    assert_eq!(&rgb888_buf[0..3], &[12, 34, 56]);
    let line_off = (12 * usize::from(w) + 6) * 3;
    assert_eq!(&rgb888_buf[line_off..line_off + 3], &[250, 200, 30]);
    let blit_off = (16 * usize::from(w) + 18) * 3;
    assert_eq!(&rgb888_buf[blit_off..blit_off + 3], &[10, 180, 90]);
}

#[test]
fn basic_rasterizer_rejects_curly_underline_without_mutating_framebuffer() {
    use crate::render::text_style::{GlyphStyle, UnderlineStyle};

    let clip = Rect::new(0, 0, 24, 24);
    let font = bitmap_font();
    let glyphs = [PositionedGlyph::new(
        font.map_char('A').unwrap(),
        FlowPoint { x: 0, y: 0 },
    )];
    let sentinel = vec![0x5Au8; 24 * 24 * 4];

    let curly_cmd = DrawCommand::GlyphRun {
        pos: Point::new(2, 4),
        transform: Transform::IDENTITY,
        glyphs: &glyphs,
        font: &font,
        color: Color::rgb(255, 255, 255),
        style: GlyphStyle::PLAIN.underline(UnderlineStyle::Curly),
        opa: 255,
    };

    // 1. Axis-aligned Curly underline on BASIC (path: None): route, draw_request, and direct draw
    //    all fail closed with PathStroke without mutating a single framebuffer byte.
    {
        let mut buf = sentinel.clone();
        let mut renderer = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        let req = DrawRequest::new(&curly_cmd, clip);
        assert_eq!(
            Renderer::route(&renderer, &req),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(
            renderer.draw_request(&req),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(
            renderer.target.read_pixels().unwrap().bytes(),
            &sentinel[..]
        );
    }
    {
        let mut buf = sentinel.clone();
        let mut direct = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        direct.draw(&curly_cmd, &clip);
        assert_eq!(
            Canvas::flush(&mut direct),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(direct.target.read_pixels().unwrap().bytes(), &sentinel[..]);
    }

    // 2. Rotated Curly underline on BASIC.with_transformed() (path: None) also fails closed
    //    before mutating any framebuffer pixel.
    {
        let rot_curly = DrawCommand::GlyphRun {
            pos: Point::new(4, 4),
            transform: Transform::rotate_deg(Fixed::from_int(15)),
            glyphs: &glyphs,
            font: &font,
            color: Color::rgb(255, 255, 255),
            style: GlyphStyle::PLAIN.underline(UnderlineStyle::Curly),
            opa: 255,
        };
        let mut buf = sentinel.clone();
        let mut renderer = make_renderer(SwRasterizer::BASIC.with_transformed(), &mut buf, 24, 24);
        let req = DrawRequest::new(&rot_curly, clip);
        assert_eq!(
            Renderer::route(&renderer, &req),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(
            renderer.draw_request(&req),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(
            renderer.target.read_pixels().unwrap().bytes(),
            &sentinel[..]
        );

        let mut buf2 = sentinel.clone();
        let mut direct = make_renderer(SwRasterizer::BASIC.with_transformed(), &mut buf2, 24, 24);
        direct.draw(&rot_curly, &clip);
        assert_eq!(
            Canvas::flush(&mut direct),
            Err(RenderError::Unsupported(RenderFeature::PathStroke))
        );
        assert_eq!(direct.target.read_pixels().unwrap().bytes(), &sentinel[..]);
    }

    // 3. Rect-based decorations (Single/Double/Dotted/Dashed underline & Strikethrough) still
    //    render cleanly on BASIC without needing path ops.
    for style in [
        GlyphStyle::PLAIN.underline(UnderlineStyle::Single),
        GlyphStyle::PLAIN.underline(UnderlineStyle::Double),
        GlyphStyle::PLAIN.underline(UnderlineStyle::Dotted),
        GlyphStyle::PLAIN.underline(UnderlineStyle::Dashed),
        GlyphStyle::STRIKETHROUGH,
    ] {
        let cmd = DrawCommand::GlyphRun {
            pos: Point::new(2, 4),
            transform: Transform::IDENTITY,
            glyphs: &glyphs,
            font: &font,
            color: Color::rgb(255, 255, 255),
            style,
            opa: 255,
        };
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut renderer = make_renderer(SwRasterizer::BASIC, &mut buf, 24, 24);
        let req = DrawRequest::new(&cmd, clip);
        assert_eq!(Renderer::route(&renderer, &req), Ok(RenderRoute::Native));
        assert_eq!(renderer.draw_request(&req), Ok(()));
        assert!(
            renderer
                .target
                .read_pixels()
                .unwrap()
                .bytes()
                .iter()
                .any(|&b| b != 0),
            "expected pixels painted for {style:?} on BASIC"
        );
    }

    // 4. Opting into path ops enables Curly underline cleanly.
    {
        let mut buf = vec![0u8; 24 * 24 * 4];
        let mut renderer = make_renderer(SwRasterizer::BASIC.with_path(), &mut buf, 24, 24);
        let req = DrawRequest::new(&curly_cmd, clip);
        assert_eq!(Renderer::route(&renderer, &req), Ok(RenderRoute::Native));
        assert_eq!(renderer.draw_request(&req), Ok(()));
        assert!(
            renderer
                .target
                .read_pixels()
                .unwrap()
                .bytes()
                .iter()
                .any(|&b| b != 0)
        );
    }
}
