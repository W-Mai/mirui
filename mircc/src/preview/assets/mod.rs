//! Modular pure-asset `.mirx` studio viewers (`IMAGE`, `FRAMES`, `VECTOR`,
//! `FONT`, and multi-asset Contact Sheet overview), rendered inside a Guest
//! `App<FramebufSurface>` so headless `--snapshot` and interactive desktop
//! windows share one exact pipeline.

mod canvas;
mod font;
mod frames;
mod overview;
mod vector;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use mirui::app::App;
use mirui::core::cache::Handle;
use mirui::ecs::{Entity, MonoClock};
use mirui::prelude::*;
use mirui::render::font::FontManager;
use mirui::render::scene::Scene;
use mirui::render::texture::{ColorFormat, MirxTextureOptions, Texture};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Dimension, Fixed, PhysicalRect, Rect};
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirx::reader::PayloadLimits;

use super::config::{AssetKind, PreviewTheme};
use super::hud::style::{
    BORDER, CANVAS, CHROME, ELEVATED, INK, MUTED, PRIMARY_BG, PRIMARY_BORDER, PRIMARY_SOFT,
};

pub(crate) use canvas::{AssetCanvasPlugin, AssetCanvasView};

/// Descriptor for one previewable asset chunk inside a `.mirx` container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    pub index: usize,
    pub kind: AssetKind,
    pub name: String,
    pub detail: String,
    pub byte_len: usize,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub frame_count: Option<u32>,
}

/// Backdrop style behind transparent `.mirx` assets (`B` shortcut).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AssetBackdrop {
    #[default]
    Checker,
    Dark,
    Light,
}

