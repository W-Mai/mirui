//! Reactive HUD model (`PreviewHud`, `PreviewTabItem`), Guest pixel buffer
//! (`GuestFrameBuffer`), and host action/state coordinator (`SharedHostState`).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use mirui::anim::without_animation;
use mirui::core::model::ModelList;
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::types::{Fixed, PhysicalRect, Rect};

use super::models::{ModelTreeController, ModelUiAction};
use super::stage::{StageFrameKind, snap_stage_rect};
use super::style::{
    DIAG_BAR_HEIGHT, DIAG_DRAWER_EXTRA, DOCK_CLEARANCE, DOCK_KEY_GAP, DOCK_KEY_WIDTH,
    FREE_CARD_MARGIN, MODELS_PANEL_WIDTH, STAGE_PADDING, TOP_STRIP_HEIGHT,
};
use crate::preview::assets::{AssetBackdrop, AssetPixelSample, AssetZoom};
use crate::preview::config::{AssetKind, PreviewColorFormat, PreviewTheme};
use crate::preview::session::{PreviewMatrixTile, PreviewSession, ViewMode};
use crate::preview::watcher::FileWatcher;

/// Interactive actions dispatched by clicking Studio HUD controls or pressing shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudAction {
    SelectEntry(usize),
    PrevEntry,
    NextEntry,
    JumpFirstEntry,
    JumpLastEntry,
    ToggleLock,
    SelectFrame(StageFrameKind),
    ApplyPreset(u16, u16),
    RotateOrientation,
    TogglePixelGrid,
    ToggleInspector,
    ToggleModels,
    CancelModelEdit,
    ToggleHelp,
    ZoomIn,
    ZoomOut,
    ZoomResetFit,
    ZoomActualSize,
    ZoomToggleFitActual,
    SetAssetZoom(u16),
    CycleBackdrop,
    SetBackdrop(AssetBackdrop),
    ToggleAssetOverview,
    TogglePreviewMatrix,
    ToggleFormat,
    ToggleTheme,
    ToggleAudioMute,
    TogglePause,
    StepFrame,
    StepFramePrev,
    Reload,
    ToggleAssets,
    SaveSnapshot,
    ToggleDiagDetails,
    DismissOverlay,
}

/// One clickable `#[preview]` tab inside the top 36px preview strip.
#[mirui::model]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewTabItem {
    #[observe]
    pub index: usize,
    #[observe]
    pub name: String,
    #[observe]
    pub dim_label: String,
    #[observe]
    pub active: bool,
}

#[mirui::model]
impl PreviewTabItem {
    pub fn apply_spec(&mut self, next: PreviewTabItem) {
        if self.index != next.index {
            self.index = next.index;
        }
        if self.name != next.name {
            self.name = next.name;
        }
        if self.dim_label != next.dim_label {
            self.dim_label = next.dim_label;
        }
        if self.active != next.active {
            self.active = next.active;
        }
    }
}

/// One clickable `#[preview]` variant card inside the multi-preview Matrix panel.
#[mirui::model]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewMatrixTileItem {
    #[observe]
    pub index: usize,
    #[observe]
    pub name: String,
    #[observe]
    pub meta_label: String,
    #[observe]
    pub active: bool,
}

#[mirui::model]
impl PreviewMatrixTileItem {
    pub fn apply_spec(&mut self, next: PreviewMatrixTileItem) {
        if self.index != next.index {
            self.index = next.index;
        }
        if self.name != next.name {
            self.name = next.name;
        }
        if self.meta_label != next.meta_label {
            self.meta_label = next.meta_label;
        }
        if self.active != next.active {
            self.active = next.active;
        }
    }
}

/// Computed target stage layout & unified morphing chassis geometry pushed into [`PreviewHud`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StageTargets {
    pub vis_x: Fixed,
    pub vis_y: Fixed,
    pub vis_w: Fixed,
    pub vis_h: Fixed,
    pub grid_alpha: Fixed,
    pub bezel_alpha: Fixed,
    pub pad_l: Fixed,
    pub pad_t: Fixed,
    pub pad_r: Fixed,
    pub pad_b: Fixed,
    pub inset_l: Fixed,
    pub inset_t: Fixed,
    pub inset_r: Fixed,
    pub inset_b: Fixed,
    pub shell_radius: Fixed,
    pub screen_radius: Fixed,
    pub ring_w: Fixed,
    pub shell_alpha: Fixed,
    pub free_alpha: Fixed,
    pub custom_ticks_alpha: Fixed,
    pub pcb_t: Fixed,
    pub lip_alpha: Fixed,
    pub compact_alpha: Fixed,
    pub watch_alpha: Fixed,
    pub handheld_alpha: Fixed,
    pub bar_alpha: Fixed,
    pub frame_kind: StageFrameKind,
}

impl StageTargets {
    fn from_kind(
        vis_x: Fixed,
        vis_y: Fixed,
        vis_w: Fixed,
        vis_h: Fixed,
        grid_alpha: Fixed,
        bezel_alpha: Fixed,
        kind: StageFrameKind,
    ) -> Self {
        let g = kind.chassis_geometry(vis_w.to_f32(), vis_h.to_f32());
        let active = |k: StageFrameKind| {
            if kind == k && bezel_alpha > Fixed::ZERO {
                Fixed::ONE
            } else {
                Fixed::ZERO
            }
        };
        Self {
            vis_x,
            vis_y,
            vis_w,
            vis_h,
            grid_alpha,
            bezel_alpha,
            pad_l: g.pad_l,
            pad_t: g.pad_t,
            pad_r: g.pad_r,
            pad_b: g.pad_b,
            inset_l: g.inset_l,
            inset_t: g.inset_t,
            inset_r: g.inset_r,
            inset_b: g.inset_b,
            shell_radius: g.shell_radius,
            screen_radius: g.screen_radius,
            ring_w: g.ring_w,
            shell_alpha: g.shell_alpha,
            free_alpha: g.free_alpha,
            custom_ticks_alpha: g.custom_ticks_alpha,
            pcb_t: g.pcb_t,
            lip_alpha: g.lip_alpha,
            compact_alpha: active(StageFrameKind::Compact),
            watch_alpha: active(StageFrameKind::Watch),
            handheld_alpha: active(StageFrameKind::Handheld),
            bar_alpha: active(StageFrameKind::Bar),
            frame_kind: kind,
        }
    }
}

