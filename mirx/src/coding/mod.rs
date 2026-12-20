//! Bounded media sample codecs with caller-owned output.
//!
//! Sample streams contain no file header, geometry, color description, or CRC.
//! Media records and decode-unit boundaries supply those independent contracts.

/// Open identifier for one stored coding profile.
///
/// Unknown values remain representable for opaque payload preservation.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CodingId(u16);

impl CodingId {
    pub const RAW: Self = Self(0);
    pub const PIXEL: Self = Self(1);
    pub const RLE: Self = Self(2);
    pub const LZ4: Self = Self(3);
    pub const FREQUENCY_REVERSIBLE: Self = Self(4);
    pub const FREQUENCY_QUANTIZED: Self = Self(5);
    pub const FRAME_DELTA: Self = Self(6);

    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Returns `true` for the reserved MIRX standard coding band (`0x0000..=0x00FF`).
    pub const fn is_standard(self) -> bool {
        self.0 <= 0x00FF
    }

    /// Returns `true` for the application-private coding band (`0x8000..=0xFFFF`).
    ///
    /// Values in `0x0100..=0x7FFF` are reserved for open/vendor coding extensions.
    pub const fn is_private(self) -> bool {
        self.0 >= 0x8000
    }
}

impl core::fmt::Display for CodingId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::RAW => f.write_str("RAW"),
            Self::PIXEL => f.write_str("PIXEL"),
            Self::RLE => f.write_str("RLE"),
            Self::LZ4 => f.write_str("LZ4"),
            Self::FREQUENCY_REVERSIBLE => f.write_str("FREQUENCY_REVERSIBLE"),
            Self::FREQUENCY_QUANTIZED => f.write_str("FREQUENCY_QUANTIZED"),
            Self::FRAME_DELTA => f.write_str("FRAME_DELTA"),
            other => write!(f, "0x{:04X}", other.0),
        }
    }
}

impl From<u16> for CodingId {
    fn from(value: u16) -> Self {
        Self::new(value)
    }
}

impl From<CodingId> for u16 {
    fn from(value: CodingId) -> Self {
        value.raw()
    }
}

mod buffer;
mod frame_delta;
mod frequency;
mod lz4;
mod pixel;
mod plugin;
mod rle;
pub use crate::media::coding::{CodingRecord, CodingTable, CodingTableError};
pub use frame_delta::{
    FrameDelta, FrameDeltaDecodePlan, FrameDeltaError, FrameDeltaKernel, ScalarFrameDelta,
};
pub use frequency::{Frequency, FrequencyDecodePlan, FrequencyError, FrequencyGeometry};
pub use lz4::{Lz4, Lz4DecodePlan, Lz4Encoder, Lz4Error};
pub use pixel::{Pixel, PixelDecodePlan, PixelError};
pub use plugin::{BuiltInCodecs, CodecUnitBudget, UnitCodec, UnitCodecError};
pub use rle::{Rle, RleDecodePlan, RleError};

#[cfg(test)]
mod id_tests {
    use super::CodingId;

    #[test]
    fn retains_unknown_values_and_band_classification() {
        assert_eq!(CodingId::RAW.raw(), 0);
        assert!(CodingId::RAW.is_standard());
        assert!(!CodingId::RAW.is_private());
        assert!(CodingId::new(0x00FF).is_standard());
        assert!(!CodingId::new(0x0100).is_standard());
        assert!(!CodingId::new(0x0100).is_private());
        assert!(!CodingId::new(0x7FFF).is_private());
        assert!(CodingId::new(0x8000).is_private());
        assert!(CodingId::new(0xbeef).is_private());
        assert_eq!(CodingId::new(0xbeef).raw(), 0xbeef);
    }
}
