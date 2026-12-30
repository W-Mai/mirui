//! Unified Live-Link host session abstraction supporting both direct Serial/TCP
//! links (`mirui_live::host::HostClient`) and multiplexed Studio Bridge WebSocket
//! sessions (`ws://...`).

mod bridge;
mod bridge_codec;
mod cache;
mod direct;

use std::path::PathBuf;
use std::time::Duration;

use mirui_live::host::{
    BoxedLink, DeviceInfo, DeviceLayoutSnapshot, HostClient, TransportRegistry, UploadKind,
};
use mirui_live::wire::{DeviceDisplay, PointerEventKind, XrayState};
use serde_json::Value;

pub use bridge::BridgeSession;
pub use direct::DirectSession;

pub const DEFAULT_BRIDGE_WS_URL: &str = "ws://127.0.0.1:4174";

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

#[cfg(test)]
#[path = "../../../tests/unit/live/session/mod.rs"]
mod tests;
