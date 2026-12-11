//! Device-side `#![no_std]` + `alloc` runtime host for `mirui` & `mirvm`.
//!
//! Drop [`LiveHost`] onto any `mirui::app::App` (ESP32, NuttX, LinuxFb, SDL, wgpu)
//! over any [`LiveLink`] transport (USB-Serial, UART, TCP, BLE, SPI) to gain:
//! - Hot-reload of `.mirx` dynamic modules with Model state preservation
//! - Live Theme, `ColorToken`, Locale, Playback, and remote Pointer control
//! - **Bidirectional Mirroring**:
//!   - Real device ECS layout tree snapshots (`QueryLayout` -> `LayoutSnapshot`)
//!   - Live device-to-host VM `Model` field delta pushing (`ModelDelta`)
//!   - Optional device physical pointer mirroring (`DevicePointer`)

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

use mirui::app::{App, RendererFactory};
use mirui::core::cache::MaxSize;
use mirui::core::i18n::Locale;
use mirui::core::resource::ResourceManager;
use mirui::ecs::{Entity, MonoClock, World};
use mirui::surface::{InputEvent, PointerKind, Surface};
use mirui::types::{Color, Fixed};
use mirui::ui::theme::{ColorToken, Theme};
use mirui::ui::widgets::{Canvas, Text};
use mirui::ui::{Children, ComputedRect, Style, despawn_subtree};
use mirvm::format::{ExportKind, INIT_MODEL_SLOT, ModuleView};
use mirvm::val::ValTag;
use mirvm::{
    MirvmAppExt, ModelSlotId, Module, ModuleId, ModuleResourcesPlugin, Val, VmRuntime, mount,
};

use crate::wire::{
    Caps, DEFAULT_MAX_CHUNK, DEFAULT_MAX_FRAME, DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode,
    DeviceMsg, HostMsg, LiveLink, MAX_LAYOUT_NODES_PER_FRAME, PROTOCOL_VERSION, PointerEventKind,
    StatusCode, WireVal, XrayRect, XrayState, crc32, decode_host_msg, encode_device_msg,
    encode_layout_snapshot,
};

/// ECS resource holding the latest X-Ray overlay state pushed by the host.
///
/// Any backend or custom overlay system can read `world.resource::<LiveXray>()`
/// without coupling to a specific display driver.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveXray(pub XrayState);

/// Resource limits and timing budgets for [`LiveHost`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveLimits {
    /// Maximum `.mirx` module size accepted in `ModuleBegin`.
    pub max_module_bytes: usize,
    /// Minimum free heap kept in reserve when `free_heap_fn` is provided.
    pub min_free_heap_reserve: usize,
    /// Preferred chunk payload size advertised in `Welcome`.
    pub max_chunk_bytes: u16,
    /// Maximum unacknowledged chunks in flight advertised in `Welcome`.
    pub window_size: u8,
    /// Idle timeout (ms) before an incomplete upload is automatically aborted so
    /// the device UI never stalls on host disconnect.
    pub transfer_timeout_ms: u32,
    /// Telemetry heartbeat interval in ms (`0` disables periodic heartbeats).
    pub telemetry_interval_ms: u32,
    /// Debounce interval (ms) for polling and pushing device-side `ModelDelta` updates.
    pub model_sync_interval_ms: u32,
    /// Maximum frames drained per `poll()` call.
    pub max_frames_per_poll: u16,
    /// Target frame interval in nanoseconds used by [`LiveHost::tick`].
    pub frame_interval_ns: u64,
}

