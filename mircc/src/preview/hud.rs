//! Playground-Studio-styled reactive HUD chrome, zero-alloc vector icons,
//! Studio stage canvas (`GuestStageView`), and expandable diagnostic drawer
//! for `mircc preview`.
//!
//! Lives outside the `softbuffer` cfg gate so the exact same Studio chrome can
//! be rendered and visually regression-tested headlessly on every target.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::path::Path as VectorPath;
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::types::{Color, Dimension, Fixed, Point, Rect};
use mirui::ui::icons::{
    ICON_CHEVRON_LEFT, ICON_CHEVRON_RIGHT, ICON_MINUS, ICON_PAUSE, ICON_PLAY, ICON_PLUS, IconAsset,
};
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirui::ui::theme::{ColorToken, Theme};

use super::config::{PreviewColorFormat, PreviewTheme};
use super::session::{PreviewSession, ViewMode};
use super::watcher::FileWatcher;

pub const HUD_HEIGHT: i32 = 40;
pub const DIAG_BAR_HEIGHT: i32 = 28;
pub const DIAG_DRAWER_EXTRA: i32 = 88;
const STAGE_PADDING: i32 = 20;

// Compile-time zero-allocation 24×24 Studio vector icons.
static LOCK_PATH: VectorPath = path!(
    M 7 11 L 7 8 A 5 5 0 0 1 17 8 L 17 11 L 19 11 L 19 20 L 5 20 L 5 11 Z
    M 9 11 L 15 11 L 15 8 A 3 3 0 0 0 9 8 Z
);
static UNLOCK_PATH: VectorPath = path!(
    M 17 11 L 17 8 A 5 5 0 0 0 7 8 L 9 8 A 3 3 0 0 1 15 8 L 15 11 L 5 11 L 5 20 L 19 20 L 19 11 Z
);
static STEP_PATH: VectorPath = path!(
    M 5 5 L 14 12 L 5 19 Z
    M 16 5 L 19 5 L 19 19 L 16 19 Z
);
static REFRESH_PATH: VectorPath = path!(
    M 20.5 12
    A 8.5 8.5 0 0 1 12 20.5
    A 8.5 8.5 0 0 1 3.5 12
    A 8.5 8.5 0 0 1 12 3.5
    L 12 1 L 18.5 5 L 12 9 L 12 6.5
    A 5.5 5.5 0 0 0 6.5 12
    A 5.5 5.5 0 0 0 12 17.5
    A 5.5 5.5 0 0 0 17.5 12
    Z
);
static MOON_PATH: VectorPath = path!(
    M 15 4 A 8 8 0 1 0 20 15 A 6 6 0 1 1 15 4 Z
);
static SUN_PATH: VectorPath = path!(
    M 12 7 A 5 5 0 1 0 12 17 A 5 5 0 1 0 12 7 Z
    M 11 2 L 13 2 L 13 5 L 11 5 Z
    M 11 19 L 13 19 L 13 22 L 11 22 Z
    M 2 11 L 5 11 L 5 13 L 2 13 Z
    M 19 11 L 22 11 L 22 13 L 19 13 Z
    M 4.2 5.6 L 5.6 4.2 L 7.8 6.4 L 6.4 7.8 Z
    M 19.8 5.6 L 18.4 4.2 L 16.2 6.4 L 17.6 7.8 Z
    M 4.2 18.4 L 5.6 19.8 L 7.8 17.6 L 6.4 16.2 Z
    M 19.8 18.4 L 18.4 19.8 L 16.2 17.6 L 17.6 16.2 Z
);
static CAMERA_PATH: VectorPath = path!(
    M 4 7 L 8 7 L 10 4 L 14 4 L 16 7 L 20 7 L 20 19 L 4 19 Z
    M 12 9 A 4 4 0 1 0 12 17 A 4 4 0 1 0 12 9 Z
);
static LAYERS_PATH: VectorPath = path!(
    M 12 3 L 21 8 L 12 13 L 3 8 Z
    M 3 12 L 12 17 L 21 12 L 21 14 L 12 19 L 3 14 Z
    M 3 16 L 12 21 L 21 16 L 21 18 L 12 23 L 3 18 Z
);
static ALERT_PATH: VectorPath = path!(
    M 12 3 L 22 20 L 2 20 Z
    M 11 9 L 13 9 L 13 14 L 11 14 Z
    M 11 16 L 13 16 L 13 18 L 11 18 Z
);

const ICON_LOCK: IconAsset = IconAsset::new(&LOCK_PATH);
const ICON_UNLOCK: IconAsset = IconAsset::new(&UNLOCK_PATH);
const ICON_STEP: IconAsset = IconAsset::new(&STEP_PATH);
const ICON_REFRESH: IconAsset = IconAsset::new(&REFRESH_PATH);
const ICON_MOON: IconAsset = IconAsset::new(&MOON_PATH);
const ICON_SUN: IconAsset = IconAsset::new(&SUN_PATH);
const ICON_CAMERA: IconAsset = IconAsset::new(&CAMERA_PATH);
const ICON_LAYERS: IconAsset = IconAsset::new(&LAYERS_PATH);
const ICON_ALERT: IconAsset = IconAsset::new(&ALERT_PATH);

