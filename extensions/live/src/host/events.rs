//! Host-side owned device events and paginated layout snapshot reassembly.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use std::collections::VecDeque;

use crate::wire::{
    Ack, ActiveChunksPage, Caps, DeviceDisplay, DeviceLayoutNode, DevicePointer, DeviceShell,
    DisplayChanged, FrameHeader, LayoutSnapshot, Log, ModelDelta, ModuleStatus, PointerEventKind,
    Pong, QueryLayout, RenderStatus, StatusCode, Telemetry, Welcome, WireColorFormat, WireMessage,
    WireReader, WireVal,
};

/// Wire transfer mode used for the most recent module upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadKind {
    Full,
    DeltaFullBase,
    DeltaChunkBase,
}

/// Byte accounting recorded for the most recent completed module upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UploadStats {
    pub kind: UploadKind,
    pub target_bytes: usize,
    pub wire_bytes: usize,
}

/// Negotiated device capabilities returned by `Hello` / `Welcome`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub session: u32,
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
    pub scale_q8: u16,
    pub color_format: WireColorFormat,
    pub rotation: u8,
    pub safe_insets: [u16; 4],
    pub screen_radius: u16,
    pub screen_insets: [u16; 4],
    pub shell: Option<DeviceShell>,
    /// Byte length of the device's currently resident `.mirx` bundle (`0` if none).
    pub active_mirx_len: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the device's currently resident `.mirx` bundle (`0` if none).
    pub active_mirx_crc32: u32,
    /// Runtime execution mode (`Aot` or `Mrvm`).
    pub runtime_mode: crate::wire::RuntimeMode,
    /// Static firmware version string.
    pub fw_version: String,
    /// Static firmware build tag.
    pub fw_build: String,
}

impl DeviceInfo {
    #[inline]
    pub const fn display(&self) -> DeviceDisplay {
        DeviceDisplay {
            logical_w: self.viewport_w,
            logical_h: self.viewport_h,
            scale_q8: self.scale_q8,
            color_format: self.color_format,
            rotation: self.rotation,
            safe_insets: self.safe_insets,
            screen_radius: self.screen_radius,
            screen_insets: self.screen_insets,
        }
    }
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

/// High-level events received from a connected device (including raw `Custom` frames).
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
        preview_count: u16,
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
    /// A renderer failure or recovery for the current device session.
    RenderStatus {
        error: Option<String>,
    },
    /// Live display geometry, rotation, format, or safe-area update for the current session.
    DisplayChanged(DeviceDisplay),
    Log {
        level: u8,
        msg: String,
    },
    LayoutSnapshot(DeviceLayoutSnapshot),
    ModelDelta {
        slot: u32,
        field_idx: u16,
        value: OwnedWireVal,
    },
    DevicePointer {
        kind: PointerEventKind,
        x: i16,
        y: i16,
    },
    /// Extensible escape hatch for custom device message IDs (`0xC0..=0xFF`).
    Custom {
        msg_id: u8,
        seq: u16,
        body: Vec<u8>,
    },
}

struct PendingLayout {
    seq: u16,
    viewport_w: u16,
    viewport_h: u16,
    total_nodes: usize,
    nodes: Vec<DeviceLayoutNode>,
}

pub(crate) struct EventInbox {
    pub(crate) events: VecDeque<HostEvent>,
    pub(crate) acks: VecDeque<Ack>,
    pub(super) pending_commit: Option<(crate::wire::TransferId, u16)>,
    pending_layout: Option<PendingLayout>,
}

impl EventInbox {
    pub(crate) fn new() -> Self {
        Self {
            events: VecDeque::new(),
            acks: VecDeque::new(),
            pending_commit: None,
            pending_layout: None,
        }
    }

