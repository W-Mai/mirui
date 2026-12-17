//! Playground-Studio-styled reactive HUD chrome, tactile hover/press
//! `StudioBtn` controls, zero-alloc vector icons, Studio stage canvas
//! (`GuestStageView`), and expandable diagnostic drawer for `mircc preview`.
//!
//! Lives outside the `softbuffer` cfg gate so the exact same Studio chrome —
//! including hover states, keycap shortcut hints, and diagnostic drawers — can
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
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding};
use mirui::ui::theme::{ColorToken, Theme, WidgetState};
use mirui::ui::{HitTarget, InteractionFeedback, InteractionState};

use super::config::{PreviewColorFormat, PreviewTheme};
use super::session::{PreviewSession, ViewMode};
use super::watcher::FileWatcher;

pub const HUD_HEIGHT: i32 = 44;
pub const INSPECTOR_HEIGHT: i32 = 34;
pub const HELP_CARD_HEIGHT: i32 = 104;
pub const DIAG_BAR_HEIGHT: i32 = 30;
pub const DIAG_DRAWER_EXTRA: i32 = 88;
const STAGE_PADDING: i32 = 24;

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
static VOLUME_ON_PATH: VectorPath = path!(
    M 3 9 L 7 9 L 12 4 L 12 20 L 7 15 L 3 15 Z
    M 15.9 8.1 A 5.5 5.5 0 0 1 15.9 15.9 L 14.5 14.5 A 3.5 3.5 0 0 0 14.5 9.5 Z
    M 18.4 5.6 A 9 9 0 0 1 18.4 18.4 L 16.9 16.9 A 7 7 0 0 0 16.9 7.1 Z
);
static VOLUME_OFF_PATH: VectorPath = path!(
    M 3 9 L 7 9 L 12 4 L 12 20 L 7 15 L 3 15 Z
    M 15.5 8.5 L 18 11 L 20.5 8.5 L 21.5 9.5 L 19 12 L 21.5 14.5 L 20.5 15.5 L 18 13 L 15.5 15.5 L 14.5 14.5 L 17 12 L 14.5 9.5 Z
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
static SLIDERS_PATH: VectorPath = path!(
    M 2 5 L 6 5 L 6 3 L 10 3 L 10 5 L 22 5 L 22 7 L 10 7 L 10 9 L 6 9 L 6 7 L 2 7 Z
    M 2 11 L 14 11 L 14 9 L 18 9 L 18 11 L 22 11 L 22 13 L 18 13 L 18 15 L 14 15 L 14 13 L 2 13 Z
    M 2 17 L 8 17 L 8 15 L 12 15 L 12 17 L 22 17 L 22 19 L 12 19 L 12 21 L 8 21 L 8 19 L 2 19 Z
);
static GRID_PATH: VectorPath = path!(
    M 3 3 L 10 3 L 10 10 L 3 10 Z
    M 14 3 L 21 3 L 21 10 L 14 10 Z
    M 3 14 L 10 14 L 10 21 L 3 21 Z
    M 14 14 L 21 14 L 21 21 L 14 21 Z
);
static ROTATE_PATH: VectorPath = path!(
    M 4 9 L 15 9 L 15 20 L 4 20 Z
    M 6 11 L 13 11 L 13 18 L 6 18 Z
    M 11 4 L 18 4 L 18 1.5 L 22 5 L 18 8.5 L 18 6 L 11 6 Z
);

const ICON_LOCK: IconAsset = IconAsset::new(&LOCK_PATH);
const ICON_UNLOCK: IconAsset = IconAsset::new(&UNLOCK_PATH);
const ICON_STEP: IconAsset = IconAsset::new(&STEP_PATH);
const ICON_REFRESH: IconAsset = IconAsset::new(&REFRESH_PATH);
const ICON_MOON: IconAsset = IconAsset::new(&MOON_PATH);
const ICON_SUN: IconAsset = IconAsset::new(&SUN_PATH);
const ICON_VOLUME_ON: IconAsset = IconAsset::new(&VOLUME_ON_PATH);
const ICON_VOLUME_OFF: IconAsset = IconAsset::new(&VOLUME_OFF_PATH);
const ICON_CAMERA: IconAsset = IconAsset::new(&CAMERA_PATH);
const ICON_LAYERS: IconAsset = IconAsset::new(&LAYERS_PATH);
const ICON_ALERT: IconAsset = IconAsset::new(&ALERT_PATH);
const ICON_INSPECTOR: IconAsset = IconAsset::new(&SLIDERS_PATH);
const ICON_GRID: IconAsset = IconAsset::new(&GRID_PATH);
const ICON_ROTATE: IconAsset = IconAsset::new(&ROTATE_PATH);

/// Studio dark theme aligned with the mirui Playground palette.
pub fn studio_theme() -> Theme {
    let rgb = Color::rgb;
    Theme::dark().with_many([
        (ColorToken::Surface, rgb(16, 17, 21)),
        (ColorToken::OnSurface, rgb(236, 238, 244)),
        (ColorToken::SurfaceVariant, rgb(26, 28, 36)),
        (ColorToken::OnSurfaceVariant, rgb(148, 156, 172)),
        (ColorToken::Outline, rgb(42, 46, 58)),
        (ColorToken::Primary, rgb(111, 130, 255)),
        (ColorToken::OnPrimary, rgb(14, 15, 18)),
        (ColorToken::Success, rgb(64, 198, 112)),
        (ColorToken::Error, rgb(228, 76, 86)),
    ])
}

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

/// Visual tone for [`StudioBtn`], giving every interactive control crisp
/// idle / hover / pressed surface lift, hairline border, and specular top rim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StudioBtnTone {
    #[default]
    Ghost,
    IndigoActive,
    CyanActive,
    AmberActive,
    CoralActive,
    Accent,
    Danger,
}

/// Custom miruistic Studio control component that automatically opts into
/// `mirui`'s native `hover_system` and `press_system` via `InteractionFeedback`.
#[mirui::component]
#[derive(Default)]
pub(crate) struct StudioBtn {
    #[property]
    pub(crate) tone: StudioBtnTone,
    #[property]
    pub(crate) hint_label: &'static str,
    #[property]
    pub(crate) hint_key: &'static str,
}

#[mirui::event]
fn studio_btn_attach(entity: entity!(), btns: query!(StudioBtn), commands: commands!()) {
    if btns.get(entity).is_none() {
        return;
    }
    commands.insert(entity, HitTarget);
    commands.insert(entity, InteractionFeedback);
}

