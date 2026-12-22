//! Verus verification crate root for pure `mirui` micro-kernels.
//!
//! Invoked directly by `verus --crate-type=lib --edition=2024 proofs/verus/lib.rs`
//! (via `cargo xtask verify verus`). Keeps `Cargo.toml` completely free of `vstd`
//! dependencies while verifying the exact production source files in place.
#![allow(unused)]

pub mod ui {
    pub mod layout {
        #[path = "../../../../src/ui/layout/math.rs"]
        pub(crate) mod math;
    }
}
