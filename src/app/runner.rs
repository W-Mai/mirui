#[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
use super::web_runner;
use super::{App, frame_rate};
use crate::ecs::{FrameOperation, FramePhase, TimingOutcome};
use crate::input::event::gesture::GestureSystem;
use crate::render::RenderError;
use crate::render::factory::{RendererFactory, SwRendererFactory};
use crate::surface::{InputEvent, Surface};

/// Result of one host-driven application step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOutcome {
    /// No frame was submitted, including while suspended.
    Idle,
    /// The renderer and surface accepted one frame.
    Presented,
    /// A quit request was serviced instead of drawing.
    Quit,
}

impl<B: Surface, F: RendererFactory<B>> App<B, F> {
    /// Poll one event
    pub fn poll_event(&mut self) -> Option<InputEvent> {
        self.sync_platform_input();
        self.backend.poll_event()
    }

    pub(super) fn sync_platform_input(&mut self) -> bool {
        let has_text = crate::ui::text_input::has_active_or_possible(&self.world);
        let has_clipboard = crate::ui::clipboard::has_pending_requests(&self.world);
        if !has_text && !has_clipboard {
            self.backend.set_text_input(None);
            return false;
        }
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        let state = if has_text {
            let unavailable = self.text_input_unavailable();
            crate::ui::text_input::native_state(&mut self.world, unavailable)
        } else {
            None
        };
        self.backend.set_text_input(state);
        if !has_clipboard {
            return false;
        }
        let mut completed_clipboard = false;
        let limit = crate::input::event::runtime::delivery_limits(&self.world)
            .commands
            .map_or(0, |capacity| capacity.record_count());
        for _ in 0..limit {
            use crate::ui::clipboard::ClipboardRequest;
            let Some(request) = crate::ui::clipboard::take_request(&mut self.world) else {
                break;
            };
            let dispatch = match request {
                ClipboardRequest::Write(request) => self.backend.write_clipboard(request),
                ClipboardRequest::Read(request) => self.backend.read_clipboard(request),
                #[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
                ClipboardRequest::DeferredRead(request, source) => source(request),
            };
            match dispatch {
                crate::ui::clipboard::ClipboardDispatch::Complete(response) => {
                    crate::ui::clipboard::complete(&mut self.world, &response);
                    completed_clipboard = true;
                }
                crate::ui::clipboard::ClipboardDispatch::Pending => break,
            }
        }
        completed_clipboard
    }