#[mirui::view(
    component = StudioBtn,
    name = "StudioBtn",
    priority = 40,
    attach = studio_btn_attach::callback()
)]
pub(crate) fn studio_btn_view(comp: component!(), paint: paint!()) {
    let state = paint.state();
    let rgb = Color::rgb;
    let (fill, border, top_sheen) = match (comp.tone, state) {
        (StudioBtnTone::Ghost, WidgetState::Hovered) => (
            Some(rgb(40, 44, 56)),
            Some(rgb(64, 70, 88)),
            Some(rgb(104, 112, 138)),
        ),
        (StudioBtnTone::Ghost, WidgetState::Pressed) => {
            (Some(rgb(29, 33, 44)), Some(rgb(82, 94, 134)), None)
        }
        (StudioBtnTone::Ghost, _) => (None, None, None),

        (StudioBtnTone::IndigoActive, WidgetState::Hovered) => (
            Some(rgb(48, 58, 102)),
            Some(rgb(96, 114, 198)),
            Some(rgb(148, 164, 246)),
        ),
        (StudioBtnTone::IndigoActive, WidgetState::Pressed) => {
            (Some(rgb(31, 38, 68)), Some(rgb(84, 100, 178)), None)
        }
        (StudioBtnTone::IndigoActive, _) => (
            Some(rgb(36, 44, 78)),
            Some(rgb(72, 88, 158)),
            Some(rgb(112, 128, 214)),
        ),

        (StudioBtnTone::CyanActive, WidgetState::Hovered) => (
            Some(rgb(34, 62, 88)),
            Some(rgb(74, 132, 178)),
            Some(rgb(122, 196, 244)),
        ),
        (StudioBtnTone::CyanActive, WidgetState::Pressed) => {
            (Some(rgb(22, 42, 60)), Some(rgb(60, 114, 156)), None)
        }
        (StudioBtnTone::CyanActive, _) => (
            Some(rgb(26, 50, 72)),
            Some(rgb(54, 104, 144)),
            Some(rgb(92, 166, 216)),
        ),

        (StudioBtnTone::AmberActive, WidgetState::Hovered) => (
            Some(rgb(68, 54, 26)),
            Some(rgb(144, 108, 46)),
            Some(rgb(210, 166, 82)),
        ),
        (StudioBtnTone::AmberActive, WidgetState::Pressed) => {
            (Some(rgb(46, 36, 16)), Some(rgb(122, 92, 38)), None)
        }
        (StudioBtnTone::AmberActive, _) => (
            Some(rgb(54, 42, 20)),
            Some(rgb(112, 84, 34)),
            Some(rgb(174, 134, 60)),
        ),

        (StudioBtnTone::CoralActive, WidgetState::Hovered) => (
            Some(rgb(74, 34, 42)),
            Some(rgb(156, 68, 80)),
            Some(rgb(214, 102, 114)),
        ),
        (StudioBtnTone::CoralActive, WidgetState::Pressed) => {
            (Some(rgb(48, 20, 26)), Some(rgb(134, 56, 68)), None)
        }
        (StudioBtnTone::CoralActive, _) => (
            Some(rgb(58, 26, 32)),
            Some(rgb(124, 52, 62)),
            Some(rgb(184, 82, 94)),
        ),

        (StudioBtnTone::Accent, WidgetState::Hovered) => (
            Some(rgb(68, 86, 172)),
            Some(rgb(124, 146, 248)),
            Some(rgb(180, 196, 255)),
        ),
        (StudioBtnTone::Accent, WidgetState::Pressed) => {
            (Some(rgb(44, 58, 122)), Some(rgb(102, 124, 224)), None)
        }
        (StudioBtnTone::Accent, _) => (
            Some(rgb(52, 68, 140)),
            Some(rgb(90, 112, 212)),
            Some(rgb(142, 162, 250)),
        ),

        (StudioBtnTone::Danger, WidgetState::Hovered) => (
            Some(rgb(104, 38, 48)),
            Some(rgb(186, 70, 84)),
            Some(rgb(236, 114, 128)),
        ),
        (StudioBtnTone::Danger, WidgetState::Pressed) => {
            (Some(rgb(68, 24, 30)), Some(rgb(158, 58, 70)), None)
        }
        (StudioBtnTone::Danger, _) => (
            Some(rgb(82, 30, 38)),
            Some(rgb(148, 54, 66)),
            Some(rgb(202, 88, 100)),
        ),
    };

    let rect = paint.rect();
    let radius = paint.style().border_radius;
    if let Some(bg) = fill {
        paint.draw(&DrawCommand::Fill {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: bg,
            radius,
            opa: 255,
        });
    }
    if let Some(sheen) = top_sheen {
        let inset = radius.min(Fixed::from_int(4)).max(Fixed::ONE);
        let sheen_w = (rect.w - inset * Fixed::from_int(2)).max(Fixed::ZERO);
        if sheen_w > Fixed::ZERO {
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(rect.x + inset, rect.y + Fixed::ONE, sheen_w, Fixed::ONE),
                transform: paint.transform(),
                quad: paint.quad(),
                color: sheen,
                radius: Fixed::ZERO,
                opa: 72,
            });
        }
    }
    if let Some(bc) = border {
        paint.draw(&DrawCommand::Border {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: bc,
            width: Fixed::ONE,
            radius,
            opa: 255,
        });
    }
    paint.set_background_handled(true);
}

/// Resource holding a handle to [`SharedHostState`] so `studio_hover_sync_system`
/// can observe native `InteractionState` without ever poking `app.world` directly.
pub(crate) struct StudioHoverTracker(pub(crate) Rc<RefCell<SharedHostState>>);

#[mirui::system]
pub(crate) fn studio_hover_sync_system(
    tracker: res!(StudioHoverTracker),
    buttons: query!(StudioBtn, InteractionState),
) {
    let mut active_hint: Option<(&'static str, &'static str)> = None;
    let mut any_interactive = false;
    for (btn, state) in buttons {
        if matches!(state, InteractionState::Hovered | InteractionState::Pressed) {
            any_interactive = true;
            if !btn.hint_label.is_empty() {
                active_hint = Some((btn.hint_label, btn.hint_key));
                break;
            }
        }
    }
    let mut st = tracker.0.borrow_mut();
    st.cursor_pointer = any_interactive;
    if st.hovered_hint != active_hint {
        st.hovered_hint = active_hint;
        st.hover_dirty = true;
    }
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
        help_open: bool,
        pixel_grid: bool,
        render_time_label: String,
        fb_ram_label: String,
        eyedropper_label: String,
        eyedropper_r: u8,
        eyedropper_g: u8,
        eyedropper_b: u8,
        eyedropper_active: bool,
    ) {
        if self.entry_label != entry_label {
            self.entry_label = entry_label;
        }
        if self.entry_index_badge != entry_index_badge {
            self.entry_index_badge = entry_index_badge;
        }
        if self.has_multiple_entries != has_multiple_entries {
            self.has_multiple_entries = has_multiple_entries;
        }
        if self.size_label != size_label {
            self.size_label = size_label;
        }
        if self.scale_label != scale_label {
            self.scale_label = scale_label;
        }
        if self.is_rgb565 != is_rgb565 {
            self.is_rgb565 = is_rgb565;
        }
        if self.stub_badge != stub_badge {
            self.stub_badge = stub_badge;
        }
        if self.flash_note != flash_note {
            self.flash_note = flash_note;
        }
        if self.hover_label != hover_label {
            self.hover_label = hover_label;
        }
        if self.hover_key != hover_key {
            self.hover_key = hover_key;
        }
        if self.diag_summary != diag_summary {
            self.diag_summary = diag_summary;
        }
        if self.diag_details != diag_details {
            self.diag_details = diag_details;
        }
        if self.diag_expanded != diag_expanded {
            self.diag_expanded = diag_expanded;
        }
        if self.theme_dark != theme_dark {
            self.theme_dark = theme_dark;
        }
        if self.audio_muted != audio_muted {
            self.audio_muted = audio_muted;
        }
        if self.paused != paused {
            self.paused = paused;
        }
        if self.locked != locked {
            self.locked = locked;
        }
        if self.hud_visible != hud_visible {
            self.hud_visible = hud_visible;
        }
        if self.has_assets != has_assets {
            self.has_assets = has_assets;
        }
        if self.viewing_assets != viewing_assets {
            self.viewing_assets = viewing_assets;
        }
        if self.inspector_open != inspector_open {
            self.inspector_open = inspector_open;
        }
        if self.help_open != help_open {
            self.help_open = help_open;
        }
        if self.pixel_grid != pixel_grid {
            self.pixel_grid = pixel_grid;
        }
        if self.render_time_label != render_time_label {
            self.render_time_label = render_time_label;
        }
        if self.fb_ram_label != fb_ram_label {
            self.fb_ram_label = fb_ram_label;
        }
        if self.eyedropper_label != eyedropper_label {
            self.eyedropper_label = eyedropper_label;
        }
        if self.eyedropper_r != eyedropper_r {
            self.eyedropper_r = eyedropper_r;
        }
        if self.eyedropper_g != eyedropper_g {
            self.eyedropper_g = eyedropper_g;
        }
        if self.eyedropper_b != eyedropper_b {
            self.eyedropper_b = eyedropper_b;
        }
        if self.eyedropper_active != eyedropper_active {
            self.eyedropper_active = eyedropper_active;
        }
        self.frame_rev = self.frame_rev.wrapping_add(1);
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
}

