//! Interactive Material Studio showcasing `Disclosure`, `Select`, `NumberInput`,
//! inline & popover `ColorPicker`, right-click `ContextMenu`, `Tooltip`, draggable
//! `FloatingPanel`, modal `Dialog`, `SplitPane`, history-enabled `TextEditing`
//! (`Primary+Z` / `Primary+Shift+Z`), safe `View::with_intrinsic_size` custom leaf
//! widgets, and live `ThemeSource::system()` / Dark / Light switching.

extern crate alloc;

mod composition;
mod preview;
mod runtime;
mod state;

pub use runtime::setup_app;

/// Preferred desktop showcase viewport.
pub const VIEWPORT: (u16, u16) = (760, 480);

/// Supported responsive size bounds across narrow mobile and desktop viewports.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(320, 220);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/material_studio.rs"]
mod tests;
