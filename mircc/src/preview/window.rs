//! Desktop interactive Host for `mircc preview`, built on `mirui`'s
//! `SoftbufferHost` (`winit 0.30` + `softbuffer`) and the Studio HUD in [`super::hud`].

use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::plugin::Plugin;
use mirui::app::{App, AppConfig};
use mirui::ecs::World;
use mirui::input::event::focus::FocusState;
use mirui::input::event::input::{InputEvent, PhysicalKey};
use mirui::render::factory::RendererFactory;
use mirui::surface::Surface;
use mirui::surface::softbuffer::{SoftbufferConfig, SoftbufferSurface, softbuffer_host};
use mirui::types::Rect;
use mirui::ui::widgets::TextInput;

use super::config::PreviewConfig;
use super::hud::{
    GuestFrameBuffer, HUD_HEIGHT, HudAction, ModelInspectorHud, ModelInspectorHudHandle,
    ModelTreeController, ModelUiAction, PreviewHudHandle, SharedHostState, StudioHoverTracker,
    guest_viewport_view, preview_host_ui, stage_backdrop_view, studio_btn_view,
    studio_hover_sync_system, studio_theme,
};
use super::session::{PreviewSession, build_preview_font_manager};
use super::watcher::FileWatcher;

struct PreviewHostPlugin {
    state: Rc<RefCell<SharedHostState>>,
}

impl<B: Surface, F: RendererFactory<B>> Plugin<B, F> for PreviewHostPlugin {
    fn build(&mut self, _app: &mut App<B, F>) {}

    fn on_event(&mut self, world: &mut World, event: &InputEvent) -> bool {
        let host_editing_text = world
            .resource::<FocusState>()
            .and_then(|f| f.focused)
            .is_some_and(|e| world.is_alive(e) && world.has::<TextInput>(e));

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
                    st.apply_action(HudAction::SaveSnapshot);
                    return true;
                }

                // When the Studio Model Inspector's inline `TextInput` holds focus,
                // let all typing, cursor navigation, and `Enter` pass through to Host `App`,
                // while `Escape` cancels the inline edit session cleanly.
                if host_editing_text {
                    if *key == PhysicalKey::Escape {
                        st.apply_action(HudAction::CancelModelEdit);
                        return true;
                    }
                    return false;
                }

                if *key == PhysicalKey::Tab && !mods.control && !mods.alt && !mods.meta {
                    st.hud_visible = !st.hud_visible;
                    st.hud_dirty = true;
                    return true;
                }