impl AssetBackdrop {
    pub const fn next(self) -> Self {
        match self {
            Self::Checker => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::Checker,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Checker => "Checker",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

/// Zoom mode for aspect-ratio-preserving `.mirx` asset canvases.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AssetZoom {
    #[default]
    AutoFit,
    Fixed(f32),
}

const ZOOM_STEPS: &[f32] = &[
    0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0,
];

impl AssetZoom {
    pub fn zoom_in(self, current_eff: f32) -> Self {
        let base = match self {
            Self::AutoFit => current_eff.max(0.25),
            Self::Fixed(z) => z,
        };
        let next = ZOOM_STEPS
            .iter()
            .copied()
            .find(|&s| s > base + 0.01)
            .unwrap_or(*ZOOM_STEPS.last().unwrap());
        Self::Fixed(next)
    }

    pub fn zoom_out(self, current_eff: f32) -> Self {
        let base = match self {
            Self::AutoFit => current_eff.max(0.25),
            Self::Fixed(z) => z,
        };
        let prev = ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&s| s < base - 0.01)
            .unwrap_or(ZOOM_STEPS[0]);
        Self::Fixed(prev)
    }

    pub fn label(self, eff: f32) -> String {
        let fmt_scale = |s: f32| {
            if (s - s.round()).abs() < 0.04 && s >= 1.0 {
                format!("{}×", s.round() as u32)
            } else if s >= 10.0 {
                format!("{s:.1}×")
            } else {
                let num = format!("{s:.2}");
                let trimmed = num.trim_end_matches('0').trim_end_matches('.');
                format!("{trimmed}×")
            }
        };
        match self {
            Self::AutoFit => format!("Fit {}", fmt_scale(eff.max(0.1))),
            Self::Fixed(z) => fmt_scale(z),
        }
    }
}

/// Exact source-texture pixel sample under the pointer inside an `IMAGE`/`FRAMES` asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetPixelSample {
    pub x: u16,
    pub y: u16,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// Shared live interactive control state between the Studio Host and the Guest
/// `.mirx` asset viewer (zero full rebuilds on zoom, pan, backdrop, or grid).
pub(crate) struct AssetCanvasState {
    pub(crate) backdrop: AssetBackdrop,
    pub(crate) pixel_grid: bool,
    pub(crate) zoom: AssetZoom,
    pub(crate) pan_x: f32,
    pub(crate) pan_y: f32,
    pub(crate) effective_scale: f32,
    pub(crate) viewport_rect: Rect,
    pub(crate) asset_rect: Rect,
    pub(crate) asset_size: Option<(u16, u16)>,
    /// Exact unrounded asset extent `(w, h)` (`IMAGE`/`FRAMES` pixel dims or
    /// `VECTOR` scene bounds) so pan/zoom dirty-rect prediction matches paint
    /// geometry pixel-for-pixel.
    pub(crate) asset_extent: Option<(f32, f32)>,
    pub(crate) hovered_pixel: Option<AssetPixelSample>,
    pub(crate) dragging: bool,
    pub(crate) drag_last: (f32, f32),
    pub(crate) last_click: Option<(Instant, f32, f32)>,
    pub(crate) pending_frame_step: i32,
    pub(crate) pending_select_asset: Option<usize>,
    pub(crate) frame_status: Option<(u32, u32, f32)>,
    pub(crate) active_texture: Option<Handle<Texture<'static>>>,
    /// Coalesced partial dirty rects flushed in `AssetCanvasPlugin::pre_render`:
    /// `[0]` primary sprite/hover union, `[1]` 1:1 corner loupe, `[2]` timeline rail.
    pub(crate) pending_damage: [Option<Rect>; 3],
    pub(crate) rev: u64,
}

impl Default for AssetCanvasState {
    fn default() -> Self {
        Self {
            backdrop: AssetBackdrop::Checker,
            pixel_grid: false,
            zoom: AssetZoom::AutoFit,
            pan_x: 0.0,
            pan_y: 0.0,
            effective_scale: 1.0,
            viewport_rect: Rect::new(0, 0, 0, 0),
            asset_rect: Rect::new(0, 0, 0, 0),
            asset_size: None,
            asset_extent: None,
            hovered_pixel: None,
            dragging: false,
            drag_last: (0.0, 0.0),
            last_click: None,
            pending_frame_step: 0,
            pending_select_asset: None,
            frame_status: None,
            active_texture: None,
            pending_damage: [None; 3],
            rev: 0,
        }
    }
}

impl AssetCanvasState {
    pub(crate) fn bump(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    pub(crate) fn queue_damage_slot(&mut self, slot: usize, rect: Rect) {
        if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
            return;
        }
        let clamped = if self.viewport_rect.w > Fixed::ZERO && self.viewport_rect.h > Fixed::ZERO {
            let Some(inter) = rect.intersect(&self.viewport_rect) else {
                return;
            };
            inter
        } else {
            rect
        };
        if clamped.w <= Fixed::ZERO || clamped.h <= Fixed::ZERO {
            return;
        }
        self.pending_damage[slot] = Some(match self.pending_damage[slot] {
            Some(existing) => canvas::union_rects(existing, clamped),
            None => clamped,
        });
    }

    pub(crate) fn invalidate_geometry_change(
        &mut self,
        old_dst: Rect,
        old_scale: f32,
        old_hover: Option<AssetPixelSample>,
    ) {
        let Some(new_dst) = canvas::recompute_asset_rect(self) else {
            self.bump();
            return;
        };
        let is_vector = self.active_texture.is_none();
        let old_halo = canvas::asset_halo_rect(old_dst, is_vector);
        let new_halo = canvas::asset_halo_rect(new_dst, is_vector);
        self.queue_damage_slot(0, canvas::union_rects(old_halo, new_halo));
        if let Some(size) = self.asset_size {
            if old_scale >= 3.0
                && let Some(sample) = old_hover
            {
                self.queue_damage_slot(0, canvas::hover_cell_rect(old_dst, size, sample));
            }
            if self.effective_scale >= 3.0
                && let Some(sample) = self.hovered_pixel
            {
                self.queue_damage_slot(0, canvas::hover_cell_rect(new_dst, size, sample));
            }
            let old_loupe = (old_scale >= 3.0)
                .then(|| {
                    canvas::corner_loupe_rect(self.viewport_rect, size, self.frame_status.is_some())
                })
                .flatten();
            let new_loupe = (self.effective_scale >= 3.0)
                .then(|| {
                    canvas::corner_loupe_rect(self.viewport_rect, size, self.frame_status.is_some())
                })
                .flatten();
            if old_loupe != new_loupe {
                if let Some(r) = old_loupe {
                    self.queue_damage_slot(1, r);
                }
                if let Some(r) = new_loupe {
                    self.queue_damage_slot(1, r);
                }
            }
        }
    }

