//! Scrollable Contact Sheet / Grid Overview for multi-asset `.mirx` containers
//! (e.g. 30-icon `tech_icons.mirx`, 87-sprite `pixel_fx.mirx`).
//!
//! Renders aspect-ratio-preserving thumbnails inside mirui's `Scroll` container;
//! clicking any card jumps immediately to that asset in Single Inspector mode.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::core::cache::Handle;
use mirui::core::resource::SharedBytes;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::font::{Font, FontManager};
use mirui::render::mirx_frames::{MirxFramesPlan, MirxFramesStorage};
use mirui::render::scene::Scene;
use mirui::render::scene::resolver::SliceResolver;
use mirui::render::texture::{AlignedBytes, MirxTextureOptions, SharedTexturePixels, Texture};
use mirui::types::{Dimension, Fixed, Point, Transform};
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding};
use mirui::ui::theme::Theme;
use mirx::reader::PayloadLimits;

use super::canvas::{compute_contain_rect_padded, draw_backdrop};
use super::vector::estimate_scene_bounds;
use super::{
    AssetBackdrop, AssetBuildParams, AssetCanvasControl, AssetEntry, AssetZoom, GuestApp,
    GuestFlushDamage, compose_embedded_header, decode_image_asset, format_bytes, new_guest_app,
};
use crate::preview::config::AssetKind;
use crate::preview::hud::style::{BORDER, CANVAS, ELEVATED, INK, MUTED, PRIMARY_SOFT, label};
use crate::preview::hud::{StudioBtn, StudioBtnTone, studio_btn_view};

const MAX_OVERVIEW_ITEMS: usize = 256;

#[derive(Clone)]
enum ThumbMedia {
    Texture(Handle<Texture<'static>>),
    Vector(Rc<Scene>, (f32, f32, f32, f32)),
    FontGlyph,
}

#[derive(Clone)]
struct OverviewTile {
    asset_pos: usize,
    name: String,
    subtitle: String,
    kind_tag: &'static str,
    media: ThumbMedia,
    selected: bool,
}

#[mirui::component]
#[derive(Default)]
struct OverviewThumbView {
    #[property]
    media: RefCell<Option<ThumbMedia>>,
    #[property]
    backdrop: AssetBackdrop,
}

#[mirui::view(component = OverviewThumbView, name = "OverviewThumbView", priority = 50)]
fn overview_thumb_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let rect = paint.rect();
    draw_backdrop(paint, rect, comp.backdrop, &theme);

    let media_ref = comp.media.borrow();
    let Some(media) = media_ref.as_ref() else {
        return;
    };

    match media {
        ThumbMedia::Texture(tex) => {
            let (dst, _) = compute_contain_rect_padded(
                rect,
                f32::from(tex.width().max(1)),
                f32::from(tex.height().max(1)),
                4.0,
                AssetZoom::AutoFit,
                0.0,
                0.0,
            );
            paint.draw(&DrawCommand::Blit {
                pos: Point { x: dst.x, y: dst.y },
                size: Point { x: dst.w, y: dst.h },
                transform: paint.transform(),
                quad: paint.quad(),
                texture: tex,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            });
        }
        ThumbMedia::Vector(scene, (bx, by, bw, bh)) => {
            let (dst, scale) =
                compute_contain_rect_padded(rect, *bw, *bh, 6.0, AssetZoom::AutoFit, 0.0, 0.0);
            let tx = dst.x.to_f32() - *bx * scale;
            let ty = dst.y.to_f32() - *by * scale;
            let mut wrapped = Scene::new();
            let xf = Transform::translate(Fixed::from_f32(tx), Fixed::from_f32(ty)).compose(
                &Transform::scale(Fixed::from_f32(scale), Fixed::from_f32(scale)),
            );
            wrapped.group(xf, |s| {
                s.extend_from_slice(&scene.ops);
            });
            let fonts: [(&str, &Font); 0] = [];
            let textures: [(&str, &Texture); 0] = [];
            let resolver = SliceResolver::new(&fonts, &textures);
            paint.replay(&wrapped.ops, &resolver);
        }
        ThumbMedia::FontGlyph => {}
    }
}

