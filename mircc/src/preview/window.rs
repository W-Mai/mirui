//! Desktop interactive Host for `mircc preview`, built on `mirui`'s
//! `SoftbufferHost` (`winit 0.30` + `softbuffer`) with a Dual-`App` sandbox
//! (Host chrome + isolated Guest `App<FramebufSurface>`), Studio-styled reactive
//! 28px HUD toolbar, live free-flowing / device-frame locked viewport switching,
//! and transactional hot reload.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use mirui::app::plugin::Plugin;
use mirui::app::{App, AppConfig};
use mirui::ecs::{Entity, World};
use mirui::input::event::input::{InputEvent, PhysicalKey};
use mirui::prelude::*;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::factory::RendererFactory;
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::surface::Surface;
use mirui::surface::softbuffer::{SoftbufferConfig, SoftbufferSurface, softbuffer_host};
use mirui::types::{Color, Dimension, Fixed, Point, Rect};
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirui::ui::theme::{ColorToken, Theme};

use super::config::{PreviewConfig, PreviewTheme};
use super::session::{PreviewSession, build_preview_font_manager};
use super::watcher::FileWatcher;

const HUD_HEIGHT: i32 = 30;
const DIAG_HEIGHT: i32 = 24;
const STAGE_PADDING: i32 = 16;

/// Studio dark theme aligned with the mirui Playground palette.
fn studio_theme() -> Theme {
    let rgb = Color::rgb;
    Theme::dark().with_many([
        (ColorToken::Surface, rgb(16, 17, 20)),
        (ColorToken::OnSurface, rgb(236, 236, 238)),
        (ColorToken::SurfaceVariant, rgb(26, 28, 34)),
        (ColorToken::OnSurfaceVariant, rgb(154, 158, 170)),
        (ColorToken::Outline, rgb(48, 52, 62)),
        (ColorToken::Primary, rgb(111, 130, 255)),
        (ColorToken::OnPrimary, rgb(14, 15, 18)),
        (ColorToken::Success, rgb(64, 192, 104)),
        (ColorToken::Error, rgb(224, 68, 78)),
    ])
}

/// Reactive host chrome state driven through mirui's high-level `#[model]` API
/// (zero direct `World` mutation).
#[mirui::model]
struct PreviewHud {
    #[observe]
    pub entry_label: String,
    #[observe]
    pub size_badge: String,
    #[observe]
    pub mode_badge: String,
    #[observe]
    pub format_badge: String,
    #[observe]
    pub stub_badge: String,
    #[observe]
    pub flash_note: String,
    #[observe]
    pub diag_error: String,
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
    pub frame_rev: u64,
}

#[mirui::model]
impl PreviewHud {
    #[allow(clippy::too_many_arguments)]
    fn apply_snapshot(
        &mut self,
        entry_label: String,
        size_badge: String,
        mode_badge: String,
        format_badge: String,
        stub_badge: String,
        flash_note: String,
        diag_error: String,
        theme_dark: bool,
        paused: bool,
        locked: bool,
        hud_visible: bool,
        has_assets: bool,
    ) {
        self.entry_label = entry_label;
        self.size_badge = size_badge;
        self.mode_badge = mode_badge;
        self.format_badge = format_badge;
        self.stub_badge = stub_badge;
        self.flash_note = flash_note;
        self.diag_error = diag_error;
        self.theme_dark = theme_dark;
        self.paused = paused;
        self.locked = locked;
        self.hud_visible = hud_visible;
        self.has_assets = has_assets;
        self.frame_rev = self.frame_rev.wrapping_add(1);
    }

    fn bump_frame(&mut self) {
        self.frame_rev = self.frame_rev.wrapping_add(1);
    }
}

struct GuestFrameBuffer {
    width: u16,
    height: u16,
    byte_len: usize,
    pixels: SharedTexturePixels,
    texture: Texture<'static>,
}

