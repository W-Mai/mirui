//! Flagship `no_std + alloc` TUI Code Studio demo (Helix / Neovim-inspired terminal IDE)
//! exercising `CodeEditor`, `SplitPane`, `TreeProjection` + `TreeGuides` + `TreeNavigation`,
//! in-place zero-shift Find bar, `TextInputCaret` Bar/Block switching, and `KeymapPlugin` +
//! `HelpBar` with zero steady-state animations (0 B quiet-frame ANSI diff).

extern crate alloc;

mod composition;
mod data;
mod events;
mod state;

use crate::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapTriggered,
};
use crate::app::{App, RendererFactory};
use crate::core::history::HistoryLimits;
use crate::ecs::Entity;
use crate::input::event::contract::Event;
use crate::input::event::input::PhysicalKey;
use crate::surface::Surface;
use crate::ui::widgets::TextDocument;

use data::{FILES, INITIAL_FILE};
use state::{PendingFocus, StudioState};

/// Preferred terminal showcase viewport (`100×30` cells).
pub const VIEWPORT: (u16, u16) = (100, 30);

/// Supported responsive terminal bounds (`80×24` compact to `160×48` widescreen).
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::range(80, 24, 160, 48);

/// Mount the interactive TUI Code Studio into `app` under `parent`.
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    if app.factory.default_fonts().is_none() {
        app.add_plugin(crate::gallery::play::font::PlayFontPlugin);
    }

    let initial_cols = i32::from(app.backend.display_info().width);
    let mut initial_doc = TextDocument::indexed_from(FILES[INITIAL_FILE].source);
    initial_doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    initial_doc.mark_saved();

    let source_doc = app.add_model(initial_doc).finish();
    let find_doc = app.add_model(TextDocument::new()).finish();
    let state = app.add_model(StudioState::new(initial_cols)).finish();

    app.add_resource(PendingFocus::default());
    app.add_system(events::apply_pending_focus::system());

    app.add_plugin(
        KeymapPlugin::new()
            .with_scope("editor")
            .bind(KeyBinding::scoped(
                "editor",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyF)),
                "studio.find",
                "Find",
            ))
            .bind(KeyBinding::scoped(
                "editor",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyS)),
                "studio.save",
                "Save",
            ))
            .bind(KeyBinding::scoped(
                "editor",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyB)),
                "studio.explorer",
                "Explorer",
            ))
            .bind(KeyBinding::scoped(
                "editor",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyW)),
                "studio.wrap",
                "Wrap",
            ))
            .bind(KeyBinding::scoped(
                "find",
                KeyChord::single(KeyStroke::key(PhysicalKey::Escape)),
                "find.close",
                "Close",
            ))
            .bind(KeyBinding::scoped(
                "find",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyF)),
                "studio.find",
                "Find",
            ))
            .bind(KeyBinding::scoped(
                "find",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyS)),
                "studio.save",
                "Save",
            ))
            .bind(KeyBinding::scoped(
                "find",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyB)),
                "studio.explorer",
                "Explorer",
            ))
            .bind(KeyBinding::scoped(
                "find",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyW)),
                "studio.wrap",
                "Wrap",
            )),
    );
    app.on_event(
        KeymapTriggered::EVENT,
        events::on_studio_keymap::callback(state.clone(), source_doc.clone()),
    );
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    app.compose(
        parent,
        composition::studio_view(state, source_doc, find_doc),
    );

    if let Some(code_entity) = app.find_by_id("tui_editor_code") {
        app.focus(code_entity);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/tui_editor.rs"]
mod tests;
