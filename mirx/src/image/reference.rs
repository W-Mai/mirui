use super::{
    EncodedImageError, EncodedImageView, RawImageView, RawImageViewError, SurfaceDescriptor,
    SurfaceView,
};
use crate::media::{MediaPayload, MediaPayloadError, MediaSectionKind};
use crate::palette::ColorTableView;

#[cfg(test)]
#[path = "../../tests/unit/image/reference/tests.rs"]
mod tests;

/// Borrowed IMAGE storage with explicit sample-access semantics.
///
/// RAW contains verified decoded samples. Encoded contains metadata and requires
/// separate group, integrity and codec checks before decoding. Common metadata
/// does not imply direct sample access or an implicit allocation.
///
/// ```
/// use mirx::image::{ColorDescription, ImageView, RawImageAsset, SampleLayout, SurfaceDescriptor};
///
/// let surface = SurfaceDescriptor::new(4, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
/// let bytes = RawImageAsset::new(surface, &[&[42; 4]]).encode().unwrap();
/// let image = ImageView::open(&bytes).unwrap();
/// assert_eq!(image.surface(), surface);
/// assert_eq!(image.raw().unwrap().plane(0).unwrap().bytes(), &[42; 4]);
/// assert!(image.encoded().is_none());
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageView<'a> {
    Raw(SurfaceView<'a>),
    Encoded(EncodedImageView<'a>),
}

impl<'a> ImageView<'a> {
    /// Opens an IMAGE payload without assuming its containing file position.
    pub fn open(payload: &'a [u8]) -> Result<Self, ImageReadError> {
        Self::from_payload(payload, None)
    }

    /// Checks RAW file alignment immediately; encoded group preparation uses
    /// the retained file offset for its corresponding alignment checks.
    pub fn open_at(payload: &'a [u8], file_offset: u32) -> Result<Self, ImageReadError> {
        Self::from_payload(payload, Some(file_offset))
    }

    pub const fn surface(self) -> SurfaceDescriptor {
        match self {
            Self::Raw(image) => image.surface(),
            Self::Encoded(image) => image.surface(),
        }
    }

    pub const fn color_table(self) -> Option<ColorTableView<'a>> {
        match self {
            Self::Raw(image) => image.color_table(),
            Self::Encoded(image) => image.color_table(),
        }
    }

    /// Returns the number of unit groups required for planning (`0` for RAW).
    pub fn group_count(self) -> usize {
        match self {
            Self::Raw(_) => 0,
            Self::Encoded(image) => image.group_count(),
        }
    }

    /// Directly borrowed samples, without decoding or converting encoded storage.
    pub const fn raw(self) -> Option<SurfaceView<'a>> {
        match self {
            Self::Raw(image) => Some(image),
            Self::Encoded(_) => None,
        }
    }

    pub const fn encoded(self) -> Option<EncodedImageView<'a>> {
        match self {
            Self::Raw(_) => None,
            Self::Encoded(image) => Some(image),
        }
    }

    fn from_payload(payload: &'a [u8], file_offset: Option<u32>) -> Result<Self, ImageReadError> {
        let media = MediaPayload::open(payload).map_err(ImageReadError::Media)?;
        if media.section(MediaSectionKind::CODINGS).is_some() {
            EncodedImageView::from_media(media, file_offset)
                .map(Self::Encoded)
                .map_err(ImageReadError::Encoded)
        } else {
            RawImageView::from_media(media, file_offset)
                .map(|image| Self::Raw(image.view()))
                .map_err(ImageReadError::Raw)
        }
    }
}

impl<'a> From<SurfaceView<'a>> for ImageView<'a> {
    fn from(image: SurfaceView<'a>) -> Self {
        Self::Raw(image)
    }
}

impl<'a> From<EncodedImageView<'a>> for ImageView<'a> {
    fn from(image: EncodedImageView<'a>) -> Self {
        Self::Encoded(image)
    }
}

/// Failure in the common envelope or selected IMAGE storage contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ImageReadError {
    Media(MediaPayloadError),
    Raw(RawImageViewError),
    Encoded(EncodedImageError),
    Flat(crate::image::ImageEncodeError),
}

impl core::fmt::Display for ImageReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Media(err) => write!(f, "invalid MIRX IMAGE media envelope: {err}"),
            Self::Raw(err) => write!(f, "invalid MIRX RAW IMAGE payload: {err}"),
            Self::Encoded(err) => write!(f, "invalid MIRX encoded IMAGE payload: {err}"),
            Self::Flat(err) => write!(f, "invalid MIRX FLAT image surface: {err}"),
        }
    }
}

impl core::error::Error for ImageReadError {}
