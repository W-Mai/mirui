use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;
use core::task::{Context, Poll, Waker};

use super::*;
use crate::render::backends::sw::{SwBandRenderer, SwQuality, SwRasterizer, SwRenderer};
use crate::render::canvas::{Canvas, Paint};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::font::Font;
use crate::render::paint::{
    GradientStop, GradientUnits, LinearGradient, RadialGradient, SpreadMode,
};
use crate::render::path::Path;
use crate::render::raster::{FillRule, LineCap, LineJoin};
use crate::render::renderer::{DrawRequest, RenderError, RenderFeature, RenderRoute, Renderer};
use crate::render::scratch::PlaneLayout;
use crate::render::target::{TargetAlpha, TargetDescriptor, TargetPlan};
use crate::render::texture::{ColorFormat, Texture};
use crate::render::{PosedGlyphs, PreparedDraw, RenderEngine};
use crate::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Transform3D, Viewport};
use crate::ui::Style;
use crate::ui::theme::WidgetState;
use crate::ui::view::PaintCtx;

fn assert_exact_partition(area: PhysicalRect, cap_pixels: usize) -> Vec<PhysicalRect> {
    let mut iter = BandStripIter::new(area, cap_pixels);
    let mut strips = Vec::new();
    while let Some(strip) = iter.next() {
        assert!(!strip.is_empty(), "strip must be non-empty: {strip:?}");
        assert!(
            usize::from(strip.width()) * usize::from(strip.height()) <= cap_pixels,
            "strip exceeds pixel budget: {strip:?} cap={cap_pixels}"
        );
        assert_eq!(
            strip.intersection(area),
            Some(strip),
            "strip outside area: {strip:?} area={area:?}"
        );
        strips.push(strip);
    }
    // Fused after exhaustion.
    assert_eq!(iter.next(), None);
    assert_eq!(iter.next(), None);

    if area.is_empty() || cap_pixels == 0 {
        assert!(strips.is_empty());
        return strips;
    }

    let w = usize::from(area.width());
    let h = usize::from(area.height());
    let mut seen = vec![0u8; w * h];
    for strip in &strips {
        let sx = usize::from(strip.x() - area.x());
        let sy = usize::from(strip.y() - area.y());
        for dy in 0..usize::from(strip.height()) {
            for dx in 0..usize::from(strip.width()) {
                let idx = (sy + dy) * w + (sx + dx);
                seen[idx] += 1;
            }
        }
    }
    assert!(
        seen.iter().all(|&count| count == 1),
        "partition must cover each pixel exactly once for area={area:?} cap={cap_pixels}"
    );
    strips
}

#[test]
fn band_strip_iter_handles_empty_zero_cap_and_exact_fit() {
    assert_exact_partition(PhysicalRect::EMPTY, 100);
    assert_exact_partition(PhysicalRect::new(10, 20, 0, 15).unwrap(), 100);
    assert_exact_partition(PhysicalRect::new(10, 20, 15, 0).unwrap(), 100);
    assert_exact_partition(PhysicalRect::new(10, 20, 15, 12).unwrap(), 0);

    let full = PhysicalRect::new(3, 5, 20, 12).unwrap();
    let single = assert_exact_partition(full, 240);
    assert_eq!(single, vec![full]);

    let unlimited = assert_exact_partition(full, usize::MAX);
    assert_eq!(unlimited, vec![full]);
}

#[test]
fn band_strip_iter_partitions_vertical_prime_and_horizontal_chunking() {
    let area = PhysicalRect::new(7, 11, 25, 13).unwrap();
    assert_exact_partition(area, 1);
    assert_exact_partition(area, 7);
    assert_exact_partition(area, 25);
    assert_exact_partition(area, 37);
    assert_exact_partition(area, 75);
    assert_exact_partition(area, 325);

    // Narrow buffer (width 25 > cap 7) splits every row into [7, 7, 7, 4] chunks.
    let chunks: Vec<PhysicalRect> = BandStripIter::new(area, 7).collect();
    assert_eq!(chunks.len(), 13 * 4);
    assert_eq!(chunks[0], PhysicalRect::new(7, 11, 7, 1).unwrap());
    assert_eq!(chunks[1], PhysicalRect::new(14, 11, 7, 1).unwrap());
    assert_eq!(chunks[2], PhysicalRect::new(21, 11, 7, 1).unwrap());
    assert_eq!(chunks[3], PhysicalRect::new(28, 11, 4, 1).unwrap());
    assert_eq!(chunks[4], PhysicalRect::new(7, 12, 7, 1).unwrap());
}

