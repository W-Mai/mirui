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
    guest_viewport_view, preview_host_ui, stage_bezel_view, stage_dot_grid_view,
    studio_button_view, studio_hover_sync_system, studio_theme, sync_guest_rect,
};
use super::session::{PreviewSession, build_preview_font_manager};
use super::watcher::FileWatcher;

struct PreviewHostPlugin {
    state: Rc<RefCell<SharedHostState>>,
    hud_slot: Rc<RefCell<Option<PreviewHudHandle>>>,
}

impl<B: Surface, F: RendererFactory<B>> Plugin<B, F> for PreviewHostPlugin {
    fn build(&mut self, _app: &mut App<B, F>) {}

    fn on_tick(&mut self, world: &mut World) {
        let mut st = self.state.borrow_mut();
        if let Some(hud) = self.hud_slot.borrow_mut().as_mut() {
            st.flush_guest_and_hud_to_host(world, hud);
        }
    }

    fn post_render(&mut self, world: &mut World, _render_ns: Option<u64>) {
        sync_guest_rect(world, &mut self.state.borrow_mut());
    }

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

                // If an earlier pointer click in the same vsync batch hasn't stepped yet,
                // flush it so `guest_wants_keyboard()` reflects the latest focus state.
                if st.guest_input_pending {
                    st.guest_input_pending = false;
                    let damage = st.session.step_after_input();
                    st.sync_guest_damage(damage);
                }

