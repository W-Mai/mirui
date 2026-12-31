//! Runtime installation entry point for Material Studio.

use crate::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use crate::app::{App, AppLayer, RendererFactory};
use crate::ecs::Entity;
use crate::surface::Surface;
use crate::ui::widgets::TextDocument;

use super::composition::{overlay_layer, studio_view};
use super::preview::{badge_view, stage_view};
use super::state::MaterialStudioState;

/// Mount Material Studio into `app` under `parent`.
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    if app.factory.default_fonts().is_none() {
        app.add_plugin(crate::gallery::play::font::PlayFontPlugin);
    }
    app.with_widget(badge_view()).with_widget(stage_view());
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    let state = app.add_model(MaterialStudioState::default()).finish();
    let note_doc = app
        .add_model(TextDocument::indexed_from("Brushed Cobalt Glass"))
        .finish();

    app.compose(parent, studio_view(state.clone(), note_doc.clone()));

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, overlay_layer(state, note_doc));
}
