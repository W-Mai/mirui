//! Desktop interactive Host for `mircc preview`, built on `mirui`'s
//! `SoftbufferHost` (`winit 0.30` + `softbuffer`) and the Studio HUD in [`super::hud`].

use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::{App, AppConfig};
use mirui::input::event::contract::Event;
use mirui::input::event::focus::FocusState;
use mirui::input::event::input::{InputEvent, Key, PhysicalKey, TextCommitted};
use mirui::render::factory::RendererFactory;
use mirui::surface::softbuffer::{SoftbufferHost, SoftbufferSurface};
use mirui::surface::{Surface, WindowSurfaceBuilder};
use mirui::ui::widgets::TextInput;

use super::config::PreviewConfig;
use super::hud::{
    DOCK_CLEARANCE, GuestFrameBuffer, HUD_HEIGHT, HudAction, ModelInspectorHud,
    ModelInspectorHudHandle, PreviewHudHandle, SharedHostState, StudioHostFlushSlot,
    StudioHoverTracker, explode_3d_view, guest_viewport_view, preview_host_ui,
    preview_tile_thumb_view, stage_bezel_view, stage_dot_grid_view, studio_button_view,
    studio_elevation_view, studio_host_flush_system, studio_hover_sync_system, studio_theme_for,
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
            PhysicalKey::KeyD if !asset_mode => Some(HudAction::ToggleDevicePopover),
            PhysicalKey::KeyU if !asset_mode => Some(HudAction::ToggleSafeAreaGuide),
            PhysicalKey::KeyX if !asset_mode => Some(HudAction::ToggleXray2D),
            PhysicalKey::Digit3 if !asset_mode => Some(HudAction::ToggleExplode3D),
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
    app.with_widget(stage_dot_grid_view::view());
    app.with_widget(stage_bezel_view::view());
    app.with_widget(guest_viewport_view::view());
    app.with_widget(explode_3d_view::view());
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

    SoftbufferHost::new(title, win_w, win_h)
        .resizable(true)
        .min_size(620, 260)
        .run_with_hooks(
            move |surface: SoftbufferSurface, waker| {
                let fonts = build_preview_font_manager(&[]).expect("embedded Geist preview font");
                let mut app = App::builder(surface)
                    .renderer(mirui::render::factory::SwRendererFactory::projective())
                    .fonts(fonts)
                    .config(AppConfig::default())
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
                app.backend.set_cursor(if st.cursor_pointer {
                    mirui::surface::CursorIcon::Pointer
                } else {
                    mirui::surface::CursorIcon::Default
                });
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
                    || st.explode3d.is_animating()
                    || (!paused
                        && (st.session.is_animated_view() || st.session.guest_wants_keyboard()))
            },
        )
        .map_err(|err| err.to_string())
}

#[cfg(test)]
#[path = "../../tests/unit/preview/window.rs"]
mod tests;