    pub(crate) fn invalidate_frame_content(&mut self) {
        if self.viewport_rect.w <= Fixed::ZERO
            || self.viewport_rect.h <= Fixed::ZERO
            || self.asset_rect.w <= Fixed::ZERO
            || self.asset_rect.h <= Fixed::ZERO
        {
            self.bump();
            return;
        }
        let is_vector = self.active_texture.is_none();
        self.queue_damage_slot(0, canvas::asset_halo_rect(self.asset_rect, is_vector));
        if let Some(size) = self.asset_size
            && self.effective_scale >= 3.0
            && let Some(loupe) =
                canvas::corner_loupe_rect(self.viewport_rect, size, self.frame_status.is_some())
        {
            self.queue_damage_slot(1, loupe);
        }
        if let Some((_, total, _)) = self.frame_status
            && total > 1
        {
            let vp = self.viewport_rect;
            let rail_h = Fixed::from_int(4);
            self.queue_damage_slot(2, Rect::new(vp.x, vp.y + vp.h - rail_h, vp.w, rail_h));
        }
    }

    pub(crate) fn reset_view(&mut self) {
        let (old_dst, old_scale, old_hover) =
            (self.asset_rect, self.effective_scale, self.hovered_pixel);
        self.zoom = AssetZoom::AutoFit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.invalidate_geometry_change(old_dst, old_scale, old_hover);
    }

    pub(crate) fn reset_for_new_asset(&mut self) {
        self.zoom = AssetZoom::AutoFit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.asset_extent = None;
        self.hovered_pixel = None;
        self.dragging = false;
        self.pending_frame_step = 0;
        self.frame_status = None;
        self.active_texture = None;
        self.pending_damage = [None; 3];
        self.bump();
    }

