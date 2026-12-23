use vstd::prelude::*;

#[verus_verify]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CodingId(pub u16);

#[verus_verify]
impl CodingId {
    pub const RAW: Self = Self(0);
    pub const PIXEL: Self = Self(1);
    pub const RLE: Self = Self(2);
    pub const LZ4: Self = Self(3);
    pub const FREQUENCY_REVERSIBLE: Self = Self(4);
    pub const FREQUENCY_QUANTIZED: Self = Self(5);
    pub const FRAME_DELTA: Self = Self(6);

    #[verus_spec(ret => ensures ret == self.0)]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

#[path = "../../../src/coding/buffer.rs"]
pub(super) mod buffer;

#[path = "../../../src/coding/math.rs"]
pub(crate) mod math;

#[path = "../../../src/coding/rle.rs"]
pub mod rle;