impl LiveLimits {
    /// Conservative limits tuned for 256 KB SRAM MCUs (e.g. ESP32-C3).
    pub const fn mcu_256k() -> Self {
        Self {
            max_module_bytes: 24 * 1024,
            min_free_heap_reserve: 24 * 1024,
            max_chunk_bytes: DEFAULT_MAX_CHUNK as u16,
            window_size: 4,
            transfer_timeout_ms: 2500,
            telemetry_interval_ms: 500,
            model_sync_interval_ms: 80,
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
            model_sync_interval_ms: 50,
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
    /// Number of protocol frames processed during this poll.
    pub frames_handled: u16,
    /// True if a full repaint is recommended (module reload, theme/X-Ray/input change).
    pub force_full_render: bool,
    /// True while a `.mirx` transfer is actively receiving chunks.
    pub transfer_active: bool,
    /// Number of device-side `ModelDelta` frames pushed to host during this poll.
    pub model_deltas_sent: u16,
}

struct RxTransfer {
    active: bool,
    token: String,
    expected_len: usize,
    expected_crc32: u32,
    received: usize,
    last_activity_ms: u64,
    buf: Vec<u8>,
}

impl RxTransfer {
    fn new() -> Self {
        Self {
            active: false,
            token: String::new(),
            expected_len: 0,
            expected_crc32: 0,
            received: 0,
            last_activity_ms: 0,
            buf: Vec::new(),
        }
    }

    fn abort(&mut self) {
        self.active = false;
        self.received = 0;
        self.expected_len = 0;
        self.buf.clear();
        self.buf.shrink_to_fit();
    }

    fn begin(
        &mut self,
        token: &str,
        total_len: usize,
        expected_crc32: u32,
        limits: &LiveLimits,
        free_heap: Option<usize>,
        now_ms: u64,
    ) -> Result<(), StatusCode> {
        if total_len == 0 || total_len > limits.max_module_bytes {
            self.abort();
            return Err(StatusCode::TooLarge);
        }
        if let Some(free) = free_heap
            && total_len.saturating_add(limits.min_free_heap_reserve) > free
        {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.buf.clear();
        if self.buf.capacity() < total_len {
            let extra = total_len - self.buf.capacity();
            if self.buf.try_reserve(extra).is_err() {
                self.abort();
                return Err(StatusCode::OutOfMemory);
            }
        }
        self.buf.resize(total_len, 0);
        self.token.clear();
        self.token.push_str(token);
        self.expected_len = total_len;
        self.expected_crc32 = expected_crc32;
        self.received = 0;
        self.last_activity_ms = now_ms;
        self.active = true;
        Ok(())
    }

    /// Strict sequential chunk write (allows idempotent retransmit of an earlier offset).
    fn write_chunk(
        &mut self,
        offset: usize,
        data: &[u8],
        now_ms: u64,
    ) -> Result<usize, StatusCode> {
        if !self.active {
            return Err(StatusCode::NotFound);
        }
        if offset > self.received {
            // Gap detected — report expected offset in ACK arg so host can rewind cleanly.
            return Err(StatusCode::OutOfOrder);
        }
        let end = offset.checked_add(data.len()).ok_or(StatusCode::TooLarge)?;
        if end > self.expected_len {
            return Err(StatusCode::TooLarge);
        }
        self.buf[offset..end].copy_from_slice(data);
        if end > self.received {
            self.received = end;
        }
        self.last_activity_ms = now_ms;
        Ok(self.received)
    }

    fn verify_and_take(&mut self) -> Result<(String, Rc<[u8]>), StatusCode> {
        if !self.active {
            return Err(StatusCode::NotFound);
        }
        if self.received < self.expected_len {
            return Err(StatusCode::Incomplete);
        }
        let actual_crc = crc32(&self.buf[..self.expected_len]);
        if actual_crc != self.expected_crc32 {
            self.abort();
            return Err(StatusCode::CrcMismatch);
        }
        self.active = false;
        let rc: Rc<[u8]> = Rc::from(&self.buf[..self.expected_len]);
        let token = self.token.clone();
        self.buf.clear();
        self.buf.shrink_to_fit();
        Ok((token, rc))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CachedField {
    slot: u32,
    field_idx: u16,
    val_bits: u64,
}

type ThemeResolver = Box<dyn Fn(bool) -> Theme>;
type FreeHeapFn = Box<dyn Fn() -> usize>;

/// Device-side live hot-reload & bidirectional mirroring host for `mirui::app::App`.
pub struct LiveHost<L> {
    link: L,
    device_name: String,
    default_token: String,
    limits: LiveLimits,
    free_heap_fn: Option<FreeHeapFn>,
    theme_resolver: Option<ThemeResolver>,

    // Shared bridge into ModuleResourcesPlugin
    pending_token: Rc<RefCell<String>>,
    pending_mirx: Rc<RefCell<Option<Rc<[u8]>>>>,
    sync_outcome: Rc<RefCell<Option<Result<ModuleId, String>>>>,
    xray_shared: Rc<RefCell<XrayState>>,

    // Session state
    transfer: RxTransfer,
    active_token: String,
    active_module_id: Option<ModuleId>,
    active_target: Option<String>,
    base_theme: Option<Theme>,
    current_mirx_bytes: u32,
    reloads: u16,
    paused: bool,
    time_scale_x100: u16,
    sim_clock_ns: u64,

    // Bidirectional Model mirror cache (echo-suppressed)
    cached_models: Vec<CachedField>,
    last_model_sync_ms: u64,

    // Reusable scratch buffers (zero steady-state frame allocations)
    rx_buf: Vec<u8>,
    tx_buf: Vec<u8>,
    layout_scratch: Vec<DeviceLayoutNode>,

    // Telemetry state used by `tick()`
    last_tick_ns: u64,
    last_frame_us: u32,
    fps_frames: u32,
    fps_window_ms: u64,
    fps_x10: u16,
    last_telemetry_ms: u64,
}

impl<L: LiveLink> LiveHost<L> {
    pub fn new(link: L) -> Self {
        let max_frame = link.max_frame_bytes().max(DEFAULT_MAX_FRAME);
        Self {
            link,
            device_name: String::from("mirui-device"),
            default_token: String::from("playground"),
            limits: LiveLimits::default(),
            free_heap_fn: None,
            theme_resolver: None,
            pending_token: Rc::new(RefCell::new(String::from("playground"))),
            pending_mirx: Rc::new(RefCell::new(None)),
            sync_outcome: Rc::new(RefCell::new(None)),
            xray_shared: Rc::new(RefCell::new(XrayState::empty())),
            transfer: RxTransfer::new(),
            active_token: String::from("playground"),
            active_module_id: None,
            active_target: None,
            base_theme: None,
            current_mirx_bytes: 0,
            reloads: 0,
            paused: false,
            time_scale_x100: 100,
            sim_clock_ns: 0,
            cached_models: Vec::new(),
            last_model_sync_ms: 0,
            rx_buf: alloc::vec![0u8; max_frame],
            tx_buf: alloc::vec![0u8; max_frame],
            layout_scratch: Vec::new(),
            last_tick_ns: 0,
            last_frame_us: 0,
            fps_frames: 0,
            fps_window_ms: 0,
            fps_x10: 0,
            last_telemetry_ms: 0,
        }
    }

    /// Set the human-readable device name reported in `Welcome`.
    pub fn with_device_name(mut self, name: impl Into<String>) -> Self {
        self.device_name = name.into();
        self
    }

    /// Set the default module token used when `ModuleBegin::token` is empty.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        let t = token.into();
        *self.pending_token.borrow_mut() = t.clone();
        self.active_token = t.clone();
        self.default_token = t;
        self
    }

    /// Configure memory, chunking, window, and timeout limits.
    pub fn with_limits(mut self, limits: LiveLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Provide a free-heap reporter (e.g. `|| esp_alloc::HEAP.free()`).
    pub fn with_free_heap_fn(mut self, f: impl Fn() -> usize + 'static) -> Self {
        self.free_heap_fn = Some(Box::new(f));
        self
    }

    /// Provide a custom dark/light theme builder used when `theme == ""` or `"studio"`.
    pub fn with_theme_resolver(mut self, f: impl Fn(bool) -> Theme + 'static) -> Self {
        self.theme_resolver = Some(Box::new(f));
        self
    }

    /// Borrow the underlying transport link.
    pub fn link(&self) -> &L {
        &self.link
    }

    /// Mutably borrow the underlying transport link.
    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    /// Shared handle to the live [`XrayState`] for zero-copy display flush callbacks.
    pub fn xray_shared(&self) -> Rc<RefCell<XrayState>> {
        Rc::clone(&self.xray_shared)
    }

    pub fn active_module_id(&self) -> Option<ModuleId> {
        self.active_module_id
    }

    pub fn reloads(&self) -> u16 {
        self.reloads
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Attach `ModuleResourcesPlugin` and `LiveXray` resource to `app`.
    pub fn attach<B: Surface, F: RendererFactory<B>>(&mut self, app: &mut App<B, F>) {
        app.add_resource(LiveXray::default());

        let token_cell = Rc::clone(&self.pending_token);
        let loader_buf = Rc::clone(&self.pending_mirx);
        let observed_token = Rc::clone(&self.pending_token);
        let observed_sync = Rc::clone(&self.sync_outcome);
        let max_bytes = self.limits.max_module_bytes;

        app.add_plugin(
            ModuleResourcesPlugin::new()
                .with_values_budget(MaxSize::Bytes(16 * 1024))
                .with_probes_budget(MaxSize::Count(4))
                .with_max_source_bytes(max_bytes)
                .with_byte_loader(move |token| {
                    if token != token_cell.borrow().as_str() {
                        return None;
                    }
                    let bytes = Rc::clone(loader_buf.borrow().as_ref()?);
                    Some(Ok::<Rc<[u8]>, String>(bytes))
                })
                .on_sync(move |event| {
                    if event.token == observed_token.borrow().as_str() {
                        let outcome = match &event.error {
                            Some(error) => Err(error.clone()),
                            None => event
                                .module_id
                                .ok_or_else(|| String::from("Missing module_id")),
                        };
                        *observed_sync.borrow_mut() = Some(outcome);
                    }
                }),
        );
    }

    /// Send a structured log line to the host.
    pub fn send_log(&mut self, level: u8, msg: &str) {
        self.send_device_msg(0, &DeviceMsg::Log { level, msg });
    }

    /// Mirror a physical device pointer event (touchscreen / encoder) back to the host.
    pub fn notify_device_pointer(&mut self, kind: PointerEventKind, x: i16, y: i16) {
        self.send_device_msg(0, &DeviceMsg::DevicePointer { kind, x, y });
    }

    /// Poll incoming frames, enforce transfer watchdog timeout, execute commands on `app`,
    /// and push debounced device-to-host `ModelDelta` updates.
    pub fn poll<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        now_ms: u64,
    ) -> LivePollReport {
        let mut report = LivePollReport::default();

        // Watchdog: abort incomplete transfer if host stalled/disconnected.
        if self.transfer.active
            && now_ms.saturating_sub(self.transfer.last_activity_ms)
                >= u64::from(self.limits.transfer_timeout_ms)
        {
            self.transfer.abort();
            self.send_log(2, "aborted stalled module transfer (timeout)");
        }

        while report.frames_handled < self.limits.max_frames_per_poll {
            let frame_len = match self.link.poll_frame(&mut self.rx_buf) {
                Ok(Some(frame)) => frame.len(),
                Ok(None) | Err(_) => break,
            };
            report.frames_handled += 1;

            // Decode directly from `rx_buf[..frame_len]`. We dispatch via an owned
            // small action or handle immediately without holding a borrow on `self.rx_buf`
            // across `self.send_*` calls by copying only when needed.
            self.handle_raw_frame(app, frame_len, now_ms, &mut report);
        }

        // Periodic bidirectional Model delta mirroring (Device -> Host)
        if !self.transfer.active
            && self.limits.model_sync_interval_ms > 0
            && now_ms.saturating_sub(self.last_model_sync_ms)
                >= u64::from(self.limits.model_sync_interval_ms)
        {
            self.last_model_sync_ms = now_ms;
            report.model_deltas_sent = self.sync_model_deltas(&app.world, false);
        }

        report.transfer_active = self.transfer.active;
        report
    }

    /// All-in-one bare-metal / embedded main-loop step:
    /// polls the transport, advances `MonoClock`, steps & renders `app`, and emits telemetry.
    pub fn tick<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        now_ns: u64,
    ) -> LivePollReport {
        let now_ms = now_ns / 1_000_000;
        let report = self.poll(app, now_ms);

        let dt_ns = now_ns.saturating_sub(self.last_tick_ns);
        if !report.transfer_active
            && (report.force_full_render || dt_ns >= self.limits.frame_interval_ns)
        {
            self.last_tick_ns = now_ns;
            if !self.paused {
                let capped_ns = dt_ns.min(100_000_000);
                let scaled = (capped_ns / 100).saturating_mul(u64::from(self.time_scale_x100));
                self.sim_clock_ns = self.sim_clock_ns.saturating_add(scaled);
                if let Some(clock) = app.world.resource_mut::<MonoClock>() {
                    clock.set_ns(self.sim_clock_ns);
                }
            }

            let dirty = app.step();
            if report.force_full_render {
                let _ = app.render();
                self.fps_frames = self.fps_frames.saturating_add(1);
            } else if dirty {
                let _ = app.render_dirty();
                self.fps_frames = self.fps_frames.saturating_add(1);
            }
        }

        let fps_elapsed = now_ms.saturating_sub(self.fps_window_ms);
        if fps_elapsed >= 1000 {
            self.fps_x10 =
                ((self.fps_frames.saturating_mul(10_000)) / (fps_elapsed as u32).max(1)) as u16;
            self.fps_frames = 0;
            self.fps_window_ms = now_ms;
        }
        if self.limits.telemetry_interval_ms > 0
            && now_ms.saturating_sub(self.last_telemetry_ms)
                >= u64::from(self.limits.telemetry_interval_ms)
        {
            self.last_telemetry_ms = now_ms;
            let xray_on = self.xray_shared.borrow().enabled();
            let free_heap = self.free_heap_u32();
            self.send_device_msg(
                0,
                &DeviceMsg::Telemetry {
                    free_heap,
                    fps_x10: self.fps_x10,
                    reloads: self.reloads,
                    last_frame_us: self.last_frame_us,
                    mirx_bytes: self.current_mirx_bytes,
                    xray_on,
                },
            );
        }

        report
    }

    /// Record the measured frame render duration in microseconds (optional external timing).
    pub fn record_frame_us(&mut self, frame_us: u32) {
        self.last_frame_us = frame_us;
    }

    fn free_heap_opt(&self) -> Option<usize> {
        self.free_heap_fn.as_ref().map(|f| f())
    }

    fn free_heap_u32(&self) -> u32 {
        self.free_heap_opt().unwrap_or(0) as u32
    }

    fn send_device_msg(&mut self, seq: u16, msg: &DeviceMsg<'_>) {
        if let Some(n) = encode_device_msg(seq, msg, &mut self.tx_buf) {
            let _ = self.link.send_frame(&self.tx_buf[..n]);
        }
    }

    fn send_ack(&mut self, req_seq: u16, req_type: u8, status: StatusCode, arg: u32) {
        self.send_device_msg(
            req_seq,
            &DeviceMsg::Ack {
                req_seq,
                req_type,
                status,
                arg,
            },
        );
    }

    fn supported_caps(&self) -> Caps {
        Caps::HOT_RELOAD
            .union(Caps::XRAY_OVERLAY)
            .union(Caps::REMOTE_INPUT)
            .union(Caps::COLOR_TOKENS)
            .union(Caps::MODEL_MIRROR)
            .union(Caps::LAYOUT_MIRROR)
            .union(Caps::PLAYBACK)
            .union(Caps::LOCALE)
            .union(Caps::MULTI_TARGET)
    }

    fn apply_theme<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        dark: bool,
        theme_name: &str,
    ) {
        let fallback = theme_name.is_empty()
            || theme_name == "studio"
            || app.set_theme(theme_name.to_string()).is_err();
        if fallback {
            if let Some(resolver) = &self.theme_resolver {
                app.with_theme(resolver(dark));
            } else {
                app.with_theme(default_theme(dark));
            }
        }
    }

    fn handle_raw_frame<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        frame_len: usize,
        now_ms: u64,
        report: &mut LivePollReport,
    ) {
        // Copy frame out of `rx_buf` only via a small stack buffer when needed,
        // or decode first into owned locals for the few string-bearing messages.
        let Some((seq, msg)) = decode_host_msg(&self.rx_buf[..frame_len]) else {
            return;
        };

        match msg {
            HostMsg::Hello {
                proto_version: _,
                max_frame,
                window_size,
            } => {
                let (vp_w, vp_h) = app.viewport().logical_size();
                let link_max = self.link.max_frame_bytes().min(usize::from(u16::MAX)) as u16;
                let eff_frame = link_max.min(max_frame.max(64));
                let eff_chunk = self
                    .limits
                    .max_chunk_bytes
                    .min(eff_frame.saturating_sub(16).max(32));
                let eff_win = self.limits.window_size.min(window_size.max(1)).max(1);
                let caps = self.supported_caps();
                let free_heap = self.free_heap_u32();
                let name = self.device_name.clone();
                self.send_device_msg(
                    seq,
                    &DeviceMsg::Welcome {
                        proto_version: PROTOCOL_VERSION,
                        viewport_w: vp_w,
                        viewport_h: vp_h,
                        max_frame: eff_frame,
                        max_chunk: eff_chunk,
                        max_module_bytes: self.limits.max_module_bytes as u32,
                        window_size: eff_win,
                        caps,
                        free_heap,
                        device_name: &name,
                    },
                );
            }

            HostMsg::Ping { timestamp_ms } => {
                let (vp_w, vp_h) = app.viewport().logical_size();
                let free_heap = self.free_heap_u32();
                let xray_on = self.xray_shared.borrow().enabled();
                self.send_device_msg(
                    seq,
                    &DeviceMsg::Pong {
                        timestamp_ms,
                        viewport_w: vp_w,
                        viewport_h: vp_h,
                        free_heap,
                        fps_x10: self.fps_x10,
                        reloads: self.reloads,
                        xray_on,
                    },
                );
            }

            HostMsg::ModuleBegin {
                total_len,
                crc32: expected_crc,
                token,
            } => {
                let tok = if token.is_empty() {
                    self.default_token.clone()
                } else {
                    String::from(token)
                };
                let free_heap = self.free_heap_opt();
                match self.transfer.begin(
                    &tok,
                    total_len as usize,
                    expected_crc,
                    &self.limits,
                    free_heap,
                    now_ms,
                ) {
                    Ok(()) => {
                        self.send_ack(seq, crate::wire::msg_id::MODULE_BEGIN, StatusCode::Ok, 0)
                    }
                    Err(code) => {
                        self.send_ack(seq, crate::wire::msg_id::MODULE_BEGIN, code, 0);
                    }
                }
            }

            HostMsg::ModuleChunk { offset, data } => {
                let data_len = data.len();
                // Copy chunk directly without borrowing `self` twice: slice is in `rx_buf`,
                // while `transfer` is a disjoint field!
                let offset_usize = offset as usize;
                let res = self.transfer.write_chunk(offset_usize, data, now_ms);
                let _ = data_len;
                match res {
                    Ok(received) => self.send_ack(
                        seq,
                        crate::wire::msg_id::MODULE_CHUNK,
                        StatusCode::Ok,
                        received as u32,
                    ),
                    Err(code) => {
                        let expected = self.transfer.received as u32;
                        self.send_ack(seq, crate::wire::msg_id::MODULE_CHUNK, code, expected);
                    }
                }
            }

            HostMsg::ModuleAbort => {
                self.transfer.abort();
                self.send_ack(seq, crate::wire::msg_id::MODULE_ABORT, StatusCode::Ok, 0);
            }

            HostMsg::ModuleCommit {
                preview_idx,
                dark,
                theme,
            } => {
                let theme_owned = String::from(theme);
                self.handle_module_commit(
                    app,
                    seq,
                    preview_idx as usize,
                    dark,
                    &theme_owned,
                    report,
                );
            }

            HostMsg::SelectPreview { index } => {
                if let Some(mid) = self.active_module_id {
                    let preview = app
                        .world
                        .resource::<VmRuntime>()
                        .and_then(|rt| rt.module_previews(mid).into_iter().nth(usize::from(index)));
                    if let Some(pv) = preview {
                        if let Some(pt) = pv.theme.as_deref() {
                            if pt == "dark" {
                                self.apply_theme(app, true, "");
                            } else if pt == "light" {
                                self.apply_theme(app, false, "");
                            } else {
                                let _ = app.set_theme(pt.to_string());
                            }
                        }
                        if let Some(tag) = pv.locale.as_deref() {
                            app.set_locale(Locale::from_tag(tag).unwrap_or(Locale::EnUs));
                        }
                        let target = format!("{}::{}", self.active_token, pv.fn_name);
                        if self.active_target.as_deref() != Some(target.as_str()) {
                            mount_stage_shell(app, target.clone());
                            self.active_target = Some(target);
                        }
                        let _ = app.prepare_text_layout();
                        app.step();
                        report.force_full_render = true;
                        self.send_ack(
                            seq,
                            crate::wire::msg_id::SELECT_PREVIEW,
                            StatusCode::Ok,
                            u32::from(index),
                        );
                    } else {
                        self.send_ack(
                            seq,
                            crate::wire::msg_id::SELECT_PREVIEW,
                            StatusCode::NotFound,
                            u32::from(index),
                        );
                    }
                } else {
                    self.send_ack(
                        seq,
                        crate::wire::msg_id::SELECT_PREVIEW,
                        StatusCode::NotFound,
                        u32::from(index),
                    );
                }
            }

            HostMsg::SetTheme { dark, theme } => {
                let theme_owned = String::from(theme);
                self.base_theme = None;
                self.apply_theme(app, dark, &theme_owned);
                app.step();
                report.force_full_render = true;
                self.send_ack(
                    seq,
                    crate::wire::msg_id::SET_THEME,
                    StatusCode::Ok,
                    u32::from(dark),
                );
            }

            HostMsg::SetColorToken { name, rgba } => {
                let name_owned = String::from(name);
                let current = app.theme().clone();
                if self
                    .base_theme
                    .as_ref()
                    .is_none_or(|b| b.id().as_str() != current.id().as_str())
                {
                    self.base_theme = Some(current.clone());
                }
                let mut next = current;
                let color = Color::rgba(rgba[0], rgba[1], rgba[2], rgba[3]);
                match parse_builtin_color_token(&name_owned) {
                    Some(tok) => {
                        next.set(tok, color);
                    }
                    None => {
                        next.set_custom(name_owned.as_str(), color);
                    }
                }
                app.with_theme(next);
                app.step();
                report.force_full_render = true;
                self.send_ack(seq, crate::wire::msg_id::SET_COLOR_TOKEN, StatusCode::Ok, 0);
            }

            HostMsg::ResetColorTokens => {
                if let Some(base) = self.base_theme.take() {
                    app.with_theme(base);
                    app.step();
                    report.force_full_render = true;
                }
                self.send_ack(
                    seq,
                    crate::wire::msg_id::RESET_COLOR_TOKENS,
                    StatusCode::Ok,
                    0,
                );
            }

            HostMsg::SetLocale { tag } => {
                let loc = Locale::from_tag(tag).unwrap_or(Locale::EnUs);
                app.set_locale(loc);
                let _ = app.prepare_text_layout();
                app.step();
                report.force_full_render = true;
                self.send_ack(seq, crate::wire::msg_id::SET_LOCALE, StatusCode::Ok, 0);
            }

            HostMsg::SetXray(frame) => {
                let next_xray = frame.to_state();
                let changed = *self.xray_shared.borrow() != next_xray;
                if changed {
                    *self.xray_shared.borrow_mut() = next_xray;
                    if let Some(res) = app.world.resource_mut::<LiveXray>() {
                        res.0 = next_xray;
                    }
                    report.force_full_render = true;
                }
            }

            HostMsg::Pointer { kind, x, y } => {
                let fx = Fixed::from_int(i32::from(x));
                let fy = Fixed::from_int(i32::from(y));
                let ev = match kind {
                    PointerEventKind::Down => InputEvent::PointerDown {
                        kind: PointerKind::Touch,
                        id: 0,
                        x: fx,
                        y: fy,
                    },
                    PointerEventKind::Move => InputEvent::PointerMove {
                        kind: PointerKind::Touch,
                        id: 0,
                        x: fx,
                        y: fy,
                    },
                    PointerEventKind::Up => InputEvent::PointerUp {
                        kind: PointerKind::Touch,
                        id: 0,
                        x: fx,
                        y: fy,
                    },
                };
                app.send_input(ev);
                app.step();
                report.force_full_render = true;
            }

            HostMsg::SetModelField {
                slot,
                field_idx,
                value,
            } => {
                let existing_tag = app
                    .world
                    .resource::<VmRuntime>()
                    .and_then(|rt| rt.get_model_slot(ModelSlotId(slot)))
                    .and_then(|ms| ms.fields.get(usize::from(field_idx)))
                    .and_then(|f| f.value.tag_enum());

                if let Some(val) = wire_val_to_vm(value, existing_tag) {
                    if VmRuntime::set_model_field(&mut app.world, ModelSlotId(slot), field_idx, val)
                        .is_ok()
                    {
                        // Update mirror cache immediately so we don't echo the host's own edit back.
                        self.record_cached_field(slot, field_idx, val.to_bits());
                        let _ = app.prepare_text_layout();
                        app.step();
                        report.force_full_render = true;
                        self.send_ack(
                            seq,
                            crate::wire::msg_id::SET_MODEL_FIELD,
                            StatusCode::Ok,
                            slot,
                        );
                    } else {
                        self.send_ack(
                            seq,
                            crate::wire::msg_id::SET_MODEL_FIELD,
                            StatusCode::VmError,
                            slot,
                        );
                    }
                } else {
                    self.send_ack(
                        seq,
                        crate::wire::msg_id::SET_MODEL_FIELD,
                        StatusCode::InvalidPayload,
                        slot,
                    );
                }
            }

            HostMsg::SetPlayback {
                paused,
                time_scale_x100,
            } => {
                self.paused = paused;
                self.time_scale_x100 = time_scale_x100.min(400);
                self.send_ack(seq, crate::wire::msg_id::SET_PLAYBACK, StatusCode::Ok, 0);
            }

            HostMsg::QueryLayout => {
                self.send_layout_snapshot(app, seq);
            }

            HostMsg::QueryModels => {
                self.sync_model_deltas(&app.world, true);
                self.send_ack(seq, crate::wire::msg_id::QUERY_MODELS, StatusCode::Ok, 0);
            }
        }
    }

    fn handle_module_commit<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        seq: u16,
        preview_idx: usize,
        dark: bool,
        theme_name: &str,
        report: &mut LivePollReport,
    ) {
        let (token, mirx_rc) = match self.transfer.verify_and_take() {
            Ok(v) => v,
            Err(code) => {
                let free_heap = self.free_heap_u32();
                self.send_device_msg(
                    seq,
                    &DeviceMsg::ModuleStatus {
                        ok: false,
                        load_ms: 0,
                        free_heap,
                        preview_count: 0,
                        msg: &format!("transfer verify failed ({code:?})"),
                    },
                );
                return;
            }
        };

        let mirx_len = mirx_rc.len() as u32;
        self.base_theme = None;
        self.apply_theme(app, dark, theme_name);

        let probe_res = match Module::from_mirx(mirx_rc.clone())
            .or_else(|_| Module::from_mrvm(mirx_rc.clone()))
        {
            Ok(m) => {
                let meta = m.meta();
                let pcount = meta.previews.len() as u8;
                if let Some(pv) = meta
                    .previews
                    .get(preview_idx)
                    .or_else(|| meta.previews.first())
                {
                    Ok((
                        pcount,
                        Some(format!("{token}::{}", pv.fn_name)),
                        pv.theme.clone(),
                        pv.locale.clone(),
                    ))
                } else if let Some(c) = meta.composes.first() {
                    Ok((0, Some(format!("{token}::{c}")), None, None))
                } else {
                    Ok((0, None, None, None))
                }
            }
            Err(err) => Err(format!("invalid mirx: {err}")),
        };

        let (previews_count, next_target, preview_theme, preview_locale) = match probe_res {
            Ok(v) => v,
            Err(msg) => {
                let free_heap = self.free_heap_u32();
                self.send_device_msg(
                    seq,
                    &DeviceMsg::ModuleStatus {
                        ok: false,
                        load_ms: 0,
                        free_heap,
                        preview_count: 0,
                        msg: &msg,
                    },
                );
                return;
            }
        };

        let Some(next_target) = next_target else {
            let free_heap = self.free_heap_u32();
            self.send_device_msg(
                seq,
                &DeviceMsg::ModuleStatus {
                    ok: false,
                    load_ms: 0,
                    free_heap,
                    preview_count: 0,
                    msg: "module has no #[preview] or #[compose]",
                },
            );
            return;
        };

        if let Some(pt) = preview_theme.as_deref() {
            if pt == "dark" {
                self.apply_theme(app, true, "");
            } else if pt == "light" {
                self.apply_theme(app, false, "");
            } else {
                let _ = app.set_theme(pt.to_string());
            }
        }
        if let Some(tag) = preview_locale.as_deref() {
            app.set_locale(Locale::from_tag(tag).unwrap_or(Locale::EnUs));
        }

        let token_changed = self.active_token != token;
        let first_mount = self.active_module_id.is_none() || token_changed;

        *self.pending_token.borrow_mut() = token.clone();
        self.sync_outcome.borrow_mut().take();
        *self.pending_mirx.borrow_mut() = Some(mirx_rc);

        let load_result: Result<ModuleId, String> = if first_mount {
            mount_stage_shell(app, next_target.clone());
            app.step();
            self.pending_mirx.borrow_mut().take();
            self.sync_outcome
                .borrow_mut()
                .take()
                .unwrap_or_else(|| Err(String::from("initial mount did not sync")))
        } else {
            if self.active_target.as_deref() != Some(next_target.as_str()) {
                let placeholder = app.spawn_root().id();
                if let Some(old_root) = app.root
                    && old_root != placeholder
                {
                    despawn_subtree(&mut app.world, old_root);
                }
            }
            let res = match app.reload_module_token(&token) {
                Ok(()) => {
                    app.step();
                    self.pending_mirx.borrow_mut().take();
                    self.sync_outcome
                        .borrow_mut()
                        .take()
                        .unwrap_or_else(|| Err(String::from("reload did not sync")))
                }
                Err(err) => {
                    self.pending_mirx.borrow_mut().take();
                    Err(format!("reload token: {err:?}"))
                }
            };
            if res.is_ok() {
                // Rebuild mounted preview subtree so static literal edits take effect
                // immediately while VmRuntime preserves Model slots.
                mount_stage_shell(app, next_target.clone());
                app.step();
            }
            res
        };

        match load_result {
            Ok(mid) => {
                self.active_token = token.clone();
                self.active_module_id = Some(mid);
                self.active_target = Some(next_target.clone());
                self.current_mirx_bytes = mirx_len;
                self.reloads = self.reloads.saturating_add(1);

                let installs: Vec<String> = app
                    .world
                    .resource::<ResourceManager<Module>>()
                    .and_then(|rm| {
                        let m = rm.resolve(&token);
                        m.view().map(scheduled_installs)
                    })
                    .unwrap_or_default();
                for name in installs {
                    let _ = app.install_module((mid, name));
                }
                let _ = VmRuntime::install_scheduler_exports(app, mid);
                let _ = app.prepare_text_layout();
                app.step();
                report.force_full_render = true;

                // Seed Model cache so post-reload mutations trigger clean deltas.
                self.seed_model_cache(&app.world);

                let free_heap = self.free_heap_u32();
                self.send_device_msg(
                    seq,
                    &DeviceMsg::ModuleStatus {
                        ok: true,
                        load_ms: 0,
                        free_heap,
                        preview_count: previews_count,
                        msg: &next_target,
                    },
                );
            }
            Err(err) => {
                let free_heap = self.free_heap_u32();
                self.send_device_msg(
                    seq,
                    &DeviceMsg::ModuleStatus {
                        ok: false,
                        load_ms: 0,
                        free_heap,
                        preview_count: 0,
                        msg: &err,
                    },
                );
            }
        }
    }

    /// Walk the real `mirui` ECS tree and transmit paginated [`DeviceMsg::LayoutSnapshot`] frames.
    fn send_layout_snapshot<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &App<B, F>,
        seq: u16,
    ) {
        self.layout_scratch.clear();
        let (vp_w, vp_h) = app.viewport().logical_size();
        if let Some(root) = app.root {
            collect_layout_nodes(&app.world, root, &mut self.layout_scratch);
        }

        let total = self.layout_scratch.len().min(usize::from(u16::MAX));
        let max_nodes_per_frame =
            self.link.max_frame_bytes().saturating_sub(14) / DEVICE_LAYOUT_NODE_BYTES;
        let page_size = max_nodes_per_frame
            .clamp(1, MAX_LAYOUT_NODES_PER_FRAME)
            .min(255);

        if total == 0 {
            if let Some(n) = encode_layout_snapshot(seq, vp_w, vp_h, 0, 0, &[], &mut self.tx_buf) {
                let _ = self.link.send_frame(&self.tx_buf[..n]);
            }
            return;
        }

        let mut offset = 0usize;
        while offset < total {
            let end = (offset + page_size).min(total);
            if let Some(n) = encode_layout_snapshot(
                seq,
                vp_w,
                vp_h,
                total as u16,
                offset as u16,
                &self.layout_scratch[offset..end],
                &mut self.tx_buf,
            ) {
                let _ = self.link.send_frame(&self.tx_buf[..n]);
            }
            offset = end;
        }
    }

