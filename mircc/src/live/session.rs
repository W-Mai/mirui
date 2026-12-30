//! Unified Live-Link host session abstraction supporting both direct Serial/TCP
//! links (`mirui_live::host::HostClient`) and multiplexed Studio Bridge WebSocket
//! sessions (`ws://...`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mirui_live::host::{
    BoxedLink, DeviceInfo, DeviceLayoutSnapshot, HostClient, HostEvent, OwnedWireVal,
    TransportRegistry, UploadKind,
};
use mirui_live::wire::{
    Caps, DeviceDisplay, DeviceLayoutNode, DeviceShell, LiveLink, PointerEventKind, QueryModels,
    SelectPreview, ShellFittings, ShellKind, WireColorFormat, WireMessage, WireVal,
    XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED, XRAY_FLAG_SHOW_PADDING, XrayRect, XrayState, crc32,
};
use serde_json::{Value, json};

use super::ws::{WsClient, base64_decode, base64_encode};

pub const DEFAULT_BRIDGE_WS_URL: &str = "ws://127.0.0.1:4174";
const MAX_CACHED_BASE_BUNDLES: usize = 4;

/// A single mirrored model field value reported by the device.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFieldEvent {
    pub slot: u32,
    pub field_idx: u16,
    pub kind: String,
    pub value: Value,
}

/// Parameters for uploading a `.mirx` bundle to a connected device.
#[derive(Clone, Copy, Debug)]
pub struct UploadRequest<'a> {
    pub token: &'a str,
    pub bytes: &'a [u8],
    pub preview_idx: u16,
    pub dark: bool,
    pub theme: &'a str,
    pub force_full: bool,
}

/// Result and wire-transfer accounting of a module upload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadOutcome {
    pub ok: bool,
    pub load_ms: u16,
    pub free_heap: u32,
    pub preview_count: u16,
    pub msg: String,
    pub kind: UploadKind,
    pub target_bytes: usize,
    pub wire_bytes: usize,
}

impl UploadOutcome {
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            UploadKind::Full => "full",
            UploadKind::DeltaFullBase => "delta_full",
            UploadKind::DeltaChunkBase => "delta_chunks",
        }
    }
}

/// Streaming events received asynchronously from the device.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveStreamEvent {
    Log {
        level: u8,
        msg: String,
    },
    Telemetry {
        free_heap: u32,
        fps_x10: u16,
        reloads: u16,
        last_frame_us: u32,
        mirx_bytes: u32,
        xray_on: bool,
    },
    ModelDelta(ModelFieldEvent),
    RenderStatus {
        error: Option<String>,
    },
    DisplayChanged(DeviceDisplay),
}

/// Transport-agnostic session interface shared by all `mirui-live` / `mircc live` commands.
pub trait LiveSession {
    fn device_info(&self) -> &DeviceInfo;
    fn transport_label(&self) -> &str;
    fn query_caps(&mut self, timeout: Duration) -> Result<Vec<u8>, String>;
    fn query_api_desc(&mut self, namespace: &str, timeout: Duration) -> Result<Vec<u8>, String>;
    fn query_layout(&mut self, timeout: Duration) -> Result<DeviceLayoutSnapshot, String>;
    fn query_models(&mut self, timeout: Duration) -> Result<Vec<ModelFieldEvent>, String>;
    fn upload_mirx(&mut self, req: UploadRequest<'_>) -> Result<UploadOutcome, String>;
    fn pin_module(&mut self, pin: bool, timeout: Duration) -> Result<u32, String>;
    fn select_preview(&mut self, index: u16, timeout: Duration) -> Result<(), String>;
    fn send_pointer(&mut self, kind: PointerEventKind, x: i16, y: i16) -> Result<(), String>;
    fn set_power_level(&mut self, level: u8) -> Result<(), String>;
    fn set_theme(&mut self, dark: bool, theme: &str) -> Result<(), String>;
    fn set_color_token(&mut self, name: &str, rgba: [u8; 4]) -> Result<(), String>;
    fn reset_color_tokens(&mut self) -> Result<(), String>;
    fn set_locale(&mut self, tag: &str) -> Result<(), String>;
    fn set_xray(&mut self, state: &XrayState) -> Result<(), String>;
    fn set_playback(&mut self, paused: bool, time_scale: f32) -> Result<(), String>;
    fn set_model_field(
        &mut self,
        slot: u32,
        field_idx: u16,
        value: &str,
        kind: &str,
    ) -> Result<(), String>;
    fn poll_events(
        &mut self,
        timeout: Duration,
        out: &mut Vec<LiveStreamEvent>,
    ) -> Result<(), String>;
}

/// Convert an [`OwnedWireVal`] into `(kind_label, json_value)`.
fn owned_wire_val_to_json(v: &OwnedWireVal) -> (String, Value) {
    match v {
        OwnedWireVal::Bool(b) => ("Bool".into(), json!(b)),
        OwnedWireVal::I32(n) => ("I32".into(), json!(n)),
        OwnedWireVal::FixedBits(bits) => ("Fixed".into(), json!(f64::from(*bits) / 256.0)),
        OwnedWireVal::Str(s) => ("Str".into(), json!(s)),
    }
}

/// Parse a CLI string + optional type hint into a [`WireVal`], matching Bridge semantics.
pub(crate) fn parse_typed_wire_val<'a>(kind: &str, raw: &'a str) -> WireVal<'a> {
    let s = raw.trim();
    let k = kind.trim();
    if k.eq_ignore_ascii_case("string")
        || k.eq_ignore_ascii_case("str")
        || k.eq_ignore_ascii_case("textdocument")
        || k.eq_ignore_ascii_case("text_document")
    {
        return WireVal::Str(raw);
    }
    if k.eq_ignore_ascii_case("bool") {
        return WireVal::Bool(s.eq_ignore_ascii_case("true") || s == "1");
    }
    if k.eq_ignore_ascii_case("i8")
        || k.eq_ignore_ascii_case("i16")
        || k.eq_ignore_ascii_case("i32")
        || k.eq_ignore_ascii_case("isize")
    {
        return s
            .parse::<i32>()
            .map(WireVal::I32)
            .unwrap_or(WireVal::Str(s));
    }
    if k.eq_ignore_ascii_case("u8")
        || k.eq_ignore_ascii_case("u16")
        || k.eq_ignore_ascii_case("u32")
        || k.eq_ignore_ascii_case("usize")
    {
        return s
            .parse::<u32>()
            .ok()
            .and_then(|n| i32::try_from(n).ok())
            .map(WireVal::I32)
            .unwrap_or(WireVal::Str(s));
    }
    if k.eq_ignore_ascii_case("fixed") {
        return s
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(|f| WireVal::FixedBits((f * 256.0).round() as i32))
            .unwrap_or(WireVal::Str(s));
    }
    if !k.is_empty() {
        return WireVal::Str(s);
    }
    if s.eq_ignore_ascii_case("true") {
        WireVal::Bool(true)
    } else if s.eq_ignore_ascii_case("false") {
        WireVal::Bool(false)
    } else if let Ok(n) = s.parse::<i32>() {
        WireVal::I32(n)
    } else if let Ok(f) = s.parse::<f64>()
        && f.is_finite()
    {
        WireVal::FixedBits((f * 256.0).round() as i32)
    } else {
        WireVal::Str(raw)
    }
}

