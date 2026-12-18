//! Modular Playground-Studio HUD chrome for `mircc preview`.
//!
//! Lives outside the `softbuffer` cfg gate so the exact same Studio chrome —
//! including hover states, floating keycap hints, declarative `SNAPPY` viewport
//! spring transitions, and Inspector/diagnostic drawers — can be rendered and
//! regression-tested headlessly on every target.

mod chrome;
mod controls;
mod icons;
mod models;
pub(crate) mod stage;
mod state;
pub(crate) mod style;

use std::cell::RefCell;
use std::rc::Rc;

use mirui::types::{Fixed, Rect};

use super::session::PreviewSession;

pub(crate) use chrome::preview_host_ui;
pub(crate) use controls::{
    StudioButton, StudioButtonTone, StudioHoverTracker, studio_button_view,
    studio_hover_sync_system,
};
pub use models::{ModelInspectorHud, ModelInspectorHudHandle};
pub(crate) use models::{ModelTreeController, ModelUiAction};
pub(crate) use stage::{
    GuestRectSyncPlugin, guest_viewport_view, stage_bezel_view, stage_dot_grid_view,
    sync_guest_rect,
};
pub(crate) use state::{GuestFrameBuffer, SharedHostState};
pub use state::{HudAction, PreviewHud, PreviewHudHandle};
pub use style::{
    DIAG_BAR_HEIGHT, DIAG_DRAWER_EXTRA, HELP_CARD_HEIGHT, HUD_HEIGHT, INSPECTOR_HEIGHT,
    MODELS_PANEL_WIDTH, studio_theme, studio_theme_for,
};

/// Snapshot options for headless Studio chrome visual verification.
#[derive(Clone, Copy, Debug, Default)]
pub struct StudioSnapshotOptions {
    pub scale: u8,
    pub diag_expanded: bool,
    pub inspector_open: bool,
    pub models_open: bool,
    pub help_open: bool,
    pub pixel_grid: bool,
    pub studio_light: bool,
    pub hover_pos: Option<(i32, i32)>,
    /// Optional simulated mouse press (PointerMove + PointerDown without release)
    /// to verify pressed visual feedback.
    pub press_pos: Option<(i32, i32)>,
    pub eyedropper_guest_pos: Option<(u16, u16)>,
    /// Optional preset transition `(w, h, advance_ms)` to verify `mirui::anim::SNAPPY`
    /// spring interpolation mid-flight.
    pub spring_preset_to: Option<(u16, u16, u32)>,
    /// Optional sequence of simulated Host pointer taps `(x, y)` (e.g. clicking Model Inspector controls).
    pub click_positions: &'static [(i32, i32)],
    /// Optional text committed into the focused Studio `TextInput` after `click_positions`.
    pub typed_text: Option<&'static str>,
    /// Press `Enter` (`PhysicalKey::Enter`) after `typed_text` to submit the inline edit.
    pub submit_enter: bool,
    /// Optional vertical mouse wheel scroll `(x, y, dy)` (negative `dy` scrolls down).
    pub wheel_scroll: Option<(i32, i32, i32)>,
}

