#[cfg(test)]
use core::iter::FusedIterator;

#[cfg(test)]
use super::SampleLayout;
use super::{
    PlaneGeometry, PlaneMemoryLayout, PlaneMemoryRecordError, RawImageLayout, SurfaceDescriptor,
    SurfaceRecordError,
};
use crate::media::{MediaPayload, MediaPayloadError, MediaSection, MediaSectionKind};
use crate::palette::ColorTableView;

/// Internal zero-allocation view of one RAW sectioned IMAGE payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RawImageView<'a> {
    media: MediaPayload<'a>,
    surface: SurfaceDescriptor,
    plane_records: Option<MediaSection<'a>>,
    color_table: Option<ColorTableView<'a>>,
    data: MediaSection<'a>,
}

impl<'a> RawImageView<'a> {
    /// Opens a RAW IMAGE payload without assuming its outer file position.
    pub fn open(payload: &'a [u8]) -> Result<Self, RawImageViewError> {
        let media = MediaPayload::open(payload).map_err(RawImageViewError::Media)?;
        Self::from_media(media, None)
    }

    /// Opens a RAW IMAGE payload and validates file-relative DATA and plane
    /// alignment against its outer MIRX position.
    pub fn open_at(payload: &'a [u8], payload_file_offset: u32) -> Result<Self, RawImageViewError> {
        let media = MediaPayload::open(payload).map_err(RawImageViewError::Media)?;
        Self::from_media(media, Some(payload_file_offset))
    }

    pub(crate) const fn media(self) -> MediaPayload<'a> {
        self.media
    }

    pub const fn surface(self) -> SurfaceDescriptor {
        self.surface
    }

    pub const fn color_table(self) -> Option<ColorTableView<'a>> {
        self.color_table
    }

    #[cfg(test)]
    pub const fn plane_count(self) -> u8 {
        self.surface.plane_count()
    }

    pub fn plane(self, index: u8) -> Option<SurfacePlane<'a>> {
        let geometry = self.surface.plane(index)?;
        let memory = self.plane_memory(index, geometry).ok()?;
        let bytes = memory.bytes(self.data.bytes())?;
        Some(SurfacePlane {
            geometry,
            memory,
            bytes,
        })
    }

    #[cfg(test)]
    pub fn planes(self) -> RawImagePlanes<'a> {
        RawImagePlanes {
            image: self,
            front: 0,
            back: self.plane_count(),
        }
    }

    pub(super) fn from_media(
        media: MediaPayload<'a>,
        payload_file_offset: Option<u32>,
    ) -> Result<Self, RawImageViewError> {
        let mut sections = super::raw_scan::RawSections::default();
        for section in media.sections() {
            sections.accept(section, section.descriptor())?;
        }

        let surface_section = sections
            .surface
            .ok_or(RawImageViewError::MissingSection(MediaSectionKind::SURFACE))?;
        let surface = super::raw_layout::parse_surface(surface_section.bytes())?;
        let data = sections
            .data
            .ok_or(RawImageViewError::MissingSection(MediaSectionKind::DATA))?;

        let color_table = surface
            .read_color_table(sections.colors.map(|section| section.bytes()))
            .map_err(RawImageViewError::from)?;
        let view = Self {
            media,
            surface,
            plane_records: sections.planes,
            color_table,
            data,
        };
        view.validate_planes(payload_file_offset)?;
        media.validate_data().map_err(RawImageViewError::Media)?;
        Ok(view)
    }

    fn validate_planes(self, payload_file_offset: Option<u32>) -> Result<(), RawImageViewError> {
        let data_file_offset = match payload_file_offset {
            Some(payload_offset) => Some(
                payload_offset
                    .checked_add(self.data.descriptor().offset())
                    .ok_or(RawImageViewError::SizeOverflow)?,
            ),
            None => None,
        };
        let data_len =
            u32::try_from(self.data.bytes().len()).map_err(|_| RawImageViewError::SizeOverflow)?;
        RawImageLayout::new(
            self.surface,
            self.plane_records.map(|section| section.bytes()),
            data_len,
            data_file_offset,
        )
        .map(|_| ())
    }

    fn plane_memory(
        self,
        index: u8,
        geometry: PlaneGeometry,
    ) -> Result<PlaneMemoryLayout, RawImageViewError> {
        super::raw_layout::plane_memory(
            self.surface,
            self.plane_records.map(|section| section.bytes()),
            index,
            geometry,
        )
    }
}

/// One borrowed decoded plane and its logical and physical descriptors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfacePlane<'a> {
    pub(super) geometry: PlaneGeometry,
    pub(super) memory: PlaneMemoryLayout,
    pub(super) bytes: &'a [u8],
}

impl<'a> SurfacePlane<'a> {
    pub const fn geometry(self) -> PlaneGeometry {
        self.geometry
    }

