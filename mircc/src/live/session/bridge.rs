//! Multiplexed Live-Link session over the Studio Bridge JSON WebSocket protocol.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use mirui_live::host::{
    CapturedFramebuffer, DeviceInfo, DeviceLayoutSnapshot, LogHistoryEntry, ModelSchemaEntry,
    OwnedNodeDetail, OwnedPerfSnapshot, UploadKind,
};
use mirui_live::wire::{
    FrameEncoding, PointerEventKind, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED,
    XRAY_FLAG_SHOW_PADDING, XrayRect, XrayState, crc32c,
};
use serde_json::{Value, json};

use super::bridge_codec::{
    bridge_disconnect_error, parse_layout_snapshot_json, parse_stream_json, parse_welcome_json,
};
use super::{LiveSession, LiveStreamEvent, ModelFieldEvent, UploadOutcome, UploadRequest};
use crate::live::ws::{WsClient, base64_decode, base64_encode};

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
            if let Some(reason) = bridge_disconnect_error(&v) {
                return Err(format!(
                    "bridge at `{url}` has no connected device ({reason})"
                ));
            }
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
        if v.get("type").and_then(|t| t.as_str()) == Some("welcome") {
            if let Ok(info) = parse_welcome_json(v) {
                self.info = info;
            }
            return;
        }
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
            if let Some(reason) = bridge_disconnect_error(&v) {
                return Err(format!("device disconnected from bridge: {reason}"));
            }
            let kind = v.get("type").and_then(|t| t.as_str());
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
            if let Some(reason) = bridge_disconnect_error(&v) {
                return Err(format!("device disconnected from bridge: {reason}"));
            }
            if v.get("type").and_then(|t| t.as_str()) == Some("layout_snapshot") {
                return Ok(parse_layout_snapshot_json(&v));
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
            if let Some(reason) = bridge_disconnect_error(&v) {
                return Err(format!("device disconnected from bridge: {reason}"));
            }
            if let Some(LiveStreamEvent::ModelDelta(delta)) = parse_stream_json(&v) {
                models.push(delta);
                last_rx = Instant::now();
            } else {
                self.handle_unmatched(&v);
            }
        }
        Ok(models)
    }

    fn query_model_schema(&mut self, _timeout: Duration) -> Result<Vec<ModelSchemaEntry>, String> {
        Err(
            "`query_model_schema` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn query_perf(
        &mut self,
        _reset: bool,
        _timeout: Duration,
    ) -> Result<OwnedPerfSnapshot, String> {
        Err(
            "`perf` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn trace_start(
        &mut self,
        _budget_bytes: u32,
        _cpu_time: bool,
        _timeout: Duration,
    ) -> Result<(), String> {
        Err(
            "`trace` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn trace_stop(&mut self, _timeout: Duration) -> Result<u32, String> {
        Err(
            "`trace` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn query_trace(&mut self, _timeout: Duration) -> Result<Vec<u8>, String> {
        Err(
            "`trace` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn query_log_history(&mut self, _timeout: Duration) -> Result<Vec<LogHistoryEntry>, String> {
        Err(
            "`logs --history` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn query_node(
        &mut self,
        _entity_id: u32,
        _timeout: Duration,
    ) -> Result<OwnedNodeDetail, String> {
        Err(
            "`node` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn query_framebuffer(
        &mut self,
        _encoding: FrameEncoding,
        _timeout: Duration,
    ) -> Result<CapturedFramebuffer, String> {
        Err(
            "`screenshot` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn query_crash(&mut self, _timeout: Duration) -> Result<Option<String>, String> {
        Err(
            "`crash` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
    }

    fn clear_crash(&mut self, _timeout: Duration) -> Result<(), String> {
        Err(
            "`crash --clear` requires a direct serial/TCP connection (pass `-s <device>` instead of `--bridge`)"
                .into(),
        )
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
            self.info.active_mirx_crc32 = crc32c(req.bytes);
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
        let rect_json = |r: XrayRect| {
            if r.w == 0 && r.h == 0 && r.x == 0 && r.y == 0 {
                Value::Null
            } else {
                json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
            }
        };
        let count = usize::from(state.box_count).min(state.boxes.len());
        let boxes: Vec<Value> = state.boxes[..count]
            .iter()
            .map(|b| {
                json!({
                    "x": b.rect.x,
                    "y": b.rect.y,
                    "w": b.rect.w,
                    "h": b.rect.h,
                    "kind": b.kind,
                })
            })
            .collect();
        self.send_json(&json!({
            "type": "set_xray",
            "enabled": enabled,
            "show_all": show_all,
            "show_padding": show_padding,
            "selected": rect_json(state.selected),
            "hovered": rect_json(state.hovered),
            "pad": state.pad,
            "boxes": boxes,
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
                if let Some(reason) = bridge_disconnect_error(&v) {
                    return Err(format!("device disconnected from bridge: {reason}"));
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
