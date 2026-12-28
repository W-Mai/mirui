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
use crate::meta::MetaEncodeError;
use crate::model::{ChunkType, InvalidChunkType};
use crate::palette::PaletteEncodeError;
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

impl core::fmt::Display for ReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated { needed, available } => {
                write!(
                    f,
                    "truncated MIRX input: need {needed} bytes, got {available}"
                )
            }
            Self::BadMagic => f.write_str("invalid MIRX magic header"),
            Self::UnsupportedVersion { major, minor } => {
                write!(f, "unsupported MIRX version {major}.{minor}")
            }
            Self::UnknownLayout(layout) => write!(f, "unknown MIRX container layout {layout}"),
            Self::ReservedNonZero { offset } => {
                write!(
                    f,
                    "non-zero reserved MIRX header/table byte at offset {offset}"
                )
            }
            Self::HeaderCrcMismatch { expected, actual } => write!(
                f,
                "MIRX header CRC mismatch: expected {expected:#010x}, actual {actual:#010x}"
            ),
            Self::UnknownColorFormat(code) => write!(f, "unknown MIRX color format {code}"),
            Self::StrideTooSmall { minimum, actual } => {
                write!(f, "MIRX stride too small: minimum {minimum}, got {actual}")
            }
            Self::SizeOverflow => f.write_str("MIRX container size overflow"),
            Self::InvalidFileSize { declared, minimum } => write!(
                f,
                "invalid MIRX file size: declared {declared}, minimum {minimum}"
            ),
            Self::TrailingBytes {
                logical_len,
                actual_len,
            } => write!(
                f,
                "unexpected trailing MIRX bytes: logical length {logical_len}, actual {actual_len}"
            ),
            Self::TooManyChunks { count, limit } => {
                write!(f, "too many MIRX chunks: {count} exceeds limit {limit}")
            }
            Self::ChunkTableBeforeHeader { offset } => {
                write!(f, "MIRX chunk table offset {offset} overlaps header")
            }
            Self::ChunkTableOutOfBounds {
                offset,
                count,
                file_size,
            } => write!(
                f,
                "MIRX chunk table ({count} entries at offset {offset}) exceeds file size {file_size}"
            ),
            Self::ChunkPayloadOutOfBounds {
                index,
                offset,
                size,
            } => write!(
                f,
                "MIRX chunk #{index} payload ({size} bytes at offset {offset}) is out of bounds"
            ),
            Self::ChunkPayloadOverlapsHeader {
                index,
                offset,
                size,
            } => write!(
                f,
                "MIRX chunk #{index} payload ({size} bytes at offset {offset}) overlaps header"
            ),
            Self::ChunkPayloadOverlapsTable {
                index,
                offset,
                size,
            } => write!(
                f,
                "MIRX chunk #{index} payload ({size} bytes at offset {offset}) overlaps chunk table"
            ),
            Self::CriticalPayload(err) => write!(f, "critical payload validation failed: {err}"),
            Self::UnknownCriticalChunk {
                index,
                chunk_type,
                payload_offset,
            } => write!(
                f,
                "unknown critical chunk #{index} ({chunk_type}) at offset {payload_offset}"
            ),
            Self::InvalidChunkType => f.write_str("invalid zero chunk type in MIRX table"),
        }
    }
}

impl core::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::CriticalPayload(err) => Some(err),
            _ => None,
        }
    }
}

/// Failure while looking up one required unique chunk in a [`crate::Reader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SingleChunkError {
    /// No chunk of the requested type exists in the container.
    Missing { chunk_type: ChunkType },
    /// More than one chunk of the requested type exists in the container.
    Duplicate { chunk_type: ChunkType },
}

impl core::fmt::Display for SingleChunkError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Missing { chunk_type } => write!(f, "missing required {chunk_type} chunk"),
            Self::Duplicate { chunk_type } => write!(f, "duplicate {chunk_type} chunk"),
        }
    }
}

impl core::error::Error for SingleChunkError {}

/// Failure while looking up one optional unique chunk in a [`crate::Reader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DuplicateChunkError {
    /// More than one chunk of the requested type exists in the container.
    Duplicate { chunk_type: ChunkType },
}

impl core::fmt::Display for DuplicateChunkError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Duplicate { chunk_type } => write!(f, "duplicate {chunk_type} chunk"),
        }
    }
}

impl core::error::Error for DuplicateChunkError {}

/// Failure while locating and opening one required unique typed chunk in a [`crate::Reader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkOpenError<E> {
    /// No chunk of the requested type exists in the container.
    Missing { chunk_type: ChunkType },
    /// More than one chunk of the requested type exists in the container.
    Duplicate { chunk_type: ChunkType },
    /// The located chunk failed typed opening or validation.
    InvalidPayload(E),
}

impl<E> From<SingleChunkError> for ChunkOpenError<E> {
    fn from(value: SingleChunkError) -> Self {
        match value {
            SingleChunkError::Missing { chunk_type } => Self::Missing { chunk_type },
            SingleChunkError::Duplicate { chunk_type } => Self::Duplicate { chunk_type },
        }
    }
}

