//! Interactive `VECTOR` `.mirx` scene viewer built on the shared declarative
//! [`AssetBackdropView`] + `Position::Absolute` [`VectorContentView`] +
//! [`AssetCanvasModel`] pipeline so pan/zoom inherits `mirui`'s automatic
//! `PaintedCoverage` damage isolation.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::render::command::DrawCommand;
use mirui::render::font::{Font, FontManager};
use mirui::render::scene::resolver::SliceResolver;
use mirui::render::scene::{Scene, SceneOp};
use mirui::render::texture::Texture;
use mirui::types::{Dimension, Fixed, Rect, Transform};
use mirui::ui::layout::{AlignItems, Position};
use mirui::ui::theme::Theme;

use super::canvas::{
    AssetBackdropView, AssetCanvasModel, AssetCanvasPlugin, VECTOR_HALO_PAD, asset_backdrop_view,
    compute_snapshot, initial_stage_rect,
};
use super::{
    AssetBuildParams, GuestApp, GuestFlushDamage, compose_embedded_header, format_bytes,
    new_guest_app,
};
use crate::preview::hud::style::{BORDER, CANVAS, INK};

#[mirui::component]
#[derive(Default)]
struct VectorContentView {
    #[property]
    scene: RefCell<Scene>,
    #[property]
    bounds: (f32, f32, f32, f32),
    #[property]
    effective_scale: Fixed,
}

pub(super) fn estimate_scene_bounds(scene: &Scene) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    let mut include = |x: f32, y: f32| {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    };

    for op in &scene.ops {
        match op {
            SceneOp::FillRect { area, .. } => {
                include(area.x.to_f32(), area.y.to_f32());
                include((area.x + area.w).to_f32(), (area.y + area.h).to_f32());
            }
            SceneOp::FillPath { path, .. } | SceneOp::StrokePath { path, .. } => {
                for cmd in path.commands().iter() {
                    match *cmd {
                        mirui::render::path::PathCmd::MoveTo(p)
                        | mirui::render::path::PathCmd::LineTo(p) => {
                            include(p.x.to_f32(), p.y.to_f32());
                        }
                        mirui::render::path::PathCmd::QuadTo { ctrl, end } => {
                            include(ctrl.x.to_f32(), ctrl.y.to_f32());
                            include(end.x.to_f32(), end.y.to_f32());
                        }
                        mirui::render::path::PathCmd::CubicTo { ctrl1, ctrl2, end } => {
                            include(ctrl1.x.to_f32(), ctrl1.y.to_f32());
                            include(ctrl2.x.to_f32(), ctrl2.y.to_f32());
                            include(end.x.to_f32(), end.y.to_f32());
                        }
                        mirui::render::path::PathCmd::Close => {}
                    }
                }
            }
            _ => {}
        }
    }

    if !min_x.is_finite() || !min_y.is_finite() {
        (0.0, 0.0, 24.0, 24.0)
    } else {
        (
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        )
    }
}