pub(crate) struct SharedHostState {
    pub(crate) session: PreviewSession,
    pub(crate) frame: Option<GuestFrameBuffer>,
    pub(crate) guest_rect: Rect,
    pub(crate) scale: u8,
    pub(crate) hud_visible: bool,
    pub(crate) diag_expanded: bool,
    pub(crate) inspector_open: bool,
    pub(crate) help_open: bool,
    pub(crate) pixel_grid: bool,
    pub(crate) watcher: Option<FileWatcher>,
    pub(crate) flash_note: Option<(String, u32)>,
    pub(crate) hovered_hint: Option<(&'static str, &'static str)>,
    pub(crate) eyedropper: Option<(u16, u16, u8, u8, u8)>,
    pub(crate) cursor_pointer: bool,
    pub(crate) pending_actions: Vec<HudAction>,
    pub(crate) hud_dirty: bool,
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
            help_open: self.help_open,
            pixel_grid: self.pixel_grid,
            render_time_label,
            fb_ram_label,
            eyedropper_label,
            eyedropper_r: er,
            eyedropper_g: eg,
            eyedropper_b: eb,
            eyedropper_active: eye_active,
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
            self.help_open,
            self.pixel_grid,
            render_time_label,
            fb_ram_label,
            eyedropper_label,
            er,
            eg,
            eb,
            eye_active,
        );
    }

    pub(crate) fn push_eyedropper(&self, hud: &mut PreviewHudHandle) {
        let (_, _, eye_label, er, eg, eb, eye_active) = self.telemetry_labels();
        hud.set_eyedropper(eye_label, er, eg, eb, eye_active);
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
            HudAction::ToggleHelp => {
                self.help_open = !self.help_open;
                self.hud_dirty = true;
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
            HudAction::ToggleAudioMute => {
                let muted = self.session.toggle_audio_muted();
                self.flash_note = Some((
                    if muted {
                        "Audio Muted".to_string()
                    } else {
                        "Audio On".to_string()
                    },
                    1200,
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
        let dot_step = 20i32;
        let x0 = rect.x.to_int();
        let y0 = rect.y.to_int();
        let w = rect.w.to_int().max(0);
        let h = rect.h.to_int().max(0);
        let dot_color = Color::rgb(35, 39, 50);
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
        // 3-layer diffused ambient studio elevation shadow behind the device frame.
        let shadows = [
            (10, 6, 20, 20, 12, 56u8),
            (6, 3, 12, 12, 8, 96u8),
            (3, 1, 6, 6, 5, 148u8),
        ];
        for (ox, oy, ew, eh, rad, opa) in shadows {
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(
                    dst.x - Fixed::from_int(ox),
                    dst.y - Fixed::from_int(oy - 4),
                    dst.w + Fixed::from_int(ew),
                    dst.h + Fixed::from_int(eh),
                ),
                transform: paint.transform(),
                quad: paint.quad(),
                color: Color::rgb(4, 5, 8),
                radius: Fixed::from_int(rad),
                opa,
            });
        }

        // Precision dual-rim Studio hardware bezel + subtle top specular highlight.
        let outer_rim = Rect::new(
            dst.x - Fixed::from_int(2),
            dst.y - Fixed::from_int(2),
            dst.w + Fixed::from_int(4),
            dst.h + Fixed::from_int(4),
        );
        paint.draw(&DrawCommand::Fill {
            area: outer_rim,
            transform: paint.transform(),
            quad: paint.quad(),
            color: Color::rgb(10, 11, 15),
            radius: Fixed::from_int(3),
            opa: 255,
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
            color: Color::rgb(56, 62, 78),
            radius: Fixed::from_int(2),
            opa: 255,
        });
        // Crisp specular top catch-light across the top bezel edge.
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(dst.x, dst.y - Fixed::ONE, dst.w, Fixed::ONE),
            transform: paint.transform(),
            quad: paint.quad(),
            color: Color::rgb(96, 106, 134),
            radius: Fixed::ZERO,
            opa: 180,
        });

        // Subtle CAD/Figma-style corner registration ticks outside the 4 bezel corners.
        let tick_color = Color::rgb(82, 90, 114);
        let tick_len = Fixed::from_int(7);
        let gap = Fixed::from_int(6);
        let x_l = dst.x;
        let x_r = dst.x + dst.w;
        let y_t = dst.y;
        let y_b = dst.y + dst.h;
        let ticks = [
            // Top-left
            Rect::new(x_l - gap - tick_len, y_t - Fixed::ONE, tick_len, Fixed::ONE),
            Rect::new(x_l - Fixed::ONE, y_t - gap - tick_len, Fixed::ONE, tick_len),
            // Top-right
            Rect::new(x_r + gap, y_t - Fixed::ONE, tick_len, Fixed::ONE),
            Rect::new(x_r, y_t - gap - tick_len, Fixed::ONE, tick_len),
            // Bottom-left
            Rect::new(x_l - gap - tick_len, y_b, tick_len, Fixed::ONE),
            Rect::new(x_l - Fixed::ONE, y_b + gap, Fixed::ONE, tick_len),
            // Bottom-right
            Rect::new(x_r + gap, y_b, tick_len, Fixed::ONE),
            Rect::new(x_r, y_b + gap, Fixed::ONE, tick_len),
        ];
        for area in ticks {
            paint.draw(&DrawCommand::Fill {
                area,
                transform: paint.transform(),
                quad: paint.quad(),
                color: tick_color,
                radius: Fixed::ZERO,
                opa: 92,
            });
        }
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

    // Crisp 1px pixel-boundary grid overlay when magnified >= 3× and Pixel Grid is active.
    if state.pixel_grid {
        let (gw, gh) = state.session.logical_size();
        let px_w = dst.w.to_f32() / f32::from(gw.max(1));
        let px_h = dst.h.to_f32() / f32::from(gh.max(1));
        if px_w >= 3.0 && px_h >= 3.0 {
            let grid_color = Color::rgb(210, 224, 255);
            for gx in 1..gw {
                let x = dst.x.to_f32() + (f32::from(gx) * px_w).round();
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(Fixed::from_f32(x), dst.y, Fixed::ONE, dst.h),
                    transform: paint.transform(),
                    quad: paint.quad(),
                    color: grid_color,
                    radius: Fixed::ZERO,
                    opa: 26,
                });
            }
            for gy in 1..gh {
                let y = dst.y.to_f32() + (f32::from(gy) * px_h).round();
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(dst.x, Fixed::from_f32(y), dst.w, Fixed::ONE),
                    transform: paint.transform(),
                    quad: paint.quad(),
                    color: grid_color,
                    radius: Fixed::ZERO,
                    opa: 26,
                });
            }
        }
        // Highlight the exact inspected pixel cell under the mouse cursor.
        if let Some((gx, gy, _, _, _)) = state.eyedropper
            && px_w >= 2.0
            && px_h >= 2.0
        {
            let cx = dst.x.to_f32() + (f32::from(gx) * px_w).floor();
            let cy = dst.y.to_f32() + (f32::from(gy) * px_h).floor();
            let cw = px_w.ceil().max(2.0);
            let ch = px_h.ceil().max(2.0);
            paint.draw(&DrawCommand::Border {
                area: Rect::new(
                    Fixed::from_f32(cx),
                    Fixed::from_f32(cy),
                    Fixed::from_f32(cw),
                    Fixed::from_f32(ch),
                ),
                transform: paint.transform(),
                quad: paint.quad(),
                color: Color::rgb(132, 212, 255),
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 220,
            });
        }
    }
}

