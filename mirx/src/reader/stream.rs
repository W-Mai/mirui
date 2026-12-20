//! Zero-allocation random-access streaming reader for MIRX assets.
//!
//! Designed for external SPI Flash, SD cards, XIP storage, and host files
//! where loading an entire multi-megabyte image into RAM is impractical.
//! [`StreamReader`] parses headers, chunk directories, and media metadata using
//! only a fixed 64-byte inline scratch buffer, caches metadata/tile-index
//! tables once into a caller-provided slice via [`StreamReader::open_primary_image`],
//! and decodes arbitrary ROI regions by reading only the intersecting rows or
//! compressed tiles.

use core::fmt;

use super::{
    ChunkLocation, ContainerLayout, FlatImageLayout, MediaLayout, MediaPayloadError,
    MediaSectionKind, PayloadLimits, ReadError, ReadOptions, UnknownCriticalPolicy,
};
use crate::ChunkType;
use crate::ColorFormat;
use crate::header::Layout;
use crate::image::{
    ColorDescription, DecodeError, EncodedImageError, EncodedImageLayout, EncodedImageScan,
    GroupPlanes, ImageValidation, PlaneMemoryLayout, RawImageScan, RawImageViewError, Region,
    SampleLayout, SurfaceCopyError, SurfaceDescriptor, SurfacePlanError, SurfaceRequirements,
    SurfaceView, UnitDecodeError, UnitMemoryPlan, samples,
};
use crate::palette::ColorTableView;

const SCRATCH_LEN: usize = 64;
const MAX_STREAM_PLANES: usize = 4;

/// Synchronous random-access byte source for streaming MIRX containers.
pub trait ReadAt {
    type Error;

    /// Reads exactly `dst.len()` bytes starting at byte `offset`.
    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> Result<(), Self::Error>;
}

impl<R: ReadAt + ?Sized> ReadAt for &mut R {
    type Error = R::Error;

    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> Result<(), Self::Error> {
        (**self).read_at(offset, dst)
    }
}

/// Out-of-bounds read error when using `&[u8]` as a [`ReadAt`] source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SliceReadError {
    pub offset: u64,
    pub needed: usize,
    pub available: usize,
}

impl fmt::Display for SliceReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "slice read out of bounds at offset {}: needed {} bytes, available {}",
            self.offset, self.needed, self.available
        )
    }
}

impl core::error::Error for SliceReadError {}

impl ReadAt for &[u8] {
    type Error = SliceReadError;

    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> Result<(), Self::Error> {
        let start = usize::try_from(offset).map_err(|_| SliceReadError {
            offset,
            needed: dst.len(),
            available: 0,
        })?;
        if start > self.len() {
            return Err(SliceReadError {
                offset,
                needed: dst.len(),
                available: 0,
            });
        }
        let available = self.len() - start;
        let end = start.checked_add(dst.len()).ok_or(SliceReadError {
            offset,
            needed: dst.len(),
            available,
        })?;
        if end > self.len() {
            return Err(SliceReadError {
                offset,
                needed: dst.len(),
                available,
            });
        }
        dst.copy_from_slice(&self[start..end]);
        Ok(())
    }
}

#[cfg(feature = "std")]
impl ReadAt for std::fs::File {
    type Error = std::io::Error;

    #[cfg(unix)]
    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> Result<(), Self::Error> {
        use std::os::unix::fs::FileExt;
        self.read_exact_at(dst, offset)
    }

    #[cfg(not(unix))]
    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> Result<(), Self::Error> {
        use std::io::{Read, Seek, SeekFrom};
        self.seek(SeekFrom::Start(offset))?;
        self.read_exact(dst)
    }
}

/// Failure during random-access streaming open, probe, or ROI decode.
#[derive(Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum StreamError<E> {
    Io(E),
    Read(ReadError),
    Media(MediaPayloadError),
    RawImage(RawImageViewError),
    EncodedImage(EncodedImageError),
    Plan(SurfacePlanError),
    Decode(DecodeError),
    UnitDecode(UnitDecodeError),
    Copy(SurfaceCopyError),
    NoPrimaryImage,
    BufferTooSmall { needed: usize, available: usize },
    UnsupportedPlaneFlags { index: u8, flags: u16 },
    InvalidColorTable,
    SizeOverflow,
}

impl<E: fmt::Display> fmt::Display for StreamError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "stream I/O error: {err}"),
            Self::Read(err) => write!(f, "container read error: {err}"),
            Self::Media(err) => write!(f, "media payload error: {err}"),
            Self::RawImage(err) => write!(f, "raw image layout error: {err}"),
            Self::EncodedImage(err) => write!(f, "encoded image error: {err}"),
            Self::Plan(err) => write!(f, "surface plan error: {err}"),
            Self::Decode(err) => write!(f, "decode error: {err}"),
            Self::UnitDecode(err) => write!(f, "unit decode error: {err}"),
            Self::Copy(err) => write!(f, "surface copy error: {err}"),
            Self::NoPrimaryImage => f.write_str("container has no primary IMAGE chunk"),
            Self::BufferTooSmall { needed, available } => write!(
                f,
                "caller buffer too small: needed {needed} bytes, available {available}"
            ),
            Self::UnsupportedPlaneFlags { index, flags } => {
                write!(f, "unsupported plane {index} storage flags: 0x{flags:04x}")
            }
            Self::InvalidColorTable => f.write_str("invalid indexed color table bytes"),
            Self::SizeOverflow => f.write_str("stream offset or size overflow"),
        }
    }
}

