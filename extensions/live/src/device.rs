//! Device-side `#![no_std]` + `alloc` runtime host for `mirui` & `mirvm`.
//!
//! Composes four independent domain services (`session`, `transfer`, `appearance`,
//! `mirror`) plus user-supplied [`DeviceHandler`] extensions over any [`LiveLink`].

mod appearance;
mod capabilities;
pub mod channel;
mod logs;
mod mirror;
mod session;
mod transfer;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use mirui::app::{App, RendererFactory};
use mirui::core::resource::SharedBytes;
use mirui::ecs::MonoClock;
use mirui::surface::Surface;
use mirui::ui::theme::Theme;
use mirvm::{ModuleId, NativeProfile, VmRuntime};

pub use channel::{DeviceHandler, DeviceTx};

use appearance::AppearanceService;
use mirror::MirrorService;
use session::SessionService;
use transfer::TransferService;

use crate::wire::{
    DEFAULT_MAX_CHUNK, DEFAULT_MAX_FRAME, DevicePointer, DeviceShell, LiveLink, ModuleBegin,
    ModuleCommit, ModuleDeltaBegin, PinModule, PointerEventKind, StatusCode, WireMessage,
    WireReader, XrayState, decode_header,
};

/// Generic non-volatile storage backend for pinning the active `.mirx` module
/// so any `mirui-live` device can boot standalone without a connected host.
pub trait ModulePinStore {
    /// Persist `mirx_bytes` as the standalone boot module.
    fn save_pinned(&mut self, mirx_bytes: &[u8]) -> Result<(), StatusCode>;
    /// Clear any previously pinned boot module.
    fn clear_pinned(&mut self) -> Result<(), StatusCode>;
    /// Load the previously pinned boot module, or `Ok(None)` when empty.
    fn load_pinned(&mut self) -> Result<Option<Vec<u8>>, StatusCode> {
        Ok(None)
    }
}

/// Policy controlling unsolicited device-to-host `ModelDelta` updates.
///
/// Explicit `QueryModels` requests from the host are always served regardless of mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelSyncMode {
    /// Never push unsolicited `ModelDelta` frames.
    Disabled,
    /// Push changed mirrorable model fields every `interval_ms` milliseconds.
    Periodic(u32),
    /// Push changed mirrorable model fields at `interval_ms` only while within
    /// `window_ms` of local device input ([`LiveHost::notify_local_input`] or
    /// [`LiveHost::notify_device_pointer`]).
    OnInput { interval_ms: u32, window_ms: u32 },
}

/// ECS resource holding the latest X-Ray overlay state pushed by the host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveXray(pub XrayState);

/// Resource limits and timing budgets for [`LiveHost`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveLimits {
    /// Maximum encoded size of one incoming module.
    pub max_module_bytes: usize,
    /// Free heap requested in addition to the payload at transfer admission,
    /// when a heap probe is installed. Verification and reload can use this space.
    pub min_free_heap_reserve: usize,
    pub max_chunk_bytes: u16,
    pub window_size: u8,
    pub transfer_timeout_ms: u32,
    pub telemetry_interval_ms: u32,
    pub model_sync: ModelSyncMode,
    pub max_frames_per_poll: u16,
    pub frame_interval_ns: u64,
}

impl LiveLimits {
    /// Conservative limits tuned for 256 KB SRAM MCUs (e.g. ESP32-C3).
    pub const fn mcu_256k() -> Self {
        Self {
            max_module_bytes: 64 * 1024,
            min_free_heap_reserve: 24 * 1024,
            max_chunk_bytes: DEFAULT_MAX_CHUNK as u16,
            window_size: 4,
            transfer_timeout_ms: 2500,
            telemetry_interval_ms: 500,
            model_sync: ModelSyncMode::OnInput {
                interval_ms: 120,
                window_ms: 800,
            },
            max_frames_per_poll: 32,
            frame_interval_ns: 16_000_000,
        }
    }

    /// Generous limits for Linux/macOS/Windows/PSRAM devices.
    pub const fn desktop() -> Self {
        Self {
            max_module_bytes: 256 * 1024,
            min_free_heap_reserve: 0,
            max_chunk_bytes: DEFAULT_MAX_CHUNK as u16,
            window_size: 8,
            transfer_timeout_ms: 4000,
            telemetry_interval_ms: 500,
            model_sync: ModelSyncMode::OnInput {
                interval_ms: 150,
                window_ms: 800,
            },
            max_frames_per_poll: 64,
            frame_interval_ns: 16_000_000,
        }
    }
}

