mod composition;
mod geometry;
mod runtime;
mod stage;
mod state;
mod style;

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/curve_text/tests.rs"]
mod tests;

use crate::prelude::*;

pub const VIEWPORT: (u16, u16) = (960, 540);

pub fn install<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    crate::gallery::showcase_theme::install(app);
    crate::gallery::brand::install(app);
    app.with_widget(stage::curve_stage_background_render::view())
        .with_widget(stage::curve_paths_view());
    app.compose(
        parent,
        crate::gallery::demos::typography_lab::register_fonts(),
    );
    let model = app.add_model(state::CurveModel::default()).finish();
    let paths = geometry::register_paths(app.paths());
    app.add_resource(paths);
    app.add_system(runtime::curve_text_animation_system::system());
    app.compose(parent, composition::build_widgets(model, paths));
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.compose(parent, super::clock::ensure_clock());
    install(app, parent);
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::range(320, 320, 960, 540);
