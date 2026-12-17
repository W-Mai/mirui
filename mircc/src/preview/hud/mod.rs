//! Modular Playground-Studio HUD chrome for `mircc preview`.
//!
//! Lives outside the `softbuffer` cfg gate so the exact same Studio chrome —
//! including hover states, floating keycap hints, declarative `SNAPPY` viewport
//! spring transitions, and Inspector/diagnostic drawers — can be rendered and
//! regression-tested headlessly on every target.

mod chrome;
mod controls;
mod icons;
mod stage;
mod state;
pub(crate) mod style;

use std::cell::RefCell;
use std::rc::Rc;

use mirui::types::{Fixed, Rect};

use super::session::PreviewSession;

pub(crate) use chrome::preview_host_ui;
pub(crate) use controls::{StudioHoverTracker, studio_btn_view, studio_hover_sync_system};
pub(crate) use stage::guest_stage_view;
pub(crate) use state::{GuestFrameBuffer, SharedHostState};
pub use state::{HudAction, PreviewHud, PreviewHudHandle};
pub use style::{
    DIAG_BAR_HEIGHT, DIAG_DRAWER_EXTRA, HELP_CARD_HEIGHT, HUD_HEIGHT, INSPECTOR_HEIGHT,
    studio_theme, studio_theme_for,
};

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
    /// Optional preset transition `(w, h, advance_ms)` to verify `mirui::anim::SNAPPY`
    /// spring interpolation mid-flight.
    pub spring_preset_to: Option<(u16, u16, u32)>,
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
    let stage_size = (win_w, win_h.saturating_sub(chrome_h).max(1));

    let shared = Rc::new(RefCell::new(SharedHostState {
        session,
        frame: initial_frame,
        guest_rect: Rect::new(0, 0, gw, gh),
        stage_size,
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
    let mut hud = app.add_model(hud_model).finish();
    let root = app.spawn_root().id();
    app.compose(root, preview_host_ui(hud.clone(), Rc::clone(&shared)));
    app.step();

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
                "hover at ({hx},{hy}) should activate StudioBtn hover hint, got cursor_pointer={} hint={:?}",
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