fn base_cache_path(cache_root: &Path, len: u32, digest: u32) -> PathBuf {
    cache_root
        .join("base")
        .join(format!("{len}-{digest:08x}.mirx"))
}

fn load_cached_base(cache_root: &Path, len: u32, digest: u32) -> Option<Vec<u8>> {
    if len == 0 {
        return None;
    }
    let path = base_cache_path(cache_root, len, digest);
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() as u32 == len && crc32(&bytes) == digest {
        Some(bytes)
    } else {
        None
    }
}

fn store_cached_base(cache_root: &Path, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let base_dir = cache_root.join("base");
    if std::fs::create_dir_all(&base_dir).is_err() {
        return;
    }
    let digest = crc32(bytes);
    let final_path = base_cache_path(cache_root, bytes.len() as u32, digest);
    let tmp_path = base_dir.join(format!(".tmp-{}-{digest:08x}", std::process::id()));
    if std::fs::write(&tmp_path, bytes).is_ok() {
        let _ = std::fs::rename(&tmp_path, &final_path);
    } else {
        let _ = std::fs::remove_file(&tmp_path);
    }
    if let Ok(entries) = std::fs::read_dir(&base_dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|entry| {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) != Some("mirx") {
                    return None;
                }
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((modified, p))
            })
            .collect();
        if files.len() > MAX_CACHED_BASE_BUNDLES {
            files.sort_by_key(|(mtime, _)| *mtime);
            let remove_count = files.len() - MAX_CACHED_BASE_BUNDLES;
            for (_, path) in files.into_iter().take(remove_count) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Direct Live-Link session backed by [`HostClient<L>`].
pub struct DirectSession<L: LiveLink> {
    client: HostClient<L>,
    info: DeviceInfo,
    label: String,
    cache_root: Option<PathBuf>,
    pending: VecDeque<LiveStreamEvent>,
}

impl<L: LiveLink> DirectSession<L>
where
    L::Error: std::fmt::Display,
{
    /// Wrap an already-created [`HostClient`], performing `Hello`/`Welcome` if needed
    /// and seeding the local base `.mirx` cache for cross-invocation differential uploads.
    pub fn from_host_client(
        mut client: HostClient<L>,
        label: impl Into<String>,
        timeout: Duration,
        cache_root: Option<PathBuf>,
    ) -> Result<Self, String> {
        let info = match client.device_info().cloned() {
            Some(existing) => existing,
            None => client.hello(timeout).map_err(|e| e.to_string())?,
        };
        if let Some(root) = cache_root.as_deref()
            && info.active_mirx_len > 0
            && let Some(base) = load_cached_base(root, info.active_mirx_len, info.active_mirx_crc32)
        {
            client.seed_base_mirx(base);
        }
        Ok(Self {
            client,
            info,
            label: label.into(),
            cache_root,
            pending: VecDeque::new(),
        })
    }

    pub fn client_mut(&mut self) -> &mut HostClient<L> {
        &mut self.client
    }

    fn classify_event(&mut self, ev: HostEvent) -> Option<HostEvent> {
        match ev {
            HostEvent::Log { level, msg } => {
                self.pending.push_back(LiveStreamEvent::Log { level, msg });
                None
            }
            HostEvent::Telemetry {
                free_heap,
                fps_x10,
                reloads,
                last_frame_us,
                mirx_bytes,
                xray_on,
            } => {
                self.info.free_heap = free_heap;
                self.pending.push_back(LiveStreamEvent::Telemetry {
                    free_heap,
                    fps_x10,
                    reloads,
                    last_frame_us,
                    mirx_bytes,
                    xray_on,
                });
                None
            }
            HostEvent::ModelDelta {
                slot,
                field_idx,
                value,
            } => {
                let (kind, val) = owned_wire_val_to_json(&value);
                self.pending
                    .push_back(LiveStreamEvent::ModelDelta(ModelFieldEvent {
                        slot,
                        field_idx,
                        kind,
                        value: val,
                    }));
                None
            }
            HostEvent::RenderStatus { error } => {
                self.pending
                    .push_back(LiveStreamEvent::RenderStatus { error });
                None
            }
            HostEvent::DisplayChanged(display) => {
                self.info.viewport_w = display.logical_w;
                self.info.viewport_h = display.logical_h;
                self.info.scale_q8 = display.scale_q8;
                self.info.color_format = display.color_format;
                self.info.rotation = display.rotation;
                self.info.safe_insets = display.safe_insets;
                self.info.screen_radius = display.screen_radius;
                self.info.screen_insets = display.screen_insets;
                self.pending
                    .push_back(LiveStreamEvent::DisplayChanged(display));
                None
            }
            other => Some(other),
        }
    }
}

impl<L: LiveLink> LiveSession for DirectSession<L>
where
    L::Error: std::fmt::Display,
{
    fn device_info(&self) -> &DeviceInfo {
        &self.info
    }

    fn transport_label(&self) -> &str {
        &self.label
    }

    fn query_caps(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        self.client.query_caps(timeout).map_err(|e| e.to_string())
    }

    fn query_api_desc(&mut self, namespace: &str, timeout: Duration) -> Result<Vec<u8>, String> {
        self.client
            .query_api_desc(namespace, timeout)
            .map_err(|e| e.to_string())
    }

    fn query_layout(&mut self, timeout: Duration) -> Result<DeviceLayoutSnapshot, String> {
        self.client.query_layout().map_err(|e| e.to_string())?;
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(ev) = self.client.pop_event().map_err(|e| e.to_string())? {
                if let Some(HostEvent::LayoutSnapshot(snap)) = self.classify_event(ev) {
                    return Ok(snap);
                }
            }
            if Instant::now() >= deadline {
                return Err("timed out waiting for device layout snapshot".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn query_models(&mut self, timeout: Duration) -> Result<Vec<ModelFieldEvent>, String> {
        let mut drained = Vec::new();
        self.client
            .drain_events(&mut drained)
            .map_err(|e| e.to_string())?;
        for ev in drained {
            let _ = self.classify_event(ev);
        }
        let seq = self.client.query_models().map_err(|e| e.to_string())?;
        let (status, _) = self
            .client
            .wait_ack(seq, QueryModels::ID, timeout)
            .map_err(|e| e.to_string())?;
        if !status.is_ok() {
            return Err(format!("QueryModels rejected ({status:?})"));
        }
        let mut events = Vec::new();
        self.client
            .drain_events(&mut events)
            .map_err(|e| e.to_string())?;
        let mut models = Vec::new();
        for ev in events {
            match ev {
                HostEvent::ModelDelta {
                    slot,
                    field_idx,
                    value,
                } => {
                    let (kind, val) = owned_wire_val_to_json(&value);
                    models.push(ModelFieldEvent {
                        slot,
                        field_idx,
                        kind,
                        value: val,
                    });
                }
                other => {
                    let _ = self.classify_event(other);
                }
            }
        }
        Ok(models)
    }

    fn upload_mirx(&mut self, req: UploadRequest<'_>) -> Result<UploadOutcome, String> {
        let token = if req.token.is_empty() {
            "playground"
        } else {
            req.token
        };
        let res = if req.force_full {
            self.client
                .upload_module_full(token, req.bytes, req.preview_idx, req.dark, req.theme)
        } else {
            self.client
                .upload_module(token, req.bytes, req.preview_idx, req.dark, req.theme)
        }
        .map_err(|e| e.to_string())?;

        let stats = self.client.last_upload_stats();
        let (kind, target_bytes, wire_bytes) = match stats {
            Some(s) => (s.kind, s.target_bytes, s.wire_bytes),
            None => (UploadKind::Full, req.bytes.len(), req.bytes.len()),
        };

        match res {
            HostEvent::ModuleStatus {
                ok,
                load_ms,
                free_heap,
                preview_count,
                msg,
            } => {
                if ok {
                    self.info.free_heap = free_heap;
                    self.info.active_mirx_len = req.bytes.len() as u32;
                    self.info.active_mirx_crc32 = crc32(req.bytes);
                    if let Some(root) = self.cache_root.as_deref() {
                        store_cached_base(root, req.bytes);
                    }
                }
                Ok(UploadOutcome {
                    ok,
                    load_ms,
                    free_heap,
                    preview_count,
                    msg,
                    kind,
                    target_bytes,
                    wire_bytes,
                })
            }
            other => Err(format!("unexpected upload reply: {other:?}")),
        }
    }

    fn pin_module(&mut self, pin: bool, timeout: Duration) -> Result<u32, String> {
        let (status, bytes) = self
            .client
            .pin_module_wait(pin, timeout)
            .map_err(|e| e.to_string())?;
        if !status.is_ok() {
            return Err(format!("PinModule rejected ({status:?})"));
        }
        Ok(bytes)
    }

    fn select_preview(&mut self, index: u16, timeout: Duration) -> Result<(), String> {
        let seq = self
            .client
            .select_preview(index)
            .map_err(|e| e.to_string())?;
        let (status, _) = self
            .client
            .wait_ack(seq, SelectPreview::ID, timeout)
            .map_err(|e| e.to_string())?;
        if !status.is_ok() {
            return Err(format!("SelectPreview rejected ({status:?})"));
        }
        Ok(())
    }

    fn send_pointer(&mut self, kind: PointerEventKind, x: i16, y: i16) -> Result<(), String> {
        self.client
            .send_pointer(kind, x, y)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_power_level(&mut self, level: u8) -> Result<(), String> {
        self.client
            .set_power_level(level)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_theme(&mut self, dark: bool, theme: &str) -> Result<(), String> {
        self.client
            .set_theme(dark, theme)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_color_token(&mut self, name: &str, rgba: [u8; 4]) -> Result<(), String> {
        self.client
            .set_color_token(name, rgba)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn reset_color_tokens(&mut self) -> Result<(), String> {
        self.client
            .reset_color_tokens()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_locale(&mut self, tag: &str) -> Result<(), String> {
        self.client
            .set_locale(tag)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_xray(&mut self, state: &XrayState) -> Result<(), String> {
        self.client
            .set_xray(state)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_playback(&mut self, paused: bool, time_scale: f32) -> Result<(), String> {
        self.client
            .set_playback(paused, time_scale)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_model_field(
        &mut self,
        slot: u32,
        field_idx: u16,
        value: &str,
        kind: &str,
    ) -> Result<(), String> {
        let wire = parse_typed_wire_val(kind, value);
        self.client
            .set_model_field(slot, field_idx, wire)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn poll_events(
        &mut self,
        timeout: Duration,
        out: &mut Vec<LiveStreamEvent>,
    ) -> Result<(), String> {
        out.extend(self.pending.drain(..));
        let deadline = Instant::now() + timeout;
        loop {
            let mut batch = Vec::new();
            self.client
                .drain_events(&mut batch)
                .map_err(|e| e.to_string())?;
            for ev in batch {
                let _ = self.classify_event(ev);
            }
            if !self.pending.is_empty() {
                out.extend(self.pending.drain(..));
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Ok(());
            }
            std::thread::sleep(
                Duration::from_millis(5).min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    }
}

fn parse_u16_quad(val: Option<&Value>) -> [u16; 4] {
    let mut out = [0u16; 4];
    if let Some(arr) = val.and_then(|v| v.as_array()) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            *dst = src.as_u64().unwrap_or(0).min(u64::from(u16::MAX)) as u16;
        }
    }
    out
}

fn parse_u8_quad(val: Option<&Value>) -> [u8; 4] {
    let mut out = [0u8; 4];
    if let Some(arr) = val.and_then(|v| v.as_array()) {
        for (dst, src) in out.iter_mut().zip(arr.iter()) {
            *dst = src.as_u64().unwrap_or(0).min(u64::from(u8::MAX)) as u8;
        }
    }
    out
}

fn parse_welcome_json(v: &Value) -> Result<DeviceInfo, String> {
    let color_raw = v.get("color_format").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
    let color_format = WireColorFormat::from_u8(color_raw).unwrap_or(WireColorFormat::Rgba8888);
    let shell = v.get("shell").and_then(|s| s.as_object()).map(|obj| {
        let kind_raw = obj.get("kind").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        DeviceShell {
            kind: ShellKind::from_u8(kind_raw).unwrap_or(ShellKind::None),
            bezel_insets: parse_u16_quad(obj.get("bezel_insets")),
            housing_radius: obj
                .get("housing_radius")
                .and_then(|x| x.as_u64())
                .unwrap_or(0) as u16,
            ring_width: obj.get("ring_width").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
            housing_rgba: parse_u8_quad(obj.get("housing_rgba")),
            accent_rgba: parse_u8_quad(obj.get("accent_rgba")),
            fittings: ShellFittings(
                obj.get("fittings").and_then(|x| x.as_u64()).unwrap_or(0) as u16
            ),
        }
    });
    Ok(DeviceInfo {
        session: v.get("session").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        proto_version: v.get("proto_version").and_then(|x| x.as_u64()).unwrap_or(3) as u8,
        viewport_w: v.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        viewport_h: v.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        max_frame: v.get("max_frame").and_then(|x| x.as_u64()).unwrap_or(300) as u16,
        max_chunk: v.get("max_chunk").and_then(|x| x.as_u64()).unwrap_or(224) as u16,
        max_module_bytes: v
            .get("max_module_bytes")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
        window_size: v.get("window_size").and_then(|x| x.as_u64()).unwrap_or(1) as u8,
        caps: Caps(v.get("caps").and_then(|x| x.as_u64()).unwrap_or(0) as u32),
        free_heap: v.get("free_heap").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        device_name: v
            .get("device_name")
            .and_then(|x| x.as_str())
            .unwrap_or("Unknown")
            .to_string(),
        scale_q8: v.get("scale_q8").and_then(|x| x.as_u64()).unwrap_or(256) as u16,
        color_format,
        rotation: v.get("rotation").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
        safe_insets: parse_u16_quad(v.get("safe_insets")),
        screen_radius: v.get("screen_radius").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
        screen_insets: parse_u16_quad(v.get("screen_insets")),
        shell,
        active_mirx_len: v
            .get("active_mirx_len")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
        active_mirx_crc32: v
            .get("active_mirx_crc32")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
    })
}

/// Multiplexed Live-Link session connected to a running Studio Bridge (`ws://...`).
pub struct BridgeSession {
    ws: WsClient,
    info: DeviceInfo,
    label: String,
    next_request: u32,
    pending: VecDeque<LiveStreamEvent>,
}

impl BridgeSession {
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, String> {
        let mut ws = WsClient::connect(url, timeout)?;
        let deadline = Instant::now() + timeout;
        let mut pending = VecDeque::new();
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err(format!(
                    "timed out waiting for `welcome` from bridge `{url}`"
                ));
            }
            let Some(text) = ws.recv_text(rem)? else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            match v.get("type").and_then(|t| t.as_str()) {
                Some("welcome") => {
                    let info = parse_welcome_json(&v)?;
                    return Ok(Self {
                        ws,
                        info,
                        label: format!("bridge ({url})"),
                        next_request: 1,
                        pending,
                    });
                }
                Some("disconnected") => {
                    return Err(format!("bridge at `{url}` has no connected device"));
                }
                Some("log") => {
                    if let Some(ev) = parse_stream_json(&v) {
                        pending.push_back(ev);
                    }
                }
                _ => {}
            }
        }
    }

    fn alloc_request(&mut self) -> u32 {
        let id = self.next_request;
        self.next_request = self.next_request.wrapping_add(1).max(1);
        id
    }

    fn send_json(&mut self, msg: &Value) -> Result<(), String> {
        self.ws.send_text(&msg.to_string())
    }

    fn handle_unmatched(&mut self, v: &Value) {
        if let Some(ev) = parse_stream_json(v) {
            match &ev {
                LiveStreamEvent::Telemetry { free_heap, .. } => {
                    self.info.free_heap = *free_heap;
                }
                LiveStreamEvent::DisplayChanged(d) => {
                    self.info.viewport_w = d.logical_w;
                    self.info.viewport_h = d.logical_h;
                    self.info.scale_q8 = d.scale_q8;
                    self.info.color_format = d.color_format;
                    self.info.rotation = d.rotation;
                    self.info.safe_insets = d.safe_insets;
                    self.info.screen_radius = d.screen_radius;
                    self.info.screen_insets = d.screen_insets;
                }
                _ => {}
            }
            self.pending.push_back(ev);
        }
    }

    fn wait_reply(
        &mut self,
        expected_type: &str,
        request: u32,
        timeout: Duration,
    ) -> Result<Value, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err(format!(
                    "timed out waiting for `{expected_type}` from bridge"
                ));
            }
            let Some(text) = self.ws.recv_text(rem)? else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let kind = v.get("type").and_then(|t| t.as_str());
            if kind == Some("disconnected") {
                return Err("device disconnected from bridge".into());
            }
            if kind == Some(expected_type)
                && v.get("session").and_then(|s| s.as_u64()) == Some(u64::from(self.info.session))
                && v.get("request").and_then(|r| r.as_u64()) == Some(u64::from(request))
            {
                return Ok(v);
            }
            self.handle_unmatched(&v);
        }
    }
}

fn parse_stream_json(v: &Value) -> Option<LiveStreamEvent> {
    match v.get("type").and_then(|t| t.as_str())? {
        "log" => Some(LiveStreamEvent::Log {
            level: v.get("level").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
            msg: v.get("msg").and_then(|x| x.as_str())?.to_string(),
        }),
        "telemetry" => Some(LiveStreamEvent::Telemetry {
            free_heap: v.get("free_heap").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            fps_x10: (v.get("fps").and_then(|x| x.as_f64()).unwrap_or(0.0) * 10.0).round() as u16,
            reloads: v.get("reloads").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
            last_frame_us: v.get("last_frame_us").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            mirx_bytes: v.get("mirx_bytes").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            xray_on: v.get("xray_on").and_then(|x| x.as_bool()).unwrap_or(false),
        }),
        "model_delta" => Some(LiveStreamEvent::ModelDelta(ModelFieldEvent {
            slot: v.get("slot").and_then(|x| x.as_u64())? as u32,
            field_idx: v.get("field_idx").and_then(|x| x.as_u64())? as u16,
            kind: v
                .get("kind")
                .and_then(|x| x.as_str())
                .unwrap_or("Str")
                .to_string(),
            value: v.get("value").cloned().unwrap_or(Value::Null),
        })),
        "render_status" => Some(LiveStreamEvent::RenderStatus {
            error: v.get("error").and_then(|x| x.as_str()).map(String::from),
        }),
        "display_changed" => {
            let color_raw = v.get("color_format").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
            Some(LiveStreamEvent::DisplayChanged(DeviceDisplay {
                logical_w: v.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                logical_h: v.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                scale_q8: v.get("scale_q8").and_then(|x| x.as_u64()).unwrap_or(256) as u16,
                color_format: WireColorFormat::from_u8(color_raw)
                    .unwrap_or(WireColorFormat::Rgba8888),
                rotation: v.get("rotation").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
                safe_insets: parse_u16_quad(v.get("safe_insets")),
                screen_radius: v.get("screen_radius").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                screen_insets: parse_u16_quad(v.get("screen_insets")),
            }))
        }
        _ => None,
    }
}

impl LiveSession for BridgeSession {
    fn device_info(&self) -> &DeviceInfo {
        &self.info
    }

    fn transport_label(&self) -> &str {
        &self.label
    }

    fn query_caps(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        let request = self.alloc_request();
        self.send_json(&json!({
            "type": "query_caps",
            "session": self.info.session,
            "request": request,
        }))?;
        let reply = self.wait_reply("caps_manifest", request, timeout)?;
        if let Some(err) = reply.get("error").and_then(|e| e.as_str()) {
            return Err(err.to_string());
        }
        let b64 = reply
            .get("manifest_b64")
            .and_then(|s| s.as_str())
            .ok_or_else(|| "missing `manifest_b64` in bridge reply".to_string())?;
        base64_decode(b64)
    }

    fn query_api_desc(&mut self, namespace: &str, timeout: Duration) -> Result<Vec<u8>, String> {
        let request = self.alloc_request();
        self.send_json(&json!({
            "type": "query_api_desc",
            "session": self.info.session,
            "request": request,
            "namespace": namespace,
        }))?;
        let reply = self.wait_reply("api_desc", request, timeout)?;
        if let Some(err) = reply.get("error").and_then(|e| e.as_str()) {
            return Err(err.to_string());
        }
        let b64 = reply
            .get("desc_b64")
            .and_then(|s| s.as_str())
            .ok_or_else(|| "missing `desc_b64` in bridge reply".to_string())?;
        base64_decode(b64)
    }

    fn query_layout(&mut self, timeout: Duration) -> Result<DeviceLayoutSnapshot, String> {
        self.send_json(&json!({ "type": "query_layout" }))?;
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err("timed out waiting for `layout_snapshot` from bridge".into());
            }
            let Some(text) = self.ws.recv_text(rem)? else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if v.get("type").and_then(|t| t.as_str()) == Some("layout_snapshot") {
                let viewport_w = v.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
                let viewport_h = v.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
                let mut nodes = Vec::new();
                if let Some(arr) = v.get("nodes").and_then(|x| x.as_array()) {
                    for n in arr {
                        nodes.push(DeviceLayoutNode {
                            entity_id: n.get("entity_id").and_then(|x| x.as_u64()).unwrap_or(0)
                                as u32,
                            parent_id: n.get("parent_id").and_then(|x| x.as_u64()).unwrap_or(0)
                                as u32,
                            rect: XrayRect {
                                x: n.get("x").and_then(|x| x.as_i64()).unwrap_or(0) as i16,
                                y: n.get("y").and_then(|x| x.as_i64()).unwrap_or(0) as i16,
                                w: n.get("w").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                                h: n.get("h").and_then(|x| x.as_u64()).unwrap_or(0) as u16,
                            },
                            pad: parse_u8_quad(n.get("pad")),
                            kind: n.get("kind").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
                        });
                    }
                }
                return Ok(DeviceLayoutSnapshot {
                    viewport_w,
                    viewport_h,
                    nodes,
                });
            }
            self.handle_unmatched(&v);
        }
    }

    fn query_models(&mut self, timeout: Duration) -> Result<Vec<ModelFieldEvent>, String> {
        self.send_json(&json!({ "type": "query_models" }))?;
        let overall = Instant::now() + timeout.min(Duration::from_millis(800));
        let quiet = Duration::from_millis(160);
        let mut last_rx = Instant::now();
        let mut models = Vec::new();
        loop {
            let now = Instant::now();
            if now >= overall {
                break;
            }
            let wait = overall
                .saturating_duration_since(now)
                .min(quiet.saturating_sub(now.saturating_duration_since(last_rx)));
            if wait.is_zero() {
                break;
            }
            let Some(text) = self.ws.recv_text(wait)? else {
                break;
            };
            let Ok(v) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if let Some(LiveStreamEvent::ModelDelta(delta)) = parse_stream_json(&v) {
                models.push(delta);
                last_rx = Instant::now();
            } else {
                self.handle_unmatched(&v);
            }
        }
        Ok(models)
    }

    fn upload_mirx(&mut self, req: UploadRequest<'_>) -> Result<UploadOutcome, String> {
        let request = self.alloc_request();
        self.send_json(&json!({
            "type": "upload_mirx",
            "session": self.info.session,
            "request": request,
            "mirx_b64": base64_encode(req.bytes),
            "preview_idx": req.preview_idx,
            "dark": req.dark,
            "theme": req.theme,
            "force": true,
            "full": req.force_full,
            "token": if req.token.is_empty() { "playground" } else { req.token },
        }))?;
        let reply = self.wait_reply("module_status", request, Duration::from_secs(30))?;
        let ok = reply.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
        let load_ms = reply.get("load_ms").and_then(|x| x.as_u64()).unwrap_or(0) as u16;
        let free_heap = reply
            .get("free_heap")
            .and_then(|x| x.as_u64())
            .unwrap_or(u64::from(self.info.free_heap)) as u32;
        let preview_count = reply
            .get("preview_count")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u16;
        let msg = reply
            .get("msg")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let kind = match reply.get("upload_kind").and_then(|x| x.as_str()) {
            Some("delta_full") => UploadKind::DeltaFullBase,
            Some("delta_chunks") => UploadKind::DeltaChunkBase,
            _ => UploadKind::Full,
        };
        let wire_bytes = reply
            .get("wire_bytes")
            .and_then(|x| x.as_u64())
            .map(|n| n as usize)
            .unwrap_or(req.bytes.len());
        if ok {
            self.info.free_heap = free_heap;
            self.info.active_mirx_len = req.bytes.len() as u32;
            self.info.active_mirx_crc32 = crc32(req.bytes);
        }
        Ok(UploadOutcome {
            ok,
            load_ms,
            free_heap,
            preview_count,
            msg,
            kind,
            target_bytes: req.bytes.len(),
            wire_bytes,
        })
    }

    fn pin_module(&mut self, pin: bool, timeout: Duration) -> Result<u32, String> {
        let request = self.alloc_request();
        self.send_json(&json!({
            "type": "pin_module",
            "session": self.info.session,
            "request": request,
            "pin": pin,
        }))?;
        let reply = self.wait_reply("pin_status", request, timeout)?;
        if !reply.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
            let err = reply
                .get("error")
                .and_then(|x| x.as_str())
                .unwrap_or("pin request failed");
            return Err(err.to_string());
        }
        Ok(reply.get("bytes").and_then(|x| x.as_u64()).unwrap_or(0) as u32)
    }

    fn select_preview(&mut self, index: u16, timeout: Duration) -> Result<(), String> {
        let request = self.alloc_request();
        self.send_json(&json!({
            "type": "select_preview",
            "session": self.info.session,
            "request": request,
            "index": index,
        }))?;
        let reply = self.wait_reply("preview_status", request, timeout)?;
        if !reply.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
            let msg = reply
                .get("msg")
                .and_then(|x| x.as_str())
                .unwrap_or("preview switch failed");
            return Err(msg.to_string());
        }
        Ok(())
    }

    fn send_pointer(&mut self, kind: PointerEventKind, x: i16, y: i16) -> Result<(), String> {
        self.send_json(&json!({
            "type": "pointer",
            "kind": kind.as_str(),
            "x": x,
            "y": y,
        }))
    }

    fn set_power_level(&mut self, level: u8) -> Result<(), String> {
        self.send_json(&json!({
            "type": "set_power_level",
            "level": level,
        }))
    }

    fn set_theme(&mut self, dark: bool, theme: &str) -> Result<(), String> {
        self.send_json(&json!({
            "type": "set_theme",
            "dark": dark,
            "theme": theme,
        }))
    }

    fn set_color_token(&mut self, name: &str, rgba: [u8; 4]) -> Result<(), String> {
        self.send_json(&json!({
            "type": "set_color_token",
            "name": name,
            "r": rgba[0],
            "g": rgba[1],
            "b": rgba[2],
            "a": rgba[3],
        }))
    }

    fn reset_color_tokens(&mut self) -> Result<(), String> {
        self.send_json(&json!({ "type": "reset_color_tokens" }))
    }

    fn set_locale(&mut self, tag: &str) -> Result<(), String> {
        self.send_json(&json!({
            "type": "set_locale",
            "tag": tag,
        }))
    }

    fn set_xray(&mut self, state: &XrayState) -> Result<(), String> {
        let enabled = (state.flags & XRAY_FLAG_ENABLED) != 0;
        let show_all = (state.flags & XRAY_FLAG_ALL_BOXES) != 0;
        let show_padding = (state.flags & XRAY_FLAG_SHOW_PADDING) != 0;
        self.send_json(&json!({
            "type": "set_xray",
            "enabled": enabled,
            "show_all": show_all,
            "show_padding": show_padding,
            "selected": serde_json::Value::Null,
            "hovered": serde_json::Value::Null,
            "pad": state.pad,
            "boxes": [],
        }))
    }

    fn set_playback(&mut self, paused: bool, time_scale: f32) -> Result<(), String> {
        self.send_json(&json!({
            "type": "set_playback",
            "paused": paused,
            "time_scale": time_scale,
        }))
    }

    fn set_model_field(
        &mut self,
        slot: u32,
        field_idx: u16,
        value: &str,
        kind: &str,
    ) -> Result<(), String> {
        self.send_json(&json!({
            "type": "set_model_field",
            "slot": slot,
            "field_idx": field_idx,
            "value": value,
            "kind": kind,
        }))
    }

    fn poll_events(
        &mut self,
        timeout: Duration,
        out: &mut Vec<LiveStreamEvent>,
    ) -> Result<(), String> {
        out.extend(self.pending.drain(..));
        if !out.is_empty() {
            return Ok(());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Ok(());
            }
            let Some(text) = self.ws.recv_text(rem)? else {
                return Ok(());
            };
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if v.get("type").and_then(|t| t.as_str()) == Some("disconnected") {
                    return Err("device disconnected from bridge".into());
                }
                self.handle_unmatched(&v);
                if !self.pending.is_empty() {
                    out.extend(self.pending.drain(..));
                    return Ok(());
                }
            }
        }
    }
}

/// Probe whether a local Studio Bridge WebSocket is reachable and return its `DeviceInfo`.
pub fn probe_bridge(url: &str, timeout: Duration) -> Option<DeviceInfo> {
    BridgeSession::connect(url, timeout)
        .ok()
        .map(|s| s.device_info().clone())
}

pub(crate) fn allows_bridge_fallback(port: Option<&str>) -> bool {
    match port.map(str::trim) {
        None | Some("") | Some("auto") => true,
        Some(uri) => !uri.contains("://") || uri.starts_with("serial://"),
    }
}

/// Connect using either an explicit `--bridge` URL, a direct Serial/TCP `--port` URI,
/// or automatic discovery (preferring a running local Studio Bridge first so terminal
/// CLI commands never contend with a live Bridge holding the serial port on POSIX).
pub fn connect_session(
    port: Option<&str>,
    bridge: Option<&str>,
    timeout: Duration,
    cache_root: Option<PathBuf>,
) -> Result<Box<dyn LiveSession>, String> {
    if let Some(ws_url) = bridge {
        let session = BridgeSession::connect(ws_url, timeout)?;
        return Ok(Box::new(session));
    }

    let uri = port.unwrap_or("auto");
    let is_auto = port.is_none() || uri.trim().is_empty() || uri.trim() == "auto";
    let can_fallback = allows_bridge_fallback(port);

    // When no explicit `--port` was requested, probe a running local Studio Bridge first.
    // On macOS/Linux, opening a TTY already held by the Bridge succeeds without EBUSY and
    // causes both processes to steal bytes from each other; preferring an active local
    // Bridge gives clean zero-contention multiplexing out of the box (and fails fast with
    // ECONNREFUSED in <1 ms when no Bridge is running).
    if is_auto
        && let Ok(bridge_sess) = BridgeSession::connect(
            DEFAULT_BRIDGE_WS_URL,
            timeout.min(Duration::from_millis(800)),
        )
    {
        return Ok(Box::new(bridge_sess));
    }

    let registry = TransportRegistry::with_defaults();
    match registry.open(uri) {
        Ok((link, label)) => {
            let client: HostClient<BoxedLink> = HostClient::new(link);
            match DirectSession::from_host_client(client, label, timeout, cache_root) {
                Ok(session) => Ok(Box::new(session)),
                Err(direct_err) => {
                    if can_fallback
                        && !is_auto
                        && let Ok(bridge_sess) = BridgeSession::connect(
                            DEFAULT_BRIDGE_WS_URL,
                            timeout.min(Duration::from_secs(2)),
                        )
                    {
                        return Ok(Box::new(bridge_sess));
                    }
                    Err(direct_err)
                }
            }
        }
        Err(direct_err) => {
            // When an explicit serial port is held exclusively (Windows / TIOCEXCL) by a
            // running local Studio Bridge, fall back cleanly to Bridge multiplexing.
            if can_fallback
                && !is_auto
                && let Ok(bridge_sess) = BridgeSession::connect(
                    DEFAULT_BRIDGE_WS_URL,
                    timeout.min(Duration::from_secs(2)),
                )
            {
                return Ok(Box::new(bridge_sess));
            }
            Err(format!("failed to open `{uri}`: {direct_err}"))
        }
    }
}