/// Studio dark theme aligned with the mirui Playground palette.
pub fn studio_theme() -> Theme {
    let rgb = Color::rgb;
    Theme::dark().with_many([
        (ColorToken::Surface, rgb(17, 18, 22)),
        (ColorToken::OnSurface, rgb(236, 238, 244)),
        (ColorToken::SurfaceVariant, rgb(28, 30, 38)),
        (ColorToken::OnSurfaceVariant, rgb(154, 160, 174)),
        (ColorToken::Outline, rgb(42, 46, 58)),
        (ColorToken::Primary, rgb(111, 130, 255)),
        (ColorToken::OnPrimary, rgb(14, 15, 18)),
        (ColorToken::Success, rgb(64, 198, 112)),
        (ColorToken::Error, rgb(228, 76, 86)),
    ])
}

/// Interactive actions dispatched by clicking Studio HUD pills or pressing shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudAction {
    PrevEntry,
    NextEntry,
    ToggleLock,
    ZoomIn,
    ZoomOut,
    ToggleFormat,
    ToggleTheme,
    TogglePause,
    StepFrame,
    Reload,
    ToggleAssets,
    SaveSnapshot,
    ToggleDiagDetails,
}

/// Reactive host chrome state driven through mirui's high-level `#[model]` API.
#[mirui::model]
pub struct PreviewHud {
    #[observe]
    pub entry_label: String,
    #[observe]
    pub entry_index_badge: String,
    #[observe]
    pub has_multiple_entries: bool,
    #[observe]
    pub size_label: String,
    #[observe]
    pub scale_label: String,
    #[observe]
    pub is_rgb565: bool,
    #[observe]
    pub stub_badge: String,
    #[observe]
    pub flash_note: String,
    #[observe]
    pub diag_summary: String,
    #[observe]
    pub diag_details: String,
    #[observe]
    pub diag_expanded: bool,
    #[observe]
    pub theme_dark: bool,
    #[observe]
    pub paused: bool,
    #[observe]
    pub locked: bool,
    #[observe]
    pub hud_visible: bool,
    #[observe]
    pub has_assets: bool,
    #[observe]
    pub viewing_assets: bool,
    #[observe]
    pub frame_rev: u64,
}

#[mirui::model]
impl PreviewHud {
    #[allow(clippy::too_many_arguments)]
    pub fn apply_snapshot(
        &mut self,
        entry_label: String,
        entry_index_badge: String,
        has_multiple_entries: bool,
        size_label: String,
        scale_label: String,
        is_rgb565: bool,
        stub_badge: String,
        flash_note: String,
        diag_summary: String,
        diag_details: String,
        diag_expanded: bool,
        theme_dark: bool,
        paused: bool,
        locked: bool,
        hud_visible: bool,
        has_assets: bool,
        viewing_assets: bool,
    ) {
        self.entry_label = entry_label;
        self.entry_index_badge = entry_index_badge;
        self.has_multiple_entries = has_multiple_entries;
        self.size_label = size_label;
        self.scale_label = scale_label;
        self.is_rgb565 = is_rgb565;
        self.stub_badge = stub_badge;
        self.flash_note = flash_note;
        self.diag_summary = diag_summary;
        self.diag_details = diag_details;
        self.diag_expanded = diag_expanded;
        self.theme_dark = theme_dark;
        self.paused = paused;
        self.locked = locked;
        self.hud_visible = hud_visible;
        self.has_assets = has_assets;
        self.viewing_assets = viewing_assets;
        self.frame_rev = self.frame_rev.wrapping_add(1);
    }

    pub fn bump_frame(&mut self) {
        self.frame_rev = self.frame_rev.wrapping_add(1);
    }
}

pub(crate) struct GuestFrameBuffer {
    width: u16,
    height: u16,
    byte_len: usize,
    pixels: SharedTexturePixels,
    texture: Texture<'static>,
}

impl GuestFrameBuffer {
    pub(crate) fn from_rgba(width: u16, height: u16, rgba: &[u8]) -> Option<Self> {
        let mut aligned = AlignedBytes::zeroed(rgba.len(), 16)?;
        aligned.as_mut_slice().copy_from_slice(rgba);
        let pixels = SharedTexturePixels::new(aligned);
        let texture =
            Texture::from_shared_pixels(pixels.clone(), width, height, ColorFormat::RGBA8888)
                .ok()?;
        Some(Self {
            width,
            height,
            byte_len: rgba.len(),
            pixels,
            texture,
        })
    }