                if *key == PhysicalKey::Escape
                    && st.session.is_asset_mode()
                    && st.session.guest_wants_keyboard()
                {
                    if st.session.clear_guest_focus() {
                        st.sync_guest_pixels();
                    }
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
                st.session.queue_input(event.clone());
                st.guest_input_pending = true;
                st.models_dirty = true;
                true
            }
            InputEvent::PointerDown { kind, id, x, y } => {
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, false) {
                    if host_editing_text && let Some(focus) = world.resource_mut::<FocusState>() {
                        focus.focused = None;
                    }
                    st.session.queue_input(InputEvent::PointerDown {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    });
                    st.guest_input_pending = true;
                    if st.session.is_asset_spatial() {
                        st.eyedropper_dirty = true;
                    }
                    st.models_dirty = true;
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
                }) {
                    st.session.queue_input(InputEvent::PointerMove {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    });
                    st.guest_input_pending = true;
                }
                // Always return false on PointerMove so Host's PointerCursor stays
                // current and clears HUD button hover when moving onto the Guest stage.
                false
            }
            InputEvent::PointerUp { kind, id, x, y } => {
                let captured = st.session.guest_wants_pointer();
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, captured) {
                    st.session.queue_input(InputEvent::PointerUp {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    });
                    st.guest_input_pending = true;
                    st.models_dirty = true;
                    return true;
                }
                false
            }
            InputEvent::PointerCancel { kind, id, x, y } => {
                let captured = st.session.guest_wants_pointer();
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, captured) {
                    st.session.queue_input(InputEvent::PointerCancel {
                        kind: *kind,
                        id: *id,
                        x: gx,
                        y: gy,
                    });
                    st.guest_input_pending = true;
                    return true;
                }
                false
            }
            InputEvent::Wheel { dx, dy, x, y } => {
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, false) {
                    st.session.queue_input(InputEvent::Wheel {
                        dx: *dx,
                        dy: *dy,
                        x: gx,
                        y: gy,
                    });
                    st.guest_input_pending = true;
                    if st.session.is_asset_spatial() {
                        st.eyedropper_dirty = true;
                    }
                    return true;
                }
                false
            }
            InputEvent::Pinch { delta, x, y } => {
                if let Some((gx, gy)) = st.map_pointer_to_guest(*x, *y, false) {
                    st.session.queue_input(InputEvent::Pinch {
                        delta: *delta,
                        x: gx,
                        y: gy,
                    });
                    st.guest_input_pending = true;
                    if st.session.is_asset_spatial() {
                        st.eyedropper_dirty = true;
                    }
                    return true;
                }
                false
            }
            InputEvent::Key { .. } | InputEvent::TextCommitted(_) | InputEvent::TextInput(_) => {
                if host_editing_text {
                    return false;
                }
                st.session.queue_input(event.clone());
                st.guest_input_pending = true;
                st.models_dirty = true;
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
        last_asset_hover: None,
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
        pending_guest_damage: mirui::types::PhysicalRect::EMPTY,
        guest_input_pending: false,
        title_dirty: false,
    }));

    let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
    let hud_slot_build = Rc::clone(&hud_slot);
    let hud_slot_plugin = Rc::clone(&hud_slot);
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
                app.with_widget(stage_dot_grid_view::view());
                app.with_widget(stage_bezel_view::view());
                app.with_widget(guest_viewport_view::view());
                app.with_widget(studio_button_view::view());
                app.add_resource(StudioHoverTracker(Rc::clone(&build_state)));
                app.add_system(studio_hover_sync_system::system());
                app.add_plugin(PreviewHostPlugin {
                    state: Rc::clone(&build_state),
                    hud_slot: Rc::clone(&hud_slot_plugin),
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
                //    and coalesced input flushes are finalized in `PreviewHostPlugin::on_tick`
                //    right before Host paints, ensuring zero 1-frame latency).
                app.backend.set_cursor_pointer(st.cursor_pointer);
                if st.title_dirty {
                    let next_title = st.window_title();
                    app.backend.set_title(&next_title);
                    st.title_dirty = false;
                }

                let paused = st.session.paused();
                if let Some(hud) = hud_slot.borrow_mut().as_mut() {
                    if stage_resized && st.hud_dirty && !had_actions && !reload_triggered {
                        st.hud_dirty = false;
                        st.frame_dirty = false;
                        st.pending_guest_damage = mirui::types::PhysicalRect::EMPTY;
                        mirui::anim::without_animation(|| st.push_hud(hud));
                    } else if stage_resized {
                        st.push_stage_targets_immediate(hud);
                    }
                }

                !paused && (st.session.is_animated_view() || st.session.guest_wants_keyboard())
            },
        )
        .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirui::input::event::input::{PointerKind, TextCommitted};
    use mirui::surface::framebuf::FramebufSurface;
    use mirui::types::Fixed;
    use std::path::Path;

    fn exercise_dual_app_mirx(path: &Path) {
        let cfg = PreviewConfig::new(path).with_hud(true);
        let mut session = PreviewSession::open_interactive(cfg)
            .unwrap_or_else(|e| panic!("open {} failed: {e}", path.display()));
        let (gw, gh) = session.logical_size();
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        let win_w = 800u16;
        let win_h = 568u16;

        let shared = Rc::new(RefCell::new(SharedHostState {
            session,
            frame: initial_frame,
            guest_rect: Rect::new(0, 0, gw, gh),
            stage_size: (win_w, win_h - HUD_HEIGHT as u16),
            scale: 1,
            hud_visible: true,
            diag_expanded: false,
            inspector_open: false,
            models_open: false,
            help_open: false,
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
            models_dirty: false,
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

        let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(FramebufSurface::headless(win_w, win_h))
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let _ = app.set_theme(studio_theme());
        app.with_default_systems();
        app.with_widget(stage_dot_grid_view::view());
        app.with_widget(stage_bezel_view::view());
        app.with_widget(guest_viewport_view::view());
        app.with_widget(studio_button_view::view());
        app.add_resource(StudioHoverTracker(Rc::clone(&shared)));
        app.add_system(studio_hover_sync_system::system());
        app.add_plugin(PreviewHostPlugin {
            state: Rc::clone(&shared),
            hud_slot: Rc::clone(&hud_slot),
        });

        let initial_hud = shared.borrow().build_hud_model();
        let hud = app.add_model(initial_hud).finish();
        *hud_slot.borrow_mut() = Some(hud.clone());
        let models = app.add_model(ModelInspectorHud::default()).finish();
        let root = app.spawn_root().id();
        app.compose(
            root,
            preview_host_ui(hud.clone(), models, Rc::clone(&shared)),
        );
        app.step();

        // Sweep pointer across 9 positions over the guest canvas (catches eyedropper/OOB bugs).
        for &(px, py) in &[
            (10, 10),
            (400, 260),
            (380, 240),
            (420, 280),
            (620, 64),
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

        // Click, type, and Escape-blur (verifies FONT TextInput presents in the exact same step).
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(620),
            y: Fixed::from_int(64),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            x: Fixed::from_int(620),
            y: Fixed::from_int(64),
        });
        app.step();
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

        // Drag pan + native trackpad 2D pan (`Wheel`) + trackpad two-finger pinch (`Pinch`).
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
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
            x: Fixed::from_int(440),
            y: Fixed::from_int(290),
        });
        app.send_input(InputEvent::Wheel {
            dx: Fixed::from_int(-24),
            dy: Fixed::from_int(36),
            x: Fixed::from_int(400),
            y: Fixed::from_int(260),
        });
        app.send_input(InputEvent::Pinch {
            delta: Fixed::from_f32(0.35),
            x: Fixed::from_int(400),
            y: Fixed::from_int(260),
        });
        app.send_input(InputEvent::Pinch {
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
        std::fs::write(
            &font_mirx,
            include_bytes!("../../../src/gallery/demos/assets/ui_geist.mirx"),
        )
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
        doc.push_image_ref(mirx::image::ImageRef::open(&i4_payload).expect("open i4"))
            .expect("push i4");
        doc.push_image_ref(mirx::image::ImageRef::open(&rgba_payload).expect("open rgba"))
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
        let (gw, gh) = session.logical_size();
        let (w, h, rgba) = session.guest_rgba_pixels();
        let initial_frame = GuestFrameBuffer::from_rgba(w, h, rgba);
        let win_w = 1300u16;
        let win_h = 850u16;
        let chrome_w = (super::super::hud::MODELS_PANEL_WIDTH + 1) as u16;
        let chrome_h = (HUD_HEIGHT + super::super::hud::INSPECTOR_HEIGHT) as u16;
        let stage_phys_area = u64::from(win_w - chrome_w) * u64::from(win_h - chrome_h);

        let shared = Rc::new(RefCell::new(SharedHostState {
            session,
            frame: initial_frame,
            guest_rect: Rect::new(0, 0, gw, gh),
            stage_size: (win_w - chrome_w, win_h - chrome_h),
            scale: 2,
            hud_visible: true,
            diag_expanded: false,
            inspector_open: true,
            models_open: true,
            help_open: false,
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
            models_dirty: true,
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

        let flushed = Rc::new(RefCell::new(Vec::<mirui::types::PhysicalRect>::new()));
        let flushed_cb = Rc::clone(&flushed);
        let surface = FramebufSurface::new(win_w, win_h, move |_, rect| {
            flushed_cb.borrow_mut().push(rect);
        });
        let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(surface)
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let _ = app.set_theme(studio_theme());
        app.with_default_systems();
        app.with_widget(stage_dot_grid_view::view());
        app.with_widget(stage_bezel_view::view());
        app.with_widget(guest_viewport_view::view());
        app.with_widget(studio_button_view::view());
        app.add_resource(StudioHoverTracker(Rc::clone(&shared)));
        app.add_system(studio_hover_sync_system::system());
        app.add_plugin(PreviewHostPlugin {
            state: Rc::clone(&shared),
            hud_slot: Rc::clone(&hud_slot),
        });

        let initial_hud = shared.borrow().build_hud_model();
        let mut hud = app.add_model(initial_hud).finish();
        *hud_slot.borrow_mut() = Some(hud.clone());
        let mut models = app.add_model(ModelInspectorHud::default()).finish();
        shared.borrow_mut().sync_models_if_needed(&mut models, true);
        let root = app.spawn_root().id();
        app.compose(
            root,
            preview_host_ui(hud.clone(), models, Rc::clone(&shared)),
        );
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
        doc.push_image_ref(mirx::image::ImageRef::open(&payload).expect("open i4"))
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

        let shared = Rc::new(RefCell::new(SharedHostState {
            session,
            frame: initial_frame,
            guest_rect: Rect::new(0, 0, win_w, stage_h),
            stage_size: (win_w, stage_h),
            scale: 1,
            hud_visible: true,
            diag_expanded: false,
            inspector_open: false,
            models_open: false,
            help_open: false,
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
            models_dirty: false,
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

        let flushed = Rc::new(RefCell::new(Vec::<mirui::types::PhysicalRect>::new()));
        let flushed_cb = Rc::clone(&flushed);
        let surface = FramebufSurface::new(win_w, win_h, move |_, rect| {
            flushed_cb.borrow_mut().push(rect);
        });
        let hud_slot: Rc<RefCell<Option<PreviewHudHandle>>> = Rc::new(RefCell::new(None));
        let fonts = build_preview_font_manager(&[]).expect("fonts");
        let mut app = App::builder(surface)
            .with_fonts(fonts)
            .with_config(AppConfig::default())
            .build();
        let _ = app.set_theme(studio_theme());
        app.with_default_systems();
        app.with_widget(stage_dot_grid_view::view());
        app.with_widget(stage_bezel_view::view());
        app.with_widget(guest_viewport_view::view());
        app.with_widget(studio_button_view::view());
        app.add_resource(StudioHoverTracker(Rc::clone(&shared)));
        app.add_system(studio_hover_sync_system::system());
        app.add_plugin(PreviewHostPlugin {
            state: Rc::clone(&shared),
            hud_slot: Rc::clone(&hud_slot),
        });

        let initial_hud = shared.borrow().build_hud_model();
        let hud = app.add_model(initial_hud).finish();
        *hud_slot.borrow_mut() = Some(hud.clone());
        let models = app.add_model(ModelInspectorHud::default()).finish();
        let root = app.spawn_root().id();
        app.compose(root, preview_host_ui(hud, models, Rc::clone(&shared)));
        app.step();

        // 1. Drag pan across checkerboard (must dirty only sprite halo union, not full stage).
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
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
}
