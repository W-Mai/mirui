use super::*;
use crate::app::App;
use crate::core::cache::Handle;
use crate::render::backends::sw::SwRenderer;
use crate::render::renderer::{DrawRequest, RenderError, Renderer};
use crate::render::scene::{ResourceRef, SceneOp, codec, record, replay};
use crate::render::texture::{ColorFormat, Texture};
use crate::types::{Color, Dimension, Fixed, Point, Rect, Transform};
use crate::ui::Style;
use crate::ui::builder::WidgetBuilder;
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::theme::WidgetState;
use crate::ui::view::{BlitOptions, PaintCtx};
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
fn nine_slice_uses_css_trbl_order_and_padding_style_constructors() {
    let trbl = NineSlice::new(1, 2, 3, 4);
    assert_eq!(trbl.top, Fixed::from_int(1));
    assert_eq!(trbl.right, Fixed::from_int(2));
    assert_eq!(trbl.bottom, Fixed::from_int(3));
    assert_eq!(trbl.left, Fixed::from_int(4));

    let all = NineSlice::all(5);
    assert_eq!(all, NineSlice::new(5, 5, 5, 5));

    let hv = NineSlice::hv(8, 3);
    assert_eq!(hv, NineSlice::new(3, 8, 3, 8));

    assert_eq!(NineSlice::ZERO, NineSlice::all(0));
    const CONST_ALL: NineSlice = NineSlice::px(5);
    const CONST_HV: NineSlice = NineSlice::hv_px(8, 3);
    const CONST_TRBL: NineSlice = NineSlice::new_px(1, 2, 3, 4);
    assert_eq!(CONST_ALL, all);
    assert_eq!(CONST_HV, hv);
    assert_eq!(CONST_TRBL, trbl);

    let crop = Rect::new(1, 2, 3, 4);
    assert_eq!(BlitOptions::new().with_src_rect(crop).src_rect, Some(crop));
    assert_eq!(
        BlitOptions::new().with_src_rect(Some(crop)).src_rect,
        Some(crop)
    );
    assert_eq!(BlitOptions::new().with_src_rect(None).src_rect, None);

    assert_eq!(ImageMode::repeat(), ImageMode::Repeat { tile_size: None });
    assert_eq!(
        ImageMode::repeat_sized(Point::new(4, 6)),
        ImageMode::Repeat {
            tile_size: Some(Point::new(4, 6)),
        }
    );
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
fn paint_ctx_blit_and_options_support_full_texture_and_additive_composite() {
    let mut src = Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = src.pixels_mut().unwrap();
        for y in 0..4 {
            for x in 0..4 {
                px.set_pixel(x, y, &Color::rgba(40, 60, 80, 255));
            }
        }
    }
    let mut target = Texture::owned(16, 8, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = target.pixels_mut().unwrap();
        for y in 0..8 {
            for x in 0..16 {
                px.set_pixel(x, y, &Color::rgb(100, 100, 100));
            }
        }
    }

    let style = Style::default();
    let rect = Rect::new(0, 0, 16, 8);
    let clip = rect;
    let mut renderer = SwRenderer::new(target);
    {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &clip,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        paint.blit(&src, Rect::new(0, 0, 4, 4), 255);
        paint.blit_with(
            &src,
            Rect::new(8, 0, 4, 4),
            BlitOptions::new().with_composite(CompositeMode::Add),
        );
        assert_eq!(paint.error(), None);
    }

    let px = renderer.target.read_pixels().unwrap();
    assert_eq!(px.get_pixel(1, 1), Color::rgb(40, 60, 80));
    assert_eq!(px.get_pixel(9, 1), Color::rgb(140, 160, 180));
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
fn blit_tiled_rotated_crops_partial_edge_tiles_without_overflow_and_guards_tiny_tiles() {
    let mut tile = Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = tile.pixels_mut().unwrap();
        for y in 0..4 {
            for x in 0..4 {
                // Left half red, right half green so cropping to half a tile stays purely red.
                let color = if x < 2 {
                    Color::rgb(220, 0, 0)
                } else {
                    Color::rgb(0, 220, 0)
                };
                px.set_pixel(x, y, &color);
            }
        }
    }

    let mut target = Texture::owned(32, 32, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = target.pixels_mut().unwrap();
        for y in 0..32 {
            for x in 0..32 {
                px.set_pixel(x, y, &Color::rgb(10, 10, 10));
            }
        }
    }

    let style = Style::default();
    let rect = Rect::new(0, 0, 32, 32);
    let clip = rect;
    // Rotate 90 degrees CCW around (16, 16): local (0..6, 0..4) maps to
    // world x in [12, 16), y in [16, 22) — a 6px width with 4px tiles has a 2px
    // partial second tile that MUST NOT overflow past local x = 6 (world y = 22).
    let rotate_90 = Transform::translate(Fixed::from_int(16), Fixed::from_int(16))
        .compose(&Transform::rotate_deg(Fixed::from_int(90)));
    let mut renderer = SwRenderer::new(target);
    {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &clip,
            rotate_90,
            None,
            WidgetState::Enabled,
        );
        paint.blit_tiled(&tile, None, Rect::new(0, 0, 6, 4), Point::new(4, 4), 255);
        assert_eq!(paint.error(), None);
    }

    let px = renderer.target.read_pixels().unwrap();
    // Inside the first tile (local x=0..4 -> world y=16..20, local y=0..4 -> world x=12..16).
    assert_eq!(px.get_pixel(14, 17), Color::rgb(220, 0, 0));
    assert_eq!(px.get_pixel(14, 19), Color::rgb(0, 220, 0));
    // Inside the cropped 2px partial edge tile (local x=4..6 -> world y=20..22):
    // must contain ONLY the left (red) half of the tile, never green.
    assert_eq!(px.get_pixel(14, 20), Color::rgb(220, 0, 0));
    assert_eq!(px.get_pixel(14, 21), Color::rgb(220, 0, 0));
    // Strictly past dst right edge (local x=6..8 -> world y=22..24): must stay background!
    assert_eq!(px.get_pixel(14, 22), Color::rgb(10, 10, 10));
    assert_eq!(px.get_pixel(14, 23), Color::rgb(10, 10, 10));

    // Degenerate tiny tile_size must fail immediately with InvalidGeometry instead of hanging.
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &clip,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );
    paint.blit_tiled(
        &tile,
        None,
        Rect::new(0, 0, 32, 32),
        Point::new(Fixed::from_bits(1), Fixed::from_bits(1)),
        255,
    );
    assert_eq!(paint.error(), Some(RenderError::InvalidGeometry));
}