impl<E: core::fmt::Display> core::fmt::Display for ChunkOpenError<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Missing { chunk_type } => write!(f, "missing required {chunk_type} chunk"),
            Self::Duplicate { chunk_type } => write!(f, "duplicate {chunk_type} chunk"),
            Self::InvalidPayload(err) => write!(f, "invalid chunk payload: {err}"),
        }
    }
}

impl<E: core::error::Error + 'static> core::error::Error for ChunkOpenError<E> {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::InvalidPayload(err) => Some(err),
            _ => None,
        }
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

impl core::fmt::Display for DocumentError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Read(err) => write!(f, "failed to open MIRX document: {err}"),
            Self::AllocationFailed => f.write_str("MIRX document allocation failed"),
        }
    }
}

impl core::error::Error for DocumentError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Read(err) => Some(err),
            Self::AllocationFailed => None,
        }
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
    InvalidAudio(crate::audio::AudioReadError),
    NonContiguousPayload {
        chunk_type: ChunkType,
    },
}

impl core::fmt::Display for EditError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PreservedTrailingBytesReadOnly => {
                f.write_str("document with preserved trailing bytes is read-only")
            }
            Self::InvalidChunkId => f.write_str("invalid MIRX chunk id"),
            Self::InvalidChunkType => f.write_str("invalid or mismatched MIRX chunk type"),
            Self::ChunkLayoutRequired => f.write_str("operation requires CHUNK layout"),
            Self::FlatLayoutRequired => f.write_str("operation requires FLAT layout"),
            Self::NotRepresentableAsFlat => {
                f.write_str("document cannot be represented losslessly in FLAT layout")
            }
            Self::WouldShadowPrimary => f.write_str(
                "edit would place another chunk of the same type before the primary chunk",
            ),
            Self::PrimaryHintsRequired { chunk_type } => {
                write!(
                    f,
                    "explicit primary hints are required for {chunk_type} chunk"
                )
            }
            Self::InvalidPrimaryHints { chunk_type } => {
                write!(f, "invalid primary hints for {chunk_type} chunk")
            }
            Self::ChunkIdExhausted => f.write_str("MIRX document chunk id counter exhausted"),
            Self::AllocationFailed => f.write_str("MIRX document edit allocation failed"),
            Self::RelocationAssumptionRequired { chunk_type } => write!(
                f,
                "explicit relocation assumption required for opaque {chunk_type} chunk"
            ),
            Self::CriticalAssumptionRequired { chunk_type } => write!(
                f,
                "explicit critical semantics assumption required for opaque {chunk_type} chunk"
            ),
            Self::ReservedFlagBits { bits } => {
                write!(f, "unsupported reserved MIRX chunk flag bits {bits:#06x}")
            }
            Self::InvalidPayload(err) => write!(f, "invalid IMAGE payload: {err}"),
            Self::InvalidFont(err) => write!(f, "invalid FONT payload: {err}"),
            Self::InvalidVector(err) => write!(f, "invalid VECTOR payload: {err}"),
            Self::InvalidMeta(err) => write!(f, "invalid META payload: {err}"),
            Self::InvalidPalette(err) => write!(f, "invalid PALETTE payload: {err}"),
            Self::InvalidFrames(err) => write!(f, "invalid FRAMES payload: {err}"),
            Self::InvalidModule(err) => write!(f, "invalid MODULE payload: {err}"),
            Self::InvalidAudio(err) => write!(f, "invalid AUDIO payload: {err}"),
            Self::NonContiguousPayload { chunk_type } => {
                write!(f, "{chunk_type} chunk has a non-contiguous payload")
            }
        }
    }
}

impl core::error::Error for EditError {}

/// Failures while resolving, validating, or decoding a typed chunk from a [`crate::Document`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ChunkAccessError<E> {
    /// Stable chunk identities are available only in CHUNK layout.
    ChunkLayoutRequired,
    /// The identity does not name a live chunk in this document session.
    InvalidChunkId,
    /// The selected chunk has a different type than requested.
    UnexpectedChunkType {
        expected: ChunkType,
        actual: ChunkType,
    },
    /// The selected node does not have a contiguous payload representation.
    NonContiguousPayload,
    /// The selected payload violates its typed contract.
    InvalidPayload(E),
    /// Owned decoded storage could not be reserved.
    AllocationFailed,
}

impl<E> From<E> for ChunkAccessError<E> {
    fn from(value: E) -> Self {
        Self::InvalidPayload(value)
    }
}

impl<E: core::fmt::Display> core::fmt::Display for ChunkAccessError<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ChunkLayoutRequired => f.write_str("chunk access requires CHUNK layout"),
            Self::InvalidChunkId => f.write_str("invalid MIRX chunk id"),
            Self::UnexpectedChunkType { expected, actual } => {
                write!(f, "expected {expected} chunk, found {actual}")
            }
            Self::NonContiguousPayload => f.write_str("chunk payload is not contiguous"),
            Self::InvalidPayload(err) => write!(f, "invalid chunk payload: {err}"),
            Self::AllocationFailed => f.write_str("chunk decode allocation failed"),
        }
    }
}

