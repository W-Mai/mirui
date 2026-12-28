extern crate alloc;

mod art;
mod audio;
mod board;
mod inspector;
mod layout;
mod motion;
mod painter;
#[cfg(feature = "persistence")]
mod persistence;
mod scenes;
mod settings;
mod shell;
mod style;

use crate::ecs::DeltaTimeMs;
use crate::gallery::play::marble::MarbleModel;
#[cfg(feature = "audio")]
use crate::gallery::play::marble::MarbleSound;
use crate::prelude::*;
use crate::render::font::{Font, FontManager, FontToken};
use crate::text::{TextLayoutCapacity, WorkspaceCapacity};

// Noto Sans SC (OFL, assets/licenses/Marble-NotoSansSC-OFL.txt).
// The three coverage strikes share a glyph map. No font rasterization or
// outline data is needed on the device.
#[compose]
fn register_labels() {
    res!(FontManager).with(|fonts| {
        let labels = Font::from_mirx_with(
            "Marble Play",
            12,
            include_bytes!("assets/marble_play/labels.mirx"),
            &mirx::reader::PayloadLimits::HOST,
        )
        .expect("Marble Play labels");
        fonts.add_static(FontToken::Default, labels.clone());
        fonts.add_static(FontToken::Heading, labels.clone());
        fonts.add_static(FontToken::Mono, labels);
    });
}

pub const VIEWPORT: (u16, u16) = (480, 320);

// During reflow the cache can hold two sets of scene captions or
// inspector controls for one frame. All labels stay on a single line.
const TEXT_LAYOUT_CAPACITY: TextLayoutCapacity = TextLayoutCapacity {
    layout_slots: 42,
    measurements: 42,
    lines: 42,
    runs: 46,
    glyphs: 328,
    carets: 376,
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

/// Mount the game in a filling parent. The initial size comes from the
/// surface's logical viewport. Changes to the parent resize the same game.
/// Touch layouts support sizes from 240 × 240 through 480 × 480.
/// Feed pointer events in the same logical coordinates as the surface.
/// Rotating the screen keeps the game in progress and cancels an active drag.
///
/// A fixed-size panel can use the basic software rasterizer and a caller-owned
/// strip. At 240 pixels wide, 16 rows of RGB565 take 7,680 bytes. Send each
/// updated rectangle to its own position on the display.
///
/// ```
/// use mirui::gallery::demos::marble_play;
/// use mirui::prelude::*;
/// use mirui::render::texture::ColorFormat;
/// use mirui::surface::band::BandSurface;
///
/// # fn mount(strip: &mut [u8], flush: fn(&[u8], PhysicalRect)) {
/// let surface = BandSurface::single(strip, 240, 320, ColorFormat::RGB565Swapped, flush)
///     .build()
///     .unwrap();
/// let mut app = App::builder(surface)
///     .manual_clock()
///     .rasterizer(SwRasterizer::BASIC)
///     .build();
/// let root = app.spawn_root().id();
/// marble_play::setup_app(&mut app, root);
///
/// // Each frame, pass touch events to app.send_input and advance by elapsed time.
/// app.advance_clock_ns(16_000_000).try_step().unwrap();
/// # }
/// # mount(&mut [0; 240 * 16 * 2], |_, _| {});
/// ```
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
    app.compose(parent, register_labels());
    app.add_resource(art::Artwork::load());
    app.with_widget(art::finish_render::view());
    app.with_widget(art::sky_render::view());
    app.with_widget(shell::meter_render::view());
    app.with_widget(board::board_render::view());
    app.with_widget(scenes::scene_board_render::view());
    app.with_widget(settings::settings_panel_render::view());
    app.with_widget(settings::ruler_render::view());
    #[cfg(feature = "persistence")]
    persistence::install_persistence(app);
    let size = app.backend.viewport().logical_size();
    let mut game = MarbleModel::new();
    game.resize(size, layout::layout(size).field());
    let model = app.add_model(game).finish();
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

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::range(240, 240, 480, 480);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/marble_play/tests.rs"]
mod tests;