fn decode_frames_thumb(payload: &[u8]) -> Option<Handle<Texture<'static>>> {
    let shared: SharedBytes = Rc::<[u8]>::from(payload).into();
    let frames = mirx::frames::FramesView::open(&shared, &PayloadLimits::HOST).ok()?;
    let mut planning_groups: Vec<Option<mirx::image::UnitGroup<'_>>> =
        vec![None; frames.group_workspace_len()];
    let plan = MirxFramesPlan::from_frames_view(
        frames,
        MirxTextureOptions::default(),
        &mut planning_groups,
    )
    .ok()?;
    let meta = plan.meta();
    let canvas_req = plan.canvas_requirements();
    let ws_req = plan.workspace_requirements();
    let bk_req = plan.backup_requirements();
    let mut canvas_bytes = AlignedBytes::zeroed(
        canvas_req.byte_len(),
        canvas_req.base_alignment().get() as usize,
    )?;
    let mut workspace =
        AlignedBytes::zeroed(ws_req.byte_len(), ws_req.base_alignment().get() as usize)?;
    let mut backup =
        AlignedBytes::zeroed(bk_req.byte_len(), bk_req.base_alignment().get() as usize)?;
    let mut session = plan
        .bind(MirxFramesStorage {
            groups: &mut planning_groups,
            canvas: canvas_bytes.as_mut_slice(),
            workspace: workspace.as_mut_slice(),
            backup: backup.as_mut_slice(),
        })
        .ok()?;
    session.present(0).ok()?;
    let _ = session;
    drop(planning_groups);
    let tex = Texture::from_shared_pixels(
        SharedTexturePixels::new(canvas_bytes),
        meta.width,
        meta.height,
        meta.format,
    )
    .ok()?;
    Some(Handle::new(tex))
}

fn decode_tile_media(
    reader: &mirx::Reader<'_>,
    mirx_bytes: &[u8],
    entry: &AssetEntry,
) -> ThumbMedia {
    match entry.kind {
        AssetKind::Image => decode_image_asset(reader, mirx_bytes, entry.index)
            .map(|d| ThumbMedia::Texture(Handle::new(d.tex)))
            .unwrap_or(ThumbMedia::FontGlyph),
        AssetKind::Frames => reader
            .chunks()
            .nth(entry.index)
            .and_then(|c| decode_frames_thumb(c.payload()))
            .map(ThumbMedia::Texture)
            .unwrap_or(ThumbMedia::FontGlyph),
        AssetKind::Vector => reader
            .chunks()
            .nth(entry.index)
            .and_then(|c| Scene::decode(c.payload()).ok())
            .map(|scene| {
                let bounds = estimate_scene_bounds(&scene);
                ThumbMedia::Vector(Rc::new(scene), bounds)
            })
            .unwrap_or(ThumbMedia::FontGlyph),
        AssetKind::Font => ThumbMedia::FontGlyph,
    }
}

#[mirui::compose]
fn compose_overview_tile(
    tile: OverviewTile,
    backdrop: AssetBackdrop,
    control: AssetCanvasControl,
) -> Entity {
    let idx = tile.asset_pos;
    let is_font = matches!(tile.media, ThumbMedia::FontGlyph);
    let tone = if tile.selected {
        StudioBtnTone::PrimaryActive
    } else {
        StudioBtnTone::Card
    };
    let title_col = if tile.selected { PRIMARY_SOFT } else { INK };
    ui! {
        StudioBtn (
            tone: tone,
            hint_label: "",
            hint_key: "",
            width: 100,
            padding: Padding::all(6),
            gap: 5,
            border_radius: 8,
            direction: FlexDirection::Column,
            align: AlignItems::Stretch,
            shrink: Fixed::ZERO
        ) {
            Row (
                width: Dimension::FULL,
                height: 68,
                border_radius: 5,
                border: (BORDER, 1),
                clip_children: true,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                if is_font {
                    Row (
                        width: Dimension::FULL,
                        height: Dimension::FULL,
                        bg_color: ELEVATED,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        Text ("Aa", text_color: PRIMARY_SOFT, font_size: 20, paragraph: label())
                    }
                } else {
                    OverviewThumbView (
                        media: RefCell::new(Some(tile.media)),
                        backdrop: backdrop,
                        width: Dimension::FULL,
                        height: Dimension::FULL
                    )
                }
            }
            Column (width: Dimension::FULL, gap: 1, align: AlignItems::FlexStart) {
                Row (
                    width: Dimension::FULL,
                    gap: 4,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Text (tile.name, text_color: title_col, font_size: 9, paragraph: label())
                    Text (tile.kind_tag, text_color: MUTED, font_size: 8, paragraph: label())
                }
                Text (tile.subtitle, text_color: MUTED, font_size: 8, paragraph: label())
            }
        } on Tap {
            let mut st = control.borrow_mut();
            st.pending_select_asset = Some(idx);
            st.bump();
        }
    }
}

