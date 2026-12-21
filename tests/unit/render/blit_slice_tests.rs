use super::*;
use crate::app::App;
use crate::core::cache::Handle;
use crate::render::backends::sw::SwRenderer;
use crate::render::renderer::{DrawRequest, RenderError, Renderer};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Color, Dimension, Fixed, Point, Rect, Transform};
use crate::ui::builder::WidgetBuilder;
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::widgets::Image;

fn make_atlas_16x16() -> Texture<'static> {
    let mut tex = Texture::owned(16, 16, ColorFormat::RGBA8888).unwrap();
    let mut px = tex.pixels_mut().unwrap();
    for y in 0..16 {
        for x in 0..16 {
            let color = match (x >= 8, y >= 8) {
                (false, false) => Color::rgb(220, 0, 0),
                (true, false) => Color::rgb(0, 210, 0),
                (false, true) => Color::rgb(0, 0, 230),
                (true, true) => Color::rgb(240, 220, 0),
            };
            px.set_pixel(x, y, &color);
        }
    }
    tex
}

fn make_nine_slice_6x6() -> Texture<'static> {
    let mut tex = Texture::owned(6, 6, ColorFormat::RGBA8888).unwrap();
    let mut px = tex.pixels_mut().unwrap();
    for y in 0..6 {
        for x in 0..6 {
            let color = match (x < 2, x >= 4, y < 2, y >= 4) {
                (true, false, true, false) => Color::rgb(220, 0, 0),
                (false, true, true, false) => Color::rgb(0, 200, 0),
                (true, false, false, true) => Color::rgb(0, 0, 220),
                (false, true, false, true) => Color::rgb(230, 220, 0),
                (false, false, true, false) | (false, false, false, true) => {
                    Color::rgb(0, 200, 200)
                }
                (true, false, false, false) | (false, true, false, false) => {
                    Color::rgb(200, 0, 200)
                }
                _ => Color::rgb(250, 250, 250),
            };
            px.set_pixel(x, y, &color);
        }
    }
    tex
}

#[test]
fn blit_subrect_crops_axis_aligned_and_quad_and_validates_bounds() {
    let atlas = make_atlas_16x16();
    let target = Texture::owned(24, 16, ColorFormat::RGBA8888).unwrap();
    let clip = Rect::new(0, 0, 24, 16);

    let mut renderer = SwRenderer::new(target);
    let cmd_green = DrawCommand::Blit {
        pos: Point::new(0, 0),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &atlas,
        src_rect: Some(Rect::new(8, 0, 8, 8)),
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };
    renderer
        .draw_request(&DrawRequest::new(&cmd_green, clip))
        .unwrap();

    let quad = [
        Point::new(10, 2),
        Point::new(18, 2),
        Point::new(18, 10),
        Point::new(10, 10),
    ];
    let cmd_yellow = DrawCommand::Blit {
        pos: Point::new(10, 2),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: Some(quad),
        texture: &atlas,
        src_rect: Some(Rect::new(8, 8, 8, 8)),
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };
    renderer
        .draw_request(&DrawRequest::new(&cmd_yellow, clip))
        .unwrap();

    let bad = DrawCommand::Blit {
        pos: Point::new(0, 0),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &atlas,
        src_rect: Some(Rect::new(12, 0, 8, 8)),
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };
    assert_eq!(
        DrawRequest::new(&bad, clip).validate(),
        Err(RenderError::InvalidGeometry)
    );

    let pixels = renderer.target.read_pixels().unwrap();
    assert_eq!(pixels.get_pixel(0, 0), Color::rgb(0, 210, 0));
    assert_eq!(pixels.get_pixel(7, 7), Color::rgb(0, 210, 0));
    assert_eq!(pixels.get_pixel(11, 3), Color::rgb(240, 220, 0));
    assert_eq!(pixels.get_pixel(16, 8), Color::rgb(240, 220, 0));
}

#[test]
fn prepared_blit_subrect_computes_cropped_upload_and_renders_pixels() {
    let atlas = make_atlas_16x16();
    let cmd = DrawCommand::Blit {
        pos: Point::new(0, 0),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &atlas,
        src_rect: Some(Rect::new(8, 8, 8, 8)),
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };
    let request = DrawRequest::new(&cmd, Rect::new(0, 0, 8, 8));
    let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
    let core::task::Poll::Ready(Ok(upload)) = crate::render::PreparedDraw::poll_upload(
        request,
        crate::render::RenderRoute::Native,
        Fixed::ONE,
        &mut cx,
    ) else {
        panic!("upload preparation must resolve immediately");
    };
    let region = upload.texture_region().unwrap().region();
    // Upload region stays tightly inside the requested (8, 8, 8, 8) sub-rect (+1px filter halo).
    assert!(region.x() >= 7 && region.x() <= 8);
    assert!(region.y() >= 7 && region.y() <= 8);
    assert!(region.x() + region.width() <= 16);
    assert!(region.y() + region.height() <= 16);

    let target = Texture::owned(8, 8, ColorFormat::RGBA8888).unwrap();
    let mut renderer = SwRenderer::new(target);
    let route = renderer.route(&request).unwrap();
    let core::task::Poll::Ready(Ok(prepared)) = renderer.prepare(request, route, &mut cx) else {
        panic!("prepared blit must resolve immediately");
    };
    renderer.submit(&prepared).unwrap();

    let pixels = renderer.target.read_pixels().unwrap();
    assert_eq!(pixels.get_pixel(0, 0), Color::rgb(240, 220, 0));
    assert_eq!(pixels.get_pixel(7, 7), Color::rgb(240, 220, 0));
}

