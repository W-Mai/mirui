# Audio and integer PCM mixing {#audio}

The optional `audio` feature provides fixed-capacity command dispatch, static chiptune scores, parameterized tones, and an integer-only PCM synthesizer (`AudioMixer<V>`) with no floating-point math and no runtime heap allocations. Platform sinks cover desktop SDL2 (`sdl-audio`), WebAssembly Web Audio (`web-audio`), and caller-owned embedded DAC/I2S buffers via the `AudioSink` trait.

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 250" role="img" aria-label="mirui audio command and integer PCM pipeline">
  <defs>
    <linearGradient id="au-in" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ef8a68"/><stop offset="1" stop-color="#ce422b"/></linearGradient>
    <linearGradient id="au-out" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2479c4"/><stop offset="1" stop-color="#00a38c"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="1118" height="248" rx="22" fill="var(--vp-c-bg-soft)" stroke="var(--vp-c-divider)"/>
  <text x="32" y="38" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600" letter-spacing="1.2">BOUNDED AUDIO SUBSYSTEM</text>
  <text x="32" y="64" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="20" font-weight="700">Static scores to fixed-capacity commands and integer PCM</text>
  <rect x="32" y="90" width="214" height="126" rx="14" fill="url(#au-in)"/>
  <text x="48" y="120" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">STATIC BANK</text>
  <text x="48" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">&amp;'static AudioBank</text>
  <text x="48" y="170" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">AudioCue · Score · NoteEvent</text>
  <text x="48" y="190" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Zero heap · const tables</text>
  <path d="M246 153H282" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="284" y="90" width="240" height="126" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="300" y="120" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">APP BUS</text>
  <text x="300" y="146" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">AudioPlugin + Handle</text>
  <text x="300" y="170" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">AudioHandle::play / tone</text>
  <text x="300" y="190" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">AudioStateSignal (mute/gain)</text>
  <path d="M524 153H560" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="562" y="90" width="236" height="126" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="578" y="120" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">SYNTHESIS</text>
  <text x="578" y="146" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">AudioMixer&lt;V&gt;</text>
  <text x="578" y="170" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Square · Triangle · Noise</text>
  <text x="578" y="190" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Pure integer i16 PCM frames</text>
  <path d="M798 153H834" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="836" y="90" width="252" height="126" rx="14" fill="url(#au-out)"/>
  <text x="852" y="120" fill="#d9fff6" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">SINKS</text>
  <text x="852" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">AudioSink Output</text>
  <text x="852" y="170" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">SdlAudioSink · WebAudioSink</text>
  <text x="852" y="190" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">SilentAudioSink · MCU I2S</text>
</svg>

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
| **Desktop** | `sdl-audio` | `SdlAudioSink::new()` |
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