    pub const fn memory(self) -> PlaneMemoryLayout {
        self.memory
    }

    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub fn address_is_aligned(self) -> bool {
        self.bytes.is_empty()
            || self.bytes.as_ptr() as usize
                % usize::try_from(self.memory.required_alignment().get()).expect("u32 fits usize")
                == 0
    }
}

/// Exact-size iterator over borrowed RAW image planes.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct RawImagePlanes<'a> {
    image: RawImageView<'a>,
    front: u8,
    back: u8,
}

#[cfg(test)]
impl<'a> Iterator for RawImagePlanes<'a> {
    type Item = SurfacePlane<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        let index = self.front;
        self.front += 1;
        self.image.plane(index)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.len();
        (len, Some(len))
    }
}

#[cfg(test)]
impl DoubleEndedIterator for RawImagePlanes<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        self.image.plane(self.back)
    }
}

#[cfg(test)]
impl ExactSizeIterator for RawImagePlanes<'_> {
    fn len(&self) -> usize {
        usize::from(self.back - self.front)
    }
}

#[cfg(test)]
impl FusedIterator for RawImagePlanes<'_> {}

/// Failure while opening a typed zero-copy RAW IMAGE payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RawImageViewError {
    Media(MediaPayloadError),
    MissingSection(MediaSectionKind),
    DuplicateSection(MediaSectionKind),
    SectionMustBeRequired(MediaSectionKind),
    UnknownRequiredSection(MediaSectionKind),
    UnexpectedSection(MediaSectionKind),
    SectionSizeMismatch {
        kind: MediaSectionKind,
        expected: usize,
        actual: usize,
    },
    Surface(SurfaceRecordError),
    InvalidPlaneRecord {
        index: u8,
        error: PlaneMemoryRecordError,
    },
    MissingColorTable,
    UnexpectedColorTable,
    PlaneRangesOverlap {
        previous: u8,
        next: u8,
    },
    PlaneDataOutOfBounds {
        index: u8,
        offset: u32,
        size: u32,
        data_size: u32,
    },
    PlaneFileAddressUnaligned {
        index: u8,
        absolute_offset: u32,
        alignment: crate::ByteAlignment,
    },
    CanonicalDataSizeMismatch {
        expected: u32,
        actual: u32,
    },
    SizeOverflow,
}

impl core::fmt::Display for RawImageViewError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Media(err) => write!(f, "invalid RAW image media payload: {err:?}"),
            Self::MissingSection(kind) => write!(f, "missing required RAW image section {kind:?}"),
            Self::DuplicateSection(kind) => write!(f, "duplicate RAW image section {kind:?}"),
            Self::SectionMustBeRequired(kind) => {
                write!(f, "RAW image section {kind:?} must be marked required")
            }
            Self::UnknownRequiredSection(kind) => {
                write!(f, "unknown required RAW image section {kind:?}")
            }
            Self::UnexpectedSection(kind) => write!(f, "unexpected RAW image section {kind:?}"),
            Self::SectionSizeMismatch {
                kind,
                expected,
                actual,
            } => write!(
                f,
                "RAW image section {kind:?} size mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::Surface(err) => write!(f, "invalid RAW surface record: {err:?}"),
            Self::InvalidPlaneRecord { index, error } => {
                write!(f, "invalid RAW plane {index} record: {error:?}")
            }
            Self::MissingColorTable => f.write_str("indexed RAW image is missing color table"),
            Self::UnexpectedColorTable => {
                f.write_str("non-indexed RAW image carries unexpected color table")
            }
            Self::PlaneRangesOverlap { previous, next } => {
                write!(f, "RAW image planes {previous} and {next} overlap")
            }
            Self::PlaneDataOutOfBounds {
                index,
                offset,
                size,
                data_size,
            } => write!(
                f,
                "RAW image plane {index} range {offset}..+({size}) exceeds DATA size {data_size}"
            ),
            Self::PlaneFileAddressUnaligned {
                index,
                absolute_offset,
                alignment,
            } => write!(
                f,
                "RAW image plane {index} file offset {absolute_offset:#x} is not aligned to {alignment} bytes"
            ),
            Self::CanonicalDataSizeMismatch { expected, actual } => write!(
                f,
                "RAW image canonical DATA size mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::SizeOverflow => f.write_str("RAW image size overflow"),
        }
    }
}

impl core::error::Error for RawImageViewError {}

impl From<super::color_table::ColorTableError> for RawImageViewError {
    fn from(error: super::color_table::ColorTableError) -> Self {
        use super::color_table::ColorTableError;
        match error {
            ColorTableError::Missing => Self::MissingColorTable,
            ColorTableError::Unexpected => Self::UnexpectedColorTable,
            ColorTableError::SizeMismatch { expected, actual } => Self::SectionSizeMismatch {
                kind: MediaSectionKind::COLOR_TABLE,
                expected,
                actual,
            },
            ColorTableError::SizeOverflow => Self::SizeOverflow,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/image/view.rs"]
mod tests;