    pub(crate) fn set_zoom(&mut self, zoom: AssetZoom) {
        let (old_dst, old_scale, old_hover) =
            (self.asset_rect, self.effective_scale, self.hovered_pixel);
        self.zoom = zoom;
        if matches!(zoom, AssetZoom::AutoFit) {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
        self.invalidate_geometry_change(old_dst, old_scale, old_hover);
    }

    pub(crate) fn zoom_in(&mut self) {
        let (old_dst, old_scale, old_hover) =
            (self.asset_rect, self.effective_scale, self.hovered_pixel);
        self.zoom = self.zoom.zoom_in(self.effective_scale);
        self.invalidate_geometry_change(old_dst, old_scale, old_hover);
    }

    pub(crate) fn zoom_out(&mut self) {
        let (old_dst, old_scale, old_hover) =
            (self.asset_rect, self.effective_scale, self.hovered_pixel);
        self.zoom = self.zoom.zoom_out(self.effective_scale);
        self.invalidate_geometry_change(old_dst, old_scale, old_hover);
    }

    pub(crate) fn toggle_fit_or_actual(&mut self) {
        let (old_dst, old_scale, old_hover) =
            (self.asset_rect, self.effective_scale, self.hovered_pixel);
        match self.zoom {
            AssetZoom::AutoFit => {
                self.zoom = AssetZoom::Fixed(1.0);
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
            AssetZoom::Fixed(_) => {
                self.zoom = AssetZoom::AutoFit;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
        }
        self.invalidate_geometry_change(old_dst, old_scale, old_hover);
    }

    pub(crate) fn cycle_backdrop(&mut self) {
        self.backdrop = self.backdrop.next();
        self.bump();
    }

    pub(crate) fn set_backdrop(&mut self, backdrop: AssetBackdrop) {
        if self.backdrop != backdrop {
            self.backdrop = backdrop;
            self.bump();
        }
    }
}

pub(crate) type AssetCanvasControl = Rc<RefCell<AssetCanvasState>>;

pub(crate) struct AssetBuildParams<'a> {
    pub(crate) mirx_bytes: &'a [u8],
    pub(crate) assets: &'a [AssetEntry],
    pub(crate) active_index: usize,
    pub(crate) overview_open: bool,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) format: ColorFormat,
    pub(crate) theme: PreviewTheme,
    pub(crate) embedded_chrome: bool,
    pub(crate) control: AssetCanvasControl,
}

/// Enumerate all previewable assets (`IMAGE`, `FRAMES`, `VECTOR`, `FONT`) in a
/// `.mirx` container (supports both Flat and Chunk layouts, including composite
/// module packages).
pub fn list_mirx_assets(bytes: &[u8]) -> Result<Vec<AssetEntry>, String> {
    let reader = mirx::Reader::open(bytes).map_err(|err| format!("invalid MIRX: {err:?}"))?;
    if let Some(flat) = reader.flat_image() {
        return Ok(vec![AssetEntry {
            index: 0,
            kind: AssetKind::Image,
            name: "image".to_string(),
            detail: format!(
                "{}×{} flat {:?}",
                flat.width(),
                flat.height(),
                flat.format()
            ),
            byte_len: bytes.len(),
            width: Some(flat.width()),
            height: Some(flat.height()),
            frame_count: None,
        }]);
    }

    let mut entries = Vec::new();
    let bundled_names = read_bundled_asset_names(&reader);
    let mut img_i = 0usize;
    let mut frames_i = 0usize;
    let mut vec_i = 0usize;
    let mut font_i = 0usize;

    for (chunk_idx, chunk) in reader.chunks().enumerate() {
        let ct = chunk.chunk_type();
        if ct == mirx::ChunkType::IMAGE {
            let name = bundled_names
                .get(&chunk_idx)
                .cloned()
                .unwrap_or_else(|| format!("image_{img_i}"));
            img_i += 1;
            let (detail, width, height) = match chunk.image() {
                Ok(Some(img)) => {
                    let s = img.surface();
                    (
                        format!("{}×{}", s.width(), s.height()),
                        Some(s.width()),
                        Some(s.height()),
                    )
                }
                _ => ("image".to_string(), None, None),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Image,
                name,
                detail,
                byte_len: chunk.payload().len(),
                width,
                height,
                frame_count: None,
            });
        } else if ct == mirx::ChunkType::FRAMES {
            let name = bundled_names
                .get(&chunk_idx)
                .cloned()
                .unwrap_or_else(|| format!("frames_{frames_i}"));
            frames_i += 1;
            let (detail, width, height, frame_count) = match chunk.frames(&PayloadLimits::HOST) {
                Ok(Some(frames)) => {
                    let s = frames.surface();
                    let seq = frames.sequence();
                    (
                        format!(
                            "{}×{} · {} frames",
                            s.width(),
                            s.height(),
                            seq.frame_count()
                        ),
                        Some(s.width()),
                        Some(s.height()),
                        Some(seq.frame_count()),
                    )
                }
                _ => ("frames".to_string(), None, None, None),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Frames,
                name,
                detail,
                byte_len: chunk.payload().len(),
                width,
                height,
                frame_count,
            });
        } else if ct == mirx::ChunkType::VECTOR {
            let name = bundled_names
                .get(&chunk_idx)
                .cloned()
                .unwrap_or_else(|| format!("vector_{vec_i}"));
            vec_i += 1;
            let detail = match Scene::decode(chunk.payload()) {
                Ok(scene) => format!("{} ops", scene.ops.len()),
                Err(_) => "vector".to_string(),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Vector,
                name,
                detail,
                byte_len: chunk.payload().len(),
                width: None,
                height: None,
                frame_count: None,
            });
        } else if ct == mirx::ChunkType::FONT {
            let name = bundled_names
                .get(&chunk_idx)
                .cloned()
                .unwrap_or_else(|| format!("font_{font_i}"));
            font_i += 1;
            let detail = match chunk.font(&PayloadLimits::HOST) {
                Ok(Some(font)) => format!("{} glyphs", font.cmap().len()),
                _ => "font".to_string(),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Font,
                name,
                detail,
                byte_len: chunk.payload().len(),
                width: None,
                height: None,
                frame_count: None,
            });
        }
    }

    Ok(entries)
}