    pub(crate) fn ingest(&mut self, hdr: FrameHeader<'_>) -> Option<DeviceInfo> {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            Welcome::ID => {
                let Some(m) = Welcome::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    // Older or newer wire version (e.g. v3 device replying to v4 Hello):
                    // peek the leading `(session: u32, proto_version: u8)` header so
                    // `HostClient::hello` reports an immediate version mismatch instead
                    // of silently dropping the packet and hanging until timeout.
                    let mut hr = WireReader::new(hdr.body);
                    if let (Some(_session), Some(proto_version)) = (hr.u32(), hr.u8())
                        && proto_version != crate::wire::PROTOCOL_VERSION
                    {
                        self.events.push_back(HostEvent::Welcome(DeviceInfo {
                            session: 0,
                            proto_version,
                            viewport_w: 0,
                            viewport_h: 0,
                            max_frame: 0,
                            max_chunk: 0,
                            max_module_bytes: 0,
                            window_size: 1,
                            caps: Caps::empty(),
                            free_heap: 0,
                            device_name: String::new(),
                            scale_q8: 256,
                            color_format: WireColorFormat::Rgba8888,
                            rotation: 0,
                            safe_insets: [0; 4],
                            screen_radius: 0,
                            screen_insets: [0; 4],
                            shell: None,
                            active_mirx_len: 0,
                            active_mirx_crc32: 0,
                            runtime_mode: crate::wire::RuntimeMode::Aot,
                            fw_version: String::new(),
                            fw_build: String::new(),
                        }));
                    }
                    return None;
                };
                let info = DeviceInfo {
                    session: m.session,
                    proto_version: m.proto_version,
                    viewport_w: m.viewport_w,
                    viewport_h: m.viewport_h,
                    max_frame: m.max_frame,
                    max_chunk: m.max_chunk,
                    max_module_bytes: m.max_module_bytes,
                    window_size: m.window_size,
                    caps: m.caps,
                    free_heap: m.free_heap,
                    device_name: m.device_name.to_string(),
                    scale_q8: m.scale_q8,
                    color_format: m.color_format,
                    rotation: m.rotation,
                    safe_insets: m.safe_insets,
                    screen_radius: m.screen_radius,
                    screen_insets: m.screen_insets,
                    shell: m.shell,
                    active_mirx_len: m.active_mirx_len,
                    active_mirx_crc32: m.active_mirx_crc32,
                    runtime_mode: m.runtime_mode,
                    fw_version: m.fw_version.to_string(),
                    fw_build: m.fw_build.to_string(),
                };
                self.events.push_back(HostEvent::Welcome(info.clone()));
                Some(info)
            }
            Pong::ID => {
                let m = Pong::decode_body(&mut r)?;
                self.events.push_back(HostEvent::Pong {
                    timestamp_ms: m.timestamp_ms,
                    viewport_w: m.viewport_w,
                    viewport_h: m.viewport_h,
                    free_heap: m.free_heap,
                    fps_x10: m.fps_x10,
                    reloads: m.reloads,
                    xray_on: m.xray_on,
                });
                None
            }
            Ack::ID => {
                let m = Ack::decode_body(&mut r)
                    .filter(|ack| ack.req_seq == hdr.seq && r.remaining().is_empty())?;
                if m.req_type == QueryLayout::ID
                    && m.status != StatusCode::Ok
                    && self
                        .pending_layout
                        .as_ref()
                        .is_some_and(|p| p.seq == m.req_seq)
                {
                    self.pending_layout = None;
                }
                if self.acks.len() >= 64 {
                    self.acks.pop_front();
                }
                self.acks.push_back(m);
                None
            }
            ModuleStatus::ID => {
                let m = ModuleStatus::decode_body(&mut r)?;
                if !r.remaining().is_empty() || self.pending_commit != Some((m.transfer, hdr.seq)) {
                    return None;
                }
                self.pending_commit = None;
                if m.ok {
                    self.pending_layout = None;
                }
                self.events.push_back(HostEvent::ModuleStatus {
                    ok: m.ok,
                    load_ms: m.load_ms,
                    free_heap: m.free_heap,
                    preview_count: m.preview_count,
                    msg: m.msg.to_string(),
                });
                None
            }
            Telemetry::ID => {
                let m = Telemetry::decode_body(&mut r)?;
                self.events.push_back(HostEvent::Telemetry {
                    free_heap: m.free_heap,
                    fps_x10: m.fps_x10,
                    reloads: m.reloads,
                    last_frame_us: m.last_frame_us,
                    mirx_bytes: m.mirx_bytes,
                    xray_on: m.xray_on,
                });
                None
            }
            RenderStatus::ID => {
                let m = RenderStatus::decode_body(&mut r)?;
                self.events.push_back(HostEvent::RenderStatus {
                    error: (!m.error.is_empty()).then(|| m.error.to_string()),
                });
                None
            }
            DisplayChanged::ID => {
                let m = DisplayChanged::decode_body(&mut r)?;
                self.events
                    .push_back(HostEvent::DisplayChanged(m.display()));
                None
            }
            Log::ID => {
                let m = Log::decode_body(&mut r)?;
                self.events.push_back(HostEvent::Log {
                    level: m.level,
                    msg: m.msg.to_string(),
                });
                None
            }
            LayoutSnapshot::ID => {
                let m = LayoutSnapshot::decode_body(&mut r)?;
                self.ingest_layout_page(hdr.seq, m);
                None
            }
            ModelDelta::ID => {
                let m = ModelDelta::decode_body(&mut r)?;
                self.events.push_back(HostEvent::ModelDelta {
                    slot: m.slot,
                    field_idx: m.field_idx,
                    value: OwnedWireVal::from_wire(m.value),
                });
                None
            }
            DevicePointer::ID => {
                let m = DevicePointer::decode_body(&mut r)?;
                self.events.push_back(HostEvent::DevicePointer {
                    kind: m.kind,
                    x: m.x,
                    y: m.y,
                });
                None
            }
            ActiveChunksPage::ID => None,
            other => {
                self.events.push_back(HostEvent::Custom {
                    msg_id: other,
                    seq: hdr.seq,
                    body: hdr.body.to_vec(),
                });
                None
            }
        }
    }

    pub(super) fn begin_layout(&mut self, seq: u16) {
        self.pending_layout = Some(PendingLayout {
            seq,
            viewport_w: 0,
            viewport_h: 0,
            total_nodes: 0,
            nodes: Vec::new(),
        });
    }

    fn ingest_layout_page(&mut self, seq: u16, m: LayoutSnapshot<'_>) {
        let Some(assembly) = self.pending_layout.as_mut() else {
            return;
        };
        if assembly.seq != seq || usize::from(m.chunk_offset) != assembly.nodes.len() {
            return;
        }
        if m.chunk_offset == 0 {
            assembly.viewport_w = m.viewport_w;
            assembly.viewport_h = m.viewport_h;
            assembly.total_nodes = usize::from(m.total_nodes);
        } else if m.viewport_w != assembly.viewport_w
            || m.viewport_h != assembly.viewport_h
            || usize::from(m.total_nodes) != assembly.total_nodes
        {
            return;
        }
        assembly.nodes.extend(m.nodes.iter());
        if assembly.nodes.len() == assembly.total_nodes {
            self.events
                .push_back(HostEvent::LayoutSnapshot(DeviceLayoutSnapshot {
                    viewport_w: assembly.viewport_w,
                    viewport_h: assembly.viewport_h,
                    nodes: core::mem::take(&mut assembly.nodes),
                }));
            self.pending_layout = None;
        }
    }
}
