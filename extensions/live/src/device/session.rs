//! Session handshake, ping/pong, playback scaling, and periodic telemetry service.

use alloc::boxed::Box;
use alloc::string::String;
#[cfg(feature = "vm")]
use alloc::vec::Vec;

use mirui::app::{App, RendererFactory, StepOutcome};
use mirui::render::RenderError;
use mirui::surface::Surface;
use mirui::ui::widgets::text::BoundedSliceWriter;
#[cfg(feature = "vm")]
use mirui_schema::api::ApiDescription;

use super::LiveLimits;
use super::channel::DeviceTx;
use super::logs::LogRelay;
#[cfg(feature = "vm")]
use crate::wire::{ApiDescPage, CapsManifest, QueryApiDesc, QueryCaps};
use crate::wire::{
    Caps, DeviceDisplay, DeviceShell, DisplayChanged, FirmwareMeta, FrameHeader, Hello, LiveLink,
    PROTOCOL_VERSION, Ping, Pong, QueryLogHistory, RenderStatus, RuntimeMode, SetPlayback,
    SetPowerLevel, StatusCode, Telemetry, Welcome, WireColorFormat, WireMessage, WireReader,
    encode_message,
};

// Gate every access. An empty Option alone can keep the relay and its
// formatters linked even when the application compiles out logging.
const LOGS_ENABLED: bool = mirui::core::log::STATIC_MAX_LEVEL != 0;

pub(crate) type FreeHeapFn = Box<dyn Fn() -> usize>;

pub(crate) struct SessionService {
    pub(super) hello_seq: Option<u16>,
    pub(super) session: u32,
    pub(super) max_chunk: u16,
    logs: Option<LogRelay>,
    render_error: Option<RenderError>,
    render_status_pending: bool,
    pub(super) page_limit: u16,
    device_name: String,
    runtime_mode: RuntimeMode,
    firmware_meta: FirmwareMeta,
    shell: Option<DeviceShell>,
    last_display: Option<DeviceDisplay>,
    saved_inhibit_deep_sleep: Option<bool>,
    #[cfg(feature = "vm")]
    has_pin_store: bool,
    #[cfg(feature = "vm")]
    exported_apis: Vec<&'static ApiDescription>,
    free_heap_fn: Option<FreeHeapFn>,
    paused: bool,
    time_scale_x100: u16,
    sim_clock_ns: u64,
    last_tick_ns: u64,
    last_frame_us: u32,
    fps_frames: u32,
    fps_window_ms: u64,
    fps_x10: u16,
    last_telemetry_ms: u64,
}

impl SessionService {
    pub(crate) fn new() -> Self {
        Self {
            hello_seq: None,
            session: 0,
            max_chunk: 0,
            logs: None,
            render_error: None,
            render_status_pending: false,
            page_limit: u16::MAX,
            device_name: String::from("mirui-device"),
            runtime_mode: RuntimeMode::Aot,
            firmware_meta: FirmwareMeta::default(),
            shell: None,
            last_display: None,
            saved_inhibit_deep_sleep: None,
            #[cfg(feature = "vm")]
            has_pin_store: false,
            #[cfg(feature = "vm")]
            exported_apis: Vec::new(),
            free_heap_fn: None,
            paused: false,
            time_scale_x100: 100,
            sim_clock_ns: 0,
            last_tick_ns: 0,
            last_frame_us: 0,
            fps_frames: 0,
            fps_window_ms: 0,
            fps_x10: 0,
            last_telemetry_ms: 0,
        }
    }

    pub(super) fn attach_logs(&mut self) {
        if LOGS_ENABLED {
            self.logs
                .get_or_insert_with(LogRelay::new)
                .reset(self.hello_seq.is_some());
        }
    }

    pub(super) fn record_log_history(&self, level: u8, msg: &str) {
        if LOGS_ENABLED && let Some(logs) = &self.logs {
            logs.record_external(level, msg);
        }
    }

    pub(super) fn poll_logs<L: LiveLink>(&mut self, tx: &mut DeviceTx<'_, L>, now_ms: u64) {
        if LOGS_ENABLED
            && self.hello_seq.is_some()
            && let Some(logs) = &mut self.logs
        {
            logs.poll(tx, now_ms);
        }
    }

