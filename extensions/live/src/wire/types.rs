//! Core protocol constants, capability flags, status codes, pointer phases, and typed scalars.

pub const PROTOCOL_VERSION: u8 = 3;
pub const DEFAULT_MAX_FRAME: usize = 300;
pub const DEFAULT_MAX_ENCODED_FRAME: usize = super::cobs::max_cobs_len(DEFAULT_MAX_FRAME);
pub const DEFAULT_MAX_CHUNK: usize = 224;

/// Device capability bitflags advertised in `Welcome`.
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
    /// The host can page through installed native IDs with QueryCaps.
    pub const NATIVE_MANIFEST: Self = Self(1 << 9);
    /// The device can persist the active `.mirx` module for standalone boot via `PinModule`.
    pub const PIN_MODULE: Self = Self(1 << 10);
    /// The device supports Copy-Literal differential `.mirx` transfer (`ModuleDeltaBegin` / `QueryActiveChunks`).
    pub const DELTA_TRANSFER: Self = Self(1 << 11);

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
    StorageError = 12,
    BaseMismatch = 13,
}

impl StatusCode {
    const TABLE: [Self; 14] = [
        Self::Ok,
        Self::TooLarge,
        Self::OutOfMemory,
        Self::OutOfOrder,
        Self::Incomplete,
        Self::CrcMismatch,
        Self::InvalidPayload,
        Self::NotFound,
        Self::Busy,
        Self::Unsupported,
        Self::Timeout,
        Self::VmError,
        Self::StorageError,
        Self::BaseMismatch,
    ];

    pub const fn from_u8(v: u8) -> Self {
        if (v as usize) < Self::TABLE.len() {
            Self::TABLE[v as usize]
        } else {
            Self::InvalidPayload
        }
    }

    pub const fn is_ok(self) -> bool {
        matches!(self, Self::Ok)
    }
}

/// Pointer event phase for remote injection and device pointer mirroring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PointerEventKind {
    Down = 0,
    Move = 1,
    Up = 2,
}

impl PointerEventKind {
    const TABLE: [Self; 3] = [Self::Down, Self::Move, Self::Up];

    pub const fn from_u8(v: u8) -> Option<Self> {
        if (v as usize) < Self::TABLE.len() {
            Some(Self::TABLE[v as usize])
        } else {
            None
        }
    }

    pub const fn as_str(self) -> &'static str {
        const NAMES: [&str; 3] = ["down", "move", "up"];
        NAMES[self as usize]
    }
}

/// Explicitly typed scalar value aligned with `mirvm::Val`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireVal<'a> {
    Bool(bool),
    I32(i32),
    FixedBits(i32),
    Str(&'a str),
}
