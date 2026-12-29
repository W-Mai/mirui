pub(crate) mod bank;
pub(crate) mod bus;
pub(crate) mod clip;
pub(crate) mod handle;
mod mixer;
pub(crate) mod perceptual;
mod sink;
pub(crate) mod spectrum;
pub(crate) mod state;

#[cfg(all(feature = "cpal-audio", not(target_arch = "wasm32")))]
mod cpal;
#[cfg(all(feature = "sdl-audio", not(target_arch = "wasm32")))]
mod sdl;
#[cfg(all(feature = "web-audio", target_arch = "wasm32"))]
mod web;

pub use bank::{AudioBank, AudioCue, AudioTone, CueId, NoteEvent, Score, Waveform};
pub use bus::{
    AudioBus, AudioCommand, AudioOutputState, DEFAULT_VOICE_PRIORITY, DuckConfig, MIX_BUS_COUNT,
    MixBus,
};
pub use clip::{AudioClip, ClipBytes, ClipId, MAX_AUDIO_CLIPS};
pub use handle::AudioHandle;
pub(crate) use handle::SharedAudioCore;
pub use mixer::{AudioMixer, MixerError};
pub use perceptual::{perceptual_volume_db_half, perceptual_volume_gain};
pub use sink::{AudioSink, SilentAudioSink};
pub use spectrum::{AudioSpectrum, AudioSpectrumSignal, SPECTRUM_BANDS, SpectrumBridge};
pub use state::{AudioState, AudioStateSignal};

#[cfg(all(feature = "cpal-audio", not(target_arch = "wasm32")))]
pub use cpal::CpalAudioSink;
#[cfg(all(feature = "sdl-audio", not(target_arch = "wasm32")))]
pub use sdl::SdlAudioSink;
#[cfg(all(feature = "web-audio", target_arch = "wasm32"))]
pub use web::WebAudioSink;
