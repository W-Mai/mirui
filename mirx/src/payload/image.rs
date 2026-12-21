use alloc::{borrow::Cow, vec::Vec};

use crate::ColorFormat;
#[cfg(test)]
use crate::header::FLAT_HEADER_LEN;
use crate::image::{
    EncodedImageError, ImageEncodeError as SurfaceEncodeError, ImageReadError, RawImageView,
    RawImageViewError, SurfaceView,
};
use crate::palette::ColorTableView;
use crate::reader::FlatImageLayout;
#[cfg(test)]
use crate::reader::ReadError;

/// Failure while validating MIRX image metadata, planes, or an IMAGE payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ImagePayloadError {
    Media(RawImageViewError),
    Encoded(EncodedImageError),
    Surface(SurfaceEncodeError),
    NotRepresentableAsPacked,
    Truncated { needed: usize, available: usize },
    StrideTooSmall { minimum: u32, actual: u32 },
    MainPlaneLengthMismatch { expected: usize, actual: usize },
    ExtraPlaneLengthMismatch { expected: usize, actual: usize },
    SizeOverflow,
}

impl From<ImageReadError> for ImagePayloadError {
    fn from(error: ImageReadError) -> Self {
        match error {
            ImageReadError::Media(error) => Self::Media(RawImageViewError::Media(error)),
            ImageReadError::Raw(error) => Self::Media(error),
            ImageReadError::Encoded(error) => Self::Encoded(error),
            ImageReadError::Flat(error) => Self::Surface(error),
        }
    }
}

impl core::fmt::Display for ImagePayloadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Media(err) => write!(f, "invalid IMAGE media layout: {err}"),
            Self::Encoded(err) => write!(f, "invalid encoded IMAGE payload: {err:?}"),
            Self::Surface(err) => write!(f, "invalid IMAGE surface: {err:?}"),
            Self::NotRepresentableAsPacked => {
                f.write_str("IMAGE cannot be represented as a packed FLAT image")
            }
            Self::Truncated { needed, available } => write!(
                f,
                "truncated IMAGE payload: needed {needed} bytes, available {available}"
            ),
            Self::StrideTooSmall { minimum, actual } => write!(
                f,
                "IMAGE stride {actual} is smaller than minimum stride {minimum}"
            ),
            Self::MainPlaneLengthMismatch { expected, actual } => write!(
                f,
                "IMAGE main plane length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::ExtraPlaneLengthMismatch { expected, actual } => write!(
                f,
                "IMAGE extra plane length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::SizeOverflow => f.write_str("IMAGE payload size overflow"),
        }
    }
}

impl core::error::Error for ImagePayloadError {}

/// Failure while encoding a canonical MIRX IMAGE payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ImageAssetEncodeError {
    InvalidPayload(ImagePayloadError),
    BufferTooSmall { needed: usize, available: usize },
    AllocationFailed,
}

impl core::fmt::Display for ImageAssetEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidPayload(err) => write!(f, "invalid IMAGE asset: {err}"),
            Self::BufferTooSmall { needed, available } => write!(
                f,
                "IMAGE output buffer too small: needed {needed} bytes, available {available}"
            ),
            Self::AllocationFailed => f.write_str("failed to allocate IMAGE payload buffer"),
        }
    }
}

impl core::error::Error for ImageAssetEncodeError {}

impl From<ImagePayloadError> for ImageAssetEncodeError {
    fn from(value: ImagePayloadError) -> Self {
        Self::InvalidPayload(value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ImageMeta {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) stride: u32,
    pub(crate) format: ColorFormat,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ImagePlaneSizes {
    pub(crate) main: u32,
    pub(crate) extra: u32,
}

pub(crate) struct ImageAssetParts<'a> {
    pub(crate) meta: ImageMeta,
    pub(crate) main: Cow<'a, [u8]>,
    pub(crate) extra: Option<Cow<'a, [u8]>>,
}

/// Editable packed/FLAT MIRX image metadata and copy-on-write planes.
///
/// Construction does not validate plane lengths. Document mutations validate
/// the complete asset before changing document state.
#[derive(Debug, Eq, PartialEq)]
pub struct FlatImageAsset<'a> {
    meta: ImageMeta,
    main: Cow<'a, [u8]>,
    extra: Option<Cow<'a, [u8]>>,
}

impl<'a> FlatImageAsset<'a> {
    pub const fn new(
        width: u32,
        height: u32,
        format: ColorFormat,
        stride: u32,
        main: Cow<'a, [u8]>,
    ) -> Self {
        Self {
            meta: ImageMeta {
                width,
                height,
                stride,
                format,
            },
            main,
            extra: None,
        }
    }

