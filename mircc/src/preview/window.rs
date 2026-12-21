//! Desktop interactive Host for `mircc preview`, built on `mirui`'s
//! `SoftbufferHost` (`winit 0.30` + `softbuffer`) and the Studio HUD in [`super::hud`].

use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::{App, AppConfig};
use mirui::input::event::contract::Event;
use mirui::input::event::focus::FocusState;
use mirui::input::event::input::{InputEvent, Key, PhysicalKey, TextCommitted};
use mirui::render::factory::RendererFactory;
use mirui::surface::Surface;
use mirui::surface::softbuffer::{SoftbufferConfig, SoftbufferSurface, softbuffer_host};
use mirui::ui::widgets::TextInput;

use super::config::PreviewConfig;
use super::hud::{
    DOCK_CLEARANCE, GuestFrameBuffer, HUD_HEIGHT, HudAction, ModelInspectorHud,
    ModelInspectorHudHandle, PreviewHudHandle, SharedHostState, StudioHostFlushSlot,
    StudioHoverTracker, guest_viewport_view, preview_host_ui, preview_tile_thumb_view,
    stage_bezel_view, stage_dot_grid_view, studio_button_view, studio_elevation_view,
    studio_host_flush_system, studio_hover_sync_system, studio_theme_for,
};
use super::session::{PreviewSession, build_preview_font_manager};
use super::watcher::FileWatcher;

#[mirui::event]
fn host_key_fallback(
    ev: event!(Key),
    tracker: res!(StudioHoverTracker),
    focus: res!(FocusState),
    inputs: query!(TextInput),
) -> bool {
    let host_editing_text = focus.focused.is_some_and(|e| inputs.get(e).is_some());
    let mut st = tracker.0.borrow_mut();

    let mods = ev.modifiers.unwrap_or_default();
    let cmd_or_ctrl = mods.meta || mods.control;

    if ev.pressed && cmd_or_ctrl && ev.physical == Some(PhysicalKey::KeyS) {
        st.apply_action(HudAction::SaveSnapshot);
        return true;
    }

    // When the Studio Model Inspector's inline `TextInput` holds focus,
    // `Escape` cancels the inline edit cleanly while every other unhandled key
    // (including `Cmd+A/C/V/X`, `Tab`, `F2`, `ArrowUp/Down`, and key-up) returns
    // `false` (`BubbleControl::Allow`) so `TextInput`'s native selection and
    // clipboard shortcuts (`Shortcut::apply`) keep working.
    if host_editing_text {
        if ev.pressed && ev.physical == Some(PhysicalKey::Escape) {
            st.apply_action(HudAction::CancelModelEdit);
            return true;
        }
        return false;
    }

    if ev.pressed
        && ev.physical == Some(PhysicalKey::Tab)
        && !mods.control
        && !mods.alt
        && !mods.meta
    {
        st.hud_visible = !st.hud_visible;
        st.hud_dirty = true;
        return true;
    }

    // If an earlier pointer click in the same vsync batch hasn't stepped yet,
    // flush it so `guest_wants_keyboard()` reflects the latest focus state.
    if st.guest_input_pending {
        st.guest_input_pending = false;
        let damage = st.session.step_after_input();
        st.sync_guest_damage(damage);
    }

    // Single-key shortcuts only fire when neither Host nor Guest has a focused text editor.
    if ev.pressed
        && !cmd_or_ctrl
        && !mods.alt
        && !st.session.guest_wants_keyboard()
        && let Some(key) = ev.physical
    {
        let asset_mode = st.session.is_asset_mode();
        let action = match key {
            PhysicalKey::BracketLeft => Some(HudAction::PrevEntry),
            PhysicalKey::BracketRight => Some(HudAction::NextEntry),
            PhysicalKey::ArrowLeft if asset_mode => Some(HudAction::PrevEntry),
            PhysicalKey::ArrowRight if asset_mode => Some(HudAction::NextEntry),
            PhysicalKey::Home if asset_mode => Some(HudAction::JumpFirstEntry),
            PhysicalKey::End if asset_mode => Some(HudAction::JumpLastEntry),
            PhysicalKey::KeyA if asset_mode => Some(HudAction::ToggleAssetOverview),
            PhysicalKey::KeyA if !asset_mode => Some(HudAction::TogglePreviewMatrix),
            PhysicalKey::KeyB if asset_mode => Some(HudAction::CycleBackdrop),
            PhysicalKey::Digit0 if asset_mode => Some(HudAction::ZoomResetFit),
            PhysicalKey::Digit1 if asset_mode => Some(HudAction::ZoomActualSize),
            PhysicalKey::Comma if asset_mode => Some(HudAction::StepFramePrev),
            PhysicalKey::Escape => Some(HudAction::DismissOverlay),
            PhysicalKey::KeyT => Some(HudAction::ToggleTheme),
            PhysicalKey::Space => Some(HudAction::TogglePause),
            PhysicalKey::Period => Some(HudAction::StepFrame),
            PhysicalKey::KeyL if !asset_mode => Some(HudAction::ToggleLock),
            PhysicalKey::KeyO if !asset_mode => Some(HudAction::RotateOrientation),
            PhysicalKey::KeyG => Some(HudAction::TogglePixelGrid),
            PhysicalKey::KeyI => Some(HudAction::ToggleInspector),
            PhysicalKey::KeyS if !asset_mode => Some(HudAction::ToggleModels),
            PhysicalKey::Slash => Some(HudAction::ToggleHelp),
            PhysicalKey::Equal => Some(HudAction::ZoomIn),
            PhysicalKey::Minus => Some(HudAction::ZoomOut),
            PhysicalKey::KeyF => Some(HudAction::ToggleFormat),
            PhysicalKey::KeyM if !asset_mode => Some(HudAction::ToggleAudioMute),
            PhysicalKey::KeyR => Some(HudAction::Reload),
            PhysicalKey::F2 => Some(HudAction::ToggleAssets),
            _ => None,
        };
        if let Some(action) = action {
            st.apply_action(action);
            return true;
        }
    }

    st.session.queue_input(InputEvent::from(*ev));
    st.guest_input_pending = true;
    st.models_dirty = true;
    true
}

#[mirui::event]
fn host_text_fallback(
    ev: event!(TextCommitted),
    tracker: res!(StudioHoverTracker),
    focus: res!(FocusState),
    inputs: query!(TextInput),
) -> bool {
    let host_editing_text = focus.focused.is_some_and(|e| inputs.get(e).is_some());
    if host_editing_text {
        return false;
    }
    let mut st = tracker.0.borrow_mut();
    st.session
        .queue_input(InputEvent::TextCommitted(ev.clone()));
    st.guest_input_pending = true;
    st.models_dirty = true;
    true
}