/// Plain snapshot of all [`PreviewHud`] fields pushed atomically on state change.
pub(crate) struct PreviewHudSnapshot {
    pub entry_label: String,
    pub entry_index_badge: String,
    pub has_multiple_entries: bool,
    pub use_inline_tabs: bool,
    pub tabs: Vec<PreviewTabItem>,
    pub preview_matrix_open: bool,
    pub preview_count_label: String,
    pub matrix_basis_label: String,
    pub matrix_card_width: Fixed,
    pub matrix_rev: u64,
    pub matrix_tiles: Vec<PreviewMatrixTileItem>,
    pub size_label: String,
    pub scale_label: String,
    pub is_rgb565: bool,
    pub stub_badge: String,
    pub flash_note: String,
    pub hover_label: String,
    pub hover_key: String,
    pub diag_summary: String,
    pub diag_details: String,
    pub diag_expanded: bool,
    pub theme_dark: bool,
    pub audio_muted: bool,
    pub paused: bool,
    pub locked: bool,
    pub hud_visible: bool,
    pub has_assets: bool,
    pub viewing_assets: bool,
    pub asset_overview: bool,
    pub can_overview: bool,
    pub asset_spatial: bool,
    pub is_animated: bool,
    pub asset_kind_badge: String,
    pub asset_spec_label: String,
    pub asset_zoom_label: String,
    pub backdrop_label: String,
    pub inspector_open: bool,
    pub models_open: bool,
    pub model_count_badge: String,
    pub help_open: bool,
    pub pixel_grid: bool,
    pub render_time_label: String,
    pub fb_ram_label: String,
    pub eyedropper_label: String,
    pub eyedropper_r: u8,
    pub eyedropper_g: u8,
    pub eyedropper_b: u8,
    pub eyedropper_active: bool,
    pub stage: StageTargets,
    pub picker_slider_visible: bool,
    pub picker_slider_x: Fixed,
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
    pub use_inline_tabs: bool,
    pub preview_tabs: mirui::model!(owned ModelList<PreviewTabItem>),
    #[observe]
    pub preview_matrix_open: bool,
    #[observe]
    pub preview_count_label: String,
    #[observe]
    pub matrix_basis_label: String,
    #[observe]
    pub matrix_card_width: Fixed,
    #[observe]
    pub matrix_rev: u64,
    pub matrix_tiles: mirui::model!(owned ModelList<PreviewMatrixTileItem>),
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
    pub asset_overview: bool,
    #[observe]
    pub can_overview: bool,
    #[observe]
    pub asset_spatial: bool,
    #[observe]
    pub is_animated: bool,
    #[observe]
    pub asset_kind_badge: String,
    #[observe]
    pub asset_spec_label: String,
    #[observe]
    pub asset_zoom_label: String,
    #[observe]
    pub backdrop_label: String,
    #[observe]
    pub inspector_open: bool,
    #[observe]
    pub models_open: bool,
    #[observe]
    pub model_count_badge: String,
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
    pub stage_vis_x: Fixed,
    #[observe]
    pub stage_vis_y: Fixed,
    #[observe]
    pub stage_vis_w: Fixed,
    #[observe]
    pub stage_vis_h: Fixed,
    #[observe]
    pub stage_grid_alpha: Fixed,
    #[observe]
    pub stage_bezel_alpha: Fixed,
    #[observe]
    pub stage_pad_l: Fixed,
    #[observe]
    pub stage_pad_t: Fixed,
    #[observe]
    pub stage_pad_r: Fixed,
    #[observe]
    pub stage_pad_b: Fixed,
    #[observe]
    pub stage_inset_l: Fixed,
    #[observe]
    pub stage_inset_t: Fixed,
    #[observe]
    pub stage_inset_r: Fixed,
    #[observe]
    pub stage_inset_b: Fixed,
    #[observe]
    pub stage_shell_radius: Fixed,
    #[observe]
    pub stage_screen_radius: Fixed,
    #[observe]
    pub stage_ring_w: Fixed,
    #[observe]
    pub stage_shell_alpha: Fixed,
    #[observe]
    pub stage_free_alpha: Fixed,
    #[observe]
    pub stage_custom_ticks_alpha: Fixed,
    #[observe]
    pub stage_pcb_t: Fixed,
    #[observe]
    pub stage_lip_alpha: Fixed,
    #[observe]
    pub stage_compact_alpha: Fixed,
    #[observe]
    pub stage_watch_alpha: Fixed,
    #[observe]
    pub stage_handheld_alpha: Fixed,
    #[observe]
    pub stage_bar_alpha: Fixed,
    #[observe]
    pub frame_kind: StageFrameKind,
    #[observe]
    pub picker_slider_visible: bool,
    #[observe]
    pub picker_slider_x: Fixed,
    #[observe]
    pub frame_rev: u64,
}

#[mirui::model]
impl PreviewHud {
    pub(crate) fn from_snapshot(snap: PreviewHudSnapshot) -> Self {
        let mut tab_list = ModelList::new();
        let _ = tab_list.reserve(snap.tabs.len());
        for tab in snap.tabs {
            let _ = tab_list.try_push(tab);
        }
        let mut matrix_list = ModelList::new();
        let _ = matrix_list.reserve(snap.matrix_tiles.len());
        for tile in snap.matrix_tiles {
            let _ = matrix_list.try_push(tile);
        }
        Self {
            entry_label: snap.entry_label,
            entry_index_badge: snap.entry_index_badge,
            has_multiple_entries: snap.has_multiple_entries,
            use_inline_tabs: snap.use_inline_tabs,
            preview_tabs: tab_list.into(),
            preview_matrix_open: snap.preview_matrix_open,
            preview_count_label: snap.preview_count_label,
            matrix_basis_label: snap.matrix_basis_label,
            matrix_card_width: snap.matrix_card_width,
            matrix_rev: snap.matrix_rev,
            matrix_tiles: matrix_list.into(),
            size_label: snap.size_label,
            scale_label: snap.scale_label,
            is_rgb565: snap.is_rgb565,
            stub_badge: snap.stub_badge,
            flash_note: snap.flash_note,
            hover_label: snap.hover_label,
            hover_key: snap.hover_key,
            diag_summary: snap.diag_summary,
            diag_details: snap.diag_details,
            diag_expanded: snap.diag_expanded,
            theme_dark: snap.theme_dark,
            audio_muted: snap.audio_muted,
            paused: snap.paused,
            locked: snap.locked,
            hud_visible: snap.hud_visible,
            has_assets: snap.has_assets,
            viewing_assets: snap.viewing_assets,
            asset_overview: snap.asset_overview,
            can_overview: snap.can_overview,
            asset_spatial: snap.asset_spatial,
            is_animated: snap.is_animated,
            asset_kind_badge: snap.asset_kind_badge,
            asset_spec_label: snap.asset_spec_label,
            asset_zoom_label: snap.asset_zoom_label,
            backdrop_label: snap.backdrop_label,
            inspector_open: snap.inspector_open,
            models_open: snap.models_open,
            model_count_badge: snap.model_count_badge,
            help_open: snap.help_open,
            pixel_grid: snap.pixel_grid,
            render_time_label: snap.render_time_label,
            fb_ram_label: snap.fb_ram_label,
            eyedropper_label: snap.eyedropper_label,
            eyedropper_r: snap.eyedropper_r,
            eyedropper_g: snap.eyedropper_g,
            eyedropper_b: snap.eyedropper_b,
            eyedropper_active: snap.eyedropper_active,
            stage_vis_x: snap.stage.vis_x,
            stage_vis_y: snap.stage.vis_y,
            stage_vis_w: snap.stage.vis_w,
            stage_vis_h: snap.stage.vis_h,
            stage_grid_alpha: snap.stage.grid_alpha,
            stage_bezel_alpha: snap.stage.bezel_alpha,
            stage_pad_l: snap.stage.pad_l,
            stage_pad_t: snap.stage.pad_t,
            stage_pad_r: snap.stage.pad_r,
            stage_pad_b: snap.stage.pad_b,
            stage_inset_l: snap.stage.inset_l,
            stage_inset_t: snap.stage.inset_t,
            stage_inset_r: snap.stage.inset_r,
            stage_inset_b: snap.stage.inset_b,
            stage_shell_radius: snap.stage.shell_radius,
            stage_screen_radius: snap.stage.screen_radius,
            stage_ring_w: snap.stage.ring_w,
            stage_shell_alpha: snap.stage.shell_alpha,
            stage_free_alpha: snap.stage.free_alpha,
            stage_custom_ticks_alpha: snap.stage.custom_ticks_alpha,
            stage_pcb_t: snap.stage.pcb_t,
            stage_lip_alpha: snap.stage.lip_alpha,
            stage_compact_alpha: snap.stage.compact_alpha,
            stage_watch_alpha: snap.stage.watch_alpha,
            stage_handheld_alpha: snap.stage.handheld_alpha,
            stage_bar_alpha: snap.stage.bar_alpha,
            frame_kind: snap.stage.frame_kind,
            picker_slider_visible: snap.picker_slider_visible,
            picker_slider_x: snap.picker_slider_x,
            frame_rev: 0,
        }
    }