    /// Creates a tightly packed FLAT image using [`ColorFormat::minimum_stride`].
    pub fn packed(
        width: u32,
        height: u32,
        format: ColorFormat,
        main: &'a [u8],
    ) -> Result<Self, ImagePayloadError> {
        let stride = format
            .minimum_stride(width)
            .ok_or(ImagePayloadError::SizeOverflow)?;
        let meta = ImageMeta {
            width,
            height,
            stride,
            format,
        };
        validate_image_planes(meta, main, None)?;
        Ok(Self {
            meta,
            main: Cow::Borrowed(main),
            extra: None,
        })
    }

    pub fn with_extra(mut self, extra: Cow<'a, [u8]>) -> Self {
        self.extra = Some(extra);
        self
    }

    pub const fn width(&self) -> u32 {
        self.meta.width
    }

    pub const fn height(&self) -> u32 {
        self.meta.height
    }

    pub const fn format(&self) -> ColorFormat {
        self.meta.format
    }

    pub const fn stride(&self) -> u32 {
        self.meta.stride
    }

    pub fn main(&self) -> &[u8] {
        self.main.as_ref()
    }

    pub fn extra(&self) -> Option<&[u8]> {
        self.extra.as_deref()
    }

    /// Returns the exact size of this asset's canonical IMAGE payload.
    pub fn encoded_len(&self) -> Result<usize, ImageAssetEncodeError> {
        Ok(self.payload_plan()?.encoded_len())
    }

    /// Encodes a canonical IMAGE payload into the start of `out`.
    ///
    /// The complete asset is validated before output capacity is inspected.
    /// Errors leave `out` unchanged, and success preserves any unused suffix.
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, ImageAssetEncodeError> {
        self.payload_plan()?.copy_payload_into(out)
    }

    /// Allocates and encodes one exact-length canonical IMAGE payload.
    pub fn encode(&self) -> Result<Vec<u8>, ImageAssetEncodeError> {
        self.payload_plan()?.payload_to_vec()
    }

    pub(crate) fn payload_plan(&self) -> Result<ImagePayloadPlan<'_>, ImageAssetEncodeError> {
        let planes = ImagePlanes::new(self.meta, self.main(), self.extra())
            .map_err(ImageAssetEncodeError::InvalidPayload)?;
        ImagePayloadPlan::from_planes(planes).map_err(ImageAssetEncodeError::InvalidPayload)
    }

    pub(crate) const fn meta(&self) -> ImageMeta {
        self.meta
    }

    pub(crate) fn into_parts(self) -> ImageAssetParts<'a> {
        ImageAssetParts {
            meta: self.meta,
            main: self.main,
            extra: self.extra,
        }
    }
}

