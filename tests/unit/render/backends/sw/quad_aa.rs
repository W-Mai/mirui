use super::*;

fn pt(x: f32, y: f32) -> Point {
    Point {
        x: Fixed::from_f32(x),
        y: Fixed::from_f32(y),
    }
}

fn square_cw() -> [Point; 4] {
    [pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0), pt(0.0, 10.0)]
}

fn cov_at(edges: &[PreparedEdge; 4], px: i32, py: i32) -> Fixed {
    let cx = Fixed::from_int(px) + Fixed::HALF;
    let cy = Fixed::from_int(py) + Fixed::HALF;
    let row = EdgeRowState::new(edges, cx, cy);
    quad_pixel_coverage_row(edges, None, cx, cy, &row)
}

#[test]
fn straight_quad_center_cov_is_full() {
    let q = square_cw();
    let edges = prepare_quad_edges(&q, true);
    assert_eq!(cov_at(&edges, 5, 5), Fixed::ONE);
}

#[test]
fn straight_quad_outside_cov_is_zero() {
    let q = square_cw();
    let edges = prepare_quad_edges(&q, true);
    assert_eq!(cov_at(&edges, 20, 20), Fixed::ZERO);
}

// Partial coverage only makes sense under `quad-aa`; the binary
// fallback returns 0 or 1, never anything in between.
#[cfg(feature = "quad-aa")]
#[test]
fn straight_quad_edge_half_cov() {
    // Shift right edge so it falls through pixel (9, 5) center.
    let q = [pt(0.0, 0.0), pt(9.5, 0.0), pt(9.5, 10.0), pt(0.0, 10.0)];
    let edges = prepare_quad_edges(&q, true);
    let cov = cov_at(&edges, 9, 5);
    assert!((cov.to_f32() - 0.5).abs() < 0.05, "cov = {}", cov.to_f32());
}

#[test]
fn straight_quad_ccw_still_inside() {
    let q = [pt(0.0, 0.0), pt(0.0, 10.0), pt(10.0, 10.0), pt(10.0, 0.0)];
    let cw = shoelace_is_cw(&q);
    assert!(!cw);
    let edges = prepare_quad_edges(&q, cw);
    assert_eq!(cov_at(&edges, 5, 5), Fixed::ONE);
}

#[test]
fn shoelace_cw_positive() {
    assert!(shoelace_is_cw(&square_cw()));
}

#[test]
fn huge_perspective_quad_does_not_overflow_shoelace_or_edges() {
    // Vertices spanning 12_000 px × 12_000 px (area 144M >> Fixed::MAX = 8.38M)
    // and extreme 100_000 px edge (used to underflow inv_len to 0).
    let q = [
        pt(-4000.0, -4000.0),
        pt(8000.0, -4000.0),
        pt(8000.0, 8000.0),
        pt(-4000.0, 8000.0),
    ];
    assert!(shoelace_signed_area2(&q) > 0);
    assert!(shoelace_is_cw(&q));
    let edges = prepare_quad_edges(&q, true);
    assert_eq!(cov_at(&edges, 640, 360), Fixed::ONE);

    let huge_edge = [
        pt(-50_000.0, 0.0),
        pt(50_000.0, 0.0),
        pt(50_000.0, 50_000.0),
        pt(-50_000.0, 50_000.0),
    ];
    assert!(shoelace_is_cw(&huge_edge));
    let huge_edges = prepare_quad_edges(&huge_edge, true);
    assert_eq!(cov_at(&huge_edges, 10, 10), Fixed::ONE);
}

#[test]
fn degenerate_zero_length_edge_keeps_full_interior_and_zero_area_detected() {
    // Triangle encoded as 4-vertex quad with duplicated last vertex.
    let tri = [pt(0.0, 0.0), pt(20.0, 0.0), pt(10.0, 20.0), pt(10.0, 20.0)];
    let area2 = shoelace_signed_area2(&tri);
    assert!(area2 > 0);
    let edges = prepare_quad_edges(&tri, true);
    assert_eq!(cov_at(&edges, 10, 5), Fixed::ONE);
    assert_eq!(cov_at(&edges, 1, 15), Fixed::ZERO);

    // Zero-area collapsed quad.
    let collapsed = [pt(0.0, 0.0), pt(20.0, 0.0), pt(20.0, 0.0), pt(0.0, 0.0)];
    assert_eq!(shoelace_signed_area2(&collapsed), 0);
}

