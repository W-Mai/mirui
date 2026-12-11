//! Host-side stateful protocol client with capability negotiation, sliding-window
//! module streaming, exact `seq`-matched ACKs, and bidirectional layout/model mirroring.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use crate::wire::{
    Caps, DEFAULT_MAX_CHUNK, DEFAULT_MAX_FRAME, DeviceLayoutNode, DeviceMsg, HostMsg, LinkError,
    LiveLink, PROTOCOL_VERSION, PointerEventKind, StatusCode, WireVal, XrayFrame, XrayState, crc32,
    decode_device_msg, encode_host_msg, msg_id,
};

/// Negotiated device capabilities returned by `Hello` / `Welcome`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub proto_version: u8,
    pub viewport_w: u16,
    pub viewport_h: u16,
    pub max_frame: u16,
    pub max_chunk: u16,
    pub max_module_bytes: u32,
    pub window_size: u8,
    pub caps: Caps,
    pub free_heap: u32,
    pub device_name: String,
}

/// Owned counterpart of [`WireVal`] for host event queues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnedWireVal {
    Bool(bool),
    I32(i32),
    FixedBits(i32),
    Str(String),
}

impl OwnedWireVal {
    pub fn from_wire(v: WireVal<'_>) -> Self {
        match v {
            WireVal::Bool(b) => Self::Bool(b),
            WireVal::I32(n) => Self::I32(n),
            WireVal::FixedBits(bits) => Self::FixedBits(bits),
            WireVal::Str(s) => Self::Str(s.to_string()),
        }
    }

    pub fn as_wire(&self) -> WireVal<'_> {
        match self {
            Self::Bool(b) => WireVal::Bool(*b),
            Self::I32(n) => WireVal::I32(*n),
            Self::FixedBits(bits) => WireVal::FixedBits(*bits),
            Self::Str(s) => WireVal::Str(s.as_str()),
        }
    }
}

/// Complete reassembled real hardware ECS layout snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceLayoutSnapshot {
    pub viewport_w: u16,
    pub viewport_h: u16,
    pub nodes: Vec<DeviceLayoutNode>,
}

/// High-level events received from a connected device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    Welcome(DeviceInfo),
    Pong {
        timestamp_ms: u32,
        viewport_w: u16,
        viewport_h: u16,
        free_heap: u32,
        fps_x10: u16,
        reloads: u16,
        xray_on: bool,
    },
    ModuleStatus {
        ok: bool,
        load_ms: u16,
        free_heap: u32,
        preview_count: u8,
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
    Log {
        level: u8,
        msg: String,
    },
    /// Complete hardware ECS layout tree (automatically reassembled from pages).
    LayoutSnapshot(DeviceLayoutSnapshot),
    /// Device-side VM Model field mutation mirrored back to the host.
    ModelDelta {
        slot: u32,
        field_idx: u16,
        value: OwnedWireVal,
    },
    /// Physical pointer touch/interaction mirrored from the device.
    DevicePointer {
        kind: PointerEventKind,
        x: i16,
        y: i16,
    },
}

/// Error returned by [`HostClient`] operations.
#[derive(Debug)]
pub enum HostError<E> {
    Transport(E),
    FrameTooLarge,
    Timeout(String),
    Rejected { status: StatusCode, msg: String },
}