    /// Run input, systems, and demand-driven drawing until quit. Transient backends redraw the full frame whenever drawing is needed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run(&mut self) {
        self.ensure_started();
        if let Err(error) = self.render() {
            crate::warn!(target: "mirui::app", "frame render failed: {:?}", error);
        }
        loop {
            if self.tick() {
                return;
            }
        }
    }

    #[cfg(any(test, all(target_arch = "wasm32", feature = "web-canvas")))]
    pub(super) fn dispatch_pending_input(&mut self) -> bool {
        self.dispatch_pending_input_inner().0
    }

    fn dispatch_pending_input_inner(&mut self) -> (bool, bool) {
        if self.quitting {
            return (true, false);
        }
        self.ensure_started();
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        if let Err(error) = self.prepare_text_layout() {
            crate::warn!(target: "mirui::app", "input layout preparation failed: {:?}", error);
        }
        self.sync_surface_geometry(self.backend.viewport());
        if self.is_suspended() {
            // Fan-out plugin on_event while suspended so lifecycle plugins and
            // wake_on_input can restore PowerLevel::Active cleanly.
            // Widget dispatch is skipped while suspended.
            loop {
                let event = self.poll_event();
                self.sync_surface_geometry(self.backend.viewport());
                match event {
                    Some(InputEvent::Quit) => {
                        self.finish_quit();
                        return (true, false);
                    }
                    Some(InputEvent::Clipboard(response)) => {
                        crate::ui::clipboard::complete(&mut self.world, &response);
                        self.flush_event_notifications();
                        self.apply_suspend_request();
                        if self.take_exit_request() {
                            self.finish_quit();
                            return (true, false);
                        }
                    }
                    Some(event) => {
                        let absorbed = self.handle_power_on_user_input(&event);
                        let consumed = if absorbed {
                            false
                        } else {
                            self.notify_raw_input(&event)
                        };
                        self.apply_suspend_request();
                        self.flush_event_notifications();
                        self.apply_suspend_request();
                        if self.take_exit_request() {
                            self.finish_quit();
                            return (true, false);
                        }
                        if !self.is_suspended() {
                            if !absorbed && !consumed && event.is_user_input() {
                                let info = self.backend.display_info();
                                let (lw, lh) = (info.width, info.height);
                                let now_ms = (self.clock_ns() / 1_000_000) as u32;
                                self.prune_dead_layers();
                                let render_root = self.render_root();
                                crate::input::event::deliver_input(
                                    &mut self.world,
                                    render_root,
                                    &event,
                                    now_ms,
                                    lw,
                                    lh,
                                );
                                self.dispatch_gestures();
                                self.flush_event_notifications();
                                self.backend.service_user_gesture();
                                self.apply_suspend_request();
                            }
                            break;
                        }
                    }
                    None => break,
                }
            }
            self.apply_suspend_request();
            self.evaluate_power_policy();
            self.flush_event_notifications();
            self.apply_suspend_request();
            if self.take_exit_request() {
                self.finish_quit();
                return (true, false);
            }
            if self.is_suspended() {
                return (false, false);
            }
        }
        let mut quit = false;
        let mut had_events = false;
        let mut flushed_clean = false;

        {
            crate::trace_span!("frame.input");
            self.sync_platform_input();
            loop {
                let event = self.backend.poll_event();
                let Some(event) = event else {
                    self.sync_surface_geometry(self.backend.viewport());
                    break;
                };
                had_events = true;
                if self.handle_polled_event(event) {
                    quit = true;
                    break;
                }
            }
            let has_gestures = self
                .world
                .resource::<GestureSystem>()
                .is_some_and(|system| !system.events.buffer.is_empty());
            if had_events || has_gestures {
                self.dispatch_gestures();
                self.flush_event_notifications();
                self.backend.service_user_gesture();
            }

            if quit || self.take_exit_request() {
                self.finish_quit();
                return (true, false);
            }
            if had_events || has_gestures {
                let changed = self.apply_suspend_request();
                let clipboard_completed = self.sync_platform_input();
                if self.take_exit_request() {
                    self.finish_quit();
                    return (true, false);
                }
                flushed_clean = !changed && !clipboard_completed;
            }
        }
        (false, flushed_clean)
    }

    #[cold]
    #[inline(never)]
    fn handle_polled_event(&mut self, event: InputEvent) -> bool {
        self.sync_surface_geometry(self.backend.viewport());
        match event {
            InputEvent::Quit => return true,
            InputEvent::Clipboard(response) => {
                crate::ui::clipboard::complete(&mut self.world, &response);
                self.flush_event_notifications();
                self.apply_suspend_request();
            }
            event => {
                // Simulation owns interactive input, not host lifecycle requests.
                let sim_running = self
                    .world
                    .resource::<crate::input::event::sim::SimTimeline>()
                    .is_some_and(|t| t.is_running());
                if sim_running && event.is_user_input() {
                    return false;
                }
                let absorbed = self.handle_power_on_user_input(&event);
                let consumed = if absorbed {
                    false
                } else {
                    self.notify_raw_input(&event)
                };
                let has_pending_transition = self
                    .world
                    .resource::<crate::app::lifecycle::SuspendRequest>()
                    .is_some()
                    || self
                        .world
                        .resource::<crate::app::power::PendingPowerLevel>()
                        .is_some();
                if !event.is_user_input() && has_pending_transition {
                    self.apply_suspend_request();
                } else if !absorbed && (!consumed || !event.is_user_input()) && !self.is_suspended()
                {
                    let info = self.backend.display_info();
                    let (lw, lh) = (info.width, info.height);
                    let now_ms = (self.clock_ns() / 1_000_000) as u32;
                    self.prune_dead_layers();
                    let render_root = self.render_root();
                    crate::input::event::deliver_input(
                        &mut self.world,
                        render_root,
                        &event,
                        now_ms,
                        lw,
                        lh,
                    );
                    if event.is_user_input() {
                        self.backend.service_user_gesture();
                    }
                }
                self.flush_event_notifications();
                self.apply_suspend_request();
            }
        }
        self.sync_platform_input();
        false
    }

    /// Advance one frame without sleeping for frame pacing or suspension.
    ///
    /// Returns `true` on `Quit` (after `on_quit` hooks). Host-driven loops
    /// call `step` so mirui never blocks the caller thread.
    pub fn step(&mut self) -> bool {
        matches!(self.try_step(), Ok(StepOutcome::Quit))
    }

    /// Advance one unpaced step and report the result of its draw. A failed
    /// draw still runs end-of-frame maintenance. Use [`Self::request_redraw`]
    /// before stepping to force a full repaint in the same frame.
    pub fn try_step(&mut self) -> Result<StepOutcome, RenderError> {
        self.step_inner(false)
    }

    fn step_inner(&mut self, pace: bool) -> Result<StepOutcome, RenderError> {
        let outcome = self.with_timing(FrameOperation::Tick, |app| {
            let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut app.world);
            if app.update_tick_inner() {
                return Ok(StepOutcome::Quit);
            }
            let result = if app.is_suspended() {
                Ok(StepOutcome::Idle)
            } else {
                app.draw_tick_inner(true)
            };
            let flush_maintenance = app.is_suspended() || !matches!(result, Ok(StepOutcome::Idle));
            app.maintain_tick_inner(flush_maintenance);
            result
        });
        if !matches!(outcome, Ok(StepOutcome::Quit)) {
            frame_rate::complete(&mut self.world, pace);
        }
        outcome
    }

    /// Advance the application's manual [`MonoClock`][crate::ecs::MonoClock] by `delta_ns`
    /// nanoseconds without executing a step (pair with [`Self::try_step`] / [`Self::step`]
    /// in real-time host loops).
    ///
    /// If no `MonoClock` resource is installed, inserts `MonoClock::manual(0)` first.
    pub fn advance_clock_ns(&mut self, delta_ns: u64) -> &mut Self {
        if self.world.resource::<crate::ecs::MonoClock>().is_none() {
            self.world.insert_resource(crate::ecs::MonoClock::manual(0));
        }
        if let Some(clock) = self.world.resource_mut::<crate::ecs::MonoClock>() {
            clock.advance_ns(delta_ns);
        }
        self
    }

    /// Advance the application's manual [`MonoClock`][crate::ecs::MonoClock] by `ms`
    /// milliseconds in 16 ms frame steps, executing [`Self::step`] on each slice.
    ///
    /// If no `MonoClock` resource is installed, inserts `MonoClock::manual(0)` first.
    /// Passing `0` executes a single frame step without advancing the clock.
    pub fn advance_ms(&mut self, ms: u32) -> &mut Self {
        const FRAME_MS: u32 = 16;
        if self.world.resource::<crate::ecs::MonoClock>().is_none() {
            self.world.insert_resource(crate::ecs::MonoClock::manual(0));
        }
        if ms == 0 {
            self.step();
            return self;
        }
        let mut remaining = ms;
        while remaining > 0 {
            let slice = remaining.min(FRAME_MS);
            if let Some(clock) = self.world.resource_mut::<crate::ecs::MonoClock>() {
                clock.advance_ms(slice);
            }
            remaining -= slice;
            if self.step() {
                break;
            }
        }
        self
    }

    /// Deliver one synthetic [`InputEvent`] directly through the normal app input pipeline.
    pub fn send_input(&mut self, event: InputEvent) -> &mut Self {
        if self.quitting {
            return self;
        }
        self.ensure_started();
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        if let Err(error) = self.prepare_text_layout() {
            crate::warn!(target: "mirui::app", "input layout preparation failed: {:?}", error);
        }
        self.sync_surface_geometry(self.backend.viewport());
        match event {
            InputEvent::Quit => {
                self.finish_quit();
                return self;
            }
            InputEvent::Clipboard(response) => {
                crate::ui::clipboard::complete(&mut self.world, &response);
                self.flush_event_notifications();
                self.apply_suspend_request();
            }
            event => {
                let absorbed = self.handle_power_on_user_input(&event);
                let consumed = if absorbed {
                    false
                } else {
                    self.notify_raw_input(&event)
                };
                let has_pending_transition = self
                    .world
                    .resource::<crate::app::lifecycle::SuspendRequest>()
                    .is_some()
                    || self
                        .world
                        .resource::<crate::app::power::PendingPowerLevel>()
                        .is_some();
                if !event.is_user_input() && has_pending_transition {
                    self.apply_suspend_request();
                } else if !absorbed && (!consumed || !event.is_user_input()) && !self.is_suspended()
                {
                    let info = self.backend.display_info();
                    let (lw, lh) = (info.width, info.height);
                    let now_ms = (self.clock_ns() / 1_000_000) as u32;
                    self.prune_dead_layers();
                    let render_root = self.render_root();
                    crate::input::event::deliver_input(
                        &mut self.world,
                        render_root,
                        &event,
                        now_ms,
                        lw,
                        lh,
                    );
                }
                self.dispatch_gestures();
                self.flush_event_notifications();
                if event.is_user_input() {
                    self.backend.service_user_gesture();
                }
                self.apply_suspend_request();
            }
        }
        self.sync_platform_input();
        if self.take_exit_request() {
            self.finish_quit();
        }
        self
    }

    /// Install a [`SimTimeline`][crate::input::event::sim::SimTimeline] and step the manual
    /// clock until the timeline completes (or a bounded frame cap is reached for looping/unresolved timelines).
    pub fn run_timeline(&mut self, timeline: crate::input::event::sim::SimTimeline) -> &mut Self {
        const FRAME_MS: u32 = 16;
        if self.world.resource::<crate::ecs::MonoClock>().is_none() {
            self.world.insert_resource(crate::ecs::MonoClock::manual(0));
        }
        if !self.sim_timeline_registered {
            self.add_system(crate::input::event::sim::sim_timeline_system::system());
            self.sim_timeline_registered = true;
        }
        let max_frames = (timeline.total_ms / FRAME_MS).saturating_add(256).max(512);
        self.world.insert_resource(timeline);
        // Ensure layout rects are ready before stepping timeline actions.
        if self.step() {
            return self;
        }
        for _ in 0..max_frames {
            let running = self
                .world
                .resource::<crate::input::event::sim::SimTimeline>()
                .is_some_and(crate::input::event::sim::SimTimeline::is_running);
            if !running {
                break;
            }
            if let Some(clock) = self.world.resource_mut::<crate::ecs::MonoClock>() {
                clock.advance_ms(FRAME_MS);
            }
            if self.step() {
                break;
            }
        }
        // Final settle frame so reactive/layout changes from the last action render.
        self.step();
        self
    }

    /// One frame. Returns `true` on `Quit` (after `on_quit` hooks).
    pub fn tick(&mut self) -> bool {
        if matches!(self.step_inner(true), Ok(StepOutcome::Quit)) {
            return true;
        }
        #[cfg(feature = "std")]
        if self.is_suspended() {
            std::thread::sleep(core::time::Duration::from_millis(50));
        }
        false
    }

    /// Process input, systems and maintenance without drawing or pacing.
    /// Returns true on quit. Hosts can settle a reload this way before
    /// presenting the finished tree with [`Self::render_dirty`].
    pub fn update_tick(&mut self) -> bool {
        let quit = self.with_timing(FrameOperation::Update, |app| {
            let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut app.world);
            if app.update_tick_inner() {
                return true;
            }
            app.maintain_tick_inner(false);
            false
        });
        if !quit {
            frame_rate::complete(&mut self.world, false);
        }
        quit
    }

    #[inline(never)]
    fn update_tick_inner(&mut self) -> bool {
        let frame_start = self.timing_clock_ns();
        self.prune_dead_layers();
        let (quit, flushed_clean) = self.dispatch_pending_input_inner();
        if quit {
            self.record_phase(FramePhase::Input, frame_start, self.timing_clock_ns());
            return true;
        }

        if self.is_suspended() {
            self.record_phase(FramePhase::Input, frame_start, self.timing_clock_ns());
            return false;
        }
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        let now_ms = (self.clock_ns() / 1_000_000) as u32;
        if let Some(gs) = self.world.resource_mut::<GestureSystem>()
            && let Some(ops) = gs.recognizer.extended_ops()
        {
            (ops.check_long_press)(&mut gs.recognizer, now_ms, &mut gs.events);
        }
        let mut dispatched_long_press = false;
        if self
            .world
            .resource::<GestureSystem>()
            .is_some_and(|system| !system.events.buffer.is_empty())
        {
            self.dispatch_gestures();
            dispatched_long_press = true;
        }
        if !flushed_clean || dispatched_long_press {
            self.flush_event_notifications();
        }
        let state_changed = self.apply_suspend_request() | self.evaluate_power_policy();
        if state_changed {
            self.flush_event_notifications();
        }
        if self.take_exit_request() {
            self.finish_quit();
            self.record_phase(FramePhase::Input, frame_start, self.timing_clock_ns());
            return true;
        }
        if self.is_suspended() {
            self.record_phase(FramePhase::Input, frame_start, self.timing_clock_ns());
            return false;
        }

        let input_end = self.timing_clock_ns();

        for plugin in &mut self.plugins {
            plugin.on_tick(&mut self.world);
        }

        self.prune_dead_layers();
        self.install_view_systems();
        self.defaults
            .install_animations(&self.world, &mut self.systems);
        let mut systems_failed = false;
        {
            crate::trace_span!("frame.systems");
            if let Err(error) = self.systems.run_all(&mut self.world) {
                systems_failed = true;
                crate::warn!(target: "mirui::app", "scheduled system failed: {:?}", error);
            }
        }
        self.snapshot_system_perf();
        self.sync_cursor();
        self.sync_window_theme();
        self.flush_event_notifications();
        self.apply_suspend_request();
        if let Some(keyboard) = self
            .world
            .resource_mut::<crate::input::event::KeyboardState>()
        {
            keyboard.clear_frame_edges();
        }
        if self.take_exit_request() {
            self.finish_quit();
            let systems_end = self.timing_clock_ns();
            self.record_phase(FramePhase::Input, frame_start, input_end);
            self.record_phase(FramePhase::Systems, input_end, systems_end);
            self.timing_outcome(TimingOutcome::Completed);
            return true;
        }
        let systems_end = self.timing_clock_ns();

        self.record_phase(FramePhase::Input, frame_start, input_end);
        self.record_phase(FramePhase::Systems, input_end, systems_end);
        self.timing_outcome(if systems_failed {
            TimingOutcome::Failed
        } else {
            TimingOutcome::Completed
        });
        false
    }

    #[cfg(any(
        test,
        all(feature = "wgpu", any(target_os = "android", target_os = "ios"))
    ))]
    pub(crate) fn draw_tick(&mut self) {
        self.with_timing(FrameOperation::Draw, |app| {
            let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut app.world);
            let result = app.draw_tick_inner(false);
            app.maintain_tick_inner(!matches!(result, Ok(StepOutcome::Idle)));
        });
    }

    fn draw_tick_inner(&mut self, already_flushed: bool) -> Result<StepOutcome, RenderError> {
        match self.render_pending_with_flush(already_flushed) {
            Ok(true) => Ok(StepOutcome::Presented),
            Ok(false) => Ok(StepOutcome::Idle),
            Err(error) => {
                if !matches!(
                    error,
                    RenderError::SurfaceUnavailable | RenderError::ResourcePending
                ) {
                    crate::warn!(target: "mirui::app", "dirty frame render failed: {:?}", error);
                }
                Err(error)
            }
        }
    }

    fn sync_cursor(&mut self) {
        if let Some(resolved) = self
            .world
            .resource_mut::<crate::ui::cursor::ResolvedCursor>()
            && resolved.current != resolved.applied
        {
            let next = resolved.current;
            resolved.applied = next;
            self.backend.set_cursor(next);
        }
    }

    pub(super) fn sync_window_theme(&mut self) {
        if let Some(desired) = crate::ui::theme::take_pending_window_theme(&mut self.world) {
            self.backend.set_window_theme(desired);
        }
    }

    fn maintain_tick_inner(&mut self, flush_notifications: bool) {
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(&mut self.world);
        if flush_notifications {
            self.flush_event_notifications();
        }
        if let Err(error) = self.backend.frame_end()
            && error != crate::render::RenderError::SurfaceUnavailable
        {
            self.timing_outcome(TimingOutcome::Failed);
            crate::warn!(target: "mirui::app", "surface maintenance failed: {:?}", error);
        }

        self.apply_suspend_request();
    }

    /// Remaining nanoseconds until a pending background UI wakeup (such as a
    /// delayed hover [`crate::ui::widgets::Tooltip`]) needs the next step even
    /// while the app is otherwise idle.
    ///
    /// Event-driven hosts (`SoftbufferHost`, `WgpuHost`, or custom `winit`
    /// loops) should use this to schedule `ControlFlow::WaitUntil` instead of
    /// sleeping indefinitely on `ControlFlow::Wait`.
    pub fn idle_wait_ns(&self) -> Option<u64> {
        if self.is_suspended() || self.quitting {
            return None;
        }
        crate::ui::widgets::tooltip::pending_delay_wait_ns(&self.world)
    }

    #[cfg(any(test, feature = "softbuffer", feature = "wgpu"))]
    pub(crate) fn tick_wait_ns(&self) -> Option<u64> {
        match (frame_rate::remaining(&self.world), self.idle_wait_ns()) {
            (Some(frame_wait), Some(wake_wait)) => Some(frame_wait.min(wake_wait)),
            (Some(frame_wait), None) => Some(frame_wait),
            (None, _) => None,
        }
    }

    fn snapshot_system_perf(&mut self) {
        // PerfReportPlugin::build is the opt-in path for this resource.
        if self
            .world
            .resource::<crate::app::plugins::perf_report::SystemPerfSnapshot>()
            .is_none()
        {
            return;
        }

        let want_reset = self
            .world
            .resource::<crate::app::plugins::perf_report::PerfResetFlag>()
            .map(|f| f.0)
            .unwrap_or(false);
        if want_reset {
            self.systems.reset_perf();
            self.world
                .insert_resource(crate::app::plugins::perf_report::PerfResetFlag(false));
        }

        let snap = self
            .world
            .resource_mut::<crate::app::plugins::perf_report::SystemPerfSnapshot>()
            .expect("checked above");
        snap.entries.clear();
        for s in self.systems.iter() {
            let avg = if s.call_count == 0 {
                0
            } else {
                (s.total_us / s.call_count as u64) as u32
            };
            snap.entries
                .push(crate::app::plugins::perf_report::SystemStat {
                    name: s.name,
                    priority: s.priority(),
                    last_us: s.last_us,
                    avg_us: avg,
                    call_count: s.call_count,
                });
        }
    }

    /// Consume into a [`Runner`].
    pub fn into_runner(self) -> Runner<B, F> {
        Runner { app: self }
    }
}

