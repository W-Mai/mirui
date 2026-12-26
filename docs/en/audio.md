# Audio and integer PCM mixing {#audio}

The optional `audio` feature provides fixed-capacity command dispatch, static chiptune scores, parameterized tones, and an integer-only PCM synthesizer (`AudioMixer<V>`) with no floating-point math and no runtime heap allocations. Platform sinks cover cross-platform native audio via `cpal` (`cpal-audio` / `CpalAudioSink` — CoreAudio, WASAPI, ALSA/JACK, AAudio), desktop SDL2 (`sdl-audio`), WebAssembly Web Audio (`web-audio`), and caller-owned embedded DAC/I2S buffers via the `AudioSink` trait.

<MiruiSnippet recipe="audio-synth" label="AudioPlugin & Web Audio Synth" file="recipes.rs" height="210px">

<template #exercise>

Tap `Chime`, `Pulse`, `Cadence`, or `Tone` to enqueue static `AudioBank` cues and one-shot `AudioTone` commands into `AudioMixer` (rendered through Web Audio in the browser), then toggle `Mute` or cycle `Gain` to observe live `AudioStateSignal` updates.

</template>

</MiruiSnippet>

<ArchFlow kind="audio-pipeline" />

## Defining a static `AudioBank` {#audio-bank}

Declare cues and scores in `static` data so audio registration requires zero heap allocation and can live in flash on bare-metal targets:

```rust,ignore
use mirui::audio::{AudioBank, AudioCue, CueId, NoteEvent, Score, Waveform};

pub const CHIME: CueId = CueId::new(1);

static CUES: &[AudioCue] = &[
    AudioCue::new(
        CHIME,
        Score::new(
            1000,
            240,
            false,
            &[
                NoteEvent::new(0, 80, 62, 48, Waveform::Triangle),
                NoteEvent::new(75, 110, 69, 54, Waveform::Triangle),
            ],
        ),
    ),
];

static BANK: AudioBank = AudioBank::new(CUES);

pub fn audio_bank() -> &'static AudioBank {
    &BANK
}
```

## Installing `AudioPlugin` and triggering cues {#audio-plugin}

Register `AudioPlugin::new(sink, audio_bank())` during app setup. The plugin inserts `AudioHandle` and `AudioStateSignal` as resources, hooks `on_event` (auto-unlocking browser Web Audio on the first user gesture), flushes queued commands in `pre_render`, and handles suspend/resume/quit lifecycle transitions.

```rust,ignore
use mirui::app::plugins::AudioPlugin;
use mirui::audio::{AudioHandle, SdlAudioSink};

app.add_plugin(AudioPlugin::new(SdlAudioSink::new(), audio_bank()));
```

From any system or event callback, read `res!(optional AudioHandle)` to trigger cues, tones, mute toggles, or master volume updates:

```rust,ignore
#[event]
fn on_confirm(audio: res!(optional AudioHandle)) {
    if let Some(audio) = audio {
        audio.play(CHIME);
    }
}
```

Bind UI controls directly to `AudioStateSignal` (`audio.state_signal()`) so mute buttons and unlock indicators react cleanly when output state changes.

## Platform sinks and embedded PCM output {#embedded-pcm}

| Target | Cargo Feature | Sink / Output |
| --- | --- | --- |
| **Desktop / Mobile (native)** | `cpal-audio` (`std`, non-WASM) | `CpalAudioSink::new()` (CoreAudio / WASAPI / ALSA / JACK / AAudio; 16-voice `AudioMixer<16>`, zero allocations in real-time callback) |
| **Desktop (SDL2)** | `sdl-audio` | `SdlAudioSink::new()` |
| **Browser (WASM)** | `web-audio` | `WebAudioSink::new()` (auto-unlocks on first gesture) |
| **Headless / Tests** | `audio` | `SilentAudioSink::default()` |
| **Bare-metal MCU** | `audio` (`no_std`) | Custom `AudioSink` backed by `AudioMixer<8>` |

On microcontrollers with an I2S or PWM DMA callback, feed `AudioCommand` values into `AudioMixer::apply` and fill caller-owned `i16` DMA buffers directly:

```rust,ignore
use mirui::audio::AudioMixer;

let mut mixer = AudioMixer::<8>::new(audio_bank(), 22_050)?;
let mut pcm = [0_i16; 256];
mixer.render_mono(&mut pcm); // or render_stereo / render_interleaved
```