impl<E: core::error::Error + 'static> core::error::Error for ChunkAccessError<E> {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::InvalidPayload(err) => Some(err),
            _ => None,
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
            Self::Container(err) => write!(f, "invalid MIRX container: {err}"),
            Self::MissingFont => f.write_str("MIRX container does not contain a FONT chunk"),
            Self::InvalidFont(err) => write!(f, "invalid MIRX FONT payload: {err}"),
        }
    }
}

impl core::error::Error for FontLoadError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Container(err) => Some(err),
            Self::MissingFont => None,
            Self::InvalidFont(err) => Some(err),
        }
    }
}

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
            Self::Container(err) => write!(f, "invalid MIRX container: {err}"),
            Self::MissingVector => f.write_str("MIRX container does not contain a VECTOR chunk"),
            Self::InvalidVector(err) => write!(f, "invalid MIRX VECTOR payload: {err}"),
        }
    }
}

impl core::error::Error for VectorLoadError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Container(err) => Some(err),
            Self::MissingVector => None,
            Self::InvalidVector(err) => Some(err),
        }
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

impl core::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PreservedTrailingBytesReadOnly => {
                f.write_str("document with preserved trailing bytes cannot be re-encoded")
            }
            Self::NotRepresentableAsFlat => {
                f.write_str("document cannot be encoded losslessly in FLAT layout")
            }
            Self::TooManyChunks { count } => {
                write!(f, "chunk count {count} exceeds MIRX wire limit")
            }
            Self::PrimaryHintsRequired { chunk_type } => {
                write!(
                    f,
                    "primary {chunk_type} chunk requires explicit display hints"
                )
            }
            Self::RelocationAssumptionRequired { index, chunk_type } => write!(
                f,
                "chunk #{index} ({chunk_type}) requires an explicit relocation assumption"
            ),
            Self::CriticalAssumptionRequired { index, chunk_type } => write!(
                f,
                "critical chunk #{index} ({chunk_type}) requires explicit critical-semantics assumption"
            ),
            Self::ReservedFlagBits {
                index,
                chunk_type,
                bits,
            } => write!(
                f,
                "chunk #{index} ({chunk_type}) has unhandled reserved flag bits {bits:#06x}"
            ),
            Self::InvalidPayload { chunk_type } => {
                write!(f, "invalid {chunk_type} payload during encode")
            }
            Self::SizeOverflow => f.write_str("MIRX encode size overflow"),
            Self::BufferTooSmall { needed, available } => {
                write!(
                    f,
                    "MIRX encode buffer too small: need {needed}, got {available}"
                )
            }
            Self::AllocationFailed => f.write_str("MIRX encode allocation failed"),
        }
    }
}

impl core::error::Error for EncodeError {}

macro_rules! impl_debug_error {
    ($($ty:path),+ $(,)?) => {
        $(
            impl core::fmt::Display for $ty {
                fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                    core::fmt::Debug::fmt(self, f)
                }
            }

            impl core::error::Error for $ty {}
        )+
    };
}

impl_debug_error!(
    crate::coding::FrameDeltaError,
    crate::coding::FrequencyError,
    crate::coding::Lz4Error,
    crate::coding::PixelError,
    crate::coding::RleError,
    crate::font::CmapIndexError,
    crate::font::EncodedGlyphError,
    crate::font::FontError,
    crate::font::FontFaceError,
    crate::font::FontMetadataError,
    crate::font::FontRepresentationError,
    crate::font::FontSelectionError,
    crate::font::GlyphIdsError,
    crate::font::GlyphMapError,
    crate::font::GlyphStorageError,
    crate::font::GlyphSurfaceRecordError,
    crate::font::PlacementError,
    crate::font::RepresentationRecordError,
    crate::font::RepresentationTableError,
    crate::font::ShapingDataError,
    crate::frames::FrameCompositionError,
    crate::frames::FrameMapError,
    crate::frames::FrameSelectionError,
    crate::frames::FrameSequenceError,
    crate::frames::FrameTimingError,
    crate::frames::FrameWriteError,
    crate::frames::FramesEncodeError,
    crate::frames::FramesError,
    crate::frames::KeyframeIndexError,
    crate::image::AtlasMapError,
    crate::image::ColorDescriptionError,
    crate::image::CoverageError,
    crate::image::DecodeError,
    crate::image::DecodeRequestError,
    crate::image::EncodedGroupError,
    crate::image::EncodedImageError,
    crate::image::ImageEncodeError,
    crate::image::PlaneAccessError,
    crate::image::PlaneMemoryError,
    crate::image::PlaneMemoryRecordError,
    crate::image::RegionError,
    crate::image::SurfaceCopyError,
    crate::image::SurfaceError,
    crate::image::SurfaceRecordError,
    crate::image::TileGridError,
    crate::image::UnitDecodeError,
    crate::image::UnitGroupError,
    crate::media::CodingTableError,
    crate::media::IntegrityError,
    crate::media::InvalidMediaSectionKind,
    crate::media::MediaPayloadError,
    crate::media::UnitIndexError,
    crate::media::UnitSelectionError,
);
