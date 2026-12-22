#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Power-of-two byte alignment used by memory and storage contracts.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ByteAlignment(u32);

impl ByteAlignment {
    pub const ONE: Self = Self(1);
    pub const B1: Self = Self(1);
    pub const B4: Self = Self(4);
    pub const B8: Self = Self(8);
    pub const B16: Self = Self(16);
    pub const B32: Self = Self(32);
    pub const B64: Self = Self(64);
    pub const B128: Self = Self(128);
    pub const B256: Self = Self(256);
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl ByteAlignment {
    /// Creates a validated byte alignment.
    ///
    /// MIRX stores alignments as a base-two exponent, so the largest
    /// representable alignment is 2^31 bytes.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                match ret {
                    Ok(a) => bytes != 0 && verus_proofs::is_pow2_u32(bytes) && verus_proofs::spec_bytes(a) == bytes,
                    Err(InvalidByteAlignment::Zero) => bytes == 0,
                    Err(InvalidByteAlignment::NotPowerOfTwo { bytes: b }) => {
                        b == bytes && bytes != 0 && !verus_proofs::is_pow2_u32(bytes)
                    },
                },
    ))]
    pub const fn new(bytes: u32) -> Result<Self, InvalidByteAlignment> {
        if bytes == 0 {
            return Err(InvalidByteAlignment::Zero);
        }
        if !bytes.is_power_of_two() {
            return Err(InvalidByteAlignment::NotPowerOfTwo { bytes });
        }
        Ok(Self(bytes))
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == verus_proofs::spec_bytes(self),
    ))]
    pub const fn get(self) -> u32 {
        self.0
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                verus_proofs::spec_bytes(ret) >= verus_proofs::spec_bytes(self)
                    && verus_proofs::spec_bytes(ret) >= verus_proofs::spec_bytes(other)
                    && (verus_proofs::spec_bytes(ret) == verus_proofs::spec_bytes(self)
                        || verus_proofs::spec_bytes(ret) == verus_proofs::spec_bytes(other)),
    ))]
    pub const fn max(self, other: Self) -> Self {
        if self.0 >= other.0 { self } else { other }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                verus_proofs::is_pow2_u32(verus_proofs::spec_bytes(self)),
            ensures
                ret < 32 && (1u32 << (ret as u32)) == verus_proofs::spec_bytes(self),
    ))]
    pub const fn log2(self) -> u8 {
        #[cfg(verus_keep_ghost)]
        proof! {
            verus_proofs::lemma_pow2_trailing_zeros(self.0);
        }
        self.0.trailing_zeros() as u8
    }
}

impl Default for ByteAlignment {
    fn default() -> Self {
        Self::ONE
    }
}

impl TryFrom<u32> for ByteAlignment {
    type Error = InvalidByteAlignment;

    fn try_from(bytes: u32) -> Result<Self, Self::Error> {
        Self::new(bytes)
    }
}

impl From<ByteAlignment> for u32 {
    fn from(alignment: ByteAlignment) -> Self {
        alignment.get()
    }
}

impl PartialEq<u32> for ByteAlignment {
    fn eq(&self, other: &u32) -> bool {
        self.0 == *other
    }
}

impl PartialEq<ByteAlignment> for u32 {
    fn eq(&self, other: &ByteAlignment) -> bool {
        *self == other.0
    }
}

impl core::fmt::Display for ByteAlignment {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Reason a byte alignment cannot be represented by MIRX.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum InvalidByteAlignment {
    Zero,
    NotPowerOfTwo { bytes: u32 },
}

impl core::fmt::Display for InvalidByteAlignment {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Zero => f.write_str("byte alignment must be nonzero"),
            Self::NotPowerOfTwo { bytes } => {
                write!(f, "byte alignment {bytes} is not a power of two")
            }
        }
    }
}

impl core::error::Error for InvalidByteAlignment {}

#[cfg(test)]
#[path = "../tests/unit/alignment.rs"]
mod tests;

#[cfg(kani)]
#[path = "../proofs/kani/alignment.rs"]
mod kani_proofs;

#[cfg(verus_keep_ghost)]
#[path = "../proofs/verus/alignment.rs"]
mod verus_proofs;
