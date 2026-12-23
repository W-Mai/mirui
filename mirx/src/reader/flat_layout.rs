use core::ops::Range;

use super::ReadError;
use crate::ColorFormat;
use crate::header::{FLAT_HEADER_LEN, FlatHeader};
use crate::payload::image::ImageMeta;

/// Checked FLAT geometry and file-relative plane ranges, without pixel storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlatImageLayout {
    pub(crate) meta: ImageMeta,
    main_end: usize,
    logical_len: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FlatLayoutError {
    UnknownColorFormat(u8),
    StrideTooSmall { minimum: u32, actual: u32 },
    SizeOverflow,
}

impl FlatLayoutError {
    #[cold]
    #[inline(never)]
    fn into_read_error(self) -> ReadError {
        match self {
            Self::UnknownColorFormat(fmt) => ReadError::UnknownColorFormat(fmt),
            Self::StrideTooSmall { minimum, actual } => {
                ReadError::StrideTooSmall { minimum, actual }
            }
            Self::SizeOverflow => ReadError::SizeOverflow,
        }
    }
}

impl FlatImageLayout {
    #[inline(always)]
    fn from_parts(
        color_format: u8,
        width: u32,
        height: u32,
        stride: u32,
    ) -> Result<Self, FlatLayoutError> {
        let format = ColorFormat::from_u8(color_format)
            .ok_or(FlatLayoutError::UnknownColorFormat(color_format))?;
        let minimum = format
            .minimum_stride(width)
            .ok_or(FlatLayoutError::SizeOverflow)?;
        if stride < minimum {
            return Err(FlatLayoutError::StrideTooSmall {
                minimum,
                actual: stride,
            });
        }
        let stride_u = usize::try_from(stride).map_err(|_| FlatLayoutError::SizeOverflow)?;
        let height_u = usize::try_from(height).map_err(|_| FlatLayoutError::SizeOverflow)?;
        let main_len = stride_u
            .checked_mul(height_u)
            .ok_or(FlatLayoutError::SizeOverflow)?;
        let extra_len = usize::try_from(
            format
                .extra_size(width, height, stride)
                .ok_or(FlatLayoutError::SizeOverflow)?,
        )
        .map_err(|_| FlatLayoutError::SizeOverflow)?;
        let main_end = FLAT_HEADER_LEN
            .checked_add(main_len)
            .ok_or(FlatLayoutError::SizeOverflow)?;
        let logical_len = main_end
            .checked_add(extra_len)
            .ok_or(FlatLayoutError::SizeOverflow)?;
        Ok(Self {
            meta: ImageMeta {
                width,
                height,
                stride,
                format,
            },
            main_end,
            logical_len,
        })
    }

    #[inline]
    pub(super) fn from_header(header: FlatHeader) -> Result<Self, ReadError> {
        Self::from_parts(
            header.color_format,
            header.width,
            header.height,
            header.stride,
        )
        .map_err(FlatLayoutError::into_read_error)
    }

    pub const fn width(self) -> u32 {
        self.meta.width
    }
    pub const fn height(self) -> u32 {
        self.meta.height
    }
    pub const fn stride(self) -> u32 {
        self.meta.stride
    }
    pub const fn format(self) -> ColorFormat {
        self.meta.format
    }
    pub fn main_range(self) -> Range<usize> {
        FLAT_HEADER_LEN..self.main_end
    }
    pub fn extra_range(self) -> Option<Range<usize>> {
        (self.main_end != self.logical_len).then_some(self.main_end..self.logical_len)
    }
    pub const fn logical_len(self) -> usize {
        self.logical_len
    }
}

#[cfg(kani)]
#[path = "../../proofs/kani/reader/flat_layout.rs"]
mod kani_proofs;
