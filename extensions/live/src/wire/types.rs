//! Typed zero-allocation wire protocol messages and shared geometry/capability types.

/// Wire protocol version negotiated during `Hello` / `Welcome`.
pub const PROTOCOL_VERSION: u8 = 2;

/// Default unencoded frame body limit suited for 256 KB-class MCUs.
pub const DEFAULT_MAX_FRAME: usize = 300;

/// Default COBS-encoded frame buffer size for [`DEFAULT_MAX_FRAME`].
pub const DEFAULT_MAX_ENCODED_FRAME: usize = super::cobs::max_cobs_len(DEFAULT_MAX_FRAME);

/// Default chunk payload size inside a `ModuleChunk` frame.
pub const DEFAULT_MAX_CHUNK: usize = 224;

/// Maximum boxes carried inside one `SetXray` overlay frame.
pub const MAX_XRAY_BOXES: usize = 24;

/// Maximum layout nodes packed into a single `LayoutSnapshot` frame at 300 B MTU.
pub const MAX_LAYOUT_NODES_PER_FRAME: usize = 12;

/// Wire size of a single serialized [`DeviceLayoutNode`].
pub const DEVICE_LAYOUT_NODE_BYTES: usize = 21;

/// Device capability bitflags advertised in [`DeviceMsg::Welcome`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps(pub u32);

impl Caps {
    pub const HOT_RELOAD: Self = Self(1 << 0);
    pub const XRAY_OVERLAY: Self = Self(1 << 1);
    pub const REMOTE_INPUT: Self = Self(1 << 2);
    pub const COLOR_TOKENS: Self = Self(1 << 3);
    pub const MODEL_MIRROR: Self = Self(1 << 4);
    pub const LAYOUT_MIRROR: Self = Self(1 << 5);
    pub const PLAYBACK: Self = Self(1 << 6);
    pub const LOCALE: Self = Self(1 << 7);
    pub const MULTI_TARGET: Self = Self(1 << 8);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }
}

/// Structured protocol acknowledgment / rejection status codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StatusCode {
    Ok = 0,
    TooLarge = 1,
    OutOfMemory = 2,
    OutOfOrder = 3,
    Incomplete = 4,
    CrcMismatch = 5,
    InvalidPayload = 6,
    NotFound = 7,
    Busy = 8,
    Unsupported = 9,
    Timeout = 10,
    VmError = 11,
}

impl StatusCode {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Ok,
            1 => Self::TooLarge,
            2 => Self::OutOfMemory,
            3 => Self::OutOfOrder,
            4 => Self::Incomplete,
            5 => Self::CrcMismatch,
            6 => Self::InvalidPayload,
            7 => Self::NotFound,
            8 => Self::Busy,
            9 => Self::Unsupported,
            10 => Self::Timeout,
            11 => Self::VmError,
            _ => Self::InvalidPayload,
        }
    }

    pub const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }
}

/// Pointer event phase for remote input injection and device pointer mirroring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PointerEventKind {
    Down = 0,
    Move = 1,
    Up = 2,
}

impl PointerEventKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Down),
            1 => Some(Self::Move),
            2 => Some(Self::Up),
            _ => None,
        }
    }
}

/// X-Ray overlay flags.
pub const XRAY_FLAG_ENABLED: u8 = 1 << 0;
pub const XRAY_FLAG_ALL_BOXES: u8 = 1 << 1;
pub const XRAY_FLAG_SHOW_PADDING: u8 = 1 << 2;

/// Axis-aligned rectangle in viewport pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrayRect {
    pub x: i16,
    pub y: i16,
    pub w: u16,
    pub h: u16,
}

impl XrayRect {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };

    pub const fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }
}

/// Categorized widget bounding box for X-Ray wireframes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrayBox {
    pub rect: XrayRect,
    /// `0` = container/layout, `1` = text, `2` = interactive/button, `3` = canvas/media, `4` = other.
    pub kind: u8,
}

/// Complete X-Ray overlay state pushed from host to device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XrayState {
    pub flags: u8,
    pub selected: XrayRect,
    pub hovered: XrayRect,
    /// `[top, right, bottom, left]` padding in pixels.
    pub pad: [u8; 4],
    pub box_count: u8,
    pub boxes: [XrayBox; MAX_XRAY_BOXES],
}

impl Default for XrayState {
    fn default() -> Self {
        Self::empty()
    }
}

