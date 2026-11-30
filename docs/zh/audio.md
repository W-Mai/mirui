# 音频系统与整数 PCM 混音 {#audio}

可选的 `audio` 特性提供定容音频命令总线、静态乐谱、参数化单音以及纯整数 PCM 合成混音器（`AudioMixer<V>`），全程零浮点运算、零运行期堆分配。平台输出支持桌面 SDL2（`sdl-audio`）、WebAssembly Web Audio（`web-audio`），以及通过 `AudioSink` 对接嵌入式 MCU 的 I2S/DAC 调用方缓冲。

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 250" role="img" aria-label="mirui 音频命令与整数 PCM 管线">
  <defs>
    <linearGradient id="au-in" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ef8a68"/><stop offset="1" stop-color="#ce422b"/></linearGradient>
    <linearGradient id="au-out" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2479c4"/><stop offset="1" stop-color="#00a38c"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="1118" height="248" rx="22" fill="var(--vp-c-bg-soft)" stroke="var(--vp-c-divider)"/>
  <text x="32" y="38" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600" letter-spacing="1.2">定容音频子系统</text>
  <text x="32" y="64" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="20" font-weight="700">从静态乐谱到有界命令与纯整数 PCM 合成</text>
  <rect x="32" y="90" width="214" height="126" rx="14" fill="url(#au-in)"/>
  <text x="48" y="120" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">STATIC BANK</text>
  <text x="48" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">&amp;'static AudioBank</text>
  <text x="48" y="170" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">AudioCue · Score · NoteEvent</text>
  <text x="48" y="190" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">零堆分配 · 编译期静态表</text>
  <path d="M246 153H282" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="284" y="90" width="240" height="126" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="300" y="120" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">APP BUS</text>
  <text x="300" y="146" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">AudioPlugin + Handle</text>
  <text x="300" y="170" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">AudioHandle::play / tone</text>
  <text x="300" y="190" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">AudioStateSignal（静音/音量）</text>
  <path d="M524 153H560" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="562" y="90" width="236" height="126" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="578" y="120" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">SYNTHESIS</text>
  <text x="578" y="146" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">AudioMixer&lt;V&gt;</text>
  <text x="578" y="170" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Square · Triangle · Noise</text>
  <text x="578" y="190" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">纯整数 i16 PCM 采样帧</text>
  <path d="M798 153H834" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="836" y="90" width="252" height="126" rx="14" fill="url(#au-out)"/>
  <text x="852" y="120" fill="#d9fff6" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">SINKS</text>
  <text x="852" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">AudioSink 输出后端</text>
  <text x="852" y="170" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">SdlAudioSink · WebAudioSink</text>
  <text x="852" y="190" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">SilentAudioSink · MCU I2S</text>
</svg>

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
| **桌面端** | `sdl-audio` | `SdlAudioSink::new()` |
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
