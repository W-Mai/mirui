extern crate alloc;

mod art;
mod audio;
mod board;
mod inspector;
mod motion;
#[cfg(feature = "persistence")]
mod persistence;
mod scenes;
mod settings;
mod shell;
mod style;

use crate::ecs::DeltaTimeMs;
use crate::gallery::play::font::GameFontPlugin;
use crate::gallery::play::marble::MarbleModel;
#[cfg(feature = "audio")]
use crate::gallery::play::marble::MarbleSound;
use crate::prelude::*;
use crate::text::{TextLayoutCapacity, WorkspaceCapacity};

pub const VIEWPORT: (u16, u16) = (480, 320);

const TEXT_LAYOUT_CAPACITY: TextLayoutCapacity = TextLayoutCapacity {
    layout_slots: 33,
    measurements: 33,
    lines: 32,
    runs: 32,
    glyphs: 384,
    carets: 448,
    workspace: WorkspaceCapacity {
        runs: 16,
        glyphs: 32,
        scratch_glyphs: 32,
        lines: 8,
    },
};

#[mirui_macros::system(order = Animation)]
fn marble_tick_system(model: model!(MarbleModel), delta: res!(DeltaTimeMs)) {
    model.advance_ms(delta.0);
}

#[cfg(feature = "audio")]
pub fn audio_bank() -> &'static crate::audio::AudioBank {
    audio::audio_bank()
}

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.require_text_layout_capacity(TEXT_LAYOUT_CAPACITY)
        .expect("register Marble text layout capacity");
    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    app.prefer_text_raster_scratch(256, 8)
        .expect("register Marble text raster extent");
    // Status lines use "·", which the builtin ASCII face lacks.
    app.add_plugin(GameFontPlugin);
    app.with_widget(board::board_render::view());
    app.with_widget(scenes::scene_board_render::view());
    app.with_widget(settings::settings_panel_render::view());
    app.with_widget(settings::ruler_render::view());
    #[cfg(feature = "persistence")]
    persistence::install_persistence(app);
    let model = app.add_model(MarbleModel::new()).finish();
    #[cfg(feature = "audio")]
    {
        let audio = app.audio();
        model
            .on_effect(move |sound: &MarbleSound| {
                if let Some(audio) = &audio {
                    audio::submit_sound(audio, sound);
                }
            })
            .expect("Marble sound consumer is registered once");
    }
    app.add_system(marble_tick_system::system(model.clone()));
    app.add_system(motion::marble_damage_system::system());
    #[cfg(feature = "audio")]
    {
        let audio = app.audio();
        app.compose(parent, shell::build_widgets(model.clone(), audio.clone()));
    }
    #[cfg(not(feature = "audio"))]
    app.compose(parent, shell::build_widgets(model.clone()));
    #[cfg(feature = "audio")]
    if let Some(audio) = app.audio() {
        let _ = audio.set_master_gain(107);
        let _ = audio.set_muted(true);
    }
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(480, 320);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/marble_play/tests.rs"]
mod tests;
