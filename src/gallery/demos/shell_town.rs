//! A hermit crab builds a chain of ports. Drag to move, release to block
//! and flick after a catch to send the attack back. Tap to walk to a point.
//! Arrows or WASD steer, Enter confirms and Esc goes back. E opens the
//! workshop or cargo hold. Space opens gear selection when the tide is ready.
//! Press P at launch, in port or while paused to visit the pier. H gives
//! a hint at the pier and R cycles the order before leaving shore.
extern crate alloc;

mod angling;
mod art;
mod battle;
mod captions;
mod controls;
mod crab;
mod finish;
mod fittings;
mod input;
mod lantern;
mod layers;
mod layout;
mod motion;
mod pages;
#[cfg(feature = "persistence")]
mod persistence;
mod postcard;
mod quay;
mod tactics;
mod tray;
#[cfg(feature = "persistence")]
pub use persistence::CheckpointSummary;
mod scene;
mod shoreline;
mod surf;
mod words;

use crate::ecs::DeltaTimeMs;
use crate::gallery::play::shell_town::Town;
use crate::prelude::*;
use crate::render::font::{Font, FontManager, FontToken};
use crate::text::{TextLayoutCapacity, WorkspaceCapacity};

/// Initial gallery window. The game reads its actual space from the parent.
pub const VIEWPORT: (u16, u16) = (320, 320);
pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(240, 240);

// Noto Sans SC (OFL, assets/licenses/Marble-NotoSansSC-OFL.txt).
#[compose]
fn register_labels() {
    res!(FontManager).with(|fonts| {
        let labels = Font::from_mirx_with(
            "Shell Town",
            12,
            include_bytes!("assets/shell_town/labels.mirx"),
            &mirx::reader::PayloadLimits::HOST,
        )
        .expect("Shell Town labels");
        fonts.add_static(FontToken::Default, labels.clone());
        fonts.add_static(FontToken::Heading, labels.clone());
        fonts.add_static(FontToken::Mono, labels);
    });
}

const TEXT_LAYOUT_CAPACITY: TextLayoutCapacity = TextLayoutCapacity {
    layout_slots: 26,
    measurements: 30,
    lines: 26,
    runs: 28,
    glyphs: 248,
    carets: 272,
    workspace: WorkspaceCapacity {
        runs: 12,
        glyphs: 32,
        scratch_glyphs: 32,
        lines: 8,
    },
};

#[system(order=Animation)]
fn tide_system(model: model!(Town), delta: res!(DeltaTimeMs)) {
    model.advance_ms(delta.0);
}

#[cfg(feature = "audio")]
pub fn audio_bank() -> &'static crate::audio::AudioBank {
    static BANK: crate::audio::AudioBank = crate::audio::AudioBank::new(&[]);
    &BANK
}

#[cfg(feature = "audio")]
fn sound(output: &crate::audio::AudioHandle, cue: &crate::gallery::play::shell_town::Cue) {
    use crate::audio::{AudioTone, Waveform::*};
    use crate::gallery::play::shell_town::Cue::*;
    let tone = match cue {
        Pick => AudioTone::new(82, Sine, 84, 48),
        Rig => AudioTone::new(67, Triangle, 105, 56),
        Brace => AudioTone::new(90, Sine, 154, 52),
        Wave => AudioTone::new(41, Noise, 159, 12),
        Knock => AudioTone::new(42, Triangle, 68, 64),
        Star => AudioTone::new(86, Sine, 220, 48),
        Splash => AudioTone::new(58, Noise, 64, 9),
        Sail => AudioTone::new(77, Triangle, 86, 37),
        Slide => AudioTone::new(64, Noise, 40, 8),
        Pop => AudioTone::new(73, Triangle, 87, 46),
        Chain => AudioTone::new(92, Sine, 122, 47),
        Turn => AudioTone::new(67, Square, 23, 12),
        Bite => AudioTone::new(94, Sine, 118, 37),
    };
    let _ = output.tone(tone);
}

/// Mount in a filling parent. A change to the logical viewport reflows the
/// same expedition. A drag in progress ends without triggering a block.
pub fn setup_app<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, parent: Entity) {
    #[cfg(feature = "persistence")]
    match crate::gallery::play::storage::gallery_storage("mirui_shell_town.bin") {
        Ok(storage) => return setup_app_with_storage(app, parent, storage),
        Err(error) => crate::warn!("Shell Town storage unavailable: {error}"),
    }
    mount(app, parent);
}

/// Supply the checkpoint store on a device with its own nonvolatile memory.
/// Saving a tide records its starting state. Port purchases commit separately.
#[cfg(feature = "persistence")]
pub fn setup_app_with_storage<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    parent: Entity,
    storage: crate::core::storage::StorageHandle,
) {
    use crate::core::persistence::PersistencePlugin;
    app.add_plugin(PersistencePlugin::new(storage).codec(persistence::PortLedger));
    mount(app, parent);
}

fn mount<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, parent: Entity) {
    app.require_text_layout_capacity(TEXT_LAYOUT_CAPACITY)
        .expect("Shell Town labels");
    #[cfg(all(target_arch = "wasm32", feature = "web-canvas"))]
    app.prefer_text_raster_scratch(256, 8)
        .expect("Shell Town text scratch");
    app.compose(parent, register_labels());
    app.add_resource(art::Artwork::open());
    app.with_widgets([scene::scene_render::view(), finish::finish_render::view()]);
    let size = app.backend.viewport().logical_size();
    let model = app.add_model(Town::new(size)).finish();
    app.add_system(tide_system::system(model.clone()));
    app.add_system(motion::repaint_sea::system());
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
            .expect("Shell Town sound");
    }
    #[cfg(feature = "persistence")]
    if app.persistence_handle().is_some() {
        app.add_resource(persistence::Saved::default());
        app.add_system(persistence::flush::system(model.clone()));
    }
    app.compose(parent, pages::shell(model));
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/shell_town/mod.rs"]
mod tests;
