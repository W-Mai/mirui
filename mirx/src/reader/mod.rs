mod container_layout;
mod entry;
mod finding;
mod flat_layout;
#[cfg(test)]
#[path = "../../tests/unit/reader/length.rs"]
mod length;
mod limits;
mod options;
mod preflight;
mod primary;
#[cfg(test)]
#[path = "../../tests/unit/reader/ranges.rs"]
mod ranges;
mod stream;

pub use crate::error::{ChunkOpenError, DuplicateChunkError, ReadError, SingleChunkError};
pub use crate::media::integrity::{
    IntegrityError, IntegrityRange, IntegrityScan, MediaIntegrityScan, RangeCheck,
};
pub use crate::media::{
    MediaFlags, MediaHeader, MediaLayout, MediaPayloadError, MediaSectionDescriptor,
    MediaSectionFlags, MediaSectionKind, MetadataScan, SectionScan, WholeDataScan,
};
pub use container_layout::{ChunkLocation, ContainerLayout};
pub use entry::{ChunkRef, ChunksOf, EntryIter};
pub use finding::{ComplianceFinding, FindingIter};
pub use flat_layout::FlatImageLayout;
pub use limits::PayloadLimits;
pub use options::{ReadOptions, TrailingBytesPolicy, UnknownCriticalPolicy};
pub use preflight::{
    ChunkProfile, ChunkView, FramesWithCodec, ImageWithCodec, PayloadLocation,
    PayloadValidationError, PayloadValidationFailure, StaticChunkProfile,
};
pub(crate) use preflight::{PreflightStatus, preflight_chunk, require_understood_critical};
pub use stream::{ReadAt, SliceReadError, StreamError, StreamImage, StreamImageInfo, StreamReader};

use crate::crc32;
use crate::header::{
    CHUNK_FILE_HEADER_LEN, ChunkFileHeader, FILE_HEADER_LEN, FLAT_HEADER_LEN, FileHeader,
    FlatHeader, Layout, MAGIC, VERSION_MAJOR, VERSION_MINOR,
};
use crate::wire::{read_u16_le, read_u32_le, slice};
use crate::{ChunkType, FlatImageView};
use entry::ChunkTableMeta;
use preflight::StaticProfile;

/// Parsed MIRX container header without payload allocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContainerHeader {
    Flat(FlatHeader),
    Chunk(ChunkFileHeader),
}

impl ContainerHeader {
    pub(crate) fn primary_type(self) -> Option<crate::ChunkType> {
        match self {
            Self::Flat(_) => None,
            Self::Chunk(header) => crate::ChunkType::new(header.primary_chunk_type),
        }
    }
    pub(crate) const fn file(self) -> FileHeader {
        match self {
            Self::Flat(header) => header.file,
            Self::Chunk(header) => header.file,
        }
    }
}

/// Zero-allocation structural view over one MIRX source buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    logical_len: usize,
    header: ContainerHeader,
    flat_image: Option<FlatImageView<'a>>,
    chunk_table: Option<ChunkTableMeta>,
}

impl<'a> Reader<'a> {
    /// Validates the container structure and rejects unrecognized `CRITICAL`
    /// chunks without linking standard payload validators or allocating.
    ///
    /// To validate specific critical chunk payloads with full dead-code
    /// elimination of unused media validators, use [`Self::open_for`] or
    /// [`Self::open_with_profile`]. To validate all known standard payloads in
    /// a container, call [`Self::validate_known_payloads`].
    pub fn open(bytes: &'a [u8]) -> Result<Self, ReadError> {
        Self::open_with(bytes, &ReadOptions::default())
    }

    /// Validates the container structure and critical-chunk policy using
    /// `options`, without linking standard payload validators.
    pub fn open_with(bytes: &'a [u8], options: &ReadOptions<'_>) -> Result<Self, ReadError> {
        let reader = Self::open_structural_with(bytes, options)?;
        reader.validate_structural_critical(options)?;
        Ok(reader)
    }

    /// Validates the container structure and every `CRITICAL` chunk recognized
    /// by the static profile `S`, rejecting unrecognized `CRITICAL` chunks
    /// unless declared in `options`.
    ///
    /// Only the validators referenced by `S` are linked; unrelated standard
    /// media validators are dead-code-eliminated.
    pub fn open_for<S: StaticChunkProfile>(
        bytes: &'a [u8],
        options: &ReadOptions<'_>,
    ) -> Result<Self, ReadError> {
        Self::open_with_profile(bytes, options, &StaticProfile::<S>::new())
    }

    /// Validates the container structure and every `CRITICAL` chunk recognized
    /// by `profile`, rejecting unrecognized `CRITICAL` chunks unless declared
    /// in `options`.
    pub fn open_with_profile<P: ChunkProfile>(
        bytes: &'a [u8],
        options: &ReadOptions<'_>,
        profile: &P,
    ) -> Result<Self, ReadError> {
        let reader = Self::open_structural_with(bytes, options)?;
        reader.validate_critical_with_profile(options, profile)?;
        Ok(reader)
    }