    fn seed_model_cache(&mut self, world: &World) {
        self.cached_models.clear();
        let Some(mid) = self.active_module_id else {
            return;
        };
        let Some(rt) = world.resource::<VmRuntime>() else {
            return;
        };
        for slot in rt.inspect_module_models(mid) {
            for field in slot.fields {
                if vm_val_to_wire(field.value).is_some() {
                    self.cached_models.push(CachedField {
                        slot: slot.slot.0,
                        field_idx: field.index,
                        val_bits: field.value.to_bits(),
                    });
                }
            }
        }
    }

    fn record_cached_field(&mut self, slot: u32, field_idx: u16, val_bits: u64) {
        if let Some(entry) = self
            .cached_models
            .iter_mut()
            .find(|e| e.slot == slot && e.field_idx == field_idx)
        {
            entry.val_bits = val_bits;
        } else {
            self.cached_models.push(CachedField {
                slot,
                field_idx,
                val_bits,
            });
        }
    }

    /// Compare current VM Model slots against cached state and emit [`DeviceMsg::ModelDelta`]
    /// for every changed scalar field (or all fields when `force_all` is true).
    fn sync_model_deltas(&mut self, world: &World, force_all: bool) -> u16 {
        let Some(mid) = self.active_module_id else {
            return 0;
        };
        let Some(rt) = world.resource::<VmRuntime>() else {
            return 0;
        };

        let mut sent = 0u16;
        let snapshots = rt.inspect_module_models(mid);
        for slot in snapshots {
            for field in slot.fields {
                let Some(wire_val) = vm_val_to_wire(field.value) else {
                    continue;
                };
                let bits = field.value.to_bits();
                let changed = if let Some(entry) = self
                    .cached_models
                    .iter_mut()
                    .find(|e| e.slot == slot.slot.0 && e.field_idx == field.index)
                {
                    if entry.val_bits != bits {
                        entry.val_bits = bits;
                        true
                    } else {
                        false
                    }
                } else {
                    self.cached_models.push(CachedField {
                        slot: slot.slot.0,
                        field_idx: field.index,
                        val_bits: bits,
                    });
                    true
                };

                if force_all || changed {
                    self.send_device_msg(
                        0,
                        &DeviceMsg::ModelDelta {
                            slot: slot.slot.0,
                            field_idx: field.index,
                            value: wire_val,
                        },
                    );
                    sent = sent.saturating_add(1);
                }
            }
        }
        sent
    }
}