#[test]
fn image_repeat_tiling_clips_edges_and_supports_atlas_subrect() {
    let mut atlas = Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = atlas.pixels_mut().unwrap();
        px.set_pixel(2, 2, &Color::rgb(220, 0, 0));
        px.set_pixel(3, 2, &Color::rgb(0, 0, 220));
        px.set_pixel(2, 3, &Color::rgb(0, 0, 220));
        px.set_pixel(3, 3, &Color::rgb(220, 0, 0));
    }

    let mut app = App::headless(16, 16);
    app.with_widget(crate::ui::widgets::image::view());
    let root = app.spawn_root().bg_color(Color::rgb(10, 10, 10)).id();
    let tiled = WidgetBuilder::new(&mut app.world)
        .image(
            Image::new(atlas)
                .with_src_rect(Rect::new(2, 2, 2, 2))
                .with_repeat(),
        )
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(2)),
            top: Dimension::Px(Fixed::from_int(2)),
            width: Dimension::Px(Fixed::from_int(7)),
            height: Dimension::Px(Fixed::from_int(5)),
            ..Default::default()
        })
        .id();
    WidgetBuilder::from_entity(&mut app.world, root).child(tiled);

    let tex = app.snapshot().unwrap().unwrap();
    let px = tex.read_pixels().unwrap();

    for y in 0..5 {
        for x in 0..7 {
            let expected = if (x + y) % 2 == 0 {
                Color::rgb(220, 0, 0)
            } else {
                Color::rgb(0, 0, 220)
            };
            assert_eq!(px.get_pixel(2 + x, 2 + y), expected, "at ({x}, {y})");
        }
    }
    assert_eq!(px.get_pixel(9, 2), Color::rgb(10, 10, 10));
    assert_eq!(px.get_pixel(2, 7), Color::rgb(10, 10, 10));
}

#[test]
fn image_nine_slice_preserves_corners_and_stretches_edges_and_center() {
    let panel_tex = Handle::new(make_nine_slice_6x6());
    let mut app = App::headless(32, 24);
    app.with_widget(crate::ui::widgets::image::view());
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    let panel = WidgetBuilder::new(&mut app.world)
        .image(Image::new(panel_tex.clone()).with_nine_slice(NineSlice::uniform(2)))
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(2)),
            top: Dimension::Px(Fixed::from_int(2)),
            width: Dimension::Px(Fixed::from_int(20)),
            height: Dimension::Px(Fixed::from_int(14)),
            ..Default::default()
        })
        .id();
    WidgetBuilder::from_entity(&mut app.world, root).child(panel);

    let tiny = WidgetBuilder::new(&mut app.world)
        .image(Image::new(panel_tex).with_nine_slice(NineSlice::uniform(2)))
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(25)),
            top: Dimension::Px(Fixed::from_int(2)),
            width: Dimension::Px(Fixed::from_int(3)),
            height: Dimension::Px(Fixed::from_int(3)),
            ..Default::default()
        })
        .id();
    WidgetBuilder::from_entity(&mut app.world, root).child(tiny);

    let tex = app.snapshot().unwrap().unwrap();
    let px = tex.read_pixels().unwrap();

    assert_eq!(px.get_pixel(2, 2), Color::rgb(220, 0, 0));
    assert_eq!(px.get_pixel(3, 3), Color::rgb(220, 0, 0));
    assert_eq!(px.get_pixel(20, 2), Color::rgb(0, 200, 0));
    assert_eq!(px.get_pixel(21, 3), Color::rgb(0, 200, 0));
    assert_eq!(px.get_pixel(2, 14), Color::rgb(0, 0, 220));
    assert_eq!(px.get_pixel(3, 15), Color::rgb(0, 0, 220));
    assert_eq!(px.get_pixel(20, 14), Color::rgb(230, 220, 0));
    assert_eq!(px.get_pixel(21, 15), Color::rgb(230, 220, 0));

    assert_eq!(px.get_pixel(4, 2), Color::rgb(0, 200, 200));
    assert_eq!(px.get_pixel(12, 15), Color::rgb(0, 200, 200));
    assert_eq!(px.get_pixel(2, 8), Color::rgb(200, 0, 200));
    assert_eq!(px.get_pixel(21, 8), Color::rgb(200, 0, 200));
    assert_eq!(px.get_pixel(10, 8), Color::rgb(250, 250, 250));
}

#[cfg(feature = "std")]
#[test]
fn nine_slice_and_tiled_image_steady_state_render_zero_alloc() {
    let panel_tex = Handle::new(make_nine_slice_6x6());
    let mut app = App::headless(48, 32);
    app.with_widget(crate::ui::widgets::image::view());
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    let panel = WidgetBuilder::new(&mut app.world)
        .image(Image::new(panel_tex.clone()).with_nine_slice(NineSlice::uniform(2)))
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(0)),
            top: Dimension::Px(Fixed::from_int(0)),
            width: Dimension::Px(Fixed::from_int(20)),
            height: Dimension::Px(Fixed::from_int(14)),
            ..Default::default()
        })
        .id();
    let tiled = WidgetBuilder::new(&mut app.world)
        .image(Image::new(panel_tex).with_repeat())
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(22)),
            top: Dimension::Px(Fixed::from_int(0)),
            width: Dimension::Px(Fixed::from_int(18)),
            height: Dimension::Px(Fixed::from_int(18)),
            ..Default::default()
        })
        .id();
    WidgetBuilder::from_entity(&mut app.world, root).child(panel);
    WidgetBuilder::from_entity(&mut app.world, root).child(tiled);

    app.step();
    app.step();

    let allocs = crate::test_support::tracked_allocations(|| {
        app.world.invalidate_visual(panel);
        app.world.invalidate_visual(tiled);
        app.step();
    });
    assert_eq!(
        allocs, 0,
        "steady-state 9-slice and tiled blit redraws must not allocate"
    );
}
