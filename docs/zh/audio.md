# 音频系统与整数 PCM 混音 {#audio}

可选的 `audio` 特性提供定容音频命令总线、静态乐谱、参数化单音以及纯整数 PCM 合成混音器（`AudioMixer<V>`），全程零浮点运算、零运行期堆分配。平台输出支持基于 `cpal` 的跨平台原生音频（`cpal-audio` / `CpalAudioSink` — CoreAudio、WASAPI、ALSA/JACK、AAudio）、桌面 SDL2（`sdl-audio`）、WebAssembly Web Audio（`web-audio`），以及通过 `AudioSink` 对接嵌入式 MCU 的 I2S/DAC 调用方缓冲。

<MiruiSnippet recipe="audio-synth" label="AudioPlugin 与 Web Audio 合成器" file="recipes.rs" height="210px">

<template #exercise>

点击 `Chime`、`Pulse`、`Cadence` 或 `Tone` 向 `AudioMixer` 派发静态 `AudioBank` 音效与单次 `AudioTone`（浏览器中由 Web Audio 实时发声），再切换 `Mute` 或循环 `Gain` 观察 `AudioStateSignal` 状态更新。

</template>

</MiruiSnippet>

<ArchFlow kind="audio-pipeline" />

## 定义静态 `AudioBank` {#audio-bank}

将音效条目与乐谱声明为 `static` 数据，使音频注册零堆分配，在裸机设备上可直接常驻 Flash：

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

## 安装 `AudioPlugin` 与触发音效 {#audio-plugin}

在应用初始化阶段注册 `AudioPlugin::new(sink, audio_bank())`。插件会自动注入 `AudioHandle` 与 `AudioStateSignal` 资源，在 `on_event` 中响应首次用户交互解锁浏览器 Web Audio，在 `pre_render` 刷新队列命令，并托管挂起/恢复/退出生命周期：

```rust,ignore
use mirui::app::plugins::AudioPlugin;
use mirui::audio::{AudioHandle, SdlAudioSink};

app.add_plugin(AudioPlugin::new(SdlAudioSink::new(), audio_bank()));
```

在任意系统或事件回调中读取 `res!(optional AudioHandle)` 即可播放音效、发送单音、切换静音或调节主音量：

```rust,ignore
#[event]
fn on_confirm(audio: res!(optional AudioHandle)) {
    if let Some(audio) = audio {
        audio.play(CHIME);
    }
}
```

界面上的静音开关或解锁提示可直接订阅 `AudioStateSignal`（`audio.state_signal()`），在音频输出状态变化时自动重绘。

## 平台输出端与嵌入式 PCM 混音 {#embedded-pcm}

| 目标平台 | Cargo 特性 | 输出端 |
| --- | --- | --- |
| **桌面 / 移动端（原生）** | `cpal-audio`（`std`，非 WASM） | `CpalAudioSink::new()`（CoreAudio / WASAPI / ALSA / JACK / AAudio；16 声部 `AudioMixer<16>`，实时回调零堆分配） |
| **桌面端（SDL2）** | `sdl-audio` | `SdlAudioSink::new()` |
| **浏览器（WASM）** | `web-audio` | `WebAudioSink::new()`（首次交互自动解锁） |
| **无头环境 / 测试** | `audio` | `SilentAudioSink::default()` |
| **裸机 MCU** | `audio`（`no_std`） | 基于 `AudioMixer<8>` 实现自定义 `AudioSink` |

在带有 I2S 或 PWM DMA 回调的单片机上，将 `AudioCommand` 喂给 `AudioMixer::apply`，并直接向调用方 `i16` 缓冲区渲染 PCM 样本：

```rust,ignore
use mirui::audio::AudioMixer;

let mut mixer = AudioMixer::<8>::new(audio_bank(), 22_050)?;
let mut pcm = [0_i16; 256];
mixer.render_mono(&mut pcm); // 或 render_stereo / render_interleaved
```