#[mirui::compose]
fn stage_shell(target: String) -> Entity {
    use mirui::prelude::*;
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 0,
            align: AlignItems::Stretch,
            justify: JustifyContent::Center,
            bg_color: ColorToken::SurfaceVariant
        ) {
            mount (target)
        }
    }
}

fn mount_stage_shell<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, target: String) {
    let prev_root = app.root;
    let new_root = app.spawn_root().id();
    if let Some(old) = prev_root
        && old != new_root
    {
        despawn_subtree(&mut app.world, old);
    }
    app.compose(new_root, stage_shell(target));
}

fn collect_layout_nodes(world: &World, root: Entity, out: &mut Vec<DeviceLayoutNode>) {
    let mut stack: Vec<(Entity, u32)> = Vec::new();
    stack.push((root, 0));

    while let Some((entity, parent_id)) = stack.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            for &child in children.0.iter().rev() {
                stack.push((child, entity.id));
            }
        }
        if entity == root {
            continue;
        }
        let Some(rect) = world.get::<ComputedRect>(entity).map(|r| r.0) else {
            continue;
        };
        let pad = world
            .get::<Style>(entity)
            .map(|s| {
                [
                    s.layout
                        .padding
                        .top
                        .resolve_or(rect.h, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                    s.layout
                        .padding
                        .right
                        .resolve_or(rect.w, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                    s.layout
                        .padding
                        .bottom
                        .resolve_or(rect.h, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                    s.layout
                        .padding
                        .left
                        .resolve_or(rect.w, Fixed::ZERO)
                        .to_int()
                        .clamp(0, 255) as u8,
                ]
            })
            .unwrap_or([0; 4]);

        let kind = if world.get::<Text>(entity).is_some() {
            1
        } else if world.get::<Canvas>(entity).is_some() {
            3
        } else if world
            .get::<mirui::ui::InteractionFeedback>(entity)
            .is_some()
        {
            2
        } else if world
            .get::<Children>(entity)
            .is_some_and(|c| !c.0.is_empty())
        {
            0
        } else {
            4
        };

        out.push(DeviceLayoutNode {
            entity_id: entity.id,
            parent_id,
            rect: XrayRect {
                x: rect
                    .x
                    .to_int()
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                y: rect
                    .y
                    .to_int()
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                w: rect.w.to_int().clamp(0, i32::from(u16::MAX)) as u16,
                h: rect.h.to_int().clamp(0, i32::from(u16::MAX)) as u16,
            },
            pad,
            kind,
        });
    }
}

fn scheduled_installs(view: ModuleView<'_>) -> Vec<String> {
    let mut installs = Vec::new();
    for index in 0..view.export_count() {
        let Some(export) = view.get_export(index) else {
            continue;
        };
        if export.kind != ExportKind::Install {
            continue;
        }
        let Some(name) = view.get_str(export.name_str_idx) else {
            continue;
        };
        let Some(desc) = view.get_system(export.target_idx) else {
            continue;
        };
        let can_autobind = desc.init_param_types[..usize::from(desc.init_param_count)]
            .iter()
            .all(|&tag| tag == INIT_MODEL_SLOT);
        if can_autobind {
            installs.push(String::from(name));
        }
    }
    installs
}

fn parse_builtin_color_token(name: &str) -> Option<ColorToken> {
    match name {
        "Primary" => Some(ColorToken::Primary),
        "OnPrimary" => Some(ColorToken::OnPrimary),
        "Secondary" => Some(ColorToken::Secondary),
        "OnSecondary" => Some(ColorToken::OnSecondary),
        "Tertiary" => Some(ColorToken::Tertiary),
        "OnTertiary" => Some(ColorToken::OnTertiary),
        "Surface" => Some(ColorToken::Surface),
        "OnSurface" => Some(ColorToken::OnSurface),
        "SurfaceVariant" => Some(ColorToken::SurfaceVariant),
        "OnSurfaceVariant" => Some(ColorToken::OnSurfaceVariant),
        "Outline" => Some(ColorToken::Outline),
        "Error" => Some(ColorToken::Error),
        "Success" => Some(ColorToken::Success),
        _ => None,
    }
}

fn default_theme(dark: bool) -> Theme {
    if dark { Theme::dark() } else { Theme::light() }
}

fn vm_val_to_wire(val: Val) -> Option<WireVal<'static>> {
    match val.tag_enum()? {
        ValTag::Bool => Some(WireVal::Bool(val.as_bool().ok()?)),
        ValTag::I32 => Some(WireVal::I32(val.as_i32().ok()?)),
        ValTag::U32 => Some(WireVal::I32(val.as_u32().ok()? as i32)),
        ValTag::Fixed => Some(WireVal::FixedBits(val.as_fixed().ok()?.to_bits())),
        ValTag::F32 => Some(WireVal::FixedBits(
            Fixed::from_f32(val.as_f32().ok()?).to_bits(),
        )),
        _ => None,
    }
}