/// Resolve real bundled asset names from an embedded `MODULE` chunk's bundle asset table.
fn read_bundled_asset_names(reader: &mirx::Reader<'_>) -> HashMap<usize, String> {
    let mut names = HashMap::new();
    let Some(module_chunk) = reader
        .chunks()
        .find(|c| c.chunk_type() == mirx::ChunkType::MODULE)
    else {
        return names;
    };
    let Ok(Some(module)) = module_chunk.module() else {
        return names;
    };
    let limits = mirvm::format::VerifyLimits {
        allowed_capabilities: mirvm::format::CapabilityMask::ALL,
        ..mirvm::format::VerifyLimits::default()
    };
    let Ok(view) = mirvm::format::verify_module(module.bytes(), &limits) else {
        return names;
    };
    for idx in 0..view.bundle_asset_count() {
        if let Some(asset) = view.get_bundle_asset(idx)
            && let Some(name) = view.get_str(asset.name_str_idx)
        {
            names.insert(usize::from(asset.mirx_chunk_index), name.to_string());
        }
    }
    names
}

/// Find an asset entry by explicit name (or numeric index), or fall back to index 0.
pub fn select_asset<'a>(
    entries: &'a [AssetEntry],
    requested: Option<&str>,
) -> Result<&'a AssetEntry, String> {
    if entries.is_empty() {
        return Err("MIRX container has no previewable assets".into());
    }
    let Some(req) = requested else {
        return Ok(&entries[0]);
    };
    if let Ok(idx) = req.parse::<usize>()
        && let Some(found) = entries.get(idx)
    {
        return Ok(found);
    }
    entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(req))
        .ok_or_else(|| {
            let available: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
            format!(
                "asset `{req}` not found (available: {})",
                available.join(", ")
            )
        })
}

pub type GuestFlushCb = Box<dyn FnMut(&[u8], PhysicalRect)>;
pub type GuestApp = App<FramebufSurface<GuestFlushCb>>;
pub(crate) type GuestFlushDamage = Rc<Cell<PhysicalRect>>;

pub(crate) fn new_guest_surface(
    width: u16,
    height: u16,
    format: ColorFormat,
    flushed: GuestFlushDamage,
) -> FramebufSurface<GuestFlushCb> {
    FramebufSurface::with_format(
        width.max(1),
        height.max(1),
        format,
        Box::new(move |_: &[u8], rect: PhysicalRect| {
            flushed.set(flushed.get().union(rect));
        }),
    )
}

