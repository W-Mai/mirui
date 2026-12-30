//! Modular Playground-Studio HUD chrome for `mircc preview`.
//!
//! Lives outside the `softbuffer` cfg gate so the exact same Studio chrome —
//! including hover states, floating keycap hints, declarative `SNAPPY` viewport
//! spring transitions, and Inspector/diagnostic drawers — can be rendered and
//! regression-tested headlessly on every target.

mod chrome;
mod controls;
mod device_art;
mod explode3d;
mod icons;
mod models;
pub(crate) mod stage;
mod state;
pub(crate) mod style;

use std::cell::RefCell;
use std::rc::Rc;

use mirui::types::Fixed;

use super::session::PreviewSession;

pub(crate) use chrome::preview_host_ui;
pub(crate) use controls::{
    StudioButton, StudioButtonTone, StudioHostFlushSlot, StudioHoverTracker, studio_button_view,
    studio_elevation_view, studio_host_flush_system, studio_hover_sync_system,
};
pub(crate) use explode3d::explode_3d_view;
pub(crate) use models::ModelUiAction;
#[cfg(test)]
pub(crate) use models::RowTapOp;
pub use models::{ModelInspectorHud, ModelInspectorHudHandle};
pub use stage::StageFrameKind;
pub(crate) use stage::{
    guest_viewport_view, preview_tile_thumb_view, stage_bezel_view, stage_dot_grid_view,
};
pub(crate) use state::{GuestFrameBuffer, SharedHostState};
pub use state::{HudAction, PreviewHud, PreviewHudHandle, PreviewMatrixTileItem, PreviewTabItem};
pub use style::{
    DIAG_BAR_HEIGHT, DIAG_DRAWER_EXTRA, DOCK_CLEARANCE, DOCK_HEIGHT, HUD_HEIGHT,
    MODELS_PANEL_WIDTH, TOP_STRIP_HEIGHT, studio_theme, studio_theme_for,
};

/// Snapshot options for headless Studio chrome visual verification.
#[derive(Clone, Copy, Debug, Default)]
pub struct StudioSnapshotOptions {
    pub scale: u8,
    pub diag_expanded: bool,
    pub device_popover_open: bool,
    pub show_safe_area: bool,
    pub xray_2d: bool,
    pub explode_3d: bool,
    pub inspector_open: bool,
    pub models_open: bool,
    pub help_open: bool,
    pub preview_matrix_open: bool,
    pub pixel_grid: bool,
    pub studio_light: bool,
    /// Optional explicit abstract form factor (`Free`, `Compact`, `Watch`, `Handheld`, `Bar`, `Custom`).
    pub frame_kind: Option<StageFrameKind>,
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

    let mut chrome_h = TOP_STRIP_HEIGHT as u16;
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

    let mut host_state = SharedHostState::new(session, initial_frame, stage_size, opts.scale, true);
    host_state.diag_expanded = opts.diag_expanded;
    host_state.device_popover_open = opts.device_popover_open;
    host_state.show_safe_area = opts.show_safe_area;
    host_state.xray_2d = opts.xray_2d;
    host_state.explode_3d = opts.explode_3d;
    if opts.xray_2d || opts.explode_3d {
        host_state.session.refresh_inspect_nodes();
        host_state.explode_rev = host_state.explode_rev.wrapping_add(1);
    }
    host_state.inspector_open = opts.inspector_open;
    host_state.models_open = opts.models_open;
    host_state.help_open = opts.help_open;
    host_state.preview_matrix_open = opts.preview_matrix_open;
    host_state.pixel_grid = opts.pixel_grid;
    host_state.eyedropper = initial_eye;
    host_state.models_dirty = opts.models_open;
    if opts.studio_light {
        host_state.session.set_theme(PreviewTheme::Light);
        host_state.applied_host_theme = PreviewTheme::Light;
        host_state.sync_guest_pixels();
        host_state.frame_dirty = false;
    }
    if opts.preview_matrix_open {
        host_state.ensure_matrix_tiles_fresh();
    }
    if let Some(kind) = opts.frame_kind {
        host_state.apply_action(HudAction::SelectFrame(kind));
        host_state.hud_dirty = false;
    }
    let shared = Rc::new(RefCell::new(host_state));

    let fonts = super::session::build_preview_font_manager(&[])?;
    let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
        .renderer(mirui::render::factory::SwRendererFactory::projective())
        .fonts(fonts)
        .config(AppConfig::default())
        .build();
    let host_theme = studio_theme_for(shared.borrow().session.theme());
    let _ = app.set_theme(host_theme);
    app.with_widget(stage_dot_grid_view::view());
    app.with_widget(stage_bezel_view::view());
    app.with_widget(guest_viewport_view::view());
    app.with_widget(explode_3d_view::view());
    app.with_widget(preview_tile_thumb_view::view());
    app.with_widget(studio_elevation_view::view());
    app.with_widget(studio_button_view::view());
    let hud_model = shared.borrow_mut().build_hud_model();
    let mut hud = app.add_model(hud_model).finish();
    let mut models = app.add_model(ModelInspectorHud::default()).finish();
    app.add_resource(StudioHoverTracker(Rc::clone(&shared)));
    app.add_resource(StudioHostFlushSlot(hud.clone()));
    app.add_system(studio_hover_sync_system::system());
    app.add_system(studio_host_flush_system::system());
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
            button: mirui::surface::PointerButton::Primary,
            x: fx,
            y: fy,
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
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
        let vp_entity = app
            .find_by_id("studio_guest_viewport")
            .expect("GuestViewportView mounted");
        let initial_rect = app.rect_of(vp_entity).expect("initial guest rect");
        {
            let mut st = shared.borrow_mut();
            st.apply_action(HudAction::ApplyPreset(pw, ph));
            st.push_hud(&mut hud);
            st.hud_dirty = false;
            st.frame_dirty = false;
        }
        app.advance_ms(advance_ms);
        let mid_rect = app.rect_of(vp_entity).expect("mid-spring guest rect");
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
            button: mirui::surface::PointerButton::Primary,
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