impl XrayState {
    pub const fn empty() -> Self {
        Self {
            flags: 0,
            selected: XrayRect::EMPTY,
            hovered: XrayRect::EMPTY,
            pad: [0; 4],
            box_count: 0,
            boxes: [XrayBox {
                rect: XrayRect::EMPTY,
                kind: 0,
            }; MAX_XRAY_BOXES],
        }
    }

    pub const fn enabled(&self) -> bool {
        (self.flags & XRAY_FLAG_ENABLED) != 0
    }

    pub const fn show_all(&self) -> bool {
        (self.flags & XRAY_FLAG_ALL_BOXES) != 0
    }

    pub const fn show_padding(&self) -> bool {
        (self.flags & XRAY_FLAG_SHOW_PADDING) != 0
    }

    pub fn active_boxes(&self) -> &[XrayBox] {
        let count = usize::from(self.box_count).min(MAX_XRAY_BOXES);
        &self.boxes[..count]
    }
}

/// Wire size of a single serialized [`XrayBox`].
pub const XRAY_BOX_BYTES: usize = 9;

/// Zero-copy view over packed [`XrayBox`] records inside a decoded frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XrayBoxSlice<'a> {
    raw: &'a [u8],
    count: usize,
}

impl<'a> XrayBoxSlice<'a> {
    pub const fn from_raw(raw: &'a [u8], count: usize) -> Option<Self> {
        if raw.len() < count * XRAY_BOX_BYTES {
            return None;
        }
        Some(Self {
            raw: raw.split_at(count * XRAY_BOX_BYTES).0,
            count,
        })
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, idx: usize) -> Option<XrayBox> {
        if idx >= self.count {
            return None;
        }
        let o = idx * XRAY_BOX_BYTES;
        let b = &self.raw[o..o + XRAY_BOX_BYTES];
        Some(XrayBox {
            rect: XrayRect {
                x: i16::from_le_bytes([b[0], b[1]]),
                y: i16::from_le_bytes([b[2], b[3]]),
                w: u16::from_le_bytes([b[4], b[5]]),
                h: u16::from_le_bytes([b[6], b[7]]),
            },
            kind: b[8],
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = XrayBox> + '_ {
        (0..self.count).filter_map(|i| self.get(i))
    }
}

/// Zero-copy box list carried inside [`XrayFrame`] (either a Rust slice when encoding
/// or a packed wire slice when decoding).
#[derive(Clone, Copy, Debug)]
pub enum XrayBoxes<'a> {
    Slice(&'a [XrayBox]),
    Packed(XrayBoxSlice<'a>),
}

impl PartialEq for XrayBoxes<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && (0..self.len()).all(|i| self.get(i) == other.get(i))
    }
}

impl Eq for XrayBoxes<'_> {}

impl<'a> XrayBoxes<'a> {
    pub const fn len(&self) -> usize {
        match self {
            Self::Slice(s) => s.len(),
            Self::Packed(p) => p.len(),
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, idx: usize) -> Option<XrayBox> {
        match self {
            Self::Slice(s) => s.get(idx).copied(),
            Self::Packed(p) => p.get(idx),
        }
    }
}

/// Compact zero-copy X-Ray payload used in [`HostMsg::SetXray`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XrayFrame<'a> {
    pub flags: u8,
    pub selected: XrayRect,
    pub hovered: XrayRect,
    pub pad: [u8; 4],
    pub boxes: XrayBoxes<'a>,
}

impl<'a> XrayFrame<'a> {
    pub fn from_state(state: &'a XrayState) -> Self {
        Self {
            flags: state.flags,
            selected: state.selected,
            hovered: state.hovered,
            pad: state.pad,
            boxes: XrayBoxes::Slice(state.active_boxes()),
        }
    }

    pub fn to_state(&self) -> XrayState {
        let mut state = XrayState::empty();
        state.flags = self.flags;
        state.selected = self.selected;
        state.hovered = self.hovered;
        state.pad = self.pad;
        let count = self.boxes.len().min(MAX_XRAY_BOXES);
        state.box_count = count as u8;
        for (i, slot) in state.boxes.iter_mut().enumerate().take(count) {
            if let Some(b) = self.boxes.get(i) {
                *slot = b;
            }
        }
        state
    }
}

/// Real ECS layout box reported from device to host (`DeviceMsg::LayoutSnapshot`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceLayoutNode {
    pub entity_id: u32,
    pub parent_id: u32,
    pub rect: XrayRect,
    /// `[top, right, bottom, left]` resolved padding in pixels.
    pub pad: [u8; 4],
    /// `0` = container, `1` = text, `2` = interactive, `3` = canvas/media, `4` = other.
    pub kind: u8,
}

