//! Cell-native TUI view of the flagship cross-backend Ops Workbench Studio.
//!
//! Shares 100% of its `ui!` composition, reactive models, tree projection, virtualized table,
//! split panes, popovers, command palette, scoped keymaps, and toast queue with the desktop GUI
//! [`super::workbench`] demo, proving one codebase runs identically on pixels and terminal cells.

pub use super::workbench::setup_app;

/// Preferred terminal grid `(cols, rows)` for the Gallery TUI emulator.
pub const VIEWPORT: (u16, u16) = (100, 30);

/// Supported terminal grid bounds `(cols, rows)`.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::range(80, 24, 160, 48);