    pub(crate) fn update(&mut self, width: u16, height: u16, rgba: &[u8]) {
        if self.width == width && self.height == height && self.byte_len == rgba.len() {
            let _ = self.pixels.update(|dst| {
                if dst.len() == rgba.len() {
                    dst.copy_from_slice(rgba);
                }
            });
        } else if let Some(rebuilt) = Self::from_rgba(width, height, rgba) {
            *self = rebuilt;
        }
    }
}

pub(crate) struct SharedHostState {
    pub(crate) session: PreviewSession,
    pub(crate) frame: Option<GuestFrameBuffer>,
    pub(crate) guest_rect: Rect,
    pub(crate) scale: u8,
    pub(crate) hud_visible: bool,
    pub(crate) diag_expanded: bool,
    pub(crate) watcher: Option<FileWatcher>,
    pub(crate) flash_note: Option<(String, u32)>,
    pub(crate) pending_actions: Vec<HudAction>,
    pub(crate) hud_dirty: bool,
    pub(crate) frame_dirty: bool,
    pub(crate) title_dirty: bool,
}

impl SharedHostState {
    pub(crate) fn sync_guest_pixels(&mut self) {
        let (w, h, rgba) = self.session.guest_rgba_pixels();
        if let Some(frame) = self.frame.as_mut() {
            frame.update(w, h, rgba);
        } else {
            self.frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        }
        self.frame_dirty = true;
    }

    pub(crate) fn window_title(&self) -> String {
        let file = self
            .session
            .config()
            .input
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("preview");
        let (w, h) = self.session.logical_size();
        format!(
            "mircc preview · {file} — {} ({w}×{h} {})",
            self.session.status_label(),
            self.session.format().as_str()
        )
    }