impl<E: core::error::Error + 'static> core::error::Error for StreamError<E> {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Read(err) => Some(err),
            Self::Media(err) => Some(err),
            Self::RawImage(err) => Some(err),
            Self::EncodedImage(err) => Some(err),
            Self::Plan(err) => Some(err),
            Self::Decode(err) => Some(err),
            Self::UnitDecode(err) => Some(err),
            Self::Copy(err) => Some(err),
            Self::NoPrimaryImage
            | Self::BufferTooSmall { .. }
            | Self::UnsupportedPlaneFlags { .. }
            | Self::InvalidColorTable
            | Self::SizeOverflow => None,
        }
    }
}

impl<E> From<ReadError> for StreamError<E> {
    fn from(err: ReadError) -> Self {
        Self::Read(err)
    }
}

impl<E> From<MediaPayloadError> for StreamError<E> {
    fn from(err: MediaPayloadError) -> Self {
        Self::Media(err)
    }
}

impl<E> From<RawImageViewError> for StreamError<E> {
    fn from(err: RawImageViewError) -> Self {
        Self::RawImage(err)
    }
}

impl<E> From<EncodedImageError> for StreamError<E> {
    fn from(err: EncodedImageError) -> Self {
        Self::EncodedImage(err)
    }
}

impl<E> From<SurfacePlanError> for StreamError<E> {
    fn from(err: SurfacePlanError) -> Self {
        Self::Plan(err)
    }
}

impl<E> From<DecodeError> for StreamError<E> {
    fn from(err: DecodeError) -> Self {
        Self::Decode(err)
    }
}

impl<E> From<UnitDecodeError> for StreamError<E> {
    fn from(err: UnitDecodeError) -> Self {
        Self::UnitDecode(err)
    }
}

impl<E> From<SurfaceCopyError> for StreamError<E> {
    fn from(err: SurfaceCopyError) -> Self {
        Self::Copy(err)
    }
}

/// Probed geometry and caller-buffer sizing for the primary image of a [`StreamReader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamImageInfo {
    surface: SurfaceDescriptor,
    is_encoded: bool,
    metadata_bytes: usize,
    color_table_bytes: usize,
}

impl StreamImageInfo {
    pub const fn surface(&self) -> SurfaceDescriptor {
        self.surface
    }

    pub const fn width(&self) -> u32 {
        self.surface.width()
    }

    pub const fn height(&self) -> u32 {
        self.surface.height()
    }

    pub const fn sample_layout(&self) -> SampleLayout {
        self.surface.sample_layout()
    }

    pub const fn is_encoded(&self) -> bool {
        self.is_encoded
    }

    /// Exact minimum byte length required for `meta_buf` in [`StreamReader::open_primary_image`].
    ///
    /// For direct-color FLAT and CHUNK RAW images this is `0`. For indexed RAW
    /// images this is the RGBA color-table length; for encoded images it holds
    /// the coding table, unit-group table, unit index, and any color table.
    pub const fn metadata_bytes(&self) -> usize {
        self.metadata_bytes
    }

    pub const fn color_table_bytes(&self) -> usize {
        self.color_table_bytes
    }
}

/// Zero-allocation random-access container reader using a fixed 64-byte stack scratch buffer.
pub struct StreamReader<R> {
    source: R,
    container: ContainerLayout,
    primary_chunk: Option<ChunkLocation>,
    scratch: [u8; SCRATCH_LEN],
}

