//! Native `128×128` compact variant of the 100,000-line virtualized `CodeEditor` showcase.

pub use super::code_editor::{
    build_compact_widgets as build_widgets, install_compact as install,
    setup_compact_app as setup_app,
};

/// Native `128×128` embedded TFT logical viewport.
pub const VIEWPORT: (u16, u16) = (128, 128);

/// Fixed `128×128` logical canvas bounds for the compact Gallery entry.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(128, 128);
