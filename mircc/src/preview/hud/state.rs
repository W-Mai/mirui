//! Reactive HUD model (`PreviewHud`), Guest pixel buffer (`GuestFrameBuffer`),
//! and host action/state coordinator (`SharedHostState`).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use mirui::anim::without_animation;
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::types::{Fixed, Rect};

use super::models::{
    ModelInspectorHudHandle, ModelTreeController, ModelUiAction, RowTapOp, apply_inline_edit,
    revert_inline_edit,
};
use super::style::{
    DIAG_BAR_HEIGHT, DIAG_DRAWER_EXTRA, HELP_CARD_HEIGHT, HUD_HEIGHT, INSPECTOR_HEIGHT,
    MODELS_PANEL_WIDTH, STAGE_PADDING,
};
use crate::preview::config::{PreviewColorFormat, PreviewTheme};
use crate::preview::session::{PreviewSession, ViewMode};
use crate::preview::watcher::FileWatcher;

/// Interactive actions dispatched by clicking Studio HUD controls or pressing shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudAction {
    PrevEntry,
    NextEntry,
    ToggleLock,
    ApplyPreset(u16, u16),
    RotateOrientation,
    TogglePixelGrid,
    ToggleInspector,
    ToggleModels,
    CancelModelEdit,
    ToggleHelp,
    ZoomIn,
    ZoomOut,
    ToggleFormat,
    ToggleTheme,
    ToggleAudioMute,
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
    pub hover_label: String,
    #[observe]
    pub hover_key: String,
    #[observe]
    pub diag_summary: String,
    #[observe]
    pub diag_details: String,
    #[observe]
    pub diag_expanded: bool,
    #[observe]
    pub theme_dark: bool,
    #[observe]
    pub audio_muted: bool,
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
    pub inspector_open: bool,
    #[observe]
    pub models_open: bool,
    #[observe]
    pub help_open: bool,
    #[observe]
    pub pixel_grid: bool,
    #[observe]
    pub render_time_label: String,
    #[observe]
    pub fb_ram_label: String,
    #[observe]
    pub eyedropper_label: String,
    #[observe]
    pub eyedropper_r: u8,
    #[observe]
    pub eyedropper_g: u8,
    #[observe]
    pub eyedropper_b: u8,
    #[observe]
    pub eyedropper_active: bool,
    #[observe]
    pub stage_vis_w: Fixed,
    #[observe]
    pub stage_vis_h: Fixed,
    #[observe]
    pub stage_bezel_alpha: Fixed,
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
        hover_label: String,
        hover_key: String,
        diag_summary: String,
        diag_details: String,
        diag_expanded: bool,
        theme_dark: bool,
        audio_muted: bool,
        paused: bool,
        locked: bool,
        hud_visible: bool,
        has_assets: bool,
        viewing_assets: bool,
        inspector_open: bool,
        models_open: bool,
        help_open: bool,
        pixel_grid: bool,
        render_time_label: String,
        fb_ram_label: String,
        eyedropper_label: String,
        eyedropper_r: u8,
        eyedropper_g: u8,
        eyedropper_b: u8,
        eyedropper_active: bool,
        stage_vis_w: Fixed,
        stage_vis_h: Fixed,
        stage_bezel_alpha: Fixed,
    ) {
        macro_rules! set_if_changed {
            ($field:ident, $val:ident) => {
                if self.$field != $val {
                    self.$field = $val;
                }
            };
        }
        set_if_changed!(entry_label, entry_label);
        set_if_changed!(entry_index_badge, entry_index_badge);
        set_if_changed!(has_multiple_entries, has_multiple_entries);
        set_if_changed!(size_label, size_label);
        set_if_changed!(scale_label, scale_label);
        set_if_changed!(is_rgb565, is_rgb565);
        set_if_changed!(stub_badge, stub_badge);
        set_if_changed!(flash_note, flash_note);
        set_if_changed!(hover_label, hover_label);
        set_if_changed!(hover_key, hover_key);
        set_if_changed!(diag_summary, diag_summary);
        set_if_changed!(diag_details, diag_details);
        set_if_changed!(diag_expanded, diag_expanded);
        set_if_changed!(theme_dark, theme_dark);
        set_if_changed!(audio_muted, audio_muted);
        set_if_changed!(paused, paused);
        set_if_changed!(locked, locked);
        set_if_changed!(hud_visible, hud_visible);
        set_if_changed!(has_assets, has_assets);
        set_if_changed!(viewing_assets, viewing_assets);
        set_if_changed!(inspector_open, inspector_open);
        set_if_changed!(models_open, models_open);
        set_if_changed!(help_open, help_open);
        set_if_changed!(pixel_grid, pixel_grid);
        set_if_changed!(render_time_label, render_time_label);
        set_if_changed!(fb_ram_label, fb_ram_label);
        set_if_changed!(eyedropper_label, eyedropper_label);
        set_if_changed!(eyedropper_r, eyedropper_r);
        set_if_changed!(eyedropper_g, eyedropper_g);
        set_if_changed!(eyedropper_b, eyedropper_b);
        set_if_changed!(eyedropper_active, eyedropper_active);
        set_if_changed!(stage_vis_w, stage_vis_w);
        set_if_changed!(stage_vis_h, stage_vis_h);
        set_if_changed!(stage_bezel_alpha, stage_bezel_alpha);
        self.frame_rev = self.frame_rev.wrapping_add(1);
    }

    pub fn set_stage_targets(&mut self, vis_w: Fixed, vis_h: Fixed, bezel_alpha: Fixed) {
        if self.stage_vis_w != vis_w {
            self.stage_vis_w = vis_w;
        }
        if self.stage_vis_h != vis_h {
            self.stage_vis_h = vis_h;
        }
        if self.stage_bezel_alpha != bezel_alpha {
            self.stage_bezel_alpha = bezel_alpha;
        }
    }

    pub fn set_eyedropper(&mut self, label: String, r: u8, g: u8, b: u8, active: bool) {
        if self.eyedropper_label != label {
            self.eyedropper_label = label;
        }
        if self.eyedropper_r != r {
            self.eyedropper_r = r;
        }
        if self.eyedropper_g != g {
            self.eyedropper_g = g;
        }
        if self.eyedropper_b != b {
            self.eyedropper_b = b;
        }
        if self.eyedropper_active != active {
            self.eyedropper_active = active;
        }
    }

    pub fn set_hover_hint(&mut self, label: String, key: String) {
        if self.hover_label != label {
            self.hover_label = label;
        }
        if self.hover_key != key {
            self.hover_key = key;
        }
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

    pub(crate) fn texture(&self) -> &Texture<'static> {
        &self.texture
    }
}

