#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ParseError {
    InvalidImage(crate::ImagePayloadError),
    Truncated,
    BadMagic,
    UnsupportedVersion { major: u8, minor: u8 },
    UnknownLayout(u8),
    HeaderCrcMismatch { expected: u32, actual: u32 },
    UnknownColorFormat(u8),
    DimensionOverflow,
    UnknownCriticalChunk(u16),
    ReservedNonZero,
}

use crate::font::FontError;
use crate::frames::FramesError;
use crate::meta::{MetaDecodeError, MetaEncodeError};
use crate::model::{ChunkType, InvalidChunkType};
use crate::palette::{PaletteDecodeError, PaletteEncodeError};
use crate::payload::image::ImagePayloadError;
use crate::reader::PayloadValidationError;
use crate::scene::{VectorEncodeError, VectorReadError};

/// Failures while opening or structurally inspecting MIRX bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ReadError {
    Truncated {
        needed: usize,
        available: usize,
    },
    BadMagic,
    UnsupportedVersion {
        major: u8,
        minor: u8,
    },
    UnknownLayout(u8),
    ReservedNonZero {
        offset: usize,
    },
    HeaderCrcMismatch {
        expected: u32,
        actual: u32,
    },
    UnknownColorFormat(u8),
    StrideTooSmall {
        minimum: u32,
        actual: u32,
    },
    SizeOverflow,
    InvalidFileSize {
        declared: u32,
        minimum: u32,
    },
    TrailingBytes {
        logical_len: usize,
        actual_len: usize,
    },
    TooManyChunks {
        count: u16,
        limit: u16,
    },
    ChunkTableBeforeHeader {
        offset: u32,
    },
    ChunkTableOutOfBounds {
        offset: u32,
        count: u16,
        file_size: u32,
    },
    ChunkPayloadOutOfBounds {
        index: u16,
        offset: u32,
        size: u32,
    },
    ChunkPayloadOverlapsHeader {
        index: u16,
        offset: u32,
        size: u32,
    },
    ChunkPayloadOverlapsTable {
        index: u16,
        offset: u32,
        size: u32,
    },
    CriticalPayload(PayloadValidationError),
    UnknownCriticalChunk {
        index: u16,
        chunk_type: ChunkType,
        payload_offset: u32,
    },
    InvalidChunkType,
}

impl From<InvalidChunkType> for ReadError {
    fn from(_: InvalidChunkType) -> Self {
        Self::InvalidChunkType
    }
}

/// Failures while constructing an editable document.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DocumentError {
    Read(ReadError),
    AllocationFailed,
}

impl From<ReadError> for DocumentError {
    fn from(value: ReadError) -> Self {
        Self::Read(value)
    }
}

/// Failures from an in-memory document mutation.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum EditError {
    /// The source retains bytes after its logical MIRX boundary.
    PreservedTrailingBytesReadOnly,
    InvalidChunkId,
    InvalidChunkType,
    ChunkLayoutRequired,
    FlatLayoutRequired,
    /// The current CHUNK state cannot be represented as one lossless FLAT image.
    NotRepresentableAsFlat,
    /// The edit would place another same-typed node before the primary node.
    WouldShadowPrimary,
    /// The selected payload cannot provide primary display hints mechanically.
    PrimaryHintsRequired {
        chunk_type: ChunkType,
    },
    /// Explicit primary hints do not match the selected payload contract.
    InvalidPrimaryHints {
        chunk_type: ChunkType,
    },
    ChunkIdExhausted,
    AllocationFailed,
    RelocationAssumptionRequired {
        chunk_type: ChunkType,
    },
    CriticalAssumptionRequired {
        chunk_type: ChunkType,
    },
    ReservedFlagBits {
        bits: u16,
    },
    InvalidPayload(ImagePayloadError),
    InvalidFont(FontError),
    InvalidVector(VectorEncodeError),
    InvalidMeta(MetaEncodeError),
    InvalidPalette(PaletteEncodeError),
    InvalidFrames(FramesError),
    InvalidModule(crate::module::ModuleReadError),
    NonContiguousPayload {
        chunk_type: ChunkType,
    },
}

/// Failures while resolving and decoding a FONT node from a document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FontAccessError {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk is not a FONT node.
    UnexpectedChunkType { actual: ChunkType },
    /// The selected raw node has no contiguous FONT payload representation.
    NonContiguousPayload,
    /// The selected FONT payload violates its typed contract.
    InvalidPayload(FontError),
    /// Owned metric or atlas-data storage could not be reserved.
    AllocationFailed,
}

impl From<FontError> for FontAccessError {
    fn from(value: FontError) -> Self {
        match value {
            FontError::AllocationFailed => Self::AllocationFailed,
            error => Self::InvalidPayload(error),
        }
    }
}

/// Failures while opening a MIRX container and decoding its FONT chunk.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FontLoadError {
    /// Opening or structurally validating the MIRX container failed.
    Container(ReadError),
    /// The MIRX container contains no FONT chunk.
    MissingFont,
    /// Decoding the selected FONT payload failed.
    InvalidFont(FontError),
}

impl From<ReadError> for FontLoadError {
    fn from(value: ReadError) -> Self {
        Self::Container(value)
    }
}

impl From<FontError> for FontLoadError {
    fn from(value: FontError) -> Self {
        Self::InvalidFont(value)
    }
}

