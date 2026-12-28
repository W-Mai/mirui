use crate::image::{ImageReadError, ImageView};
use core::iter::FusedIterator;
use core::ops::Range;

use crate::extension::ExtensionChunk;
use crate::frames::{FramesError, FramesView};
use crate::header::{CHUNK_FILE_HEADER_LEN, CHUNK_TABLE_ENTRY_LEN, ChunkFileHeader};
use crate::meta::{Meta, MetaDecodeError, MetaView};
use crate::palette::{Palette, PaletteDecodeError, PaletteView};
use crate::reader::ReadError;
use crate::scene::{Scene, VectorReadError};
use crate::wire::{read_u16_le, read_u32_le, slice};
use crate::{ChunkFlags, ChunkType, PayloadLimits};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct EntryRecord {
    pub(super) chunk_type: ChunkType,
    pub(super) flags: ChunkFlags,
    pub(super) payload_offset: u32,
    pub(super) payload_size: u32,
}

fn decode_record(record: &[u8]) -> Option<EntryRecord> {
    Some(EntryRecord {
        chunk_type: ChunkType::new(read_u16_le(record, 0)?)?,
        flags: ChunkFlags::from_bits_retain(read_u16_le(record, 2)?),
        payload_offset: read_u32_le(record, 4)?,
        payload_size: read_u32_le(record, 8)?,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TableMetaError {
    TooManyChunks,
    BeforeHeader,
    OutOfBounds,
    SizeOverflow,
}

impl TableMetaError {
    #[cold]
    #[inline(never)]
    fn into_read_error(self, header: ChunkFileHeader, max_chunks: u16) -> ReadError {
        match self {
            Self::TooManyChunks => ReadError::TooManyChunks {
                count: header.chunk_count,
                limit: max_chunks,
            },
            Self::BeforeHeader => ReadError::ChunkTableBeforeHeader {
                offset: header.chunk_table_offset,
            },
            Self::OutOfBounds => ReadError::ChunkTableOutOfBounds {
                offset: header.chunk_table_offset,
                count: header.chunk_count,
                file_size: header.file_size,
            },
            Self::SizeOverflow => ReadError::SizeOverflow,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RecordCheckError {
    SizeOverflow,
    Truncated { needed: usize, available: usize },
    ReservedNonZero { offset: usize },
    InvalidChunkType,
    OutOfBounds { offset: u32, size: u32 },
    OverlapsHeader { offset: u32, size: u32 },
    OverlapsTable { offset: u32, size: u32 },
}

impl RecordCheckError {
    #[cold]
    #[inline(never)]
    fn into_read_error(self, index: usize) -> ReadError {
        match self {
            Self::SizeOverflow => ReadError::SizeOverflow,
            Self::Truncated { needed, available } => ReadError::Truncated { needed, available },
            Self::ReservedNonZero { offset } => ReadError::ReservedNonZero { offset },
            Self::InvalidChunkType => ReadError::InvalidChunkType,
            Self::OutOfBounds { offset, size } => ReadError::ChunkPayloadOutOfBounds {
                index: index as u16,
                offset,
                size,
            },
            Self::OverlapsHeader { offset, size } => ReadError::ChunkPayloadOverlapsHeader {
                index: index as u16,
                offset,
                size,
            },
            Self::OverlapsTable { offset, size } => ReadError::ChunkPayloadOverlapsTable {
                index: index as u16,
                offset,
                size,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ChunkTableMeta {
    offset: usize,
    count: usize,
}

impl ChunkTableMeta {
    pub(super) fn validate_records(self, bytes: &[u8], file_size: usize) -> Result<(), ReadError> {
        let file_size = u32::try_from(file_size).map_err(|_| ReadError::SizeOverflow)?;
        for index in 0..self.count {
            let record_offset = self.record_offset(index)?;
            let record =
                slice(bytes, record_offset, CHUNK_TABLE_ENTRY_LEN).ok_or(ReadError::Truncated {
                    needed: record_offset.saturating_add(CHUNK_TABLE_ENTRY_LEN),
                    available: bytes.len(),
                })?;
            self.validate_record(record, index, file_size)?;
        }
        Ok(())
    }

    #[inline(always)]
    fn from_header_parts(
        chunk_count: u16,
        chunk_table_offset: u32,
        file_size: u32,
        max_chunks: u16,
    ) -> Result<Self, TableMetaError> {
        if chunk_count > max_chunks {
            return Err(TableMetaError::TooManyChunks);
        }
        if chunk_table_offset < CHUNK_FILE_HEADER_LEN as u32 {
            return Err(TableMetaError::BeforeHeader);
        }
        let table_end =
            u64::from(chunk_table_offset) + u64::from(chunk_count) * CHUNK_TABLE_ENTRY_LEN as u64;
        if u64::from(file_size) < table_end {
            return Err(TableMetaError::OutOfBounds);
        }
        let offset =
            usize::try_from(chunk_table_offset).map_err(|_| TableMetaError::SizeOverflow)?;
        let count = usize::from(chunk_count);
        let _ = usize::try_from(table_end).map_err(|_| TableMetaError::SizeOverflow)?;
        Ok(Self { offset, count })
    }

    #[inline]
    pub(super) fn from_header(header: ChunkFileHeader, max_chunks: u16) -> Result<Self, ReadError> {
        Self::from_header_parts(
            header.chunk_count,
            header.chunk_table_offset,
            header.file_size,
            max_chunks,
        )
        .map_err(|error| error.into_read_error(header, max_chunks))
    }

    #[inline(always)]
    fn record_offset_opt(self, index: usize) -> Option<usize> {
        if index >= self.count {
            return None;
        }
        self.offset
            .checked_add(index.checked_mul(CHUNK_TABLE_ENTRY_LEN)?)
    }

    pub(super) fn record_offset(self, index: usize) -> Result<usize, ReadError> {
        self.record_offset_opt(index).ok_or(ReadError::SizeOverflow)
    }

    #[inline(always)]
    fn check_record(
        self,
        record: &[u8],
        index: usize,
        file_size: u32,
    ) -> Result<EntryRecord, RecordCheckError> {
        let record_offset = self
            .record_offset_opt(index)
            .ok_or(RecordCheckError::SizeOverflow)?;
        if record.len() < CHUNK_TABLE_ENTRY_LEN {
            return Err(RecordCheckError::Truncated {
                needed: record_offset.saturating_add(CHUNK_TABLE_ENTRY_LEN),
                available: record_offset.saturating_add(record.len()),
            });
        }
        if let Some(relative) = record[12..16].iter().position(|&byte| byte != 0) {
            return Err(RecordCheckError::ReservedNonZero {
                offset: record_offset + 12 + relative,
            });
        }
        let decoded = decode_record(record).ok_or(RecordCheckError::InvalidChunkType)?;
        let payload_end = decoded
            .payload_offset
            .checked_add(decoded.payload_size)
            .ok_or(RecordCheckError::OutOfBounds {
                offset: decoded.payload_offset,
                size: decoded.payload_size,
            })?;
        if payload_end > file_size {
            return Err(RecordCheckError::OutOfBounds {
                offset: decoded.payload_offset,
                size: decoded.payload_size,
            });
        }
        let payload_start =
            usize::try_from(decoded.payload_offset).map_err(|_| RecordCheckError::SizeOverflow)?;
        let payload_end =
            usize::try_from(payload_end).map_err(|_| RecordCheckError::SizeOverflow)?;
        if overlaps_or_points_into(payload_start, payload_end, 0, CHUNK_FILE_HEADER_LEN) {
            return Err(RecordCheckError::OverlapsHeader {
                offset: decoded.payload_offset,
                size: decoded.payload_size,
            });
        }
        let table_end = self.offset + self.count * CHUNK_TABLE_ENTRY_LEN;
        if overlaps_or_points_into(payload_start, payload_end, self.offset, table_end) {
            return Err(RecordCheckError::OverlapsTable {
                offset: decoded.payload_offset,
                size: decoded.payload_size,
            });
        }
        Ok(decoded)
    }

    // `record` is one read window; payload bounds belong to the logical file.
    #[inline]
    pub(super) fn validate_record(
        self,
        record: &[u8],
        index: usize,
        file_size: u32,
    ) -> Result<EntryRecord, ReadError> {
        self.check_record(record, index, file_size)
            .map_err(|error| error.into_read_error(index))
    }
}

fn overlaps_or_points_into(
    range_start: usize,
    range_end: usize,
    structure_start: usize,
    structure_end: usize,
) -> bool {
    if structure_start == structure_end {
        return false;
    }
    if range_start == range_end {
        return structure_start <= range_start && range_start < structure_end;
    }
    range_start < structure_end && structure_start < range_end
}

/// One source-bound MIRX chunk table record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkRef<'a> {
    index: usize,
    chunk_type: ChunkType,
    flags: ChunkFlags,
    payload_offset: u32,
    payload: &'a [u8],
}

impl<'a> ChunkRef<'a> {
    pub(crate) const fn new(
        index: usize,
        chunk_type: ChunkType,
        flags: ChunkFlags,
        payload_offset: u32,
        payload: &'a [u8],
    ) -> Self {
        Self {
            index,
            chunk_type,
            flags,
            payload_offset,
            payload,
        }
    }

    pub const fn index(&self) -> usize {
        self.index
    }

    pub const fn chunk_type(&self) -> ChunkType {
        self.chunk_type
    }

    pub const fn flags(&self) -> ChunkFlags {
        self.flags
    }

    pub const fn payload_offset(&self) -> u32 {
        self.payload_offset
    }

    /// Returns the byte range of this chunk's payload within the container source.
    pub fn payload_range(&self) -> Range<usize> {
        let start = self.payload_offset as usize;
        start..start + self.payload.len()
    }

    pub const fn payload(&self) -> &'a [u8] {
        self.payload
    }

    /// Returns a borrowed IMAGE view when this record has the IMAGE type.
    ///
    /// RAW exposes verified samples at their file position. Encoded metadata
    /// retains that position for explicit group, integrity and decode checks.
    /// Other types return `Ok(None)` without interpreting their payload bytes.
    pub fn image(&self) -> Result<Option<ImageView<'a>>, ImageReadError> {
        if self.chunk_type != ChunkType::IMAGE {
            return Ok(None);
        }
        ImageView::open_at(self.payload, self.payload_offset).map(Some)
    }

    /// Borrows one FONT face and retains its file placement without scanning DATA.
    /// Other chunk types return `Ok(None)` without interpreting their payload.
    pub fn font(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<crate::font::FontView<'a>>, crate::font::FontError> {
        if self.chunk_type != ChunkType::FONT {
            return Ok(None);
        }
        crate::font::FontView::open_at(self.payload, self.payload_offset, limits).map(Some)
    }

    /// Decodes an owned FONT value when this record has the FONT type,
    /// validating its container file alignment as well.
    /// Other chunk types return `Ok(None)` without interpreting their payload.
    pub fn decode_font(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<crate::font::Font>, crate::font::FontError> {
        if self.chunk_type != ChunkType::FONT {
            return Ok(None);
        }
        crate::font::Font::decode_at_with_limits(self.payload, Some(self.payload_offset), limits)
            .map(Some)
    }

    /// Returns a zero-copy, preflight-validated `VECTOR` view when this record
    /// has the `VECTOR` type. Other chunk types return `Ok(None)`.
    pub fn vector(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<crate::scene::VectorView<'a>>, VectorReadError> {
        if self.chunk_type != ChunkType::VECTOR {
            return Ok(None);
        }
        crate::scene::VectorView::open(self.payload, limits).map(Some)
    }

    /// Returns a zero-copy `MODULE` view when this record has the MODULE type.
    /// Other chunk types return `Ok(None)` without interpreting their payload.
    pub fn module(
        &self,
    ) -> Result<Option<crate::module::ModuleView<'a>>, crate::module::ModuleReadError> {
        if self.chunk_type != ChunkType::MODULE {
            return Ok(None);
        }
        crate::module::ModuleView::open(self.payload).map(Some)
    }

    /// Returns a zero-copy, preflight-validated `AUDIO` view when this record has
    /// the AUDIO type. Other chunk types return `Ok(None)`.
    pub fn audio(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<crate::audio::AudioView<'a>>, crate::audio::AudioReadError> {
        if self.chunk_type != ChunkType::AUDIO {
            return Ok(None);
        }
        crate::audio::AudioView::open(self.payload, limits).map(Some)
    }

    /// Returns a borrowed META view when this record has the META type.
    ///
    /// Other chunk types return `Ok(None)` without interpreting their payload
    /// bytes.
    pub fn meta(&self, limits: &PayloadLimits) -> Result<Option<MetaView<'a>>, MetaDecodeError> {
        if self.chunk_type != ChunkType::META {
            return Ok(None);
        }
        MetaView::open(self.payload, limits).map(Some)
    }

    /// Decodes an owned META value when this record has the META type.
    pub fn decode_meta(&self, limits: &PayloadLimits) -> Result<Option<Meta>, MetaDecodeError> {
        if self.chunk_type != ChunkType::META {
            return Ok(None);
        }
        Meta::decode_with_limits(self.payload, limits).map(Some)
    }

    /// Returns a borrowed PALETTE view when this record has the PALETTE type.
    ///
    /// Other chunk types return `Ok(None)` without interpreting their payload
    /// bytes.
    pub fn palette(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<PaletteView<'a>>, PaletteDecodeError> {
        if self.chunk_type != ChunkType::PALETTE {
            return Ok(None);
        }
        PaletteView::open(self.payload, limits).map(Some)
    }

    /// Decodes an owned PALETTE value when this record has the PALETTE type.
    pub fn decode_palette(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<Palette>, PaletteDecodeError> {
        if self.chunk_type != ChunkType::PALETTE {
            return Ok(None);
        }
        Palette::decode_with_limits(self.payload, limits).map(Some)
    }

    /// Returns a borrowed FRAMES view when this record has the FRAMES type.
    ///
    /// Other chunk types return `Ok(None)` without interpreting their payload
    /// bytes.
    pub fn frames(&self, limits: &PayloadLimits) -> Result<Option<FramesView<'a>>, FramesError> {
        if self.chunk_type != ChunkType::FRAMES {
            return Ok(None);
        }
        FramesView::open_at(self.payload, self.payload_offset, limits).map(Some)
    }

    /// Decodes an owned VECTOR scene when this record has the VECTOR type.
    pub fn decode_vector(&self, limits: &PayloadLimits) -> Result<Option<Scene>, VectorReadError> {
        if self.chunk_type != ChunkType::VECTOR {
            return Ok(None);
        }
        Scene::decode_with_limits(self.payload, limits).map(Some)
    }

    /// Opens a typed self-contained extension chunk when this record matches `T::CHUNK_TYPE`.
    pub fn extension<T: ExtensionChunk<'a>>(
        &self,
        limits: &PayloadLimits,
    ) -> Result<Option<T>, T::Error> {
        if self.chunk_type != T::CHUNK_TYPE {
            return Ok(None);
        }
        T::open_chunk(*self, limits).map(Some)
    }
}

/// Lazy, zero-allocation iterator over a validated CHUNK table.
#[derive(Clone, Debug)]
pub struct EntryIter<'a> {
    bytes: &'a [u8],
    table_offset: usize,
    front: usize,
    back: usize,
}

impl<'a> EntryIter<'a> {
    pub(crate) const fn new(bytes: &'a [u8], table: ChunkTableMeta) -> Self {
        Self {
            bytes,
            table_offset: table.offset,
            front: 0,
            back: table.count,
        }
    }

    pub(crate) const fn empty(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            table_offset: 0,
            front: 0,
            back: 0,
        }
    }

    fn decode(&self, index: usize) -> ChunkRef<'a> {
        let record_offset = self
            .table_offset
            .checked_add(
                index
                    .checked_mul(CHUNK_TABLE_ENTRY_LEN)
                    .expect("validated CHUNK table index"),
            )
            .expect("validated CHUNK table offset");
        let record = slice(self.bytes, record_offset, CHUNK_TABLE_ENTRY_LEN)
            .expect("Reader::open validated every CHUNK record");
        let decoded =
            decode_record(record).expect("Reader::open validated every CHUNK record field");
        let payload = slice(
            self.bytes,
            usize::try_from(decoded.payload_offset).expect("validated CHUNK payload offset"),
            usize::try_from(decoded.payload_size).expect("validated CHUNK payload size"),
        )
        .expect("Reader::open validated every CHUNK payload range");
        ChunkRef {
            index,
            chunk_type: decoded.chunk_type,
            flags: decoded.flags,
            payload_offset: decoded.payload_offset,
            payload,
        }
    }
}

impl<'a> Iterator for EntryIter<'a> {
    type Item = ChunkRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        let index = self.front;
        self.front += 1;
        Some(self.decode(index))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.back - self.front;
        (remaining, Some(remaining))
    }
}

impl DoubleEndedIterator for EntryIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        Some(self.decode(self.back))
    }
}

impl ExactSizeIterator for EntryIter<'_> {}

/// Lazy, zero-allocation iterator over chunks of one requested [`ChunkType`].
#[derive(Clone, Debug)]
pub struct ChunksOf<'a> {
    inner: EntryIter<'a>,
    chunk_type: ChunkType,
}

impl<'a> ChunksOf<'a> {
    pub(crate) const fn new(inner: EntryIter<'a>, chunk_type: ChunkType) -> Self {
        Self { inner, chunk_type }
    }
}

impl<'a> Iterator for ChunksOf<'a> {
    type Item = ChunkRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner
            .find(|chunk| chunk.chunk_type() == self.chunk_type)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.inner.len()))
    }
}

impl DoubleEndedIterator for ChunksOf<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.inner
            .rfind(|chunk| chunk.chunk_type() == self.chunk_type)
    }
}

impl FusedIterator for ChunksOf<'_> {}

#[cfg(test)]
#[path = "../../tests/unit/reader/entry/range_tests.rs"]
mod range_tests;
impl FusedIterator for EntryIter<'_> {}

#[cfg(test)]
#[path = "../../tests/unit/reader/entry/tests.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/reader/entry.rs"]
mod kani_proofs;