pub(crate) struct SharedHostState {
    pub(crate) session: PreviewSession,
    pub(crate) frame: Option<GuestFrameBuffer>,
    pub(crate) guest_rect: Rect,
    pub(crate) stage_size: (u16, u16),
    pub(crate) scale: u8,
    pub(crate) hud_visible: bool,
    pub(crate) diag_expanded: bool,
    pub(crate) inspector_open: bool,
    pub(crate) models_open: bool,
    pub(crate) help_open: bool,
    pub(crate) pixel_grid: bool,
    pub(crate) watcher: Option<FileWatcher>,
    pub(crate) flash_note: Option<(String, u64)>,
    pub(crate) hovered_hint: Option<(&'static str, &'static str)>,
    pub(crate) eyedropper: Option<(u16, u16, u8, u8, u8)>,
    pub(crate) cursor_pointer: bool,
    pub(crate) pending_actions: Vec<HudAction>,
    pub(crate) pending_model_actions: Vec<ModelUiAction>,
    pub(crate) model_tree: ModelTreeController,
    pub(crate) hud_dirty: bool,
    pub(crate) models_dirty: bool,
    pub(crate) request_editor_focus: bool,
    pub(crate) clear_editor_focus: bool,
    pub(crate) hover_dirty: bool,
    pub(crate) eyedropper_dirty: bool,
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
                        let is_default = matches!(
                            a.name.as_str(),
                            "font_0" | "image_0" | "frames_0" | "vector_0" | "image"
                        );
                        let display = if total == 1 && is_default {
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

    fn telemetry_labels(&self) -> (String, String, String, u8, u8, u8, bool) {
        let us = self.session.last_render_us();
        let render_time = if us >= 1000 {
            format!("{:.2} ms", f64::from(us) / 1000.0)
        } else {
            format!("{us} us")
        };
        let bytes = self.session.framebuffer_bytes();
        let fb_ram = if bytes >= 1024 * 1024 {
            format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
        } else if bytes >= 1024 {
            format!("{:.1} KB", bytes as f64 / 1024.0)
        } else {
            format!("{bytes} B")
        };
        let (eye_label, er, eg, eb, eye_active) = match self.eyedropper {
            Some((x, y, r, g, b)) => (format!("#{r:02X}{g:02X}{b:02X} ({x},{y})"), r, g, b, true),
            None => ("Hover canvas".to_string(), 0, 0, 0, false),
        };
        (render_time, fb_ram, eye_label, er, eg, eb, eye_active)
    }

    pub(crate) fn update_eyedropper(&mut self, guest_pos: Option<(Fixed, Fixed)>) {
        if !self.inspector_open && !self.pixel_grid {
            if self.eyedropper.is_some() {
                self.eyedropper = None;
                self.eyedropper_dirty = true;
            }
            return;
        }
        let next = guest_pos.and_then(|(gx, gy)| {
            let x = gx.to_int().max(0) as u16;
            let y = gy.to_int().max(0) as u16;
            self.session
                .sample_guest_pixel(x, y)
                .map(|(r, g, b)| (x, y, r, g, b))
        });
        if self.eyedropper != next {
            self.eyedropper = next;
            self.eyedropper_dirty = true;
            if self.pixel_grid {
                self.frame_dirty = true;
            }
        }
    }

    /// Target `(vis_w, vis_h, bezel_alpha)` driven through mirui's declarative
    /// `animate: (... = SNAPPY)` property animation pool.
    pub(crate) fn compute_stage_targets(&self) -> (Fixed, Fixed, Fixed) {
        let stage_w = f32::from(self.stage_size.0.max(1));
        let stage_h = f32::from(self.stage_size.1.max(1));
        if self.session.is_size_locked() {
            let (gw, gh) = self.session.logical_size();
            let gw_f = f32::from(gw.max(1));
            let gh_f = f32::from(gh.max(1));
            let pad = (STAGE_PADDING * 2) as f32;
            let avail_w = (stage_w - pad).max(16.0);
            let avail_h = (stage_h - pad).max(16.0);
            let desired_scale = f32::from(self.scale.max(1));
            let max_fit_scale = (avail_w / gw_f).min(avail_h / gh_f).max(0.1);
            let eff_scale = desired_scale.min(max_fit_scale);
            (
                Fixed::from_f32((gw_f * eff_scale).round().max(1.0)),
                Fixed::from_f32((gh_f * eff_scale).round().max(1.0)),
                Fixed::ONE,
            )
        } else {
            (
                Fixed::from_f32(stage_w),
                Fixed::from_f32(stage_h),
                Fixed::ZERO,
            )
        }
    }

    /// Snap stage targets immediately without spring animation (used during
    /// continuous OS window-edge drag resizing so dragging has zero lag).
    pub(crate) fn push_stage_targets_immediate(&self, hud: &mut PreviewHudHandle) {
        let (vw, vh, ba) = self.compute_stage_targets();
        without_animation(|| {
            hud.set_stage_targets(vw, vh, ba);
        });
    }

    pub(crate) fn build_hud_model(&self) -> PreviewHud {
        let (w, h) = self.session.logical_size();
        let (entry_label, entry_index_badge, has_multiple_entries) = self.entry_display();
        let (diag_summary, diag_details) = format_diag(self.session.last_error());
        let (hover_label, hover_key) = self
            .hovered_hint
            .map(|(l, k)| (l.to_string(), k.to_string()))
            .unwrap_or_default();
        let (render_time_label, fb_ram_label, eyedropper_label, er, eg, eb, eye_active) =
            self.telemetry_labels();
        let (stage_vis_w, stage_vis_h, stage_bezel_alpha) = self.compute_stage_targets();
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
            hover_label,
            hover_key,
            diag_summary,
            diag_details,
            diag_expanded: self.diag_expanded && self.session.last_error().is_some(),
            theme_dark: self.session.theme() == PreviewTheme::Dark,
            audio_muted: self.session.audio_muted(),
            paused: self.session.paused(),
            locked: self.session.is_size_locked(),
            hud_visible: self.hud_visible,
            has_assets: self.session.can_toggle_assets(),
            viewing_assets: matches!(self.session.view_mode(), ViewMode::Asset(_)),
            inspector_open: self.inspector_open,
            models_open: self.models_open,
            help_open: self.help_open,
            pixel_grid: self.pixel_grid,
            render_time_label,
            fb_ram_label,
            eyedropper_label,
            eyedropper_r: er,
            eyedropper_g: eg,
            eyedropper_b: eb,
            eyedropper_active: eye_active,
            stage_vis_w,
            stage_vis_h,
            stage_bezel_alpha,
            frame_rev: 0,
        }
    }

