extern crate alloc;

mod board;
#[cfg(feature = "persistence")]
mod persistence;
mod runtime;
mod shell;
mod stars;
mod style;

use crate::gallery::play::font::GameFontPlugin;
use crate::gallery::play::lumen::LumenModel;
use crate::prelude::*;

use self::board::{beam_damage, board_render, glass_render};
use self::runtime::{keyboard, lumen_tick_system};
use self::shell::build_widgets;
use self::stars::{puzzle_render, stars_render};
use crate::gallery::play::art::{
    Backdrop, PanelArt, Tiles, cap_render, emblem_render, panel_render,
};

pub const VIEWPORT: (u16, u16) = (480, 320);

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(PanelArt::open(include_bytes!("assets/play/sapphire.mirx")));
    app.with_widget(panel_render::view())
        .with_widget(puzzle_render::view());
    #[cfg(feature = "persistence")]
    persistence::install_persistence(app);
    app.add_resource(Backdrop::open(include_bytes!("assets/play/ice.mirx")));
    app.add_resource(Tiles::open(include_bytes!("assets/play/prisms.mirx"), 48));
    app.with_widget(glass_render::view())
        .with_widget(cap_render::view())
        .with_widget(emblem_render::view());
    app.with_widget(board_render::view())
        .with_widget(stars_render::view());
    let model = app.add_model(LumenModel::new()).finish();
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    app.add_system(lumen_tick_system::system(model.clone()));
    app.add_system(beam_damage::system());
    app.compose(parent, build_widgets(model));
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(480, 320);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/lumen_lab/tests.rs"]
mod tests;