/// Build a Guest `App<FramebufSurface>` that previews either the selected `.mirx`
/// asset or the multi-asset Contact Sheet overview grid.
pub(crate) fn build_asset_app(
    params: AssetBuildParams<'_>,
    ui_fonts: FontManager,
    flushed: GuestFlushDamage,
) -> Result<(GuestApp, String), String> {
    if params.overview_open && params.assets.len() > 1 {
        return overview::build_overview_app(params, ui_fonts, flushed);
    }

    let entry = params
        .assets
        .get(params.active_index)
        .ok_or_else(|| "asset index out of range".to_string())?;
    let reader =
        mirx::Reader::open(params.mirx_bytes).map_err(|err| format!("invalid MIRX: {err:?}"))?;

    match entry.kind {
        AssetKind::Image => {
            let decoded = decode_image_asset(&reader, params.mirx_bytes, entry.index)?;
            let meta = decoded.meta.clone();
            let app = build_image_viewer_app(decoded, &params, ui_fonts, flushed);
            Ok((app, meta))
        }
        AssetKind::Frames => {
            let chunk = reader
                .chunks()
                .nth(entry.index)
                .ok_or_else(|| "FRAMES chunk index out of range".to_string())?;
            frames::build_frames_viewer_app(chunk.payload(), &params, ui_fonts, flushed)
        }
        AssetKind::Vector => {
            let chunk = reader
                .chunks()
                .nth(entry.index)
                .ok_or_else(|| "VECTOR chunk index out of range".to_string())?;
            let scene = Scene::decode(chunk.payload())
                .map_err(|err| format!("failed to decode VECTOR scene: {err:?}"))?;
            let ops_count = scene.ops.len();
            let byte_len = chunk.payload().len();
            let meta = format!("VECTOR · {ops_count} ops · {}", format_bytes(byte_len));
            let app = vector::build_vector_viewer_app(
                scene, ops_count, byte_len, &params, ui_fonts, flushed,
            );
            Ok((app, meta))
        }
        AssetKind::Font => {
            let chunk = reader
                .chunks()
                .nth(entry.index)
                .ok_or_else(|| "FONT chunk index out of range".to_string())?;
            font::build_font_viewer_app(chunk.payload(), &params, ui_fonts, flushed)
        }
    }
}

/// Export the raw native-resolution texture of an active `IMAGE` or `FRAMES` asset
/// to PNG (preserving exact pixel dimensions and alpha, without host chrome).
pub(crate) fn export_clean_asset_png(
    control: &AssetCanvasControl,
    path: &Path,
) -> Option<Result<(u16, u16), String>> {
    let tex = control.borrow().active_texture.clone()?;
    let dims = (tex.width(), tex.height());
    let res = mirui::preview::save_png(path, &tex)
        .map(|()| dims)
        .map_err(|err| format!("failed to write PNG `{}`: {err}", path.display()));
    Some(res)
}

pub(super) fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(super) fn new_guest_app(
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    fonts: FontManager,
    flushed: GuestFlushDamage,
) -> GuestApp {
    let surface = new_guest_surface(width, height, format, flushed);
    let mut app = App::builder(surface)
        .with_fonts(fonts)
        .with_config(AppConfig::default().with_offscreen_pool_budget(2 * 1024 * 1024))
        .build();
    app.with_default_systems();
    app.add_resource(MonoClock::manual(0));
    let _ = app.set_theme(super::hud::studio_theme_for(theme));
    app
}

pub(super) struct DecodedImageAsset {
    pub(super) tex: Texture<'static>,
    pub(super) primary: String,
    pub(super) chips: Vec<String>,
    pub(super) meta: String,
}

pub(super) fn decode_image_asset(
    reader: &mirx::Reader<'_>,
    mirx_bytes: &[u8],
    chunk_index: usize,
) -> Result<DecodedImageAsset, String> {
    if let Some(flat) = reader.flat_image() {
        let surface_view = flat
            .surface()
            .map_err(|err| format!("invalid flat IMAGE surface: {err:?}"))?;
        let tex = Texture::from_mirx_image_owned(
            mirx::image::ImageRef::Raw(surface_view),
            MirxTextureOptions::default(),
        )
        .map_err(|err| format!("failed to decode flat IMAGE: {err:?}"))?;
        let primary = format!("{}×{}", flat.width(), flat.height());
        let fmt = format!("{:?}", flat.format());
        let size = format_bytes(mirx_bytes.len());
        let meta = format!("IMAGE · {primary} · {fmt} · {size}");
        return Ok(DecodedImageAsset {
            tex,
            primary,
            chips: vec![fmt, size],
            meta,
        });
    }

    let chunk = reader
        .chunks()
        .nth(chunk_index)
        .ok_or_else(|| "IMAGE chunk index out of range".to_string())?;
    let image_ref = chunk
        .image()
        .map_err(|err| format!("failed to read IMAGE chunk: {err:?}"))?
        .ok_or_else(|| "selected chunk is not an IMAGE".to_string())?;
    let surface = image_ref.surface();
    let tex = Texture::from_mirx_image_owned(image_ref, MirxTextureOptions::default())
        .map_err(|err| format!("failed to decode IMAGE payload: {err:?}"))?;
    let primary = format!("{}×{}", surface.width(), surface.height());
    let fmt = format!("{:?}", tex.sample_format());
    let size = format_bytes(chunk.payload().len());
    let meta = format!("IMAGE · {primary} · {fmt} · {size}");
    Ok(DecodedImageAsset {
        tex,
        primary,
        chips: vec![fmt, size],
        meta,
    })
}

