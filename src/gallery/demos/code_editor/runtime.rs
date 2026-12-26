//! Installation entry points for the responsive desktop and `128×128` compact `CodeEditor` demos.

use crate::app::AppLayer;
use crate::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use crate::core::history::HistoryLimits;
use crate::prelude::*;
use crate::ui::widgets::TextDocument;

use super::composition::{build_caret_popover, build_compact_widgets, build_widgets};
use super::font::{CodeEditorFontPlugin, MONO_PIXEL_GRID, mono_pixel_font};
use super::piece_table::{PieceTableBackend, default_base_source};
use super::script::{ShowcasePlayer, drive_showcase, initial_diagnostics};
use super::state::EditorHud;

fn default_autoplay() -> bool {
    #[cfg(feature = "std")]
    {
        std::env::var("MIRUI_SIM_OFF").ok().as_deref() != Some("1")
    }
    #[cfg(not(feature = "std"))]
    {
        true
    }
}

/// Install the responsive 100,000-line `CodeEditor` showcase into `app` under `parent`.
pub fn install<B, F>(app: &mut App<B, F>, parent: Entity, autoplay: bool)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    app.add_plugin(crate::gallery::play::font::PlayFontPlugin);
    app.add_plugin(CodeEditorFontPlugin::desktop_mono());
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    let base = default_base_source();
    let mut initial_doc = TextDocument::with_backend(PieceTableBackend::from_base(base.clone()));
    initial_doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    initial_doc.mark_saved();

    let doc = app.add_model(initial_doc).finish();
    let hud = app.add_model(EditorHud::new(autoplay)).finish();

    let line_height_px = mono_pixel_font()
        .metrics(MONO_PIXEL_GRID)
        .line_height
        .to_int()
        .max(1);
    let diagnostics = initial_diagnostics(&base);
    app.add_resource(ShowcasePlayer::new(base, line_height_px, true));
    app.add_system(drive_showcase::system(hud.clone(), doc.clone()));
    app.compose(parent, build_widgets(hud.clone(), doc.clone(), diagnostics));

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, build_caret_popover(hud, doc));
}

/// Install the `128×128` compact 100,000-line `CodeEditor` showcase into `app` under `parent`.
pub fn install_compact<B, F>(app: &mut App<B, F>, parent: Entity, autoplay: bool)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    app.add_plugin(CodeEditorFontPlugin::compact_all_roles());
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    let base = default_base_source();
    let mut initial_doc = TextDocument::with_backend(PieceTableBackend::from_base(base.clone()));
    initial_doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    initial_doc.mark_saved();

    let doc = app.add_model(initial_doc).finish();
    let hud = app.add_model(EditorHud::new(autoplay)).finish();

    let line_height_px = mono_pixel_font()
        .metrics(MONO_PIXEL_GRID)
        .line_height
        .to_int()
        .max(1);
    app.add_resource(ShowcasePlayer::new(base, line_height_px, false));
    app.add_system(drive_showcase::system(hud.clone(), doc.clone()));
    app.compose(parent, build_compact_widgets(hud, doc));
}

/// Gallery entry point for the responsive desktop `CodeEditor` showcase.
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.compose(parent, crate::gallery::demos::clock::ensure_clock());
    install(app, parent, default_autoplay());
}

/// Gallery entry point for the `128×128` compact `CodeEditor` showcase.
pub fn setup_compact_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.compose(parent, crate::gallery::demos::clock::ensure_clock());
    install_compact(app, parent, default_autoplay());
}
