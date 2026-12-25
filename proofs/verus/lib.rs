//! Verus verification crate root for pure `mirui` micro-kernels.
//!
//! Invoked directly by `verus --crate-type=lib --edition=2024 proofs/verus/lib.rs`
//! (via `cargo xtask verify verus`). Keeps `Cargo.toml` completely free of `vstd`
//! dependencies while verifying the exact production source files in place.
#![allow(unused)]

pub mod render {
    #[path = "../../../src/render/band.rs"]
    pub mod band;

    #[path = "../../../src/render/math.rs"]
    pub(crate) mod math;
}

pub mod types {
    #[path = "../../../src/types/physical_rect.rs"]
    pub mod physical_rect;
}

pub mod ui {
    pub mod dirty {
        #[path = "../../../../src/ui/dirty/math.rs"]
        pub(crate) mod math;
    }

    pub mod layout {
        #[path = "../../../../src/ui/layout/math.rs"]
        pub(crate) mod math;
    }
}