impl GuestFrameBuffer {
    fn from_rgba(width: u16, height: u16, rgba: &[u8]) -> Option<Self> {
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

    fn update(&mut self, width: u16, height: u16, rgba: &[u8]) {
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

#[derive(Clone, Copy, Debug)]
enum HudAction {
    ToggleTheme,
    TogglePause,
    ToggleLock,
    SaveSnapshot,
    ToggleAssets,
}

struct SharedHostState {
    session: PreviewSession,
    frame: Option<GuestFrameBuffer>,
    guest_rect: Rect,
    scale: u8,
    hud_visible: bool,
    watcher: Option<FileWatcher>,
    flash_note: Option<(String, u32)>,
    pending_actions: Vec<HudAction>,
    hud_dirty: bool,
    frame_dirty: bool,
    title_dirty: bool,
}

impl SharedHostState {
    fn sync_guest_pixels(&mut self) {
        let (w, h, rgba) = self.session.guest_rgba_pixels();
        if let Some(frame) = self.frame.as_mut() {
            frame.update(w, h, rgba);
        } else {
            self.frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        }
        self.frame_dirty = true;
    }

    fn window_title(&self) -> String {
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

    fn build_hud_model(&self) -> PreviewHud {
        let (w, h) = self.session.logical_size();
        PreviewHud {
            entry_label: self.session.status_label().to_string(),
            size_badge: format!("{w}×{h}"),
            mode_badge: if self.session.is_size_locked() {
                format!("LOCK {}×", self.scale)
            } else {
                "FREE".to_string()
            },
            format_badge: self.session.format().as_str().to_string(),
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
            diag_error: self
                .session
                .last_error()
                .map(compact_diag_line)
                .unwrap_or_default(),
            theme_dark: self.session.theme() == PreviewTheme::Dark,
            paused: self.session.paused(),
            locked: self.session.is_size_locked(),
            hud_visible: self.hud_visible,
            has_assets: !self.session.assets().is_empty(),
            frame_rev: 0,
        }
    }

    fn push_hud(&self, hud: &mut PreviewHudHandle) {
        let (w, h) = self.session.logical_size();
        hud.apply_snapshot(
            self.session.status_label().to_string(),
            format!("{w}×{h}"),
            if self.session.is_size_locked() {
                format!("LOCK {}×", self.scale)
            } else {
                "FREE".to_string()
            },
            self.session.format().as_str().to_string(),
            if self.session.stubbed_extensions().is_empty() {
                String::new()
            } else {
                format!("stub: {}", self.session.stubbed_extensions().join(","))
            },
            self.flash_note
                .as_ref()
                .map(|(m, _)| m.clone())
                .unwrap_or_default(),
            self.session
                .last_error()
                .map(compact_diag_line)
                .unwrap_or_default(),
            self.session.theme() == PreviewTheme::Dark,
            self.session.paused(),
            self.session.is_size_locked(),
            self.hud_visible,
            !self.session.assets().is_empty(),
        );
    }

    fn save_quick_snapshot(&mut self) {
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

    fn apply_action(&mut self, action: HudAction) {
        match action {
            HudAction::ToggleTheme => {
                self.session.toggle_theme();
                self.sync_guest_pixels();
                self.hud_dirty = true;
            }
            HudAction::TogglePause => {
                self.session.toggle_paused();
                self.hud_dirty = true;
            }
            HudAction::ToggleLock => {
                self.session.toggle_size_lock();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
            HudAction::SaveSnapshot => {
                self.save_quick_snapshot();
            }
            HudAction::ToggleAssets => {
                let _ = self.session.toggle_asset_browser();
                self.sync_guest_pixels();
                self.hud_dirty = true;
                self.title_dirty = true;
            }
        }
    }

    fn map_pointer_to_guest(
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

fn compact_diag_line(err: &str) -> String {
    let first = err.lines().next().unwrap_or(err);
    if first.len() > 116 {
        format!("Build error: {}...", &first[..113])
    } else {
        format!("Build error: {first}")
    }
}

#[mirui::component]
#[derive(Default)]
struct GuestStageView {
    #[property]
    state: Option<Rc<RefCell<SharedHostState>>>,
    /// Reactive revision counter bound from `PreviewHud::frame_rev` so pixel
    /// updates mark this widget dirty without touching `World`.
    #[property]
    rev: u64,
}

#[mirui::view(component = GuestStageView, name = "GuestStageView", priority = 50)]
fn guest_stage_view(comp: component!(), paint: paint!()) {
    let _ = comp.rev;
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let mut state = shared.borrow_mut();

    let stage_w = rect.w.to_f32().max(1.0);
    let stage_h = rect.h.to_f32().max(1.0);

    let dst = if state.session.is_size_locked() {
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

    if state.session.is_size_locked() {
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
            color: Color::rgb(52, 56, 68),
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

struct PreviewHostPlugin {
    state: Rc<RefCell<SharedHostState>>,
}

impl<B: Surface, F: RendererFactory<B>> Plugin<B, F> for PreviewHostPlugin {
    fn build(&mut self, _app: &mut App<B, F>) {}

    fn on_event(&mut self, _world: &mut World, event: &InputEvent) -> bool {
        let mut st = self.state.borrow_mut();

        match event {
            InputEvent::Key {
                physical: Some(key),
                pressed: true,
                modifiers,
                ..
            } => {
                let mods = modifiers.unwrap_or_default();
                let cmd_or_ctrl = mods.meta || mods.control;

                if cmd_or_ctrl && *key == PhysicalKey::KeyS {
                    st.save_quick_snapshot();
                    return true;
                }
                if *key == PhysicalKey::Tab && !mods.control && !mods.alt && !mods.meta {
                    st.hud_visible = !st.hud_visible;
                    st.hud_dirty = true;
                    return true;
                }

                // Single-key shortcuts only fire when Guest has no focused text editor.
                if !cmd_or_ctrl && !mods.alt && !st.session.guest_wants_keyboard() {
                    match key {
                        PhysicalKey::BracketLeft => {
                            let _ = st.session.step_entry(-1);
                            st.sync_guest_pixels();
                            st.hud_dirty = true;
                            st.title_dirty = true;
                            return true;
                        }
                        PhysicalKey::BracketRight => {
                            let _ = st.session.step_entry(1);
                            st.sync_guest_pixels();
                            st.hud_dirty = true;
                            st.title_dirty = true;
                            return true;
                        }
                        PhysicalKey::KeyT => {
                            st.apply_action(HudAction::ToggleTheme);
                            return true;
                        }
                        PhysicalKey::Space => {
                            st.apply_action(HudAction::TogglePause);
                            return true;
                        }
                        PhysicalKey::Period => {
                            st.session.set_paused(true);
                            if st.session.tick_ms(16, true) {
                                st.sync_guest_pixels();
                            }
                            st.hud_dirty = true;
                            return true;
                        }
                        PhysicalKey::KeyL => {
                            st.apply_action(HudAction::ToggleLock);
                            return true;
                        }
                        PhysicalKey::Equal => {
                            st.scale = (st.scale + 1).min(6);
                            st.hud_dirty = true;
                            return true;
                        }
                        PhysicalKey::Minus => {
                            st.scale = st.scale.saturating_sub(1).max(1);
                            st.hud_dirty = true;
                            return true;
                        }
                        PhysicalKey::KeyR => {
                            if let Err(err) = st.session.reload() {
                                eprintln!("mircc preview reload error:\n{err}");
                            }
                            st.sync_guest_pixels();
                            st.hud_dirty = true;
                            st.title_dirty = true;
                            return true;
                        }
                        PhysicalKey::F2 => {
                            st.apply_action(HudAction::ToggleAssets);
                            return true;
                        }
                        _ => {}
                    }
                }
                if st.session.send_input(event.clone()) {
                    st.sync_guest_pixels();
                }
                true
            }
            InputEvent::PointerDown { kind, id, x, y } => {
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, false) {
                    if st.session.send_input(InputEvent::PointerDown {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    }) {
                        st.sync_guest_pixels();
                    }
                    return true;
                }
                false
            }
            InputEvent::PointerMove { kind, id, x, y } => {
                let captured = st.session.guest_wants_pointer();
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, captured) {
                    if st.session.send_input(InputEvent::PointerMove {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    }) {
                        st.sync_guest_pixels();
                    }
                    return true;
                }
                false
            }
            InputEvent::PointerUp { kind, id, x, y } => {
                let captured = st.session.guest_wants_pointer();
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, captured) {
                    if st.session.send_input(InputEvent::PointerUp {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    }) {
                        st.sync_guest_pixels();
                    }
                    return true;
                }
                false
            }
            InputEvent::PointerCancel { kind, id, x, y } => {
                let captured = st.session.guest_wants_pointer();
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, captured) {
                    if st.session.send_input(InputEvent::PointerCancel {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    }) {
                        st.sync_guest_pixels();
                    }
                    return true;
                }
                false
            }
            InputEvent::Wheel { dx, dy, x, y } => {
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, false) {
                    if st.session.send_input(InputEvent::Wheel {
                        dx: *dx,
                        dy: *dy,
                        x: gx,
                        y: gy,
                    }) {
                        st.sync_guest_pixels();
                    }
                    return true;
                }
                false
            }
            InputEvent::Key { .. } | InputEvent::TextCommitted(_) | InputEvent::TextInput(_) => {
                if st.session.send_input(event.clone()) {
                    st.sync_guest_pixels();
                }
                true
            }
            _ => false,
        }
    }
}

#[mirui::compose]
fn preview_host_ui(hud: model!(PreviewHud), state: Rc<RefCell<SharedHostState>>) -> Entity {
    let act_lock = Rc::clone(&state);
    let act_theme = Rc::clone(&state);
    let act_pause = Rc::clone(&state);
    let act_snap = Rc::clone(&state);
    let act_assets = Rc::clone(&state);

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
            if !hud.diag_error().is_empty() {
                Row (
                    width: Dimension::FULL,
                    height: DIAG_HEIGHT,
                    padding: Padding::hv_px(10, 0),
                    bg_color: ColorToken::Error,
                    align: AlignItems::Center
                ) {
                    Text (
                        ${ hud.diag_error().clone() },
                        text_color: Color::rgb(255, 245, 245),
                        font_size: 11
                    )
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
                    bg_color: Color::rgb(20, 21, 24),
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    // Left: live status dot + entry title + structured metadata pills
                    Row (gap: 6, align: AlignItems::Center) {
                        View (
                            width: 6,
                            height: 6,
                            border_radius: 3,
                            bg_color: ${
                                if !hud.diag_error().is_empty() {
                                    Color::rgb(240, 88, 96)
                                } else if hud.paused() {
                                    Color::rgb(236, 180, 68)
                                } else {
                                    Color::rgb(64, 192, 104)
                                }
                            }
                        )
                        Text (
                            ${ hud.entry_label().clone() },
                            text_color: ColorToken::OnSurface,
                            font_size: 11
                        )
                        Row (
                            padding: Padding::hv_px(6, 2),
                            border_radius: 4,
                            bg_color: ColorToken::SurfaceVariant,
                            align: AlignItems::Center
                        ) {
                            Text (
                                ${ hud.size_badge().clone() },
                                text_color: ColorToken::OnSurfaceVariant,
                                font_size: 10
                            )
                        }
                        Row (
                            padding: Padding::hv_px(6, 2),
                            border_radius: 4,
                            bg_color: ColorToken::SurfaceVariant,
                            align: AlignItems::Center
                        ) {
                            Text (
                                ${ hud.format_badge().clone() },
                                text_color: ColorToken::OnSurfaceVariant,
                                font_size: 10
                            )
                        }
                        if !hud.stub_badge().is_empty() {
                            Row (
                                padding: Padding::hv_px(6, 2),
                                border_radius: 4,
                                bg_color: Color::rgb(64, 48, 22),
                                align: AlignItems::Center
                            ) {
                                Text (
                                    ${ hud.stub_badge().clone() },
                                    text_color: Color::rgb(246, 200, 104),
                                    font_size: 10
                                )
                            }
                        }
                        if !hud.flash_note().is_empty() {
                            Row (
                                padding: Padding::hv_px(6, 2),
                                border_radius: 4,
                                bg_color: Color::rgb(26, 56, 38),
                                align: AlignItems::Center
                            ) {
                                Text (
                                    ${ hud.flash_note().clone() },
                                    text_color: Color::rgb(120, 228, 154),
                                    font_size: 10
                                )
                            }
                        }
                    }

                    // Right: clickable Studio pill controls
                    Row (gap: 5, align: AlignItems::Center) {
                        Row (
                            padding: Padding::hv_px(7, 3),
                            border_radius: 5,
                            bg_color: ${ if hud.locked() { Color::rgb(38, 46, 76) } else { Color::rgb(32, 34, 39) } },
                            align: AlignItems::Center
                        ) {
                            Text (
                                ${ hud.mode_badge().clone() },
                                text_color: ${ if hud.locked() { Color::rgb(154, 170, 255) } else { Color::rgb(176, 180, 192) } },
                                font_size: 10
                            )
                        } on Tap { act_lock.borrow_mut().pending_actions.push(HudAction::ToggleLock); }
                        Row (
                            padding: Padding::hv_px(7, 3),
                            border_radius: 5,
                            bg_color: Color::rgb(32, 34, 39),
                            align: AlignItems::Center
                        ) {
                            Text (
                                ${ if hud.theme_dark() { "Dark" } else { "Light" } },
                                text_color: Color::rgb(212, 216, 226),
                                font_size: 10
                            )
                        } on Tap { act_theme.borrow_mut().pending_actions.push(HudAction::ToggleTheme); }
                        Row (
                            padding: Padding::hv_px(7, 3),
                            border_radius: 5,
                            bg_color: Color::rgb(32, 34, 39),
                            align: AlignItems::Center
                        ) {
                            Text (
                                ${ if hud.paused() { "Paused" } else { "Live" } },
                                text_color: ${ if hud.paused() { Color::rgb(246, 200, 104) } else { Color::rgb(104, 214, 140) } },
                                font_size: 10
                            )
                        } on Tap { act_pause.borrow_mut().pending_actions.push(HudAction::TogglePause); }
                        if hud.has_assets() {
                            Row (
                                padding: Padding::hv_px(7, 3),
                                border_radius: 5,
                                bg_color: Color::rgb(32, 34, 39),
                                align: AlignItems::Center
                            ) {
                                Text (
                                    "Assets",
                                    text_color: Color::rgb(212, 216, 226),
                                    font_size: 10
                                )
                            } on Tap { act_assets.borrow_mut().pending_actions.push(HudAction::ToggleAssets); }
                        }
                        Row (
                            padding: Padding::hv_px(7, 3),
                            border_radius: 5,
                            bg_color: Color::rgb(42, 50, 82),
                            align: AlignItems::Center
                        ) {
                            Text (
                                "Snap",
                                text_color: Color::rgb(166, 180, 255),
                                font_size: 10
                            )
                        } on Tap { act_snap.borrow_mut().pending_actions.push(HudAction::SaveSnapshot); }
                    }
                }
            }
        }
    }
}

fn initial_scale(config: &PreviewConfig, session: &PreviewSession) -> u8 {
    if let Some(scale) = config.scale {
        return scale.clamp(1, 6);
    }
    if session.is_size_locked() {
        let (gw, gh) = session.logical_size();
        if gw <= 180 && gh <= 160 {
            return 3;
        }
        if gw <= 260 || gh <= 240 {
            return 2;
        }
    }
    1
}

/// Launch the interactive desktop preview window on `SoftbufferHost`.
pub fn run_window(config: PreviewConfig) -> Result<(), String> {
    let mut session = PreviewSession::open(config.clone())?;
    if config.at_ms > 0 {
        session.advance_ms(config.at_ms);
    }

    let scale = initial_scale(&config, &session);
    let (gw, gh) = session.logical_size();
    let hud_h = if config.hud { HUD_HEIGHT as u16 } else { 0 };
    let (win_w, win_h) = if session.is_size_locked() {
        let scaled_w = gw.saturating_mul(u16::from(scale)).saturating_add(32);
        let scaled_h = gh.saturating_mul(u16::from(scale)).saturating_add(32);
        (
            scaled_w.clamp(420, 1280),
            scaled_h.clamp(220, 820).saturating_add(hud_h),
        )
    } else {
        (
            gw.clamp(420, 1280),
            gh.clamp(220, 820).saturating_add(hud_h),
        )
    };

    let (w, h, rgba) = session.guest_rgba_pixels();
    let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);

    let shared = Rc::new(RefCell::new(SharedHostState {
        session,
        frame: initial_frame,
        guest_rect: Rect::new(0, 0, gw, gh),
        scale,
        hud_visible: config.hud,
        watcher: None,
        flash_note: None,
        pending_actions: Vec::new(),
        hud_dirty: false,
        frame_dirty: false,
        title_dirty: false,
    }));

    let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
    let hud_slot_build = Rc::clone(&hud_slot);

    let title = shared.borrow().window_title();
    let build_state = Rc::clone(&shared);
    let tick_state = Rc::clone(&shared);
    let watch_enabled = config.watch;

    softbuffer_host(title, win_w, win_h)
        .with_config(
            SoftbufferConfig::default()
                .with_resizable(true)
                .with_min_size(320, 160)
                .with_target_fps(60),
        )
        .run_with_hooks(
            move |surface: SoftbufferSurface, waker| {
                let fonts = build_preview_font_manager(&[]).expect("embedded Geist preview font");
                let mut app = App::builder(surface)
                    .with_fonts(fonts)
                    .with_config(AppConfig::default())
                    .build();
                let _ = app.set_theme(studio_theme());
                app.with_default_systems();
                app.with_widget(guest_stage_view::view());
                app.add_plugin(PreviewHostPlugin {
                    state: Rc::clone(&build_state),
                });

                let (initial_hud, watch_paths, should_watch) = {
                    let st = build_state.borrow();
                    (
                        st.build_hud_model(),
                        st.session.watched_paths().to_vec(),
                        watch_enabled && st.session.target().is_watchable(),
                    )
                };

                if should_watch && !watch_paths.is_empty() {
                    let waker_bg = waker.clone();
                    let watcher = FileWatcher::start(watch_paths, move || {
                        let _ = waker_bg.wake();
                    });
                    build_state.borrow_mut().watcher = Some(watcher);
                }

                let hud = app.add_model(initial_hud).finish();
                *hud_slot_build.borrow_mut() = Some(hud.clone());

                let root = app.spawn_root().id();
                app.compose(root, preview_host_ui(hud, Rc::clone(&build_state)));
                app.step();
                app
            },
            move |app, tick| {
                let mut st = tick_state.borrow_mut();

                // 1. Drain clickable HUD pill actions.
                if !st.pending_actions.is_empty() {
                    let actions: Vec<HudAction> = st.pending_actions.drain(..).collect();
                    for action in actions {
                        st.apply_action(action);
                    }
                }

                // 2. Check debounced file watcher for transactional hot reload.
                let reload_triggered = st.watcher.as_ref().is_some_and(FileWatcher::take_dirty);
                if reload_triggered {
                    match st.session.reload() {
                        Ok(()) => {
                            let next_paths = st.session.watched_paths().to_vec();
                            if let Some(w) = st.watcher.as_ref() {
                                w.set_paths(next_paths);
                            }
                            st.flash_note = Some(("Reloaded".to_string(), 1400));
                        }
                        Err(err) => {
                            eprintln!("mircc preview hot-reload error:\n{err}");
                        }
                    }
                    st.sync_guest_pixels();
                    st.hud_dirty = true;
                    st.title_dirty = true;
                }

                // 3. Responsive free-flowing resize: sync Guest size to Host stage.
                if !st.session.is_size_locked() {
                    let (lw, lh) = app.backend.logical_size();
                    let diag_h = if st.session.last_error().is_some() {
                        DIAG_HEIGHT as u16
                    } else {
                        0
                    };
                    let hud_h = if st.hud_visible { HUD_HEIGHT as u16 } else { 0 };
                    let target_w = lw.max(1);
                    let target_h = lh.saturating_sub(hud_h + diag_h).max(1);
                    if st.session.logical_size() != (target_w, target_h) {
                        st.session.resize_guest(target_w, target_h);
                        st.sync_guest_pixels();
                        st.hud_dirty = true;
                        st.title_dirty = true;
                    }
                }

                // 4. Advance Guest clock & step frames when running; only copy/repaint if Guest flushed!
                if !st.session.paused()
                    && tick.delta_ms > 0
                    && st.session.tick_ms(tick.delta_ms, false)
                {
                    st.sync_guest_pixels();
                }

                // 5. Decay transient flash toast in HUD.
                if let Some((_, remaining)) = st.flash_note.as_mut() {
                    if *remaining <= tick.delta_ms {
                        st.flash_note = None;
                        st.hud_dirty = true;
                    } else {
                        *remaining -= tick.delta_ms;
                    }
                }

                // 6. Push title & reactive model updates (zero direct World mutation!).
                if st.title_dirty {
                    let next_title = st.window_title();
                    app.backend.set_title(&next_title);
                    st.title_dirty = false;
                }

                let hud_dirty = core::mem::take(&mut st.hud_dirty);
                let frame_dirty = core::mem::take(&mut st.frame_dirty);
                let paused = st.session.paused();

                if let Some(hud) = hud_slot.borrow_mut().as_mut() {
                    if hud_dirty {
                        st.push_hud(hud);
                    } else if frame_dirty {
                        hud.bump_frame();
                    }
                }

                !paused
            },
        )
        .map_err(|err| err.to_string())
}