#[test]
fn band_strip_iter_does_not_overflow_near_u16_max() {
    let near_max = PhysicalRect::new(u16::MAX - 5, u16::MAX - 5, 5, 5).unwrap();
    assert_exact_partition(near_max, 1);
    assert_exact_partition(near_max, 3);
    assert_exact_partition(near_max, 10);
    assert_exact_partition(near_max, 25);
}

#[test]
fn sw_band_renderer_gates_capabilities_and_forwards_preferred_format() {
    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        let mut storage = vec![0u8; 16 * 8 * format.bytes_per_pixel()];
        let target = Texture::new(&mut storage, 16, 8, format).unwrap();
        let sw = SwRasterizer::AFFINE
            .with_quality(SwQuality::CRISP)
            .renderer(target)
            .with_target_origin((4, 6));
        let band_area = PhysicalRect::new(4, 6, 16, 8).unwrap();
        let viewport = Viewport::new(32, 32, Fixed::ONE);
        let mut band = SwBandRenderer::new(sw, band_area, viewport);

        assert_eq!(band.band_area(), band_area);
        assert_eq!(band.viewport(), viewport);
        assert_eq!(band.inner().target_origin(), (4, 6));
        assert!(!band.supports_scroll_blit());
        assert!(!band.supports_offscreen());
        assert_eq!(band.offscreen_format(), None);
        assert_eq!(band.preferred_target_format(), Some(format));
        assert_eq!(band.software_rasterizer().quality(), SwQuality::CRISP);

        let plan_layout = PlaneLayout::packed(8, 8, ColorFormat::RGBA8888).unwrap();
        assert_eq!(band.plan_target(plan_layout), Ok(None));
        let target_plan = TargetPlan {
            descriptor: TargetDescriptor {
                layout: plan_layout,
                alpha: TargetAlpha::Straight,
            },
            storage_bytes: 0,
            workspace_bytes: 0,
            readback_bytes: 0,
        };
        assert_eq!(
            band.create_target(&target_plan).err(),
            Some(RenderError::Unsupported(RenderFeature::Scope))
        );
        assert_eq!(
            band.sample_target_region(&Rect::new(0, 0, 8, 8)).err(),
            Some(RenderError::Unsupported(RenderFeature::Readback))
        );
        let mut read_buf = vec![0u8; 8 * 8 * 4];
        let mut read_tex = Texture::new(&mut read_buf, 8, 8, ColorFormat::RGBA8888).unwrap();
        assert_eq!(
            band.read_target_region(&Rect::new(0, 0, 8, 8), &mut read_tex),
            Err(RenderError::Unsupported(RenderFeature::Readback))
        );
        assert_eq!(
            band.modify_target_region(&Rect::new(0, 0, 8, 8), &mut |_| Ok(())),
            Err(RenderError::Unsupported(RenderFeature::Readback))
        );
        assert_eq!(
            band.plan_scope(&Rect::new(0, 0, 8, 8)),
            Err(RenderError::Unsupported(RenderFeature::Scope))
        );
        assert_eq!(
            band.scroll_target_region(&Rect::new(0, 0, 8, 8), Fixed::ZERO, Fixed::ONE),
            Err(RenderError::Unsupported(RenderFeature::ScrollBlit))
        );
        assert_eq!(
            band.blur_target_region(Fixed::HALF, &Rect::new(0, 0, 8, 8)),
            Err(RenderError::Unsupported(RenderFeature::Readback))
        );

        // PaintCtx::opaque_output_format queries preferred_target_format(), not offscreen_format().
        let style = Style::default();
        let bounds = Rect::new(0, 0, 32, 32);
        let ctx = PaintCtx::new(
            &mut band,
            &style,
            &bounds,
            &bounds,
            Transform::IDENTITY,
            None,
            WidgetState::default(),
        );
        assert_eq!(
            ctx.opaque_output_format(format.bytes_per_pixel()),
            Ok(format)
        );
        assert_eq!(ctx.opaque_output_format(4), Ok(format));
    }
}