impl<R: ReadAt> StreamReader<R> {
    /// Opens a MIRX container from `source`, validating the container header,
    /// chunk directory (if CHUNK), and `CRITICAL` chunk policy without reading
    /// payload data or allocating.
    ///
    /// `ChunkType::IMAGE` critical chunks are recognized automatically; other
    /// `CRITICAL` chunk types must be declared via [`ReadOptions::with_critical_chunks`]
    /// or [`ReadOptions::allow_unknown_critical`].
    pub fn open(mut source: R, options: &ReadOptions<'_>) -> Result<Self, StreamError<R::Error>> {
        let mut scratch = [0u8; SCRATCH_LEN];
        source
            .read_at(0, &mut scratch[..8])
            .map_err(StreamError::Io)?;
        let header_len = ContainerLayout::header_len(&scratch[..8])?;
        if header_len > SCRATCH_LEN {
            return Err(StreamError::SizeOverflow);
        }
        source
            .read_at(8, &mut scratch[8..header_len])
            .map_err(StreamError::Io)?;
        let container = ContainerLayout::parse(&scratch[..header_len], options)?;
        let mut primary_chunk = None;
        if container.layout() == Layout::Chunk {
            let primary_type = container.primary_type();
            for index in 0..container.chunk_count() {
                let range = container
                    .chunk_record_range(index)
                    .ok_or(StreamError::SizeOverflow)?;
                let len = range.len();
                if len > SCRATCH_LEN {
                    return Err(StreamError::SizeOverflow);
                }
                source
                    .read_at(range.start as u64, &mut scratch[..len])
                    .map_err(StreamError::Io)?;
                let loc = container
                    .chunk(index, &scratch[..len])?
                    .ok_or(StreamError::SizeOverflow)?;
                if loc.flags().is_critical() {
                    let recognized = loc.chunk_type() == ChunkType::IMAGE
                        || options.unknown_critical_policy() == UnknownCriticalPolicy::Allow
                        || options.critical_chunks().contains(&loc.chunk_type());
                    if !recognized {
                        return Err(StreamError::Read(ReadError::UnknownCriticalChunk {
                            index: u16::try_from(index).map_err(|_| StreamError::SizeOverflow)?,
                            chunk_type: loc.chunk_type(),
                            payload_offset: u32::try_from(loc.payload_range().start)
                                .map_err(|_| StreamError::SizeOverflow)?,
                        }));
                    }
                }
                if primary_chunk.is_none() && primary_type == Some(loc.chunk_type()) {
                    primary_chunk = Some(loc);
                }
            }
        }
        Ok(Self {
            source,
            container,
            primary_chunk,
            scratch,
        })
    }

    pub const fn layout(&self) -> Layout {
        self.container.layout()
    }

    pub const fn logical_len(&self) -> usize {
        self.container.logical_len()
    }

    pub const fn chunk_count(&self) -> usize {
        self.container.chunk_count()
    }

    pub const fn primary_chunk(&self) -> Option<ChunkLocation> {
        self.primary_chunk
    }

    pub const fn source(&self) -> &R {
        &self.source
    }

    pub fn source_mut(&mut self) -> &mut R {
        &mut self.source
    }

    pub fn into_inner(self) -> R {
        self.source
    }

    /// Scans the CHUNK directory on demand for the first chunk of `chunk_type`.
    pub fn find_chunk(
        &mut self,
        chunk_type: ChunkType,
    ) -> Result<Option<ChunkLocation>, StreamError<R::Error>> {
        if self.container.layout() != Layout::Chunk {
            return Ok(None);
        }
        for index in 0..self.container.chunk_count() {
            let range = self
                .container
                .chunk_record_range(index)
                .ok_or(StreamError::SizeOverflow)?;
            let len = range.len();
            self.source
                .read_at(range.start as u64, &mut self.scratch[..len])
                .map_err(StreamError::Io)?;
            let loc = self
                .container
                .chunk(index, &self.scratch[..len])?
                .ok_or(StreamError::SizeOverflow)?;
            if loc.chunk_type() == chunk_type {
                return Ok(Some(loc));
            }
        }
        Ok(None)
    }

    /// Probes the primary image (FLAT or CHUNK RAW/Encoded) without reading pixel DATA.
    ///
    /// For CHUNK images this validates the sectioned media header, metadata CRC32,
    /// and section directory using only the internal 64-byte scratch buffer.
    pub fn probe_primary_image(
        &mut self,
        _limits: &PayloadLimits,
    ) -> Result<StreamImageInfo, StreamError<R::Error>> {
        if let Some(flat) = self.container.flat_image() {
            let surface = flat_surface(flat)?;
            let color_table_bytes = flat_color_table_range(flat).map_or(0, |r| r.len());
            return Ok(StreamImageInfo {
                surface,
                is_encoded: false,
                metadata_bytes: color_table_bytes,
                color_table_bytes,
            });
        }
        let chunk = self
            .primary_chunk
            .filter(|c| c.chunk_type() == ChunkType::IMAGE)
            .ok_or(StreamError::NoPrimaryImage)?;
        let scanned = scan_chunk_image(&mut self.source, &mut self.scratch, chunk)?;
        match scanned {
            ScannedChunkImage::Raw {
                surface,
                color_table_range,
                ..
            } => {
                let color_table_bytes = color_table_range.map_or(0, |r| r.len());
                Ok(StreamImageInfo {
                    surface,
                    is_encoded: false,
                    metadata_bytes: color_table_bytes,
                    color_table_bytes,
                })
            }
            ScannedChunkImage::Encoded { scan, .. } => {
                let surface = scan.surface()?;
                let (metadata_bytes, color_table_bytes) = encoded_metadata_sizes(&scan)?;
                Ok(StreamImageInfo {
                    surface,
                    is_encoded: true,
                    metadata_bytes,
                    color_table_bytes,
                })
            }
        }
    }