/// Render a headless PNG of the complete Studio Host UI with full options.
pub fn render_studio_chrome_snapshot_with_options(
    mut session: PreviewSession,
    win_w: u16,
    win_h: u16,
    opts: StudioSnapshotOptions,
    out_png: &std::path::Path,
) -> Result<(), String> {
    use super::config::PreviewTheme;
    use mirui::app::{App, AppConfig, HeadlessFlush};
    use mirui::input::event::input::{
        InputEvent, KEY_BACKSPACE, KEY_RETURN, PhysicalKey, PointerKind, TextCommitted,
    };
    use mirui::surface::framebuf::FramebufSurface;

    let (gw, gh, rgba) = session.guest_rgba_pixels();
    let initial_frame = GuestFrameBuffer::from_rgba(gw, gh, rgba);
    let initial_eye = opts.eyedropper_guest_pos.and_then(|(x, y)| {
        session
            .sample_guest_pixel(x, y)
            .map(|(r, g, b)| (x, y, r, g, b))
    });

    let mut chrome_h = HUD_HEIGHT as u16;
    if opts.inspector_open {
        chrome_h += INSPECTOR_HEIGHT as u16;
    }
    if opts.help_open {
        chrome_h += HELP_CARD_HEIGHT as u16;
    }
    if session.last_error().is_some() {
        chrome_h += if opts.diag_expanded {
            (DIAG_BAR_HEIGHT + DIAG_DRAWER_EXTRA) as u16
        } else {
            DIAG_BAR_HEIGHT as u16
        };
    }
    let chrome_w = if opts.models_open {
        (MODELS_PANEL_WIDTH + 1) as u16
    } else {
        0
    };
    let stage_size = (
        win_w.saturating_sub(chrome_w).max(1),
        win_h.saturating_sub(chrome_h).max(1),
    );

    let shared = Rc::new(RefCell::new(SharedHostState {
        session,
        frame: initial_frame,
        guest_rect: Rect::new(0, 0, gw, gh),
        stage_size,
        scale: opts.scale.clamp(1, 6),
        hud_visible: true,
        diag_expanded: opts.diag_expanded,
        inspector_open: opts.inspector_open,
        models_open: opts.models_open,
        help_open: opts.help_open,
        pixel_grid: opts.pixel_grid,
        watcher: None,
        flash_note: None,
        hovered_hint: None,
        eyedropper: initial_eye,
        last_asset_hover: None,
        cursor_pointer: false,
        pending_actions: Vec::new(),
        pending_model_actions: Vec::new(),
        model_tree: ModelTreeController::default(),
        hud_dirty: false,
        models_dirty: opts.models_open,
        model_sync_accum_ns: 0,
        request_editor_focus: false,
        clear_editor_focus: false,
        hover_dirty: false,
        eyedropper_dirty: false,
        frame_dirty: false,
        pending_guest_damage: mirui::types::PhysicalRect::EMPTY,
        guest_input_pending: false,
        title_dirty: false,
    }));

    let fonts = super::session::build_preview_font_manager(&[])?;
    let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
        .with_fonts(fonts)
        .with_config(AppConfig::default())
        .build();
    let host_theme = if opts.studio_light {
        studio_theme_for(PreviewTheme::Light)
    } else {
        studio_theme()
    };
    let _ = app.set_theme(host_theme);
    app.with_default_systems();
    app.with_widget(stage_dot_grid_view::view());
    app.with_widget(stage_bezel_view::view());
    app.with_widget(guest_viewport_view::view());
    app.with_widget(studio_button_view::view());
    app.add_resource(StudioHoverTracker(Rc::clone(&shared)));
    app.add_system(studio_hover_sync_system::system());
    app.add_plugin(GuestRectSyncPlugin(Rc::clone(&shared)));

    let hud_model = shared.borrow().build_hud_model();
    let mut hud = app.add_model(hud_model).finish();
    let mut models = app.add_model(ModelInspectorHud::default()).finish();
    if opts.models_open {
        shared.borrow_mut().sync_models_if_needed(&mut models, true);
    }
    let root = app.spawn_root().id();
    app.compose(
        root,
        preview_host_ui(hud.clone(), models.clone(), Rc::clone(&shared)),
    );
    app.step();

    let flush_host_actions = |app: &mut App<FramebufSurface<HeadlessFlush>>,
                              shared: &Rc<RefCell<SharedHostState>>,
                              hud: &mut PreviewHudHandle,
                              models: &mut ModelInspectorHudHandle| {
        loop {
            let (hud_acts, mod_acts) = {
                let mut st = shared.borrow_mut();
                (
                    st.pending_actions.drain(..).collect::<Vec<_>>(),
                    st.pending_model_actions.drain(..).collect::<Vec<_>>(),
                )
            };
            if hud_acts.is_empty() && mod_acts.is_empty() {
                break;
            }
            {
                let mut st = shared.borrow_mut();
                for act in hud_acts {
                    st.apply_action(act);
                }
                for mact in mod_acts {
                    st.apply_model_action(mact, models);
                }
                let next_w = win_w.saturating_sub(st.chrome_width()).max(1);
                let next_h = win_h.saturating_sub(st.chrome_height()).max(1);
                st.stage_size = (next_w, next_h);
                if core::mem::take(&mut st.models_dirty) {
                    st.sync_models_if_needed(models, false);
                }
                if core::mem::take(&mut st.hud_dirty) {
                    st.push_hud(hud);
                } else if core::mem::take(&mut st.frame_dirty) {
                    hud.bump_frame();
                }
            }
            app.step();
        }
    };

    for &(cx, cy) in opts.click_positions {
        let fx = Fixed::from_int(cx);
        let fy = Fixed::from_int(cy);
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            x: fx,
            y: fy,
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            x: fx,
            y: fy,
        });
        app.step();
        flush_host_actions(&mut app, &shared, &mut hud, &mut models);
        app.step();
    }

    if let Some(text) = opts.typed_text {
        // Select-all + replace via Backspace or set document directly through TextCommitted
        for _ in 0..64 {
            app.send_input(InputEvent::Key {
                code: KEY_BACKSPACE,
                physical: Some(PhysicalKey::Backspace),
                pressed: true,
                repeat: Some(false),
                modifiers: None,
            });
        }
        app.step();
        flush_host_actions(&mut app, &shared, &mut hud, &mut models);
        if !text.is_empty() {
            app.send_input(InputEvent::TextCommitted(TextCommitted::new(text)));
            app.step();
            flush_host_actions(&mut app, &shared, &mut hud, &mut models);
        }
    }

    if opts.submit_enter {
        app.send_input(InputEvent::Key {
            code: KEY_RETURN,
            physical: Some(PhysicalKey::Enter),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        flush_host_actions(&mut app, &shared, &mut hud, &mut models);
    }

    if let Some((wx, wy, dy)) = opts.wheel_scroll {
        app.send_input(InputEvent::Wheel {
            dx: Fixed::ZERO,
            dy: Fixed::from_int(dy),
            x: Fixed::from_int(wx),
            y: Fixed::from_int(wy),
        });
        app.step();
    }

    if let Some((pw, ph, advance_ms)) = opts.spring_preset_to {
        let initial_rect = shared.borrow().guest_rect;
        {
            let mut st = shared.borrow_mut();
            st.apply_action(HudAction::ApplyPreset(pw, ph));
            st.push_hud(&mut hud);
        }
        app.advance_ms(advance_ms);
        let mid_rect = shared.borrow().guest_rect;
        assert_ne!(
            (mid_rect.w, mid_rect.h),
            (initial_rect.w, initial_rect.h),
            "SNAPPY spring should animate viewport size smoothly"
        );
    }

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
                "hover at ({hx},{hy}) should activate StudioButton hover hint, got cursor_pointer={} hint={:?}",
                st.cursor_pointer,
                st.hovered_hint
            );
            st.hovered_hint
                .map(|(l, k)| (l.to_string(), k.to_string()))
                .unwrap_or_default()
        };
        hud.set_hover_hint(label, key);
        // Advance past the INTERACTIVE fade-in so the floating top-left pill is crisp in PNG.
        app.advance_ms(220);
        assert!(
            shared.borrow().cursor_pointer && shared.borrow().hovered_hint.is_some(),
            "hover must stay rock-solid across floating hint fade-in (zero flicker!)"
        );
    }

    if let Some((px, py)) = opts.press_pos {
        let fx = Fixed::from_int(px);
        let fy = Fixed::from_int(py);
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: fx,
            y: fy,
        });
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            x: fx,
            y: fy,
        });
        app.step();
        assert!(
            shared.borrow().cursor_pointer,
            "press at ({px},{py}) should activate StudioButton pressed state"
        );
    }

    let tex = app
        .snapshot()
        .map_err(|err| format!("studio snapshot render failed: {err:?}"))?
        .ok_or_else(|| "studio snapshot produced no frame".to_string())?;
    mirui::preview::save_png(out_png, &tex)
        .map_err(|err| format!("failed to save studio snapshot: {err}"))
}

/// Render a headless PNG of the complete Studio Host UI.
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

/// Render a headless PNG of the complete Studio Host UI with a simulated mouse hover.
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