#[test]
fn sw_band_renderer_rejects_cross_band_blur_even_without_physical_clip() {
    let mut storage = vec![0u8; 20 * 10 * 4];
    let target = Texture::new(&mut storage, 20, 10, ColorFormat::RGBA8888).unwrap();
    let viewport = Viewport::new(20, 20, Fixed::ONE);
    let band_area = PhysicalRect::new(0, 5, 20, 10).unwrap();
    let mut sw = SwRenderer::new(target).with_target_origin((0, 5));
    sw.viewport = viewport;
    let mut band = SwBandRenderer::new(sw, band_area, viewport);

    let full_clip = Rect::new(0, 0, 20, 20);
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);

    // Crosses outside [0, 5, 20, 10] with physical_clip = None -> rejected.
    let cross_blur = DrawCommand::ApplyBlur {
        alpha: Fixed::HALF,
        region: Rect::new(2, 3, 10, 8),
    };
    let cross_req = DrawRequest::new(&cross_blur, full_clip);
    assert_eq!(
        band.route(&cross_req),
        Err(RenderError::Unsupported(RenderFeature::Blur))
    );
    assert!(matches!(
        band.poll_draw_request(cross_req, None, &mut cx),
        Poll::Ready(Err(RenderError::Unsupported(RenderFeature::Blur)))
    ));

    // Wholly inside [0, 5, 20, 10] -> allowed.
    let inside_blur = DrawCommand::ApplyBlur {
        alpha: Fixed::HALF,
        region: Rect::new(2, 6, 10, 6),
    };
    let inside_req = DrawRequest::new(&inside_blur, full_clip);
    assert_eq!(band.route(&inside_req), Ok(RenderRoute::Native));
    assert!(matches!(
        band.poll_draw_request(inside_req, None, &mut cx),
        Poll::Ready(Ok(()))
    ));

    // No-op alpha (0 or 1) is allowed even if region extends past band.
    for alpha in [Fixed::ZERO, Fixed::ONE] {
        let noop_blur = DrawCommand::ApplyBlur {
            alpha,
            region: Rect::new(0, 0, 20, 20),
        };
        assert_eq!(
            band.route(&DrawRequest::new(&noop_blur, full_clip)),
            Ok(RenderRoute::Native)
        );
    }
}

#[derive(Default)]
struct RecordingEngine {
    seen_origins: Cell<usize>,
    last_origin: Cell<(u16, u16)>,
}

impl<'a> RenderEngine<SwRenderer<'a>> for RecordingEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        self.last_origin.set(target.target_origin());
        self.seen_origins.set(self.seen_origins.get() + 1);
        target.route(request)
    }

    fn prepare<'data>(
        &mut self,
        target: &mut SwRenderer<'a>,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut Context<'_>,
    ) -> Poll<Result<PreparedDraw<'data>, RenderError>> {
        target.prepare(request, route, cx)
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        self.last_origin.set(target.target_origin());
        target.submit(draw)
    }
}

mirui_macros::compose_backend! {
    struct HybridBandTarget {
        sw: SwRenderer,
        fills: RecordingEngine,
    }
    route {
        default => sw,
        fill_rect => fills,
    }
}

