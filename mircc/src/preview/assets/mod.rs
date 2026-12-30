//! Modular pure-asset `.mirx` studio viewers (`IMAGE`, `FRAMES`, `VECTOR`,
//! `FONT`, and multi-asset Contact Sheet overview), rendered inside a Guest
//! `App<FramebufSurface>` so headless `--snapshot` and interactive desktop
//! windows share one exact pipeline.

mod canvas;
mod font;
mod frames;
pub mod inspect;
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
use mirui::render::mirx::MirxDecodeOptions;
use mirui::render::scene::Scene;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Dimension, Fixed, PhysicalRect, Rect};
use mirui::ui::layout::{AlignItems, JustifyContent, Padding, Position};
use mirui::ui::widgets::ImageSource;
use mirx::reader::PayloadLimits;

use super::config::{AssetKind, PreviewTheme};
use super::hud::style::{
    BORDER, CANVAS, CHROME, ELEVATED, INFO, INK, MUTED, PRIMARY, PRIMARY_BG, PRIMARY_BORDER,
    PRIMARY_SOFT,
};

pub(crate) use canvas::{
    AssetCanvasHost, AssetCanvasModel, AssetLoupeImage, AssetSpriteView, asset_canvas_sync_system,
    compose_asset_backdrop,
};
pub use inspect::{
    ContainerChunkInfo, ExtensionInspector, ExtensionSummary, SpriteStackInspector,
    default_extension_inspectors, inspect_mirx_chunks, inspect_mirx_chunks_with, open_host_mirx,
};

/// Descriptor for one previewable asset or metadata/extension chunk inside a `.mirx` container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    pub index: usize,
    pub kind: AssetKind,
    pub type_label: String,
    pub critical: bool,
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
    Fit,
    Fixed(f32),
}

const ZOOM_STEPS: &[f32] = &[
    0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0,
];