    /// Loads and caches the primary image's metadata and tile index tables once
    /// into caller-owned `meta_buf` (size given by [`StreamImageInfo::metadata_bytes`]).
    ///
    /// Subsequent [`StreamImage::decode_region_into`] calls reuse this cached
    /// index without re-reading container headers or tile tables from storage.
    pub fn open_primary_image<'m>(
        &mut self,
        meta_buf: &'m mut [u8],
        limits: &PayloadLimits,
    ) -> Result<StreamImage<'m>, StreamError<R::Error>> {
        if let Some(flat) = self.container.flat_image() {
            let surface = flat_surface(flat)?;
            let mut planes = [None; MAX_STREAM_PLANES];
            let main =
                PlaneMemoryLayout::builder(surface.plane(0).ok_or(StreamError::SizeOverflow)?)
                    .with_stride(flat.stride())
                    .build()
                    .map_err(|_| StreamError::SizeOverflow)?;
            planes[0] = Some((flat.main_range().start as u64, main));
            if flat.format() == ColorFormat::RGB565A8 {
                let extra = flat.extra_range().ok_or(StreamError::SizeOverflow)?;
                let alpha =
                    PlaneMemoryLayout::builder(surface.plane(1).ok_or(StreamError::SizeOverflow)?)
                        .build()
                        .map_err(|_| StreamError::SizeOverflow)?;
                planes[1] = Some((extra.start as u64, alpha));
            }
            let color_table = if let Some(range) = flat_color_table_range(flat) {
                let len = range.len();
                if meta_buf.len() < len {
                    return Err(StreamError::BufferTooSmall {
                        needed: len,
                        available: meta_buf.len(),
                    });
                }
                let table_bytes = &mut meta_buf[..len];
                self.source
                    .read_at(range.start as u64, table_bytes)
                    .map_err(StreamError::Io)?;
                Some(
                    ColorTableView::from_rgba_bytes(table_bytes)
                        .ok_or(StreamError::InvalidColorTable)?,
                )
            } else {
                None
            };
            let max_unit_input_bytes = raw_max_row_io_bytes(surface);
            return Ok(StreamImage {
                surface,
                color_table,
                storage: StreamImageStorage::Raw {
                    planes,
                    max_unit_input_bytes,
                },
            });
        }

        let chunk = self
            .primary_chunk
            .filter(|c| c.chunk_type() == ChunkType::IMAGE)
            .ok_or(StreamError::NoPrimaryImage)?;
        let base = chunk.payload_range().start as u64;
        let scanned = scan_chunk_image(&mut self.source, &mut self.scratch, chunk)?;
        match scanned {
            ScannedChunkImage::Raw {
                surface,
                planes,
                color_table_range,
            } => {
                let color_table = if let Some(range) = color_table_range {
                    let len = range.len();
                    if meta_buf.len() < len {
                        return Err(StreamError::BufferTooSmall {
                            needed: len,
                            available: meta_buf.len(),
                        });
                    }
                    let table_bytes = &mut meta_buf[..len];
                    let offset = base
                        .checked_add(range.start as u64)
                        .ok_or(StreamError::SizeOverflow)?;
                    self.source
                        .read_at(offset, table_bytes)
                        .map_err(StreamError::Io)?;
                    Some(
                        ColorTableView::from_rgba_bytes(table_bytes)
                            .ok_or(StreamError::InvalidColorTable)?,
                    )
                } else {
                    None
                };
                let max_unit_input_bytes = raw_max_row_io_bytes(surface);
                Ok(StreamImage {
                    surface,
                    color_table,
                    storage: StreamImageStorage::Raw {
                        planes,
                        max_unit_input_bytes,
                    },
                })
            }
            ScannedChunkImage::Encoded { scan, data_offset } => {
                let (metadata_bytes, _) = encoded_metadata_sizes(&scan)?;
                if meta_buf.len() < metadata_bytes {
                    return Err(StreamError::BufferTooSmall {
                        needed: metadata_bytes,
                        available: meta_buf.len(),
                    });
                }
                let mut rest = meta_buf;
                let codings_sec = scan
                    .section(MediaSectionKind::CODINGS)
                    .ok_or(EncodedImageError::MissingSection(MediaSectionKind::CODINGS))?;
                let (codings, after_codings) =
                    read_section_into(&mut self.source, base, codings_sec, rest)?;
                rest = after_codings;

                let groups = if let Some(sec) = scan.section(MediaSectionKind::UNIT_GROUPS) {
                    let (slice, after) = read_section_into(&mut self.source, base, sec, rest)?;
                    rest = after;
                    Some(slice)
                } else {
                    None
                };

                let indexes = if let Some(sec) = scan.section(MediaSectionKind::UNIT_INDEX) {
                    let (slice, after) = read_section_into(&mut self.source, base, sec, rest)?;
                    rest = after;
                    Some(slice)
                } else {
                    None
                };

                let color_table = if let Some(sec) = scan.section(MediaSectionKind::COLOR_TABLE) {
                    let (slice, _) = read_section_into(&mut self.source, base, sec, rest)?;
                    Some(
                        ColorTableView::from_rgba_bytes(slice)
                            .ok_or(StreamError::InvalidColorTable)?,
                    )
                } else {
                    None
                };

                let layout = scan.finish(codings, groups, indexes)?;
                let mut validation = ImageValidation::new(limits);
                validation.validate_layout(layout)?;

                let mut max_unit_input_bytes = 0usize;
                let mut max_unit_workspace_bytes = 0usize;
                for group_index in 0..layout.group_count() {
                    let group = layout.group(group_index)?;
                    for ordinal in 0..group.len() {
                        let range = group.unit_range(ordinal).expect("validated ordinal");
                        max_unit_input_bytes = max_unit_input_bytes.max(range.len());
                        let unit_region = group.unit_region(ordinal).expect("validated ordinal");
                        let unit_mem = UnitMemoryPlan::for_unit_spec(
                            layout.surface(),
                            unit_region,
                            group.planes(),
                            SurfaceRequirements::new(),
                        )?;
                        let sample_bytes = unit_mem.sample_byte_len();
                        if sample_bytes > limits.max_decoded_bytes() {
                            return Err(StreamError::EncodedImage(
                                EncodedImageError::DecodedUnitTooLarge {
                                    group: group_index,
                                    ordinal,
                                    limit: limits.max_decoded_bytes(),
                                    actual: sample_bytes,
                                },
                            ));
                        }
                        max_unit_workspace_bytes =
                            max_unit_workspace_bytes.max(unit_mem.byte_len() as usize);
                    }
                }

                let data_file_offset = base
                    .checked_add(u64::from(data_offset))
                    .ok_or(StreamError::SizeOverflow)?;
                Ok(StreamImage {
                    surface: layout.surface(),
                    color_table,
                    storage: StreamImageStorage::Encoded {
                        data_file_offset,
                        layout,
                        max_unit_input_bytes,
                        max_unit_workspace_bytes,
                    },
                })
            }
        }
    }
}