impl core::fmt::Display for FontLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Container(err) => write!(f, "invalid MIRX container: {err:?}"),
            Self::MissingFont => f.write_str("MIRX container does not contain a FONT chunk"),
            Self::InvalidFont(err) => write!(f, "invalid MIRX FONT payload: {err:?}"),
        }
    }
}

impl core::error::Error for FontLoadError {}

/// Failures while opening a MIRX container and decoding its VECTOR chunk.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum VectorLoadError {
    /// Opening or structurally validating the MIRX container failed.
    Container(ReadError),
    /// The MIRX container contains no VECTOR chunk.
    MissingVector,
    /// Decoding the selected VECTOR payload failed.
    InvalidVector(VectorReadError),
}

impl From<ReadError> for VectorLoadError {
    fn from(value: ReadError) -> Self {
        Self::Container(value)
    }
}

impl From<VectorReadError> for VectorLoadError {
    fn from(value: VectorReadError) -> Self {
        Self::InvalidVector(value)
    }
}

impl core::fmt::Display for VectorLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Container(err) => write!(f, "invalid MIRX container: {err:?}"),
            Self::MissingVector => f.write_str("MIRX container does not contain a VECTOR chunk"),
            Self::InvalidVector(err) => write!(f, "invalid MIRX VECTOR payload: {err:?}"),
        }
    }
}

impl core::error::Error for VectorLoadError {}

/// Failures while resolving and decoding a VECTOR node from a document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum VectorAccessError {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk is not a VECTOR node.
    UnexpectedChunkType { actual: ChunkType },
    /// The selected raw node has no contiguous VECTOR payload representation.
    NonContiguousPayload,
    /// The selected VECTOR payload violates its typed contract.
    InvalidPayload(VectorReadError),
    /// Owned scene storage could not be reserved.
    AllocationFailed,
}

/// Failures while resolving and validating a META node from a document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MetaAccessError {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk is not a META node.
    UnexpectedChunkType { actual: ChunkType },
    /// The selected raw node has no contiguous META payload representation.
    NonContiguousPayload,
    /// The selected META payload violates its typed contract.
    InvalidPayload(MetaDecodeError),
}

impl From<MetaDecodeError> for MetaAccessError {
    fn from(value: MetaDecodeError) -> Self {
        Self::InvalidPayload(value)
    }
}

/// Failures while resolving and validating a PALETTE node from a document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PaletteAccessError {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk is not a PALETTE node.
    UnexpectedChunkType { actual: ChunkType },
    /// The selected raw node has no contiguous PALETTE payload representation.
    NonContiguousPayload,
    /// The selected PALETTE payload violates its typed contract.
    InvalidPayload(PaletteDecodeError),
}

impl From<PaletteDecodeError> for PaletteAccessError {
    fn from(value: PaletteDecodeError) -> Self {
        Self::InvalidPayload(value)
    }
}

/// Failures while resolving and validating a FRAMES node from a document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FramesAccessError {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk is not a FRAMES node.
    UnexpectedChunkType { actual: ChunkType },
    /// The selected raw node has no contiguous FRAMES payload representation.
    NonContiguousPayload,
    /// The selected FRAMES payload violates its typed contract.
    InvalidPayload(FramesError),
}

impl From<FramesError> for FramesAccessError {
    fn from(value: FramesError) -> Self {
        Self::InvalidPayload(value)
    }
}

impl From<VectorReadError> for VectorAccessError {
    fn from(value: VectorReadError) -> Self {
        match value {
            VectorReadError::AllocationFailed => Self::AllocationFailed,
            error => Self::InvalidPayload(error),
        }
    }
}

/// Failures while resolving and decoding an IMAGE node from a document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ImageAccessError {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk is not an IMAGE node.
    UnexpectedChunkType { actual: ChunkType },
    /// The selected IMAGE payload violates its typed contract.
    InvalidPayload(ImagePayloadError),
}

impl From<ImagePayloadError> for ImageAccessError {
    fn from(value: ImagePayloadError) -> Self {
        Self::InvalidPayload(value)
    }
}

/// Failures while planning or emitting MIRX bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum EncodeError {
    /// The source retains bytes after its logical MIRX boundary.
    PreservedTrailingBytesReadOnly,
    /// The selected output layout cannot represent the document without loss.
    NotRepresentableAsFlat,
    /// The document contains more table records than the CHUNK wire field can hold.
    TooManyChunks {
        count: usize,
    },
    /// The selected primary payload has no serializable display hints.
    PrimaryHintsRequired {
        chunk_type: ChunkType,
    },
    /// A raw payload has not been declared safe to move during rewrite.
    RelocationAssumptionRequired {
        index: u16,
        chunk_type: ChunkType,
    },
    /// A critical raw payload has not been declared semantically understood.
    CriticalAssumptionRequired {
        index: u16,
        chunk_type: ChunkType,
    },
    /// Reserved MIRX 1.0 flag bits lack an explicit preservation decision.
    ReservedFlagBits {
        index: u16,
        chunk_type: ChunkType,
        bits: u16,
    },
    /// A structured payload representation violates its own encoded contract.
    InvalidPayload {
        chunk_type: ChunkType,
    },
    SizeOverflow,
    BufferTooSmall {
        needed: usize,
        available: usize,
    },
    AllocationFailed,
}