fn install_preview_host<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    shared: &Rc<RefCell<SharedHostState>>,
) -> (PreviewHudHandle, ModelInspectorHudHandle) {
    let initial_theme = shared.borrow().session.theme();
    let _ = app.set_theme(studio_theme_for(initial_theme));
    app.with_default_systems();
    app.with_widget(stage_dot_grid_view::view());
    app.with_widget(stage_bezel_view::view());
    app.with_widget(guest_viewport_view::view());
    app.with_widget(preview_tile_thumb_view::view());
    app.with_widget(studio_elevation_view::view());
    app.with_widget(studio_button_view::view());

    let initial_hud = shared.borrow_mut().build_hud_model();
    let hud = app.add_model(initial_hud).finish();
    let models = app.add_model(ModelInspectorHud::default()).finish();

    app.add_resource(StudioHoverTracker(Rc::clone(shared)));
    app.add_resource(StudioHostFlushSlot(hud.clone()));
    app.add_system(studio_hover_sync_system::system());
    app.add_system(studio_host_flush_system::system());
    app.on_event(Key::EVENT, host_key_fallback::callback());
    app.on_event(TextCommitted::EVENT, host_text_fallback::callback());

    let root = app.spawn_root().id();
    app.compose(
        root,
        preview_host_ui(hud.clone(), models.clone(), Rc::clone(shared)),
    );
    (hud, models)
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
    let mut session = PreviewSession::open_interactive(config.clone())?;
    if config.at_ms > 0 {
        session.advance_ms(config.at_ms);
    }

    let scale = initial_scale(&config, &session);
    let (gw, gh) = session.logical_size();
    let hud_h = if config.hud { HUD_HEIGHT as u16 } else { 0 };
    let dock_h = if config.hud { DOCK_CLEARANCE as u16 } else { 0 };
    let (win_w, win_h) = if session.is_size_locked() {
        let scaled_w = gw.saturating_mul(u16::from(scale)).saturating_add(72);
        let scaled_h = gh
            .saturating_mul(u16::from(scale))
            .saturating_add(56)
            .saturating_add(dock_h);
        (
            scaled_w.clamp(680, 1280),
            scaled_h.clamp(360, 860).saturating_add(hud_h),
        )
    } else if session.is_asset_mode() {
        (
            gw.clamp(760, 1280),
            gh.clamp(480, 860).saturating_add(hud_h),
        )
    } else {
        (
            gw.clamp(680, 1280),
            gh.saturating_add(dock_h)
                .clamp(360, 860)
                .saturating_add(hud_h),
        )
    };

    let (w, h, rgba) = session.guest_rgba_pixels();
    let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);

    let shared = Rc::new(RefCell::new(SharedHostState::new(
        session,
        initial_frame,
        (win_w, win_h.saturating_sub(hud_h).max(1)),
        scale,
        config.hud,
    )));

    let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
    let hud_slot_build = Rc::clone(&hud_slot);
    let models_slot: Rc<RefCell<Option<ModelInspectorHudHandle>>> = Rc::new(RefCell::new(None));
    let models_slot_build = Rc::clone(&models_slot);

    let title = shared.borrow().window_title();
    let build_state = Rc::clone(&shared);
    let tick_state = Rc::clone(&shared);
    let watch_enabled = config.watch;
    let mut last_window_size = (win_w, win_h);

    softbuffer_host(title, win_w, win_h)
        .with_config(
            SoftbufferConfig::default()
                .with_resizable(true)
                .with_min_size(620, 260),
        )
        .run_with_hooks(
            move |surface: SoftbufferSurface, waker| {
                let fonts = build_preview_font_manager(&[]).expect("embedded Geist preview font");
                let mut app = App::builder(surface)
                    .with_fonts(fonts)
                    .with_config(AppConfig::default())
                    .build();
                let (hud, models) = install_preview_host(&mut app, &build_state);

                let (watch_paths, should_watch) = {
                    let st = build_state.borrow();
                    (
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

                *hud_slot_build.borrow_mut() = Some(hud);
                *models_slot_build.borrow_mut() = Some(models);
                app.step();
                app
            },
            move |app, tick| {
                let mut st = tick_state.borrow_mut();

                // 1. Drain clickable Studio HUD and Model Inspector actions.
                let had_actions =
                    !st.pending_actions.is_empty() || !st.pending_model_actions.is_empty();
                if !st.pending_actions.is_empty() {
                    let actions: Vec<HudAction> = st.pending_actions.drain(..).collect();
                    for action in actions {
                        st.apply_action(action);
                    }
                }
                if !st.pending_model_actions.is_empty() {
                    let m_actions: Vec<super::hud::ModelUiAction> =
                        st.pending_model_actions.drain(..).collect();
                    if let Some(models) = models_slot.borrow_mut().as_mut() {
                        for m_action in m_actions {
                            st.apply_model_action(m_action, models);
                        }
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
                            st.diag_expanded = false;
                            st.flash_note = Some(("Reloaded".to_string(), 1_400_000_000));
                        }
                        Err(err) => {
                            eprintln!("mircc preview hot-reload error:\n{err}");
                        }
                    }
                    st.sync_guest_pixels();
                    st.ensure_matrix_tiles_fresh();
                    st.model_tree.invalidate();
                    st.models_dirty = true;
                    st.hud_dirty = true;
                    st.title_dirty = true;
                }

                // 3. Track Host window & stage size; sync responsive Free-mode Guest resize.
                let (lw, lh) = app.backend.logical_size();
                let window_resized = last_window_size != (lw, lh);
                last_window_size = (lw, lh);
                if window_resized {
                    st.resize_art_hold_ns = 120_000_000;
                } else if st.resize_art_hold_ns > 0 {
                    if st.resize_art_hold_ns <= tick.delta_ns {
                        st.resize_art_hold_ns = 0;
                        // Trigger one crisp 1:1 hardware art refresh once drag settles.
                        app.request_redraw();
                    } else {
                        st.resize_art_hold_ns -= tick.delta_ns;
                    }
                }
                let next_stage = (
                    lw.saturating_sub(st.chrome_width()).max(1),
                    lh.saturating_sub(st.chrome_height()).max(1),
                );
                let stage_resized = st.stage_size != next_stage;
                if stage_resized {
                    st.stage_size = next_stage;
                    if had_actions || !window_resized || st.preview_matrix_open {
                        st.hud_dirty = true;
                    }
                }
                let free_target = st.free_guest_target_size();
                if !st.session.is_size_locked() && st.session.logical_size() != free_target {
                    st.session.resize_guest(free_target.0, free_target.1);
                    st.sync_guest_pixels();
                    st.hud_dirty = true;
                    st.title_dirty = true;
                }

                // 4. Advance Guest clock & step frames; only copy/repaint Guest's exact dirty rect!
                const PASSIVE_MODEL_SYNC_INTERVAL_NS: u64 = 50_000_000;
                let mut passive_model_dirty = false;
                let keep_guest_clock =
                    st.session.is_animated_view() || st.session.guest_wants_keyboard();
                if !st.session.paused() && tick.delta_ns > 0 && keep_guest_clock {
                    let damage = st.session.step_ns(tick.delta_ns, false);
                    if !damage.is_empty() {
                        st.sync_guest_damage(damage);
                        if st.session.is_asset_spatial() {
                            st.eyedropper_dirty = true;
                        }
                        if st.models_open {
                            st.model_sync_accum_ns =
                                st.model_sync_accum_ns.saturating_add(tick.delta_ns);
                            if st.model_sync_accum_ns >= PASSIVE_MODEL_SYNC_INTERVAL_NS {
                                st.model_sync_accum_ns = 0;
                                passive_model_dirty = true;
                            }
                        }
                    }
                }

                let immediate_models_dirty = core::mem::take(&mut st.models_dirty);
                if (immediate_models_dirty || passive_model_dirty)
                    && let Some(models) = models_slot.borrow_mut().as_mut()
                {
                    if immediate_models_dirty {
                        st.model_sync_accum_ns = 0;
                    }
                    st.sync_models_if_needed(models, false);
                }

                // 5. Decay transient flash toast in HUD.
                if let Some((_, remaining)) = st.flash_note.as_mut() {
                    if *remaining <= tick.delta_ns {
                        st.flash_note = None;
                        st.hud_dirty = true;
                    } else {
                        *remaining -= tick.delta_ns;
                    }
                }

                // 6. Push title, cursor pointer & resize stage targets (partial Guest damage
                //    and coalesced input flushes are finalized in `studio_host_flush_system`
                //    right before Host paints, ensuring zero 1-frame latency).
                app.backend.set_cursor_pointer(st.cursor_pointer);
                if st.title_dirty {
                    let next_title = st.window_title();
                    app.backend.set_title(&next_title);
                    st.title_dirty = false;
                }

                let paused = st.session.paused();
                if let Some(hud) = hud_slot.borrow_mut().as_mut() {
                    if window_resized && st.hud_dirty && !had_actions && !reload_triggered {
                        st.hud_dirty = false;
                        st.frame_dirty = false;
                        st.pending_guest_damage = mirui::types::PhysicalRect::EMPTY;
                        mirui::anim::without_animation(|| st.push_hud(hud));
                    } else if window_resized && stage_resized {
                        st.push_stage_targets_immediate(hud);
                    }
                }

                st.resize_art_hold_ns > 0
                    || (!paused
                        && (st.session.is_animated_view() || st.session.guest_wants_keyboard()))
            },
        )
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirui::core::model::ModelHandle;
    use mirui::input::event::input::{PointerKind, TextCommitted};
    use mirui::surface::framebuf::FramebufSurface;
    use mirui::types::Fixed;
    use std::path::Path;

    fn exercise_dual_app_mirx(path: &Path) {
        let cfg = PreviewConfig::new(path).with_hud(true);
        let mut session = PreviewSession::open_interactive(cfg)
            .unwrap_or_else(|e| panic!("open {} failed: {e}", path.display()));
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        let win_w = 800u16;
        let win_h = 568u16;

        let shared = Rc::new(RefCell::new(SharedHostState::new(
            session,
            initial_frame,
            (win_w, win_h - HUD_HEIGHT as u16),
            1,
            true,
        )));

        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let (_hud, _models) = install_preview_host(&mut app, &shared);
        app.step();

        // Sweep pointer across 9 positions over the guest canvas (catches eyedropper/OOB bugs).
        for &(px, py) in &[
            (10, 10),
            (400, 260),
            (380, 240),
            (420, 280),
            (620, 98),
            (200, 400),
            (750, 480),
            (120, 120),
            (400, 500),
        ] {
            app.send_input(InputEvent::PointerMove {
                kind: PointerKind::Mouse,
                id: 0,
                x: Fixed::from_int(px),
                y: Fixed::from_int(py),
            });
            app.step();
        }

        // Click, type, and Escape-blur (verifies FONT TextInput presents and blurs cleanly).
        let is_font = shared
            .borrow()
            .session
            .active_asset()
            .is_some_and(|a| a.kind == crate::preview::AssetKind::Font);
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: Fixed::from_int(620),
            y: Fixed::from_int(98),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: Fixed::from_int(620),
            y: Fixed::from_int(98),
        });
        app.step();
        if is_font {
            assert!(
                shared.borrow().session.guest_wants_keyboard(),
                "clicking FONT specimen input must focus Guest TextInput"
            );
        }
        app.send_input(InputEvent::TextCommitted(TextCommitted::new("XYZ")));
        let _ = app.try_step();
        app.send_input(InputEvent::Key {
            code: 27,
            physical: Some(PhysicalKey::Escape),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        if is_font {
            assert!(
                !shared.borrow().session.guest_wants_keyboard(),
                "pressing Escape inside FONT specimen input must blur Guest focus cleanly"
            );
        }

        // Drag pan + native trackpad 2D pan (`Wheel`) + trackpad two-finger pinch (`Pinch`).
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: Fixed::from_int(400),
            y: Fixed::from_int(260),
        });
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(440),
            y: Fixed::from_int(290),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: Fixed::from_int(440),
            y: Fixed::from_int(290),
        });
        app.send_input(InputEvent::Wheel {
            dx: Fixed::from_int(-24),
            dy: Fixed::from_int(36),
            x: Fixed::from_int(400),
            y: Fixed::from_int(260),
        });
        app.send_input(InputEvent::Magnify {
            delta: Fixed::from_f32(0.35),
            x: Fixed::from_int(400),
            y: Fixed::from_int(260),
        });
        app.send_input(InputEvent::Magnify {
            delta: Fixed::from_f32(-0.2),
            x: Fixed::from_int(400),
            y: Fixed::from_int(260),
        });
        let outcome = app.try_step().expect("same-frame present after pinch/pan");
        if shared.borrow().session.is_asset_spatial() {
            assert_eq!(outcome, mirui::app::StepOutcome::Presented);
        }

        // Exercise asset keyboard shortcuts while Host OwnerGuard is active.
        for key in [
            PhysicalKey::KeyG,
            PhysicalKey::KeyB,
            PhysicalKey::KeyI,
            PhysicalKey::Digit1,
            PhysicalKey::Digit0,
            PhysicalKey::KeyA,
            PhysicalKey::Escape,
            PhysicalKey::ArrowRight,
            PhysicalKey::ArrowLeft,
            PhysicalKey::KeyT,
            PhysicalKey::KeyF,
            PhysicalKey::KeyR,
        ] {
            app.send_input(InputEvent::Key {
                code: 0,
                physical: Some(key),
                pressed: true,
                repeat: Some(false),
                modifiers: None,
            });
            app.step();
        }

        // Resize guest + export interactive snapshot PNG (tests indexed I4 PNG export too).
        {
            let mut st = shared.borrow_mut();
            st.session.resize_guest(900, 600);
            st.sync_guest_pixels();
            let png = std::env::temp_dir().join("mircc_dual_app_snap_test.png");
            st.session
                .export_interactive_snapshot(&png)
                .unwrap_or_else(|e| panic!("snapshot {} failed: {e}", path.display()));
            let bytes = std::fs::read(&png).expect("read exported png");
            let _ = std::fs::remove_file(&png);
            assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        }
        app.step();
    }

    #[test]
    fn dual_app_font_and_indexed_image_studio_stress_test() {
        let dir = std::env::temp_dir().join("mircc_dual_app_stress_test");
        let _ = std::fs::create_dir_all(&dir);

        // 1. FONT specimen .mirx (dual-App TextInput + Model + Theme + Resize)
        let font_mirx = dir.join("test_font.mirx");
        std::fs::write(&font_mirx, crate::preview::session::UI_GEIST_MIRX)
            .expect("write test font .mirx");
        exercise_dual_app_mirx(&font_mirx);

        // 2. Multi-asset pack with 4-bit indexed I4 + RGBA8888 images (hover/eyedropper/Snap/Contact Sheet)
        let pack_mirx = dir.join("indexed_pack.mirx");
        let surface_i4 = mirx::image::SurfaceDescriptor::new(
            24,
            24,
            mirx::image::SampleLayout::I4,
            mirx::image::ColorDescription::SRGB,
        )
        .expect("i4 descriptor");
        let mut palette = vec![0u8; 16 * 4];
        for i in 0..16 {
            palette[i * 4..i * 4 + 4].copy_from_slice(&[
                (i as u8) * 16,
                255 - (i as u8) * 12,
                128,
                if i == 0 { 0 } else { 255 },
            ]);
        }
        let i4_indices = vec![0x12u8; 24 * 12];
        let i4_payload = mirx::image::RawImageAsset::new(surface_i4, &[&i4_indices])
            .with_color_table(&palette)
            .encode()
            .expect("encode i4 image");
        let surface_rgba = mirx::image::SurfaceDescriptor::new(
            8,
            32,
            mirx::image::SampleLayout::RGBA8888,
            mirx::image::ColorDescription::SRGB,
        )
        .expect("rgba descriptor");
        let rgba_pixels = vec![0x44u8; 8 * 32 * 4];
        let rgba_payload = mirx::image::RawImageAsset::new(surface_rgba, &[&rgba_pixels])
            .encode()
            .expect("encode rgba image");

        let mut doc = mirx::Document::new();
        doc.push_image_view(mirx::image::ImageView::open(&i4_payload).expect("open i4"))
            .expect("push i4");
        doc.push_image_view(mirx::image::ImageView::open(&rgba_payload).expect("open rgba"))
            .expect("push rgba");
        std::fs::write(
            &pack_mirx,
            doc.encode(&mirx::document::EncodeOptions::default())
                .expect("encode pack"),
        )
        .expect("write indexed_pack.mirx");
        exercise_dual_app_mirx(&pack_mirx);

        // 3. Optional external directory stress sweep (for local real-asset QA without hardcoding paths)
        if let Ok(extra_dir) = std::env::var("MIRCC_STRESS_MIRX_DIR") {
            fn visit(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
                if let Ok(entries) = std::fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_dir() {
                            visit(&p, out);
                        } else if p.extension().and_then(|e| e.to_str()) == Some("mirx") {
                            out.push(p);
                        }
                    }
                }
            }
            let mut files = Vec::new();
            visit(Path::new(&extra_dir), &mut files);
            files.sort();
            assert!(!files.is_empty(), "no .mirx files found in {extra_dir}");
            for file in &files {
                exercise_dual_app_mirx(file);
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preset_switch_isolates_stage_damage_and_snaps_geometry() {
        let motion_lab = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../docs/examples/mirvm-playground/src/presets/motion_lab.rs");
        let cfg = PreviewConfig::new(&motion_lab).with_hud(true);
        let mut session = PreviewSession::open_interactive(cfg).expect("open motion_lab.rs");
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        let win_w = 1300u16;
        let win_h = 850u16;
        let chrome_w = (super::super::hud::MODELS_PANEL_WIDTH + 1) as u16;
        let chrome_h = HUD_HEIGHT as u16;
        let stage_phys_area = u64::from(win_w - chrome_w) * u64::from(win_h - chrome_h);

        let mut host_state = SharedHostState::new(
            session,
            initial_frame,
            (win_w - chrome_w, win_h - chrome_h),
            2,
            true,
        );
        host_state.inspector_open = true;
        host_state.models_open = true;
        host_state.models_dirty = true;
        let shared = Rc::new(RefCell::new(host_state));

        let flushed = Rc::new(RefCell::new(Vec::<mirui::types::PhysicalRect>::new()));
        let flushed_cb = Rc::clone(&flushed);
        let surface = FramebufSurface::new(win_w, win_h, move |_, rect| {
            flushed_cb.borrow_mut().push(rect);
        });
        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(surface)
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let (mut hud, mut models) = install_preview_host(&mut app, &shared);
        shared.borrow_mut().sync_models_if_needed(&mut models, true);
        app.step();

        // Settle at 320x240 first.
        {
            let mut st = shared.borrow_mut();
            st.apply_action(HudAction::ApplyPreset(320, 240));
            st.push_hud(&mut hud);
        }
        for _ in 0..80 {
            app.advance_clock_ns(8_333_333);
            app.step();
        }

        // 1. Expand 320x240 -> 480x320 across 120Hz spring frames.
        shared
            .borrow_mut()
            .apply_action(HudAction::ApplyPreset(480, 320));
        let mut expand_dirty = Vec::with_capacity(60);
        for _ in 0..60 {
            flushed.borrow_mut().clear();
            app.advance_clock_ns(8_333_333);
            if matches!(app.try_step(), Ok(mirui::app::StepOutcome::Presented)) {
                assert!(
                    shared.borrow().guest_rect.is_aligned(),
                    "GuestViewportView rect must snap to integer logical pixels during spring"
                );
                let area: u64 = flushed
                    .borrow()
                    .iter()
                    .map(|r| u64::from(r.width()) * u64::from(r.height()))
                    .sum();
                expand_dirty.push(area);
            }
        }
        assert!(
            expand_dirty.len() >= 10,
            "preset switch should animate smoothly across multiple spring frames"
        );
        let max_expand_spring_dirty = expand_dirty.iter().skip(1).copied().max().unwrap_or(0);
        assert!(
            max_expand_spring_dirty < stage_phys_area,
            "expand spring frames must not dirty the full stage ({max_expand_spring_dirty} >= {stage_phys_area})"
        );

        // 2. Shrink 480x320 -> 320x240 across 120Hz spring frames.
        shared
            .borrow_mut()
            .apply_action(HudAction::ApplyPreset(320, 240));
        let mut shrink_dirty = Vec::with_capacity(60);
        for _ in 0..60 {
            flushed.borrow_mut().clear();
            app.advance_clock_ns(8_333_333);
            if matches!(app.try_step(), Ok(mirui::app::StepOutcome::Presented)) {
                assert!(shared.borrow().guest_rect.is_aligned());
                let area: u64 = flushed
                    .borrow()
                    .iter()
                    .map(|r| u64::from(r.width()) * u64::from(r.height()))
                    .sum();
                shrink_dirty.push(area);
            }
        }
        assert!(shrink_dirty.len() >= 10);
        let max_shrink_spring_dirty = shrink_dirty.iter().skip(1).copied().max().unwrap_or(0);
        assert!(
            max_shrink_spring_dirty < stage_phys_area,
            "shrink spring frames must not dirty the full stage ({max_shrink_spring_dirty} >= {stage_phys_area})"
        );
    }

    #[test]
    fn fullscreen_asset_pan_isolates_damage_and_stays_fast() {
        let dir = std::env::temp_dir().join("mircc_fullscreen_asset_pan_test");
        let _ = std::fs::create_dir_all(&dir);
        let mirx_path = dir.join("fx_48x48_i4.mirx");

        // Build a 48x48 I4 indexed sprite matching pixel_fx.mirx (~25% opaque pixels).
        let surface = mirx::image::SurfaceDescriptor::new(
            48,
            48,
            mirx::image::SampleLayout::I4,
            mirx::image::ColorDescription::SRGB,
        )
        .expect("i4 descriptor");
        let mut palette = vec![0u8; 16 * 4];
        for i in 1..16 {
            palette[i * 4..i * 4 + 4].copy_from_slice(&[
                (i as u8) * 14,
                160 + (i as u8) * 5,
                255,
                if i == 1 { 140 } else { 255 },
            ]);
        }
        let mut indices = vec![0u8; 48 * 24];
        for y in 6..42 {
            for x in 6..42 {
                if (x as i32 - y as i32).abs() <= 2 || (x as i32 + y as i32 - 47).abs() <= 2 {
                    let byte = y * 24 + x / 2;
                    let nib = ((x + y) % 15 + 1) as u8;
                    if x % 2 == 0 {
                        indices[byte] |= nib << 4;
                    } else {
                        indices[byte] |= nib;
                    }
                }
            }
        }
        let payload = mirx::image::RawImageAsset::new(surface, &[&indices])
            .with_color_table(&palette)
            .encode()
            .expect("encode 48x48 i4");
        let mut doc = mirx::Document::new();
        doc.push_image_view(mirx::image::ImageView::open(&payload).expect("open i4"))
            .expect("push i4");
        std::fs::write(
            &mirx_path,
            doc.encode(&mirx::document::EncodeOptions::default())
                .expect("encode doc"),
        )
        .expect("write mirx");

        // Large Free-mode stage verifying O(damage) pan and hover isolation.
        let win_w = 1280u16;
        let win_h = 800u16;
        let stage_h = win_h - HUD_HEIGHT as u16;
        let cfg = PreviewConfig::new(&mirx_path).with_hud(true);
        let mut session = PreviewSession::open_interactive(cfg).expect("open i4 mirx");
        session.resize_guest(win_w, stage_h);
        let _ = session.set_asset_zoom(super::super::assets::AssetZoom::Fixed(6.0));
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);

        let shared = Rc::new(RefCell::new(SharedHostState::new(
            session,
            initial_frame,
            (win_w, stage_h),
            1,
            true,
        )));

        let flushed = Rc::new(RefCell::new(Vec::<mirui::types::PhysicalRect>::new()));
        let flushed_cb = Rc::clone(&flushed);
        let surface = FramebufSurface::new(win_w, win_h, move |_, rect| {
            flushed_cb.borrow_mut().push(rect);
        });
        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(surface)
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let (_hud, _models) = install_preview_host(&mut app, &shared);
        app.step();

        // 1. Drag pan across checkerboard (must dirty only sprite halo union, not full stage).
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: Fixed::from_int(640),
            y: Fixed::from_int(380),
        });
        let _ = app.try_step();

        let mut drag_dirty_px = Vec::with_capacity(20);
        for i in 1..=20 {
            flushed.borrow_mut().clear();
            app.send_input(InputEvent::PointerMove {
                kind: PointerKind::Mouse,
                id: 0,
                x: Fixed::from_int(640 + i * 6),
                y: Fixed::from_int(380 - i * 3),
            });
            app.advance_clock_ns(8_333_333);
            if matches!(app.try_step(), Ok(mirui::app::StepOutcome::Presented)) {
                let area: u64 = flushed
                    .borrow()
                    .iter()
                    .map(|r| u64::from(r.width()) * u64::from(r.height()))
                    .sum();
                drag_dirty_px.push(area);
            }
        }
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: Fixed::from_int(760),
            y: Fixed::from_int(320),
        });
        let _ = app.try_step();

        // 2. Pure hover across magnified sprite (must dirty only tiny pixel highlight cell).
        flushed.borrow_mut().clear();
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(778),
            y: Fixed::from_int(332),
        });
        app.advance_clock_ns(8_333_333);
        let _ = app.try_step();
        let hover_dirty_px: u64 = flushed
            .borrow()
            .iter()
            .map(|r| u64::from(r.width()) * u64::from(r.height()))
            .sum();

        let full_stage_px = u64::from(win_w) * u64::from(stage_h);
        let max_drag_dirty = drag_dirty_px.iter().skip(1).copied().max().unwrap_or(0);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(drag_dirty_px.len() >= 15);
        assert!(
            max_drag_dirty < full_stage_px / 4,
            "drag pan must stay tightly O(damage) ({max_drag_dirty} >= {})",
            full_stage_px / 4
        );
        assert!(
            hover_dirty_px < 40_000,
            "hover cell move must only dirty tiny cell area, got {hover_dirty_px}px"
        );
    }

    type HeadlessHostApp = App<FramebufSurface<fn(&[u8], mirui::types::PhysicalRect)>>;

    fn spawn_pace_studio_app(
        win_w: u16,
        win_h: u16,
    ) -> (
        HeadlessHostApp,
        Rc<RefCell<SharedHostState>>,
        PreviewHudHandle,
        ModelInspectorHudHandle,
    ) {
        let pace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../docs/examples/mirvm-playground/src/presets/pace/lib.rs");
        let stage_h = win_h - HUD_HEIGHT as u16;
        let cfg = PreviewConfig::new(&pace).with_hud(true);
        let mut session = PreviewSession::open_interactive(cfg).expect("open pace/lib.rs");
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);

        let shared = Rc::new(RefCell::new(SharedHostState::new(
            session,
            initial_frame,
            (win_w, stage_h),
            1,
            true,
        )));
        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let (hud, models) = install_preview_host(&mut app, &shared);
        app.step();
        (app, shared, hud, models)
    }

    fn read_headless_rgba(app: &mut HeadlessHostApp, win_w: u16, win_h: u16) -> Vec<u8> {
        use mirui::render::texture::{ColorFormat, Region, Texture};
        use mirui::surface::FramebufferAccess;

        let fb = app.backend.framebuffer();
        let mut out = vec![0u8; usize::from(win_w) * usize::from(win_h) * 4];
        let src = fb.read_pixels().expect("read fb");
        let mut dst_tex = Texture::new(&mut out, win_w, win_h, ColorFormat::RGBA8888).unwrap();
        let mut dst = dst_tex.pixels_mut().unwrap();
        dst.copy_region_from(
            &src,
            Region::new(0, 0, u32::from(win_w), u32::from(win_h)).unwrap(),
            [0, 0],
        )
        .unwrap();
        out
    }

    fn assert_matches_clean_redraw(app: &mut HeadlessHostApp, win_w: u16, win_h: u16, label: &str) {
        let incremental = read_headless_rgba(app, win_w, win_h);
        app.request_redraw();
        let _ = app.snapshot().expect("clean redraw snapshot");
        let clean = read_headless_rgba(app, win_w, win_h);
        let mut diff_pixels = 0usize;
        let mut min_x = win_w;
        let mut max_x = 0u16;
        let mut min_y = win_h;
        let mut max_y = 0u16;
        for y in 0..win_h {
            for x in 0..win_w {
                let off = (usize::from(y) * usize::from(win_w) + usize::from(x)) * 4;
                if incremental[off..off + 4] != clean[off..off + 4] {
                    diff_pixels += 1;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        assert_eq!(
            diff_pixels, 0,
            "{label}: incremental frame diverged from clean redraw on {diff_pixels} pixels in bbox ({min_x},{min_y})..=({max_x},{max_y})"
        );
    }

    #[test]
    fn stage_bezel_frame_transition_has_zero_ghosting() {
        use crate::preview::hud::StageFrameKind;

        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);

        // Sweep across every form factor (Custom -> Handheld -> Watch -> Compact -> Bar -> Free -> Handheld -> Pace Mini).
        for kind in [
            StageFrameKind::Handheld,
            StageFrameKind::Watch,
            StageFrameKind::Compact,
            StageFrameKind::Bar,
            StageFrameKind::Free,
            StageFrameKind::Handheld,
        ] {
            shared
                .borrow_mut()
                .apply_action(HudAction::SelectFrame(kind));
            for _ in 0..25 {
                app.advance_clock_ns(16_000_000);
                let _ = app.try_step();
            }
        }
        shared.borrow_mut().apply_action(HudAction::NextEntry);
        for _ in 0..40 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        assert_matches_clean_redraw(&mut app, win_w, win_h, "all form-factor transitions");
    }

    #[test]
    fn stage_chassis_morphs_smoothly_between_watch_and_handheld() {
        use crate::preview::hud::StageFrameKind;

        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);

        // Settle cleanly in Watch form factor first.
        shared
            .borrow_mut()
            .apply_action(HudAction::SelectFrame(StageFrameKind::Watch));
        for _ in 0..45 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        let vp_entity = app
            .find_by_id("studio_guest_viewport")
            .expect("GuestViewportView mounted");
        let watch_rect = app.rect_of(vp_entity).expect("watch viewport rect");

        // Trigger unified 540ms morph from Watch -> Handheld.
        shared
            .borrow_mut()
            .apply_action(HudAction::SelectFrame(StageFrameKind::Handheld));
        // Advance ~224ms (14 frames × 16ms): strictly mid-morph.
        for _ in 0..14 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        let mid_rect = app.rect_of(vp_entity).expect("mid-morph viewport rect");
        assert_matches_clean_redraw(&mut app, win_w, win_h, "watch->handheld mid-morph @ 224ms");

        // Finish the 540ms morph (advance another 400ms).
        for _ in 0..26 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        let handheld_rect = app.rect_of(vp_entity).expect("handheld viewport rect");
        assert!(
            handheld_rect.w > watch_rect.w,
            "handheld viewport ({}) should be wider than watch ({})",
            handheld_rect.w,
            watch_rect.w
        );
        assert!(
            mid_rect.w > watch_rect.w && mid_rect.w < handheld_rect.w,
            "540ms STAGE_MORPH should still be smoothly interpolating width at 224ms: watch={}, mid={}, handheld={}",
            watch_rect.w,
            mid_rect.w,
            handheld_rect.w
        );
        assert_matches_clean_redraw(&mut app, win_w, win_h, "watch->handheld settled");
    }

    #[test]
    fn free_to_compact_large_window_morph_has_zero_ghosting() {
        use crate::preview::hud::StageFrameKind;

        let (win_w, win_h) = (1440u16, 900u16);
        let (mut app, shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);
        shared.borrow_mut().scale = 3;
        shared.borrow_mut().inspector_open = true;

        // Start settled in full-stage Free mode (like a maximized desktop window).
        shared
            .borrow_mut()
            .apply_action(HudAction::SelectFrame(StageFrameKind::Free));
        for _ in 0..45 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        assert_matches_clean_redraw(&mut app, win_w, win_h, "large free settled");

        // Morph Free -> Compact (128×128 @ 3× = 384×384) and verify mid-flight & settled.
        shared
            .borrow_mut()
            .apply_action(HudAction::SelectFrame(StageFrameKind::Compact));
        for frame in 1..=45 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
            if matches!(frame, 4 | 12 | 22 | 45) {
                assert_matches_clean_redraw(
                    &mut app,
                    win_w,
                    win_h,
                    &format!("free->compact frame {frame}"),
                );
            }
        }

        // Morph back Compact -> Free and verify mid-flight & settled.
        shared
            .borrow_mut()
            .apply_action(HudAction::SelectFrame(StageFrameKind::Free));
        for frame in 1..=45 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
            if matches!(frame, 4 | 12 | 22 | 45) {
                assert_matches_clean_redraw(
                    &mut app,
                    win_w,
                    win_h,
                    &format!("compact->free frame {frame}"),
                );
            }
        }
    }

    #[test]
    fn host_theme_syncs_dark_and_light_on_toggle() {
        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, _shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);

        let dark_px = read_headless_rgba(&mut app, win_w, win_h);
        // Sample clean stage ground pixel (x=40, y=100) and top strip pixel (x=500, y=10).
        let px_at = |buf: &[u8], x: u16, y: u16| -> [u8; 3] {
            let off = (usize::from(y) * usize::from(win_w) + usize::from(x)) * 4;
            [buf[off], buf[off + 1], buf[off + 2]]
        };
        assert!(
            px_at(&dark_px, 40, 100)[0] < 40,
            "initial stage must be dark"
        );
        assert!(
            px_at(&dark_px, 500, 10)[0] < 40,
            "initial top bar must be dark"
        );

        // Press `T` -> both Guest and Host Studio chrome switch to Light immediately.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyT),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        let light_px = read_headless_rgba(&mut app, win_w, win_h);
        assert!(
            px_at(&light_px, 40, 100)[0] > 230,
            "stage must turn light on ToggleTheme, got {:?}",
            px_at(&light_px, 40, 100)
        );
        assert!(
            px_at(&light_px, 500, 10)[0] > 245,
            "top bar must turn light on ToggleTheme, got {:?}",
            px_at(&light_px, 500, 10)
        );

        // Press `T` again -> switches back to Dark cleanly.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyT),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        let dark_again = read_headless_rgba(&mut app, win_w, win_h);
        assert!(
            px_at(&dark_again, 40, 100)[0] < 40,
            "stage must return to dark"
        );
        assert_matches_clean_redraw(&mut app, win_w, win_h, "dark->light->dark theme toggle");
    }

    #[test]
    fn preview_matrix_renders_all_variants_and_switches_entry() {
        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);

        // Press `A` in Module mode to open the multi-#[preview] Matrix panel.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyA),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        {
            let st = shared.borrow();
            assert!(st.preview_matrix_open, "A must open preview matrix");
            assert_eq!(
                st.matrix_tiles.len(),
                8,
                "pace/lib.rs has 8 #[preview] tiles"
            );
        }
        assert!(
            app.find_by_id("studio_preview_matrix").is_some(),
            "preview matrix overlay must mount"
        );
        assert_matches_clean_redraw(&mut app, win_w, win_h, "preview matrix open");

        // Selecting a preview entry closes the matrix and switches active preview.
        shared.borrow_mut().apply_action(HudAction::SelectEntry(1));
        app.step();
        {
            let st = shared.borrow();
            assert!(!st.preview_matrix_open, "selecting tile must close matrix");
            assert_eq!(st.session.active_entry_index(), 1);
            assert_eq!(st.session.logical_size(), (128, 128));
        }
    }

    #[test]
    fn state_sidebar_animates_smoothly_on_open_and_close() {
        use super::super::hud::MODELS_PANEL_WIDTH;

        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, mut models) = spawn_pace_studio_app(win_w, win_h);

        let sidebar_w = |app: &HeadlessHostApp| -> f32 {
            let e = app
                .find_by_id("studio_models_sidebar_wrap")
                .expect("sidebar wrapper always mounted");
            app.rect_of(e).map(|r| r.w.to_f32()).unwrap_or(0.0)
        };
        assert_eq!(sidebar_w(&app), 0.0, "sidebar starts closed at width 0");

        // Open State sidebar via `S` shortcut.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyS),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        {
            let mut st = shared.borrow_mut();
            if core::mem::take(&mut st.models_dirty) {
                st.sync_models_if_needed(&mut models, false);
            }
        }
        // Advance 3 frames (~48ms): width must be mid-spring strictly between 0 and target!
        for _ in 0..3 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        let mid_open_w = sidebar_w(&app);
        let target_w = (MODELS_PANEL_WIDTH + 1) as f32;
        assert!(
            mid_open_w > 4.0 && mid_open_w < target_w - 4.0,
            "sidebar must spring smoothly mid-open, got width={mid_open_w} (target={target_w})"
        );

        // Settle open.
        for _ in 0..40 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        assert!(
            (sidebar_w(&app) - target_w).abs() < 0.5,
            "sidebar must settle at {target_w}, got {}",
            sidebar_w(&app)
        );
        assert_matches_clean_redraw(&mut app, win_w, win_h, "state sidebar settled open");

        // Close State sidebar via `S` shortcut -> verify smooth mid-close & zero ghosting at 0.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyS),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        for _ in 0..3 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        let mid_close_w = sidebar_w(&app);
        assert!(
            mid_close_w > 4.0 && mid_close_w < target_w - 4.0,
            "sidebar must spring smoothly mid-close, got width={mid_close_w}"
        );
        for _ in 0..40 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        assert!(
            sidebar_w(&app) < 0.5,
            "sidebar must settle closed at 0, got {}",
            sidebar_w(&app)
        );
        assert_matches_clean_redraw(&mut app, win_w, win_h, "state sidebar settled closed");
    }

    #[test]
    fn guest_pointer_clicks_survive_matrix_inspector_help_and_hud_toggle() {
        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);

        let read_moving = |shared: &Rc<RefCell<SharedHostState>>| -> bool {
            let st = shared.borrow();
            let models = st.session.inspect_models();
            let pace = models.first().expect("Pace model");
            matches!(
                pace.fields
                    .iter()
                    .find(|f| f.name == "moving")
                    .map(|f| &f.value),
                Some(mirvm::inspect::InspectedValue::Bool(true))
            )
        };

        let click_resume_button =
            |app: &mut HeadlessHostApp, shared: &Rc<RefCell<SharedHostState>>| {
                // `Pace` (348×436) puts the primary `Resume` / `Pause` pill near (x=38%, y=87%).
                let r = shared.borrow().guest_rect;
                let cx = Fixed::from_f32(r.x.to_f32() + r.w.to_f32() * 0.38);
                let cy = Fixed::from_f32(r.y.to_f32() + r.h.to_f32() * 0.87);
                app.send_input(InputEvent::PointerMove {
                    kind: PointerKind::Mouse,
                    id: 0,
                    x: cx,
                    y: cy,
                });
                app.send_input(InputEvent::PointerDown {
                    kind: PointerKind::Mouse,
                    id: 0,
                    button: mirui::surface::PointerButton::Primary,
                    x: cx,
                    y: cy,
                });
                app.send_input(InputEvent::PointerUp {
                    kind: PointerKind::Mouse,
                    id: 0,
                    button: mirui::surface::PointerButton::Primary,
                    x: cx,
                    y: cy,
                });
                app.step();
            };

        let tap_key = |app: &mut HeadlessHostApp, key: PhysicalKey| {
            app.send_input(InputEvent::Key {
                code: 0,
                physical: Some(key),
                pressed: true,
                repeat: Some(false),
                modifiers: None,
            });
            app.step();
        };

        // 1. Click inside Guest immediately at startup.
        let m0 = read_moving(&shared);
        click_resume_button(&mut app, &shared);
        let m1 = read_moving(&shared);
        assert_ne!(
            m0, m1,
            "clicking Guest Resume button at startup must toggle Pace.moving"
        );

        // 2. Open and close Preview Matrix (`A` -> `A`), then click Guest again.
        tap_key(&mut app, PhysicalKey::KeyA);
        assert!(shared.borrow().preview_matrix_open);
        tap_key(&mut app, PhysicalKey::KeyA);
        assert!(!shared.borrow().preview_matrix_open);
        click_resume_button(&mut app, &shared);
        let m2 = read_moving(&shared);
        assert_ne!(
            m1, m2,
            "clicking Guest after closing Preview Matrix must still reach Guest"
        );

        // 3. Open Preview Matrix (`A`), mouse-click card #0 (`Pace`), drain pending action, then click Guest again.
        tap_key(&mut app, PhysicalKey::KeyA);
        assert!(shared.borrow().preview_matrix_open);
        let card0_x = Fixed::from_int(110);
        let card0_y = Fixed::from_int(160);
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: card0_x,
            y: card0_y,
        });
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: card0_x,
            y: card0_y,
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: card0_x,
            y: card0_y,
        });
        app.step();
        {
            let mut st = shared.borrow_mut();
            let actions: Vec<HudAction> = st.pending_actions.drain(..).collect();
            assert_eq!(actions, vec![HudAction::SelectEntry(0)]);
            for act in actions {
                st.apply_action(act);
            }
        }
        app.step();
        assert!(
            !shared.borrow().preview_matrix_open,
            "clicking card #0 in Preview Matrix must close matrix"
        );
        for _ in 0..30 {
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
        }
        let m3_before = read_moving(&shared);
        click_resume_button(&mut app, &shared);
        let m3_after = read_moving(&shared);
        assert_ne!(
            m3_before, m3_after,
            "clicking Guest after mouse-selecting a tile in Preview Matrix must still reach Guest"
        );

        // 4. Open and close Inspector (`I` -> `I`) and Shortcuts (`/` -> `/`), then click Guest.
        tap_key(&mut app, PhysicalKey::KeyI);
        tap_key(&mut app, PhysicalKey::KeyI);
        tap_key(&mut app, PhysicalKey::Slash);
        tap_key(&mut app, PhysicalKey::Slash);
        click_resume_button(&mut app, &shared);
        let m4 = read_moving(&shared);
        assert_ne!(
            m3_after, m4,
            "clicking Guest after closing Inspector/Help popovers must still reach Guest"
        );

        // 5. Hide HUD (`Tab`) and verify the hidden floating dock does NOT block clicks.
        tap_key(&mut app, PhysicalKey::Tab);
        assert!(!shared.borrow().hud_visible);
        let dock_center_x = Fixed::from_int(i32::from(win_w) / 2);
        let dock_center_y = Fixed::from_int(i32::from(win_h) - 24);
        let hit = app.hit_test(dock_center_x, dock_center_y);
        assert!(
            hit.is_none() || hit == app.find_by_id("studio_guest_viewport"),
            "hidden dock after Tab must not intercept pointer events, got {hit:?}"
        );
    }

    #[test]
    fn floating_overlay_non_button_space_blocks_guest_while_buttons_work() {
        let dir = std::env::temp_dir().join("mircc_overlay_hit_target_test");
        let _ = std::fs::create_dir_all(&dir);
        let mirx_path = dir.join("overlay_guard.mirx");

        let surface = mirx::image::SurfaceDescriptor::new(
            48,
            48,
            mirx::image::SampleLayout::RGBA8888,
            mirx::image::ColorDescription::SRGB,
        )
        .expect("rgba descriptor");
        let pixels = vec![0x88u8; 48 * 48 * 4];
        let payload = mirx::image::RawImageAsset::new(surface, &[&pixels])
            .encode()
            .expect("encode rgba");
        let mut doc = mirx::Document::new();
        doc.push_image_view(mirx::image::ImageView::open(&payload).expect("open rgba"))
            .expect("push rgba");
        std::fs::write(
            &mirx_path,
            doc.encode(&mirx::document::EncodeOptions::default())
                .expect("encode doc"),
        )
        .expect("write mirx");

        let (win_w, win_h) = (960u16, 680u16);
        let stage_h = win_h - HUD_HEIGHT as u16;
        let cfg = PreviewConfig::new(&mirx_path).with_hud(true);
        let mut session = PreviewSession::open_interactive(cfg).expect("open asset mirx");
        session.resize_guest(win_w, stage_h);
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        let mut host_state =
            SharedHostState::new(session, initial_frame, (win_w, stage_h), 1, true);
        host_state.inspector_open = true;
        host_state.help_open = true;
        let shared = Rc::new(RefCell::new(host_state));

        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let (_hud, _models) = install_preview_host(&mut app, &shared);
        app.step();

        let viewport_ent = app
            .find_by_id("studio_guest_viewport")
            .expect("guest viewport");
        let initial_zoom = shared.borrow().session.asset_zoom_label();

        // Non-button space inside all 3 floating overlays must hit the overlay itself
        // and never leak pointer drag, Wheel, or Magnify through to the Guest canvas.
        for overlay_id in [
            "studio_help_popover",
            "studio_inspector_popover",
            "studio_stage_dock",
        ] {
            let ent = app
                .find_by_id(overlay_id)
                .unwrap_or_else(|| panic!("{overlay_id} must be mounted"));
            let rect = app
                .rect_of(ent)
                .unwrap_or_else(|| panic!("{overlay_id} must have ComputedRect"));
            let (px, py) = if overlay_id == "studio_help_popover" {
                (
                    rect.x + Fixed::from_f32(rect.w.to_f32() * 0.5),
                    rect.y + Fixed::from_f32(rect.h.to_f32() * 0.5),
                )
            } else {
                // Inside container padding (`hv_px(5..7, 4)`), strictly off any child button.
                (rect.x + Fixed::from_int(2), rect.y + Fixed::from_int(2))
            };
            assert_eq!(
                app.hit_test(px, py),
                Some(ent),
                "non-button space in {overlay_id} must hit the overlay container, not Guest"
            );

            app.send_input(InputEvent::PointerDown {
                kind: PointerKind::Mouse,
                id: 0,
                button: mirui::surface::PointerButton::Primary,
                x: px,
                y: py,
            });
            app.send_input(InputEvent::PointerMove {
                kind: PointerKind::Mouse,
                id: 0,
                x: px + Fixed::from_int(24),
                y: py + Fixed::from_int(16),
            });
            app.send_input(InputEvent::PointerUp {
                kind: PointerKind::Mouse,
                id: 0,
                button: mirui::surface::PointerButton::Primary,
                x: px + Fixed::from_int(24),
                y: py + Fixed::from_int(16),
            });
            app.send_input(InputEvent::Wheel {
                dx: Fixed::from_int(-40),
                dy: Fixed::from_int(32),
                x: px,
                y: py,
            });
            app.send_input(InputEvent::Magnify {
                delta: Fixed::from_f32(0.45),
                x: px,
                y: py,
            });
            app.step();

            assert_eq!(
                shared.borrow().session.asset_zoom_label(),
                initial_zoom,
                "events over {overlay_id} non-button space must not leak to Guest"
            );
        }

        // Clicking an actual button inside `studio_stage_dock` must still dispatch its HudAction.
        let dock_ent = app.find_by_id("studio_stage_dock").expect("stage dock");
        let dock_rect = app.rect_of(dock_ent).expect("stage dock rect");
        let dock_mid_y = dock_rect.y + Fixed::from_f32(dock_rect.h.to_f32() * 0.5);
        let mut button_pt = None;
        let x_start = dock_rect.x.to_int() + 8;
        let x_end = (dock_rect.x + dock_rect.w).to_int() - 8;
        let mut probe_x = x_start;
        while probe_x < x_end {
            let fx = Fixed::from_int(probe_x);
            if let Some(hit) = app.hit_test(fx, dock_mid_y)
                && hit != dock_ent
                && hit != viewport_ent
            {
                button_pt = Some((fx, dock_mid_y));
                break;
            }
            probe_x += 4;
        }
        let (bx, by) = button_pt.expect("studio_stage_dock must contain clickable StudioButton");
        shared.borrow_mut().pending_actions.clear();
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: bx,
            y: by,
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            button: mirui::surface::PointerButton::Primary,
            x: bx,
            y: by,
        });
        app.step();
        assert!(
            !shared.borrow().pending_actions.is_empty(),
            "clicking button inside studio_stage_dock must enqueue HudAction"
        );

        // Magnifying on open stage space outside overlays must still reach Guest.
        let stage_x = Fixed::from_int(i32::from(win_w) / 2);
        let stage_y = Fixed::from_int(HUD_HEIGHT + 60);
        assert_eq!(app.hit_test(stage_x, stage_y), Some(viewport_ent));
        app.send_input(InputEvent::Magnify {
            delta: Fixed::from_f32(0.45),
            x: stage_x,
            y: stage_y,
        });
        app.step();
        assert_ne!(
            shared.borrow().session.asset_zoom_label(),
            initial_zoom,
            "Magnify on open stage must reach Guest asset canvas"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn model_editor_text_input_preserves_shortcuts_and_blocks_host_leaks() {
        use mirui::input::event::input::{KEY_A, KeyModifiers};

        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, mut models) = spawn_pace_studio_app(win_w, win_h);

        // Open State sidebar (`S`) and populate model rows.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyS),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        shared.borrow_mut().sync_models_if_needed(&mut models, true);
        app.step();

        // Start inline editing on the first editable row in Pace's live model.
        let inline_op = {
            let mut found = None;
            let len = models.rows().len();
            for i in 0..len {
                if let Some(row) = models.rows().get(i) {
                    let op = row.read(|r| r.primary_op.clone());
                    if matches!(op, super::super::hud::RowTapOp::Inline(_)) {
                        found = Some(op);
                        break;
                    }
                }
            }
            found.expect("Pace model must expose at least one inline-editable field")
        };
        shared.borrow_mut().apply_model_action(
            super::super::hud::ModelUiAction::RowOp(inline_op),
            &mut models,
        );
        app.step();
        app.step();

        assert!(
            app.find_by_id("studio_model_editor_input").is_some(),
            "inline model editor TextInput must be mounted"
        );
        assert!(
            app.wants_keyboard(),
            "inline model editor TextInput must hold focus"
        );

        // 1. `Cmd+A` must select all text (`BubbleControl::Allow` -> `Shortcut::apply`)
        //    so subsequent `TextCommitted` replaces the entire text instead of appending.
        let _ = models.editor_doc().set_text("12345");
        app.step();
        app.send_input(InputEvent::Key {
            code: KEY_A,
            physical: Some(PhysicalKey::KeyA),
            pressed: true,
            repeat: Some(false),
            modifiers: Some(KeyModifiers {
                meta: true,
                ..KeyModifiers::default()
            }),
        });
        app.send_input(InputEvent::TextCommitted(TextCommitted::new("99")));
        app.step();
        assert_eq!(
            models.editor_doc().read(|s| s.to_string()),
            "99",
            "Cmd+A must select all inside studio_model_editor_input"
        );

        // 2. `Tab` and `F2` must not toggle HUD/Assets or leak to Guest while editing text.
        shared.borrow_mut().guest_input_pending = false;
        for key in [PhysicalKey::Tab, PhysicalKey::F2] {
            app.send_input(InputEvent::Key {
                code: 0,
                physical: Some(key),
                pressed: true,
                repeat: Some(false),
                modifiers: None,
            });
            assert!(
                shared.borrow().hud_visible,
                "{key:?} while editing TextInput must not toggle HUD"
            );
            assert!(
                !shared.borrow().session.is_asset_mode(),
                "{key:?} while editing TextInput must not toggle Assets"
            );
            assert!(
                !shared.borrow().guest_input_pending,
                "{key:?} while editing TextInput must not leak to Guest"
            );
            app.step();
        }

        // 3. `Cmd+S` must still trigger SaveSnapshot while editing text.
        shared.borrow_mut().flash_note = None;
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyS),
            pressed: true,
            repeat: Some(false),
            modifiers: Some(KeyModifiers {
                meta: true,
                ..KeyModifiers::default()
            }),
        });
        app.step();
        let saved_note = shared
            .borrow()
            .flash_note
            .as_ref()
            .map(|(msg, _)| msg.clone())
            .expect("Cmd+S while editing TextInput must trigger SaveSnapshot");
        assert!(
            saved_note.starts_with("Saved "),
            "expected SaveSnapshot flash note, got `{saved_note}`"
        );
        if let Some(rest) = saved_note.strip_prefix("Saved ") {
            let path = rest.split(" (").next().unwrap_or(rest).trim();
            let _ = std::fs::remove_file(path);
        }

        // 4. `Escape` must enqueue `CancelInlineEdit` and close/blur inline edit cleanly.
        shared.borrow_mut().pending_model_actions.clear();
        app.send_input(InputEvent::Key {
            code: 27,
            physical: Some(PhysicalKey::Escape),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();
        let m_actions: Vec<super::super::hud::ModelUiAction> = shared
            .borrow_mut()
            .pending_model_actions
            .drain(..)
            .collect();
        assert!(
            matches!(
                m_actions.as_slice(),
                [super::super::hud::ModelUiAction::CancelInlineEdit]
            ),
            "Escape while editing TextInput must cancel inline model edit, got {m_actions:?}"
        );
        for act in m_actions {
            shared.borrow_mut().apply_model_action(act, &mut models);
        }
        app.step();
        assert!(
            !models.editing_active(),
            "CancelInlineEdit must close the inline editor banner"
        );
        assert!(
            !app.wants_keyboard(),
            "CancelInlineEdit must blur studio_model_editor_input"
        );
    }

    #[test]
    fn hover_transitions_clear_eyedropper_and_button_hover() {
        let (win_w, win_h) = (960u16, 720u16);
        let (mut app, shared, _hud, _models) = spawn_pace_studio_app(win_w, win_h);

        // Open Inspector (`I`) so UI-mode eyedropper sampling is active.
        app.send_input(InputEvent::Key {
            code: 0,
            physical: Some(PhysicalKey::KeyI),
            pressed: true,
            repeat: Some(false),
            modifiers: None,
        });
        app.step();

        let vp_ent = app
            .find_by_id("studio_guest_viewport")
            .expect("guest viewport mounted");
        let vp_rect = app.rect_of(vp_ent).expect("guest viewport rect");
        let vp_cx = vp_rect.x + Fixed::from_f32(vp_rect.w.to_f32() * 0.5);
        let vp_cy = vp_rect.y + Fixed::from_f32(vp_rect.h.to_f32() * 0.5);

        // 1. Hovering inside GuestViewportView activates eyedropper.
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: vp_cx,
            y: vp_cy,
        });
        app.step();
        assert!(
            shared.borrow().eyedropper.is_some(),
            "hovering GuestViewportView must populate eyedropper"
        );

        // 2. Moving off GuestViewportView onto stage margin clears eyedropper via HoverChanged(false).
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(20),
            y: Fixed::from_int(HUD_HEIGHT + 20),
        });
        app.step();
        assert!(
            shared.borrow().eyedropper.is_none(),
            "leaving GuestViewportView onto stage margin must clear eyedropper"
        );

        // 3. Re-enter GuestViewportView, then move onto floating inspector popover -> clears eyedropper.
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: vp_cx,
            y: vp_cy,
        });
        app.step();
        assert!(shared.borrow().eyedropper.is_some());

        let insp_ent = app
            .find_by_id("studio_inspector_popover")
            .expect("inspector popover mounted");
        let insp_rect = app.rect_of(insp_ent).expect("inspector popover rect");
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: insp_rect.x + Fixed::from_int(2),
            y: insp_rect.y + Fixed::from_int(2),
        });
        app.step();
        assert!(
            shared.borrow().eyedropper.is_none(),
            "moving onto floating overlay must clear eyedropper via HoverChanged(false)"
        );

        // 4. Hover a top-strip StudioButton (`Snap`), then move straight onto GuestViewportView:
        //    StudioButton hover must clear cleanly while eyedropper re-activates.
        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(i32::from(win_w) - 36),
            y: Fixed::from_int(18),
        });
        app.step();
        assert!(
            shared.borrow().cursor_pointer && shared.borrow().hovered_hint.is_some(),
            "hovering top-strip StudioButton must activate pointer cursor and hint"
        );

        app.send_input(InputEvent::PointerMove {
            kind: PointerKind::Mouse,
            id: 0,
            x: vp_cx,
            y: vp_cy,
        });
        app.step();
        assert!(
            !shared.borrow().cursor_pointer && shared.borrow().hovered_hint.is_none(),
            "moving from StudioButton onto GuestViewportView must clear button hover"
        );
        assert!(
            shared.borrow().eyedropper.is_some(),
            "moving from StudioButton onto GuestViewportView must re-activate eyedropper"
        );
    }
}
