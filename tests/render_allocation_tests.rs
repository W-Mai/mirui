#[path = "support/tracking_allocator.rs"]
mod tracking_allocator;

use mirui::render::canvas::{Canvas, Paint};
use mirui::render::command::CompositeMode;
use mirui::render::font::Font;
use mirui::render::path::Path;
use mirui::render::raster::{FillRule, LineCap, LineJoin};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::{DrawCommand, DrawRequest, PosedGlyphs, RendererFactory, SwRendererFactory};
use mirui::surface::framebuf::FramebufSurface;
use mirui::text::{FlowPoint, GlyphId, PositionedGlyph};
use mirui::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Viewport};
use textflow::placement::GlyphFrame;
use tracking_allocator::tracked_allocations;

#[allow(clippy::too_many_arguments)]
fn render_frame<F: FnMut(&[u8], PhysicalRect)>(
    factory: &mut SwRendererFactory,
    surface: &mut FramebufSurface<F>,
    viewport: &Viewport,
    path: &Path,
    texture: &Texture<'_>,
    glyphs: &[PositionedGlyph],
    frames: &[GlyphFrame],
    font: &Font,
) {
    let clip = Rect::new(0, 0, 64, 64);
    let color = Color::rgb(72, 180, 240);
    let paint = Paint::Color(color.into());
    let mut renderer = factory.make(surface, viewport);

    renderer.clear(&PhysicalRect::from_size(64, 64), &Color::rgb(6, 10, 18));
    renderer.push_clip(path, &Transform::IDENTITY, FillRule::EvenOdd);
    renderer.fill_path(path, &clip, &paint, 220, FillRule::EvenOdd);
    renderer.stroke_path(
        path,
        &clip,
        Fixed::from_int(2),
        &paint,
        255,
        LineCap::Round,
        LineJoin::Round,
        Fixed::from_int(4),
        &[],
    );
    renderer.blit(
        texture,
        &Rect::new(0, 0, 2, 2),
        Point::new(4, 4),
        Point::new(8, 8),
        &clip,
        255,
        Fixed::ZERO,
        CompositeMode::SourceOver,
    );
    renderer.draw_glyph_run(
        &Point::new(8, 24),
        glyphs,
        font,
        &clip,
        &Color::rgb(240, 244, 255),
        255,
    );
    renderer.draw_posed_glyph_run(
        &Point::new(8, 40),
        PosedGlyphs::new(glyphs, frames).unwrap(),
        font,
        &clip,
        &Color::rgb(248, 190, 72),
        255,
    );
    renderer.pop_clip();
    renderer.flush().unwrap();
}

#[test]
fn warmed_software_frame_reuses_all_render_storage() {
    static PIXELS: [u8; 16] = [
        255, 64, 64, 255, 64, 255, 64, 255, 64, 64, 255, 255, 255, 255, 255, 255,
    ];

    let mut surface = FramebufSurface::new(64, 64, |_, _| {});
    let mut factory = SwRendererFactory::projective();
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let path = Path::rounded_rect(
        Fixed::from_int(2),
        Fixed::from_int(2),
        Fixed::from_int(58),
        Fixed::from_int(58),
        Fixed::from_int(8),
    );
    let texture =
        Texture::from_static(&PIXELS, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    let glyphs = [PositionedGlyph::new(
        GlyphId::new(u16::from(b'A')),
        FlowPoint { x: 0, y: 0 },
    )];
    let frames = [GlyphFrame {
        local_origin: FlowPoint { x: 0, y: 0 },
        unit_tangent: FlowPoint { x: 1 << 8, y: 0 },
    }];
    let font = Font::default();

    render_frame(
        &mut factory,
        &mut surface,
        &viewport,
        &path,
        &texture,
        &glyphs,
        &frames,
        &font,
    );
    let allocations = tracked_allocations(|| {
        render_frame(
            &mut factory,
            &mut surface,
            &viewport,
            &path,
            &texture,
            &glyphs,
            &frames,
            &font,
        );
    });

    assert_eq!(allocations, 0);
}

#[test]
fn warmed_software_arcs_reuse_path_storage_across_frames() {
    let mut surface = FramebufSurface::new(64, 64, |_, _| {});
    let mut factory = SwRendererFactory::projective();
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let clip = Rect::new(0, 0, 64, 64);
    let color = Color::rgb(80, 220, 150);
    let draw = |factory: &mut SwRendererFactory, surface: &mut FramebufSurface<_>| {
        let mut renderer = factory.make(surface, &viewport);
        renderer.clear(&PhysicalRect::from_size(64, 64), &Color::rgb(0, 0, 0));
        renderer.draw_arc(
            Point::new(28, 28),
            Fixed::from_int(18),
            Fixed::ZERO,
            Fixed::from_int(270),
            &clip,
            Fixed::from_int(2),
            &color,
            255,
        );
        renderer.draw_arc(
            Point::new(28, 28),
            Fixed::from_int(14),
            Fixed::from_int(300),
            Fixed::from_int(90),
            &clip,
            Fixed::from_int(3),
            &color,
            200,
        );
    };

    draw(&mut factory, &mut surface);
    let allocations = tracked_allocations(|| {
        for _ in 0..8 {
            draw(&mut factory, &mut surface);
        }
    });

    assert_eq!(allocations, 0);
}

#[test]
fn warmed_affine_lines_and_borders_use_borrowed_commands() {
    use mirui::render::Renderer;
    let mut surface = FramebufSurface::new(64, 64, |_, _| {});
    let mut factory = SwRendererFactory::projective();
    let viewport = Viewport::new(64, 64, Fixed::ONE);
    let clip = Rect::new(0, 0, 64, 64);
    let transform = Transform::rotate_deg(Fixed::from_int(15));
    let color = Color::rgb(80, 220, 150);
    let width = Fixed::from_int(2);
    let commands = [
        DrawCommand::Line {
            p1: Point::new(18, 8),
            p2: Point::new(46, 35),
            color,
            width,
            transform,
            opa: 210,
        },
        DrawCommand::Border {
            area: Rect::new(16, 8, 36, 32),
            radius: Fixed::from_int(6),
            color,
            width,
            transform,
            quad: None,
            opa: 255,
        },
    ];
    let mut draw = || {
        let mut renderer = factory.make(&mut surface, &viewport);
        for command in &commands {
            renderer
                .draw_request(&DrawRequest::new(command, clip))
                .unwrap();
        }
    };
    draw();
    assert_eq!(tracked_allocations(draw), 0);
}