/// Opened primary MIRX image whose metadata and tile indexes are cached in caller memory.
#[derive(Clone, Copy, Debug)]
pub struct StreamImage<'m> {
    surface: SurfaceDescriptor,
    color_table: Option<ColorTableView<'m>>,
    storage: StreamImageStorage<'m>,
}

#[derive(Clone, Copy, Debug)]
enum StreamImageStorage<'m> {
    Raw {
        planes: [Option<(u64, PlaneMemoryLayout)>; MAX_STREAM_PLANES],
        max_unit_input_bytes: usize,
    },
    Encoded {
        data_file_offset: u64,
        layout: EncodedImageLayout<'m>,
        max_unit_input_bytes: usize,
        max_unit_workspace_bytes: usize,
    },
}

impl<'m> StreamImage<'m> {
    pub const fn surface(&self) -> SurfaceDescriptor {
        self.surface
    }

    pub const fn is_encoded(&self) -> bool {
        matches!(self.storage, StreamImageStorage::Encoded { .. })
    }

    pub const fn color_table(&self) -> Option<ColorTableView<'m>> {
        self.color_table
    }

    /// Minimum `tile_io` byte capacity sufficient for any single read unit:
    /// - Encoded images: largest compressed unit across all groups.
    /// - Byte-aligned RAW images: `0` (rows read directly into `output`).
    /// - Sub-byte RAW images (`< 8 bpp`): worst-case unaligned row span.
    pub const fn max_unit_input_bytes(&self) -> usize {
        match self.storage {
            StreamImageStorage::Raw {
                max_unit_input_bytes,
                ..
            }
            | StreamImageStorage::Encoded {
                max_unit_input_bytes,
                ..
            } => max_unit_input_bytes,
        }
    }

    /// Minimum `workspace` byte capacity sufficient to decode any single unit (`0` for RAW).
    pub const fn workspace_bytes(&self) -> usize {
        match self.storage {
            StreamImageStorage::Raw { .. } => 0,
            StreamImageStorage::Encoded {
                max_unit_workspace_bytes,
                ..
            } => max_unit_workspace_bytes,
        }
    }

    /// Decodes the entire image into caller-provided `output` via [`Self::decode_region_into`].
    #[allow(clippy::too_many_arguments)]
    pub fn decode_whole_into<'output, R: ReadAt>(
        &self,
        source: &mut R,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
        tile_io: &mut [u8],
        output: &'output mut [u8],
        workspace: &mut [u8],
    ) -> Result<SurfaceView<'output>, StreamError<R::Error>>
    where
        'm: 'output,
    {
        let region = self
            .surface
            .region(0, 0, self.surface.width(), self.surface.height())
            .map_err(SurfacePlanError::Region)?;
        self.decode_region_into(
            source,
            region,
            requirements,
            limits,
            tile_io,
            output,
            workspace,
        )
    }

    /// Decodes an exact cropped `region` (in source surface pixel coordinates) into
    /// caller-owned `output`, reading only intersecting rows (RAW) or intersecting
    /// compressed tiles (Encoded) from `source`.
    ///
    /// Performs zero heap allocations. All layout and output buffer validations
    /// execute before writing to `output`.
    #[allow(clippy::too_many_arguments)]
    pub fn decode_region_into<'output, R: ReadAt>(
        &self,
        source: &mut R,
        region: Region,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
        tile_io: &mut [u8],
        output: &'output mut [u8],
        workspace: &mut [u8],
    ) -> Result<SurfaceView<'output>, StreamError<R::Error>>
    where
        'm: 'output,
    {
        let region_plan = self.surface.region_plan(region, requirements)?;
        let memory = region_plan.memory_plan();
        memory
            .buffer_requirements()
            .validate(output)
            .map_err(SurfaceCopyError::Output)?;
        let out_len = memory.byte_len() as usize;

        match self.storage {
            StreamImageStorage::Raw { planes, .. } => {
                // Validate flags and tile_io capacity before touching output.
                for plane_index in 0..self.surface.plane_count() {
                    let (_, src_memory) =
                        planes[usize::from(plane_index)].ok_or(StreamError::SizeOverflow)?;
                    if src_memory.flags().bits() != 0 {
                        return Err(StreamError::UnsupportedPlaneFlags {
                            index: plane_index,
                            flags: src_memory.flags().bits(),
                        });
                    }
                    let plane_region = region_plan
                        .plane_region(plane_index)
                        .ok_or(StreamError::SizeOverflow)?;
                    if plane_region.width() == 0 || plane_region.height() == 0 {
                        continue;
                    }
                    let geometry = self
                        .surface
                        .plane(plane_index)
                        .ok_or(StreamError::SizeOverflow)?;
                    let bits_per_element = u64::from(geometry.bits_per_element());
                    let src_start_bit = u64::from(plane_region.x()) * bits_per_element;
                    let src_bit_offset = (src_start_bit % 8) as u8;
                    let row_bits = u64::from(plane_region.width()) * bits_per_element;
                    if src_bit_offset != 0 || row_bits % 8 != 0 {
                        let read_len =
                            usize::try_from((u64::from(src_bit_offset) + row_bits).div_ceil(8))
                                .map_err(|_| StreamError::SizeOverflow)?;
                        if tile_io.len() < read_len {
                            return Err(StreamError::BufferTooSmall {
                                needed: read_len,
                                available: tile_io.len(),
                            });
                        }
                    }
                }

                let dst_slice = &mut output[..out_len];
                dst_slice.fill(0);

                for plane_index in 0..self.surface.plane_count() {
                    let (plane_offset, src_memory) =
                        planes[usize::from(plane_index)].ok_or(StreamError::SizeOverflow)?;
                    let plane_region = region_plan
                        .plane_region(plane_index)
                        .ok_or(StreamError::SizeOverflow)?;
                    if plane_region.width() == 0 || plane_region.height() == 0 {
                        continue;
                    }
                    let geometry = self
                        .surface
                        .plane(plane_index)
                        .ok_or(StreamError::SizeOverflow)?;
                    let dst_plane = memory.plane(plane_index).ok_or(StreamError::SizeOverflow)?;
                    let bits_per_element = u64::from(geometry.bits_per_element());
                    let src_start_bit = u64::from(plane_region.x()) * bits_per_element;
                    let src_byte_offset = src_start_bit / 8;
                    let src_bit_offset = (src_start_bit % 8) as u8;
                    let row_bits = u64::from(plane_region.width()) * bits_per_element;
                    let read_len =
                        usize::try_from((u64::from(src_bit_offset) + row_bits).div_ceil(8))
                            .map_err(|_| StreamError::SizeOverflow)?;
                    let dst_row_len = usize::try_from(row_bits.div_ceil(8))
                        .map_err(|_| StreamError::SizeOverflow)?;
                    let src_stride = u64::from(src_memory.stride());
                    let dst_stride = dst_plane.stride() as usize;
                    let dst_base = dst_plane.data_offset() as usize;

                    for row in 0..plane_region.height() {
                        let src_row_offset = plane_offset
                            .checked_add(
                                u64::from(plane_region.y() + row)
                                    .checked_mul(src_stride)
                                    .ok_or(StreamError::SizeOverflow)?,
                            )
                            .and_then(|o| o.checked_add(src_byte_offset))
                            .ok_or(StreamError::SizeOverflow)?;
                        let dst_start = dst_base + row as usize * dst_stride;
                        if src_bit_offset == 0 && row_bits % 8 == 0 {
                            source
                                .read_at(
                                    src_row_offset,
                                    &mut dst_slice[dst_start..dst_start + read_len],
                                )
                                .map_err(StreamError::Io)?;
                        } else {
                            let row_io = &mut tile_io[..read_len];
                            source
                                .read_at(src_row_offset, row_io)
                                .map_err(StreamError::Io)?;
                            samples::copy(
                                row_io,
                                src_bit_offset,
                                &mut dst_slice[dst_start..dst_start + dst_row_len],
                                0,
                                row_bits,
                            );
                        }
                    }
                }
                Ok(SurfaceView::from_plan(memory, dst_slice, self.color_table))
            }
            StreamImageStorage::Encoded {
                data_file_offset,
                layout,
                ..
            } => {
                let dst_slice = &mut output[..out_len];
                dst_slice.fill(0);

                for group_index in 0..layout.group_count() {
                    let group = layout.group(group_index)?;
                    let query = match group.planes() {
                        GroupPlanes::Joint(_) => region_plan.region(),
                        GroupPlanes::Plane(index) => region_plan
                            .plane_region(index)
                            .ok_or(StreamError::SizeOverflow)?,
                    };
                    let units = group.units_in(query).map_err(SurfacePlanError::Region)?;
                    for ordinal in units {
                        let range = group.unit_range(ordinal).expect("selected ordinal");
                        let input_len = range.len();
                        if tile_io.len() < input_len {
                            return Err(StreamError::BufferTooSmall {
                                needed: input_len,
                                available: tile_io.len(),
                            });
                        }
                        let file_offset = data_file_offset
                            .checked_add(u64::from(range.start))
                            .ok_or(StreamError::SizeOverflow)?;
                        let unit_bytes = &mut tile_io[..input_len];
                        source
                            .read_at(file_offset, unit_bytes)
                            .map_err(StreamError::Io)?;
                        let unit = group.unit(ordinal, unit_bytes)?;
                        let unit_plan = unit.decode_plan(SurfaceRequirements::new())?;
                        let sample_bytes = unit_plan.memory_plan().sample_byte_len();
                        if sample_bytes > limits.max_decoded_bytes() {
                            return Err(StreamError::EncodedImage(
                                EncodedImageError::DecodedUnitTooLarge {
                                    group: group_index,
                                    ordinal,
                                    limit: limits.max_decoded_bytes(),
                                    actual: sample_bytes,
                                },
                            ));
                        }
                        let ws_needed = unit_plan.memory_plan().byte_len() as usize;
                        if workspace.len() < ws_needed {
                            return Err(StreamError::BufferTooSmall {
                                needed: ws_needed,
                                available: workspace.len(),
                            });
                        }
                        let decoded = unit_plan.decode_into(&mut workspace[..ws_needed])?;
                        decoded.copy_region_into(dst_slice, region_plan)?;
                    }
                }
                Ok(SurfaceView::from_plan(memory, dst_slice, self.color_table))
            }
        }
    }
}