/// Optional compact metadata header used in headless `--snapshot` renders so
/// offline PNG cards remain self-describing without duplicating interactive Host HUD.
#[mirui::compose]
pub(super) fn compose_embedded_header(
    kind_badge: String,
    primary_meta: String,
    chips: Vec<String>,
) -> Entity {
    ui! {
        Column (width: Dimension::FULL, align: AlignItems::Stretch, shrink: Fixed::ZERO) {
            Row (
                width: Dimension::FULL,
                height: 30,
                padding: Padding::hv_px(12, 0),
                gap: 8,
                bg_color: CHROME,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Row (
                        padding: Padding::hv_px(6, 2),
                        border_radius: 4,
                        border_width: 1,
                        border_color: PRIMARY_BORDER,
                        bg_color: PRIMARY_BG,
                        align: AlignItems::Center
                    ) {
                        Text (kind_badge, text_color: PRIMARY_SOFT, font_size: 9)
                    }
                    Text (id: "asset_meta", primary_meta, text_color: INK, font_size: 11)
                }
                Row (gap: 6, align: AlignItems::Center) {
                    walk chips with chip {
                        Row (
                            padding: Padding::hv_px(6, 2),
                            border_radius: 4,
                            border_width: 1,
                            border_color: BORDER,
                            bg_color: ELEVATED,
                            align: AlignItems::Center
                        ) {
                            Text (chip, text_color: MUTED, font_size: 10)
                        }
                    }
                }
            }
            Row (width: Dimension::FULL, height: 1, bg_color: BORDER)
        }
    }
}

#[mirui::compose]
pub(super) fn asset_canvas_viewer_ui(
    embedded_chrome: bool,
    kind_badge: String,
    primary_meta: String,
    chips: Vec<String>,
    texture: Handle<Texture<'static>>,
    control: AssetCanvasControl,
) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: CANVAS,
            align: AlignItems::Stretch
        ) {
            if embedded_chrome {
                compose_embedded_header (kind_badge, primary_meta, chips)
            }
            AssetCanvasView (
                id: "asset_canvas",
                texture: Some(texture),
                control: Some(control),
                width: Dimension::FULL,
                grow: Fixed::ONE
            )
        }
    }
}

fn build_image_viewer_app(
    decoded: DecodedImageAsset,
    params: &AssetBuildParams<'_>,
    fonts: FontManager,
    flushed: GuestFlushDamage,
) -> GuestApp {
    let handle = Handle::new(decoded.tex);
    {
        let mut st = params.control.borrow_mut();
        st.asset_size = Some((handle.width(), handle.height()));
        st.asset_extent = Some((f32::from(handle.width()), f32::from(handle.height())));
        st.active_texture = Some(handle.clone());
        st.frame_status = None;
    }
    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        fonts,
        flushed,
    );
    app.with_widget(canvas::asset_canvas_view::view());
    app.add_plugin(AssetCanvasPlugin::new(Rc::clone(&params.control)));

    let root = app.spawn_root().id();
    app.compose(
        root,
        asset_canvas_viewer_ui(
            params.embedded_chrome,
            "IMAGE".to_string(),
            decoded.primary.clone(),
            decoded.chips.clone(),
            handle,
            Rc::clone(&params.control),
        ),
    );
    app.step();
    app
}
