//! Runtime installation entry point for the Ops Workbench Studio demo.

use crate::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapTriggered,
};
use crate::app::{App, AppLayer, RendererFactory};
use crate::ecs::Entity;
use crate::input::event::contract::Event;
use crate::input::event::input::PhysicalKey;
use crate::prelude::FontToken;
use crate::surface::Surface;
use crate::ui::widgets::TextDocument;

use super::composition::{overlay_layer, workbench_view};
use super::events::{on_workbench_keymap, tick_workbench};
use super::state::session::{WorkbenchSession, sync_workbench};
use super::state::{WorkbenchClock, WorkbenchDemoState};

/// Mount the flagship cross-backend Ops Workbench Studio into `app` under `parent`.
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    install(app, parent, None);
}

impl WorkbenchSession {
    /// Mount another native view of this session. Each app registers its own models and input state.
    pub fn setup_app<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        parent: Entity,
    ) {
        install(app, parent, Some(self));
    }
}

fn install<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    parent: Entity,
    session: Option<&WorkbenchSession>,
) {
    crate::gallery::showcase_theme::install(app);
    let tui_fonts = app.factory.default_fonts();
    let cell_native = tui_fonts
        .as_ref()
        .is_some_and(|fm| fm.resolve(FontToken::Default.cache_key()).get().size <= 1);
    if tui_fonts.is_none() {
        app.add_plugin(crate::gallery::play::font::PlayFontPlugin);
    }
    if !cell_native {
        crate::gallery::brand::install(app);
    }
    app.compose(parent, crate::gallery::demos::clock::ensure_clock());

    let state = app.add_model(WorkbenchDemoState::new(0)).finish();
    let note_doc = app.add_model(TextDocument::new()).finish();
    let palette_doc = app.add_model(TextDocument::new()).finish();

    app.add_resource(WorkbenchClock::default());
    if let Some(session) = session {
        app.add_resource(session.view());
        app.add_system(sync_workbench::system(state.clone(), note_doc.clone()));
    } else {
        app.add_system(tick_workbench::system(state.clone()));
    }

    app.add_plugin(
        KeymapPlugin::new()
            .with_scope("workbench")
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::single(KeyStroke::ctrl(PhysicalKey::KeyK)),
                "workbench.palette",
                "Palette",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyP),
                ),
                "workbench.palette",
                "Palette",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyS),
                ),
                "workbench.stream",
                "Stream",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyT),
                ),
                "workbench.toast",
                "Toast",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyF),
                ),
                "workbench.filter",
                "Filter",
            ))
            .bind(KeyBinding::scoped(
                "workbench",
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyC),
                ),
                "workbench.ctx",
                "Actions",
            ))
            .bind(KeyBinding::scoped(
                "palette",
                KeyChord::single(KeyStroke::key(PhysicalKey::Escape)),
                "palette.close",
                "Close",
            ))
            .bind(KeyBinding::scoped(
                "palette",
                KeyChord::single(KeyStroke::key(PhysicalKey::Enter)),
                "palette.run",
                "Run",
            )),
    );
    app.on_event(
        KeymapTriggered::EVENT,
        on_workbench_keymap::callback(state.clone()),
    );
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    app.compose(parent, workbench_view(state.clone(), note_doc, cell_native));

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, overlay_layer(state, palette_doc, cell_native));
}