#[mirui::compose]
fn overview_grid_ui(
    embedded_chrome: bool,
    header_meta: String,
    size_chip: String,
    rows: Vec<Vec<OverviewTile>>,
    grid_width: i32,
    backdrop: AssetBackdrop,
    control: AssetCanvasControl,
) -> Entity {
    let scroll_pad = if embedded_chrome {
        Padding::all(12)
    } else {
        Padding {
            top: Dimension::px(42),
            right: Dimension::px(12),
            bottom: Dimension::px(14),
            left: Dimension::px(12),
        }
    };
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: CANVAS,
            align: AlignItems::Stretch
        ) {
            if embedded_chrome {
                compose_embedded_header ("ASSETS".to_string(), header_meta, vec![size_chip])
            }
            Scroll (
                width: Dimension::FULL,
                grow: Fixed::ONE,
                clip_children: true,
                padding: scroll_pad,
                align: AlignItems::Center
            ) {
                Column (width: grid_width, gap: 8, align: AlignItems::FlexStart) {
                    walk rows with row_tiles {
                        Row (gap: 8, align: AlignItems::FlexStart, shrink: Fixed::ZERO) {
                            walk row_tiles with tile {
                                compose_overview_tile (tile, backdrop, Rc::clone(&control))
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn build_overview_app(
    params: AssetBuildParams<'_>,
    fonts: FontManager,
    flushed: GuestFlushDamage,
) -> Result<(GuestApp, String), String> {
    let reader =
        mirx::Reader::open(params.mirx_bytes).map_err(|err| format!("invalid MIRX: {err:?}"))?;
    let backdrop = params.control.borrow().backdrop;
    let total = params.assets.len();
    let visible = total.min(MAX_OVERVIEW_ITEMS);

    let mut tiles = Vec::with_capacity(visible);
    for (pos, entry) in params.assets.iter().take(visible).enumerate() {
        let kind_tag = match entry.kind {
            AssetKind::Image => "IMG",
            AssetKind::Frames => "FRM",
            AssetKind::Vector => "VEC",
            AssetKind::Font => "FNT",
        };
        let subtitle = format!("{} · {}", entry.detail, format_bytes(entry.byte_len));
        let media = decode_tile_media(&reader, params.mirx_bytes, entry);
        let auto_name = entry.name == format!("image_{pos}")
            || entry.name == format!("frames_{pos}")
            || entry.name == format!("vector_{pos}")
            || entry.name == format!("font_{pos}");
        let display_name = if auto_name {
            entry.name.clone()
        } else {
            format!("#{pos} {}", entry.name)
        };
        tiles.push(OverviewTile {
            asset_pos: pos,
            name: display_name,
            subtitle,
            kind_tag,
            media,
            selected: pos == params.active_index,
        });
    }

    let cols = (usize::from(params.width).saturating_sub(24) / 108).clamp(2, 14);
    let actual_cols = cols.min(tiles.len().max(1));
    let grid_width = (actual_cols * 100 + actual_cols.saturating_sub(1) * 8) as i32;
    let rows: Vec<Vec<OverviewTile>> = tiles.chunks(cols).map(|c| c.to_vec()).collect();

    {
        let mut st = params.control.borrow_mut();
        st.asset_size = None;
        st.active_texture = None;
        st.frame_status = None;
        st.hovered_pixel = None;
    }

    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        fonts,
        flushed,
    );
    app.with_widget(overview_thumb_view::view());
    app.with_widget(studio_btn_view::view());

    let header_meta = format!("{total} assets");
    let size_chip = format_bytes(params.mirx_bytes.len());
    let meta = format!("All Assets ({total} items)");
    let root = app.spawn_root().id();
    app.compose(
        root,
        overview_grid_ui(
            params.embedded_chrome,
            header_meta,
            size_chip,
            rows,
            grid_width,
            backdrop,
            Rc::clone(&params.control),
        ),
    );
    app.step();
    Ok((app, meta))
}