    pub(crate) fn push_hud(&self, hud: &mut PreviewHudHandle) {
        let (w, h) = self.session.logical_size();
        let (entry_label, entry_index_badge, has_multiple_entries) = self.entry_display();
        let (diag_summary, diag_details) = format_diag(self.session.last_error());
        let (hover_label, hover_key) = self
            .hovered_hint
            .map(|(l, k)| (l.to_string(), k.to_string()))
            .unwrap_or_default();
        let (render_time_label, fb_ram_label, eyedropper_label, er, eg, eb, eye_active) =
            self.telemetry_labels();
        let (stage_vis_w, stage_vis_h, stage_bezel_alpha) = self.compute_stage_targets();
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
            hover_label,
            hover_key,
            diag_summary,
            diag_details,
            self.diag_expanded && self.session.last_error().is_some(),
            self.session.theme() == PreviewTheme::Dark,
            self.session.audio_muted(),
            self.session.paused(),
            self.session.is_size_locked(),
            self.hud_visible,
            self.session.can_toggle_assets(),
            matches!(self.session.view_mode(), ViewMode::Asset(_)),
            self.inspector_open,
            self.models_open,
            self.help_open,
            self.pixel_grid,
            render_time_label,
            fb_ram_label,
            eyedropper_label,
            er,
            eg,
            eb,
            eye_active,
            stage_vis_w,
            stage_vis_h,
            stage_bezel_alpha,
        );
    }

    pub(crate) fn push_eyedropper(&self, hud: &mut PreviewHudHandle) {
        let (_, _, eye_label, er, eg, eb, eye_active) = self.telemetry_labels();
        hud.set_eyedropper(eye_label, er, eg, eb, eye_active);
    }

    pub(crate) fn chrome_width(&self) -> u16 {
        if self.hud_visible && self.models_open {
            (MODELS_PANEL_WIDTH + 1) as u16
        } else {
            0
        }
    }

    pub(crate) fn chrome_height(&self) -> u16 {
        let hud_h = if self.hud_visible {
            HUD_HEIGHT as u16
        } else {
            0
        };
        let insp_h = if self.hud_visible && self.inspector_open {
            INSPECTOR_HEIGHT as u16
        } else {
            0
        };
        let help_h = if self.hud_visible && self.help_open {
            HELP_CARD_HEIGHT as u16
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
        hud_h + insp_h + help_h + diag_h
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
                self.flash_note = Some((format!("Saved {}", path.display()), 2_400_000_000));
            }
            Err(err) => {
                self.flash_note = Some((format!("Snap failed: {err}"), 3_000_000_000));
            }
        }
        self.hud_dirty = true;
    }

    pub(crate) fn apply_action(&mut self, action: HudAction) {
        match action {
            HudAction::PrevEntry => {
                let _ = self.session.step_entry(-1);
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::NextEntry => {
                let _ = self.session.step_entry(1);
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ToggleLock => {
                self.session.toggle_size_lock();
                self.frame_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ApplyPreset(w, h) => {
                self.session.set_locked_size(w, h);
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::RotateOrientation => {
                self.session.rotate_orientation();
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::TogglePixelGrid => {
                self.pixel_grid = !self.pixel_grid;
                if self.pixel_grid && self.scale < 3 && self.session.is_size_locked() {
                    self.scale = 3;
                }
                self.frame_dirty = true;
                self.hud_dirty = true;
            }
            HudAction::ToggleInspector => {
                self.inspector_open = !self.inspector_open;
                if !self.inspector_open {
                    self.help_open = false;
                }
                self.hud_dirty = true;
            }
            HudAction::ToggleModels => {
                self.models_open = !self.models_open;
                if self.models_open {
                    self.model_tree.invalidate();
                    self.models_dirty = true;
                } else {
                    self.model_tree.inline_edit = None;
                    self.clear_editor_focus = true;
                }
                self.hud_dirty = true;
            }
            HudAction::CancelModelEdit => {
                self.pending_model_actions
                    .push(ModelUiAction::CancelInlineEdit);
            }
            HudAction::ToggleHelp => {
                self.help_open = !self.help_open;
                self.hud_dirty = true;
            }
            HudAction::ZoomIn => {
                self.scale = (self.scale + 1).min(6);
                self.frame_dirty = true;
                self.hud_dirty = true;
            }
            HudAction::ZoomOut => {
                self.scale = self.scale.saturating_sub(1).max(1);
                self.frame_dirty = true;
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
            HudAction::ToggleAudioMute => {
                let muted = self.session.toggle_audio_muted();
                self.flash_note = Some((
                    if muted {
                        "Audio Muted".to_string()
                    } else {
                        "Audio On".to_string()
                    },
                    1_200_000_000,
                ));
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
                self.models_dirty = true;
                self.hud_dirty = true;
            }
            HudAction::Reload => {
                match self.session.reload() {
                    Ok(()) => {
                        self.diag_expanded = false;
                        self.flash_note = Some(("Reloaded".to_string(), 1_400_000_000));
                    }
                    Err(err) => {
                        eprintln!("mircc preview reload error:\n{err}");
                    }
                }
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ToggleAssets => {
                let _ = self.session.toggle_asset_browser();
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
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

    pub(crate) fn sync_models_if_needed(
        &mut self,
        models_hud: &mut ModelInspectorHudHandle,
        force: bool,
    ) {
        if !self.models_open {
            return;
        }
        let roots = self.session.inspect_models();
        let fp =
            ModelTreeController::compute_fingerprint(&roots, self.model_tree.editing_row_key());
        if !force && fp == self.model_tree.last_fingerprint {
            return;
        }
        self.model_tree.last_fingerprint = fp;
        let (badge, rows) = self.model_tree.build_rows(&roots);
        models_hud.sync_rows(badge, rows);
    }

    pub(crate) fn apply_model_action(
        &mut self,
        action: ModelUiAction,
        models_hud: &mut ModelInspectorHudHandle,
    ) {
        match action {
            ModelUiAction::RowOp(RowTapOp::None) => {}
            ModelUiAction::RowOp(RowTapOp::ToggleCollapse(key)) => {
                if !self.model_tree.collapsed_keys.remove(&key) {
                    self.model_tree.collapsed_keys.insert(key);
                }
                self.sync_models_if_needed(models_hud, true);
            }
            ModelUiAction::RowOp(RowTapOp::Edit { target, op }) => {
                // Ensure expanding container when adding items!
                match self.session.edit_model(&target, op) {
                    Ok(true) => {
                        self.sync_guest_pixels();
                        self.hud_dirty = true;
                    }
                    Ok(false) => {}
                    Err(err) => {
                        self.flash_note = Some((format!("Edit error: {err}"), 2_000_000_000));
                        self.hud_dirty = true;
                    }
                }
                self.sync_models_if_needed(models_hud, true);
            }
            ModelUiAction::RowOp(RowTapOp::Inline(session)) => {
                let title = session.title.clone();
                let init = session.initial_text.clone();
                self.model_tree.collapsed_keys.remove(&session.row_key);
                let doc = models_hud.editor_doc();
                if init.len() + 256 > doc.capacity() {
                    let _ = doc.set_capacity((init.len() + 256).max(4096));
                }
                let _ = doc.set_text(&init);
                self.model_tree.inline_edit = Some(session);
                models_hud.set_editor_banner(true, title, String::new());
                self.request_editor_focus = true;
                self.sync_models_if_needed(models_hud, true);
            }
            ModelUiAction::InlineTextChanged => {
                let Some(inline) = self.model_tree.inline_edit.clone() else {
                    return;
                };
                let text = models_hud.editor_doc().read(|s| s.to_string());
                if let Ok(true) = apply_inline_edit(&mut self.session, &inline, &text, true) {
                    models_hud.set_editing_error(String::new());
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                    self.sync_models_if_needed(models_hud, true);
                }
            }
            ModelUiAction::CommitInlineEdit => {
                let Some(inline) = self.model_tree.inline_edit.clone() else {
                    return;
                };
                let text = models_hud.editor_doc().read(|s| s.to_string());
                match apply_inline_edit(&mut self.session, &inline, &text, false) {
                    Ok(changed) => {
                        if changed {
                            self.sync_guest_pixels();
                            self.hud_dirty = true;
                        }
                        self.model_tree.inline_edit = None;
                        models_hud.set_editor_banner(false, String::new(), String::new());
                        self.clear_editor_focus = true;
                        self.sync_models_if_needed(models_hud, true);
                    }
                    Err(err) => {
                        models_hud.set_editing_error(err);
                    }
                }
            }
            ModelUiAction::CancelInlineEdit => {
                if let Some(inline) = self.model_tree.inline_edit.take()
                    && revert_inline_edit(&mut self.session, &inline)
                {
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                }
                models_hud.set_editor_banner(false, String::new(), String::new());
                self.clear_editor_focus = true;
                self.sync_models_if_needed(models_hud, true);
            }
        }
    }
}

fn format_diag(err: Option<&str>) -> (String, String) {
    let Some(err) = err else {
        return (String::new(), String::new());
    };
    let mut lines = err.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or(err);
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