                // Single-key shortcuts only fire when neither Host nor Guest has a focused text editor.
                if !cmd_or_ctrl && !mods.alt && !st.session.guest_wants_keyboard() {
                    let asset_mode = st.session.is_asset_mode();
                    let action = match key {
                        PhysicalKey::BracketLeft => Some(HudAction::PrevEntry),
                        PhysicalKey::BracketRight => Some(HudAction::NextEntry),
                        PhysicalKey::ArrowLeft if asset_mode => Some(HudAction::PrevEntry),
                        PhysicalKey::ArrowRight if asset_mode => Some(HudAction::NextEntry),
                        PhysicalKey::Home if asset_mode => Some(HudAction::JumpFirstEntry),
                        PhysicalKey::End if asset_mode => Some(HudAction::JumpLastEntry),
                        PhysicalKey::KeyA if asset_mode => Some(HudAction::ToggleAssetOverview),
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
                if st.session.send_input(event.clone()) {
                    st.sync_guest_pixels();
                    st.models_dirty = true;
                }
                true
            }
            InputEvent::PointerDown { kind, id, x, y } => {
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, false) {
                    if host_editing_text && let Some(focus) = world.resource_mut::<FocusState>() {
                        focus.focused = None;
                    }
                    if st.session.send_input(InputEvent::PointerDown {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    }) {
                        st.sync_guest_pixels();
                        if st.session.is_asset_spatial() {
                            st.eyedropper_dirty = true;
                        }
                        st.models_dirty = true;
                    }
                    return true;
                }
                false
            }
            InputEvent::PointerMove { kind, id, x, y } => {
                let captured = st.session.guest_wants_pointer();
                let inside = st.map_pointer_to_guest(*x, *y, false);
                st.update_eyedropper(inside);
                if let Some((gx, gy)) = inside.or_else(|| {
                    if captured {
                        st.map_pointer_to_guest(*x, *y, true)
                    } else {
                        None
                    }
                }) && st.session.send_input(InputEvent::PointerMove {
                    kind: *kind,
                    id: *id,
                    x: gx,
                    y: gy,
                }) {
                    st.sync_guest_pixels();
                }
                // Always return false on PointerMove so Host's PointerCursor stays
                // current and clears HUD button hover when moving onto the Guest stage.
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
                    if let Some(selected) = st.session.take_pending_overview_select()
                        && st.session.select_asset(selected).is_ok()
                    {
                        st.sync_guest_pixels();
                        st.hud_dirty = true;
                        st.title_dirty = true;
                    }
                    st.models_dirty = true;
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
                        if st.session.is_asset_spatial() {
                            st.eyedropper_dirty = true;
                        }
                    }
                    return true;
                }
                false
            }
            InputEvent::Key { .. } | InputEvent::TextCommitted(_) | InputEvent::TextInput(_) => {
                if host_editing_text {
                    return false;
                }
                if st.session.send_input(event.clone()) {
                    st.sync_guest_pixels();
                    st.models_dirty = true;
                }
                true
            }
            _ => false,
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
    let mut session = PreviewSession::open_interactive(config.clone())?;
    if config.at_ms > 0 {
        session.advance_ms(config.at_ms);
    }

    let scale = initial_scale(&config, &session);
    let (gw, gh) = session.logical_size();
    let hud_h = if config.hud { HUD_HEIGHT as u16 } else { 0 };
    let (win_w, win_h) = if session.is_size_locked() {
        let scaled_w = gw.saturating_mul(u16::from(scale)).saturating_add(56);
        let scaled_h = gh.saturating_mul(u16::from(scale)).saturating_add(56);
        (
            scaled_w.clamp(640, 1280),
            scaled_h.clamp(280, 840).saturating_add(hud_h),
        )
    } else if session.is_asset_mode() {
        (
            gw.clamp(760, 1280),
            gh.clamp(480, 840).saturating_add(hud_h),
        )
    } else {
        (
            gw.clamp(640, 1280),
            gh.clamp(280, 840).saturating_add(hud_h),
        )
    };

    let (w, h, rgba) = session.guest_rgba_pixels();
    let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);

    let shared = Rc::new(RefCell::new(SharedHostState {
        session,
        frame: initial_frame,
        guest_rect: Rect::new(0, 0, gw, gh),
        stage_size: (win_w, win_h.saturating_sub(hud_h).max(1)),
        scale,
        hud_visible: config.hud,
        diag_expanded: false,
        inspector_open: false,
        models_open: false,
        help_open: false,
        pixel_grid: false,
        watcher: None,
        flash_note: None,
        hovered_hint: None,
        eyedropper: None,
        cursor_pointer: false,
        pending_actions: Vec::new(),
        pending_model_actions: Vec::new(),
        model_tree: ModelTreeController::default(),
        hud_dirty: false,
        models_dirty: false,
        model_sync_accum_ns: 0,
        request_editor_focus: false,
        clear_editor_focus: false,
        hover_dirty: false,
        eyedropper_dirty: false,
        frame_dirty: false,
        title_dirty: false,
    }));

    let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
    let hud_slot_build = Rc::clone(&hud_slot);
    let models_slot: Rc<RefCell<Option<ModelInspectorHudHandle>>> = Rc::new(RefCell::new(None));
    let models_slot_build = Rc::clone(&models_slot);

    let title = shared.borrow().window_title();
    let build_state = Rc::clone(&shared);
    let tick_state = Rc::clone(&shared);
    let watch_enabled = config.watch;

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
                let _ = app.set_theme(studio_theme());
                app.with_default_systems();
                app.with_widget(stage_backdrop_view::view());
                app.with_widget(guest_viewport_view::view());
                app.with_widget(studio_btn_view::view());
                app.add_resource(StudioHoverTracker(Rc::clone(&build_state)));
                app.add_system(studio_hover_sync_system::system());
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
                let models = app.add_model(ModelInspectorHud::default()).finish();
                *models_slot_build.borrow_mut() = Some(models.clone());

                let root = app.spawn_root().id();
                app.compose(root, preview_host_ui(hud, models, Rc::clone(&build_state)));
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
                    let m_actions: Vec<ModelUiAction> =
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
                    st.model_tree.invalidate();
                    st.models_dirty = true;
                    st.hud_dirty = true;
                    st.title_dirty = true;
                }

                // 3. Track Host stage size & sync responsive Free-mode Guest resize.
                let (lw, lh) = app.backend.logical_size();
                let next_stage = (
                    lw.saturating_sub(st.chrome_width()).max(1),
                    lh.saturating_sub(st.chrome_height()).max(1),
                );
                let stage_resized = st.stage_size != next_stage;
                if stage_resized {
                    st.stage_size = next_stage;
                    if had_actions {
                        st.hud_dirty = true;
                    }
                }
                if !st.session.is_size_locked() && st.session.logical_size() != next_stage {
                    st.session.resize_guest(next_stage.0, next_stage.1);
                    st.sync_guest_pixels();
                    st.hud_dirty = true;
                    st.title_dirty = true;
                }

                // 4. Advance Guest clock & step frames; only copy/repaint if Guest flushed!
                const PASSIVE_MODEL_SYNC_INTERVAL_NS: u64 = 50_000_000;
                let mut passive_model_dirty = false;
                if !st.session.paused()
                    && tick.delta_ns > 0
                    && st.session.tick_ns(tick.delta_ns, false)
                {
                    st.sync_guest_pixels();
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

                // 6. Push title, cursor pointer & reactive model updates (zero direct World mutation!).
                app.backend.set_cursor_pointer(st.cursor_pointer);
                if st.title_dirty {
                    let next_title = st.window_title();
                    app.backend.set_title(&next_title);
                    st.title_dirty = false;
                }

                let hud_dirty = core::mem::take(&mut st.hud_dirty);
                let hover_dirty = core::mem::take(&mut st.hover_dirty);
                let eyedropper_dirty = core::mem::take(&mut st.eyedropper_dirty);
                let frame_dirty = core::mem::take(&mut st.frame_dirty);
                let paused = st.session.paused();

                if let Some(hud) = hud_slot.borrow_mut().as_mut() {
                    if hud_dirty {
                        if stage_resized && !had_actions && !reload_triggered {
                            mirui::anim::without_animation(|| st.push_hud(hud));
                        } else {
                            st.push_hud(hud);
                        }
                    } else {
                        if stage_resized {
                            st.push_stage_targets_immediate(hud);
                        }
                        if hover_dirty {
                            let (label, key) = st
                                .hovered_hint
                                .map(|(l, k)| (l.to_string(), k.to_string()))
                                .unwrap_or_default();
                            hud.set_hover_hint(label, key);
                        }
                        if eyedropper_dirty {
                            st.push_eyedropper(hud);
                        }
                        if frame_dirty {
                            hud.bump_frame();
                        }
                    }
                }

                !paused && st.session.is_animated_view()
            },
        )
        .map_err(|err| err.to_string())
}