    pub(crate) fn apply_snapshot(&mut self, next: PreviewHudSnapshot, bump_frame: bool) {
        macro_rules! set_if_changed {
            ($field:ident) => {
                if self.$field != next.$field {
                    self.$field = next.$field;
                }
            };
        }
        set_if_changed!(entry_label);
        set_if_changed!(entry_index_badge);
        set_if_changed!(has_multiple_entries);
        set_if_changed!(use_inline_tabs);
        set_if_changed!(preview_matrix_open);
        set_if_changed!(preview_count_label);
        set_if_changed!(matrix_basis_label);
        set_if_changed!(matrix_card_width);
        set_if_changed!(matrix_rev);
        set_if_changed!(size_label);
        set_if_changed!(scale_label);
        set_if_changed!(is_rgb565);
        set_if_changed!(stub_badge);
        set_if_changed!(flash_note);
        set_if_changed!(hover_label);
        set_if_changed!(hover_key);
        set_if_changed!(diag_summary);
        set_if_changed!(diag_details);
        set_if_changed!(diag_expanded);
        set_if_changed!(theme_dark);
        set_if_changed!(audio_muted);
        set_if_changed!(paused);
        set_if_changed!(locked);
        set_if_changed!(hud_visible);
        set_if_changed!(has_assets);
        set_if_changed!(viewing_assets);
        set_if_changed!(asset_overview);
        set_if_changed!(can_overview);
        set_if_changed!(asset_spatial);
        set_if_changed!(is_animated);
        set_if_changed!(asset_kind_badge);
        set_if_changed!(asset_spec_label);
        set_if_changed!(asset_zoom_label);
        set_if_changed!(backdrop_label);
        set_if_changed!(inspector_open);
        set_if_changed!(models_open);
        set_if_changed!(model_count_badge);
        set_if_changed!(help_open);
        set_if_changed!(pixel_grid);
        set_if_changed!(render_time_label);
        set_if_changed!(fb_ram_label);
        set_if_changed!(eyedropper_label);
        set_if_changed!(eyedropper_r);
        set_if_changed!(eyedropper_g);
        set_if_changed!(eyedropper_b);
        set_if_changed!(eyedropper_active);
        set_if_changed!(picker_slider_visible);
        set_if_changed!(picker_slider_x);
        self.set_stage_targets(next.stage);

        let same_tabs = self.preview_tabs.len() == next.tabs.len()
            && self
                .preview_tabs
                .iter()
                .zip(next.tabs.iter())
                .all(|(cur, spec)| cur.index() == spec.index);
        if same_tabs {
            for (idx, spec) in next.tabs.into_iter().enumerate() {
                if let Some(tab) = self.preview_tabs.get_mut(idx) {
                    tab.apply_spec(spec);
                }
            }
        } else {
            self.preview_tabs.clear();
            let _ = self.preview_tabs.reserve(next.tabs.len());
            for spec in next.tabs {
                let _ = self.preview_tabs.try_push(spec);
            }
        }

        let same_tiles = self.matrix_tiles.len() == next.matrix_tiles.len()
            && self
                .matrix_tiles
                .iter()
                .zip(next.matrix_tiles.iter())
                .all(|(cur, spec)| cur.index() == spec.index);
        if same_tiles {
            for (idx, spec) in next.matrix_tiles.into_iter().enumerate() {
                if let Some(tile) = self.matrix_tiles.get_mut(idx) {
                    tile.apply_spec(spec);
                }
            }
        } else {
            self.matrix_tiles.clear();
            let _ = self.matrix_tiles.reserve(next.matrix_tiles.len());
            for spec in next.matrix_tiles {
                let _ = self.matrix_tiles.try_push(spec);
            }
        }

        if bump_frame {
            self.frame_rev = self.frame_rev.wrapping_add(1);
        }
    }

