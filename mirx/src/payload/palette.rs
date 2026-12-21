#[path = "color_table.rs"]
mod color_table;
#[path = "palette/owned.rs"]
mod owned;

pub use color_table::{ColorTableIter, ColorTableView};
pub use owned::{Palette, PaletteEncodeError, PaletteMutationError};

use crate::payload::envelope::{Envelope, EnvelopeError, ExactEnvelope};
use crate::{ColorFormat, reader::PayloadLimits, wire::read_u32_le};

const HEADER_LEN: usize = 8;
const COLOR_LEN: usize = 4;

/// Failure while validating or opening a PALETTE payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PaletteDecodeError {
    Truncated { needed: usize, available: usize },
    UnsupportedVersion(u8),
    UnsupportedColorFormat(u8),
    UnknownFlags(u16),
    TooManyColors { count: u32, limit: u32 },
    PayloadLengthMismatch { expected: usize, actual: usize },
    CrcMismatch { expected: u32, actual: u32 },
    DecodedBytesLimitExceeded { needed: usize, limit: usize },
    AllocationFailed,
    SizeOverflow,
}

impl core::fmt::Display for PaletteDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated { needed, available } => write!(
                f,
                "truncated PALETTE payload: needed {needed} bytes, available {available}"
            ),
            Self::UnsupportedVersion(v) => write!(f, "unsupported PALETTE payload version {v}"),
            Self::UnsupportedColorFormat(fmt) => {
                write!(f, "unsupported PALETTE color format {fmt}")
            }
            Self::UnknownFlags(flags) => write!(f, "unknown PALETTE payload flags {flags:#x}"),
            Self::TooManyColors { count, limit } => {
                write!(f, "PALETTE color count {count} exceeds limit {limit}")
            }
            Self::PayloadLengthMismatch { expected, actual } => write!(
                f,
                "PALETTE payload length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::CrcMismatch { expected, actual } => write!(
                f,
                "PALETTE CRC mismatch: expected {expected:#010x}, got {actual:#010x}"
            ),
            Self::DecodedBytesLimitExceeded { needed, limit } => {
                write!(f, "PALETTE decoded size {needed} exceeds limit {limit}")
            }
            Self::AllocationFailed => f.write_str("PALETTE allocation failed"),
            Self::SizeOverflow => f.write_str("PALETTE size overflow"),
        }
    }
}

impl core::error::Error for PaletteDecodeError {}

/// Zero-allocation view over one validated ordered PALETTE payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PaletteView<'a> {
    payload: &'a [u8],
}

impl<'a> PaletteView<'a> {
    /// Opens and validates one complete PALETTE payload without allocating.
    pub fn open(payload: &'a [u8], limits: &PayloadLimits) -> Result<Self, PaletteDecodeError> {
        validate_payload_layout(payload, limits)?.validate_crc()
    }

    /// Returns the complete validated PALETTE payload bytes (including header and CRC).
    pub const fn payload(&self) -> &'a [u8] {
        self.payload
    }

    /// Decodes this PALETTE view into an owned [`Palette`] within `limits`.
    pub fn decode(self, limits: &PayloadLimits) -> Result<Palette, PaletteDecodeError> {
        Palette::decode_view_with_limits(self, limits)
    }

    /// Returns the number of colors in wire order.
    pub const fn len(&self) -> usize {
        (self.payload.len() - HEADER_LEN - crate::payload::envelope::CRC_TRAILER_LEN) / COLOR_LEN
    }

    /// Returns whether this PALETTE contains no colors.
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the borrowed ordered straight-alpha RGBA color table.
    pub fn colors(&self) -> ColorTableView<'a> {
        let end = self.payload.len() - crate::payload::envelope::CRC_TRAILER_LEN;
        ColorTableView::from_rgba_bytes(&self.payload[HEADER_LEN..end])
            .expect("PaletteView::open validated complete RGBA entries")
    }
}

pub(crate) struct ValidatedPaletteLayout<'a> {
    exact: ExactEnvelope<'a>,
    payload: &'a [u8],
    colors: ColorTableView<'a>,
}

impl<'a> ValidatedPaletteLayout<'a> {
    pub(crate) const fn color_count(&self) -> usize {
        self.colors.len()
    }

    pub(crate) fn validate_crc(self) -> Result<PaletteView<'a>, PaletteDecodeError> {
        self.exact.validate_crc().map_err(map_envelope_error)?;
        Ok(PaletteView {
            payload: self.payload,
        })
    }
}

pub(crate) fn validate_payload_layout<'a>(
    payload: &'a [u8],
    limits: &PayloadLimits,
) -> Result<ValidatedPaletteLayout<'a>, PaletteDecodeError> {
    let envelope = Envelope::open_v1(payload, HEADER_LEN).map_err(map_envelope_error)?;
    let covered = envelope.covered();

    let color_format = covered[1];
    if color_format != ColorFormat::RGBA8888.to_u8() {
        return Err(PaletteDecodeError::UnsupportedColorFormat(color_format));
    }

    let flags = u16::from_le_bytes([covered[2], covered[3]]);
    if flags != 0 {
        return Err(PaletteDecodeError::UnknownFlags(flags));
    }

    let color_count = read_u32_le(covered, 4).ok_or(PaletteDecodeError::SizeOverflow)?;
    let limit = limits.max_palette_colors();
    if color_count > limit {
        return Err(PaletteDecodeError::TooManyColors {
            count: color_count,
            limit,
        });
    }

    let colors_len = usize::try_from(color_count)
        .ok()
        .and_then(|count| count.checked_mul(COLOR_LEN))
        .ok_or(PaletteDecodeError::SizeOverflow)?;
    let covered_len = HEADER_LEN
        .checked_add(colors_len)
        .ok_or(PaletteDecodeError::SizeOverflow)?;
    let exact = envelope
        .validate_exact_end(covered_len)
        .map_err(map_envelope_error)?;
    let colors = exact
        .covered()
        .get(HEADER_LEN..covered_len)
        .and_then(ColorTableView::from_rgba_bytes)
        .ok_or(PaletteDecodeError::SizeOverflow)?;

    Ok(ValidatedPaletteLayout {
        exact,
        payload,
        colors,
    })
}

fn map_envelope_error(error: EnvelopeError) -> PaletteDecodeError {
    match error {
        EnvelopeError::Truncated { needed, available } => {
            PaletteDecodeError::Truncated { needed, available }
        }
        EnvelopeError::UnsupportedVersion(version) => {
            PaletteDecodeError::UnsupportedVersion(version)
        }
        EnvelopeError::PayloadLengthMismatch { expected, actual } => {
            PaletteDecodeError::PayloadLengthMismatch { expected, actual }
        }
        EnvelopeError::CrcMismatch { expected, actual } => {
            PaletteDecodeError::CrcMismatch { expected, actual }
        }
        EnvelopeError::SizeOverflow => PaletteDecodeError::SizeOverflow,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/payload/palette.rs"]
mod tests;