pub(crate) fn validate_image_planes(
    meta: ImageMeta,
    main: &[u8],
    extra: Option<&[u8]>,
) -> Result<ImagePlaneSizes, ImagePayloadError> {
    let minimum = meta
        .format
        .minimum_stride(meta.width)
        .ok_or(ImagePayloadError::SizeOverflow)?;
    if meta.stride < minimum {
        return Err(ImagePayloadError::StrideTooSmall {
            minimum,
            actual: meta.stride,
        });
    }

    let main_size = meta
        .stride
        .checked_mul(meta.height)
        .ok_or(ImagePayloadError::SizeOverflow)?;
    let extra_size = meta
        .format
        .extra_size(meta.width, meta.height, meta.stride)
        .ok_or(ImagePayloadError::SizeOverflow)?;
    let expected_main = usize::try_from(main_size).map_err(|_| ImagePayloadError::SizeOverflow)?;
    let expected_extra =
        usize::try_from(extra_size).map_err(|_| ImagePayloadError::SizeOverflow)?;

    if main.len() != expected_main {
        return Err(ImagePayloadError::MainPlaneLengthMismatch {
            expected: expected_main,
            actual: main.len(),
        });
    }
    let actual_extra = extra.map_or(0, <[u8]>::len);
    if actual_extra != expected_extra {
        return Err(ImagePayloadError::ExtraPlaneLengthMismatch {
            expected: expected_extra,
            actual: actual_extra,
        });
    }

    Ok(ImagePlaneSizes {
        main: main_size,
        extra: extra_size,
    })
}

#[derive(Clone, Copy)]
pub(crate) struct ImagePlanes<'a> {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: ColorFormat,
    pub(crate) stride: u32,
    pub(crate) main: &'a [u8],
    pub(crate) extra: Option<&'a [u8]>,
    pub(crate) main_size: u32,
    pub(crate) extra_size: u32,
}

impl<'a> ImagePlanes<'a> {
    pub(crate) fn new(
        meta: ImageMeta,
        main: &'a [u8],
        extra: Option<&'a [u8]>,
    ) -> Result<Self, ImagePayloadError> {
        let sizes = validate_image_planes(meta, main, extra)?;
        Ok(Self {
            width: meta.width,
            height: meta.height,
            format: meta.format,
            stride: meta.stride,
            main,
            extra,
            main_size: sizes.main,
            extra_size: sizes.extra,
        })
    }

    pub(crate) fn from_view(image: FlatImageView<'a>) -> Result<Self, ImagePayloadError> {
        let main_size =
            u32::try_from(image.main.len()).map_err(|_| ImagePayloadError::SizeOverflow)?;
        let extra_size = u32::try_from(image.extra.map_or(0, <[u8]>::len))
            .map_err(|_| ImagePayloadError::SizeOverflow)?;
        Ok(Self {
            width: image.meta.width,
            height: image.meta.height,
            format: image.meta.format,
            stride: image.meta.stride,
            main: image.main,
            extra: image.extra,
            main_size,
            extra_size,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ImagePayloadPlan<'a> {
    planes: ImagePlanes<'a>,
    payload_size: u32,
}

impl<'a> ImagePayloadPlan<'a> {
    pub(crate) fn from_planes(planes: ImagePlanes<'a>) -> Result<Self, ImagePayloadError> {
        let surface = FlatImageView::from_validated_planes(
            ImageMeta {
                width: planes.width,
                height: planes.height,
                stride: planes.stride,
                format: planes.format,
            },
            planes.main,
            planes.extra,
        )
        .surface()
        .map_err(ImagePayloadError::Surface)?;
        let payload_size = surface.encoded_len().map_err(ImagePayloadError::Surface)?;
        let payload_size =
            u32::try_from(payload_size).map_err(|_| ImagePayloadError::SizeOverflow)?;
        Ok(Self {
            planes,
            payload_size,
        })
    }

    pub(crate) fn surface(self) -> SurfaceView<'a> {
        let planes = self.planes;
        FlatImageView::from_validated_planes(
            ImageMeta {
                width: planes.width,
                height: planes.height,
                stride: planes.stride,
                format: planes.format,
            },
            planes.main,
            planes.extra,
        )
        .surface()
        .expect("validated packed surface")
    }
    pub(crate) fn encoded_len(self) -> usize {
        self.payload_size as usize
    }
    pub(crate) const fn payload_size(self) -> u32 {
        self.payload_size
    }

    pub(crate) fn copy_payload_into(self, out: &mut [u8]) -> Result<usize, ImageAssetEncodeError> {
        self.surface().encode_into(out).map_err(Into::into)
    }

    pub(crate) fn payload_to_vec(self) -> Result<Vec<u8>, ImageAssetEncodeError> {
        self.surface().encode().map_err(Into::into)
    }

    pub(crate) fn equals_payload(self, candidate: &[u8]) -> bool {
        self.surface().matches_payload(candidate).unwrap_or(false)
    }

    pub(crate) fn emit_payload(self, out: &mut [u8]) {
        self.copy_payload_into(out)
            .expect("validated IMAGE output capacity");
    }
}

impl From<SurfaceEncodeError> for ImageAssetEncodeError {
    fn from(error: SurfaceEncodeError) -> Self {
        match error {
            SurfaceEncodeError::Preflight(error) => {
                Self::InvalidPayload(ImagePayloadError::Encoded(error))
            }
            SurfaceEncodeError::AllocationFailed => Self::AllocationFailed,
            SurfaceEncodeError::BufferTooSmall { needed, available } => {
                Self::BufferTooSmall { needed, available }
            }
            error => Self::InvalidPayload(ImagePayloadError::Surface(error)),
        }
    }
}

impl crate::image::ImageSource for FlatImageAsset<'_> {
    fn view(&self) -> Result<SurfaceView<'_>, ImagePayloadError> {
        let planes = ImagePlanes::new(self.meta, self.main(), self.extra())?;
        Ok(ImagePayloadPlan::from_planes(planes)?.surface())
    }
}