#[mirui::view(component = VectorContentView, name = "VectorContentView", priority = 60)]
fn vector_content_view(state: component!(), paint: paint!(), theme: res!(Theme)) {
    let rect = paint.rect();
    let pad = Fixed::from_int(VECTOR_HALO_PAD);
    let dst = Rect::new(
        rect.x + pad,
        rect.y + pad,
        (rect.w - pad * Fixed::from_int(2)).max(Fixed::ZERO),
        (rect.h - pad * Fixed::from_int(2)).max(Fixed::ZERO),
    );
    if dst.w <= Fixed::ZERO || dst.h <= Fixed::ZERO {
        return;
    }

    let (bx, by, _, _) = state.bounds;
    let scale = state.effective_scale.to_f32().max(0.01);

    let border = theme
        .resolve(BORDER)
        .blend_with(theme.resolve(INK), Fixed::from_f32(0.16));
    paint.draw(&DrawCommand::Border {
        area: Rect::new(
            dst.x - Fixed::ONE,
            dst.y - Fixed::ONE,
            dst.w + Fixed::from_int(2),
            dst.h + Fixed::from_int(2),
        ),
        transform: paint.transform(),
        quad: paint.quad(),
        color: border,
        width: Fixed::ONE,
        radius: Fixed::ZERO,
        opa: 140,
    });

    let tx = dst.x.to_f32() - bx * scale;
    let ty = dst.y.to_f32() - by * scale;

    let mut wrapped = Scene::new();
    let xf = Transform::translate(Fixed::from_f32(tx), Fixed::from_f32(ty)).compose(
        &Transform::scale(Fixed::from_f32(scale), Fixed::from_f32(scale)),
    );
    let inner = state.scene.borrow();
    wrapped.group(xf, |s| {
        s.extend_from_slice(&inner.ops);
    });

    let fonts: [(&str, &Font); 0] = [];
    let textures: [(&str, &Texture); 0] = [];
    let resolver = SliceResolver::new(&fonts, &textures);
    paint.replay(&wrapped.ops, &resolver);
}

#[mirui::compose]
fn vector_viewer_ui(
    embedded_chrome: bool,
    primary_meta: String,
    chips: Vec<String>,
    scene: Scene,
    bounds: (f32, f32, f32, f32),
    model: model!(AssetCanvasModel),
) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: CANVAS,
            align: AlignItems::Stretch
        ) {
            if embedded_chrome {
                compose_embedded_header ("VECTOR".to_string(), primary_meta, chips)
            }
            Stack (
                id: "asset_stage",
                width: Dimension::FULL,
                grow: Fixed::ONE,
                clip_children: true
            ) {
                AssetBackdropView (
                    backdrop: ${ model.backdrop() },
                    width: Dimension::FULL,
                    height: Dimension::FULL
                )
                VectorContentView (
                    position: Position::Absolute,
                    left: ${ model.sprite_x() },
                    top: ${ model.sprite_y() },
                    width: ${ model.sprite_w() },
                    height: ${ model.sprite_h() },
                    scene: RefCell::new(scene),
                    bounds: bounds,
                    effective_scale: ${ model.effective_scale() }
                )
            }
        }
    }
}

pub(super) fn build_vector_viewer_app(
    scene: Scene,
    ops_count: usize,
    byte_len: usize,
    params: &AssetBuildParams<'_>,
    fonts: FontManager,
    flushed: GuestFlushDamage,
) -> GuestApp {
    let bounds = estimate_scene_bounds(&scene);
    let initial_snap = {
        let mut st = params.control.borrow_mut();
        st.asset_size = Some((
            bounds.2.round().clamp(1.0, f32::from(u16::MAX)) as u16,
            bounds.3.round().clamp(1.0, f32::from(u16::MAX)) as u16,
        ));
        st.asset_extent = Some((bounds.2, bounds.3));
        st.active_texture = None;
        st.frame_status = None;
        st.frame_rev = 0;
        let stage_rect = initial_stage_rect(params.width, params.height, params.embedded_chrome);
        compute_snapshot(&mut st, stage_rect, true)
    };

    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        fonts,
        flushed,
    );
    app.with_widget(asset_backdrop_view::view());
    app.with_widget(vector_content_view::view());
    let model = app
        .add_model(AssetCanvasModel::from_snapshot(initial_snap))
        .finish();
    app.add_plugin(AssetCanvasPlugin::new(
        Rc::clone(&params.control),
        model.clone(),
        params.embedded_chrome,
        true,
        initial_snap,
    ));

    let primary = format!("{ops_count} ops");
    let chips = vec![
        format!("bounds {:.0}×{:.0}", bounds.2, bounds.3),
        format_bytes(byte_len),
    ];
    let root = app.spawn_root().id();
    app.compose(
        root,
        vector_viewer_ui(params.embedded_chrome, primary, chips, scene, bounds, model),
    );
    app.step();
    app
}