/// Owns an [`App`] and drives [`tick`][App::tick] from a non-blocking
/// loop. Native: `Runner::run_blocking`. Wasm: `Runner::start_animation_frame`.
pub struct Runner<B: Surface, F: RendererFactory<B> = SwRendererFactory> {
    app: App<B, F>,
}

impl<B: Surface, F: RendererFactory<B>> Runner<B, F> {
    /// Drive the owned [`App`] until quit, then drop it cleanly and return.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run_blocking(mut self) {
        self.app.ensure_started();
        if let Err(error) = self.app.render() {
            crate::warn!(target: "mirui::app", "frame render failed: {:?}", error);
        }
        loop {
            if self.app.tick() {
                break;
            }
        }
    }

    /// Drive `App::tick` from `requestAnimationFrame` and return so the
    /// wasm-bindgen `start` function can yield to the browser.
    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    pub fn start_animation_frame(self)
    where
        B: 'static,
        F: 'static,
    {
        use alloc::rc::Rc;
        use core::cell::RefCell;
        Self::drive_animation_frame(Rc::new(RefCell::new(Some(self.app))));
    }

    /// Drive a shared, swappable `App` from `requestAnimationFrame`. The
    /// cell may hold `None` while a host swaps the `App` (e.g. the web
    /// gallery rebuilding for a new demo); those frames are skipped and
    /// the loop keeps rescheduling. Browser input is also delivered during DOM event bubbling; scheduled systems and rendering remain on animation frames.
    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    pub fn drive_animation_frame(app: alloc::rc::Rc<core::cell::RefCell<Option<App<B, F>>>>)
    where
        B: 'static,
        F: 'static,
    {
        use alloc::rc::Rc;
        use core::cell::RefCell;
        use wasm_bindgen::JsCast;
        use wasm_bindgen::closure::Closure;

        type FrameCallback = Closure<dyn FnMut()>;
        let holder: Rc<RefCell<Option<FrameCallback>>> = Rc::new(RefCell::new(None));
        let holder_inner = holder.clone();
        let mut input = Some(web_runner::InputBoundary::new(&app));

        *holder.borrow_mut() = Some(Closure::<dyn FnMut()>::new(move || {
            if let Some(app) = app.borrow_mut().as_mut() {
                if app.quitting {
                    input.take();
                    return;
                }
                if !frame_rate::should_skip_frame(&mut app.world) && app.tick() {
                    input.take();
                    return;
                }
            }
            let window = web_sys::window().expect("no global `window`");
            window
                .request_animation_frame(
                    holder_inner
                        .borrow()
                        .as_ref()
                        .expect("RAF closure")
                        .as_ref()
                        .unchecked_ref(),
                )
                .expect("requestAnimationFrame");
        }));

        let window = web_sys::window().expect("no global `window`");
        window
            .request_animation_frame(
                holder
                    .borrow()
                    .as_ref()
                    .expect("RAF closure")
                    .as_ref()
                    .unchecked_ref(),
            )
            .expect("requestAnimationFrame");
    }

    #[cfg(all(target_arch = "wasm32", not(feature = "web-canvas")))]
    pub fn start_animation_frame(self) -> ! {
        let _ = self.app;
        unimplemented!("Runner::start_animation_frame requires the `web-canvas` feature on wasm32");
    }
}