#[test]
fn compose_backend_forwards_rasterizer_and_preferred_format_through_sw_band_renderer() {
    let mut storage = vec![0u8; 16 * 8 * 2];
    let target = Texture::new(&mut storage, 16, 8, ColorFormat::RGB565Swapped).unwrap();
    let viewport = Viewport::new(32, 24, Fixed::ONE);
    let mut sw = SwRasterizer::AFFINE
        .with_quality(SwQuality::CRISP)
        .renderer(target)
        .with_target_origin((8, 12));
    sw.viewport = viewport;

    let hybrid = HybridBandTarget {
        sw,
        fills: RecordingEngine::default(),
    };
    let band_area = PhysicalRect::new(8, 12, 16, 8).unwrap();
    let mut band = SwBandRenderer::new(hybrid, band_area, viewport);

    assert_eq!(band.software_rasterizer().quality(), SwQuality::CRISP);
    assert_eq!(
        band.preferred_target_format(),
        Some(ColorFormat::RGB565Swapped)
    );
    assert_eq!(band.offscreen_format(), None);

    let cmd = DrawCommand::Fill {
        area: Rect::new(6, 10, 12, 8),
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(40, 190, 220),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let req = DrawRequest::new(&cmd, Rect::new(0, 0, 32, 24));
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    assert!(matches!(
        band.poll_draw_request(req, None, &mut cx),
        Poll::Ready(Ok(()))
    ));
    assert!(band.inner().fills.seen_origins.get() >= 1);
    assert_eq!(band.inner().fills.last_origin.get(), (8, 12));
}

fn build_sprite(w: u16, h: u16) -> Vec<u8> {
    let mut data = vec![0u8; usize::from(w) * usize::from(h) * 4];
    for y in 0..usize::from(h) {
        for x in 0..usize::from(w) {
            let i = (y * usize::from(w) + x) * 4;
            data[i] = ((x * 29 + y * 13 + 30) & 0xff) as u8;
            data[i + 1] = ((x * 11 + y * 31 + 50) & 0xff) as u8;
            data[i + 2] = ((x * 19 + y * 7 + 90) & 0xff) as u8;
            data[i + 3] = if (x + y) % 5 == 0 { 160 } else { 255 };
        }
    }
    data
}

fn submit_req<R: Renderer>(renderer: &mut R, req: DrawRequest<'_, '_>) {
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    let poll = renderer.poll_draw_request(req, None, &mut cx);
    assert!(
        matches!(poll, Poll::Ready(Ok(()))),
        "draw request failed: {poll:?}"
    );
}

fn replay_rich_scene<R: Renderer + Canvas>(
    renderer: &mut R,
    viewport: Viewport,
    sprite_bytes: &mut [u8],
    use_projective: bool,
) {
    let (vw, vh) = viewport.physical_size();
    let logical_w = (Fixed::from_int(i32::from(vw)) / viewport.scale()).ceil();
    let logical_h = (Fixed::from_int(i32::from(vh)) / viewport.scale()).ceil();
    let full_clip = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: logical_w,
        h: logical_h,
    };

    // 1. Clear full screen in global physical coordinates.
    renderer.clear(&PhysicalRect::from_size(vw, vh), &Color::rgb(18, 22, 30));

    // 2. Aligned, fractional, rounded, and rotated Fill + Border (including analytic circle border).
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Fill {
                area: Rect {
                    x: Fixed::from_ratio(5, 2),
                    y: Fixed::from_ratio(7, 2),
                    w: Fixed::from_int(18),
                    h: Fixed::from_int(14),
                },
                transform: Transform::IDENTITY,
                quad: None,
                color: Color::rgba(220, 70, 90, 200),
                radius: Fixed::from_int(4),
                opa: 230,
            },
            full_clip,
        ),
    );
    // Analytic circle ring under SwQuality::CRISP (validates single origin subtraction).
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Border {
                area: Rect::new(22, 4, 16, 16),
                transform: Transform::IDENTITY,
                quad: None,
                color: Color::rgb(90, 225, 165),
                width: Fixed::from_int(3),
                radius: Fixed::from_int(8),
                opa: 255,
            },
            full_clip,
        ),
    );
    // Rotated Fill quad & rotated Border quad.
    let rot = Transform::translate(Fixed::from_int(18), Fixed::from_int(18))
        .compose(&Transform::rotate_deg(Fixed::from_int(23)))
        .compose(&Transform::translate(
            Fixed::from_int(-18),
            Fixed::from_int(-18),
        ));
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Fill {
                area: Rect::new(10, 12, 16, 12),
                transform: rot,
                quad: None,
                color: Color::rgba(60, 140, 240, 190),
                radius: Fixed::from_int(3),
                opa: 255,
            },
            full_clip,
        ),
    );
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Border {
                area: Rect::new(10, 12, 16, 12),
                transform: rot,
                quad: None,
                color: Color::rgb(255, 210, 80),
                width: Fixed::from_int(2),
                radius: Fixed::from_int(3),
                opa: 240,
            },
            full_clip,
        ),
    );

    // 3. Blit: aligned, fractional, rotated, and explicit quad.
    let sprite = Texture::new(sprite_bytes, 8, 8, ColorFormat::RGBA8888).unwrap();
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Blit {
                texture: &sprite,
                src_rect: None,
                pos: Point {
                    x: Fixed::from_ratio(7, 2),
                    y: Fixed::from_ratio(43, 2),
                },
                size: Point::new(11, 9),
                transform: Transform::IDENTITY,
                quad: None,
                opa: 220,
                radius: Fixed::from_int(2),
                composite: CompositeMode::SourceOver,
            },
            full_clip,
        ),
    );
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Blit {
                texture: &sprite,
                src_rect: None,
                pos: Point::new(26, 20),
                size: Point::new(10, 10),
                transform: Transform::translate(Fixed::from_int(31), Fixed::from_int(25))
                    .compose(&Transform::rotate_deg(Fixed::from_int(31)))
                    .compose(&Transform::translate(
                        Fixed::from_int(-31),
                        Fixed::from_int(-25),
                    )),
                quad: None,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            full_clip,
        ),
    );

    // 4. Line (aligned + sloped) and Arc (both analytic and rotated path fallback).
    renderer.draw_line(
        Point::new(2, 2),
        Point::new(38, 2),
        &full_clip,
        Fixed::from_int(2),
        &Color::rgb(240, 240, 255),
        255,
    );
    renderer.draw_line(
        Point::new(3, 30),
        Point::new(37, 5),
        &full_clip,
        Fixed::from_ratio(3, 2),
        &Color::rgb(255, 120, 200),
        200,
    );
    // Analytic non-rotated arc.
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Arc {
                center: Point::new(12, 26),
                radius: Fixed::from_int(7),
                start_angle: Fixed::from_int(20),
                end_angle: Fixed::from_int(260),
                transform: Transform::IDENTITY,
                color: Color::rgb(120, 240, 255),
                width: Fixed::from_int(2),
                opa: 230,
            },
            full_clip,
        ),
    );
    // Non-uniformly scaled rotated arc (hits path fallback branch).
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::Arc {
                center: Point::new(30, 26),
                radius: Fixed::from_int(6),
                start_angle: Fixed::from_int(0),
                end_angle: Fixed::from_int(240),
                transform: Transform::translate(Fixed::from_int(30), Fixed::from_int(26))
                    .compose(&Transform::rotate_deg(Fixed::from_int(25)))
                    .compose(&Transform::scale(
                        Fixed::from_ratio(3, 2),
                        Fixed::from_ratio(4, 5),
                    ))
                    .compose(&Transform::translate(
                        Fixed::from_int(-30),
                        Fixed::from_int(-26),
                    )),
                color: Color::rgb(255, 160, 80),
                width: Fixed::from_int(2),
                opa: 220,
            },
            full_clip,
        ),
    );

    // 5. FillPath (solid + linear gradient + radial gradient + AET slope counterexample)
    //    and StrokePath, inside a PushClip / PopClip mask.
    let mut clip_path = Path::new();
    clip_path
        .move_to(Point::new(4, 4))
        .line_to(Point::new(38, 6))
        .line_to(Point::new(35, 34))
        .line_to(Point::new(6, 32))
        .close();
    renderer.push_clip(&clip_path, &Transform::IDENTITY, FillRule::NonZero);

    let mut counter_path = Path::new();
    counter_path
        .move_to(Point {
            x: Fixed::from_int(8),
            y: Fixed::from_int(8),
        })
        .line_to(Point {
            x: Fixed::from_int(8) + Fixed::from_bits(257),
            y: Fixed::from_int(11),
        })
        .line_to(Point::new(26, 22))
        .line_to(Point::new(24, 9))
        .close();
    static LINEAR_STOPS: [GradientStop; 2] = [
        GradientStop::new(Fixed::ZERO, Color::rgb(255, 60, 120)),
        GradientStop::new(Fixed::ONE, Color::rgb(60, 220, 255)),
    ];
    let linear = Paint::LinearGradient(LinearGradient {
        start: Point::new(8, 8),
        end: Point::new(26, 22),
        stops: Cow::Borrowed(&LINEAR_STOPS),
        spread: SpreadMode::Pad,
        units: GradientUnits::UserSpaceOnUse,
        transform: Transform::IDENTITY,
    });
    renderer.fill_path(&counter_path, &full_clip, &linear, 210, FillRule::NonZero);

    static RADIAL_STOPS: [GradientStop; 2] = [
        GradientStop::new(Fixed::ZERO, Color::rgb(255, 240, 120)),
        GradientStop::new(Fixed::ONE, Color::rgba(80, 40, 200, 180)),
    ];
    let radial = Paint::RadialGradient(RadialGradient {
        center: Point::new(20, 18),
        radius: Fixed::from_int(12),
        focal: Point::new(20, 18),
        focal_radius: Fixed::ZERO,
        stops: Cow::Borrowed(&RADIAL_STOPS),
        spread: SpreadMode::Pad,
        units: GradientUnits::UserSpaceOnUse,
        transform: Transform::IDENTITY,
    });
    let circle_path = Path::rounded_rect(
        Fixed::from_int(12),
        Fixed::from_int(10),
        Fixed::from_int(16),
        Fixed::from_int(16),
        Fixed::from_int(8),
    );
    renderer.stroke_path(
        &circle_path,
        &full_clip,
        Fixed::from_int(2),
        &radial,
        255,
        LineCap::Round,
        LineJoin::Round,
        Fixed::from_int(4),
        &[Fixed::from_int(4), Fixed::from_int(2)],
    );

    // 6. GlyphRun (1:1, scaled, rotated) and PosedGlyphRun (both Canvas and DrawCommand).
    let font_8 = Font::default();
    let font_12 = font_8.with_size(12).unwrap();
    let glyphs = [
        textflow::shaping::PositionedGlyph::new(
            font_8.map_char('A').unwrap(),
            textflow::shaping::FlowPoint { x: 0, y: 7 << 8 },
        ),
        textflow::shaping::PositionedGlyph::new(
            font_8.map_char('g').unwrap(),
            textflow::shaping::FlowPoint {
                x: 8 << 8,
                y: 7 << 8,
            },
        ),
    ];
    renderer.draw_glyph_run(
        &Point::new(5, 16),
        &glyphs,
        &font_8,
        &full_clip,
        &Color::rgb(245, 245, 250),
        255,
    );
    renderer.draw_glyph_run(
        &Point::new(14, 22),
        &glyphs,
        &font_12,
        &full_clip,
        &Color::rgb(180, 255, 190),
        230,
    );
    let frames = [
        textflow::placement::GlyphFrame {
            local_origin: textflow::shaping::FlowPoint {
                x: 12 << 8,
                y: 12 << 8,
            },
            unit_tangent: textflow::shaping::FlowPoint { x: 181, y: 181 },
        },
        textflow::placement::GlyphFrame {
            local_origin: textflow::shaping::FlowPoint {
                x: 20 << 8,
                y: 18 << 8,
            },
            unit_tangent: textflow::shaping::FlowPoint { x: 0, y: 1 << 8 },
        },
    ];
    // Canvas::draw_posed_glyph_run path.
    renderer.draw_posed_glyph_run(
        &Point::new(2, 2),
        PosedGlyphs::new(&glyphs, &frames).unwrap(),
        &font_8,
        &full_clip,
        &Color::rgb(255, 200, 120),
        240,
    );

    // Axis-aligned & affine styled GlyphRuns (italic shear + faux-bold + undercurl/strikethrough).
    let styled_axis = crate::render::GlyphStyle::BOLD
        .italic()
        .undercurl(Color::rgb(255, 90, 90));
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::GlyphRun {
                pos: Point::new(4, 24),
                glyphs: &glyphs,
                font: &font_8,
                transform: Transform::IDENTITY,
                color: Color::rgb(230, 240, 255),
                style: styled_axis,
                opa: 235,
            },
            full_clip,
        ),
    );
    let styled_rot = Transform::translate(Fixed::from_int(22), Fixed::from_int(24))
        .compose(&Transform::rotate_deg(Fixed::from_int(-15)))
        .compose(&Transform::translate(
            Fixed::from_int(-22),
            Fixed::from_int(-24),
        ));
    submit_req(
        renderer,
        DrawRequest::new(
            &DrawCommand::GlyphRun {
                pos: Point::new(16, 20),
                glyphs: &glyphs,
                font: &font_8,
                transform: styled_rot,
                color: Color::rgb(180, 255, 210),
                style: crate::render::GlyphStyle::ITALIC
                    .strikethrough()
                    .underline(crate::render::UnderlineStyle::Single),
                opa: 220,
            },
            full_clip,
        ),
    );

    // 7. Projective FillPath, Fill, and GlyphRun when projective rasterizer is enabled.
    if use_projective {
        let proj = Transform3D::translate(Fixed::from_int(20), Fixed::from_int(18))
            .compose(&Transform3D::rotate_y_perspective(
                Fixed::from_int(22),
                Fixed::from_int(140),
            ))
            .compose(&Transform3D::translate(
                Fixed::from_int(-20),
                Fixed::from_int(-18),
            ));
        let proj_path = Path::rect(
            Fixed::from_int(12),
            Fixed::from_int(10),
            Fixed::from_int(14),
            Fixed::from_int(12),
        );
        let proj_paint = Paint::Color(Color::rgba(140, 210, 255, 180));
        submit_req(
            renderer,
            DrawRequest::new(
                &DrawCommand::FillPath {
                    path: &proj_path,
                    transform: Transform::IDENTITY,
                    paint: &proj_paint,
                    opa: 255,
                    fill_rule: FillRule::NonZero,
                },
                full_clip,
            )
            .with_projective(proj),
        );
        submit_req(
            renderer,
            DrawRequest::new(
                &DrawCommand::GlyphRun {
                    pos: Point::new(10, 18),
                    glyphs: &glyphs,
                    font: &font_8,
                    transform: Transform::IDENTITY,
                    color: Color::rgb(255, 255, 180),
                    style: crate::render::GlyphStyle::PLAIN,
                    opa: 255,
                },
                full_clip,
            )
            .with_projective(proj),
        );
    }

    renderer.pop_clip();
    Renderer::flush(renderer).unwrap();
}