impl AssetZoom {
    pub fn zoom_in(self, current_eff: f32) -> Self {
        let base = match self {
            Self::Fit => current_eff.max(0.25),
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
            Self::Fit => current_eff.max(0.25),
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
            Self::Fit => format!("Fit {}", fmt_scale(eff.max(0.1))),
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
    pub(crate) frame_rev: u64,
    pub(crate) active_texture: Option<Handle<Texture<'static>>>,
}

impl Default for AssetCanvasState {
    fn default() -> Self {
        Self {
            backdrop: AssetBackdrop::Checker,
            pixel_grid: false,
            zoom: AssetZoom::Fit,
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
            frame_rev: 0,
            active_texture: None,
        }
    }
}

impl AssetCanvasState {
    pub(crate) fn reset_view(&mut self) {
        self.zoom = AssetZoom::Fit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }

    pub(crate) fn reset_for_new_asset(&mut self) {
        self.zoom = AssetZoom::Fit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.asset_extent = None;
        self.hovered_pixel = None;
        self.dragging = false;
        self.pending_frame_step = 0;
        self.frame_status = None;
        self.frame_rev = 0;
        self.active_texture = None;
    }

    pub(crate) fn set_zoom(&mut self, zoom: AssetZoom) {
        self.zoom = zoom;
        if matches!(zoom, AssetZoom::Fit) {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
    }

    pub(crate) fn zoom_in(&mut self) {
        self.zoom = self.zoom.zoom_in(self.effective_scale);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.zoom = self.zoom.zoom_out(self.effective_scale);
    }

    pub(crate) fn toggle_fit_or_actual(&mut self) {
        match self.zoom {
            AssetZoom::Fit => {
                self.zoom = AssetZoom::Fixed(1.0);
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
            AssetZoom::Fixed(_) => {
                self.zoom = AssetZoom::Fit;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
        }
    }

    pub(crate) fn cycle_backdrop(&mut self) {
        self.backdrop = self.backdrop.next();
    }

    pub(crate) fn set_backdrop(&mut self, backdrop: AssetBackdrop) {
        self.backdrop = backdrop;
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

/// Enumerate all inspectable chunks (`IMAGE`, `FRAMES`, `VECTOR`, `FONT`,
/// `META`, `PALETTE`, and custom/extension chunks) in a `.mirx` container.
///
/// Uses host payload limits and allows unrecognized `CRITICAL` chunks so large
/// host assets and custom extensions always open cleanly.
pub fn list_mirx_assets(bytes: &[u8]) -> Result<Vec<AssetEntry>, String> {
    let reader = open_host_mirx(bytes)?;
    if let Some(flat) = reader.flat_image() {
        return Ok(vec![AssetEntry {
            index: 0,
            kind: AssetKind::Image,
            type_label: mirx::ChunkType::IMAGE.to_string(),
            critical: true,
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

    let inspectors = default_extension_inspectors();
    let mut entries = Vec::new();
    let bundled_names = read_bundled_asset_names(&reader);
    let mut img_i = 0usize;
    let mut frames_i = 0usize;
    let mut vec_i = 0usize;
    let mut font_i = 0usize;
    let mut meta_i = 0usize;
    let mut ext_i = 0usize;

    for (chunk_idx, chunk) in reader.chunks().enumerate() {
        let ct = chunk.chunk_type();
        let type_label = ct.to_string();
        let critical = chunk.flags().is_critical();
        if ct == mirx::ChunkType::MODULE {
            continue;
        }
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
                type_label,
                critical,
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
                type_label,
                critical,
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
            let detail = match Scene::decode_with(chunk.payload(), &PayloadLimits::HOST) {
                Ok(scene) => format!("{} ops", scene.ops.len()),
                Err(_) => "vector".to_string(),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Vector,
                type_label,
                critical,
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
                type_label,
                critical,
                name,
                detail,
                byte_len: chunk.payload().len(),
                width: None,
                height: None,
                frame_count: None,
            });
        } else if ct == mirx::ChunkType::META {
            let name = bundled_names
                .get(&chunk_idx)
                .cloned()
                .unwrap_or_else(|| format!("meta_{meta_i}"));
            meta_i += 1;
            let count = inspect::decode_meta_entries(chunk).len();
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Meta,
                type_label,
                critical,
                name,
                detail: format!("{count} entries"),
                byte_len: chunk.payload().len(),
                width: None,
                height: None,
                frame_count: None,
            });
        } else {
            let ext_summary = inspectors
                .iter()
                .find_map(|insp| insp.inspect(chunk, &reader));
            let name = bundled_names.get(&chunk_idx).cloned().unwrap_or_else(|| {
                if let Some(ext) = &ext_summary {
                    format!("{}_{ext_i}", ext.badge.to_ascii_lowercase())
                } else {
                    format!("{}_{ext_i}", type_label.to_ascii_lowercase())
                }
            });
            ext_i += 1;
            let mut detail = if ct == mirx::ChunkType::PALETTE {
                match chunk.palette(&PayloadLimits::HOST) {
                    Ok(Some(pal)) => format!("{} colors", pal.len()),
                    _ => "palette".to_string(),
                }
            } else if let Some(ext) = &ext_summary {
                ext.summary.clone()
            } else {
                format!("{type_label} extension")
            };
            if critical {
                detail.push_str(" · CRITICAL");
            }
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Extension,
                type_label: ext_summary.map_or(type_label, |e| e.badge),
                critical,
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
    logical_width: u16,
    logical_height: u16,
    format: ColorFormat,
    physical: super::config::PhysicalDisplaySpec,
    flushed: GuestFlushDamage,
) -> FramebufSurface<GuestFlushCb> {
    let flush: GuestFlushCb = Box::new(move |_: &[u8], rect: PhysicalRect| {
        flushed.set(flushed.get().union(rect));
    });
    let (phys_w, phys_h) = physical.physical_size(logical_width, logical_height);
    let mut builder = FramebufSurface::builder(phys_w, phys_h, flush)
        .format(format)
        .scale(physical.scale_fixed())
        .screen_radius(mirui::types::Fixed::from_int(i32::from(
            physical.screen_radius,
        )))
        .screen_insets(mirui::surface::SafeAreaInsets {
            top: mirui::types::Fixed::from_int(i32::from(physical.screen_insets[0])),
            right: mirui::types::Fixed::from_int(i32::from(physical.screen_insets[1])),
            bottom: mirui::types::Fixed::from_int(i32::from(physical.screen_insets[2])),
            left: mirui::types::Fixed::from_int(i32::from(physical.screen_insets[3])),
        });
    if let Some(safe) = physical.safe_insets {
        builder = builder.safe_area_insets(mirui::surface::SafeAreaInsets {
            top: mirui::types::Fixed::from_int(i32::from(safe[0])),
            right: mirui::types::Fixed::from_int(i32::from(safe[1])),
            bottom: mirui::types::Fixed::from_int(i32::from(safe[2])),
            left: mirui::types::Fixed::from_int(i32::from(safe[3])),
        });
    }
    builder.build()
}

/// Apply an antialiased rounded-rectangle physical glass aperture mask in place
/// on tightly-packed RGBA8888 physical pixels (`alpha = 0` outside the visible glass).
pub(crate) fn apply_physical_corner_mask_rgba(
    rgba: &mut [u8],
    phys_w: u16,
    phys_h: u16,
    physical: super::config::PhysicalDisplaySpec,
) {
    if !physical.has_physical_clip() || phys_w == 0 || phys_h == 0 {
        return;
    }
    let scale = physical.dpr_f32();
    let in_t = f32::from(physical.screen_insets[0]) * scale;
    let in_r = f32::from(physical.screen_insets[1]) * scale;
    let in_b = f32::from(physical.screen_insets[2]) * scale;
    let in_l = f32::from(physical.screen_insets[3]) * scale;
    let w = f32::from(phys_w);
    let h = f32::from(phys_h);
    let vis_w = w - in_l - in_r;
    let vis_h = h - in_t - in_b;
    if vis_w <= 0.0 || vis_h <= 0.0 {
        rgba.fill(0);
        return;
    }
    let r = (f32::from(physical.screen_radius) * scale)
        .min(vis_w * 0.5)
        .min(vis_h * 0.5);
    let cx = in_l + vis_w * 0.5;
    let cy = in_t + vis_h * 0.5;
    let half_w = vis_w * 0.5 - r;
    let half_h = vis_h * 0.5 - r;

    let stride = usize::from(phys_w) * 4;
    for y in 0..usize::from(phys_h) {
        let py = y as f32 + 0.5;
        let dy = (py - cy).abs() - half_h;
        let row = &mut rgba[y * stride..(y + 1) * stride];
        for x in 0..usize::from(phys_w) {
            let px = x as f32 + 0.5;
            let dx = (px - cx).abs() - half_w;
            let ox = dx.max(0.0);
            let oy = dy.max(0.0);
            let sd = (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) - r;
            if sd >= 0.5 {
                let off = x * 4;
                row[off] = 0;
                row[off + 1] = 0;
                row[off + 2] = 0;
                row[off + 3] = 0;
            } else if sd > -0.5 {
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                let off = x * 4;
                row[off + 3] = ((f32::from(row[off + 3]) * cov).round()).clamp(0.0, 255.0) as u8;
            }
        }
    }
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
    let reader = open_host_mirx(params.mirx_bytes)?;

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
            let scene = Scene::decode_with(chunk.payload(), &PayloadLimits::HOST)
                .map_err(|err| format!("failed to decode VECTOR scene: {err}"))?;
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
        AssetKind::Meta | AssetKind::Extension => {
            let chunk = reader
                .chunks()
                .nth(entry.index)
                .ok_or_else(|| "chunk index out of range".to_string())?;
            build_chunk_inspector_app(&reader, chunk, entry, &params, ui_fonts, flushed)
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
    let surface = new_guest_surface(
        width,
        height,
        format,
        super::config::PhysicalDisplaySpec::default(),
        flushed,
    );
    let mut app = App::builder(surface)
        .fonts(fonts)
        .config(AppConfig::default().offscreen_pool_budget(2 * 1024 * 1024))
        .build();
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
        let tex = Texture::from_image(
            mirx::image::ImageView::Raw(surface_view),
            MirxDecodeOptions::host(),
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
    let tex = Texture::from_image(image_ref, MirxDecodeOptions::host())
        .map_err(|err| format!("failed to decode IMAGE payload: {err:?}"))?;
    let primary = format!("{}×{}", surface.width(), surface.height());
    let fmt = format!("{:?}", tex.sample_format());
    let size = format_bytes(chunk.payload().len());
    let mut chips = vec![fmt.clone(), size.clone()];
    for ext_chunk in reader.chunks() {
        if let Some(ext) = SpriteStackInspector.inspect(ext_chunk, reader) {
            chips.push(format!("{} {}", ext.badge, ext.summary));
        }
    }
    let meta = format!("IMAGE · {primary} · {fmt} · {size}");
    Ok(DecodedImageAsset {
        tex,
        primary,
        chips,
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
    frame_count: Option<u32>,
    model: model!(AssetCanvasModel),
) -> Entity {
    let src_w = texture.width().max(1);
    let src_h = texture.height().max(1);
    let show_loupe_candidate = src_w <= 96 && src_h <= 96;
    let loupe_w = i32::from(src_w).max(24) + 16;
    let loupe_h = i32::from(src_h).max(24) + 16;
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
            Stack (
                id: "asset_stage",
                width: Dimension::FULL,
                grow: Fixed::ONE,
                clip_children: true
            ) {
                compose_asset_backdrop (model.clone())
                AssetSpriteView (
                    id: "asset_sprite",
                    position: Position::Absolute,
                    left: ${ model.sprite_x() },
                    top: ${ model.sprite_y() },
                    width: ${ model.sprite_w() },
                    height: ${ model.sprite_h() },
                    texture: Some(texture.clone()),
                    backdrop: ${ model.backdrop() },
                    pixel_grid: ${ model.pixel_grid() },
                    effective_scale: ${ model.effective_scale() },
                    frame_rev: ${ model.frame_rev() }
                )
                View (
                    visible: ${ model.hover_visible() },
                    position: Position::Absolute,
                    left: ${ model.hover_x() },
                    top: ${ model.hover_y() },
                    width: ${ model.hover_w() },
                    height: ${ model.hover_h() },
                    border_width: 1,
                    border_color: INFO
                )
                if show_loupe_candidate {
                    View (
                        visible: ${ model.loupe_visible() },
                        position: Position::Absolute,
                        left: ${ model.loupe_x() },
                        top: ${ model.loupe_y() },
                        width: Dimension::px(loupe_w),
                        height: Dimension::px(loupe_h),
                        bg_color: CHROME,
                        border_radius: 7,
                        border_width: 1,
                        border_color: BORDER,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        Image (
                            width: Dimension::px(i32::from(src_w)),
                            height: Dimension::px(i32::from(src_h)),
                            src: ImageSource::Handle(texture)
                        ) [
                            AssetLoupeImage,
                        ]
                    }
                }
                if frame_count.unwrap_or(0) > 1 {
                    View (
                        position: Position::Absolute,
                        left: Dimension::px(0),
                        top: ${ model.rail_y() },
                        width: Dimension::FULL,
                        height: Dimension::px(3),
                        bg_color: BORDER
                    ) {
                        View (
                            width: ${ Dimension::Percent(model.timeline_pct()) },
                            height: Dimension::px(3),
                            bg_color: PRIMARY
                        )
                    }
                }
            }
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
    let initial_snap = {
        let mut st = params.control.borrow_mut();
        st.asset_size = Some((handle.width(), handle.height()));
        st.asset_extent = Some((f32::from(handle.width()), f32::from(handle.height())));
        st.active_texture = Some(handle.clone());
        st.frame_status = None;
        st.frame_rev = 0;
        let stage_rect =
            canvas::initial_stage_rect(params.width, params.height, params.embedded_chrome);
        canvas::compute_snapshot(&mut st, stage_rect, false)
    };
    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        fonts,
        flushed,
    );
    app.with_widget(canvas::asset_backdrop_view::view());
    app.with_widget(canvas::asset_sprite_view::view());
    let model = app
        .add_model(AssetCanvasModel::from_snapshot(initial_snap))
        .finish();
    app.add_resource(AssetCanvasHost::new(
        Rc::clone(&params.control),
        model.clone(),
        params.embedded_chrome,
        false,
        initial_snap,
    ));
    app.add_system(asset_canvas_sync_system::system());

    let root = app.spawn_root().id();
    app.compose(
        root,
        asset_canvas_viewer_ui(
            params.embedded_chrome,
            "IMAGE".to_string(),
            decoded.primary.clone(),
            decoded.chips.clone(),
            handle,
            None,
            model,
        ),
    );
    app.step();
    app
}

#[mirui::compose]
fn chunk_inspector_ui(
    embedded_chrome: bool,
    badge: String,
    primary_meta: String,
    chips: Vec<String>,
    rows: Vec<(String, String)>,
) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: CANVAS,
            align: AlignItems::Stretch
        ) {
            if embedded_chrome {
                compose_embedded_header (badge, primary_meta, chips)
            }
            Scroll (
                width: Dimension::FULL,
                grow: Fixed::ONE,
                padding: Padding::all(14),
                clip_children: true
            ) {
                Column (
                    width: Dimension::FULL,
                    gap: 6,
                    align: AlignItems::Stretch
                ) {
                    walk rows with row {
                        Row (
                            width: Dimension::FULL,
                            padding: Padding::hv_px(10, 6),
                            gap: 10,
                            border_radius: 6,
                            border_width: 1,
                            border_color: BORDER,
                            bg_color: ELEVATED,
                            align: AlignItems::Center,
                            justify: JustifyContent::SpaceBetween
                        ) {
                            Text (row.0, text_color: PRIMARY_SOFT, font_size: 10)
                            Text (row.1, text_color: INK, font_size: 10)
                        }
                    }
                }
            }
        }
    }
}

fn build_chunk_inspector_app(
    reader: &mirx::Reader<'_>,
    chunk: mirx::ChunkRef<'_>,
    entry: &AssetEntry,
    params: &AssetBuildParams<'_>,
    fonts: FontManager,
    flushed: GuestFlushDamage,
) -> Result<(GuestApp, String), String> {
    {
        let mut st = params.control.borrow_mut();
        st.asset_size = None;
        st.asset_extent = None;
        st.active_texture = None;
        st.frame_status = None;
        st.frame_rev = 0;
        st.hovered_pixel = None;
    }

    let ct = chunk.chunk_type();
    let size = format_bytes(chunk.payload().len());
    let mut chips = vec![format!("0x{:04X}", ct.raw()), size.clone()];
    if chunk.flags().is_critical() {
        chips.push("CRITICAL".to_string());
    }
    let mut rows: Vec<(String, String)> = Vec::new();
    let badge;
    let primary_meta;

    if ct == mirx::ChunkType::META {
        badge = "META".to_string();
        let meta_rows = inspect::decode_meta_entries(chunk);
        primary_meta = format!("{} entries", meta_rows.len());
        rows.extend(meta_rows);
    } else if ct == mirx::ChunkType::PALETTE {
        badge = "PALETTE".to_string();
        let count = chunk
            .palette(&PayloadLimits::HOST)
            .ok()
            .flatten()
            .map_or(0, |p| p.len());
        primary_meta = format!("{count} colors");
        rows.push(("Colors".into(), format!("{count}")));
    } else {
        let inspectors = default_extension_inspectors();
        if let Some(ext) = inspectors
            .iter()
            .find_map(|insp| insp.inspect(chunk, reader))
        {
            badge = ext.badge;
            primary_meta = format!("{} · {}", ext.name, ext.summary);
            rows.extend(ext.fields);
        } else {
            badge = entry.type_label.clone();
            primary_meta = format!("Extension chunk #{}", chunk.index());
            rows.push(("Chunk Type".into(), format!("{ct} (0x{:04X})", ct.raw())));
            rows.push((
                "Flags".into(),
                if chunk.flags().is_critical() {
                    "CRITICAL".into()
                } else {
                    "NONE".into()
                },
            ));
            rows.push(("Payload".into(), format!("{} B", chunk.payload().len())));
            if !chunk.payload().is_empty() {
                rows.push((
                    "Bytes".into(),
                    inspect::format_hex_preview(chunk.payload(), 24),
                ));
            }
        }
    }

    let meta_summary = format!("{badge} · {primary_meta} · {size}");
    let mut app = new_guest_app(
        params.width,
        params.height,
        params.format,
        params.theme,
        fonts,
        flushed,
    );
    let root = app.spawn_root().id();
    app.compose(
        root,
        chunk_inspector_ui(params.embedded_chrome, badge, primary_meta, chips, rows),
    );
    app.step();
    Ok((app, meta_summary))
}