/// Zero-copy slice view over packed [`DeviceLayoutNode`] records inside a decoded frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutNodeSlice<'a> {
    raw: &'a [u8],
    count: usize,
}

impl<'a> LayoutNodeSlice<'a> {
    pub const fn from_raw(raw: &'a [u8], count: usize) -> Option<Self> {
        if raw.len() < count * DEVICE_LAYOUT_NODE_BYTES {
            return None;
        }
        Some(Self {
            raw: raw.split_at(count * DEVICE_LAYOUT_NODE_BYTES).0,
            count,
        })
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, idx: usize) -> Option<DeviceLayoutNode> {
        if idx >= self.count {
            return None;
        }
        let o = idx * DEVICE_LAYOUT_NODE_BYTES;
        let b = &self.raw[o..o + DEVICE_LAYOUT_NODE_BYTES];
        Some(DeviceLayoutNode {
            entity_id: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            parent_id: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            rect: XrayRect {
                x: i16::from_le_bytes([b[8], b[9]]),
                y: i16::from_le_bytes([b[10], b[11]]),
                w: u16::from_le_bytes([b[12], b[13]]),
                h: u16::from_le_bytes([b[14], b[15]]),
            },
            pad: [b[16], b[17], b[18], b[19]],
            kind: b[20],
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = DeviceLayoutNode> + '_ {
        (0..self.count).filter_map(|i| self.get(i))
    }
}

/// Explicitly typed scalar value aligned with `mirvm::Val` (zero ASCII ambiguity).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireVal<'a> {
    Bool(bool),
    I32(i32),
    /// Raw Q24.8 `Fixed::to_bits()` representation.
    FixedBits(i32),
    Str(&'a str),
}

/// Wire message type tags.
pub mod msg_id {
    // Host -> Device
    pub const HELLO: u8 = 0x01;
    pub const PING: u8 = 0x02;
    pub const MODULE_BEGIN: u8 = 0x03;
    pub const MODULE_CHUNK: u8 = 0x04;
    pub const MODULE_COMMIT: u8 = 0x05;
    pub const MODULE_ABORT: u8 = 0x06;
    pub const SELECT_PREVIEW: u8 = 0x07;
    pub const SET_THEME: u8 = 0x08;
    pub const SET_COLOR_TOKEN: u8 = 0x09;
    pub const RESET_COLOR_TOKENS: u8 = 0x0A;
    pub const SET_LOCALE: u8 = 0x0B;
    pub const SET_XRAY: u8 = 0x0C;
    pub const POINTER: u8 = 0x0D;
    pub const SET_MODEL_FIELD: u8 = 0x0E;
    pub const SET_PLAYBACK: u8 = 0x0F;
    pub const QUERY_LAYOUT: u8 = 0x10;
    pub const QUERY_MODELS: u8 = 0x11;

    // Device -> Host
    pub const WELCOME: u8 = 0x81;
    pub const PONG: u8 = 0x82;
    pub const ACK: u8 = 0x83;
    pub const MODULE_STATUS: u8 = 0x84;
    pub const TELEMETRY: u8 = 0x85;
    pub const LOG: u8 = 0x86;
    pub const LAYOUT_SNAPSHOT: u8 = 0x87;
    pub const MODEL_DELTA: u8 = 0x88;
    pub const DEVICE_POINTER: u8 = 0x89;
}

/// Host -> Device message (zero-copy borrow from decoded frame buffer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostMsg<'a> {
    Hello {
        proto_version: u8,
        max_frame: u16,
        window_size: u8,
    },
    Ping {
        timestamp_ms: u32,
    },
    ModuleBegin {
        total_len: u32,
        crc32: u32,
        token: &'a str,
    },
    ModuleChunk {
        offset: u32,
        data: &'a [u8],
    },
    ModuleCommit {
        preview_idx: u8,
        dark: bool,
        theme: &'a str,
    },
    ModuleAbort,
    SelectPreview {
        index: u8,
    },
    SetTheme {
        dark: bool,
        theme: &'a str,
    },
    SetColorToken {
        name: &'a str,
        rgba: [u8; 4],
    },
    ResetColorTokens,
    SetLocale {
        tag: &'a str,
    },
    SetXray(XrayFrame<'a>),
    Pointer {
        kind: PointerEventKind,
        x: i16,
        y: i16,
    },
    SetModelField {
        slot: u32,
        field_idx: u16,
        value: WireVal<'a>,
    },
    SetPlayback {
        paused: bool,
        time_scale_x100: u16,
    },
    /// Request the real ECS layout tree from the device.
    QueryLayout,
    /// Request a full snapshot of live VM Model fields from the device.
    QueryModels,
}

impl HostMsg<'_> {
    pub const fn msg_type(&self) -> u8 {
        match self {
            Self::Hello { .. } => msg_id::HELLO,
            Self::Ping { .. } => msg_id::PING,
            Self::ModuleBegin { .. } => msg_id::MODULE_BEGIN,
            Self::ModuleChunk { .. } => msg_id::MODULE_CHUNK,
            Self::ModuleCommit { .. } => msg_id::MODULE_COMMIT,
            Self::ModuleAbort => msg_id::MODULE_ABORT,
            Self::SelectPreview { .. } => msg_id::SELECT_PREVIEW,
            Self::SetTheme { .. } => msg_id::SET_THEME,
            Self::SetColorToken { .. } => msg_id::SET_COLOR_TOKEN,
            Self::ResetColorTokens => msg_id::RESET_COLOR_TOKENS,
            Self::SetLocale { .. } => msg_id::SET_LOCALE,
            Self::SetXray(_) => msg_id::SET_XRAY,
            Self::Pointer { .. } => msg_id::POINTER,
            Self::SetModelField { .. } => msg_id::SET_MODEL_FIELD,
            Self::SetPlayback { .. } => msg_id::SET_PLAYBACK,
            Self::QueryLayout => msg_id::QUERY_LAYOUT,
            Self::QueryModels => msg_id::QUERY_MODELS,
        }
    }
}

/// Device -> Host message (zero-copy borrow from decoded frame buffer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceMsg<'a> {
    Welcome {
        proto_version: u8,
        viewport_w: u16,
        viewport_h: u16,
        max_frame: u16,
        max_chunk: u16,
        max_module_bytes: u32,
        window_size: u8,
        caps: Caps,
        free_heap: u32,
        device_name: &'a str,
    },
    Pong {
        timestamp_ms: u32,
        viewport_w: u16,
        viewport_h: u16,
        free_heap: u32,
        fps_x10: u16,
        reloads: u16,
        xray_on: bool,
    },
    Ack {
        req_seq: u16,
        req_type: u8,
        status: StatusCode,
        arg: u32,
    },
    ModuleStatus {
        ok: bool,
        load_ms: u16,
        free_heap: u32,
        preview_count: u8,
        msg: &'a str,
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
        msg: &'a str,
    },
    /// Paginated chunk of real hardware ECS layout rectangles.
    LayoutSnapshot {
        viewport_w: u16,
        viewport_h: u16,
        total_nodes: u16,
        chunk_offset: u16,
        nodes: LayoutNodeSlice<'a>,
    },
    /// Real-time VM Model field mutation mirrored from device to host.
    ModelDelta {
        slot: u32,
        field_idx: u16,
        value: WireVal<'a>,
    },
    /// Physical pointer interaction mirrored from device to host.
    DevicePointer {
        kind: PointerEventKind,
        x: i16,
        y: i16,
    },
}

impl DeviceMsg<'_> {
    pub const fn msg_type(&self) -> u8 {
        match self {
            Self::Welcome { .. } => msg_id::WELCOME,
            Self::Pong { .. } => msg_id::PONG,
            Self::Ack { .. } => msg_id::ACK,
            Self::ModuleStatus { .. } => msg_id::MODULE_STATUS,
            Self::Telemetry { .. } => msg_id::TELEMETRY,
            Self::Log { .. } => msg_id::LOG,
            Self::LayoutSnapshot { .. } => msg_id::LAYOUT_SNAPSHOT,
            Self::ModelDelta { .. } => msg_id::MODEL_DELTA,
            Self::DevicePointer { .. } => msg_id::DEVICE_POINTER,
        }
    }
}