#[test]
fn target_origin_band_rendering_matches_full_frame_zero_lsb() {
    let mut sprite_bytes = build_sprite(8, 8);
    let (w, h) = (40u16, 36u16);
    let full_area = PhysicalRect::from_size(w, h);

    for (format, scale, quality, use_projective, caps) in [
        (
            ColorFormat::RGBA8888,
            Fixed::ONE,
            SwQuality::STANDARD,
            true,
            &[37usize, 7, 160][..],
        ),
        (
            ColorFormat::RGB565Swapped,
            Fixed::ONE,
            SwQuality::CRISP,
            false,
            &[37usize, 7, 120][..],
        ),
        (
            ColorFormat::RGBA8888,
            Fixed::from_ratio(3, 2),
            SwQuality::STANDARD,
            false,
            &[53usize, 9][..],
        ),
    ] {
        let viewport = Viewport::new(w, h, scale);
        let bpp = format.bytes_per_pixel();
        let rasterizer = if use_projective {
            SwRasterizer::PROJECTIVE.with_quality(quality)
        } else {
            SwRasterizer::AFFINE.with_quality(quality)
        };

        let mut expected = vec![0u8; usize::from(w) * usize::from(h) * bpp];
        {
            let target = Texture::new(&mut expected, w, h, format).unwrap();
            let mut full_sw = rasterizer.renderer(target);
            full_sw.viewport = viewport;
            replay_rich_scene(&mut full_sw, viewport, &mut sprite_bytes, use_projective);
        }

        for &cap in caps {
            let mut stitched = vec![0u8; usize::from(w) * usize::from(h) * bpp];
            for strip in BandStripIter::new(full_area, cap) {
                let sw = strip.width();
                let sh = strip.height();
                let mut band_buf = vec![0u8; usize::from(sw) * usize::from(sh) * bpp];
                {
                    let target = Texture::new(&mut band_buf, sw, sh, format).unwrap();
                    let mut band_sw = rasterizer
                        .renderer(target)
                        .with_target_origin((strip.x(), strip.y()));
                    band_sw.viewport = viewport;
                    let mut band = SwBandRenderer::new(band_sw, strip, viewport);
                    replay_rich_scene(&mut band, viewport, &mut sprite_bytes, use_projective);
                }
                for ly in 0..usize::from(sh) {
                    let dst_off = ((usize::from(strip.y()) + ly) * usize::from(w)
                        + usize::from(strip.x()))
                        * bpp;
                    let src_off = ly * usize::from(sw) * bpp;
                    let row_bytes = usize::from(sw) * bpp;
                    stitched[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&band_buf[src_off..src_off + row_bytes]);
                }
            }
            assert_eq!(
                stitched, expected,
                "0-LSB mismatch format={format:?} scale={scale:?} path_aa={} cap={cap}",
                quality.path_aa
            );
        }
    }
}