    pub(crate) fn set_stage_targets(&mut self, stage: StageTargets) {
        macro_rules! sync_field {
            ($dst:ident, $src:ident) => {
                if self.$dst != stage.$src {
                    self.$dst = stage.$src;
                }
            };
        }
        sync_field!(stage_vis_x, vis_x);
        sync_field!(stage_vis_y, vis_y);
        sync_field!(stage_vis_w, vis_w);
        sync_field!(stage_vis_h, vis_h);
        sync_field!(stage_grid_alpha, grid_alpha);
        sync_field!(stage_bezel_alpha, bezel_alpha);
        sync_field!(stage_pad_l, pad_l);
        sync_field!(stage_pad_t, pad_t);
        sync_field!(stage_pad_r, pad_r);
        sync_field!(stage_pad_b, pad_b);
        sync_field!(stage_inset_l, inset_l);
        sync_field!(stage_inset_t, inset_t);
        sync_field!(stage_inset_r, inset_r);
        sync_field!(stage_inset_b, inset_b);
        sync_field!(stage_shell_radius, shell_radius);
        sync_field!(stage_screen_radius, screen_radius);
        sync_field!(stage_ring_w, ring_w);
        sync_field!(stage_shell_alpha, shell_alpha);
        sync_field!(stage_free_alpha, free_alpha);
        sync_field!(stage_custom_ticks_alpha, custom_ticks_alpha);
        sync_field!(stage_pcb_t, pcb_t);
        sync_field!(stage_lip_alpha, lip_alpha);
        sync_field!(stage_compact_alpha, compact_alpha);
        sync_field!(stage_watch_alpha, watch_alpha);
        sync_field!(stage_handheld_alpha, handheld_alpha);
        sync_field!(stage_bar_alpha, bar_alpha);
        sync_field!(frame_kind, frame_kind);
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

    pub fn set_asset_zoom_label(&mut self, label: String) {
        if self.asset_zoom_label != label {
            self.asset_zoom_label = label;
        }
    }

    pub fn set_asset_spec_label(&mut self, label: String) {
        if self.asset_spec_label != label {
            self.asset_spec_label = label;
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

    pub(crate) fn update_rect_from_session(
        &mut self,
        session: &mut PreviewSession,
        damage: PhysicalRect,
    ) -> bool {
        let mut ok = false;
        let _ = self.pixels.update(|dst| {
            ok = session.copy_guest_rgba_rect(dst, self.width, self.height, damage);
        });
        ok
    }

    pub(crate) fn texture(&self) -> &Texture<'static> {
        &self.texture
    }
}

pub(crate) struct SharedHostState {
    pub(crate) session: PreviewSession,
    pub(crate) frame: Option<GuestFrameBuffer>,
    pub(crate) guest_rect: Rect,
    /// Stage-local `GuestViewportView` rect & corner radius sampled in `PreRender`
    /// directly from post-animation `Style` so `StageDotGridView` gets exact
    /// same-frame occlusion across both morph frames and OS window drag-resizes.
    pub(crate) live_guest_local_rect: Option<Rect>,
    pub(crate) live_screen_radius: Fixed,
    pub(crate) viewport_size: (Fixed, Fixed),
    pub(crate) stage_target_rect: Rect,
    /// Brief debounce timer (ns) active during continuous OS window drag-resize
    /// so cached hardware artwork scales smoothly without rebuilding on every drag pixel.
    pub(crate) resize_art_hold_ns: u64,
    pub(crate) stage_size: (u16, u16),
    pub(crate) scale: u8,
    pub(crate) frame_kind: StageFrameKind,
    pub(crate) hud_visible: bool,
    pub(crate) diag_expanded: bool,
    pub(crate) inspector_open: bool,
    pub(crate) models_open: bool,
    pub(crate) help_open: bool,
    pub(crate) preview_matrix_open: bool,
    pub(crate) matrix_tiles: Vec<PreviewMatrixTile>,
    pub(crate) matrix_cache_key: Option<(u32, PreviewTheme, PreviewColorFormat)>,
    pub(crate) matrix_rev: u64,
    pub(crate) pixel_grid: bool,
    pub(crate) watcher: Option<FileWatcher>,
    pub(crate) flash_note: Option<(String, u64)>,
    pub(crate) hovered_hint: Option<(&'static str, &'static str)>,
    pub(crate) eyedropper: Option<(u16, u16, u8, u8, u8)>,
    pub(crate) last_asset_hover: Option<AssetPixelSample>,
    pub(crate) cursor_pointer: bool,
    pub(crate) pending_actions: Vec<HudAction>,
    pub(crate) pending_model_actions: Vec<ModelUiAction>,
    pub(crate) model_tree: ModelTreeController,
    pub(crate) hud_dirty: bool,
    pub(crate) applied_host_theme: PreviewTheme,
    pub(crate) models_dirty: bool,
    pub(crate) model_sync_accum_ns: u64,
    pub(crate) request_editor_focus: bool,
    pub(crate) clear_editor_focus: bool,
    pub(crate) hover_dirty: bool,
    pub(crate) eyedropper_dirty: bool,
    pub(crate) frame_dirty: bool,
    pub(crate) pending_guest_damage: PhysicalRect,
    pub(crate) guest_input_pending: bool,
    pub(crate) title_dirty: bool,
}

impl SharedHostState {
    /// Construct a fresh [`SharedHostState`] with consistent initial `frame_kind`
    /// and zeroed transient flags.
    pub(crate) fn new(
        session: PreviewSession,
        frame: Option<GuestFrameBuffer>,
        stage_size: (u16, u16),
        scale: u8,
        hud_visible: bool,
    ) -> Self {
        let (gw, gh) = session.logical_size();
        let frame_kind = if session.is_size_locked() && !session.is_asset_mode() {
            StageFrameKind::Custom
        } else {
            StageFrameKind::Free
        };
        let initial_theme = session.theme();
        let mut this = Self {
            session,
            frame,
            guest_rect: Rect::new(0, 0, gw, gh),
            live_guest_local_rect: None,
            live_screen_radius: Fixed::ZERO,
            viewport_size: (
                Fixed::from_int(i32::from(gw)),
                Fixed::from_int(i32::from(gh)),
            ),
            stage_target_rect: Rect::ZERO,
            resize_art_hold_ns: 0,
            stage_size,
            scale: scale.clamp(1, 6),
            frame_kind,
            hud_visible,
            diag_expanded: false,
            inspector_open: false,
            models_open: false,
            help_open: false,
            preview_matrix_open: false,
            matrix_tiles: Vec::new(),
            matrix_cache_key: None,
            matrix_rev: 0,
            pixel_grid: false,
            watcher: None,
            flash_note: None,
            hovered_hint: None,
            eyedropper: None,
            last_asset_hover: None,
            cursor_pointer: false,
            pending_actions: Vec::new(),
            pending_model_actions: Vec::new(),
            model_tree: ModelTreeController::default(),
            hud_dirty: false,
            applied_host_theme: initial_theme,
            models_dirty: false,
            model_sync_accum_ns: 0,
            request_editor_focus: false,
            clear_editor_focus: false,
            hover_dirty: false,
            eyedropper_dirty: false,
            frame_dirty: false,
            pending_guest_damage: PhysicalRect::EMPTY,
            guest_input_pending: false,
            title_dirty: false,
        };
        let targets = this.compute_stage_targets();
        this.record_stage_target_rect(targets);
        this.guest_rect = this.stage_target_rect;
        this.viewport_size = (targets.vis_w, targets.vis_h);
        this
    }

    pub(crate) fn sync_guest_pixels(&mut self) {
        let (w, h, rgba) = self.session.guest_rgba_pixels();
        if let Some(frame) = self.frame.as_mut() {
            frame.update(w, h, rgba);
        } else {
            self.frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        }
        self.pending_guest_damage = PhysicalRect::EMPTY;
        self.frame_dirty = true;
    }

    pub(crate) fn sync_guest_damage(&mut self, damage: PhysicalRect) {
        if damage.is_empty() {
            return;
        }
        let updated = self
            .frame
            .as_mut()
            .is_some_and(|frame| frame.update_rect_from_session(&mut self.session, damage));
        if updated {
            self.pending_guest_damage = self.pending_guest_damage.union(damage);
        } else {
            self.sync_guest_pixels();
        }
    }

    pub(crate) fn guest_damage_to_local_rect(&self, damage: PhysicalRect) -> Option<Rect> {
        let (vw_fixed, vh_fixed) = self.effective_viewport_size();
        if damage.is_empty() || vw_fixed <= Fixed::ZERO || vh_fixed <= Fixed::ZERO {
            return None;
        }
        let (gw, gh) = self.session.logical_size();
        let vw = vw_fixed.to_f32();
        let vh = vh_fixed.to_f32();
        let sx = vw / f32::from(gw.max(1));
        let sy = vh / f32::from(gh.max(1));
        let x0 = (f32::from(damage.x()) * sx - 1.0).floor().max(0.0);
        let y0 = (f32::from(damage.y()) * sy - 1.0).floor().max(0.0);
        let x1 = (f32::from(damage.right()) * sx + 1.0).ceil().min(vw);
        let y1 = (f32::from(damage.bottom()) * sy + 1.0).ceil().min(vh);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Rect::new(
            Fixed::from_f32(x0),
            Fixed::from_f32(y0),
            Fixed::from_f32(x1 - x0),
            Fixed::from_f32(y1 - y0),
        ))
    }

    /// Flush coalesced Guest pixel damage and HUD/eyedropper state into
    /// [`PreviewHud`] before Host paints so interactive inputs present in the
    /// exact same vsync frame with zero 1-frame latency. Returns any partial
    /// Guest damage rect that should be submitted via `Commands::invalidate_local_rect`.
    pub(crate) fn flush_guest_and_hud_to_host(
        &mut self,
        display_size: (u16, u16),
        hud: &mut PreviewHudHandle,
    ) -> Option<PhysicalRect> {
        if self.guest_input_pending {
            self.guest_input_pending = false;
            let damage = self.session.step_after_input();
            if let Some(selected) = self.session.take_pending_overview_select()
                && self.session.select_asset(selected).is_ok()
            {
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            } else if !damage.is_empty() {
                self.sync_guest_damage(damage);
            }
            if self.session.is_asset_spatial() {
                let cur = self.session.asset_hovered_pixel();
                if self.last_asset_hover != cur {
                    self.last_asset_hover = cur;
                    self.eyedropper_dirty = true;
                }
            }
        }

        let hud_dirty = core::mem::take(&mut self.hud_dirty);
        let hover_dirty = core::mem::take(&mut self.hover_dirty);
        let eyedropper_dirty = core::mem::take(&mut self.eyedropper_dirty);
        let frame_dirty = core::mem::take(&mut self.frame_dirty);
        let damage = core::mem::replace(&mut self.pending_guest_damage, PhysicalRect::EMPTY);

        if hud_dirty {
            let next_stage = (
                display_size.0.saturating_sub(self.chrome_width()).max(1),
                display_size.1.saturating_sub(self.chrome_height()).max(1),
            );
            if self.stage_size != next_stage {
                self.stage_size = next_stage;
            }
            self.push_hud_with_frame(hud, frame_dirty);
        } else {
            if hover_dirty {
                let (label, key) = self
                    .hovered_hint
                    .map(|(l, k)| (l.to_string(), k.to_string()))
                    .unwrap_or_default();
                hud.set_hover_hint(label, key);
            }
            if eyedropper_dirty {
                self.push_eyedropper(hud);
            }
            if frame_dirty {
                hud.bump_frame();
            }
        }

        (!frame_dirty && !damage.is_empty()).then_some(damage)
    }

    pub(crate) fn window_title(&self) -> String {
        let file = self
            .session
            .config()
            .input
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("preview");
        if self.session.is_asset_overview() {
            return format!(
                "mircc preview · {file} — All Assets ({} items)",
                self.session.assets().len()
            );
        }
        if let Some(asset) = self.session.active_asset() {
            return format!(
                "mircc preview · {file} — {} ({})",
                asset.name,
                self.session.status_label()
            );
        }
        let (w, h) = self.session.logical_size();
        format!(
            "mircc preview · {file} — {} ({w}×{h} {})",
            self.session.status_label(),
            self.session.format().as_str()
        )
    }

    fn entry_display(&self) -> (String, String, bool, bool, Vec<PreviewTabItem>) {
        match self.session.view_mode() {
            ViewMode::Module => {
                let entries = self.session.entries();
                let total = entries.len();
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
                let use_inline = total > 0 && total <= 5;
                let tabs = if use_inline {
                    let (cur_w, cur_h) = self.session.logical_size();
                    entries
                        .iter()
                        .enumerate()
                        .map(|(i, e)| {
                            let active = i == idx;
                            let (tw, th) = if active {
                                (cur_w, cur_h)
                            } else {
                                (e.width, e.height)
                            };
                            PreviewTabItem {
                                index: i,
                                name: e.name.clone(),
                                dim_label: format!("{tw}×{th}"),
                                active,
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (name, badge, total > 1, use_inline, tabs)
            }
            ViewMode::Asset(idx) => {
                let total = self.session.assets().len();
                if self.session.is_asset_overview() {
                    return (
                        "All Assets".to_string(),
                        format!("{total}"),
                        total > 1,
                        false,
                        Vec::new(),
                    );
                }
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
                        if total == 1 && is_default {
                            file_stem.unwrap_or(&a.name).to_string()
                        } else {
                            a.name.clone()
                        }
                    })
                    .unwrap_or_else(|| self.session.status_label().to_string());
                let badge = if total > 1 {
                    format!("{}/{total}", idx + 1)
                } else {
                    String::new()
                };
                (name, badge, total > 1, false, Vec::new())
            }
        }
    }

    fn asset_badges(&self) -> (String, String) {
        if !self.session.is_asset_mode() {
            return (String::new(), String::new());
        }
        if self.session.is_asset_overview() {
            return (
                "ASSETS".to_string(),
                format!("{} items", self.session.assets().len()),
            );
        }
        let Some(asset) = self.session.active_asset() else {
            return (String::new(), String::new());
        };
        let kind = asset.kind.label().to_string();
        let size_str = if asset.byte_len < 1024 {
            format!("{} B", asset.byte_len)
        } else if asset.byte_len < 1024 * 1024 {
            format!("{:.1} KB", asset.byte_len as f64 / 1024.0)
        } else {
            format!("{:.2} MB", asset.byte_len as f64 / (1024.0 * 1024.0))
        };
        let spec = if asset.kind == AssetKind::Frames
            && let Some((cur, total, fps)) = self.session.asset_frame_status()
        {
            match (asset.width, asset.height) {
                (Some(w), Some(h)) => format!("{w}×{h} · {cur}/{total} · {fps:.1}fps"),
                _ => format!("{cur}/{total} · {fps:.1}fps"),
            }
        } else {
            format!("{} · {size_str}", asset.detail)
        };
        (kind, spec)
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
        let (eye_label, er, eg, eb, eye_active) = if self.session.is_asset_spatial() {
            match self.session.asset_hovered_pixel() {
                Some(s) if s.a == 0 => (format!("Transparent · ({},{})", s.x, s.y), 0, 0, 0, true),
                Some(s) if s.a < 255 => (
                    format!(
                        "#{:02X}{:02X}{:02X} α{} ({},{})",
                        s.r, s.g, s.b, s.a, s.x, s.y
                    ),
                    s.r,
                    s.g,
                    s.b,
                    true,
                ),
                Some(s) => (
                    format!("#{:02X}{:02X}{:02X} ({},{})", s.r, s.g, s.b, s.x, s.y),
                    s.r,
                    s.g,
                    s.b,
                    true,
                ),
                None => ("Pick".to_string(), 0, 0, 0, false),
            }
        } else {
            match self.eyedropper {
                Some((x, y, r, g, b)) => {
                    (format!("#{r:02X}{g:02X}{b:02X} ({x},{y})"), r, g, b, true)
                }
                None => ("Pick".to_string(), 0, 0, 0, false),
            }
        };
        (render_time, fb_ram, eye_label, er, eg, eb, eye_active)
    }

    pub(crate) fn update_eyedropper(&mut self, guest_pos: Option<(Fixed, Fixed)>) {
        if self.session.is_asset_spatial() {
            return;
        }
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

    /// Logical Guest size when unlocked (`Free` mode): reserves comfortable
    /// margin & bottom floating-dock clearance in UI mode when HUD is visible,
    /// and fills 100% of the stage in pure Asset mode or when HUD is hidden (`Tab`).
    pub(crate) fn free_guest_target_size(&self) -> (u16, u16) {
        let (sw, sh) = self.stage_size;
        if self.hud_visible && !self.session.is_asset_mode() {
            let m = FREE_CARD_MARGIN as u16;
            let bot = DOCK_CLEARANCE as u16;
            (
                sw.saturating_sub(m * 2).max(64),
                sh.saturating_sub(m + bot).max(64),
            )
        } else {
            (sw.max(1), sh.max(1))
        }
    }

    /// Target stage & unified morphing chassis geometry driven through mirui's
    /// declarative `animate: (... = STAGE_MORPH)` property animation pool.
    pub(crate) fn compute_stage_targets(&self) -> StageTargets {
        let stage_w = f32::from(self.stage_size.0.max(1));
        let stage_h = f32::from(self.stage_size.1.max(1));

        // Pure Asset mode (`IMAGE` / `FRAMES` / `VECTOR` / `FONT` / Overview):
        // full-bleed checkerboard/canvas behind the frosted floating dock.
        if self.session.is_asset_mode() {
            return StageTargets::from_kind(
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::from_f32(stage_w),
                Fixed::from_f32(stage_h),
                Fixed::ZERO,
                Fixed::ZERO,
                StageFrameKind::Free,
            );
        }

        if !self.session.is_size_locked() {
            if !self.hud_visible {
                return StageTargets::from_kind(
                    Fixed::ZERO,
                    Fixed::ZERO,
                    Fixed::from_f32(stage_w),
                    Fixed::from_f32(stage_h),
                    Fixed::ZERO,
                    Fixed::ZERO,
                    StageFrameKind::Free,
                );
            }
            let (fw, fh) = self.free_guest_target_size();
            let vis_w = f32::from(fw);
            let vis_h = f32::from(fh);
            let vis_x = ((stage_w - vis_w) * 0.5).floor().max(0.0);
            let vis_y = (FREE_CARD_MARGIN as f32).min((stage_h - vis_h).max(0.0));
            return StageTargets::from_kind(
                Fixed::from_f32(vis_x),
                Fixed::from_f32(vis_y),
                Fixed::from_f32(vis_w),
                Fixed::from_f32(vis_h),
                Fixed::ONE,
                Fixed::ONE,
                StageFrameKind::Free,
            );
        }

        // Locked UI frame (`Compact` / `Watch` / `Handheld` / `Bar` / `Custom`).
        let kind = match self.frame_kind {
            StageFrameKind::Free => StageFrameKind::Custom,
            other => other,
        };
        let (gw, gh) = self.session.logical_size();
        let gw_f = f32::from(gw.max(1));
        let gh_f = f32::from(gh.max(1));
        let side_pad = STAGE_PADDING as f32;
        let top_pad = STAGE_PADDING as f32;
        let bottom_pad = if self.hud_visible {
            DOCK_CLEARANCE as f32
        } else {
            STAGE_PADDING as f32
        };

        let desired_scale = f32::from(self.scale.max(1));
        // Estimate total outer surround (housing + protruding hardware clearance)
        // at desired scale, then refine once for exact stage fit.
        let mut eff_scale = desired_scale;
        for _ in 0..2 {
            let (sl, st, sr, sb) = kind.total_insets(gw_f * eff_scale, gh_f * eff_scale);
            let avail_w = (stage_w - side_pad * 2.0 - sl - sr).max(24.0);
            let avail_h = (stage_h - top_pad - bottom_pad - st - sb).max(24.0);
            let max_fit = (avail_w / gw_f).min(avail_h / gh_f).max(0.1);
            eff_scale = desired_scale.min(max_fit);
        }
        let vis_w = (gw_f * eff_scale).round().min(stage_w).max(1.0);
        let vis_h = (gh_f * eff_scale).round().min(stage_h).max(1.0);
        let (sl, st, sr, sb) = kind.total_insets(vis_w, vis_h);
        let total_w = vis_w + sl + sr;
        let total_h = vis_h + st + sb;
        let usable_h = (stage_h - bottom_pad).max(total_h);
        let vis_x = (((stage_w - total_w) * 0.5) + sl).floor().max(0.0);
        let vis_y = (((usable_h - total_h) * 0.5) + st).floor().max(0.0);

        StageTargets::from_kind(
            Fixed::from_f32(vis_x),
            Fixed::from_f32(vis_y),
            Fixed::from_f32(vis_w),
            Fixed::from_f32(vis_h),
            if self.hud_visible {
                Fixed::ONE
            } else {
                Fixed::ZERO
            },
            Fixed::ONE,
            kind,
        )
    }

    /// Snap stage targets immediately without spring animation (used during
    /// continuous OS window-edge drag resizing so dragging has zero lag).
    pub(crate) fn push_stage_targets_immediate(&mut self, hud: &mut PreviewHudHandle) {
        let targets = self.compute_stage_targets();
        self.record_stage_target_rect(targets);
        without_animation(|| {
            hud.set_stage_targets(targets);
        });
    }

    fn record_stage_target_rect(&mut self, targets: StageTargets) {
        let top_y = Fixed::from_int(i32::from(if self.hud_visible {
            TOP_STRIP_HEIGHT as u16
        } else {
            0
        }));
        self.stage_target_rect = snap_stage_rect(Rect::new(
            targets.vis_x,
            targets.vis_y + top_y,
            targets.vis_w,
            targets.vis_h,
        ));
    }

    pub(crate) fn ensure_matrix_tiles_fresh(&mut self) {
        if !self.preview_matrix_open || self.session.is_asset_mode() {
            return;
        }
        if self.session.entries().len() <= 1 {
            self.preview_matrix_open = false;
            return;
        }
        let key = (
            self.session.reload_count(),
            self.session.theme(),
            self.session.format(),
        );
        if self.matrix_cache_key != Some(key) {
            self.matrix_tiles = self.session.capture_preview_matrix_tiles();
            self.matrix_cache_key = Some(key);
            self.matrix_rev = self.matrix_rev.wrapping_add(1);
        }
    }

    fn matrix_card_width(&self) -> Fixed {
        let inner_w = i32::from(self.stage_size.0).saturating_sub(28).max(180);
        let cols = ((inner_w + 12) / (212 + 12)).clamp(1, 5);
        let card_w = ((inner_w - (cols - 1) * 12) / cols).max(176);
        Fixed::from_int(card_w)
    }

    pub(crate) fn build_hud_snapshot(&self) -> PreviewHudSnapshot {
        let (w, h) = self.session.logical_size();
        let (entry_label, entry_index_badge, has_multiple_entries, use_inline_tabs, tabs) =
            self.entry_display();
        let (diag_summary, diag_details) = format_diag(self.session.last_error());
        let (hover_label, hover_key) = self
            .hovered_hint
            .map(|(l, k)| (l.to_string(), k.to_string()))
            .unwrap_or_default();
        let (render_time_label, fb_ram_label, eyedropper_label, er, eg, eb, eye_active) =
            self.telemetry_labels();
        let (asset_kind_badge, asset_spec_label) = self.asset_badges();
        let stage = self.compute_stage_targets();
        let (picker_slider_visible, picker_slider_x) = match stage.frame_kind.picker_index() {
            Some(idx) => (
                true,
                Fixed::from_int(2 + (idx as i32) * (DOCK_KEY_WIDTH + DOCK_KEY_GAP)),
            ),
            None => (false, Fixed::from_int(2)),
        };
        let model_count = if self.session.is_asset_mode() {
            0
        } else {
            self.session.inspect_models().len()
        };
        let model_count_badge = if model_count > 0 {
            model_count.to_string()
        } else {
            String::new()
        };
        let total_previews = if self.session.is_asset_mode() {
            0
        } else {
            self.session.entries().len()
        };
        let preview_matrix_open = self.preview_matrix_open && total_previews > 1;
        let preview_count_label = if total_previews > 1 {
            total_previews.to_string()
        } else {
            String::new()
        };
        let matrix_basis_label = if total_previews > 1 {
            format!("{total_previews} declared #[preview] variants · click any tile to inspect")
        } else {
            String::new()
        };
        let active_idx = self.session.active_entry_index();
        let matrix_tiles = if preview_matrix_open {
            self.matrix_tiles
                .iter()
                .map(|tile| PreviewMatrixTileItem {
                    index: tile.index,
                    name: tile.name.clone(),
                    meta_label: format!("{}×{} · {}", tile.width, tile.height, tile.theme_label),
                    active: tile.index == active_idx,
                })
                .collect()
        } else {
            Vec::new()
        };
        PreviewHudSnapshot {
            entry_label,
            entry_index_badge,
            has_multiple_entries,
            use_inline_tabs,
            tabs,
            preview_matrix_open,
            preview_count_label,
            matrix_basis_label,
            matrix_card_width: self.matrix_card_width(),
            matrix_rev: self.matrix_rev,
            matrix_tiles,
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
            viewing_assets: self.session.is_asset_mode(),
            asset_overview: self.session.is_asset_overview(),
            can_overview: self.session.can_toggle_asset_overview(),
            asset_spatial: self.session.is_asset_spatial(),
            is_animated: self.session.is_animated_view(),
            asset_kind_badge,
            asset_spec_label,
            asset_zoom_label: self.session.asset_zoom_label(),
            backdrop_label: self.session.asset_backdrop().label().to_string(),
            inspector_open: self.inspector_open,
            models_open: self.models_open && !self.session.is_asset_mode(),
            model_count_badge,
            help_open: self.help_open,
            pixel_grid: self.pixel_grid,
            render_time_label,
            fb_ram_label,
            eyedropper_label,
            eyedropper_r: er,
            eyedropper_g: eg,
            eyedropper_b: eb,
            eyedropper_active: eye_active,
            stage,
            picker_slider_visible,
            picker_slider_x,
        }
    }

    pub(crate) fn build_hud_model(&mut self) -> PreviewHud {
        let snap = self.build_hud_snapshot();
        self.record_stage_target_rect(snap.stage);
        PreviewHud::from_snapshot(snap)
    }

    pub(crate) fn push_hud(&mut self, hud: &mut PreviewHudHandle) {
        let snap = self.build_hud_snapshot();
        self.record_stage_target_rect(snap.stage);
        hud.apply_snapshot(snap, true);
    }

    pub(crate) fn push_hud_with_frame(&mut self, hud: &mut PreviewHudHandle, bump_frame: bool) {
        let snap = self.build_hud_snapshot();
        self.record_stage_target_rect(snap.stage);
        hud.apply_snapshot(snap, bump_frame);
    }

    pub(crate) fn push_eyedropper(&self, hud: &mut PreviewHudHandle) {
        let (_, _, eye_label, er, eg, eb, eye_active) = self.telemetry_labels();
        hud.set_eyedropper(eye_label, er, eg, eb, eye_active);
        if self.session.is_asset_spatial() {
            hud.set_asset_zoom_label(self.session.asset_zoom_label());
            let (_, spec) = self.asset_badges();
            hud.set_asset_spec_label(spec);
        }
    }

    pub(crate) fn chrome_width(&self) -> u16 {
        if self.hud_visible && self.models_open && !self.session.is_asset_mode() {
            (MODELS_PANEL_WIDTH + 1) as u16
        } else {
            0
        }
    }

    /// Vertical height reserved outside the stage (top 36px preview strip +
    /// optional diagnostic drawer; dock, inspector, and shortcuts float over
    /// the stage without squeezing it).
    pub(crate) fn chrome_height(&self) -> u16 {
        let top_h = if self.hud_visible {
            TOP_STRIP_HEIGHT as u16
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
        top_h + diag_h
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
        let path = if self.session.is_asset_mode()
            && !self.session.is_asset_overview()
            && let Some(asset) = self.session.active_asset()
        {
            PathBuf::from(format!("{stem}-{}.png", asset.name))
        } else {
            PathBuf::from(format!("{stem}-preview-{stamp}.png"))
        };
        match self.session.export_interactive_snapshot(&path) {
            Ok(Some((w, h))) => {
                self.flash_note =
                    Some((format!("Saved {} ({w}×{h})", path.display()), 2_400_000_000));
            }
            Ok(None) => {
                self.flash_note = Some((format!("Saved {}", path.display()), 2_400_000_000));
            }
            Err(err) => {
                self.flash_note = Some((format!("Snap failed: {err}"), 3_000_000_000));
            }
        }
        self.hud_dirty = true;
    }

    fn sync_frame_kind_after_entry_switch(&mut self) {
        if self.session.is_asset_mode() || !self.session.is_size_locked() {
            self.frame_kind = StageFrameKind::Free;
        } else {
            self.frame_kind = StageFrameKind::Custom;
        }
    }

    pub(crate) fn apply_action(&mut self, action: HudAction) {
        match action {
            HudAction::SelectEntry(index) => {
                if self.session.select_entry(index).is_ok() {
                    self.preview_matrix_open = false;
                    self.sync_frame_kind_after_entry_switch();
                    self.sync_guest_pixels();
                    self.model_tree.invalidate();
                    self.models_dirty = true;
                    self.hud_dirty = true;
                    self.title_dirty = true;
                }
            }
            HudAction::PrevEntry => {
                let _ = self.session.step_entry(-1);
                self.sync_frame_kind_after_entry_switch();
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::NextEntry => {
                let _ = self.session.step_entry(1);
                self.sync_frame_kind_after_entry_switch();
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::JumpFirstEntry => {
                let _ = self.session.jump_entry_edge(false);
                self.sync_frame_kind_after_entry_switch();
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::JumpLastEntry => {
                let _ = self.session.jump_entry_edge(true);
                self.sync_frame_kind_after_entry_switch();
                self.sync_guest_pixels();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ToggleLock => {
                if self.session.is_asset_mode() {
                    return;
                }
                self.session.toggle_size_lock();
                if self.session.is_size_locked() {
                    let (w, h) = self.session.logical_size();
                    self.frame_kind = StageFrameKind::from_preset_size(w, h);
                } else {
                    self.frame_kind = StageFrameKind::Free;
                    let (fw, fh) = self.free_guest_target_size();
                    self.session.resize_guest(fw, fh);
                    self.sync_guest_pixels();
                }
                self.frame_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::SelectFrame(kind) => {
                if self.session.is_asset_mode() {
                    return;
                }
                self.frame_kind = kind;
                match kind {
                    StageFrameKind::Free => {
                        if self.session.is_size_locked() {
                            self.session.toggle_size_lock();
                        }
                        let (fw, fh) = self.free_guest_target_size();
                        self.session.resize_guest(fw, fh);
                        self.sync_guest_pixels();
                    }
                    StageFrameKind::Compact
                    | StageFrameKind::Watch
                    | StageFrameKind::Handheld
                    | StageFrameKind::Bar => {
                        if let Some((w, h)) = kind.preset_size() {
                            self.session.set_locked_size(w, h);
                            self.sync_guest_pixels();
                        }
                    }
                    StageFrameKind::Custom => {
                        if !self.session.is_size_locked() {
                            self.session.toggle_size_lock();
                        }
                    }
                }
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ApplyPreset(w, h) => {
                self.frame_kind = StageFrameKind::from_preset_size(w, h);
                self.session.set_locked_size(w, h);
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::RotateOrientation => {
                self.session.rotate_orientation();
                let (w, h) = self.session.logical_size();
                if self.session.is_size_locked() {
                    self.frame_kind = StageFrameKind::from_preset_size(w, h);
                }
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::TogglePixelGrid => {
                self.pixel_grid = !self.pixel_grid;
                if self.session.is_asset_mode() {
                    let damage = self.session.set_asset_pixel_grid(self.pixel_grid);
                    self.sync_guest_damage(damage);
                } else {
                    if self.pixel_grid && self.scale < 3 && self.session.is_size_locked() {
                        self.scale = 3;
                    }
                    self.frame_dirty = true;
                }
                self.hud_dirty = true;
            }
            HudAction::ToggleInspector => {
                self.inspector_open = !self.inspector_open;
                self.hud_dirty = true;
            }
            HudAction::ToggleModels => {
                if self.session.is_asset_mode() {
                    return;
                }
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
                if self.session.is_asset_spatial() {
                    let damage = self.session.zoom_asset_in();
                    self.sync_guest_damage(damage);
                } else {
                    self.scale = (self.scale + 1).min(6);
                    self.frame_dirty = true;
                }
                self.hud_dirty = true;
            }
            HudAction::ZoomOut => {
                if self.session.is_asset_spatial() {
                    let damage = self.session.zoom_asset_out();
                    self.sync_guest_damage(damage);
                } else {
                    self.scale = self.scale.saturating_sub(1).max(1);
                    self.frame_dirty = true;
                }
                self.hud_dirty = true;
            }
            HudAction::ZoomResetFit => {
                if self.session.is_asset_spatial() {
                    let damage = self.session.reset_asset_zoom();
                    self.sync_guest_damage(damage);
                    self.hud_dirty = true;
                }
            }
            HudAction::ZoomActualSize => {
                if self.session.is_asset_spatial() {
                    let damage = self.session.set_asset_zoom(AssetZoom::Fixed(1.0));
                    self.sync_guest_damage(damage);
                    self.hud_dirty = true;
                }
            }
            HudAction::ZoomToggleFitActual => {
                if self.session.is_asset_spatial() {
                    let damage = self.session.toggle_asset_fit_actual();
                    self.sync_guest_damage(damage);
                    self.hud_dirty = true;
                }
            }
            HudAction::SetAssetZoom(scale) => {
                if self.session.is_asset_spatial() {
                    let damage = self
                        .session
                        .set_asset_zoom(AssetZoom::Fixed(f32::from(scale.max(1))));
                    self.sync_guest_damage(damage);
                    self.hud_dirty = true;
                }
            }
            HudAction::CycleBackdrop => {
                if self.session.is_asset_spatial() || self.session.is_asset_overview() {
                    self.session.cycle_asset_backdrop();
                    self.sync_guest_pixels();
                    self.flash_note = Some((
                        format!("Backdrop · {}", self.session.asset_backdrop().label()),
                        1_100_000_000,
                    ));
                    self.hud_dirty = true;
                }
            }
            HudAction::SetBackdrop(backdrop) => {
                if self.session.is_asset_spatial() || self.session.is_asset_overview() {
                    self.session.set_asset_backdrop(backdrop);
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                }
            }
            HudAction::ToggleAssetOverview => {
                if self.session.can_toggle_asset_overview() {
                    let _ = self.session.toggle_asset_overview();
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                    self.title_dirty = true;
                }
            }
            HudAction::TogglePreviewMatrix => {
                if !self.session.is_asset_mode() && self.session.entries().len() > 1 {
                    self.preview_matrix_open = !self.preview_matrix_open;
                    if self.preview_matrix_open {
                        self.help_open = false;
                        self.inspector_open = false;
                        self.ensure_matrix_tiles_fresh();
                    }
                    self.hud_dirty = true;
                }
            }
            HudAction::ToggleFormat => {
                if self.session.toggle_format().is_ok() {
                    self.sync_guest_pixels();
                    self.ensure_matrix_tiles_fresh();
                    self.hud_dirty = true;
                    self.title_dirty = true;
                }
            }
            HudAction::ToggleTheme => {
                self.session.toggle_theme();
                self.sync_guest_pixels();
                self.ensure_matrix_tiles_fresh();
                self.hud_dirty = true;
            }
            HudAction::ToggleAudioMute => {
                if self.session.is_asset_mode() {
                    return;
                }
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
                if !self.session.is_animated_view() {
                    return;
                }
                self.session.toggle_paused();
                self.hud_dirty = true;
            }
            HudAction::StepFrame => {
                if !self.session.is_animated_view() {
                    return;
                }
                if self.session.is_asset_mode() {
                    if self.session.step_frames(1) {
                        self.sync_guest_pixels();
                    }
                } else {
                    self.session.set_paused(true);
                    if self.session.tick_ms(16, true) {
                        self.sync_guest_pixels();
                    }
                    self.models_dirty = true;
                }
                self.hud_dirty = true;
            }
            HudAction::StepFramePrev => {
                if self.session.is_asset_mode()
                    && self.session.is_animated_view()
                    && self.session.step_frames(-1)
                {
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                }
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
                self.ensure_matrix_tiles_fresh();
                self.model_tree.invalidate();
                self.models_dirty = true;
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::ToggleAssets => {
                self.preview_matrix_open = false;
                let _ = self.session.toggle_asset_browser();
                self.sync_frame_kind_after_entry_switch();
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
            HudAction::DismissOverlay => {
                if self.help_open {
                    self.help_open = false;
                    self.hud_dirty = true;
                } else if self.inspector_open {
                    self.inspector_open = false;
                    self.hud_dirty = true;
                } else if self.preview_matrix_open {
                    self.preview_matrix_open = false;
                    self.hud_dirty = true;
                } else if self.session.is_asset_overview() {
                    let _ = self.session.toggle_asset_overview();
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                    self.title_dirty = true;
                }
            }
        }
    }

    fn effective_viewport_size(&self) -> (Fixed, Fixed) {
        if self.viewport_size.0 > Fixed::ZERO && self.viewport_size.1 > Fixed::ZERO {
            self.viewport_size
        } else {
            (self.guest_rect.w, self.guest_rect.h)
        }
    }

    pub(crate) fn is_local_point_inside_viewport(&self, local_x: Fixed, local_y: Fixed) -> bool {
        let (vw, vh) = self.effective_viewport_size();
        vw > Fixed::ZERO
            && vh > Fixed::ZERO
            && local_x >= Fixed::ZERO
            && local_x < vw
            && local_y >= Fixed::ZERO
            && local_y < vh
    }

    pub(crate) fn map_local_pointer_to_guest(
        &self,
        local_x: Fixed,
        local_y: Fixed,
        allow_outside: bool,
    ) -> Option<(Fixed, Fixed)> {
        if self.preview_matrix_open {
            return None;
        }
        let (vw, vh) = self.effective_viewport_size();
        if vw <= Fixed::ZERO || vh <= Fixed::ZERO {
            return None;
        }
        let (gw, gh) = self.session.logical_size();
        let rel_x = local_x.to_f32() / vw.to_f32();
        let rel_y = local_y.to_f32() / vh.to_f32();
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
