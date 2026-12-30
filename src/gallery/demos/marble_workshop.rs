//! Marble Workshop. Aim anywhere on the board and release to launch.
//! The bottom track catches each marble automatically. Arrow keys steer,
//! Space or Enter fires, and Esc opens the workshop or goes back.
extern crate alloc;

mod art;
mod buttons;
mod input;
mod layout;
mod motion;
mod pages;
mod parts;
#[cfg(feature = "persistence")]
mod persistence;
#[cfg(feature = "persistence")]
pub use persistence::CheckpointSummary;
mod scene;
mod words;

use crate::anim::MotionPolicy;
use crate::ecs::DeltaTimeMs;
use crate::gallery::play::marble_workshop::Workshop;
use crate::prelude::*;
use crate::render::font::{Font, FontManager, FontToken};
use crate::text::{TextLayoutCapacity, WorkspaceCapacity};

/// Initial gallery window. The game reads its actual space from the parent.
pub const VIEWPORT: (u16, u16) = (256, 256);
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(240, 240);

// Noto Sans SC (OFL, assets/licenses/Marble-NotoSansSC-OFL.txt).
#[compose]
fn register_labels() {
    res!(FontManager).with(|fonts| {
        let labels = Font::from_mirx_with(
            "Marble Workshop",
            12,
            include_bytes!("assets/marble_workshop/labels.mirx"),
            &mirx::reader::PayloadLimits::HOST,
        )
        .expect("Marble Workshop labels");
        fonts.add_static(FontToken::Default, labels.clone());
        fonts.add_static(FontToken::Heading, labels.clone());
        fonts.add_static(FontToken::Mono, labels);
    });
}

// During rotation the old and new English guide layouts can coexist for
// one frame. The chapter picker can likewise have two sets of 14 labels.
const TEXT_LAYOUT_CAPACITY: TextLayoutCapacity = TextLayoutCapacity {
    layout_slots: 28,
    measurements: 30,
    lines: 28,
    runs: 30,
    glyphs: 270,
    carets: 298,
    workspace: WorkspaceCapacity {
        runs: 12,
        glyphs: 36,
        scratch_glyphs: 36,
        lines: 8,
    },
};

#[system(order=Animation)]
fn workshop_system(model: model!(Workshop), delta: res!(DeltaTimeMs), policy: res!(MotionPolicy)) {
    model.advance_ms(delta.0, *policy == MotionPolicy::Reduced);
}

#[cfg(feature = "audio")]
pub fn audio_bank() -> &'static crate::audio::AudioBank {
    static BANK: crate::audio::AudioBank = crate::audio::AudioBank::new(&[]);
    &BANK
}

#[cfg(feature = "audio")]
fn sound(output: &crate::audio::AudioHandle, cue: &crate::gallery::play::marble_workshop::Cue) {
    use crate::audio::{AudioTone, Waveform::*};
    use crate::gallery::play::marble_workshop::Cue::*;
    let tone = match cue {
        Launch => AudioTone::new(49, Triangle, 80, 68),
        Hit => AudioTone::new(81, Sine, 38, 42),
        Crack => AudioTone::new(73, Noise, 59, 13),
        Break => AudioTone::new(88, Triangle, 92, 56),
        Spring => AudioTone::new(66, Triangle, 76, 47),
        Arc => AudioTone::new(91, Square, 68, 16),
        Catch => AudioTone::new(51, Noise, 29, 11),
        Ready => AudioTone::new(73, Sine, 59, 35),
        Clear => AudioTone::new(96, Sine, 208, 50),
        Fall => AudioTone::new(42, Triangle, 180, 48),
        Press => AudioTone::new(62, Sine, 35, 37),
    };
    let _ = output.tone(tone);
}

/// Mount in a filling parent. Resizing preserves the current board and
/// cancels any pending drag.
pub fn setup_app<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, parent: Entity) {
    #[cfg(feature = "persistence")]
    match crate::gallery::play::storage::gallery_storage("mirui_marble_workshop.bin") {
        Ok(storage) => return setup_app_with_storage(app, parent, storage),
        Err(error) => crate::warn!("Marble Workshop storage unavailable: {error}"),
    }
    mount(app, parent);
}

/// Supply the checkpoint store on a device with its own nonvolatile memory.
/// Saves are taken with the ball at rest and between chapters.
#[cfg(feature = "persistence")]
pub fn setup_app_with_storage<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    parent: Entity,
    storage: crate::core::storage::StorageHandle,
) {
    use crate::core::persistence::PersistencePlugin;
    app.add_plugin(PersistencePlugin::new(storage).codec(persistence::MarbleSave));
    mount(app, parent);
}

fn mount<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, parent: Entity) {
    app.require_text_layout_capacity(TEXT_LAYOUT_CAPACITY)
        .expect("Marble Workshop labels");
    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    app.prefer_text_raster_scratch(256, 8)
        .expect("Marble Workshop text scratch");
    app.compose(parent, register_labels());
    app.add_resource(art::Artwork::open());
    app.with_widgets([scene::paint_workshop::view(), buttons::skin::view()]);
    let size = app.backend.viewport().logical_size();
    let model = app.add_model(Workshop::new(size)).finish();
    app.add_system(workshop_system::system(model.clone()));
    app.add_system(motion::repaint::system());
    app.on_event(Key::EVENT, input::keyboard::callback(model.clone()));
    app.on_event(
        HostFocusChanged::EVENT,
        input::focus::callback(model.clone()),
    );
    app.on_event(
        HostVisibilityChanged::EVENT,
        input::visibility::callback(model.clone()),
    );
    #[cfg(feature = "audio")]
    if let Some(output) = app.audio().clone() {
        model
            .on_effect(move |cue| sound(&output, cue))
            .expect("Marble Workshop sound");
    }
    #[cfg(feature = "persistence")]
    if app.persistence_handle().is_some() {
        app.add_resource(persistence::Saved::default());
        app.add_system(persistence::flush::system(model.clone()));
    }
    app.compose(parent, pages::table(model));
}
#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/marble_workshop/mod.rs"]
mod tests;
