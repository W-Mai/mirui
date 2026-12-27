//! Flagship cross-backend Ops Workbench Studio exercising `Spinner`, `Divider` (horizontal &
//! vertical), nested focusable `SplitPane`s (`RatioChanged`), `TreeProjection` + `TreeGuides` +
//! `TreeNavigation` (`nav_right` / `nav_left` + click & `ListActivated`), virtualized multi-select
//! `Table` (`ColumnWidth::{Fill, Percent, Px}`, `SortChanged`, `ListSelection::multi()`,
//! `Scrollbar::both()`), `Dimension::Em` proportional metrics, auto-growing `TextInput`
//! (`max_rows: 3`), anchored `Popover::at_entity` & `Popover::at_point`, `FocusScope::modal()`
//! command palette (`PickerFilter`), scoped `KeymapPlugin` (`KeyBinding::scoped`) + live
//! `HelpBar`, and `AppLayer::Top` `ToastQueue` notifications.

extern crate alloc;

mod composition;
mod data;
mod events;
mod runtime;
mod state;

pub use runtime::setup_app;
pub use state::session::WorkbenchSession;

/// Preferred desktop showcase viewport.
pub const VIEWPORT: (u16, u16) = (680, 440);

/// Supported responsive size bounds across mobile, compact desktop, widescreen, and TUI.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(320, 220);

#[cfg(test)]
use crate::app::RendererFactory;
#[cfg(test)]
use crate::app::plugins::KeymapState;
#[cfg(test)]
use crate::prelude::{AnchorTarget, ListKey, ListSelection, Popover, Spinner, Table, TableSort};
#[cfg(test)]
use crate::surface::Surface;
#[cfg(test)]
use crate::ui::widgets::TextEditing;
#[cfg(test)]
use data::SERVICE_COUNT;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/workbench.rs"]
mod tests;