#[test]
fn image_nine_slice_preserves_corners_and_stretches_edges_and_center() {
    let panel_tex = Handle::new(make_nine_slice_6x6());
    let mut app = App::headless(32, 24);
    app.with_widget(crate::ui::widgets::image::view());
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    let panel = WidgetBuilder::new(&mut app.world)
        .image(Image::new(panel_tex.clone()).with_nine_slice(NineSlice::all(2)))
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
        .image(Image::new(panel_tex).with_nine_slice(NineSlice::all(2)))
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

#[test]
fn nine_slice_scales_oversized_source_insets_proportionally() {
    // 6x6 texture with left=3 red, right=3 blue (for y<3) and yellow/cyan (for y>=3).
    let mut tex = Texture::owned(6, 6, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = tex.pixels_mut().unwrap();
        for y in 0..6 {
            for x in 0..6 {
                let color = match (x < 3, y < 3) {
                    (true, true) => Color::rgb(220, 0, 0),
                    (false, true) => Color::rgb(0, 200, 0),
                    (true, false) => Color::rgb(0, 0, 220),
                    (false, false) => Color::rgb(230, 220, 0),
                };
                px.set_pixel(x, y, &color);
            }
        }
    }

    let target = Texture::owned(12, 12, ColorFormat::RGBA8888).unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 12, 12);
    let mut renderer = SwRenderer::new(target);
    {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        // Oversized equal insets (10 + 10 > 6) must scale proportionally to 3 + 3,
        // preserving all four corners instead of clamping right/bottom to 0.
        paint.blit_nine_slice(&tex, None, Rect::new(0, 0, 12, 12), NineSlice::all(10), 255);
        assert_eq!(paint.error(), None);
    }

    let px = renderer.target.read_pixels().unwrap();
    // Corners AND interior meet seamlessly with zero unrendered gap.
    assert_eq!(px.get_pixel(1, 1), Color::rgb(220, 0, 0));
    assert_eq!(px.get_pixel(5, 5), Color::rgb(220, 0, 0));
    assert_eq!(px.get_pixel(10, 1), Color::rgb(0, 200, 0));
    assert_eq!(px.get_pixel(6, 5), Color::rgb(0, 200, 0));
    assert_eq!(px.get_pixel(1, 10), Color::rgb(0, 0, 220));
    assert_eq!(px.get_pixel(5, 6), Color::rgb(0, 0, 220));
    assert_eq!(px.get_pixel(10, 10), Color::rgb(230, 220, 0));
    assert_eq!(px.get_pixel(6, 6), Color::rgb(230, 220, 0));
}