    /// Opens a structurally valid source without applying critical-payload policy.
    ///
    /// Document opening uses this seam to apply explicit per-type capability
    /// grants. Public Reader entry points remain strict unless explicitly
    /// configured via [`ReadOptions::allow_unknown_critical`].
    pub(crate) fn open_structural_with(
        bytes: &'a [u8],
        options: &ReadOptions<'_>,
    ) -> Result<Self, ReadError> {
        Self::open_structural_impl(bytes, options)
    }

    fn open_structural_impl(bytes: &'a [u8], options: &ReadOptions<'_>) -> Result<Self, ReadError> {
        let (layout, flat) = ContainerLayout::inspect(bytes, Some(bytes.len()), options)?;
        let header = layout.header;
        let logical_len = layout.logical_len();
        let flat_image = flat.map(|flat| FlatImageView::from_flat_layout(bytes, flat));
        let chunk_table = layout.table;
        if let Some(table) = chunk_table {
            table.validate_records(&bytes[..logical_len], logical_len)?;
        }

        if logical_len < bytes.len()
            && options.trailing_bytes_policy() == TrailingBytesPolicy::Reject
        {
            return Err(ReadError::TrailingBytes {
                logical_len,
                actual_len: bytes.len(),
            });
        }

        Ok(Self {
            bytes,
            logical_len,
            header,
            flat_image,
            chunk_table,
        })
    }

    #[cfg(test)]
    const fn header(&self) -> ContainerHeader {
        self.header
    }

    pub(crate) const fn file_header(&self) -> FileHeader {
        self.header.file()
    }

    pub const fn layout(&self) -> Layout {
        self.file_header().layout
    }

    pub const fn source(&self) -> &'a [u8] {
        self.bytes
    }

    pub const fn logical_len(&self) -> usize {
        self.logical_len
    }

    pub fn logical_source(&self) -> &'a [u8] {
        &self.bytes[..self.logical_len]
    }

    pub fn trailing_bytes(&self) -> &'a [u8] {
        &self.bytes[self.logical_len..]
    }

    pub const fn has_trailing_bytes(&self) -> bool {
        self.logical_len < self.bytes.len()
    }

    /// Returns the validated FLAT image.
    pub const fn flat_image(&self) -> Option<FlatImageView<'a>> {
        self.flat_image
    }

    pub fn chunks(&self) -> EntryIter<'a> {
        let bytes = self.logical_source();
        match self.chunk_table {
            Some(table) => EntryIter::new(bytes, table),
            None => EntryIter::empty(bytes),
        }
    }

    /// Iterates lazily over chunks matching `chunk_type` in table order.
    pub fn chunks_of(&self, chunk_type: ChunkType) -> ChunksOf<'a> {
        ChunksOf::new(self.chunks(), chunk_type)
    }

    /// Returns the unique chunk matching `chunk_type`, or an explicit error if
    /// missing or duplicated.
    pub fn single_chunk(&self, chunk_type: ChunkType) -> Result<ChunkRef<'a>, SingleChunkError> {
        let mut iter = self.chunks_of(chunk_type);
        let first = iter
            .next()
            .ok_or(SingleChunkError::Missing { chunk_type })?;
        if iter.next().is_some() {
            return Err(SingleChunkError::Duplicate { chunk_type });
        }
        Ok(first)
    }

    /// Returns the optional unique chunk matching `chunk_type`, or an error if
    /// more than one matching chunk exists.
    pub fn optional_single_chunk(
        &self,
        chunk_type: ChunkType,
    ) -> Result<Option<ChunkRef<'a>>, DuplicateChunkError> {
        let mut iter = self.chunks_of(chunk_type);
        let Some(first) = iter.next() else {
            return Ok(None);
        };
        if iter.next().is_some() {
            return Err(DuplicateChunkError::Duplicate { chunk_type });
        }
        Ok(Some(first))
    }

    /// Locates and opens the unique typed view `T` in this container.
    ///
    /// For [`crate::image::ImageView`], a `FLAT` container is adapted
    /// automatically without extra branching.
    pub fn open_single<T: ChunkView<'a>>(
        &self,
        limits: &PayloadLimits,
    ) -> Result<T, ChunkOpenError<T::Error>> {
        if let Some(flat) = self.flat_image {
            if let Some(result) = T::from_flat(flat, limits) {
                return result.map_err(ChunkOpenError::InvalidPayload);
            }
        }
        let chunk = self.single_chunk(T::chunk_type())?;
        T::from_chunk(chunk, limits).map_err(ChunkOpenError::InvalidPayload)
    }

    /// Opens the primary asset as typed view `T` when present and matching
    /// `T::chunk_type()`.
    ///
    /// For [`crate::image::ImageView`], a `FLAT` container is adapted
    /// automatically so callers do not branch on container layout.
    pub fn open_primary<T: ChunkView<'a>>(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<T>, T::Error> {
        if let Some(flat) = self.flat_image {
            return match T::from_flat(flat, limits) {
                Some(result) => result.map(Some),
                None => Ok(None),
            };
        }
        let Some(chunk) = self.primary() else {
            return Ok(None);
        };
        if chunk.chunk_type() != T::chunk_type() {
            return Ok(None);
        }
        T::from_chunk(chunk, limits).map(Some)
    }
}

