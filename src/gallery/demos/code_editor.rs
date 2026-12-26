//! Virtualized 100,000-line Rust `CodeEditor` showcase backed by a zero-copy piece table and
//! embedded 1-bit MIRX pixel monospace fonts.

mod composition;
mod corpus;
mod font;
mod piece_table;
mod runtime;
mod script;
mod state;

pub use composition::{build_compact_widgets, build_widgets};
pub use corpus::{Corpus, INITIAL_LINE_COUNT, generate_corpus};
pub use font::mono_pixel_font;
pub use piece_table::PieceTableBackend;
pub use runtime::{install, install_compact, setup_app, setup_compact_app};
pub use script::{bell_curve_px, smootherstep_q16};
pub use state::{EditorHud, PhaseTone};

/// Preferred desktop showcase viewport.
pub const VIEWPORT: (u16, u16) = (640, 400);

/// Supported responsive size bounds for the desktop workbench.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(320, 220);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/code_editor/tests.rs"]
mod tests;
