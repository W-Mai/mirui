//! Verus verification crate root for pure `mirx` micro-kernels.
//!
//! Invoked directly by `verus --crate-type=lib --edition=2024 mirx/proofs/verus/lib.rs`
//! (via `cargo xtask verify verus`). This keeps `mirx/Cargo.toml` completely free of
//! `vstd` dependencies while verifying the exact production source files in place.
#![allow(unused)]

#[path = "../../src/alignment.rs"]
pub mod alignment;

#[path = "../../src/format.rs"]
pub mod format;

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
}

pub mod coding;
