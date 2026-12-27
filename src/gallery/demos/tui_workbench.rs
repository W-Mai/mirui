//! Interactive cell-native TUI Workbench: Real-Time Charts, Code & LSP Viewer, and Task/Log
//! Console.
//!
//! Exercises `mirui`'s full high-level widget and reactive stack on both native terminals
//! (`CrosstermSurface`) and the Web Gallery's in-browser `xterm.js` emulator (`MemoryTuiSurface`):
//! - Multi-tab navigation (`TabBar` + animated indicator + `TabContent` + keys `1`/`2`/`3` & `g 1/2/3`)
//! - Real-time animated `Canvas` charts (`view_box` isotropic across HalfBlock & Braille):
//!   multi-series scrolling waveform + interactive threshold, dual circular `arc` donut gauges,
//!   and 8-bin latency histogram
//! - `CodeEditor` with live Rust mini-analyzer (symbols, diagnostics, diff gutter bars,
//!   caret-anchored autocomplete & hover `Popover`) + `TreeGuides` file explorer
//! - Interactive `SplitPane`, sortable `Table`, reactive checklist, scrollable live event log,
//!   CJK/Emoji `TextInput`, and `AppLayer::Top` `FocusScope::modal()` Command Palette.

extern crate alloc;

mod analyzer;
mod charts;
mod completion;
mod data;
mod events;
mod state;
mod views;

use crate::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapTriggered,
};
use crate::app::{App, AppLayer, RendererFactory};
use crate::ecs::Entity;
use crate::input::event::contract::Event;
use crate::input::event::input::{Key, PhysicalKey};
use crate::surface::Surface;
use crate::ui::widgets::TextDocument;

use charts::{paint_charts, tick_telemetry};
use data::SAMPLE_RUST_SOURCE;
use events::{global_shortcuts, on_keymap_action};
use state::WorkbenchState;
use views::{command_palette_overlay, workbench_main};

/// Preferred terminal grid `(cols, rows)` for the Gallery TUI emulator.
pub const VIEWPORT: (u16, u16) = (100, 30);

/// Supported terminal grid bounds `(cols, rows)`.
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::range(80, 24, 160, 48);

/// Mount the interactive TUI Workbench with default tab (`0`) and target frame rate (`60`).
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    setup_app_with_options(app, parent, 0, 60);
}

/// Mount the interactive TUI Workbench with an explicit starting tab (`0..=2`) and target FPS.
pub fn setup_app_with_options<B, F>(
    app: &mut App<B, F>,
    parent: Entity,
    initial_tab: u8,
    target_fps: u32,
) where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    app.compose(parent, crate::gallery::demos::clock::ensure_clock());

    let state = app
        .add_model(WorkbenchState::new(initial_tab, target_fps))
        .finish();
    let mut raw_source = TextDocument::indexed_from(SAMPLE_RUST_SOURCE);
    raw_source.enable_history(crate::core::history::HistoryLimits::EDITOR_DEFAULT);
    raw_source.mark_saved();
    let source_doc = app.add_model(raw_source).finish();
    let code_doc = app.add_model(TextDocument::new()).finish();
    let task_doc = app.add_model(TextDocument::new()).finish();

    app.add_system(tick_telemetry::system(state.clone()));
    app.add_system(paint_charts::system(state.clone()));

    app.add_plugin(
        KeymapPlugin::new()
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit1),
                ),
                "tab.telemetry",
                "Tab1",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit2),
                ),
                "tab.code",
                "Tab2",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit3),
                ),
                "tab.tasks",
                "Tab3",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyP),
                ),
                "modal.palette",
                "Cmd",
            )),
    );
    app.on_event(Key::EVENT, global_shortcuts::callback(state.clone()));
    app.on_event(
        KeymapTriggered::EVENT,
        on_keymap_action::callback(state.clone()),
    );
    app.add_plugin(
        KeyboardFocusPlugin::new()
            .with_arrows(ArrowFocus::Fallback)
            .with_escape_blur(true),
    );

    app.compose(
        parent,
        workbench_main(state.clone(), source_doc.clone(), code_doc, task_doc),
    );

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, command_palette_overlay(state, source_doc));
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/tui_workbench.rs"]
mod tests;