    fn entry_display(&self) -> (String, String, bool) {
        match self.session.view_mode() {
            ViewMode::Module => {
                let total = self.session.entries().len();
                let idx = self.session.active_entry_index();
                let name = self
                    .session
                    .active_entry()
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| self.session.status_label().to_string());
                let badge = if total > 1 {
                    format!("{}/{total}", idx + 1)
                } else {
                    String::new()
                };
                (name, badge, total > 1)
            }
            ViewMode::Asset(idx) => {
                let total = self.session.assets().len();
                let file_stem = self
                    .session
                    .config()
                    .input
                    .file_stem()
                    .and_then(|s| s.to_str());
                let name = self
                    .session
                    .assets()
                    .get(idx)
                    .map(|a| {
                        let is_default_name = matches!(
                            a.name.as_str(),
                            "font_0" | "image_0" | "frames_0" | "vector_0" | "image"
                        );
                        let display = if total == 1 && is_default_name {
                            file_stem.unwrap_or(&a.name)
                        } else {
                            a.name.as_str()
                        };
                        format!("{} · {display}", a.kind.label())
                    })
                    .unwrap_or_else(|| self.session.status_label().to_string());
                let badge = if total > 1 {
                    format!("{}/{total}", idx + 1)
                } else {
                    String::new()
                };
                (name, badge, total > 1)
            }
        }
    }

    pub(crate) fn build_hud_model(&self) -> PreviewHud {
        let (w, h) = self.session.logical_size();
        let (entry_label, entry_index_badge, has_multiple_entries) = self.entry_display();
        let (diag_summary, diag_details) = format_diag(self.session.last_error());
        PreviewHud {
            entry_label,
            entry_index_badge,
            has_multiple_entries,
            size_label: format!("{w}×{h}"),
            scale_label: format!("{}×", self.scale),
            is_rgb565: self.session.format() == PreviewColorFormat::Rgb565,
            stub_badge: if self.session.stubbed_extensions().is_empty() {
                String::new()
            } else {
                format!("stub: {}", self.session.stubbed_extensions().join(","))
            },
            flash_note: self
                .flash_note
                .as_ref()
                .map(|(m, _)| m.clone())
                .unwrap_or_default(),
            diag_summary,
            diag_details,
            diag_expanded: self.diag_expanded && self.session.last_error().is_some(),
            theme_dark: self.session.theme() == PreviewTheme::Dark,
            paused: self.session.paused(),
            locked: self.session.is_size_locked(),
            hud_visible: self.hud_visible,
            has_assets: self.session.can_toggle_assets(),
            viewing_assets: matches!(self.session.view_mode(), ViewMode::Asset(_)),
            frame_rev: 0,
        }
    }

    pub(crate) fn push_hud(&self, hud: &mut PreviewHudHandle) {
        let (w, h) = self.session.logical_size();
        let (entry_label, entry_index_badge, has_multiple_entries) = self.entry_display();
        let (diag_summary, diag_details) = format_diag(self.session.last_error());
        hud.apply_snapshot(
            entry_label,
            entry_index_badge,
            has_multiple_entries,
            format!("{w}×{h}"),
            format!("{}×", self.scale),
            self.session.format() == PreviewColorFormat::Rgb565,
            if self.session.stubbed_extensions().is_empty() {
                String::new()
            } else {
                format!("stub: {}", self.session.stubbed_extensions().join(","))
            },
            self.flash_note
                .as_ref()
                .map(|(m, _)| m.clone())
                .unwrap_or_default(),
            diag_summary,
            diag_details,
            self.diag_expanded && self.session.last_error().is_some(),
            self.session.theme() == PreviewTheme::Dark,
            self.session.paused(),
            self.session.is_size_locked(),
            self.hud_visible,
            self.session.can_toggle_assets(),
            matches!(self.session.view_mode(), ViewMode::Asset(_)),
        );
    }

    pub(crate) fn chrome_height(&self) -> u16 {
        let hud_h = if self.hud_visible {
            HUD_HEIGHT as u16
        } else {
            0
        };
        let diag_h = if self.session.last_error().is_some() {
            if self.diag_expanded {
                (DIAG_BAR_HEIGHT + DIAG_DRAWER_EXTRA) as u16
            } else {
                DIAG_BAR_HEIGHT as u16
            }
        } else {
            0
        };
        hud_h + diag_h
    }

    pub(crate) fn save_quick_snapshot(&mut self) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let stem = self
            .session
            .config()
            .input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("preview");
        let path = PathBuf::from(format!("{stem}-preview-{stamp}.png"));
        match self.session.snapshot_to_png(&path, 0) {
            Ok(()) => {
                self.flash_note = Some((format!("Saved {}", path.display()), 2400));
            }
            Err(err) => {
                self.flash_note = Some((format!("Snap failed: {err}"), 3000));
            }
        }
        self.hud_dirty = true;
    }

    pub(crate) fn apply_action(&mut self, action: HudAction) {
        match action {
            HudAction::PrevEntry => {
                let _ = self.session.step_entry(-1);
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::NextEntry => {
                let _ = self.session.step_entry(1);
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ToggleLock => {
                self.session.toggle_size_lock();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ZoomIn => {
                self.scale = (self.scale + 1).min(6);
                self.hud_dirty = true;
            }
            HudAction::ZoomOut => {
                self.scale = self.scale.saturating_sub(1).max(1);
                self.hud_dirty = true;
            }
            HudAction::ToggleFormat => {
                if self.session.toggle_format().is_ok() {
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                    self.title_dirty = true;
                }
            }
            HudAction::ToggleTheme => {
                self.session.toggle_theme();
                self.sync_guest_pixels();
                self.hud_dirty = true;
            }
            HudAction::TogglePause => {
                self.session.toggle_paused();
                self.hud_dirty = true;
            }
            HudAction::StepFrame => {
                self.session.set_paused(true);
                if self.session.tick_ms(16, true) {
                    self.sync_guest_pixels();
                }
                self.hud_dirty = true;
            }
            HudAction::Reload => {
                match self.session.reload() {
                    Ok(()) => {
                        self.diag_expanded = false;
                        self.flash_note = Some(("Reloaded".to_string(), 1400));
                    }
                    Err(err) => {
                        eprintln!("mircc preview reload error:\n{err}");
                    }
                }
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ToggleAssets => {
                let _ = self.session.toggle_asset_browser();
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::SaveSnapshot => {
                self.save_quick_snapshot();
            }
            HudAction::ToggleDiagDetails => {
                self.diag_expanded = !self.diag_expanded;
                self.hud_dirty = true;
            }
        }
    }

    pub(crate) fn map_pointer_to_guest(
        &self,
        hx: Fixed,
        hy: Fixed,
        allow_outside: bool,
    ) -> Option<(Fixed, Fixed)> {
        let r = self.guest_rect;
        if r.w <= Fixed::ZERO || r.h <= Fixed::ZERO {
            return None;
        }
        let (gw, gh) = self.session.logical_size();
        let rel_x = (hx - r.x).to_f32() / r.w.to_f32();
        let rel_y = (hy - r.y).to_f32() / r.h.to_f32();
        if !allow_outside && (!(0.0..=1.0).contains(&rel_x) || !(0.0..=1.0).contains(&rel_y)) {
            return None;
        }
        let gx = rel_x.clamp(0.0, 1.0) * f32::from(gw);
        let gy = rel_y.clamp(0.0, 1.0) * f32::from(gh);
        Some((Fixed::from_f32(gx), Fixed::from_f32(gy)))
    }
}

fn format_diag(err: Option<&str>) -> (String, String) {
    let Some(err) = err else {
        return (String::new(), String::new());
    };
    let mut lines = err.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or(err);
    // Compact long absolute file paths in the 1-line bar so the error message stays visible.
    let compact = if let Some(colon_pos) = first.find(':') {
        let prefix = &first[..colon_pos];
        if let Some(slash) = prefix.rfind(['/', '\\']) {
            &first[slash + 1..]
        } else {
            first
        }
    } else {
        first
    };
    let summary = if compact.chars().count() > 86 {
        let mut s: String = compact.chars().take(83).collect();
        s.push_str("...");
        s
    } else {
        compact.to_string()
    };
    let details: Vec<&str> = err.lines().take(5).collect();
    (summary, details.join("\n"))
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct GuestStageView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Reactive revision counter bound from `PreviewHud::frame_rev` so pixel
    /// updates mark this widget dirty cleanly through mirui's reactive graph.
    #[property]
    pub(crate) rev: u64,
}

#[mirui::view(component = GuestStageView, name = "GuestStageView", priority = 50)]
pub(crate) fn guest_stage_view(comp: component!(), paint: paint!()) {
    let _ = comp.rev;
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let mut state = shared.borrow_mut();

    let stage_w = rect.w.to_f32().max(1.0);
    let stage_h = rect.h.to_f32().max(1.0);
    let is_locked = state.session.is_size_locked();

    // Subtle Studio dot-grid backdrop when presenting a centered device frame.
    if is_locked {
        let dot_step = 18i32;
        let x0 = rect.x.to_int();
        let y0 = rect.y.to_int();
        let w = rect.w.to_int().max(0);
        let h = rect.h.to_int().max(0);
        let dot_color = Color::rgb(34, 38, 48);
        let mut py = y0 + dot_step / 2;
        while py < y0 + h {
            let mut px = x0 + dot_step / 2;
            while px < x0 + w {
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(px, py, 1, 1),
                    transform: paint.transform(),
                    quad: paint.quad(),
                    color: dot_color,
                    radius: Fixed::ZERO,
                    opa: 255,
                });
                px += dot_step;
            }
            py += dot_step;
        }
    }

    let dst = if is_locked {
        let (gw, gh) = state.session.logical_size();
        let gw_f = f32::from(gw.max(1));
        let gh_f = f32::from(gh.max(1));
        let pad = (STAGE_PADDING * 2) as f32;
        let avail_w = (stage_w - pad).max(16.0);
        let avail_h = (stage_h - pad).max(16.0);
        let desired_scale = f32::from(state.scale.max(1));
        let max_fit_scale = (avail_w / gw_f).min(avail_h / gh_f).max(0.1);
        let eff_scale = desired_scale.min(max_fit_scale);
        let dw = (gw_f * eff_scale).round().max(1.0);
        let dh = (gh_f * eff_scale).round().max(1.0);
        let dx = rect.x.to_f32() + ((stage_w - dw) * 0.5).floor();
        let dy = rect.y.to_f32() + ((stage_h - dh) * 0.5).floor();
        Rect::new(
            Fixed::from_f32(dx),
            Fixed::from_f32(dy),
            Fixed::from_f32(dw),
            Fixed::from_f32(dh),
        )
    } else {
        rect
    };

    state.guest_rect = dst;

    if is_locked {
        // Soft ambient studio elevation shadow behind the device frame.
        let halo = Rect::new(
            dst.x - Fixed::from_int(4),
            dst.y - Fixed::from_int(2),
            dst.w + Fixed::from_int(8),
            dst.h + Fixed::from_int(8),
        );
        paint.draw(&DrawCommand::Fill {
            area: halo,
            transform: paint.transform(),
            quad: paint.quad(),
            color: Color::rgb(8, 9, 12),
            radius: Fixed::from_int(6),
            opa: 140,
        });
        let bezel = Rect::new(
            dst.x - Fixed::ONE,
            dst.y - Fixed::ONE,
            dst.w + Fixed::from_int(2),
            dst.h + Fixed::from_int(2),
        );
        paint.draw(&DrawCommand::Fill {
            area: bezel,
            transform: paint.transform(),
            quad: paint.quad(),
            color: Color::rgb(58, 64, 80),
            radius: Fixed::from_int(2),
            opa: 255,
        });
    }

    if let Some(frame) = state.frame.as_ref() {
        let cmd = DrawCommand::Blit {
            pos: Point { x: dst.x, y: dst.y },
            size: Point { x: dst.w, y: dst.h },
            transform: paint.transform(),
            quad: paint.quad(),
            texture: &frame.texture,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        };
        paint.draw(&cmd);
    }
}

/// Playground-Studio-styled host UI with reactive controls, vector icons,
/// segmented viewport/format capsules, and expandable compile diagnostics.
#[mirui::compose]
pub(crate) fn preview_host_ui(
    hud: model!(PreviewHud),
    state: Rc<RefCell<SharedHostState>>,
) -> Entity {
    let act_prev = Rc::clone(&state);
    let act_next = Rc::clone(&state);
    let act_lock = Rc::clone(&state);
    let act_zout = Rc::clone(&state);
    let act_zin = Rc::clone(&state);
    let act_fmt = Rc::clone(&state);
    let act_theme = Rc::clone(&state);
    let act_pause = Rc::clone(&state);
    let act_step = Rc::clone(&state);
    let act_reload = Rc::clone(&state);
    let act_assets = Rc::clone(&state);
    let act_snap = Rc::clone(&state);
    let act_diag = Rc::clone(&state);

    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: ColorToken::Surface,
            align: AlignItems::Stretch
        ) {
            GuestStageView (
                state: Some(state),
                rev: ${ hud.frame_rev() },
                width: Dimension::FULL,
                grow: Fixed::ONE
            )
            if !hud.diag_summary().is_empty() {
                Row (
                    width: Dimension::FULL,
                    height: 1,
                    bg_color: Color::rgb(138, 44, 54)
                )
                Row (
                    width: Dimension::FULL,
                    height: DIAG_BAR_HEIGHT - 1,
                    padding: Padding::hv_px(12, 0),
                    gap: 8,
                    bg_color: Color::rgb(52, 20, 25),
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 7, align: AlignItems::Center) {
                        Icon (
                            path: ICON_ALERT,
                            color: Color::rgb(248, 114, 122),
                            size: Dimension::px(12)
                        )
                        Text (
                            ${ hud.diag_summary().clone() },
                            text_color: Color::rgb(255, 224, 226),
                            font_size: 11
                        )
                    }
                    Row (
                        padding: Padding::hv_px(8, 2),
                        border_radius: 5,
                        border_width: 1,
                        border_color: Color::rgb(138, 48, 58),
                        bg_color: Color::rgb(78, 28, 34),
                        align: AlignItems::Center
                    ) {
                        Text (
                            ${ if hud.diag_expanded() { "Hide" } else { "Details" } },
                            text_color: Color::rgb(255, 214, 218),
                            font_size: 10
                        )
                    } on Tap { act_diag.borrow_mut().pending_actions.push(HudAction::ToggleDiagDetails); }
                }
                if hud.diag_expanded() {
                    Column (
                        width: Dimension::FULL,
                        height: DIAG_DRAWER_EXTRA,
                        padding: Padding::hv_px(14, 8),
                        bg_color: Color::rgb(34, 14, 18),
                        align: AlignItems::Stretch
                    ) {
                        Text (
                            ${ hud.diag_details().clone() },
                            text_color: Color::rgb(248, 198, 202),
                            font_size: 11
                        )
                    }
                }
            }
            if hud.hud_visible() {
                Row (
                    width: Dimension::FULL,
                    height: 1,
                    bg_color: ColorToken::Outline
                )
                Row (
                    width: Dimension::FULL,
                    height: HUD_HEIGHT - 1,
                    padding: Padding::hv_px(10, 0),
                    gap: 8,
                    bg_color: Color::rgb(21, 23, 28),
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    // Left cluster: live dot + entry/variant switcher + status badges
                    Row (gap: 7, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        View (
                            width: 7,
                            height: 7,
                            border_radius: 4,
                            shrink: Fixed::ZERO,
                            bg_color: ${
                                if !hud.diag_summary().is_empty() {
                                    Color::rgb(240, 88, 96)
                                } else if hud.paused() {
                                    Color::rgb(240, 180, 72)
                                } else {
                                    Color::rgb(64, 198, 112)
                                }
                            }
                        )
                        if hud.has_multiple_entries() {
                            Row (
                                padding: Padding::hv_px(3, 2),
                                gap: 4,
                                border_radius: 6,
                                border_width: 1,
                                border_color: Color::rgb(45, 49, 62),
                                bg_color: Color::rgb(29, 32, 40),
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) {
                                Row (
                                    padding: Padding::hv_px(3, 3),
                                    border_radius: 4,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Icon (
                                        path: ICON_CHEVRON_LEFT,
                                        color: Color::rgb(176, 182, 198),
                                        size: Dimension::px(11)
                                    )
                                } on Tap { act_prev.borrow_mut().pending_actions.push(HudAction::PrevEntry); }
                                Text (
                                    ${ hud.entry_label().clone() },
                                    text_color: ColorToken::OnSurface,
                                    font_size: 11,
                                    shrink: Fixed::ZERO
                                )
                                Text (
                                    ${ hud.entry_index_badge().clone() },
                                    text_color: ColorToken::OnSurfaceVariant,
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                                Row (
                                    padding: Padding::hv_px(3, 3),
                                    border_radius: 4,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Icon (
                                        path: ICON_CHEVRON_RIGHT,
                                        color: Color::rgb(176, 182, 198),
                                        size: Dimension::px(11)
                                    )
                                } on Tap { act_next.borrow_mut().pending_actions.push(HudAction::NextEntry); }
                            }
                        } else {
                            Text (
                                ${ hud.entry_label().clone() },
                                text_color: ColorToken::OnSurface,
                                font_size: 11,
                                shrink: Fixed::ZERO
                            )
                        }
                        if !hud.stub_badge().is_empty() {
                            Row (
                                padding: Padding::hv_px(6, 3),
                                border_radius: 5,
                                border_width: 1,
                                border_color: Color::rgb(102, 74, 28),
                                bg_color: Color::rgb(52, 38, 16),
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) {
                                Text (
                                    ${ hud.stub_badge().clone() },
                                    text_color: Color::rgb(246, 200, 108),
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                        }
                        if !hud.flash_note().is_empty() {
                            Row (
                                padding: Padding::hv_px(6, 3),
                                border_radius: 5,
                                border_width: 1,
                                border_color: Color::rgb(42, 96, 64),
                                bg_color: Color::rgb(22, 50, 34),
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) {
                                Text (
                                    ${ hud.flash_note().clone() },
                                    text_color: Color::rgb(126, 228, 158),
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                        }
                    }

                    // Right cluster: segmented Studio controls
                    Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        // Viewport & Color Format segmented capsule
                        Row (
                            padding: Padding::all(2),
                            gap: 2,
                            border_radius: 7,
                            border_width: 1,
                            border_color: Color::rgb(44, 48, 60),
                            bg_color: Color::rgb(27, 29, 36),
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Row (
                                padding: Padding::hv_px(6, 4),
                                gap: 4,
                                border_radius: 5,
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    if hud.locked() {
                                        Color::rgb(39, 46, 76)
                                    } else {
                                        Color::rgb(27, 29, 36)
                                    }
                                },
                                align: AlignItems::Center
                            ) on Tap {
                                act_lock.borrow_mut().pending_actions.push(HudAction::ToggleLock);
                            } {
                                Icon (
                                    path: ${ if hud.locked() { ICON_LOCK } else { ICON_UNLOCK } },
                                    color: ${
                                        if hud.locked() {
                                            Color::rgb(156, 172, 255)
                                        } else {
                                            Color::rgb(154, 160, 174)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                                Text (
                                    ${ hud.size_label().clone() },
                                    text_color: ${
                                        if hud.locked() {
                                            Color::rgb(194, 204, 255)
                                        } else {
                                            Color::rgb(186, 192, 206)
                                        }
                                    },
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                            if hud.locked() {
                                Row (
                                    padding: Padding::hv_px(3, 4),
                                    border_radius: 4,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) on Tap {
                                    act_zout.borrow_mut().pending_actions.push(HudAction::ZoomOut);
                                } {
                                    Icon (
                                        path: ICON_MINUS,
                                        color: Color::rgb(160, 166, 182),
                                        size: Dimension::px(10)
                                    )
                                }
                                Text (
                                    ${ hud.scale_label().clone() },
                                    text_color: Color::rgb(208, 214, 228),
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                                Row (
                                    padding: Padding::hv_px(3, 4),
                                    border_radius: 4,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) on Tap {
                                    act_zin.borrow_mut().pending_actions.push(HudAction::ZoomIn);
                                } {
                                    Icon (
                                        path: ICON_PLUS,
                                        color: Color::rgb(160, 166, 182),
                                        size: Dimension::px(10)
                                    )
                                }
                            }
                            Row (
                                padding: Padding::hv_px(6, 4),
                                border_radius: 5,
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    if hud.is_rgb565() {
                                        Color::rgb(34, 52, 74)
                                    } else {
                                        Color::rgb(27, 29, 36)
                                    }
                                },
                                align: AlignItems::Center
                            ) on Tap {
                                act_fmt.borrow_mut().pending_actions.push(HudAction::ToggleFormat);
                            } {
                                Text (
                                    ${ if hud.is_rgb565() { "565" } else { "RGBA" } },
                                    text_color: ${
                                        if hud.is_rgb565() {
                                            Color::rgb(122, 206, 255)
                                        } else {
                                            Color::rgb(156, 162, 178)
                                        }
                                    },
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                        }

                        // Transport, reload & theme capsule (Play/Pause, Step, Reload, Theme)
                        Row (
                            padding: Padding::all(2),
                            gap: 1,
                            border_radius: 7,
                            border_width: 1,
                            border_color: Color::rgb(44, 48, 60),
                            bg_color: Color::rgb(27, 29, 36),
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Row (
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    if hud.paused() {
                                        Color::rgb(54, 42, 22)
                                    } else {
                                        Color::rgb(27, 29, 36)
                                    }
                                },
                                align: AlignItems::Center
                            ) on Tap {
                                act_pause.borrow_mut().pending_actions.push(HudAction::TogglePause);
                            } {
                                Icon (
                                    path: ${ if hud.paused() { ICON_PLAY } else { ICON_PAUSE } },
                                    color: ${
                                        if hud.paused() {
                                            Color::rgb(246, 200, 108)
                                        } else {
                                            Color::rgb(104, 214, 140)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                            }
                            Row (
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_step.borrow_mut().pending_actions.push(HudAction::StepFrame);
                            } {
                                Icon (
                                    path: ICON_STEP,
                                    color: Color::rgb(176, 182, 198),
                                    size: Dimension::px(11)
                                )
                            }
                            Row (
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_reload.borrow_mut().pending_actions.push(HudAction::Reload);
                            } {
                                Icon (
                                    path: ICON_REFRESH,
                                    color: Color::rgb(176, 182, 198),
                                    size: Dimension::px(11)
                                )
                            }
                            Row (
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    if hud.theme_dark() {
                                        Color::rgb(27, 29, 36)
                                    } else {
                                        Color::rgb(52, 46, 30)
                                    }
                                },
                                align: AlignItems::Center
                            ) on Tap {
                                act_theme.borrow_mut().pending_actions.push(HudAction::ToggleTheme);
                            } {
                                Icon (
                                    path: ${ if hud.theme_dark() { ICON_MOON } else { ICON_SUN } },
                                    color: ${
                                        if hud.theme_dark() {
                                            Color::rgb(186, 194, 216)
                                        } else {
                                            Color::rgb(248, 204, 104)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                            }
                        }

                        // Composite .mirx embedded asset switcher pill
                        if hud.has_assets() {
                            Row (
                                padding: Padding::hv_px(7, 5),
                                gap: 4,
                                border_radius: 7,
                                border_width: 1,
                                shrink: Fixed::ZERO,
                                border_color: ${
                                    if hud.viewing_assets() {
                                        Color::rgb(82, 100, 184)
                                    } else {
                                        Color::rgb(44, 48, 60)
                                    }
                                },
                                bg_color: ${
                                    if hud.viewing_assets() {
                                        Color::rgb(40, 48, 86)
                                    } else {
                                        Color::rgb(27, 29, 36)
                                    }
                                },
                                align: AlignItems::Center
                            ) on Tap {
                                act_assets.borrow_mut().pending_actions.push(HudAction::ToggleAssets);
                            } {
                                Icon (
                                    path: ICON_LAYERS,
                                    color: ${
                                        if hud.viewing_assets() {
                                            Color::rgb(176, 190, 255)
                                        } else {
                                            Color::rgb(184, 190, 206)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                                Text (
                                    "Assets",
                                    text_color: Color::rgb(218, 222, 234),
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                        }

                        // Primary Studio Snap CTA button
                        Row (
                            padding: Padding::hv_px(8, 5),
                            gap: 4,
                            border_radius: 7,
                            border_width: 1,
                            border_color: Color::rgb(74, 94, 174),
                            bg_color: Color::rgb(38, 49, 92),
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) on Tap {
                            act_snap.borrow_mut().pending_actions.push(HudAction::SaveSnapshot);
                        } {
                            Icon (
                                path: ICON_CAMERA,
                                color: Color::rgb(188, 200, 255),
                                size: Dimension::px(11)
                            )
                            Text (
                                "Snap",
                                text_color: Color::rgb(218, 226, 255),
                                font_size: 10,
                                shrink: Fixed::ZERO
                            )
                        }
                    }
                }
            }
        }
    }
}

/// Render a headless PNG of the complete Studio Host UI (stage + bezel + dot grid +
/// 40px Studio control dock + optional diagnostic drawer) for visual verification.
pub fn render_studio_chrome_snapshot(
    mut session: PreviewSession,
    win_w: u16,
    win_h: u16,
    scale: u8,
    diag_expanded: bool,
    out_png: &std::path::Path,
) -> Result<(), String> {
    use mirui::app::{App, AppConfig};
    use mirui::surface::framebuf::FramebufSurface;

    let (gw, gh, rgba) = session.guest_rgba_pixels();
    let initial_frame = GuestFrameBuffer::from_rgba(gw, gh, rgba);

    let shared = Rc::new(RefCell::new(SharedHostState {
        session,
        frame: initial_frame,
        guest_rect: Rect::new(0, 0, gw, gh),
        scale: scale.clamp(1, 6),
        hud_visible: true,
        diag_expanded,
        watcher: None,
        flash_note: None,
        pending_actions: Vec::new(),
        hud_dirty: false,
        frame_dirty: false,
        title_dirty: false,
    }));

    let fonts = super::session::build_preview_font_manager(&[])?;
    let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
        .with_fonts(fonts)
        .with_config(AppConfig::default())
        .build();
    let _ = app.set_theme(studio_theme());
    app.with_default_systems();
    app.with_widget(guest_stage_view::view());

    let hud_model = shared.borrow().build_hud_model();
    let hud = app.add_model(hud_model).finish();
    let root = app.spawn_root().id();
    app.compose(root, preview_host_ui(hud, Rc::clone(&shared)));
    app.step();

    let tex = app
        .snapshot()
        .map_err(|err| format!("studio snapshot render failed: {err:?}"))?
        .ok_or_else(|| "studio snapshot produced no frame".to_string())?;
    mirui::preview::save_png(out_png, &tex)
        .map_err(|err| format!("failed to save studio snapshot: {err}"))
}