#[test]
fn sw_renderer_respects_color_alpha_and_transformed_blit_opa() {
    use crate::render::backends::sw::SwRenderer;
    use crate::render::canvas::Canvas;
    use crate::render::command::{CompositeMode, DrawCommand};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::types::{Color, PhysicalRect, Rect, Transform, Viewport};

    let black = Color::rgb(0, 0, 0);
    let clip = Rect::new(0, 0, 32, 32);
    let clear_rect = PhysicalRect::new(0, 0, 32, 32).unwrap();

    // 1. Rounded border with translucent color.a and opa=255: corners must match straight edges.
    let mut target_buf = alloc::vec![0u8; 32 * 32 * 4];
    {
        let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::new(target);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);
        r.clear(&clear_rect, &black);
        r.draw(
            &DrawCommand::Border {
                area: Rect::new(2, 2, 28, 28),
                width: Fixed::from_int(3),
                color: Color::rgba(200, 0, 0, 128),
                radius: Fixed::from_int(6),
                opa: 255,
                transform: Transform::IDENTITY,
                quad: None,
            },
            &clip,
        );
    }
    let read_px = |buf: &[u8], x: usize, y: usize| -> Color {
        let i = (y * 32 + x) * 4;
        Color::rgba(buf[i], buf[i + 1], buf[i + 2], buf[i + 3])
    };
    let straight_r = read_px(&target_buf, 16, 3).r;
    // Corner pixels along the rounded arc must never exceed straight-edge brightness.
    for y in 2..10 {
        for x in 2..10 {
            let px = read_px(&target_buf, x, y);
            assert!(
                px.r <= straight_r + 1,
                "rounded border corner ({x},{y}) over-bright: {} > {straight_r}",
                px.r
            );
        }
    }
    assert!(
        straight_r > 80 && straight_r < 120,
        "straight_r={straight_r}"
    );

    // 2. Quad fill (both cornerless and rounded) respects color.a.
    let quad_pts = [pt(4.0, 4.0), pt(28.0, 4.0), pt(28.0, 28.0), pt(4.0, 28.0)];
    {
        let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::new(target);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);
        r.clear(&clear_rect, &black);
        r.draw(
            &DrawCommand::Fill {
                area: Rect::new(4, 4, 24, 24),
                color: Color::rgba(200, 0, 0, 128),
                radius: Fixed::ZERO,
                opa: 255,
                transform: Transform::IDENTITY,
                quad: Some(quad_pts),
            },
            &clip,
        );
    }
    let q_r = read_px(&target_buf, 16, 16).r;
    assert!(q_r > 80 && q_r < 120, "quad fill ignored color.a: r={q_r}");

    // 3. Transformed blit respects DrawCommand::Blit.opa.
    let mut src_buf = alloc::vec![0u8; 16 * 16 * 4];
    for px in src_buf.chunks_exact_mut(4) {
        px.copy_from_slice(&[200, 0, 0, 255]);
    }
    let src = Texture::new(&mut src_buf, 16, 16, ColorFormat::RGBA8888).unwrap();
    {
        let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
        let mut r = SwRenderer::new(target);
        r.viewport = Viewport::new(32, 32, Fixed::ONE);
        r.clear(&clear_rect, &black);
        let tf = Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
            .compose(&Transform::rotate_deg(Fixed::from_int(45)))
            .compose(&Transform::translate(
                Fixed::from_int(-8),
                Fixed::from_int(-8),
            ));
        r.draw_transformed(
            &DrawCommand::Blit {
                pos: Point::ZERO,
                size: Point::new(Fixed::from_int(16), Fixed::from_int(16)),
                transform: Transform::IDENTITY,
                quad: None,
                texture: &src,
                src_rect: None,
                opa: 128,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            &clip,
            &tf,
        );
    }
    let b_r = read_px(&target_buf, 16, 16).r;
    assert!(
        b_r > 80 && b_r < 120,
        "transformed blit ignored opa: r={b_r}"
    );
}

#[cfg(feature = "std")]
#[test]
fn sw_quad_fill_and_transformed_blit_allocate_zero_bytes() {
    use crate::render::backends::sw::SwRenderer;
    use crate::render::command::{CompositeMode, DrawCommand};
    use crate::render::texture::{ColorFormat, Texture};
    use crate::types::{Color, Rect, Transform, Viewport};

    let mut target_buf = alloc::vec![0u8; 32 * 32 * 4];
    let mut src_buf = alloc::vec![200u8; 16 * 16 * 4];
    let src = Texture::new(&mut src_buf, 16, 16, ColorFormat::RGBA8888).unwrap();
    let target = Texture::new(&mut target_buf, 32, 32, ColorFormat::RGBA8888).unwrap();
    let mut r = SwRenderer::new(target);
    r.viewport = Viewport::new(32, 32, Fixed::ONE);

    let clip = Rect::new(0, 0, 32, 32);
    let quad_pts = [pt(4.0, 4.0), pt(28.0, 4.0), pt(28.0, 28.0), pt(4.0, 28.0)];
    let tf = Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
        .compose(&Transform::rotate_deg(Fixed::from_int(30)))
        .compose(&Transform::translate(
            Fixed::from_int(-8),
            Fixed::from_int(-8),
        ));

    let allocs = crate::test_support::tracked_allocations(|| {
        r.draw(
            &DrawCommand::Fill {
                area: Rect::new(4, 4, 24, 24),
                color: Color::rgba(200, 0, 0, 128),
                radius: Fixed::from_int(4),
                opa: 255,
                transform: Transform::IDENTITY,
                quad: Some(quad_pts),
            },
            &clip,
        );
        r.draw_transformed(
            &DrawCommand::Blit {
                pos: Point::ZERO,
                size: Point::new(16, 16),
                transform: Transform::IDENTITY,
                quad: None,
                texture: &src,
                src_rect: None,
                opa: 180,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            &clip,
            &tf,
        );
    });
    assert_eq!(
        allocs, 0,
        "SW quad fill and transformed blit must allocate 0 bytes"
    );
}