    pub(crate) fn set_device_name(&mut self, name: String) {
        self.device_name = name;
    }

    pub(crate) fn set_runtime_mode(&mut self, mode: RuntimeMode) {
        self.runtime_mode = mode;
    }

    pub(crate) fn set_firmware_meta(&mut self, meta: FirmwareMeta) {
        self.firmware_meta = meta;
    }

    pub(crate) fn render_error(&self) -> Option<RenderError> {
        self.render_error
    }

    pub(crate) fn set_shell(&mut self, shell: DeviceShell) {
        self.shell = Some(shell);
    }

    #[cfg(feature = "vm")]
    pub(crate) fn set_has_pin_store(&mut self, enabled: bool) {
        self.has_pin_store = enabled;
    }

    pub(crate) fn apply_debug_power_policy<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
    ) {
        if self.hello_seq.is_some()
            && let Some(policy) = app.world.resource_mut::<mirui::app::power::PowerPolicy>()
        {
            self.saved_inhibit_deep_sleep
                .get_or_insert(policy.inhibit_deep_sleep);
            policy.inhibit_deep_sleep = true;
        }
    }

    pub(crate) fn end_session<B: Surface, F: RendererFactory<B>>(&mut self, app: &mut App<B, F>) {
        self.hello_seq = None;
        self.last_display = None;
        if let Some(prev) = self.saved_inhibit_deep_sleep.take()
            && let Some(policy) = app.world.resource_mut::<mirui::app::power::PowerPolicy>()
        {
            policy.inhibit_deep_sleep = prev;
        }
    }

    #[cfg(feature = "vm")]
    pub(crate) fn export_api_description(&mut self, desc: &'static ApiDescription) {
        if desc.namespace.is_empty() || desc.namespace == "lang" {
            return;
        }
        if let Some(slot) = self
            .exported_apis
            .iter_mut()
            .find(|existing| existing.namespace == desc.namespace)
        {
            *slot = desc;
        } else {
            self.exported_apis.push(desc);
        }
    }

    pub(crate) fn set_free_heap_fn(&mut self, f: impl Fn() -> usize + 'static) {
        self.free_heap_fn = Some(Box::new(f));
    }

    pub(crate) fn free_heap_opt(&self) -> Option<usize> {
        self.free_heap_fn.as_ref().map(|f| f())
    }

    pub(crate) fn free_heap_u32(&self) -> u32 {
        self.free_heap_opt().unwrap_or(0) as u32
    }

    pub(crate) fn is_paused(&self) -> bool {
        self.paused
    }

    pub(crate) fn record_frame_us(&mut self, frame_us: u32) {
        self.last_frame_us = frame_us;
    }

    pub(crate) fn should_step(&self, now_ns: u64, force_render: bool, limits: &LiveLimits) -> bool {
        force_render || now_ns.saturating_sub(self.last_tick_ns) >= limits.frame_interval_ns
    }

    pub(crate) fn advance_sim_clock(&mut self, now_ns: u64) -> u64 {
        let dt_ns = now_ns.saturating_sub(self.last_tick_ns);
        self.last_tick_ns = now_ns;
        if !self.paused {
            let capped_ns = dt_ns.min(100_000_000);
            let scaled = (capped_ns / 100).saturating_mul(u64::from(self.time_scale_x100));
            self.sim_clock_ns = self.sim_clock_ns.saturating_add(scaled);
        }
        self.sim_clock_ns
    }

    pub(crate) fn record_step(&mut self, result: Result<StepOutcome, RenderError>) {
        match result {
            Ok(StepOutcome::Idle | StepOutcome::Quit) => return,
            Ok(StepOutcome::Presented) => self.fps_frames = self.fps_frames.saturating_add(1),
            Err(RenderError::SurfaceUnavailable | RenderError::ResourcePending) => return,
            Err(_) => {}
        }
        if result.err() != self.render_error {
            self.render_error = result.err();
            self.render_status_pending = true;
        }
    }

    pub(crate) fn emit_render_status<L: LiveLink>(&mut self, tx: &mut DeviceTx<'_, L>) {
        if self.render_status_pending
            && let Some(seq) = self.hello_seq
        {
            self.render_status_pending = send_render_status(tx, seq, self.render_error).is_err();
        }
    }

    fn snapshot_display<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &App<B, F>,
    ) -> DeviceDisplay {
        let viewport = app.viewport();
        let (logical_w, logical_h) = viewport.logical_size();
        let scale_q8 = u16::try_from(viewport.scale().to_bits().max(1)).unwrap_or(u16::MAX);
        let color_format = WireColorFormat::from(app.backend.display_info().format);
        let rotation = app.display_rotation() as u8;
        let insets = app.backend.safe_area_insets();
        let clamp_inset =
            |v: mirui::types::Fixed| v.round().to_int().clamp(0, i32::from(u16::MAX)) as u16;
        let safe_insets = [
            clamp_inset(insets.top),
            clamp_inset(insets.right),
            clamp_inset(insets.bottom),
            clamp_inset(insets.left),
        ];
        let screen_radius = clamp_inset(app.backend.screen_radius());
        let bezel = app.backend.screen_insets();
        let screen_insets = [
            clamp_inset(bezel.top),
            clamp_inset(bezel.right),
            clamp_inset(bezel.bottom),
            clamp_inset(bezel.left),
        ];
        DeviceDisplay {
            logical_w,
            logical_h,
            scale_q8,
            color_format,
            rotation,
            safe_insets,
            screen_radius,
            screen_insets,
        }
    }

    pub(crate) fn maybe_emit_display_changed<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &App<B, F>,
        tx: &mut DeviceTx<'_, L>,
    ) {
        let Some(seq) = self.hello_seq else {
            return;
        };
        let current = self.snapshot_display(app);
        if self.last_display == Some(current) {
            return;
        }
        if tx.try_send(seq, &DisplayChanged::from_display(current)) {
            self.last_display = Some(current);
        }
    }

    pub(crate) fn maybe_emit_telemetry<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        now_ms: u64,
        limits: &LiveLimits,
        reloads: u16,
        mirx_bytes: u32,
        xray_on: bool,
    ) {
        let fps_elapsed = now_ms.saturating_sub(self.fps_window_ms);
        if fps_elapsed >= 1000 {
            self.fps_x10 =
                ((self.fps_frames.saturating_mul(10_000)) / (fps_elapsed as u32).max(1)) as u16;
            self.fps_frames = 0;
            self.fps_window_ms = now_ms;
        }
        if limits.telemetry_interval_ms > 0
            && now_ms.saturating_sub(self.last_telemetry_ms)
                >= u64::from(limits.telemetry_interval_ms)
        {
            self.last_telemetry_ms = now_ms;
            tx.send(
                0,
                &Telemetry {
                    free_heap: self.free_heap_u32(),
                    fps_x10: self.fps_x10,
                    reloads,
                    last_frame_us: self.last_frame_us,
                    mirx_bytes,
                    xray_on,
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &mut App<B, F>,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        limits: &LiveLimits,
        reloads: u16,
        xray_on: bool,
        active_mirx: (u32, u32),
        extra_caps: Caps,
    ) -> bool {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            Hello::ID => {
                if LOGS_ENABLED && let Some(logs) = &mut self.logs {
                    logs.reset(false);
                }
                if let Some(msg) = Hello::decode_body(&mut r).filter(|_| r.remaining().is_empty()) {
                    let display = self.snapshot_display(app);
                    let link_max = tx.max_frame_bytes().min(usize::from(u16::MAX)) as u16;
                    let max_frame = link_max.min(msg.max_frame.max(64));
                    let max_chunk = limits
                        .max_chunk_bytes
                        .min(max_frame.saturating_sub(16).max(32));
                    let window_size = limits.window_size.min(msg.window_size.max(1)).max(1);
                    let mut caps = supported_caps(self.runtime_mode).union(extra_caps);
                    if LOGS_ENABLED && self.logs.is_some() {
                        caps = caps.union(Caps::LOG_HISTORY);
                    }
                    if limits.max_trace_budget > 0 {
                        caps = caps.union(Caps::PERF_TRACE);
                    }
                    let page_limit = max_frame.min(msg.max_frame);
                    let compatible = msg.compatible();
                    let session = self.session.wrapping_add(1).max(1);
                    #[cfg(feature = "vm")]
                    if compatible
                        && usize::from(page_limit) > CapsManifest::HEADER
                        && app.world.resource::<mirvm::VmRuntime>().is_some()
                    {
                        caps = caps.union(Caps::NATIVE_MANIFEST);
                    }
                    #[cfg(feature = "vm")]
                    if self.has_pin_store {
                        caps = caps.union(Caps::PIN_MODULE);
                    }
                    let max_module_bytes = if self.runtime_mode == RuntimeMode::Mrvm {
                        limits.max_module_bytes as u32
                    } else {
                        0
                    };
                    let sent = tx.try_send(
                        hdr.seq,
                        &Welcome {
                            session: if compatible { session } else { 0 },
                            proto_version: PROTOCOL_VERSION,
                            viewport_w: display.logical_w,
                            viewport_h: display.logical_h,
                            max_frame,
                            max_chunk,
                            max_module_bytes,
                            window_size,
                            caps,
                            free_heap: self.free_heap_u32(),
                            device_name: &self.device_name,
                            scale_q8: display.scale_q8,
                            color_format: display.color_format,
                            rotation: display.rotation,
                            safe_insets: display.safe_insets,
                            screen_radius: display.screen_radius,
                            screen_insets: display.screen_insets,
                            shell: self.shell,
                            active_mirx_len: active_mirx.0,
                            active_mirx_crc32: active_mirx.1,
                            runtime_mode: self.runtime_mode,
                            fw_version: self.firmware_meta.version,
                            fw_build: self.firmware_meta.build,
                        },
                    );
                    if compatible && sent {
                        self.session = session;
                        self.max_chunk = max_chunk;
                        self.page_limit = page_limit;
                        self.hello_seq = Some(hdr.seq);
                        self.last_display = Some(display);
                        // Inhibit automatic DeepSleep while an active Live-Link debug session is attached.
                        if let Some(policy) =
                            app.world.resource_mut::<mirui::app::power::PowerPolicy>()
                        {
                            self.saved_inhibit_deep_sleep
                                .get_or_insert(policy.inhibit_deep_sleep);
                            policy.inhibit_deep_sleep = true;
                        }
                        if LOGS_ENABLED && let Some(logs) = &mut self.logs {
                            logs.reset(true);
                        }
                        self.render_status_pending = self.render_error.is_some();
                    }
                }
                true
            }
            #[cfg(feature = "vm")]
            QueryCaps::ID => {
                let result = (|| {
                    let query = QueryCaps::decode_body(&mut r).ok_or(StatusCode::InvalidPayload)?;
                    let hello = self.hello_seq.ok_or(StatusCode::Unsupported)?;
                    if usize::from(self.page_limit) <= CapsManifest::HEADER {
                        return Err(StatusCode::Unsupported);
                    }
                    if query.hello_seq != hello {
                        return Err(StatusCode::OutOfOrder);
                    }
                    let vm = app
                        .world
                        .resource::<mirvm::VmRuntime>()
                        .ok_or(StatusCode::Unsupported)?;
                    super::capabilities::reply(
                        tx,
                        hdr.seq,
                        query,
                        vm.registry.natives(),
                        app.factory.supports_projective(),
                        &self.exported_apis,
                    )
                })();
                if let Err(status) = result {
                    tx.ack(hdr.seq, QueryCaps::ID, status, 0);
                }
                true
            }
            #[cfg(feature = "vm")]
            QueryApiDesc::ID => {
                let result = (|| {
                    let query =
                        QueryApiDesc::decode_body(&mut r).ok_or(StatusCode::InvalidPayload)?;
                    let hello = self.hello_seq.ok_or(StatusCode::Unsupported)?;
                    if usize::from(self.page_limit) <= ApiDescPage::HEADER {
                        return Err(StatusCode::Unsupported);
                    }
                    if query.hello_seq != hello {
                        return Err(StatusCode::OutOfOrder);
                    }
                    let vm = app
                        .world
                        .resource::<mirvm::VmRuntime>()
                        .ok_or(StatusCode::Unsupported)?;
                    let desc = self
                        .exported_apis
                        .iter()
                        .copied()
                        .find(|desc| {
                            desc.namespace == query.namespace
                                && vm.registry.natives().installed().any(|api| {
                                    let dep = api.dependency();
                                    dep.namespace == desc.namespace
                                        && dep.version == desc.version
                                        && dep.fingerprint == desc.fingerprint
                                })
                        })
                        .ok_or(StatusCode::NotFound)?;
                    super::capabilities::reply_api_desc(tx, hdr.seq, query, desc)
                })();
                if let Err(status) = result {
                    tx.ack(hdr.seq, QueryApiDesc::ID, status, 0);
                }
                true
            }
            Ping::ID => {
                if let Some(msg) = Ping::decode_body(&mut r) {
                    let (viewport_w, viewport_h) = app.viewport().logical_size();
                    tx.send(
                        hdr.seq,
                        &Pong {
                            timestamp_ms: msg.timestamp_ms,
                            viewport_w,
                            viewport_h,
                            free_heap: self.free_heap_u32(),
                            fps_x10: self.fps_x10,
                            reloads,
                            xray_on,
                        },
                    );
                }
                true
            }
            SetPlayback::ID => {
                if let Some(msg) = SetPlayback::decode_body(&mut r) {
                    self.paused = msg.paused;
                    self.time_scale_x100 = msg.time_scale_x100.min(400);
                    tx.ack(hdr.seq, SetPlayback::ID, StatusCode::Ok, 0);
                }
                true
            }
            QueryLogHistory::ID => {
                if QueryLogHistory::decode_body(&mut r).is_none() {
                    tx.ack(hdr.seq, QueryLogHistory::ID, StatusCode::InvalidPayload, 0);
                } else if LOGS_ENABLED && let Some(logs) = &self.logs {
                    logs.replay_history(tx, hdr.seq);
                } else {
                    tx.ack(hdr.seq, QueryLogHistory::ID, StatusCode::Unsupported, 0);
                }
                true
            }
            SetPowerLevel::ID => {
                let status = match SetPowerLevel::decode_body(&mut r)
                    .and_then(|msg| mirui::app::power::PowerLevel::from_u8(msg.level))
                {
                    Some(level) => {
                        app.set_power_level(level);
                        StatusCode::Ok
                    }
                    None => StatusCode::InvalidPayload,
                };
                tx.ack(hdr.seq, SetPowerLevel::ID, status, 0);
                true
            }
            _ => false,
        }
    }
}

const fn supported_caps(mode: RuntimeMode) -> Caps {
    let base = Caps::XRAY_OVERLAY
        .union(Caps::REMOTE_INPUT)
        .union(Caps::COLOR_TOKENS)
        .union(Caps::LAYOUT_MIRROR)
        .union(Caps::PLAYBACK)
        .union(Caps::LOCALE)
        .union(Caps::MULTI_TARGET)
        .union(Caps::PERF_STATS)
        .union(Caps::NODE_INSPECT);
    match mode {
        RuntimeMode::Aot => base,
        RuntimeMode::Mrvm => base
            .union(Caps::HOT_RELOAD)
            .union(Caps::MODEL_MIRROR)
            .union(Caps::DELTA_TRANSFER),
    }
}

// Only a transition needs formatting. Keep the scratch off the frame path
// and fit the diagnostic inside the currently negotiated frame.
#[cold]
#[inline(never)]
fn send_render_status<L: LiveLink>(
    tx: &mut DeviceTx<'_, L>,
    seq: u16,
    error: Option<RenderError>,
) -> Result<(), StatusCode> {
    tx.send_encoded(|frame| {
        let mut buffer = [0; 112];
        let mut writer = BoundedSliceWriter::new(&mut buffer);
        if let Some(error) = error {
            use core::fmt::Write;
            write!(writer, "{error:?}").map_err(|_| StatusCode::TooLarge)?;
        }
        let text = writer.as_str();
        let end = text.floor_char_boundary(frame.len().saturating_sub(4));
        if error.is_some() && end == 0 {
            return Err(StatusCode::TooLarge);
        }
        encode_message(
            seq,
            &RenderStatus {
                error: &text[..end],
            },
            frame,
        )
        .ok_or(StatusCode::TooLarge)
    })
}
