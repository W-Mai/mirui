use crate::ColorFormat;
use crate::header::{ChunkEntry, chunk_type};

/// Open MIRX chunk type.
///
/// Every nonzero `u16` is representable so applications can preserve and edit
/// custom chunks without waiting for a crate release. Zero is reserved by the
/// CHUNK header to mean that no primary chunk is selected.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkType(u16);

impl ChunkType {
    pub const IMAGE: Self = Self(chunk_type::IMAGE);
    pub const FRAMES: Self = Self(chunk_type::FRAMES);
    pub const VECTOR: Self = Self(chunk_type::VECTOR);
    pub const FONT: Self = Self(chunk_type::FONT);
    pub const MODULE: Self = Self(chunk_type::MODULE);
    pub const META: Self = Self(chunk_type::META);
    pub const PALETTE: Self = Self(chunk_type::PALETTE);

    pub const fn new(value: u16) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }

    /// Constructs an open/extension chunk type from a two-byte big-endian ASCII tag
    /// (for example `*b"SS"` -> `0x5353`). Values in the standard core range
    /// `0x0000..=0x00FF` are rejected.
    pub const fn from_tag(tag: [u8; 2]) -> Option<Self> {
        let value = u16::from_be_bytes(tag);
        if value <= 0x00FF {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns whether this type lies in the reserved core standard range `0x0001..=0x00FF`.
    pub const fn is_standard(self) -> bool {
        self.0 <= 0x00FF
    }

    /// Returns whether this type lies in the application-private range `0x8000..=0xFFFF`.
    pub const fn is_private(self) -> bool {
        self.0 >= 0x8000
    }

    /// Returns whether this type is one of the seven standard MIRX v1 chunk types.
    pub const fn is_known_standard(self) -> bool {
        matches!(
            self,
            Self::IMAGE
                | Self::FRAMES
                | Self::VECTOR
                | Self::FONT
                | Self::MODULE
                | Self::META
                | Self::PALETTE
        )
    }
}

impl core::fmt::Display for ChunkType {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::IMAGE => f.write_str("IMAGE"),
            Self::FRAMES => f.write_str("FRAMES"),
            Self::VECTOR => f.write_str("VECTOR"),
            Self::FONT => f.write_str("FONT"),
            Self::MODULE => f.write_str("MODULE"),
            Self::META => f.write_str("META"),
            Self::PALETTE => f.write_str("PALETTE"),
            other => {
                let [hi, lo] = other.0.to_be_bytes();
                if hi.is_ascii_graphic() && lo.is_ascii_graphic() {
                    write!(f, "{}{} ({:#06x})", hi as char, lo as char, other.0)
                } else {
                    write!(f, "{:#06x}", other.0)
                }
            }
        }
    }
}

impl TryFrom<u16> for ChunkType {
    type Error = InvalidChunkType;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(InvalidChunkType)
    }
}

impl From<ChunkType> for u16 {
    fn from(value: ChunkType) -> Self {
        value.raw()
    }
}

/// Error returned when chunk type zero is used as a table-entry type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidChunkType;

impl core::fmt::Display for InvalidChunkType {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("MIRX chunk type zero is reserved")
    }
}

impl core::error::Error for InvalidChunkType {}

/// Open MIRX chunk flags.
///
/// Unknown bits are deliberately retained for future-compatible raw editing.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct ChunkFlags(u16);

impl ChunkFlags {
    pub const NONE: Self = Self(0);
    pub const CRITICAL: Self = Self(ChunkEntry::FLAG_CRITICAL);

    pub const fn from_bits_retain(bits: u16) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u16 {
        self.0
    }

    pub const fn is_critical(self) -> bool {
        self.0 & Self::CRITICAL.0 != 0
    }
}

/// Stable identity for one chunk inside a single editable document session.
///
/// The value is intentionally opaque and is never serialized into MIRX bytes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ChunkId(u32);

impl ChunkId {
    pub(crate) const fn new(value: u32) -> Self {
        Self(value)
    }
}

/// Raw display hints stored beside the selected primary chunk.
///
/// The complete sample-layout identifier is retained even when it is unknown.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct PrimaryHints {
    sample_layout: u16,
    width: u32,
    height: u32,
    stride: u32,
}

impl PrimaryHints {
    pub const ZERO: Self = Self::new(crate::image::SampleLayout::new(0), 0, 0, 0);

    pub const fn new(
        sample_layout: crate::image::SampleLayout,
        width: u32,
        height: u32,
        stride: u32,
    ) -> Self {
        Self {
            sample_layout: sample_layout.raw(),
            width,
            height,
            stride,
        }
    }

    pub const fn sample_layout(self) -> crate::image::SampleLayout {
        crate::image::SampleLayout::new(self.sample_layout)
    }

    pub const fn known_color_format(self) -> Option<ColorFormat> {
        self.sample_layout().color_format()
    }

    pub const fn width(self) -> u32 {
        self.width
    }

    pub const fn height(self) -> u32 {
        self.height
    }

    pub const fn stride(self) -> u32 {
        self.stride
    }

    pub const fn is_zero(self) -> bool {
        self.sample_layout == 0 && self.width == 0 && self.height == 0 && self.stride == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_type_covers_standard_and_custom_nonzero_values() {
        assert_eq!(ChunkType::IMAGE.raw(), chunk_type::IMAGE);
        assert_eq!(ChunkType::new(0), None);
        assert_eq!(ChunkType::new(0xbeef).map(ChunkType::raw), Some(0xbeef));
        assert_eq!(ChunkType::try_from(0), Err(InvalidChunkType));
    }

    #[test]
    fn chunk_flags_retain_unknown_bits() {
        let flags = ChunkFlags::from_bits_retain(0xa501);
        assert_eq!(flags.bits(), 0xa501);
        assert!(flags.is_critical());
        assert!(!ChunkFlags::NONE.is_critical());
    }

    #[test]
    fn primary_hints_retain_full_sample_layout() {
        let known = PrimaryHints::new(
            crate::image::SampleLayout::from_color_format(ColorFormat::RGB565),
            8,
            4,
            16,
        );
        assert_eq!(known.known_color_format(), Some(ColorFormat::RGB565));
        assert_eq!(known.width(), 8);
        assert_eq!(known.height(), 4);
        assert_eq!(known.stride(), 16);

        let unknown = PrimaryHints::new(crate::image::SampleLayout::new(0xfedc), 0, 0, 0);
        assert_eq!(unknown.sample_layout().raw(), 0xfedc);
        assert_eq!(unknown.known_color_format(), None);
        assert!(!unknown.is_zero());
        assert!(PrimaryHints::ZERO.is_zero());
    }
}
