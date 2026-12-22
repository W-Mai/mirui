use vstd::prelude::*;

#[verus_verify]
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CodingId(u16);

impl CodingId {
    pub const RLE: Self = Self(2);
}

#[path = "../../../src/coding/buffer.rs"]
pub(super) mod buffer;

#[path = "../../../src/coding/rle.rs"]
pub mod rle;