fn wire_val_to_vm(val: WireVal<'_>, existing_tag: Option<ValTag>) -> Option<Val> {
    match val {
        WireVal::Bool(b) => Some(Val::bool(b)),
        WireVal::I32(n) => match existing_tag {
            Some(ValTag::U32) => Some(Val::u32(n.max(0) as u32)),
            Some(ValTag::Fixed) => Some(Val::fixed(Fixed::from_int(n))),
            Some(ValTag::F32) => Some(Val::f32(n as f32)),
            _ => Some(Val::i32(n)),
        },
        WireVal::FixedBits(bits) => {
            let fx = Fixed::from_bits(bits);
            match existing_tag {
                Some(ValTag::F32) => Some(Val::f32(fx.to_f32())),
                Some(ValTag::I32) => Some(Val::i32(fx.to_int())),
                _ => Some(Val::fixed(fx)),
            }
        }
        WireVal::Str(raw) => {
            // Fallback string parser for callers without type info.
            let s = raw.trim();
            if s == "true" {
                return Some(Val::bool(true));
            }
            if s == "false" {
                return Some(Val::bool(false));
            }
            if matches!(existing_tag, Some(ValTag::Fixed))
                && let Ok(f) = s.parse::<f32>()
            {
                return Some(Val::fixed(Fixed::from_f32(f)));
            }
            if let Ok(n) = s.parse::<i32>() {
                return wire_val_to_vm(WireVal::I32(n), existing_tag);
            }
            if let Ok(f) = s.parse::<f32>() {
                return Some(Val::fixed(Fixed::from_f32(f)));
            }
            None
        }
    }
}
