//! Verus verification crate root for pure `mirx` micro-kernels across all 6 layers.
//!
//! Invoked directly by `verus --crate-type=lib --edition=2024 mirx/proofs/verus/lib.rs`
//! (via `cargo xtask verify verus`). This keeps `mirx/Cargo.toml` completely free of
//! `vstd` dependencies while verifying the exact production source files in place.
#![allow(unused)]

// Layer 1: Container & wire primitives
#[path = "../../src/alignment.rs"]
pub mod alignment;
pub use alignment::ByteAlignment;

#[path = "../../src/format.rs"]
pub mod format;

#[path = "../../src/wire.rs"]
pub mod wire;

#[path = "../../src/header.rs"]
pub mod header;

// Layer 2: Codecs (buffer, RLE, frequency, pixel, LZ4, frame-delta pure kernels)
pub mod coding;

// Layer 3: Media envelope & index pure kernels
pub mod media {
    use crate::coding::CodingId;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub struct CodingRecord<'a> {
        id: CodingId,
        revision: u16,
        params: &'a [u8],
    }

    impl<'a> CodingRecord<'a> {
        pub const fn new(id: CodingId, revision: u16, params: &'a [u8]) -> Self {
            Self {
                id,
                revision,
                params,
            }
        }

        pub const fn id(self) -> CodingId {
            self.id
        }

        pub const fn revision(self) -> u16 {
            self.revision
        }

        pub const fn params(self) -> &'a [u8] {
            self.params
        }
    }

    #[path = "../../../src/media/math.rs"]
    pub(crate) mod math;
}

// Layer 4: Image layout, grid & memory plan pure kernels
pub mod image {
    #[path = "../../../src/image/math.rs"]
    pub(crate) mod math;
}

// Layer 5: Font representation validation & deterministic selection
pub mod font {
    #[path = "../../../src/font/representation.rs"]
    pub mod representation;
}

// Layer 6: Frames selection/timing/keyframes & Scene tangent validation
pub mod frames {
    #[path = "../../../src/payload/frames/math.rs"]
    pub(crate) mod math;

    #[path = "../../../src/payload/frames/selection.rs"]
    pub mod selection;
}

pub mod scene {
    #[path = "../../../src/scene/math.rs"]
    pub(crate) mod math;
}
