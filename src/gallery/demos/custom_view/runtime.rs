use crate::prelude::*;

use super::build_widgets;
use super::view::{corner_reticle_render, diamond_render};

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    #[cfg(feature = "std")]
    crate::gallery::showcase_theme::install_sample(app);
    app.with_widget(diamond_render::view())
        .with_widget(corner_reticle_render::view());
    app.compose(parent, build_widgets());
}