/// Playground-Studio-styled host UI with tactile hover/press controls,
/// live keycap shortcut hints, vector icons, recessed capsule wells,
/// hairline dividers, and expandable compile diagnostics.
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
    let act_audio = Rc::clone(&state);
    let act_pause = Rc::clone(&state);
    let act_step = Rc::clone(&state);
    let act_reload = Rc::clone(&state);
    let act_assets = Rc::clone(&state);
    let act_snap = Rc::clone(&state);
    let act_diag = Rc::clone(&state);
    let act_insp = Rc::clone(&state);
    let act_help = Rc::clone(&state);
    let act_grid = Rc::clone(&state);
    let act_rot = Rc::clone(&state);
    let act_p1 = Rc::clone(&state);
    let act_p2 = Rc::clone(&state);
    let act_p3 = Rc::clone(&state);
    let act_p4 = Rc::clone(&state);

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
            if ${ !hud.diag_summary().is_empty() } {
                Column (
                    width: Dimension::FULL,
                    align: AlignItems::Stretch
                ) {
                    Row (
                        width: Dimension::FULL,
                        height: 1,
                        bg_color: Color::rgb(148, 48, 58)
                    )
                    Row (
                        width: Dimension::FULL,
                        height: DIAG_BAR_HEIGHT - 1,
                        padding: Padding::hv_px(12, 0),
                        gap: 8,
                        bg_color: Color::rgb(48, 18, 24),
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
                        StudioBtn (
                            tone: StudioBtnTone::Danger,
                            hint_label: "Diagnostics",
                            hint_key: "",
                            padding: Padding::hv_px(9, 3),
                            border_radius: 5,
                            direction: FlexDirection::Row,
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Text (
                                ${ if hud.diag_expanded() { "Hide" } else { "Details" } },
                                text_color: Color::rgb(255, 218, 222),
                                font_size: 10,
                                shrink: Fixed::ZERO
                            )
                        } on Tap { act_diag.borrow_mut().pending_actions.push(HudAction::ToggleDiagDetails); }
                    }
                    if ${ hud.diag_expanded() } {
                        Column (
                            width: Dimension::FULL,
                            height: DIAG_DRAWER_EXTRA,
                            padding: Padding::hv_px(14, 8),
                            bg_color: Color::rgb(30, 12, 16),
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
            }
            if ${ hud.hud_visible() } {
                Column (
                    width: Dimension::FULL,
                    align: AlignItems::Stretch
                ) {
                    if ${ hud.help_open() } {
                        Column (
                            width: Dimension::FULL,
                            align: AlignItems::Stretch
                        ) {
                            Row (
                                width: Dimension::FULL,
                                height: 1,
                                bg_color: Color::rgb(46, 52, 68)
                            )
                            Row (
                                width: Dimension::FULL,
                                height: HELP_CARD_HEIGHT - 1,
                                padding: Padding::hv_px(14, 10),
                                gap: 20,
                                bg_color: Color::rgb(17, 19, 25),
                                align: AlignItems::FlexStart,
                                justify: JustifyContent::SpaceBetween
                            ) {
                                Column (gap: 5, align: AlignItems::FlexStart) {
                                    Text (
                                        "VIEWPORT & SCALE",
                                        text_color: Color::rgb(122, 134, 166),
                                        font_size: 9
                                    )
                                    Text (
                                        "L  Lock / Free   ·   O  Rotate W↔H",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                    Text (
                                        "+ / -  Zoom 1×–6×   ·   G  Pixel Grid",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                    Text (
                                        "F  RGBA8888 ↔ RGB565 Quantize",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                }
                                Column (gap: 5, align: AlignItems::FlexStart) {
                                    Text (
                                        "PLAYBACK & LIVE",
                                        text_color: Color::rgb(122, 134, 166),
                                        font_size: 9
                                    )
                                    Text (
                                        "Space  Play / Pause   ·   .  Step +16ms",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                    Text (
                                        "R  Force Reload   ·   [ / ]  Variants",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                    Text (
                                        "T  Dark / Light   ·   M  Audio Mute",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                }
                                Column (gap: 5, align: AlignItems::FlexStart) {
                                    Text (
                                        "STUDIO TOOLS",
                                        text_color: Color::rgb(122, 134, 166),
                                        font_size: 9
                                    )
                                    Text (
                                        "I  Inspector & Presets   ·   ?  Keys",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                    Text (
                                        "F2  Bundle Assets   ·   Tab  Toggle HUD",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                    Text (
                                        "Cmd/Ctrl+S  Save PNG Snapshot",
                                        text_color: Color::rgb(202, 208, 224),
                                        font_size: 10
                                    )
                                }
                            }
                        }
                    }
                    if ${ hud.inspector_open() } {
                        Column (
                            width: Dimension::FULL,
                            align: AlignItems::Stretch
                        ) {
                            Row (
                                width: Dimension::FULL,
                                height: 1,
                                bg_color: Color::rgb(38, 42, 54)
                            )
                            Row (
                                width: Dimension::FULL,
                                height: INSPECTOR_HEIGHT - 1,
                                padding: Padding::hv_px(10, 0),
                                gap: 8,
                                bg_color: Color::rgb(15, 17, 22),
                                align: AlignItems::Center,
                                justify: JustifyContent::SpaceBetween
                            ) {
                                // Left: live render telemetry + framebuffer RAM + pixel eyedropper
                                Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                                    Row (
                                        padding: Padding::hv_px(6, 3),
                                        gap: 4,
                                        border_radius: 5,
                                        border_width: 1,
                                        border_color: Color::rgb(36, 40, 52),
                                        bg_color: Color::rgb(21, 24, 31),
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Text (
                                            "FRAME",
                                            text_color: Color::rgb(112, 120, 142),
                                            font_size: 9,
                                            shrink: Fixed::ZERO
                                        )
                                        Text (
                                            ${ hud.render_time_label().clone() },
                                            text_color: Color::rgb(122, 222, 162),
                                            font_size: 10,
                                            shrink: Fixed::ZERO
                                        )
                                    }
                                    Row (
                                        padding: Padding::hv_px(6, 3),
                                        gap: 4,
                                        border_radius: 5,
                                        border_width: 1,
                                        border_color: Color::rgb(36, 40, 52),
                                        bg_color: Color::rgb(21, 24, 31),
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Text (
                                            "RAM",
                                            text_color: Color::rgb(112, 120, 142),
                                            font_size: 9,
                                            shrink: Fixed::ZERO
                                        )
                                        Text (
                                            ${ hud.fb_ram_label().clone() },
                                            text_color: Color::rgb(158, 198, 255),
                                            font_size: 10,
                                            shrink: Fixed::ZERO
                                        )
                                    }
                                    Row (
                                        padding: Padding::hv_px(6, 3),
                                        gap: 5,
                                        border_radius: 5,
                                        border_width: 1,
                                        border_color: Color::rgb(36, 40, 52),
                                        bg_color: Color::rgb(21, 24, 31),
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        View (
                                            width: 10,
                                            height: 10,
                                            border_radius: 2,
                                            border_width: 1,
                                            border_color: Color::rgb(64, 70, 88),
                                            shrink: Fixed::ZERO,
                                            bg_color: ${
                                                if hud.eyedropper_active() {
                                                    Color::rgb(hud.eyedropper_r(), hud.eyedropper_g(), hud.eyedropper_b())
                                                } else {
                                                    Color::rgb(28, 31, 40)
                                                }
                                            }
                                        )
                                        Text (
                                            ${ hud.eyedropper_label().clone() },
                                            text_color: ${
                                                if hud.eyedropper_active() {
                                                    Color::rgb(218, 224, 240)
                                                } else {
                                                    Color::rgb(112, 120, 140)
                                                }
                                            },
                                            font_size: 10,
                                            shrink: Fixed::ZERO
                                        )
                                    }
                                }

                                // Right: hardware size presets + Rotate + Pixel Grid + Shortcuts
                                Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                                    Row (
                                        padding: Padding::all(2),
                                        gap: 1,
                                        border_radius: 6,
                                        border_width: 1,
                                        border_color: Color::rgb(36, 40, 52),
                                        bg_color: Color::rgb(12, 13, 17),
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        StudioBtn (
                                            tone: ${
                                                if hud.size_label() == "160×80" {
                                                    StudioBtnTone::IndigoActive
                                                } else {
                                                    StudioBtnTone::Ghost
                                                }
                                            },
                                            hint_label: "ESP32-C3 Mini",
                                            hint_key: "160×80",
                                            padding: Padding::hv_px(5, 2),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Text (
                                                "160×80",
                                                text_color: Color::rgb(184, 192, 212),
                                                font_size: 9,
                                                shrink: Fixed::ZERO
                                            )
                                        } on Tap { act_p1.borrow_mut().pending_actions.push(HudAction::ApplyPreset(160, 80)); }
                                        StudioBtn (
                                            tone: ${
                                                if hud.size_label() == "240×240" {
                                                    StudioBtnTone::IndigoActive
                                                } else {
                                                    StudioBtnTone::Ghost
                                                }
                                            },
                                            hint_label: "Watch / Square",
                                            hint_key: "240×240",
                                            padding: Padding::hv_px(5, 2),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Text (
                                                "240×240",
                                                text_color: Color::rgb(184, 192, 212),
                                                font_size: 9,
                                                shrink: Fixed::ZERO
                                            )
                                        } on Tap { act_p2.borrow_mut().pending_actions.push(HudAction::ApplyPreset(240, 240)); }
                                        StudioBtn (
                                            tone: ${
                                                if hud.size_label() == "320×240" {
                                                    StudioBtnTone::IndigoActive
                                                } else {
                                                    StudioBtnTone::Ghost
                                                }
                                            },
                                            hint_label: "QVGA Panel",
                                            hint_key: "320×240",
                                            padding: Padding::hv_px(5, 2),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Text (
                                                "320×240",
                                                text_color: Color::rgb(184, 192, 212),
                                                font_size: 9,
                                                shrink: Fixed::ZERO
                                            )
                                        } on Tap { act_p3.borrow_mut().pending_actions.push(HudAction::ApplyPreset(320, 240)); }
                                        StudioBtn (
                                            tone: ${
                                                if hud.size_label() == "480×320" {
                                                    StudioBtnTone::IndigoActive
                                                } else {
                                                    StudioBtnTone::Ghost
                                                }
                                            },
                                            hint_label: "HVGA Panel",
                                            hint_key: "480×320",
                                            padding: Padding::hv_px(5, 2),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Text (
                                                "480×320",
                                                text_color: Color::rgb(184, 192, 212),
                                                font_size: 9,
                                                shrink: Fixed::ZERO
                                            )
                                        } on Tap { act_p4.borrow_mut().pending_actions.push(HudAction::ApplyPreset(480, 320)); }
                                    }
                                    Row (
                                        padding: Padding::all(2),
                                        gap: 2,
                                        border_radius: 6,
                                        border_width: 1,
                                        border_color: Color::rgb(36, 40, 52),
                                        bg_color: Color::rgb(12, 13, 17),
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        StudioBtn (
                                            tone: StudioBtnTone::Ghost,
                                            hint_label: "Rotate W↔H",
                                            hint_key: "O",
                                            padding: Padding::hv_px(5, 3),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Icon (
                                                path: ICON_ROTATE,
                                                color: Color::rgb(180, 188, 208),
                                                size: Dimension::px(11)
                                            )
                                        } on Tap { act_rot.borrow_mut().pending_actions.push(HudAction::RotateOrientation); }
                                        StudioBtn (
                                            tone: ${ if hud.pixel_grid() { StudioBtnTone::CyanActive } else { StudioBtnTone::Ghost } },
                                            hint_label: "Pixel Grid",
                                            hint_key: "G",
                                            padding: Padding::hv_px(5, 3),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Icon (
                                                path: ICON_GRID,
                                                color: ${ if hud.pixel_grid() { Color::rgb(132, 212, 255) } else { Color::rgb(180, 188, 208) } },
                                                size: Dimension::px(11)
                                            )
                                        } on Tap { act_grid.borrow_mut().pending_actions.push(HudAction::TogglePixelGrid); }
                                        StudioBtn (
                                            tone: ${ if hud.help_open() { StudioBtnTone::IndigoActive } else { StudioBtnTone::Ghost } },
                                            hint_label: "Shortcuts",
                                            hint_key: "?",
                                            padding: Padding::hv_px(6, 2),
                                            border_radius: 4,
                                            direction: FlexDirection::Row,
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Text (
                                                "?",
                                                text_color: ${ if hud.help_open() { Color::rgb(198, 208, 255) } else { Color::rgb(180, 188, 208) } },
                                                font_size: 10,
                                                shrink: Fixed::ZERO
                                            )
                                        } on Tap { act_help.borrow_mut().pending_actions.push(HudAction::ToggleHelp); }
                                    }
                                }
                            }
                        }
                    }
                    // Crisp 2-tone Studio dock top bevel (shadow line + specular rim)
                    Row (
                        width: Dimension::FULL,
                        height: 1,
                        bg_color: Color::rgb(9, 10, 14)
                    )
                    Row (
                        width: Dimension::FULL,
                        height: 1,
                        bg_color: Color::rgb(44, 48, 62)
                    )
                    Row (
                        width: Dimension::FULL,
                        height: HUD_HEIGHT - 2,
                        padding: Padding::hv_px(10, 0),
                        gap: 6,
                        bg_color: Color::rgb(19, 21, 26),
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween
                    ) {
                        // Left cluster: glowing live status halo + variant switcher + contextual hint/toast
                        Row (gap: 6, align: AlignItems::Center, shrink: Fixed::ZERO) {
                            Row (
                                width: 14,
                                height: 14,
                                border_radius: 7,
                                align: AlignItems::Center,
                                justify: JustifyContent::Center,
                                shrink: Fixed::ZERO,
                                bg_color: ${
                                    if !hud.diag_summary().is_empty() {
                                        Color::rgb(64, 24, 30)
                                    } else if hud.paused() {
                                        Color::rgb(62, 48, 20)
                                    } else {
                                        Color::rgb(20, 56, 36)
                                    }
                                }
                            ) {
                                View (
                                    width: 6,
                                    height: 6,
                                    border_radius: 3,
                                    shrink: Fixed::ZERO,
                                    bg_color: ${
                                        if !hud.diag_summary().is_empty() {
                                            Color::rgb(244, 92, 100)
                                        } else if hud.paused() {
                                            Color::rgb(244, 186, 76)
                                        } else {
                                            Color::rgb(72, 214, 124)
                                        }
                                    }
                                )
                            }
                            if ${ hud.has_multiple_entries() } {
                                Row (
                                    padding: Padding::all(2),
                                    gap: 2,
                                    border_radius: 8,
                                    border_width: 1,
                                    border_color: Color::rgb(40, 44, 56),
                                    bg_color: Color::rgb(13, 15, 19),
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    StudioBtn (
                                        tone: StudioBtnTone::Ghost,
                                        hint_label: "Prev Variant",
                                        hint_key: "[",
                                        padding: Padding::hv_px(3, 4),
                                        border_radius: 5,
                                        direction: FlexDirection::Row,
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Icon (
                                            path: ICON_CHEVRON_LEFT,
                                            color: Color::rgb(176, 184, 202),
                                            size: Dimension::px(10)
                                        )
                                    } on Tap { act_prev.borrow_mut().pending_actions.push(HudAction::PrevEntry); }
                                    Row (
                                        padding: Padding::hv_px(3, 0),
                                        gap: 4,
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Text (
                                            ${ hud.entry_label().clone() },
                                            text_color: ColorToken::OnSurface,
                                            font_size: 11,
                                            shrink: Fixed::ZERO
                                        )
                                        Row (
                                            padding: Padding::hv_px(4, 1),
                                            border_radius: 4,
                                            bg_color: Color::rgb(28, 31, 40),
                                            align: AlignItems::Center,
                                            shrink: Fixed::ZERO
                                        ) {
                                            Text (
                                                ${ hud.entry_index_badge().clone() },
                                                text_color: ColorToken::OnSurfaceVariant,
                                                font_size: 9,
                                                shrink: Fixed::ZERO
                                            )
                                        }
                                    }
                                    StudioBtn (
                                        tone: StudioBtnTone::Ghost,
                                        hint_label: "Next Variant",
                                        hint_key: "]",
                                        padding: Padding::hv_px(3, 4),
                                        border_radius: 5,
                                        direction: FlexDirection::Row,
                                        align: AlignItems::Center,
                                        shrink: Fixed::ZERO
                                    ) {
                                        Icon (
                                            path: ICON_CHEVRON_RIGHT,
                                            color: Color::rgb(176, 184, 202),
                                            size: Dimension::px(10)
                                        )
                                    } on Tap { act_next.borrow_mut().pending_actions.push(HudAction::NextEntry); }
                                }
                            } else {
                                Row (
                                    padding: Padding::hv_px(8, 4),
                                    border_radius: 7,
                                    border_width: 1,
                                    border_color: Color::rgb(36, 40, 52),
                                    bg_color: Color::rgb(15, 17, 22),
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ hud.entry_label().clone() },
                                        text_color: ColorToken::OnSurface,
                                        font_size: 11,
                                        shrink: Fixed::ZERO
                                    )
                                }
                            }
                            // Stable non-structural contextual pill (flash toast / hover shortcut keycap / stub badge).
                            // Kept outside `if ${ ... }` so hovering a button never invalidates hit-test geometry!
                            Row (
                                padding: Padding::hv_px(7, 3),
                                gap: 5,
                                border_radius: 6,
                                border_width: 1,
                                border_color: ${
                                    if !hud.flash_note().is_empty() {
                                        Color::rgb(44, 102, 68)
                                    } else if !hud.hover_label().is_empty() {
                                        Color::rgb(46, 52, 68)
                                    } else if !hud.stub_badge().is_empty() {
                                        Color::rgb(104, 76, 30)
                                    } else {
                                        Color::rgba(0, 0, 0, 0)
                                    }
                                },
                                bg_color: ${
                                    if !hud.flash_note().is_empty() {
                                        Color::rgb(20, 48, 32)
                                    } else if !hud.hover_label().is_empty() {
                                        Color::rgb(25, 28, 36)
                                    } else if !hud.stub_badge().is_empty() {
                                        Color::rgb(50, 36, 16)
                                    } else {
                                        Color::rgba(0, 0, 0, 0)
                                    }
                                },
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) {
                                Text (
                                    ${
                                        if !hud.flash_note().is_empty() {
                                            hud.flash_note().clone()
                                        } else if !hud.hover_label().is_empty() {
                                            hud.hover_label().clone()
                                        } else {
                                            hud.stub_badge().clone()
                                        }
                                    },
                                    text_color: ${
                                        if !hud.flash_note().is_empty() {
                                            Color::rgb(132, 232, 164)
                                        } else if !hud.hover_label().is_empty() {
                                            Color::rgb(194, 202, 220)
                                        } else {
                                            Color::rgb(246, 200, 108)
                                        }
                                    },
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                                Row (
                                    padding: Padding::hv_px(4, 1),
                                    border_radius: 4,
                                    border_width: 1,
                                    border_color: ${
                                        if hud.flash_note().is_empty() && !hud.hover_key().is_empty() {
                                            Color::rgb(62, 68, 88)
                                        } else {
                                            Color::rgba(0, 0, 0, 0)
                                        }
                                    },
                                    bg_color: ${
                                        if hud.flash_note().is_empty() && !hud.hover_key().is_empty() {
                                            Color::rgb(35, 40, 52)
                                        } else {
                                            Color::rgba(0, 0, 0, 0)
                                        }
                                    },
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) {
                                    Text (
                                        ${ if hud.flash_note().is_empty() { hud.hover_key().clone() } else { String::new() } },
                                        text_color: Color::rgb(218, 224, 240),
                                        font_size: 9,
                                        shrink: Fixed::ZERO
                                    )
                                }
                            }
                        }

                        // Right cluster: recessed Studio control capsules + primary Snap CTA
                        Row (gap: 5, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        // Viewport & Color Format recessed capsule well
                        Row (
                            padding: Padding::all(2),
                            gap: 2,
                            border_radius: 8,
                            border_width: 1,
                            border_color: Color::rgb(40, 44, 56),
                            bg_color: Color::rgb(13, 15, 19),
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            StudioBtn (
                                tone: ${
                                    if hud.locked() {
                                        StudioBtnTone::IndigoActive
                                    } else {
                                        StudioBtnTone::Ghost
                                    }
                                },
                                hint_label: "Lock / Free Size",
                                hint_key: "L",
                                padding: Padding::hv_px(6, 4),
                                gap: 4,
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_lock.borrow_mut().pending_actions.push(HudAction::ToggleLock);
                            } {
                                Icon (
                                    path: ${ if hud.locked() { ICON_LOCK } else { ICON_UNLOCK } },
                                    color: ${
                                        if hud.locked() {
                                            Color::rgb(164, 178, 255)
                                        } else {
                                            Color::rgb(156, 164, 180)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                                Text (
                                    ${ hud.size_label().clone() },
                                    text_color: ${
                                        if hud.locked() {
                                            Color::rgb(206, 214, 255)
                                        } else {
                                            Color::rgb(190, 196, 210)
                                        }
                                    },
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                            if ${ hud.locked() } {
                                View (
                                    width: 1,
                                    height: 13,
                                    bg_color: Color::rgb(38, 42, 54),
                                    shrink: Fixed::ZERO
                                ) {}
                                StudioBtn (
                                    tone: StudioBtnTone::Ghost,
                                    hint_label: "Zoom Out",
                                    hint_key: "-",
                                    padding: Padding::hv_px(3, 4),
                                    border_radius: 5,
                                    direction: FlexDirection::Row,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) on Tap {
                                    act_zout.borrow_mut().pending_actions.push(HudAction::ZoomOut);
                                } {
                                    Icon (
                                        path: ICON_MINUS,
                                        color: Color::rgb(164, 170, 188),
                                        size: Dimension::px(10)
                                    )
                                }
                                Text (
                                    ${ hud.scale_label().clone() },
                                    text_color: Color::rgb(212, 218, 232),
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                                StudioBtn (
                                    tone: StudioBtnTone::Ghost,
                                    hint_label: "Zoom In",
                                    hint_key: "+",
                                    padding: Padding::hv_px(3, 4),
                                    border_radius: 5,
                                    direction: FlexDirection::Row,
                                    align: AlignItems::Center,
                                    shrink: Fixed::ZERO
                                ) on Tap {
                                    act_zin.borrow_mut().pending_actions.push(HudAction::ZoomIn);
                                } {
                                    Icon (
                                        path: ICON_PLUS,
                                        color: Color::rgb(164, 170, 188),
                                        size: Dimension::px(10)
                                    )
                                }
                            }
                            View (
                                width: 1,
                                height: 13,
                                bg_color: Color::rgb(38, 42, 54),
                                shrink: Fixed::ZERO
                            ) {}
                            StudioBtn (
                                tone: ${
                                    if hud.is_rgb565() {
                                        StudioBtnTone::CyanActive
                                    } else {
                                        StudioBtnTone::Ghost
                                    }
                                },
                                hint_label: "Color Format",
                                hint_key: "F",
                                padding: Padding::hv_px(6, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_fmt.borrow_mut().pending_actions.push(HudAction::ToggleFormat);
                            } {
                                Text (
                                    ${ if hud.is_rgb565() { "565" } else { "RGBA" } },
                                    text_color: ${
                                        if hud.is_rgb565() {
                                            Color::rgb(132, 212, 255)
                                        } else {
                                            Color::rgb(162, 168, 186)
                                        }
                                    },
                                    font_size: 10,
                                    shrink: Fixed::ZERO
                                )
                            }
                        }

                        // Transport, Reload, Theme & Audio recessed capsule well
                        Row (
                            padding: Padding::all(2),
                            gap: 1,
                            border_radius: 8,
                            border_width: 1,
                            border_color: Color::rgb(40, 44, 56),
                            bg_color: Color::rgb(13, 15, 19),
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            StudioBtn (
                                tone: ${
                                    if hud.paused() {
                                        StudioBtnTone::AmberActive
                                    } else {
                                        StudioBtnTone::Ghost
                                    }
                                },
                                hint_label: "Play / Pause",
                                hint_key: "Space",
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_pause.borrow_mut().pending_actions.push(HudAction::TogglePause);
                            } {
                                Icon (
                                    path: ${ if hud.paused() { ICON_PLAY } else { ICON_PAUSE } },
                                    color: ${
                                        if hud.paused() {
                                            Color::rgb(248, 204, 112)
                                        } else {
                                            Color::rgb(104, 218, 142)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                            }
                            StudioBtn (
                                tone: StudioBtnTone::Ghost,
                                hint_label: "Step +16ms",
                                hint_key: ".",
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_step.borrow_mut().pending_actions.push(HudAction::StepFrame);
                            } {
                                Icon (
                                    path: ICON_STEP,
                                    color: Color::rgb(180, 186, 204),
                                    size: Dimension::px(11)
                                )
                            }
                            View (
                                width: 1,
                                height: 13,
                                bg_color: Color::rgb(38, 42, 54),
                                shrink: Fixed::ZERO
                            ) {}
                            StudioBtn (
                                tone: StudioBtnTone::Ghost,
                                hint_label: "Reload",
                                hint_key: "R",
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_reload.borrow_mut().pending_actions.push(HudAction::Reload);
                            } {
                                Icon (
                                    path: ICON_REFRESH,
                                    color: Color::rgb(180, 186, 204),
                                    size: Dimension::px(11)
                                )
                            }
                            View (
                                width: 1,
                                height: 13,
                                bg_color: Color::rgb(38, 42, 54),
                                shrink: Fixed::ZERO
                            ) {}
                            StudioBtn (
                                tone: ${
                                    if hud.theme_dark() {
                                        StudioBtnTone::Ghost
                                    } else {
                                        StudioBtnTone::AmberActive
                                    }
                                },
                                hint_label: "Guest Theme",
                                hint_key: "T",
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_theme.borrow_mut().pending_actions.push(HudAction::ToggleTheme);
                            } {
                                Icon (
                                    path: ${ if hud.theme_dark() { ICON_MOON } else { ICON_SUN } },
                                    color: ${
                                        if hud.theme_dark() {
                                            Color::rgb(188, 196, 218)
                                        } else {
                                            Color::rgb(250, 208, 108)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                            }
                            StudioBtn (
                                tone: ${
                                    if hud.audio_muted() {
                                        StudioBtnTone::CoralActive
                                    } else {
                                        StudioBtnTone::Ghost
                                    }
                                },
                                hint_label: "Audio Mute",
                                hint_key: "M",
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_audio.borrow_mut().pending_actions.push(HudAction::ToggleAudioMute);
                            } {
                                Icon (
                                    path: ${ if hud.audio_muted() { ICON_VOLUME_OFF } else { ICON_VOLUME_ON } },
                                    color: ${
                                        if hud.audio_muted() {
                                            Color::rgb(246, 128, 136)
                                        } else {
                                            Color::rgb(180, 186, 204)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                            }
                            View (
                                width: 1,
                                height: 13,
                                bg_color: Color::rgb(38, 42, 54),
                                shrink: Fixed::ZERO
                            )
                            StudioBtn (
                                tone: ${
                                    if hud.inspector_open() {
                                        StudioBtnTone::IndigoActive
                                    } else {
                                        StudioBtnTone::Ghost
                                    }
                                },
                                hint_label: "Inspector",
                                hint_key: "I",
                                padding: Padding::hv_px(5, 4),
                                border_radius: 5,
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
                            ) on Tap {
                                act_insp.borrow_mut().pending_actions.push(HudAction::ToggleInspector);
                            } {
                                Icon (
                                    path: ICON_INSPECTOR,
                                    color: ${
                                        if hud.inspector_open() {
                                            Color::rgb(176, 190, 255)
                                        } else {
                                            Color::rgb(180, 186, 204)
                                        }
                                    },
                                    size: Dimension::px(11)
                                )
                            }
                        }

                        // Composite .mirx embedded asset switcher pill
                        if ${ hud.has_assets() } {
                            StudioBtn (
                                tone: ${
                                    if hud.viewing_assets() {
                                        StudioBtnTone::IndigoActive
                                    } else {
                                        StudioBtnTone::Ghost
                                    }
                                },
                                hint_label: "Bundle Assets",
                                hint_key: "F2",
                                padding: Padding::hv_px(7, 5),
                                gap: 4,
                                border_radius: 7,
                                border_width: 1,
                                border_color: Color::rgb(42, 46, 58),
                                direction: FlexDirection::Row,
                                align: AlignItems::Center,
                                shrink: Fixed::ZERO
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
                        StudioBtn (
                            tone: StudioBtnTone::Accent,
                            hint_label: "Save PNG",
                            hint_key: "Cmd+S",
                            padding: Padding::hv_px(9, 5),
                            gap: 4,
                            border_radius: 7,
                            direction: FlexDirection::Row,
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) on Tap {
                            act_snap.borrow_mut().pending_actions.push(HudAction::SaveSnapshot);
                        } {
                            Icon (
                                path: ICON_CAMERA,
                                color: Color::rgb(212, 220, 255),
                                size: Dimension::px(11)
                            )
                            Text (
                                "Snap",
                                text_color: Color::rgb(232, 236, 255),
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
}

/// Snapshot options for headless Studio chrome visual verification.
#[derive(Clone, Copy, Debug, Default)]
pub struct StudioSnapshotOptions {
    pub scale: u8,
    pub diag_expanded: bool,
    pub inspector_open: bool,
    pub help_open: bool,
    pub pixel_grid: bool,
    pub hover_pos: Option<(i32, i32)>,
    pub eyedropper_guest_pos: Option<(u16, u16)>,
}

/// Render a headless PNG of the complete Studio Host UI with full options.
pub fn render_studio_chrome_snapshot_with_options(
    mut session: PreviewSession,
    win_w: u16,
    win_h: u16,
    opts: StudioSnapshotOptions,
    out_png: &std::path::Path,
) -> Result<(), String> {
    use mirui::app::{App, AppConfig};
    use mirui::input::event::input::{InputEvent, PointerKind};
    use mirui::surface::framebuf::FramebufSurface;

    let (gw, gh, rgba) = session.guest_rgba_pixels();
    let initial_frame = GuestFrameBuffer::from_rgba(gw, gh, rgba);
    let initial_eye = opts.eyedropper_guest_pos.and_then(|(x, y)| {
        session
            .sample_guest_pixel(x, y)
            .map(|(r, g, b)| (x, y, r, g, b))
    });

    let shared = Rc::new(RefCell::new(SharedHostState {
        session,
        frame: initial_frame,
        guest_rect: Rect::new(0, 0, gw, gh),
        scale: opts.scale.clamp(1, 6),
        hud_visible: true,
        diag_expanded: opts.diag_expanded,
        inspector_open: opts.inspector_open,
        help_open: opts.help_open,
        pixel_grid: opts.pixel_grid,
        watcher: None,
        flash_note: None,
        hovered_hint: None,
        eyedropper: initial_eye,
        cursor_pointer: false,
        pending_actions: Vec::new(),
        hud_dirty: false,
        hover_dirty: false,
        eyedropper_dirty: false,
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
    app.with_widget(studio_btn_view::view());
    app.add_resource(StudioHoverTracker(Rc::clone(&shared)));
    app.add_system(studio_hover_sync_system::system());

    let hud_model = shared.borrow().build_hud_model();
    let hud = app.add_model(hud_model).finish();
    let root = app.spawn_root().id();
    app.compose(root, preview_host_ui(hud.clone(), Rc::clone(&shared)));
    app.step();

    if let Some((hx, hy)) = opts.hover_pos {
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(hx),
            y: Fixed::from_int(hy),
        });
        app.step();
        let (label, key) = {
            let st = shared.borrow();
            assert!(
                st.cursor_pointer && st.hovered_hint.is_some(),
                "hover at ({hx},{hy}) should activate StudioBtn hover hint, got cursor_pointer={} hint={:?}",
                st.cursor_pointer,
                st.hovered_hint
            );
            st.hovered_hint
                .map(|(l, k)| (l.to_string(), k.to_string()))
                .unwrap_or_default()
        };
        hud.set_hover_hint(label, key);
        app.step();
        assert!(
            shared.borrow().cursor_pointer && shared.borrow().hovered_hint.is_some(),
            "hover must stay rock-solid across hint update (zero flicker!)"
        );
    }

    let tex = app
        .snapshot()
        .map_err(|err| format!("studio snapshot render failed: {err:?}"))?
        .ok_or_else(|| "studio snapshot produced no frame".to_string())?;
    mirui::preview::save_png(out_png, &tex)
        .map_err(|err| format!("failed to save studio snapshot: {err}"))
}

/// Render a headless PNG of the complete Studio Host UI (stage + bezel + dot grid +
/// Studio control dock + optional diagnostic drawer).
pub fn render_studio_chrome_snapshot(
    session: PreviewSession,
    win_w: u16,
    win_h: u16,
    scale: u8,
    diag_expanded: bool,
    out_png: &std::path::Path,
) -> Result<(), String> {
    render_studio_chrome_snapshot_with_options(
        session,
        win_w,
        win_h,
        StudioSnapshotOptions {
            scale,
            diag_expanded,
            ..StudioSnapshotOptions::default()
        },
        out_png,
    )
}

/// Same as [`render_studio_chrome_snapshot`], optionally simulating a mouse hover
/// at logical `(x, y)` so hover feedback & keycap shortcut hints are verified in pixels.
pub fn render_studio_chrome_snapshot_with_hover(
    session: PreviewSession,
    win_w: u16,
    win_h: u16,
    scale: u8,
    diag_expanded: bool,
    hover_pos: Option<(i32, i32)>,
    out_png: &std::path::Path,
) -> Result<(), String> {
    render_studio_chrome_snapshot_with_options(
        session,
        win_w,
        win_h,
        StudioSnapshotOptions {
            scale,
            diag_expanded,
            hover_pos,
            ..StudioSnapshotOptions::default()
        },
        out_png,
    )
}