#[test]
fn in_band_blur_with_target_origin_matches_full_frame_zero_lsb() {
    let (w, h) = (24u16, 24u16);
    let viewport = Viewport::new(w, h, Fixed::ONE);
    let blur_rect = Rect::new(6, 10, 12, 8);
    let clip = Rect::new(0, 0, i32::from(w), i32::from(h));

    let paint = |renderer: &mut SwRenderer<'_>| {
        renderer.clear(&PhysicalRect::from_size(w, h), &Color::rgb(20, 30, 40));
        renderer.fill_rect(
            &Rect::new(8, 12, 6, 4),
            &clip,
            &Color::rgb(255, 80, 40),
            Fixed::ZERO,
            255,
        );
        submit_req(
            renderer,
            DrawRequest::new(
                &DrawCommand::ApplyBlur {
                    alpha: Fixed::from_ratio(3, 4),
                    region: blur_rect,
                },
                clip,
            ),
        );
    };

    let mut full = vec![0u8; usize::from(w) * usize::from(h) * 4];
    {
        let target = Texture::new(&mut full, w, h, ColorFormat::RGBA8888).unwrap();
        let mut sw = SwRenderer::new(target);
        sw.viewport = viewport;
        paint(&mut sw);
    }

    // Band covering [4, 8, 16, 12] completely contains blur_rect [6, 10, 12, 8].
    let band_area = PhysicalRect::new(4, 8, 16, 12).unwrap();
    let mut band_buf =
        vec![0u8; usize::from(band_area.width()) * usize::from(band_area.height()) * 4];
    {
        let target = Texture::new(
            &mut band_buf,
            band_area.width(),
            band_area.height(),
            ColorFormat::RGBA8888,
        )
        .unwrap();
        let mut sw = SwRenderer::new(target).with_target_origin((band_area.x(), band_area.y()));
        sw.viewport = viewport;
        paint(&mut sw);
    }

    for ly in 0..usize::from(band_area.height()) {
        let full_off =
            ((usize::from(band_area.y()) + ly) * usize::from(w) + usize::from(band_area.x())) * 4;
        let band_off = ly * usize::from(band_area.width()) * 4;
        let row_len = usize::from(band_area.width()) * 4;
        assert_eq!(
            &band_buf[band_off..band_off + row_len],
            &full[full_off..full_off + row_len],
            "in-band blur mismatch at ly={ly}"
        );
    }
}