impl Default for LiveLimits {
    fn default() -> Self {
        Self::mcu_256k()
    }
}

/// Summary returned by [`LiveHost::poll`] and [`LiveHost::tick`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LivePollReport {
    pub frames_handled: u16,
    pub force_full_render: bool,
    pub transfer_active: bool,
    pub model_deltas_sent: u16,
    /// The last step of this poll, including a forced activation or recovery frame.
    pub step: Option<Result<mirui::app::StepOutcome, mirui::render::RenderError>>,
}

/// A dedicated preview that can release component pools and render caches.
///
/// Ordinary edits reuse the app. On a validated project or module change,
/// Live rebuilds the app when it can checkpoint the active model. Fields
/// tied to the VM keep their original World available for rollback. Under
/// memory pressure Live can also reclaim the app during reception.
///
/// The last image stays on the display until the next frame. A failed upload
/// remounts the previous package. Rebuilding preserves compatible scalar
/// model fields, but resets UI-local state and other World resources.
pub struct LivePreview<B: Surface, F, Build> {
    app: Option<App<B, F>>,
    build: Build,
}

impl<B: Surface, F: RendererFactory<B>, Build> LivePreview<B, F, Build> {
    /// `build` attaches Live to a fresh app on the same surface without drawing a splash.
    pub fn new(app: App<B, F>, build: Build) -> Self {
        Self {
            app: Some(app),
            build,
        }
    }

    /// Access the currently installed preview app between device frames.
    pub fn app_mut(&mut self) -> &mut App<B, F> {
        self.app
            .as_mut()
            .expect("preview is only vacant during rebuild")
    }

    // Keep app construction off the stack during VM calls and rendering.
    // A large receive allocation, when needed, must fit before the new
    // World's smaller allocations can fragment the heap.
    #[inline(never)]
    fn rebuild<L: LiveLink, T>(
        &mut self,
        host: &mut LiveHost<L>,
        between: impl FnOnce(&mut LiveHost<L>) -> T,
    ) -> T
    where
        Build: FnMut(&mut LiveHost<L>, B) -> App<B, F>,
    {
        let theme = self.app_mut().world.remove_resource::<Theme>();
        let locale = self
            .app_mut()
            .world
            .resource::<mirui::core::i18n::I18n>()
            .map(|i| i.locale());
        let backend = self.app.take().expect("mounted preview").backend;
        let result = between(host);
        let mut app = (self.build)(host, backend);
        if let Some(theme) = theme {
            app.with_theme(theme);
        }
        if let Some(locale) = locale {
            app.set_locale(locale);
        }
        host.session.apply_debug_power_policy(&mut app);
        self.app = Some(app);
        result
    }

    /// Run a device frame, keeping the current app for ordinary edits.
    pub fn tick<L: LiveLink>(&mut self, host: &mut LiveHost<L>, now_ns: u64) -> LivePollReport
    where
        Build: FnMut(&mut LiveHost<L>, B) -> App<B, F>,
    {
        let report = host.poll_incoming::<B, F, NoopHandler>(self, now_ns / 1_000_000, &mut []);
        host.finish_tick(self.app_mut(), now_ns, report)
    }
}

trait Target<B: Surface, F, L> {
    fn app_mut(&mut self) -> &mut App<B, F>;

    // General-purpose hosts own resources beyond the Live preview.
    fn release_project(&mut self, _host: &mut LiveHost<L>) {}

    fn retry_begin(
        &mut self,
        _host: &mut LiveHost<L>,
        _msg: ModuleBegin<'_>,
        _now_ms: u64,
    ) -> StatusCode {
        StatusCode::OutOfMemory
    }
}

impl<B: Surface, F, L> Target<B, F, L> for App<B, F> {
    fn app_mut(&mut self) -> &mut App<B, F> {
        self
    }
}

impl<B: Surface, F: RendererFactory<B>, L: LiveLink, Build> Target<B, F, L>
    for LivePreview<B, F, Build>
