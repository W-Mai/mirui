use super::cards::{
    compose_collection_card, compose_flex_card, compose_header, compose_overlay_card,
    compose_surface_card,
};
use super::style::BACKGROUND;
use crate::prelude::*;

#[compose]
pub fn build_widgets() {
    //~focus-start
    ui! {
        Scroll (
            id: "layout_lab_shell",
            clip_children: true,
            bg_color: BACKGROUND
        ) {
            Column (
                id: "layout_lab_document",
                frame: (100.pct(), Dimension::Content),
                min_height: 100.pct(),
                padding: 18,
                gap: 12
            ) {
                compose_header ()
                Grid (
                    id: "layout_lab_grid",
                    frame: (100.pct(), Dimension::Content),
                    columns: Track::adaptive(330),
                    gap: 12
                ) {
                    compose_flex_card ()
                    compose_surface_card ()
                    compose_overlay_card ()
                    compose_collection_card ()
                }
            }
        }
    };
    //~focus-end
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    app.add_plugin(crate::gallery::play::font::PlayFontPlugin);
    crate::gallery::brand::install(app);
    app.add_plugin(crate::app::plugins::ImageResourcesPlugin::default());
    app.compose(parent, build_widgets());
}