enum ScannedChunkImage {
    Raw {
        surface: SurfaceDescriptor,
        planes: [Option<(u64, PlaneMemoryLayout)>; MAX_STREAM_PLANES],
        color_table_range: Option<core::ops::Range<usize>>,
    },
    Encoded {
        scan: EncodedImageScan,
        data_offset: u32,
    },
}

fn scan_chunk_image<R: ReadAt>(
    source: &mut R,
    scratch: &mut [u8; SCRATCH_LEN],
    chunk: ChunkLocation,
) -> Result<ScannedChunkImage, StreamError<R::Error>> {
    let payload_range = chunk.payload_range();
    let payload_offset =
        u32::try_from(payload_range.start).map_err(|_| StreamError::SizeOverflow)?;
    let base = payload_range.start as u64;
    let payload_len = payload_range.len();
    if payload_len < 8 {
        return Err(StreamError::Media(MediaPayloadError::Truncated {
            needed: 8,
            available: payload_len,
        }));
    }
    source
        .read_at(base, &mut scratch[..8])
        .map_err(StreamError::Io)?;
    let media = MediaLayout::parse(&scratch[..8], payload_len)?;

    // Validate metadata CRC32 without reading DATA.
    let mut meta_scan = media.metadata();
    while let Some(range) = meta_scan.read_range() {
        let n = range.len().min(SCRATCH_LEN);
        let offset = base
            .checked_add(range.start as u64)
            .ok_or(StreamError::SizeOverflow)?;
        source
            .read_at(offset, &mut scratch[..n])
            .map_err(StreamError::Io)?;
        meta_scan.accept(&scratch[..n])?;
    }
    meta_scan.finish()?;

    // Try RAW image scan first; fall back to EncodedImageScan when CODINGS/UNIT_* is encountered.
    let mut raw_scan = RawImageScan::new(media, payload_offset);
    let mut is_encoded = false;
    while let Some(range) = raw_scan.read_range() {
        let n = range.len().min(SCRATCH_LEN);
        let offset = base
            .checked_add(range.start as u64)
            .ok_or(StreamError::SizeOverflow)?;
        source
            .read_at(offset, &mut scratch[..n])
            .map_err(StreamError::Io)?;
        match raw_scan.accept(&scratch[..n]) {
            Ok(()) => {}
            Err(RawImageViewError::UnexpectedSection(
                MediaSectionKind::CODINGS
                | MediaSectionKind::UNIT_GROUPS
                | MediaSectionKind::UNIT_INDEX,
            )) => {
                is_encoded = true;
                break;
            }
            Err(err) => return Err(StreamError::RawImage(err)),
        }
    }

    if !is_encoded {
        let raw_layout = raw_scan.finish()?;
        let data_range = raw_scan.data_range().ok_or(StreamError::SizeOverflow)?;
        let data_base = base
            .checked_add(data_range.start as u64)
            .ok_or(StreamError::SizeOverflow)?;
        let surface = raw_layout.surface();
        let mut planes = [None; MAX_STREAM_PLANES];
        for i in 0..surface.plane_count() {
            let mem = raw_layout.plane(i).ok_or(StreamError::SizeOverflow)?;
            let plane_offset = data_base
                .checked_add(u64::from(mem.data_offset()))
                .ok_or(StreamError::SizeOverflow)?;
            planes[usize::from(i)] = Some((plane_offset, mem));
        }
        return Ok(ScannedChunkImage::Raw {
            surface,
            planes,
            color_table_range: raw_scan.color_table_range(),
        });
    }

    let mut enc_scan = EncodedImageScan::new(media, payload_offset);
    while let Some(range) = enc_scan.read_range() {
        let n = range.len().min(SCRATCH_LEN);
        let offset = base
            .checked_add(range.start as u64)
            .ok_or(StreamError::SizeOverflow)?;
        source
            .read_at(offset, &mut scratch[..n])
            .map_err(StreamError::Io)?;
        enc_scan.accept(&scratch[..n])?;
    }
    let data_offset = enc_scan
        .section(MediaSectionKind::DATA)
        .ok_or(EncodedImageError::MissingSection(MediaSectionKind::DATA))?
        .offset();
    Ok(ScannedChunkImage::Encoded {
        scan: enc_scan,
        data_offset,
    })
}