where
    Build: FnMut(&mut LiveHost<L>, B) -> App<B, F>,
{
    fn app_mut(&mut self) -> &mut App<B, F> {
        self.app_mut()
    }

    fn release_project(&mut self, host: &mut LiveHost<L>) {
        // Keep VM-owned values alive for an in-place handover when they
        // cannot be restored from a checkpoint.
        if host.transfer.needs_resume() || host.transfer.suspend(&self.app_mut().world) {
            self.rebuild(host, |_| ());
        }
    }

    fn retry_begin(
        &mut self,
        host: &mut LiveHost<L>,
        msg: ModuleBegin<'_>,
        now_ms: u64,
    ) -> StatusCode {
        if !host.transfer.suspend(&self.app_mut().world) {
            return StatusCode::OutOfMemory;
        }
        let status = self.rebuild(host, |host| {
            let mut status =
                host.transfer
                    .begin(msg, &host.limits, host.session.free_heap_opt(), now_ms);
            if status == StatusCode::OutOfMemory
                && host.transfer.park(
                    msg.total_len as usize,
                    host.session.free_heap_opt(),
                    &host.limits,
                )
            {
                status =
                    host.transfer
                        .begin(msg, &host.limits, host.session.free_heap_opt(), now_ms);
            }

            status
        });
        if status == StatusCode::Ok
            && host
                .session
                .free_heap_opt()
                .is_some_and(|free| free < host.limits.min_free_heap_reserve)
        {
            host.transfer.abort_upload();
            return StatusCode::OutOfMemory;
        }
        status
    }
}

/// Device-side live hot-reload & bidirectional mirroring coordinator for `mirui::app::App`.
pub struct LiveHost<L> {
    link: L,
    limits: LiveLimits,
    session: SessionService,
    transfer: TransferService,
    appearance: AppearanceService,
    mirror: MirrorService,
    pin_store: Option<Box<dyn ModulePinStore>>,
    rx_buf: Vec<u8>,
    tx_buf: Vec<u8>,
}

impl<L: LiveLink> LiveHost<L> {
    pub fn new(link: L) -> Self {
        let cap = link.max_frame_bytes().max(DEFAULT_MAX_FRAME);
        Self {
            link,
            limits: LiveLimits::default(),
            session: SessionService::new(),
            transfer: TransferService::new(),
            appearance: AppearanceService::new(),
            mirror: MirrorService::new(),
            pin_store: None,
            rx_buf: vec![0u8; cap],
            tx_buf: vec![0u8; cap],
        }
    }

    /// Install a persistent standalone module store, advertising [`crate::wire::Caps::PIN_MODULE`]
    /// in `Welcome` and serving [`crate::wire::PinModule`] wire commands.
    pub fn with_pin_store(mut self, store: impl ModulePinStore + 'static) -> Self {
        self.pin_store = Some(Box::new(store));
        self.session.set_has_pin_store(true);
        self
    }