impl<E: fmt::Display> fmt::Display for HostError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => write!(f, "transport error: {e}"),
            Self::FrameTooLarge => write!(f, "frame exceeds link MTU"),
            Self::Timeout(m) => write!(f, "timeout: {m}"),
            Self::Rejected { status, msg } => write!(f, "device rejected ({status:?}): {msg}"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for HostError<E> {}

impl<E> From<LinkError<E>> for HostError<E> {
    fn from(e: LinkError<E>) -> Self {
        match e {
            LinkError::Transport(err) => Self::Transport(err),
            LinkError::FrameTooLarge => Self::FrameTooLarge,
        }
    }
}

struct PendingLayoutAssembly {
    seq: u16,
    viewport_w: u16,
    viewport_h: u16,
    total_nodes: usize,
    nodes: Vec<DeviceLayoutNode>,
}

/// Stateful host client managing framing, sequence numbers, capability negotiation,
/// sliding-window uploads, and bidirectional event reassembly.
pub struct HostClient<L> {
    link: L,
    next_seq: u16,
    negotiated_chunk: usize,
    negotiated_window: usize,
    device_info: Option<DeviceInfo>,
    events: VecDeque<HostEvent>,
    pending_acks: VecDeque<(u16, u8, StatusCode, u32)>,
    pending_layout: Option<PendingLayoutAssembly>,
    rx_buf: Vec<u8>,
    tx_buf: Vec<u8>,
    poll_sleep: Duration,
}

impl<L: LiveLink> HostClient<L> {
    pub fn new(link: L) -> Self {
        let cap = link.max_frame_bytes().max(DEFAULT_MAX_FRAME);
        Self {
            link,
            next_seq: 1,
            negotiated_chunk: DEFAULT_MAX_CHUNK,
            negotiated_window: 1,
            device_info: None,
            events: VecDeque::new(),
            pending_acks: VecDeque::new(),
            pending_layout: None,
            rx_buf: vec![0u8; cap],
            tx_buf: vec![0u8; cap],
            poll_sleep: Duration::from_millis(1),
        }
    }

    /// Configure the spin sleep used while waiting for ACKs (set to `Duration::ZERO` in tests).
    pub fn with_poll_sleep(mut self, sleep: Duration) -> Self {
        self.poll_sleep = sleep;
        self
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    pub fn device_info(&self) -> Option<&DeviceInfo> {
        self.device_info.as_ref()
    }

    fn alloc_seq(&mut self) -> u16 {
        let s = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        if self.next_seq == 0 {
            self.next_seq = 1;
        }
        s
    }

    fn send_msg(&mut self, msg: &HostMsg<'_>) -> Result<u16, HostError<L::Error>> {
        let seq = self.alloc_seq();
        let n = encode_host_msg(seq, msg, &mut self.tx_buf).ok_or(HostError::FrameTooLarge)?;
        self.link.send_frame(&self.tx_buf[..n])?;
        Ok(seq)
    }

    /// Non-blocking drain of all available frames from the transport into the event queue.
    pub fn poll(&mut self) -> Result<(), HostError<L::Error>> {
        let mut rx_buf = core::mem::take(&mut self.rx_buf);
        let res = loop {
            match self.link.poll_frame(&mut rx_buf) {
                Ok(Some(frame)) => {
                    let len = frame.len();
                    if let Some((seq, msg)) = decode_device_msg(&rx_buf[..len]) {
                        self.dispatch_device_msg(seq, msg);
                    }
                }
                Ok(None) => break Ok(()),
                Err(err) => break Err(err.into()),
            }
        };
        self.rx_buf = rx_buf;
        res
    }

    /// Pop the next queued [`HostEvent`], polling the transport first.
    pub fn pop_event(&mut self) -> Result<Option<HostEvent>, HostError<L::Error>> {
        self.poll()?;
        Ok(self.events.pop_front())
    }

    /// Drain all currently queued [`HostEvent`]s into `out`.
    pub fn drain_events(&mut self, out: &mut Vec<HostEvent>) -> Result<(), HostError<L::Error>> {
        self.poll()?;
        while let Some(ev) = self.events.pop_front() {
            out.push(ev);
        }
        Ok(())
    }

    fn dispatch_device_msg(&mut self, seq: u16, msg: DeviceMsg<'_>) {
        match msg {
            DeviceMsg::Welcome {
                proto_version,
                viewport_w,
                viewport_h,
                max_frame,
                max_chunk,
                max_module_bytes,
                window_size,
                caps,
                free_heap,
                device_name,
            } => {
                let info = DeviceInfo {
                    proto_version,
                    viewport_w,
                    viewport_h,
                    max_frame,
                    max_chunk,
                    max_module_bytes,
                    window_size,
                    caps,
                    free_heap,
                    device_name: device_name.to_string(),
                };
                self.negotiated_chunk = usize::from(max_chunk).clamp(32, DEFAULT_MAX_CHUNK);
                self.negotiated_window = usize::from(window_size).clamp(1, 16);
                self.device_info = Some(info.clone());
                self.events.push_back(HostEvent::Welcome(info));
            }
            DeviceMsg::Pong {
                timestamp_ms,
                viewport_w,
                viewport_h,
                free_heap,
                fps_x10,
                reloads,
                xray_on,
            } => self.events.push_back(HostEvent::Pong {
                timestamp_ms,
                viewport_w,
                viewport_h,
                free_heap,
                fps_x10,
                reloads,
                xray_on,
            }),
            DeviceMsg::Ack {
                req_seq,
                req_type,
                status,
                arg,
            } => {
                self.pending_acks
                    .push_back((req_seq, req_type, status, arg));
            }
            DeviceMsg::ModuleStatus {
                ok,
                load_ms,
                free_heap,
                preview_count,
                msg,
            } => self.events.push_back(HostEvent::ModuleStatus {
                ok,
                load_ms,
                free_heap,
                preview_count,
                msg: msg.to_string(),
            }),
            DeviceMsg::Telemetry {
                free_heap,
                fps_x10,
                reloads,
                last_frame_us,
                mirx_bytes,
                xray_on,
            } => self.events.push_back(HostEvent::Telemetry {
                free_heap,
                fps_x10,
                reloads,
                last_frame_us,
                mirx_bytes,
                xray_on,
            }),
            DeviceMsg::Log { level, msg } => self.events.push_back(HostEvent::Log {
                level,
                msg: msg.to_string(),
            }),
            DeviceMsg::LayoutSnapshot {
                viewport_w,
                viewport_h,
                total_nodes,
                chunk_offset,
                nodes,
            } => {
                let total = usize::from(total_nodes);
                if total == 0 {
                    self.pending_layout = None;
                    self.events
                        .push_back(HostEvent::LayoutSnapshot(DeviceLayoutSnapshot {
                            viewport_w,
                            viewport_h,
                            nodes: Vec::new(),
                        }));
                    return;
                }
                let start_new = self
                    .pending_layout
                    .as_ref()
                    .is_none_or(|p| p.seq != seq || chunk_offset == 0);
                if start_new {
                    self.pending_layout = Some(PendingLayoutAssembly {
                        seq,
                        viewport_w,
                        viewport_h,
                        total_nodes: total,
                        nodes: Vec::with_capacity(total),
                    });
                }
                if let Some(mut assembly) = self.pending_layout.take() {
                    if usize::from(chunk_offset) == assembly.nodes.len() {
                        assembly.nodes.extend(nodes.iter());
                    }
                    if assembly.nodes.len() >= assembly.total_nodes {
                        self.events
                            .push_back(HostEvent::LayoutSnapshot(DeviceLayoutSnapshot {
                                viewport_w: assembly.viewport_w,
                                viewport_h: assembly.viewport_h,
                                nodes: assembly.nodes,
                            }));
                    } else {
                        self.pending_layout = Some(assembly);
                    }
                }
            }
            DeviceMsg::ModelDelta {
                slot,
                field_idx,
                value,
            } => self.events.push_back(HostEvent::ModelDelta {
                slot,
                field_idx,
                value: OwnedWireVal::from_wire(value),
            }),
            DeviceMsg::DevicePointer { kind, x, y } => {
                self.events
                    .push_back(HostEvent::DevicePointer { kind, x, y });
            }
        }
    }

    fn wait_ack(
        &mut self,
        expected_seq: u16,
        expected_type: u8,
        timeout: Duration,
    ) -> Result<(StatusCode, u32), HostError<L::Error>> {
        let deadline = Instant::now() + timeout;
        loop {
            while let Some((rseq, rtype, status, arg)) = self.pending_acks.pop_front() {
                if rseq == expected_seq && rtype == expected_type {
                    return Ok((status, arg));
                }
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout(format!(
                    "waiting for ACK seq={expected_seq} type={expected_type:#x}"
                )));
            }
            self.poll()?;
            if self.pending_acks.is_empty() && !self.poll_sleep.is_zero() {
                std::thread::sleep(self.poll_sleep);
            }
        }
    }

    /// Perform `Hello` / `Welcome` capability negotiation.
    pub fn hello(&mut self, timeout: Duration) -> Result<DeviceInfo, HostError<L::Error>> {
        self.link.send_sync_pulse()?;
        let max_frame = self.link.max_frame_bytes().min(usize::from(u16::MAX)) as u16;
        let _seq = self.send_msg(&HostMsg::Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame,
            window_size: 8,
        })?;
        let deadline = Instant::now() + timeout;
        loop {
            self.poll()?;
            if let Some(pos) = self
                .events
                .iter()
                .position(|e| matches!(e, HostEvent::Welcome(_)))
                && let Some(HostEvent::Welcome(info)) = self.events.remove(pos)
            {
                return Ok(info);
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout(String::from("waiting for Welcome")));
            }
            if !self.poll_sleep.is_zero() {
                std::thread::sleep(self.poll_sleep);
            }
        }
    }

    pub fn ping(&mut self, timestamp_ms: u32) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::Ping { timestamp_ms })
    }

    /// Stream a `.mirx` module to the device using the negotiated sliding window,
    /// `seq`-matched ACKs, and automatic single retry with `ModuleAbort` on transient timeouts.
    pub fn upload_module(
        &mut self,
        token: &str,
        bytes: &[u8],
        preview_idx: u8,
        dark: bool,
        theme: &str,
    ) -> Result<HostEvent, HostError<L::Error>> {
        let mut last_err = None;
        for attempt in 0..2 {
            if attempt > 0 {
                let _ = self.send_msg(&HostMsg::ModuleAbort);
                if !self.poll_sleep.is_zero() {
                    std::thread::sleep(Duration::from_millis(40));
                }
                let _ = self.poll();
                self.pending_acks.clear();
            }
            match self.upload_module_once(token, bytes, preview_idx, dark, theme) {
                Ok(status) => return Ok(status),
                Err(HostError::Timeout(msg)) => {
                    last_err = Some(HostError::Timeout(msg));
                }
                Err(other) => return Err(other),
            }
        }
        Err(last_err.unwrap_or_else(|| HostError::Timeout(String::from("upload failed"))))
    }

    fn upload_module_once(
        &mut self,
        token: &str,
        bytes: &[u8],
        preview_idx: u8,
        dark: bool,
        theme: &str,
    ) -> Result<HostEvent, HostError<L::Error>> {
        self.pending_acks.clear();
        self.link.send_sync_pulse()?;

        let checksum = crc32(bytes);
        let begin_seq = self.send_msg(&HostMsg::ModuleBegin {
            total_len: bytes.len() as u32,
            crc32: checksum,
            token,
        })?;
        let (status, _) =
            self.wait_ack(begin_seq, msg_id::MODULE_BEGIN, Duration::from_millis(2500))?;
        if !status.is_ok() {
            return Err(HostError::Rejected {
                status,
                msg: format!("ModuleBegin rejected ({} B)", bytes.len()),
            });
        }

        let chunk_size = self.negotiated_chunk.max(32);
        let window = self.negotiated_window.max(1);
        let mut send_offset = 0usize;
        let mut in_flight: VecDeque<(u16, usize)> = VecDeque::with_capacity(window);

        while send_offset < bytes.len() || !in_flight.is_empty() {
            while send_offset < bytes.len() && in_flight.len() < window {
                let end = (send_offset + chunk_size).min(bytes.len());
                let seq = self.send_msg(&HostMsg::ModuleChunk {
                    offset: send_offset as u32,
                    data: &bytes[send_offset..end],
                })?;
                in_flight.push_back((seq, send_offset));
                send_offset = end;
            }

            if let Some((oldest_seq, _oldest_off)) = in_flight.pop_front() {
                let (st, expected_off) = self.wait_ack(
                    oldest_seq,
                    msg_id::MODULE_CHUNK,
                    Duration::from_millis(2000),
                )?;
                match st {
                    StatusCode::Ok => {}
                    StatusCode::OutOfOrder => {
                        // Rewind cleanly to device's exact expected offset and drain stale ACKs.
                        send_offset = (expected_off as usize).min(bytes.len());
                        in_flight.clear();
                        self.pending_acks.clear();
                    }
                    other => {
                        return Err(HostError::Rejected {
                            status: other,
                            msg: format!("ModuleChunk NACK at expected={expected_off}"),
                        });
                    }
                }
            }
        }

        let _commit_seq = self.send_msg(&HostMsg::ModuleCommit {
            preview_idx,
            dark,
            theme,
        })?;

        let deadline = Instant::now() + Duration::from_millis(4000);
        loop {
            self.poll()?;
            if let Some(pos) = self
                .events
                .iter()
                .position(|e| matches!(e, HostEvent::ModuleStatus { .. }))
                && let Some(ev) = self.events.remove(pos)
            {
                return Ok(ev);
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout(String::from("waiting for ModuleStatus")));
            }
            if !self.poll_sleep.is_zero() {
                std::thread::sleep(self.poll_sleep);
            }
        }
    }

    pub fn abort_module(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::ModuleAbort)
    }

    pub fn select_preview(&mut self, index: u8) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::SelectPreview { index })
    }

    pub fn set_theme(&mut self, dark: bool, theme: &str) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::SetTheme { dark, theme })
    }

    pub fn set_color_token(
        &mut self,
        name: &str,
        rgba: [u8; 4],
    ) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::SetColorToken { name, rgba })
    }

    pub fn reset_color_tokens(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::ResetColorTokens)
    }

    pub fn set_locale(&mut self, tag: &str) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::SetLocale { tag })
    }

    pub fn set_xray(&mut self, state: &XrayState) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::SetXray(XrayFrame::from_state(state)))
    }

    pub fn send_pointer(
        &mut self,
        kind: PointerEventKind,
        x: i16,
        y: i16,
    ) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::Pointer { kind, x, y })
    }

    pub fn set_model_field(
        &mut self,
        slot: u32,
        field_idx: u16,
        value: WireVal<'_>,
    ) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::SetModelField {
            slot,
            field_idx,
            value,
        })
    }

    pub fn set_playback(
        &mut self,
        paused: bool,
        time_scale: f32,
    ) -> Result<u16, HostError<L::Error>> {
        let time_scale_x100 = (time_scale.clamp(0.0, 4.0) * 100.0).round() as u16;
        self.send_msg(&HostMsg::SetPlayback {
            paused,
            time_scale_x100,
        })
    }

    /// Ask the device for its real ECS layout tree (`HostEvent::LayoutSnapshot`).
    pub fn query_layout(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::QueryLayout)
    }

    /// Ask the device to emit current live VM Model fields (`HostEvent::ModelDelta`).
    pub fn query_models(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send_msg(&HostMsg::QueryModels)
    }
}
