#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// On-disk discriminants are byte-stable once shipped. Naming and byte-order
/// match `mirui::ColorFormat` so reader output is zero-copy on the mirui side.
/// Discriminants are partitioned by family: `byte >> 4` identifies the family
/// (1 = indexed, 2 = alpha-only, 3 = luma, 4 = RGB565, 5 = RGB888, 6 = 32-bit),
/// leaving the rest of each 16-byte run open for same-family extensions.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
#[allow(non_camel_case_types)]
pub enum ColorFormat {
    I1 = 0x10,
    I2 = 0x11,
    I4 = 0x12,
    I8 = 0x13,

    A1 = 0x20,
    A2 = 0x21,
    A4 = 0x22,
    A8 = 0x23,

    L8 = 0x30,

    RGB565 = 0x40,
    RGB565Swapped = 0x41,
    RGB565A8 = 0x42,

    RGB888 = 0x50,

    XRGB8888 = 0x60,
    RGBA8888 = 0x61,
    BGRA8888 = 0x62,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl ColorFormat {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match ret {
                    Some(fmt) => fmt as u8 == b,
                    None => true,
                },
    ))]
    pub const fn from_u8(b: u8) -> Option<Self> {
        Some(match b {
            0x10 => Self::I1,
            0x11 => Self::I2,
            0x12 => Self::I4,
            0x13 => Self::I8,
            0x20 => Self::A1,
            0x21 => Self::A2,
            0x22 => Self::A4,
            0x23 => Self::A8,
            0x30 => Self::L8,
            0x40 => Self::RGB565,
            0x41 => Self::RGB565Swapped,
            0x42 => Self::RGB565A8,
            0x50 => Self::RGB888,
            0x60 => Self::XRGB8888,
            0x61 => Self::RGBA8888,
            0x62 => Self::BGRA8888,
            _ => return None,
        })
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == self as u8,
    ))]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Width of an indexed pixel in bits. Other formats return `None`.
    pub const fn indexed_bit_depth(self) -> Option<u8> {
        if self.palette_entries().is_some() {
            Some(self.bits_per_pixel())
        } else {
            None
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match self {
                    Self::I1 => ret == Some(2u32),
                    Self::I2 => ret == Some(4u32),
                    Self::I4 => ret == Some(16u32),
                    Self::I8 => ret == Some(256u32),
                    _ => ret.is_none(),
                },
    ))]
    pub const fn palette_entries(self) -> Option<u32> {
        match self {
            Self::I1 => Some(2),
            Self::I2 => Some(4),
            Self::I4 => Some(16),
            Self::I8 => Some(256),
            _ => None,
        }
    }

    /// Number of bits used by one pixel in the main plane.
    ///
    /// Formats with an extra plane report only their main-plane depth.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == verus_proofs::spec_bpp(self)
                    && (ret == 1 || ret == 2 || ret == 4 || ret == 8 || ret == 16 || ret == 24 || ret == 32),
    ))]
    pub const fn bits_per_pixel(self) -> u8 {
        match self {
            Self::I1 | Self::A1 => 1,
            Self::I2 | Self::A2 => 2,
            Self::I4 | Self::A4 => 4,
            Self::I8 | Self::A8 | Self::L8 => 8,
            Self::RGB565 | Self::RGB565Swapped | Self::RGB565A8 => 16,
            Self::RGB888 => 24,
            Self::XRGB8888 | Self::RGBA8888 | Self::BGRA8888 => 32,
        }
    }

    /// Smallest valid main-plane stride for one row of `width` pixels.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match ret {
                    Some(bytes) => {
                        let bits = (width as int) * (verus_proofs::spec_bpp(self) as int);
                        (bytes as int) * 8 >= bits
                            && (width == 0 ==> bytes == 0)
                            && (width > 0 ==> bytes > 0 && ((bytes - 1) as int) * 8 < bits)
                    },
                    None => (width as int) * (verus_proofs::spec_bpp(self) as int) > (u32::MAX as int) * 8,
                },
    ))]
    pub const fn minimum_stride(self, width: u32) -> Option<u32> {
        minimum_stride_for_bits(width, self.bits_per_pixel())
    }

    /// FLAT extra bytes; RGB565A8 intentionally uses the v1 no-padding alpha
    /// plane, so `stride` is ignored.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match self {
                    Self::I1 => ret == Some(8u32),
                    Self::I2 => ret == Some(16u32),
                    Self::I4 => ret == Some(64u32),
                    Self::I8 => ret == Some(1024u32),
                    Self::RGB565A8 => match ret {
                        Some(n) => n as int == (width as int) * (height as int),
                        None => (width as int) * (height as int) > u32::MAX as int,
                    },
                    _ => ret == Some(0u32),
                },
    ))]
    pub const fn extra_size(self, width: u32, height: u32, _stride: u32) -> Option<u32> {
        if let Some(entries) = self.palette_entries() {
            return entries.checked_mul(4);
        }
        match self {
            Self::RGB565A8 => match width.checked_mul(height) {
                Some(n) => Some(n),
                None => None,
            },
            _ => Some(0),
        }
    }
}

#[cfg_attr(verus_keep_ghost, verifier::nonlinear)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(bytes) => {
                    (bytes as int) * 8 >= (width as int) * (bits_per_pixel as int)
                        && (width == 0 || bits_per_pixel == 0 ==> bytes == 0)
                        && (width > 0 && bits_per_pixel > 0
                            ==> bytes > 0
                                && ((bytes - 1) as int) * 8 < (width as int) * (bits_per_pixel as int))
                },
                None => (width as int) * (bits_per_pixel as int) > (u32::MAX as int) * 8,
            },
))]
pub(crate) const fn minimum_stride_for_bits(width: u32, bits_per_pixel: u8) -> Option<u32> {
    let bits = width as u64 * bits_per_pixel as u64;
    let bytes = bits.div_ceil(8);
    if bytes > u32::MAX as u64 {
        None
    } else {
        Some(bytes as u32)
    }
}

#[cfg(test)]
#[path = "../tests/unit/format.rs"]
mod tests;

#[cfg(kani)]
#[path = "../proofs/kani/format.rs"]
mod kani_proofs;

#[cfg(verus_keep_ghost)]
#[path = "../proofs/verus/format.rs"]
mod verus_proofs;