fn chunk_logical_len(header: ChunkFileHeader, available: usize) -> Result<usize, ReadError> {
    if header.file_size < CHUNK_FILE_HEADER_LEN as u32 {
        return Err(ReadError::InvalidFileSize {
            declared: header.file_size,
            minimum: CHUNK_FILE_HEADER_LEN as u32,
        });
    }
    let logical_len = usize::try_from(header.file_size).map_err(|_| ReadError::SizeOverflow)?;
    if available < logical_len {
        return Err(ReadError::Truncated {
            needed: logical_len,
            available,
        });
    }
    Ok(logical_len)
}

fn parse_file_header(bytes: &[u8]) -> Result<FileHeader, ReadError> {
    require_len(bytes, FILE_HEADER_LEN)?;
    if bytes[..MAGIC.len()] != MAGIC {
        return Err(ReadError::BadMagic);
    }

    let version_major = bytes[4];
    let version_minor = bytes[5];
    if version_major != VERSION_MAJOR || version_minor != VERSION_MINOR {
        return Err(ReadError::UnsupportedVersion {
            major: version_major,
            minor: version_minor,
        });
    }
    if bytes[7] != 0 {
        return Err(ReadError::ReservedNonZero { offset: 7 });
    }

    let layout = Layout::from_u8(bytes[6]).ok_or(ReadError::UnknownLayout(bytes[6]))?;
    Ok(FileHeader {
        version_major,
        version_minor,
        layout,
        flags: bytes[7],
    })
}

fn parse_flat_header(bytes: &[u8], file: FileHeader) -> Result<FlatHeader, ReadError> {
    require_len(bytes, FLAT_HEADER_LEN)?;
    require_zero(bytes, &[9, 10, 11])?;
    validate_crc(bytes, 24, 24)?;

    Ok(FlatHeader {
        file,
        color_format: bytes[8],
        width: read_u32(bytes, 12)?,
        height: read_u32(bytes, 16)?,
        stride: read_u32(bytes, 20)?,
        header_crc32: read_u32(bytes, 24)?,
    })
}

fn parse_chunk_header(bytes: &[u8], file: FileHeader) -> Result<ChunkFileHeader, ReadError> {
    require_len(bytes, CHUNK_FILE_HEADER_LEN)?;
    require_zero(bytes, &[10, 11, 36, 37, 38, 39])?;
    validate_crc(bytes, 40, 40)?;

    Ok(ChunkFileHeader {
        file,
        chunk_count: read_u16(bytes, 8)?,
        chunk_table_offset: read_u32(bytes, 12)?,
        file_size: read_u32(bytes, 16)?,
        primary_chunk_type: read_u16(bytes, 20)?,
        primary_sample_layout: read_u16(bytes, 22)?,
        primary_width: read_u32(bytes, 24)?,
        primary_height: read_u32(bytes, 28)?,
        primary_stride: read_u32(bytes, 32)?,
        header_crc32: read_u32(bytes, 40)?,
    })
}

fn require_len(bytes: &[u8], needed: usize) -> Result<(), ReadError> {
    if bytes.len() < needed {
        return Err(ReadError::Truncated {
            needed,
            available: bytes.len(),
        });
    }
    Ok(())
}

fn require_zero(bytes: &[u8], offsets: &[usize]) -> Result<(), ReadError> {
    for &offset in offsets {
        if bytes[offset] != 0 {
            return Err(ReadError::ReservedNonZero { offset });
        }
    }
    Ok(())
}

fn validate_crc(bytes: &[u8], covered_len: usize, stored_offset: usize) -> Result<(), ReadError> {
    let covered = slice(bytes, 0, covered_len).ok_or(ReadError::Truncated {
        needed: covered_len,
        available: bytes.len(),
    })?;
    let expected = read_u32(bytes, stored_offset)?;
    let actual = crc32(covered);
    if expected != actual {
        return Err(ReadError::HeaderCrcMismatch { expected, actual });
    }
    Ok(())
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ReadError> {
    read_u16_le(bytes, offset).ok_or(ReadError::Truncated {
        needed: offset.saturating_add(2),
        available: bytes.len(),
    })
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ReadError> {
    read_u32_le(bytes, offset).ok_or(ReadError::Truncated {
        needed: offset.saturating_add(4),
        available: bytes.len(),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/reader/tests.rs"]
mod tests;
