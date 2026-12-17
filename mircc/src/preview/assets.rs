//! Pure-asset `.mirx` viewers (`IMAGE`, `FRAMES`, `VECTOR`, `FONT`) and
//! composite-package asset enumerator, rendered inside a Guest `App<FramebufSurface>`
//! so headless `--snapshot` and interactive desktop windows share one exact pipeline.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::cache::Handle;
use mirui::core::resource::SharedBytes;
use mirui::ecs::{Entity, MonoClock};
use mirui::prelude::*;
use mirui::render::command::DrawCommand;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::mirx_frames::{MirxFramesPlan, MirxFramesStorage};
use mirui::render::scene::resolver::SliceResolver;
use mirui::render::scene::{Scene, SceneOp};
use mirui::render::texture::{
    AlignedBytes, ColorFormat, MirxTextureOptions, SharedTexturePixels, Texture,
};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{Color, Dimension, Fixed, PhysicalRect, Rect, Transform};
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding};
use mirui::ui::widgets::{Image, ImageSource, Text};
use mirx::frames::{FrameCursor, FrameGroupSlot, OwnedFramesPlaybackPlan};
use mirx::image::BufferRequirements;
use mirx::reader::PayloadLimits;

use super::config::{AssetKind, PreviewTheme};

/// Descriptor for one previewable asset chunk inside a `.mirx` container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    pub index: usize,
    pub kind: AssetKind,
    pub name: String,
    pub detail: String,
    pub byte_len: usize,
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
                "{}x{} flat {:?}",
                flat.width(),
                flat.height(),
                flat.format()
            ),
            byte_len: bytes.len(),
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
            let detail = match chunk.image() {
                Ok(Some(img)) => {
                    let s = img.surface();
                    format!("{}×{}", s.width(), s.height())
                }
                _ => "image".to_string(),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Image,
                name,
                detail,
                byte_len: chunk.payload().len(),
            });
        } else if ct == mirx::ChunkType::FRAMES {
            let name = bundled_names
                .get(&chunk_idx)
                .cloned()
                .unwrap_or_else(|| format!("frames_{frames_i}"));
            frames_i += 1;
            let detail = match chunk.frames(&PayloadLimits::HOST) {
                Ok(Some(frames)) => {
                    let s = frames.surface();
                    let seq = frames.sequence();
                    format!(
                        "{}×{} · {} frames",
                        s.width(),
                        s.height(),
                        seq.frame_count()
                    )
                }
                _ => "frames".to_string(),
            };
            entries.push(AssetEntry {
                index: chunk_idx,
                kind: AssetKind::Frames,
                name,
                detail,
                byte_len: chunk.payload().len(),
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

pub(crate) fn new_guest_surface(
    width: u16,
    height: u16,
    format: ColorFormat,
    flushed: Rc<Cell<bool>>,
) -> FramebufSurface<GuestFlushCb> {
    FramebufSurface::with_format(
        width.max(1),
        height.max(1),
        format,
        Box::new(move |_: &[u8], _: PhysicalRect| {
            flushed.set(true);
        }),
    )
}

/// Build a Guest `App<FramebufSurface>` that previews the selected `.mirx` asset.
#[allow(clippy::too_many_arguments)]
pub fn build_asset_app(
    mirx_bytes: &[u8],
    entry: &AssetEntry,
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    ui_fonts: FontManager,
    flushed: Rc<Cell<bool>>,
) -> Result<(GuestApp, String), String> {
    let reader = mirx::Reader::open(mirx_bytes).map_err(|err| format!("invalid MIRX: {err:?}"))?;

    match entry.kind {
        AssetKind::Image => {
            let decoded = decode_image_asset(&reader, mirx_bytes, entry.index)?;
            let app = build_image_viewer_app(
                decoded.tex,
                "IMAGE",
                &decoded.primary,
                decoded.chips,
                width,
                height,
                format,
                theme,
                ui_fonts,
                flushed,
            );
            Ok((app, decoded.meta))
        }
        AssetKind::Frames => {
            let chunk = reader
                .chunks()
                .nth(entry.index)
                .ok_or_else(|| "FRAMES chunk index out of range".to_string())?;
            build_frames_viewer_app(
                chunk.payload(),
                width,
                height,
                format,
                theme,
                ui_fonts,
                flushed,
            )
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
            let app = build_vector_viewer_app(
                scene, ops_count, byte_len, width, height, format, theme, ui_fonts, flushed,
            );
            Ok((app, meta))
        }
        AssetKind::Font => {
            let chunk = reader
                .chunks()
                .nth(entry.index)
                .ok_or_else(|| "FONT chunk index out of range".to_string())?;
            build_font_viewer_app(
                chunk.payload(),
                width,
                height,
                format,
                theme,
                ui_fonts,
                flushed,
            )
        }
    }
}

fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn new_guest_app(
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    fonts: FontManager,
    flushed: Rc<Cell<bool>>,
) -> GuestApp {
    let surface = new_guest_surface(width, height, format, flushed);
    let mut app = App::builder(surface)
        .with_fonts(fonts)
        .with_config(AppConfig::default().with_offscreen_pool_budget(2 * 1024 * 1024))
        .build();
    app.with_default_systems();
    app.add_resource(MonoClock::manual(0));
    match theme {
        PreviewTheme::Light => {
            let _ = app.set_theme(mirui::ui::theme::Theme::light());
        }
        PreviewTheme::Dark => {
            let _ = app.set_theme(super::hud::studio_theme());
        }
    }
    app
}

struct DecodedImageAsset {
    tex: Texture<'static>,
    primary: String,
    chips: Vec<String>,
    meta: String,
}

fn decode_image_asset(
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
    let fmt = format!("{:?}", tex.format());
    let size = format_bytes(chunk.payload().len());
    let meta = format!("IMAGE · {primary} · {fmt} · {size}");
    Ok(DecodedImageAsset {
        tex,
        primary,
        chips: vec![fmt, size],
        meta,
    })
}

#[mirui::component]
struct CheckerBackdrop {
    #[property]
    light_cell: Color,
    #[property]
    dark_cell: Color,
}

impl Default for CheckerBackdrop {
    fn default() -> Self {
        Self {
            light_cell: Color::rgb(34, 38, 46),
            dark_cell: Color::rgb(26, 30, 38),
        }
    }
}

#[mirui::view(component = CheckerBackdrop, name = "CheckerBackdrop", priority = 20)]
fn checker_backdrop_view(state: component!(), paint: paint!()) {
    let rect = paint.rect();
    let cell = 12i32;
    let x0 = rect.x.to_int();
    let y0 = rect.y.to_int();
    let w = rect.w.to_int().max(0);
    let h = rect.h.to_int().max(0);
    let cols = (w + cell - 1) / cell;
    let rows = (h + cell - 1) / cell;
    for row in 0..rows {
        let py = y0 + row * cell;
        let ch = (y0 + h - py).min(cell);
        for col in 0..cols {
            let px = x0 + col * cell;
            let cw = (x0 + w - px).min(cell);
            let color = if (row + col) % 2 == 0 {
                state.light_cell
            } else {
                state.dark_cell
            };
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(px, py, cw, ch),
                transform: paint.transform(),
                quad: paint.quad(),
                color,
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
    }
}

#[mirui::compose]
fn image_viewer_ui(
    kind_badge: String,
    primary_meta: String,
    chips: Vec<String>,
    src: ImageSource,
    palette: ViewerPalette,
) -> Entity {
    let chip_bg = palette.chip_bg;
    let chip_border = palette.border;
    let chip_fg = palette.muted;
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: palette.canvas_bg,
            align: AlignItems::Stretch
        ) {
            Row (
                width: Dimension::FULL,
                height: 32,
                padding: Padding::hv_px(12, 0),
                gap: 8,
                bg_color: palette.header_bg,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Row (
                        padding: Padding::hv_px(6, 2),
                        border_radius: 4,
                        border_width: 1,
                        border_color: palette.badge_border,
                        bg_color: palette.badge_bg,
                        align: AlignItems::Center
                    ) {
                        Text (kind_badge, text_color: palette.badge_fg, font_size: 9)
                    }
                    Text (id: "asset_meta", primary_meta, text_color: palette.fg, font_size: 11)
                }
                Row (gap: 6, align: AlignItems::Center) {
                    walk chips with chip {
                        Row (
                            padding: Padding::hv_px(6, 2),
                            border_radius: 4,
                            border_width: 1,
                            border_color: chip_border,
                            bg_color: chip_bg,
                            align: AlignItems::Center
                        ) {
                            Text (chip, text_color: chip_fg, font_size: 10)
                        }
                    }
                }
            }
            Row (
                width: Dimension::FULL,
                height: 1,
                bg_color: palette.border
            )
            CheckerBackdrop (
                light_cell: palette.light_cell,
                dark_cell: palette.dark_cell,
                width: Dimension::FULL,
                grow: Fixed::ONE,
                padding: Padding::all(16),
                direction: FlexDirection::Column,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                Image (
                    id: "asset_image",
                    src: src,
                    width: Dimension::FULL,
                    height: Dimension::FULL
                )
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_image_viewer_app(
    tex: Texture<'static>,
    kind_badge: &str,
    primary_meta: &str,
    chips: Vec<String>,
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    fonts: FontManager,
    flushed: Rc<Cell<bool>>,
) -> GuestApp {
    let mut app = new_guest_app(width, height, format, theme, fonts, flushed);
    app.with_widget(checker_backdrop_view::view());

    let palette = viewer_palette(theme);
    let src = ImageSource::Handle(Handle::new(tex));
    let root = app.spawn_root().id();
    app.compose(
        root,
        image_viewer_ui(
            kind_badge.to_string(),
            primary_meta.to_string(),
            chips,
            src,
            palette,
        ),
    );
    app.step();
    app
}

struct FramesPlaybackState {
    plan: OwnedFramesPlaybackPlan<SharedBytes>,
    groups: Vec<FrameGroupSlot>,
    canvas: SharedTexturePixels,
    workspace: AlignedBytes,
    backup: AlignedBytes,
    cursor: FrameCursor,
    timescale_hz: u32,
    cycle_ticks: u64,
    frame_count: u32,
    last_ns: u64,
    elapsed_scaled: u128,
    current_frame: u32,
    image_entity: Option<Entity>,
    meta_entity: Option<Entity>,
    dims_label: String,
}

fn alloc_aligned(req: BufferRequirements) -> Result<AlignedBytes, String> {
    AlignedBytes::zeroed(req.byte_len(), req.base_alignment().get() as usize)
        .ok_or_else(|| "failed to allocate aligned playback buffer".to_string())
}

#[mirui::system(order = Animation)]
fn frames_playback_system(
    clock: res!(MonoClock),
    playback: res!(mut FramesPlaybackState),
    texts: query!(mut Text),
    images: query!(mut Image),
) {
    let now_ns = clock.now_ns();
    let dt_ns = now_ns.saturating_sub(playback.last_ns);
    playback.last_ns = now_ns;
    if dt_ns == 0 || playback.frame_count <= 1 || playback.cycle_ticks == 0 {
        return;
    }

    let delta_ticks = (u128::from(dt_ns) * u128::from(playback.timescale_hz)) / 1_000_000_000u128;
    if delta_ticks == 0 {
        return;
    }
    playback.elapsed_scaled = playback.elapsed_scaled.saturating_add(delta_ticks);
    let within_cycle = (playback.elapsed_scaled % u128::from(playback.cycle_ticks)) as u64;

    let pb = &mut *playback;
    let canvas = pb.canvas.clone();
    let updated_target: Option<u32> = canvas
        .update(|canvas_bytes| {
            let mut session = pb
                .plan
                .bind(
                    &mut pb.groups,
                    canvas_bytes,
                    pb.workspace.as_mut_slice(),
                    pb.backup.as_mut_slice(),
                    &pb.cursor,
                )
                .ok()?;
            let pos = session.frames().timeline().locate(within_cycle)?;
            let target = pos.frame();
            if target == pb.current_frame {
                return None;
            }
            session.present(target).ok()?;
            pb.cursor = session.cursor();
            pb.current_frame = target;
            Some(target)
        })
        .flatten();

    if let Some(target) = updated_target {
        if let Some(meta_ent) = playback.meta_entity
            && let Some(text) = texts.get(meta_ent)
        {
            text.set_content(format!(
                "Frame {}/{} · {}",
                target + 1,
                playback.frame_count,
                playback.dims_label
            ));
        }
        if let Some(img_ent) = playback.image_entity
            && let Some(image) = images.get(img_ent)
        {
            let _ = &mut *image;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_frames_viewer_app(
    payload: &[u8],
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    fonts: FontManager,
    flushed: Rc<Cell<bool>>,
) -> Result<(GuestApp, String), String> {
    let shared: SharedBytes = Rc::<[u8]>::from(payload).into();
    let owned_for_retain = shared.clone();
    let frames = mirx::frames::FramesView::open(&shared, &PayloadLimits::HOST)
        .map_err(|err| format!("failed to open FRAMES payload: {err:?}"))?;

    let group_len = frames.group_workspace_len();
    let mut planning_groups: Vec<Option<mirx::image::UnitGroup<'_>>> = vec![None; group_len];
    let plan = MirxFramesPlan::from_frames_view(
        frames,
        MirxTextureOptions::default(),
        &mut planning_groups,
    )
    .map_err(|err| format!("failed to plan FRAMES playback: {err:?}"))?;

    let meta_tex = plan.meta();
    let timeline = plan.timeline();
    let frame_count = timeline.frame_count();
    let timescale_hz = timeline.timescale_hz();
    let cycle_ticks = timeline.cycle_duration_ticks().max(1);
    let fps = (f64::from(frame_count) * f64::from(timescale_hz)) / (cycle_ticks as f64);

    let mut canvas_bytes = alloc_aligned(plan.canvas_requirements())?;
    let mut workspace = alloc_aligned(plan.workspace_requirements())?;
    let mut backup = alloc_aligned(plan.backup_requirements())?;
    let mut session = plan
        .bind(MirxFramesStorage {
            groups: &mut planning_groups,
            canvas: canvas_bytes.as_mut_slice(),
            workspace: workspace.as_mut_slice(),
            backup: backup.as_mut_slice(),
        })
        .map_err(|err| format!("failed to bind FRAMES session: {err:?}"))?;
    session
        .present(0)
        .map_err(|err| format!("failed to decode frame 0: {err:?}"))?;
    let cursor = session.cursor();
    drop(planning_groups);

    let group_slots = plan.group_workspace_len();
    let owned_plan = plan
        .retain(owned_for_retain)
        .map_err(|err| format!("failed to retain owned FRAMES plan: {err:?}"))?;
    let groups = vec![FrameGroupSlot::default(); group_slots];
    let canvas = SharedTexturePixels::new(canvas_bytes);
    let tex = Texture::from_shared_pixels(
        canvas.clone(),
        meta_tex.width,
        meta_tex.height,
        meta_tex.format,
    )
    .map_err(|err| format!("failed to wrap FRAMES texture: {err:?}"))?;

    let dims_label = format!("{}×{}", meta_tex.width, meta_tex.height);
    let fps_chip = format!("{fps:.1} fps");
    let size_chip = format_bytes(payload.len());
    let primary_meta = format!("Frame 1/{frame_count} · {dims_label}");
    let meta = format!("FRAMES · 1/{frame_count} · {dims_label} · {fps_chip}");

    let mut app = new_guest_app(width, height, format, theme, fonts, flushed);
    app.with_widget(checker_backdrop_view::view());

    let palette = viewer_palette(theme);
    let root = app.spawn_root().id();
    app.compose(
        root,
        image_viewer_ui(
            "FRAMES".to_string(),
            primary_meta,
            vec![fps_chip, size_chip],
            ImageSource::Handle(Handle::new(tex)),
            palette,
        ),
    );
    let image_entity = app.find_by_id("asset_image");
    let meta_entity = app.find_by_id("asset_meta");

    app.add_resource(FramesPlaybackState {
        plan: owned_plan,
        groups,
        canvas,
        workspace,
        backup,
        cursor,
        timescale_hz,
        cycle_ticks,
        frame_count,
        last_ns: 0,
        elapsed_scaled: 0,
        current_frame: 0,
        image_entity,
        meta_entity,
        dims_label,
    });
    app.add_system(frames_playback_system::system());

    app.step();
    Ok((app, meta))
}

#[mirui::component]
#[derive(Default)]
struct VectorStage {
    #[property]
    scene: RefCell<Scene>,
    #[property]
    bounds: (f32, f32, f32, f32),
}

fn estimate_scene_bounds(scene: &Scene) -> (f32, f32, f32, f32) {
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

#[mirui::view(component = VectorStage, name = "VectorStage", priority = 60)]
fn vector_stage_view(state: component!(), paint: paint!()) {
    let rect = paint.rect();
    let (bx, by, bw, bh) = state.bounds;
    let pad = 24.0f32;
    let avail_w = (rect.w.to_f32() - pad * 2.0).max(8.0);
    let avail_h = (rect.h.to_f32() - pad * 2.0).max(8.0);
    let scale = (avail_w / bw).min(avail_h / bh).clamp(0.25, 16.0);
    let cx = rect.x.to_f32() + rect.w.to_f32() * 0.5;
    let cy = rect.y.to_f32() + rect.h.to_f32() * 0.5;
    let tx = cx - (bx + bw * 0.5) * scale;
    let ty = cy - (by + bh * 0.5) * scale;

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
    primary_meta: String,
    chips: Vec<String>,
    scene: Scene,
    bounds: (f32, f32, f32, f32),
    palette: ViewerPalette,
) -> Entity {
    let chip_bg = palette.chip_bg;
    let chip_border = palette.border;
    let chip_fg = palette.muted;
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: palette.canvas_bg,
            align: AlignItems::Stretch
        ) {
            Row (
                width: Dimension::FULL,
                height: 32,
                padding: Padding::hv_px(12, 0),
                gap: 8,
                bg_color: palette.header_bg,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Row (
                        padding: Padding::hv_px(6, 2),
                        border_radius: 4,
                        border_width: 1,
                        border_color: palette.badge_border,
                        bg_color: palette.badge_bg,
                        align: AlignItems::Center
                    ) {
                        Text ("VECTOR", text_color: palette.badge_fg, font_size: 9)
                    }
                    Text (primary_meta, text_color: palette.fg, font_size: 11)
                }
                Row (gap: 6, align: AlignItems::Center) {
                    walk chips with chip {
                        Row (
                            padding: Padding::hv_px(6, 2),
                            border_radius: 4,
                            border_width: 1,
                            border_color: chip_border,
                            bg_color: chip_bg,
                            align: AlignItems::Center
                        ) {
                            Text (chip, text_color: chip_fg, font_size: 10)
                        }
                    }
                }
            }
            Row (
                width: Dimension::FULL,
                height: 1,
                bg_color: palette.border
            )
            CheckerBackdrop (
                light_cell: palette.light_cell,
                dark_cell: palette.dark_cell,
                width: Dimension::FULL,
                grow: Fixed::ONE,
                align: AlignItems::Stretch
            ) {
                VectorStage (
                    scene: RefCell::new(scene),
                    bounds: bounds,
                    width: Dimension::FULL,
                    height: Dimension::FULL
                )
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_vector_viewer_app(
    scene: Scene,
    ops_count: usize,
    byte_len: usize,
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    fonts: FontManager,
    flushed: Rc<Cell<bool>>,
) -> GuestApp {
    let bounds = estimate_scene_bounds(&scene);
    let mut app = new_guest_app(width, height, format, theme, fonts, flushed);
    app.with_widget(checker_backdrop_view::view());
    app.with_widget(vector_stage_view::view());

    let palette = viewer_palette(theme);
    let primary = format!("{ops_count} ops");
    let chips = vec![
        format!("bounds {:.0}×{:.0}", bounds.2, bounds.3),
        format_bytes(byte_len),
    ];
    let root = app.spawn_root().id();
    app.compose(
        root,
        vector_viewer_ui(primary, chips, scene, bounds, palette),
    );
    app.step();
    app
}

fn collect_font_sample_chars(face: mirx::font::FontView<'_>, limit: usize) -> Vec<char> {
    let cmap = face.cmap();
    let mut chars = Vec::with_capacity(cmap.len().min(limit));
    for idx in 0..cmap.len() {
        if chars.len() >= limit {
            break;
        }
        if let Some(entry) = cmap.get(idx) {
            let ch = entry.scalar();
            if !ch.is_control() && !ch.is_whitespace() {
                chars.push(ch);
            }
        }
    }
    chars
}

#[mirui::compose]
#[allow(clippy::too_many_arguments)]
fn font_viewer_ui(
    primary_meta: String,
    size_chip: String,
    pangram: String,
    grid_count_chip: String,
    grid_lines: Vec<String>,
    preview_token: FontToken,
    palette: ViewerPalette,
) -> Entity {
    let p1 = pangram.clone();
    let p2 = pangram.clone();
    let p3 = pangram;
    let t1 = preview_token.clone();
    let t2 = preview_token.clone();
    let t3 = preview_token.clone();
    let fg = palette.fg;
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: palette.canvas_bg,
            align: AlignItems::Stretch
        ) {
            Row (
                width: Dimension::FULL,
                height: 32,
                padding: Padding::hv_px(12, 0),
                gap: 8,
                bg_color: palette.header_bg,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Row (
                        padding: Padding::hv_px(6, 2),
                        border_radius: 4,
                        border_width: 1,
                        border_color: palette.badge_border,
                        bg_color: palette.badge_bg,
                        align: AlignItems::Center
                    ) {
                        Text ("FONT", text_color: palette.badge_fg, font_size: 9)
                    }
                    Text (primary_meta, text_color: palette.fg, font_size: 11)
                }
                Row (
                    padding: Padding::hv_px(6, 2),
                    border_radius: 4,
                    border_width: 1,
                    border_color: palette.border,
                    bg_color: palette.chip_bg,
                    align: AlignItems::Center
                ) {
                    Text (size_chip, text_color: palette.muted, font_size: 10)
                }
            }
            Row (
                width: Dimension::FULL,
                height: 1,
                bg_color: palette.border
            )
            Column (
                width: Dimension::FULL,
                grow: Fixed::ONE,
                padding: Padding::all(12),
                gap: 10,
                align: AlignItems::Stretch
            ) {
                Column (
                    width: Dimension::FULL,
                    padding: Padding::hv_px(12, 10),
                    gap: 8,
                    border_radius: 8,
                    border_width: 1,
                    border_color: palette.border,
                    bg_color: palette.card_bg,
                    align: AlignItems::Stretch
                ) {
                    Text ("SPECIMEN", text_color: palette.muted, font_size: 9)
                    Row (gap: 10, align: AlignItems::Center) {
                        Row (
                            width: 34,
                            padding: Padding::hv_px(4, 2),
                            border_radius: 4,
                            bg_color: palette.chip_bg,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center
                        ) {
                            Text ("22px", text_color: palette.muted, font_size: 9)
                        }
                        Text (p1, text_color: palette.fg, font_size: 22, font: t1)
                    }
                    Row (gap: 10, align: AlignItems::Center) {
                        Row (
                            width: 34,
                            padding: Padding::hv_px(4, 2),
                            border_radius: 4,
                            bg_color: palette.chip_bg,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center
                        ) {
                            Text ("16px", text_color: palette.muted, font_size: 9)
                        }
                        Text (p2, text_color: palette.fg, font_size: 16, font: t2)
                    }
                    Row (gap: 10, align: AlignItems::Center) {
                        Row (
                            width: 34,
                            padding: Padding::hv_px(4, 2),
                            border_radius: 4,
                            bg_color: palette.chip_bg,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center
                        ) {
                            Text ("12px", text_color: palette.muted, font_size: 9)
                        }
                        Text (p3, text_color: palette.fg, font_size: 12, font: t3)
                    }
                }
                Column (
                    width: Dimension::FULL,
                    grow: Fixed::ONE,
                    padding: Padding::hv_px(12, 10),
                    gap: 6,
                    border_radius: 8,
                    border_width: 1,
                    border_color: palette.border,
                    bg_color: palette.card_bg,
                    align: AlignItems::Stretch
                ) {
                    Row (
                        width: Dimension::FULL,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween
                    ) {
                        Text ("GLYPH MAP", text_color: palette.muted, font_size: 9)
                        Text (grid_count_chip, text_color: palette.muted, font_size: 9)
                    }
                    walk grid_lines with line {
                        Text (line, text_color: fg, font_size: 13, font: preview_token.clone())
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_font_viewer_app(
    payload: &[u8],
    width: u16,
    height: u16,
    format: ColorFormat,
    theme: PreviewTheme,
    ui_fonts: FontManager,
    flushed: Rc<Cell<bool>>,
) -> Result<(GuestApp, String), String> {
    let shared: SharedBytes = Rc::<[u8]>::from(payload).into();
    let face = mirx::font::FontView::open(&shared, &PayloadLimits::HOST)
        .map_err(|err| format!("failed to open FONT payload: {err:?}"))?;
    let glyph_count = face.cmap().len();
    let chars_per_row = (usize::from(width).saturating_sub(68) / 18).clamp(14, 28);
    let max_rows = (usize::from(height).saturating_sub(204) / 22).clamp(3, 8);
    let sample_limit = (chars_per_row * max_rows).min(glyph_count);
    let sample_chars = collect_font_sample_chars(face, sample_limit);

    let preview_font =
        Font::from_mirx_payload_owned("PreviewFont", 16, shared, &PayloadLimits::HOST)
            .map_err(|err| format!("failed to decode FONT payload: {err:?}"))?;
    let preview_token = FontToken::Custom(Cow::Borrowed("preview_font"));
    ui_fonts.add_static(preview_token.clone(), preview_font);

    let size_chip = format_bytes(payload.len());
    let primary_meta = format!("{glyph_count} glyphs");
    let meta = format!("FONT · {primary_meta} · {size_chip}");
    let mut app = new_guest_app(width, height, format, theme, ui_fonts, flushed);

    let palette = viewer_palette(theme);
    let pangram = if sample_chars.iter().any(|c| c.is_ascii_alphabetic()) {
        "AaBbCc 0123456789 — The quick brown fox".to_string()
    } else {
        sample_chars.iter().take(24).collect()
    };
    let grid_count_chip = if sample_chars.len() >= glyph_count {
        format!("All {glyph_count} glyphs")
    } else {
        format!("{} of {glyph_count} shown", sample_chars.len())
    };
    let grid_lines: Vec<String> = sample_chars
        .chunks(chars_per_row)
        .map(|chunk| chunk.iter().map(|c| format!("{c} ")).collect())
        .collect();

    let root = app.spawn_root().id();
    app.compose(
        root,
        font_viewer_ui(
            primary_meta,
            size_chip,
            pangram,
            grid_count_chip,
            grid_lines,
            preview_token,
            palette,
        ),
    );
    app.step();
    Ok((app, meta))
}

#[derive(Clone, Copy)]
struct ViewerPalette {
    canvas_bg: Color,
    header_bg: Color,
    border: Color,
    card_bg: Color,
    chip_bg: Color,
    badge_bg: Color,
    badge_border: Color,
    badge_fg: Color,
    fg: Color,
    muted: Color,
    light_cell: Color,
    dark_cell: Color,
}

fn viewer_palette(theme: PreviewTheme) -> ViewerPalette {
    match theme {
        PreviewTheme::Dark => ViewerPalette {
            canvas_bg: Color::rgb(17, 18, 22),
            header_bg: Color::rgb(22, 24, 30),
            border: Color::rgb(42, 46, 58),
            card_bg: Color::rgb(24, 27, 34),
            chip_bg: Color::rgb(31, 35, 45),
            badge_bg: Color::rgb(36, 44, 78),
            badge_border: Color::rgb(72, 88, 158),
            badge_fg: Color::rgb(176, 190, 255),
            fg: Color::rgb(236, 238, 244),
            muted: Color::rgb(148, 156, 172),
            light_cell: Color::rgb(32, 35, 44),
            dark_cell: Color::rgb(24, 27, 34),
        },
        PreviewTheme::Light => ViewerPalette {
            canvas_bg: Color::rgb(244, 246, 250),
            header_bg: Color::rgb(252, 253, 255),
            border: Color::rgb(218, 224, 234),
            card_bg: Color::rgb(255, 255, 255),
            chip_bg: Color::rgb(238, 241, 247),
            badge_bg: Color::rgb(234, 238, 255),
            badge_border: Color::rgb(184, 196, 246),
            badge_fg: Color::rgb(68, 86, 204),
            fg: Color::rgb(24, 28, 36),
            muted: Color::rgb(100, 108, 124),
            light_cell: Color::rgb(238, 241, 246),
            dark_cell: Color::rgb(222, 226, 234),
        },
    }
}