impl crate::image::ImageSource for FlatImageView<'_> {
    fn view(&self) -> Result<SurfaceView<'_>, ImagePayloadError> {
        let planes = ImagePlanes::new(self.meta, self.main, self.extra)?;
        Ok(ImagePayloadPlan::from_planes(planes)?.surface())
    }
}

/// Borrowed view over validated packed/FLAT MIRX image planes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlatImageView<'a> {
    meta: ImageMeta,
    main: &'a [u8],
    extra: Option<&'a [u8]>,
}

impl<'a> FlatImageView<'a> {
    pub(crate) const fn from_validated_planes(
        meta: ImageMeta,
        main: &'a [u8],
        extra: Option<&'a [u8]>,
    ) -> Self {
        Self { meta, main, extra }
    }

    pub const fn width(&self) -> u32 {
        self.meta.width
    }

    pub const fn height(&self) -> u32 {
        self.meta.height
    }

    pub const fn stride(&self) -> u32 {
        self.meta.stride
    }

    pub const fn format(&self) -> ColorFormat {
        self.meta.format
    }

    pub const fn main(&self) -> &'a [u8] {
        self.main
    }

    pub const fn extra(&self) -> Option<&'a [u8]> {
        self.extra
    }

    /// Returns the inline RGBA palette for an indexed image.
    ///
    /// I1, I2, I4, and I8 images return their exact borrowed color table.
    /// Formats without an inline palette, including RGB565A8, return `None`.
    pub fn inline_palette(&self) -> Option<ColorTableView<'a>> {
        self.meta.format.palette_entries()?;
        ColorTableView::from_rgba_bytes(self.extra?)
    }

    pub(crate) fn from_flat_layout(bytes: &'a [u8], layout: FlatImageLayout) -> Self {
        Self {
            meta: layout.meta,
            main: &bytes[layout.main_range()],
            extra: layout.extra_range().map(|range| &bytes[range]),
        }
    }

    /// Opens a sectioned RAW IMAGE representable by the packed FLAT model.
    pub fn open(payload: &'a [u8]) -> Result<Self, ImagePayloadError> {
        RawImageView::open(payload)
            .map_err(ImagePayloadError::Media)?
            .packed()
            .ok_or(ImagePayloadError::NotRepresentableAsPacked)
    }

    /// Opens a packed sectioned RAW IMAGE and validates its file placement.
    pub fn open_at(payload: &'a [u8], payload_offset: u32) -> Result<Self, ImagePayloadError> {
        RawImageView::open_at(payload, payload_offset)
            .map_err(ImagePayloadError::Media)?
            .packed()
            .ok_or(ImagePayloadError::NotRepresentableAsPacked)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/payload/image.rs"]
mod tests;
