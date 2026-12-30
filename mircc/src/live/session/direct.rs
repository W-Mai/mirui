//! Direct Live-Link session backed by [`mirui_live::host::HostClient`].

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mirui_live::host::{
    CapturedFramebuffer, DeviceInfo, DeviceLayoutSnapshot, HostClient, HostEvent, LogHistoryEntry,
    ModelSchemaEntry, OwnedNodeDetail, OwnedPerfSnapshot, UploadKind,
};
use mirui_live::wire::{
    FrameEncoding, LiveLink, PointerEventKind, QueryModels, SelectPreview, SetModelField,
    WireMessage, XrayState, crc32c,
};

use super::cache::{
    load_cached_base, owned_wire_val_to_json, parse_typed_wire_val, store_cached_base,
};
use super::{LiveSession, LiveStreamEvent, ModelFieldEvent, UploadOutcome, UploadRequest};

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

    fn query_model_schema(&mut self, timeout: Duration) -> Result<Vec<ModelSchemaEntry>, String> {
        self.client
            .query_model_schema(timeout)
            .map_err(|e| e.to_string())
    }

    fn query_perf(&mut self, reset: bool, timeout: Duration) -> Result<OwnedPerfSnapshot, String> {
        self.client
            .query_perf(reset, timeout)
            .map_err(|e| e.to_string())
    }

    fn trace_start(
        &mut self,
        budget_bytes: u32,
        cpu_time: bool,
        timeout: Duration,
    ) -> Result<(), String> {
        self.client
            .trace_start(budget_bytes, cpu_time, timeout)
            .map_err(|e| e.to_string())
    }

    fn trace_stop(&mut self, timeout: Duration) -> Result<u32, String> {
        self.client.trace_stop(timeout).map_err(|e| e.to_string())
    }

    fn query_trace(&mut self, timeout: Duration) -> Result<Vec<u8>, String> {
        self.client.query_trace(timeout).map_err(|e| e.to_string())
    }

    fn query_log_history(&mut self, timeout: Duration) -> Result<Vec<LogHistoryEntry>, String> {
        self.client
            .query_log_history(timeout)
            .map_err(|e| e.to_string())
    }

    fn query_node(&mut self, entity_id: u32, timeout: Duration) -> Result<OwnedNodeDetail, String> {
        self.client
            .query_node(entity_id, timeout)
            .map_err(|e| e.to_string())
    }

    fn query_framebuffer(
        &mut self,
        encoding: FrameEncoding,
        timeout: Duration,
    ) -> Result<CapturedFramebuffer, String> {
        self.client
            .query_framebuffer(encoding, timeout)
            .map_err(|e| e.to_string())
    }

    fn query_crash(&mut self, timeout: Duration) -> Result<Option<String>, String> {
        self.client.query_crash(timeout).map_err(|e| e.to_string())
    }

    fn clear_crash(&mut self, timeout: Duration) -> Result<(), String> {
        self.client.clear_crash(timeout).map_err(|e| e.to_string())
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
                    self.info.active_mirx_crc32 = crc32c(req.bytes);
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
        let seq = self
            .client
            .set_model_field(slot, field_idx, wire)
            .map_err(|e| e.to_string())?;
        let (status, _) = self
            .client
            .wait_ack(seq, SetModelField::ID, Duration::from_secs(2))
            .map_err(|e| e.to_string())?;
        if !status.is_ok() {
            return Err(format!("SetModelField rejected ({status:?})"));
        }
        Ok(())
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