fn flat_surface<E>(flat: FlatImageLayout) -> Result<SurfaceDescriptor, StreamError<E>> {
    let layout = SampleLayout::from_color_format(flat.format());
    let color = if layout.is_alpha() {
        ColorDescription::NONE
    } else {
        ColorDescription::SRGB
    };
    SurfaceDescriptor::new(flat.width(), flat.height(), layout, color)
        .map_err(|_| StreamError::SizeOverflow)
}

fn flat_color_table_range(flat: FlatImageLayout) -> Option<core::ops::Range<usize>> {
    flat.format().palette_entries()?;
    flat.extra_range()
}

fn raw_max_row_io_bytes(surface: SurfaceDescriptor) -> usize {
    let mut max_bytes = 0usize;
    for index in 0..surface.plane_count() {
        if let Some(geometry) = surface.plane(index) {
            if geometry.bits_per_element() < 8 {
                let row_bits = u64::from(geometry.width()) * u64::from(geometry.bits_per_element());
                // Worst-case unaligned sub-byte start (7 leading bits).
                let needed = (7 + row_bits).div_ceil(8) as usize;
                max_bytes = max_bytes.max(needed);
            }
        }
    }
    max_bytes
}

fn encoded_metadata_sizes<E>(scan: &EncodedImageScan) -> Result<(usize, usize), StreamError<E>> {
    let mut total = 0usize;
    for kind in [
        MediaSectionKind::CODINGS,
        MediaSectionKind::UNIT_GROUPS,
        MediaSectionKind::UNIT_INDEX,
    ] {
        if let Some(sec) = scan.section(kind) {
            let len = usize::try_from(sec.size()).map_err(|_| StreamError::SizeOverflow)?;
            total = total.checked_add(len).ok_or(StreamError::SizeOverflow)?;
        }
    }
    let color_table_bytes = if let Some(sec) = scan.section(MediaSectionKind::COLOR_TABLE) {
        let len = usize::try_from(sec.size()).map_err(|_| StreamError::SizeOverflow)?;
        total = total.checked_add(len).ok_or(StreamError::SizeOverflow)?;
        len
    } else {
        0
    };
    Ok((total, color_table_bytes))
}

type SectionRead<'m, E> = Result<(&'m [u8], &'m mut [u8]), StreamError<E>>;

fn read_section_into<'m, R: ReadAt>(
    source: &mut R,
    base: u64,
    section: crate::media::MediaSectionDescriptor,
    buf: &'m mut [u8],
) -> SectionRead<'m, R::Error> {
    let len = usize::try_from(section.size()).map_err(|_| StreamError::SizeOverflow)?;
    if buf.len() < len {
        return Err(StreamError::BufferTooSmall {
            needed: len,
            available: buf.len(),
        });
    }
    let (head, tail) = buf.split_at_mut(len);
    let offset = base
        .checked_add(u64::from(section.offset()))
        .ok_or(StreamError::SizeOverflow)?;
    source.read_at(offset, head).map_err(StreamError::Io)?;
    Ok((head, tail))
}
