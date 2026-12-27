//! Interactive cell-native TUI Agent CLI demo (`no_std + alloc`).
//!
//! Exercises `mirui`'s high-level declarative widget and reactive stack on terminal cell
//! grids (`1x1` cells across `MemoryTuiSurface` and `CrosstermSurface`):
//! - Fixed 1-row top status strip with active-only Braille `Spinner`, repo identity,
//!   clickable model switcher (`mirui-coder` / `sonnet-4` / `local-q4`), and token readout
//! - Scrollable bounded transcript (`Scroll` + `Scrollbar::vertical()`) with collapsible
//!   `Read`, `Edit` (unified diff), `Test`, `Plan`, and `Bench` tool-call cards
//! - Deterministic `DeltaTimeMs`-driven streaming engine (`#[crate::system(order = Animation)]`)
//!   that settles cleanly to `0 B` ANSI diff frames when idle
//! - `AppLayer::Top` composer-anchored slash-command `Popover::at_entity` (`Placement::TopStart`)
//!   with fuzzy filtering, `↑`/`↓` navigation, `Tab` completion, `Enter` execution, and `Esc` dismiss
//! - Auto-growing `TextInput` (`lines: 1`, `max_rows: 4`), quick-command strip, and scoped
//!   `KeymapPlugin` + `HelpBar` footer with zero layout shift.

extern crate alloc;

mod composition;
mod data;
mod events;
mod state;

use crate::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapTriggered,
};
use crate::app::{App, AppLayer, RendererFactory};
use crate::ecs::Entity;
use crate::input::event::contract::Event;
use crate::input::event::input::PhysicalKey;
use crate::surface::Surface;
use crate::ui::widgets::TextDocument;

use composition::{agent_view, slash_overlay_layer};
use events::{on_agent_keymap, tick_agent_stream};
use state::AgentState;

/// Preferred terminal grid `(cols, rows)` for the Gallery TUI emulator.
pub const VIEWPORT: (u16, u16) = (100, 30);

/// Supported terminal grid bounds `(cols, rows)`.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::range(80, 24, 160, 48);

/// Mount the interactive TUI Agent CLI demo into `app` under `parent`.
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    app.compose(parent, crate::gallery::demos::clock::ensure_clock());

    let state = app.add_model(AgentState::new()).finish();
    let composer_doc = app.add_model(TextDocument::new()).finish();

    app.add_system(tick_agent_stream::system(state.clone()));

    app.add_plugin(
        KeymapPlugin::new()
            .bind(KeyBinding::global(
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyM)),
                "agent.model",
                "Model",
            ))
            .bind(KeyBinding::global(
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyL)),
                "agent.clear",
                "Clear",
            ))
            .bind(KeyBinding::global(
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyP)),
                "agent.plan",
                "Plan",
            ))
            .bind(KeyBinding::global(
                KeyChord::single(KeyStroke::char('/')),
                "agent.slash",
                "Cmds",
            ))
            .bind(KeyBinding::global(
                KeyChord::single(KeyStroke::key(PhysicalKey::Enter)),
                "agent.send",
                "Send",
            )),
    );
    app.on_event(
        KeymapTriggered::EVENT,
        on_agent_keymap::callback(state.clone(), composer_doc.clone()),
    );
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    app.compose(parent, agent_view(state.clone(), composer_doc));

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, slash_overlay_layer(state));
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/tui_agent.rs"]
mod tests;