    /// Load and mount a previously pinned `.mirx` module from the installed
    /// [`ModulePinStore`] at startup. Returns `Ok(true)` if a pinned module was
    /// mounted, `Ok(false)` when no pinned module is stored.
    pub fn mount_pinned<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
    ) -> Result<bool, String> {
        let Some(store) = self.pin_store.as_mut() else {
            return Ok(false);
        };
        let bytes = store
            .load_pinned()
            .map_err(|status| alloc::format!("load pinned module failed ({status:?})"))?;
        let Some(bytes) = bytes else {
            return Ok(false);
        };
        if bytes.is_empty() {
            return Ok(false);
        }
        self.transfer.mount_local_mirx(
            app,
            &mut self.appearance,
            &mut self.mirror,
            SharedBytes::from(bytes),
        )?;
        Ok(true)
    }

    pub fn with_device_name(mut self, name: impl Into<String>) -> Self {
        self.session.set_device_name(name.into());
        self
    }

    /// Advertise an optional outer hardware shell descriptor in `Welcome` so
    /// Studio can wrap the live preview in the device's real bezel/housing.
    pub fn with_shell(mut self, shell: DeviceShell) -> Self {
        self.session.set_shell(shell);
        self
    }

    /// Advertise and stream the `.mrapi` schema for a native extension over
    /// `QueryApiDesc` without allocating heap memory on the device.
    ///
    /// Built-in namespaces (`mirui`, `mirx`, etc.) do not need to be exported
    /// unless a custom extension should be auto-discoverable from Studio.
    pub fn export_api<N: mirui::api::NativeApi>(mut self) -> Self {
        self.session.export_api_description(N::BINDING.description);
        self
    }

    /// Advertise and stream a static [`mirui_schema::api::ApiDescription`]
    /// over `QueryApiDesc` with zero steady-state allocations.
    pub fn export_api_description(
        mut self,
        desc: &'static mirui_schema::api::ApiDescription,
    ) -> Self {
        self.session.export_api_description(desc);
        self
    }

    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.transfer.set_default_token(token.into());
        self
    }

    pub fn with_limits(mut self, limits: LiveLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Stage modules larger than `ram_limit` in a mapped store, also used
    /// when a small RAM allocation would consume the heap reserve. The
    /// backend owns the private temporary key `mirui-live.incoming` and must
    /// support unlinked snapshots. Provide room for the running version and
    /// the incoming one, each up to `LiveLimits::max_module_bytes`.
    pub fn with_module_storage<S>(mut self, store: S, ram_limit: usize) -> Self
    where
        S: mirui::core::storage::Storage + mirui::core::storage::StreamingStorage + 'static,
        S::Snapshot: AsRef<[u8]> + mirui::core::threading::Share,
    {
        self.transfer.set_storage(store, ram_limit);
        self
    }

    pub fn with_free_heap_fn(mut self, f: impl Fn() -> usize + 'static) -> Self {
        self.session.set_free_heap_fn(f);
        self
    }

    pub fn with_theme_resolver(mut self, f: impl Fn(bool) -> Theme + 'static) -> Self {
        self.appearance.set_resolver(f);
        self
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    /// Shared handle to live [`XrayState`] for zero-copy display flush callbacks.
    pub fn xray_shared(&self) -> Rc<RefCell<XrayState>> {
        self.mirror.xray_shared()
    }

    pub fn active_module_id(&self) -> Option<ModuleId> {
        self.transfer.active_module_id()
    }

    pub fn reloads(&self) -> u16 {
        self.transfer.reloads()
    }

    pub fn is_paused(&self) -> bool {
        self.session.is_paused()
    }

    pub fn record_frame_us(&mut self, frame_us: u32) {
        self.session.record_frame_us(frame_us);
    }

    /// Install Live and return the app's VM for setup before the first transfer.
    /// An existing VM retains its native selection and execution limits.
    /// Both attachment methods also mirror process-wide mirui log events
    /// after a successful handshake. Dropping the host stops this listener
    /// without changing application sinks or the log level.
    ///
    /// # Panics
    ///
    /// Attach during setup, outside a running VM callback.
    pub fn attach<'a, B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &'a mut App<B, F>,
    ) -> &'a mut VmRuntime {
        self.attach_with_profile(app, NativeProfile::default())
    }

    /// Attach Live using a firmware profile generated by `mircc link`.
    /// Select calls at startup, before any module can be linked. The returned
    /// VM belongs to the app and can be configured with [`VmRuntime::set_vm_limits`].
    ///
    /// # Panics
    ///
    /// An explicit selection requires an app without an installed VM. Attach
    /// during setup, outside a running VM callback.
    pub fn attach_with_profile<'a, B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &'a mut App<B, F>,
        profile: NativeProfile,
    ) -> &'a mut VmRuntime {
        app.add_resource(LiveXray::default());
        self.transfer
            .attach_plugin(app, self.limits.max_module_bytes, profile);
        self.session.attach_logs();
        app.world
            .resource_mut::<VmRuntime>()
            .expect("Live needs the app's VM during setup")
    }

    /// Send one protocol diagnostic immediately. For application logs use
    /// the mirui log macros to reach every registered sink.
    pub fn send_log(&mut self, level: u8, msg: &str) {
        DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session).log(level, msg);
    }

    /// Mirror a physical device pointer event back to the host and open the
    /// [`ModelSyncMode::OnInput`] sync window.
    pub fn notify_device_pointer(&mut self, kind: PointerEventKind, x: i16, y: i16) {
        self.mirror.mark_local_input_pending();
        DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session)
            .send(0, &DevicePointer { kind, x, y });
    }

    /// Notify `LiveHost` that local physical input (touch, button, encoder) occurred
    /// at `now_ms`, opening or extending the [`ModelSyncMode::OnInput`] sync window.
    pub fn notify_local_input(&mut self, now_ms: u64) {
        self.mirror.notify_local_input(now_ms, &self.limits);
    }

    /// Poll incoming frames, enforce transfer watchdog, dispatch to domain services,
    /// and push debounced device-to-host `ModelDelta` updates.
    pub fn poll<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        now_ms: u64,
    ) -> LivePollReport {
        self.poll_with_handlers::<B, F, NoopHandler>(app, now_ms, &mut [])
    }

    /// Same as [`Self::poll`], additionally delegating unrecognized message IDs to custom
    /// [`DeviceHandler`]s.
    pub fn poll_with_handlers<B, F, H>(
        &mut self,
        app: &mut App<B, F>,
        now_ms: u64,
        custom: &mut [H],
    ) -> LivePollReport
    where
        B: Surface,
        F: RendererFactory<B>,
        H: DeviceHandler<B, F, L>,
    {
        let report = self.poll_incoming(app, now_ms, custom);
        if !report.transfer_active {
            let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
            self.session.maybe_emit_display_changed(app, &mut tx);
            self.session.poll_logs(&mut tx, now_ms);
        }
        report
    }

    fn poll_incoming<B, F, H>(
        &mut self,
        target: &mut impl Target<B, F, L>,
        now_ms: u64,
        custom: &mut [H],
    ) -> LivePollReport
    where
        B: Surface,
        F: RendererFactory<B>,
        H: DeviceHandler<B, F, L>,
    {
        let mut report = LivePollReport::default();

        {
            let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
            self.transfer.check_watchdog(&mut tx, now_ms, &self.limits);
        }

        // The board can rebuild the app without invalidating the current wire frame.
        let mut rx = core::mem::take(&mut self.rx_buf);
        while !self.transfer.needs_resume()
            && report.frames_handled < self.limits.max_frames_per_poll
        {
            let frame_len = match self.link.poll_frame(&mut rx) {
                Ok(Some(frame)) => frame.len(),
                Ok(None) | Err(_) => break,
            };
            report.frames_handled += 1;

            let Some(hdr) = decode_header(&rx[..frame_len]) else {
                continue;
            };
            if hdr.msg_id == ModuleBegin::ID {
                let mut r = WireReader::new(hdr.body);
                let Some(msg) =
                    ModuleBegin::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
                    tx.ack(hdr.seq, ModuleBegin::ID, StatusCode::InvalidPayload, 0);
                    continue;
                };
                let status = match self.transfer.admit(msg, &self.limits) {
                    Err(e) => e,
                    Ok(()) => {
                        let status = self.transfer.begin(
                            msg,
                            &self.limits,
                            self.session.free_heap_opt(),
                            now_ms,
                        );
                        if status == StatusCode::OutOfMemory {
                            target.retry_begin(self, msg, now_ms)
                        } else {
                            status
                        }
                    }
                };
                let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
                tx.ack_transfer(hdr.seq, ModuleBegin::ID, msg.transfer, status, 0);
                continue;
            }
            if hdr.msg_id == ModuleDeltaBegin::ID {
                let mut r = WireReader::new(hdr.body);
                let Some(msg) =
                    ModuleDeltaBegin::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
                    tx.ack(hdr.seq, ModuleDeltaBegin::ID, StatusCode::InvalidPayload, 0);
                    continue;
                };
                let status = match self.transfer.admit_delta(msg, &self.limits) {
                    Err(e) => e,
                    Ok(()) => self.transfer.begin_delta(
                        msg,
                        &self.limits,
                        self.session.free_heap_opt(),
                        now_ms,
                    ),
                };
                let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
                tx.ack_transfer(hdr.seq, ModuleDeltaBegin::ID, msg.transfer, status, 0);
                continue;
            }
            if hdr.msg_id == ModuleCommit::ID {
                self.handle_commit(target, hdr, &mut report);
                if report.force_full_render {
                    break;
                }
                continue;
            }
            if hdr.msg_id == PinModule::ID {
                let mut r = WireReader::new(hdr.body);
                let (status, arg) = if self.transfer.is_active() {
                    (StatusCode::Busy, 0)
                } else {
                    match PinModule::decode_body(&mut r) {
                        None => (StatusCode::InvalidPayload, 0),
                        Some(msg) => match self.pin_store.as_mut() {
                            None => (StatusCode::Unsupported, 0),
                            Some(store) if msg.pin => match self.transfer.current_mirx_slice() {
                                Some(bytes) => match store.save_pinned(bytes) {
                                    Ok(()) => (StatusCode::Ok, bytes.len() as u32),
                                    Err(err) => (err, 0),
                                },
                                None => (StatusCode::NotFound, 0),
                            },
                            Some(store) => match store.clear_pinned() {
                                Ok(()) => (StatusCode::Ok, 0),
                                Err(err) => (err, 0),
                            },
                        },
                    }
                };
                let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
                tx.ack(hdr.seq, PinModule::ID, status, arg);
                continue;
            }
            let app = target.app_mut();
            let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
            let previous_session = self.session.session;
            let handled = self.session.handle(
                app,
                &mut tx,
                hdr,
                &self.limits,
                self.transfer.reloads(),
                self.mirror.xray_enabled(),
                self.transfer.current_mirx_digest(),
            ) || self.transfer.handle(
                app,
                &mut tx,
                hdr,
                now_ms,
                &self.appearance,
                &mut self.mirror,
                &mut report,
            ) || self.appearance.handle(app, &mut tx, hdr, &mut report)
                || self.mirror.handle(
                    app,
                    &mut tx,
                    hdr,
                    self.transfer.active_module_id(),
                    &mut report,
                );

            if self.session.session != previous_session {
                self.transfer
                    .new_session(self.session.session, self.session.max_chunk);
            }
            if !handled {
                for h in custom.iter_mut() {
                    if h.handle(app, &mut tx, hdr, &mut report) {
                        break;
                    }
                }
            }
            // A layout query must observe the new presentation. Leave
            // following packets in the link until this redraw has run.
            if report.force_full_render {
                break;
            }
        }

        self.rx_buf = rx;
        let app = target.app_mut();
        if self.transfer.needs_resume()
            && let Err(error) = self.transfer.resume(app, &mut self.mirror, &mut report)
        {
            self.send_log(3, &error);
        }
        if !self.transfer.is_active() {
            let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
            report.model_deltas_sent = self.mirror.maybe_sync_models(
                &app.world,
                &mut tx,
                self.transfer.active_module_id(),
                now_ms,
                &self.limits,
            );
        }

        report.transfer_active = self.transfer.is_active();
        if let Some(step) = report.step {
            self.session.record_step(step);
            self.session
                .advance_sim_clock(now_ms.saturating_mul(1_000_000));
        }
        report
    }

    /// End the active debug session (for example when USB/BLE disconnects),
    /// restoring the application's prior `PowerPolicy::inhibit_deep_sleep` setting.
    pub fn end_session<B: Surface, F: RendererFactory<B>>(&mut self, app: &mut App<B, F>) {
        self.session.end_session(app);
    }

    /// All-in-one bare-metal / embedded main-loop step.
    pub fn tick<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        now_ns: u64,
    ) -> LivePollReport {
        let report = self.poll_incoming::<B, F, NoopHandler>(app, now_ns / 1_000_000, &mut []);
        self.finish_tick(app, now_ns, report)
    }

    fn finish_tick<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        now_ns: u64,
        mut report: LivePollReport,
    ) -> LivePollReport {
        self.session.apply_debug_power_policy(app);
        let now_ms = now_ns / 1_000_000;
        if !report.transfer_active {
            let pending_input = self.mirror.take_pending_input_step();
            let force_step = report.force_full_render || pending_input;
            if report.step.is_none() && self.session.should_step(now_ns, force_step, &self.limits) {
                let sim_ns = self.session.advance_sim_clock(now_ns);
                if let Some(clock) = app.world.resource_mut::<MonoClock>() {
                    clock.set_ns(sim_ns);
                }
                if report.force_full_render {
                    app.request_redraw();
                }
                let result = app.try_step();
                self.session.record_step(result);
                report.step = Some(result);
            }
        }

        let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
        if !report.transfer_active {
            self.session.maybe_emit_display_changed(app, &mut tx);
            self.session.emit_render_status(&mut tx);
        }
        self.session.maybe_emit_telemetry(
            &mut tx,
            now_ms,
            &self.limits,
            self.transfer.reloads(),
            self.transfer.current_mirx_bytes(),
            self.mirror.xray_enabled(),
        );
        if !report.transfer_active {
            self.session.poll_logs(&mut tx, now_ms);
        }
        report
    }
}

struct NoopHandler;

impl<B: Surface, F: RendererFactory<B>, L: LiveLink> DeviceHandler<B, F, L> for NoopHandler {
    fn handle(
        &mut self,
        _app: &mut App<B, F>,
        _tx: &mut DeviceTx<'_, L>,
        _hdr: crate::wire::FrameHeader<'_>,
        _report: &mut LivePollReport,
    ) -> bool {
        false
    }
}