#[test]
fn scene_op_blit_preserves_src_rect_through_record_codec_and_replay() {
    struct StaticResolver;
    impl record::ResourceResolver for StaticResolver {
        fn resolve_font(&mut self, _: &crate::render::font::Font) -> ResourceRef {
            ResourceRef::Index(0)
        }
        fn resolve_texture(&mut self, _: &Texture<'_>) -> ResourceRef {
            ResourceRef::Token(alloc::borrow::Cow::Borrowed("atlas"))
        }
    }

    let atlas = make_atlas_16x16();
    let sub = Rect::new(8, 8, 8, 8);
    let cmd = DrawCommand::Blit {
        pos: Point::new(2, 3),
        size: Point::new(8, 8),
        transform: Transform::IDENTITY,
        quad: None,
        texture: &atlas,
        src_rect: Some(sub),
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };

    let recorded = record::record_command(&cmd, &mut StaticResolver).unwrap();
    assert!(matches!(
        recorded,
        SceneOp::Blit {
            src_rect: Some(r),
            ..
        } if r == sub
    ));

    let bytes = codec::encode_scene(&[recorded.clone()]).unwrap();
    let decoded = codec::decode_scene(&bytes).unwrap();
    assert_eq!(decoded, alloc::vec![recorded]);

    let target = Texture::owned(16, 16, ColorFormat::RGBA8888).unwrap();
    let mut renderer = SwRenderer::new(target);
    let textures: [(&str, &Texture<'_>); 1] = [("atlas", &atlas)];
    let fonts: [(&str, &crate::render::font::Font); 0] = [];
    let resolver = crate::render::scene::resolver::SliceResolver::new(&fonts, &textures);
    replay::replay_scene(&decoded, &mut renderer, &Rect::new(0, 0, 16, 16), &resolver).unwrap();

    let px = renderer.target.read_pixels().unwrap();
    // (8, 8, 8, 8) quadrant of make_atlas_16x16 is yellow (240, 220, 0).
    assert_eq!(px.get_pixel(2, 3), Color::rgb(240, 220, 0));
    assert_eq!(px.get_pixel(9, 10), Color::rgb(240, 220, 0));
    assert_eq!(px.get_pixel(0, 0), Color::rgba(0, 0, 0, 0));
}

#[cfg(feature = "std")]
#[test]
fn nine_slice_and_tiled_image_steady_state_render_zero_alloc() {
    let panel_tex = Handle::new(make_nine_slice_6x6());
    let mut app = App::headless(48, 32);
    app.with_widget(crate::ui::widgets::image::view());
    let root = app.spawn_root().bg_color(Color::rgb(0, 0, 0)).id();
    let panel = WidgetBuilder::new(&mut app.world)
        .image(Image::new(panel_tex.clone()).with_nine_slice(NineSlice::all(2)))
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

#[test]
fn image_repeat_under_widget_transform_3d_is_not_culled_by_unprojected_2d_bounds() {
    use crate::types::Transform3D;
    use crate::ui::widgets::WidgetTransform3D;

    let mut tile = Texture::owned(2, 2, ColorFormat::RGBA8888).unwrap();
    {
        let mut px = tile.pixels_mut().unwrap();
        px.set_pixel(0, 0, &Color::rgb(220, 0, 0));
        px.set_pixel(1, 0, &Color::rgb(0, 220, 0));
        px.set_pixel(0, 1, &Color::rgb(0, 220, 0));
        px.set_pixel(1, 1, &Color::rgb(220, 0, 0));
    }

    let mut app = App::headless(32, 32);
    app.with_widget(crate::ui::widgets::image::view());
    let root = app.spawn_root().bg_color(Color::rgb(10, 10, 10)).id();
    // Place the tiled widget offscreen in unprojected 2D space (-12, 0, 8, 8), then
    // shift it onscreen to (4, 4, 8, 8) via WidgetTransform3D.
    let tiled = WidgetBuilder::new(&mut app.world)
        .image(Image::new(tile).with_repeat())
        .layout(LayoutStyle {
            position: Position::Absolute,
            left: Dimension::Px(Fixed::from_int(-12)),
            top: Dimension::Px(Fixed::from_int(0)),
            width: Dimension::Px(Fixed::from_int(8)),
            height: Dimension::Px(Fixed::from_int(8)),
            ..Default::default()
        })
        .id();
    app.world.insert(
        tiled,
        WidgetTransform3D(Transform3D::translate(
            Fixed::from_int(16),
            Fixed::from_int(4),
        )),
    );
    WidgetBuilder::from_entity(&mut app.world, root).child(tiled);

    let tex = app.snapshot().unwrap().unwrap();
    let px = tex.read_pixels().unwrap();
    for y in 0..8 {
        for x in 0..8 {
            let expected = if (x + y) % 2 == 0 {
                Color::rgb(220, 0, 0)
            } else {
                Color::rgb(0, 220, 0)
            };
            assert_eq!(px.get_pixel(4 + x, 4 + y), expected, "at ({x}, {y})");
        }
    }
    assert_eq!(px.get_pixel(0, 0), Color::rgb(10, 10, 10));
}

#[test]
fn degenerate_zero_area_transform_and_zero_opacity_skip_cleanly_while_invalid_src_rect_fails() {
    let tex = make_atlas_16x16();
    let target = Texture::owned(16, 16, ColorFormat::RGBA8888).unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 16, 16);
    let mut renderer = SwRenderer::new(target);

    // 1. Degenerate zero-scale 2D transform produces zero-area quads that skip without error.
    let zero_scale = Transform::scale(Fixed::ZERO, Fixed::ONE);
    {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            zero_scale,
            None,
            WidgetState::Enabled,
        );
        paint.blit_with(&tex, rect, BlitOptions::new());
        paint.blit_tiled_with(&tex, rect, Point::new(4, 4), BlitOptions::new());
        paint.blit_nine_slice_with(&tex, rect, NineSlice::px(2), BlitOptions::new());
        assert_eq!(paint.error(), None);
    }

    // 2. Zero effective opacity short-circuits before entering tile loops (even with tiny tile_size).
    {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        paint.set_opacity(0);
        paint.blit_tiled(
            &tex,
            None,
            rect,
            Point::new(Fixed::from_bits(1), Fixed::from_bits(1)),
            255,
        );
        paint.blit_nine_slice(&tex, None, rect, NineSlice::px(2), 255);
        assert_eq!(paint.error(), None);
    }

    // 3. Invalid zero/negative src_rect in Repeat mode fails with InvalidGeometry (not silent no-op).
    {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        paint.blit_tiled_with(
            &tex,
            rect,
            Point::new(0, 4),
            BlitOptions::new().with_src_rect(Rect::new(0, 0, 0, 4)),
        );
        assert_eq!(paint.error(), Some(RenderError::InvalidGeometry));
    }
}

#[test]
fn nine_slice_odd_sized_5x5_oversized_insets_split_on_exact_non_overlapping_texels() {
    #[derive(Default)]
    struct CaptureSlices {
        src: alloc::vec::Vec<Rect>,
        dst: alloc::vec::Vec<Rect>,
    }

    impl Renderer for CaptureSlices {
        type TargetState = ();

        fn route(
            &self,
            _: &DrawRequest<'_, '_>,
        ) -> Result<crate::render::RenderRoute, RenderError> {
            Ok(crate::render::RenderRoute::Native)
        }

        fn submit(&mut self, draw: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            if let DrawCommand::Blit {
                pos,
                size,
                src_rect: Some(sr),
                ..
            } = *draw.request().command
            {
                self.src.push(sr);
                self.dst.push(Rect::new(pos.x, pos.y, size.x, size.y));
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), RenderError> {
            Ok(())
        }
    }

    let odd_tex = Texture::owned(5, 5, ColorFormat::RGBA8888).unwrap();
    let style = Style::default();
    let rect = Rect::new(0, 0, 10, 10);
    let mut capture = CaptureSlices::default();
    {
        let mut paint = PaintCtx::new(
            &mut capture,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        paint.blit_nine_slice(&odd_tex, None, rect, NineSlice::px(10), 255);
        assert_eq!(paint.error(), None);
    }

    // 5x5 split proportionally under oversized symmetric insets snaps to non-overlapping
    // integer texels: 3+2 on both axes -> 4 corner slices covering 10x10 seamlessly (6+4).
    assert_eq!(capture.src.len(), 4);
    assert_eq!(
        capture.src,
        alloc::vec![
            Rect::new(0, 0, 3, 3),
            Rect::new(3, 0, 2, 3),
            Rect::new(0, 3, 3, 2),
            Rect::new(3, 3, 2, 2),
        ]
    );
    assert_eq!(
        capture.dst,
        alloc::vec![
            Rect::new(0, 0, 6, 6),
            Rect::new(6, 0, 4, 6),
            Rect::new(0, 6, 6, 4),
            Rect::new(6, 6, 4, 4),
        ]
    );
    for r in &capture.src {
        assert!(r.is_aligned(), "source slice {r:?} must be texel-aligned");
    }
}

#[cfg(feature = "std")]
#[test]
fn decoded_texture_pre_polls_before_emitting_any_tiled_or_nine_slice_draw() {
    use crate::app::plugins::{ImageResourcesPlugin, ResourcePlugin};
    use crate::core::resource::{
        AssetBuffer, AssetCacheConfig, AssetReader, ReadComplete, ReadPosition, ReadProgress,
        ResourceManager, SourceAccess, SourceConsistency, SourceInfo,
    };
    use crate::surface::framebuf::FramebufSurface;
    use crate::types::PhysicalRect;
    use core::future::Future;
    use core::pin::Pin;
    use core::sync::atomic::{AtomicBool, Ordering};
    use core::task::{Context, Poll, Waker};

    struct GatedFile {
        bytes: crate::core::threading::Shared<alloc::vec::Vec<u8>>,
        block_reads: crate::core::threading::Shared<AtomicBool>,
    }

    struct GatedRead {
        bytes: crate::core::threading::Shared<alloc::vec::Vec<u8>>,
        block_reads: crate::core::threading::Shared<AtomicBool>,
        offset: usize,
        buffer: Option<AssetBuffer>,
    }

    impl Future for GatedRead {
        type Output = ReadComplete;
        fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
            if self.block_reads.load(Ordering::Relaxed) {
                return Poll::Pending;
            }
            let mut buffer = self.buffer.take().expect("polled after completion");
            let slice = &self.bytes[self.offset..];
            let filled = slice.len().min(buffer.len());
            buffer.as_mut_slice()[..filled].copy_from_slice(&slice[..filled]);
            Poll::Ready(ReadComplete {
                buffer,
                result: Ok(ReadProgress {
                    filled,
                    eof: filled == slice.len(),
                }),
            })
        }
    }

    impl AssetReader for GatedFile {
        type Read = GatedRead;
        fn info(&self) -> SourceInfo {
            SourceInfo {
                len: Some(self.bytes.len() as u64),
                access: SourceAccess::Random,
                consistency: SourceConsistency::Stable,
            }
        }
        fn read(&self, position: ReadPosition, buffer: AssetBuffer) -> Self::Read {
            let ReadPosition::At(offset) = position else {
                panic!("random source");
            };
            GatedRead {
                bytes: self.bytes.clone(),
                block_reads: self.block_reads.clone(),
                offset: offset as usize,
                buffer: Some(buffer),
            }
        }
    }

    #[derive(Default)]
    struct CountingRenderer {
        submits: usize,
    }

    impl Renderer for CountingRenderer {
        type TargetState = ();
        fn route(
            &self,
            _: &DrawRequest<'_, '_>,
        ) -> Result<crate::render::RenderRoute, RenderError> {
            Ok(crate::render::RenderRoute::Native)
        }
        fn submit(&mut self, _: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            self.submits += 1;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), RenderError> {
            Ok(())
        }
    }

    let pixels = alloc::vec![0x88u8; 6 * 6 * 4];
    let bytes = crate::core::threading::Shared::new(
        mirx::Document::new_flat(mirx::image::FlatImageAsset::new(
            6,
            6,
            mirx::image::ColorFormat::RGBA8888,
            24,
            pixels.into(),
        ))
        .unwrap()
        .finish()
        .unwrap()
        .into_owned(),
    );
    let block_reads = crate::core::threading::Shared::new(AtomicBool::new(false));
    let block_for_reader = block_reads.clone();

    type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;
    let mut app: TestApp = App::headless(16, 16);
    app.add_plugin(
        ImageResourcesPlugin::empty()
            .with_decode_budget(4096)
            .with_source("file", |_| Some("panel".into())),
    );
    app.add_plugin(
        ResourcePlugin::new()
            .with_cache(AssetCacheConfig::new().block_size(64).max_requests(1))
            .with_source("file", move |_| {
                core::future::ready(Ok(GatedFile {
                    bytes: bytes.clone(),
                    block_reads: block_for_reader.clone(),
                }))
            }),
    );
    app.tick();
    let images = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    let mut decoded = images.resolve("panel");
    for _ in 0..32 {
        if decoded.width() == 6 {
            break;
        }
        images.poll_pending(&mut Context::from_waker(Waker::noop()));
        decoded = images.resolve("panel");
    }
    assert_eq!(decoded.width(), 6);

    // Block pixel data reads so pre-poll returns Pending before any slice/tile submits.
    block_reads.store(true, Ordering::Relaxed);
    let style = Style::default();
    let rect = Rect::new(0, 0, 12, 12);
    let mut counter = CountingRenderer::default();
    {
        let mut paint = PaintCtx::new(
            &mut counter,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        assert!(
            paint
                .poll_blit_nine_slice_with(&decoded, rect, NineSlice::px(2), BlitOptions::new())
                .is_pending()
        );
        assert!(paint.resource_pending());
        assert_eq!(paint.error(), None);
        assert_eq!(
            counter.submits, 0,
            "no partial 9-slice draws may submit while source is pending"
        );
    }
    {
        let mut paint = PaintCtx::new(
            &mut counter,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        assert!(
            paint
                .poll_blit_tiled_with(&decoded, rect, Point::new(6, 6), BlitOptions::new())
                .is_pending()
        );
        assert!(paint.resource_pending());
        assert_eq!(paint.error(), None);
        assert_eq!(
            counter.submits, 0,
            "no partial tiled draws may submit while source is pending"
        );
    }

    // Unblock reads: both 9-slice and tiled now resolve and submit completely.
    block_reads.store(false, Ordering::Relaxed);
    {
        let mut paint = PaintCtx::new(
            &mut counter,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        for _ in 0..16 {
            if paint
                .poll_blit_nine_slice_with(&decoded, rect, NineSlice::px(2), BlitOptions::new())
                .is_ready()
            {
                break;
            }
        }
        assert_eq!(paint.error(), None);
        assert_eq!(counter.submits, 9);
    }
}
