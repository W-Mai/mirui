# 日志系统、输出后端与 Feature 裁剪 {#logging-and-features}

Mirui 内置零第三方依赖的 `no_std` 日志与耗时分发器（`mirui::core::log`），结合编译期死代码消除（DCE）级别上限和细粒度 Cargo Feature 开关，让嵌入式固件不会为未启用的日志或渲染后端付出任何 Flash 与 RAM 代价。

<FeatureConfigurator />

<ArchFlow kind="logging-pipeline" />

## 日志宏与编译期 DCE 裁剪 {#logging-macros}

五个日志宏（`mirui::error!`、`mirui::warn!`、`mirui::info!`、`mirui::debug!`、`mirui::trace!`）支持标准 `core::format_args!` 格式化与可选的 `target: "..."` 前缀。每个调用点在格式化之前都会经过两级过滤：

1. **编译期常量 `STATIC_MAX_LEVEL`**：由互斥的 `log-max-level-*` Cargo 特性控制。当日志级别高于 `STATIC_MAX_LEVEL` 时，宏展开为编译期 `if false`，LLVM 会将整个格式化分支及字面量字符串彻底从二进制中剔除。
2. **运行期原子开关 `set_max_level(Level)`**：默认值为 `Level::Info`。高于当前运行期阈值的调用会直接跳过 `format_args!` 求值与输出分发。

| Feature 开关 | `STATIC_MAX_LEVEL` | 编译期裁剪效果 |
| --- | --- | --- |
| *（未开启）* | `u8::MAX` | 完全由运行期 `set_max_level()` 控制；所有级别均保留在二进制中 |
| `log-max-level-off` | `0` | 彻底裁剪全部日志调用与格式字符串（MCU 最小 Flash 占用） |
| `log-max-level-error` | `1`（`Error`） | 仅保留 `error!` |
| `log-max-level-warn` | `2`（`Warn`） | 仅保留 `error!`、`warn!` |
| `log-max-level-info` | `3`（`Info`） | 保留 `error!`、`warn!`、`info!` |
| `log-max-level-debug` | `4`（`Debug`） | 保留至 `debug!` |
| `log-max-level-trace` | `5`（`Trace`） | 保留全部级别含 `trace!` |

```rust,ignore
use mirui::core::log::{self, Level};

log::set_max_level(Level::Debug);
mirui::info!(target: "app::boot", "viewport {}x{}", 320, 240);
mirui::debug!("dirty rects: {}", 2);
```

## 内置 Sink 与自定义输出 {#sinks}

日志事件和耗时记录会发给进程内所有已注册的 Sink。用 `app.with_log(sink)` 或 `log::install_sink(Box::new(sink))` 添加常驻 Sink。临时监听用 `let listener = log::subscribe(sink);`，释放 `listener` 时只移除这一份订阅。`log::clear_sinks()` 会清空两者。请在 Sink 回调之外修改注册表，回调在 `std` 共享读锁或 `no_std` 临界区内执行。

| Sink 类型 | 所需 Feature 与平台 | 输出去向 |
| --- | --- | --- |
| `StderrSink` | `std`（默认 `log-stderr` 自动开启） | 格式化输出到 `std::io::stderr` |
| `WebConsoleSink` | `wasm32` 上的 `log-web-console`（由 `web-canvas` 启用） | 按级别分发到 `console.error` / `warn` / `info` / `debug` |
| `NuttxSyslogSink` | `target_os = "nuttx"` 上的 `log-nuttx-syslog`（由 `nuttx` 启用） | 写入 NuttX 内核 `syslog` 环形缓冲 |
| `RingBufferSink` | `std` | 固定容量内存环形队列 `VecDeque<LoggedRecord>`，通过 `RingBufferHandle` 读取 |
| `LogBridge` | `log-bridge`（`std` + `log` crate） | 桥接转发至 Rust 标准 `log` 门面 |
| `TracingBridge` | `tracing-bridge`（`std` + `tracing` crate） | 桥接转发至 `tracing` 订阅器 |

嵌入式自定义传输通道（串口 UART、RTT、SWO 或 Flash 日志环）可直接实现 `Sink` trait，无需依赖 `std`：

```rust,ignore
use mirui::core::log::{Event, Level, Sink, SpanRecord, install_sink};

struct UartSink;

impl Sink for UartSink {
    fn enabled(&self, level: Level, _target: &'static str) -> bool {
        level <= Level::Warn
    }

    fn emit(&self, event: &Event<'_>) {
        // 直接将 `event.meta.level.as_str()`、`event.meta.target` 与 `event.args`
        // 写入开发板串口，全程零堆分配。
        let _ = (event.time_ns, event.meta.target, event.args);
    }

    fn emit_span(&self, _span: &SpanRecord) {}
}

install_sink(alloc::boxed::Box::new(UartSink));
```

## 在 Studio 中查看设备日志 {#live-logs}

应用可以独立使用本地 Sink。调用 `live.attach(&mut app)` 或 `live.attach_with_profile(&mut app, profile)` 会额外订阅进程内的日志事件，保留已有 Sink 和级别设置。释放这个 `LiveHost` 时，它的订阅也会释放。

```rust,ignore
app.with_log(UartSink); // 可选。使用独立于 Live 数据通道的串口。
live.attach(&mut app);

// 在握手后的业务回调中
mirui::info!(target: "board", "sensor = {}", 42);
```

保持调用 `live.tick` 或 `live.poll`，在 Studio 连接设备，展开编辑器下方的「设备日志」。这里会显示 `INFO [board] sensor = 42`。通过 mircc 编译的模块也使用同一组日志宏和级别过滤。每个已握手的接收端都能看到进程的事件，请只连接可信客户端，并在记录前去掉敏感数据。

设备只转发握手之后的事件，按 UTF-8 字符边界截断到链路允许的长度，含目标前缀最多 180 字节。每个 Live 主机为日志预留 728 字节，可容纳 4 条最长消息或更多短消息。链路忙时，队首消息等 250 毫秒后重试。模块传输优先。队列满时保留最新记录，链路恢复后汇报丢弃数。Studio 只在内存中保留当前会话最近 200 条，时间为本机接收时间。可筛选、清空或上翻查看，点击「最新」恢复自动跟随。断开或重新握手会清空列表。

## Cargo Feature 矩阵与体积影响 {#feature-matrix}

Mirui 的默认特性为 `default = ["quad-aa", "log-stderr", "complex-scripts"]`（会自动引入 `std`）。在裸机 MCU 上必须显式设置 `default-features = false`，再按需叠加能力：

| Feature | 隐含依赖 | 作用与体积/运行时影响 |
| --- | --- | --- |
| `std` | `critical-section/std`、`web-time`、`libc`/`windows-sys` | 宿主单调时钟、`RwLock` 日志注册表、本地文件存储 |
| `quad-aa` *（默认）* | *（无）* | 3D 变换四边形抗锯齿（`std` 下为 `Fixed64` SDF，`no_std` 下为 2×2 超采样）；紧缺 Flash 时关闭可回退硬边填充 |
| `complex-scripts` *（默认）* | `textflow-rs/script-arabic`、`script-devanagari`、`script-thai` | 复杂文字整形器（阿拉伯语、天城文、泰语）；极简嵌入式目标关闭 `default-features` 可省去对应 Flash 与 I-Cache 占用（未支持脚本返回 `ShapeError::UnsupportedScript`） |
| `perf` | *（无）* | 开启框架与后端内部诊断探针（`DecisionTrace`、`AdmissionTrace`、`SwRenderer` 四边形剖析、响应式/文本输入/生命周期 `trace_fn` 与 SDL-GPU 传输 span）；`FrameTimings`、`PerfReportPlugin` 与 `trace_span!` 本身不依赖此特性 |
| `preview` / `preview-registry` | `preview-registry` 隐含 `preview`、`std`、`linkme` | `#[preview]` 元数据与可选的链接期预览注册表，供宿主工具自动发现预览入口 |
| `sync` | *（无）* | 为 `Texture`、`cache::Handle<T>`、`ImageSource` 与 `AssetSource` 启用 `Send + Sync`（需目标支持指针宽度原子指令） |
| `persistence` | `serde`、`postcard` | `#[persist]` 持久化字段与 `PersistencePlugin` 自动二进制落盘 |
| `audio` / `cpal-audio` | `cpal-audio` 隐含 `audio`、`cpal`、`std`（非 WASM） | `no_std` 纯整数 PCM 混音器（`AudioMixer<V>`、`AudioBank`、`AudioPlugin`）及跨平台原生音频输出（`CpalAudioSink` — CoreAudio / WASAPI / ALSA / JACK / AAudio） |
| `gamepad` / `sdl-gamepad` / `web-gamepad` | `sdl-gamepad` 隐含 `gamepad` + `sdl`；`web-gamepad` 隐含 `gamepad` + `web-canvas` | 手柄输入抽象（`GamepadPlugin`）及 SDL2 / 浏览器 Gamepad API 后端 |
| `sdl` / `sdl-gpu` / `sdl-audio` | `std`、`sdl2`（`sdl-gpu` 另含 `sdl2-sys`、`lyon`；`sdl-audio` 隐含 `audio` + `sdl`） | 桌面 SDL2 软渲/GPU 显示、输入、剪贴板与 SDL2 音频输出 |
| `wgpu` / `wgpu-android` | `std`、`wgpu`、`winit`、`bytemuck`、`lyon`、`pollster` | 桌面、iOS 与 Android 硬件加速 GPU 后端 |
| `softbuffer` | `std`、`winit`、`softbuffer`（macOS 使用 `IOSurface` + `CALayer`） | 零外部 C 库依赖的桌面 CPU 光栅窗口表面（`SoftbufferSurface`） |
| `tui` / `crossterm` | `tui`：*（无）*；`crossterm` 隐含 `std`、`tui`、`crossterm` | 无头字符网格 TUI 核心（`MemoryTuiSurface`）与实时终端后端（`CrosstermSurface`） |
| `web-canvas` / `web-audio` | `std`、`web-sys`、`wasm-bindgen`、`log-web-console`（`web-audio` 隐含 `audio` + `web-canvas`） | 浏览器 Canvas 2D 显示与 Web Audio API 音频输出 |
| `linux-fb` / `linux-drm` | `std`、`evdev`、`libc`、`signal-hook`、`memmap2` / `drm` | 嵌入式 Linux `fbdev` 帧缓冲或 DRM/KMS 显示输出 |
| `nuttx` | `std`、`libc`、`log-nuttx-syslog` | Apache NuttX 帧缓冲与输入驱动集成 |

不同目标平台的典型 `Cargo.toml` 依赖配置：

```toml
# 1. 裸机 MCU（ESP32-C3 / Cortex-M，最小 Flash 且零日志字符串）
mirui = { version = "0.64", default-features = false, features = ["log-max-level-off"] }

# 2. 桌面开发（GPU 加速、性能剖析、持久化与音频）
mirui = { version = "0.64", features = ["wgpu", "perf", "persistence", "audio"] }

# 3. 浏览器 WASM 构建（Canvas 2D + Web Audio + 控制台日志）
mirui = { version = "0.64", default-features = false, features = ["web-canvas", "web-audio", "quad-aa", "persistence"] }
```

## 嵌入式体积与内存预算守则 {#embedded-budgets}

- **`no_std` 必须关闭 `default-features`**：默认特性包含 `log-stderr`（并传递开启 `std`）、`quad-aa` 与 `complex-scripts`。从 `default-features = false` 出发才能确保无硬件原子扩展的芯片（如 `riscv32imc-unknown-none-elf`）干净编过，并在无需阿拉伯语/天城文/泰语时省去复杂文字整形表。
- **最多开启一个 `log-max-level-*`**：多个级别上限同时启用时会按固定优先级（`off` → `error` → `warn` → `info` → `debug` → `trace`）取最严项；建议只在最终二进制 crate 中指定，而不在共享 UI 组件库中写死。
- **按需保留 `quad-aa`**：若嵌入式界面从未使用 `WidgetTransform3D`，关闭 `quad-aa` 可直接省去 SDF / 超采样光栅化路径的代码体积。
- **显式声明缓存与离屏上限**：`AppConfig::mcu_standard()` 默认离屏池预算为 `0` 字节（通过 `AppConfig::offscreen_pool_budget` 显式配置），`ResourceManager` 与 `AssetCacheConfig` 均要求显式字节或条目上限，避免在 100–200 KiB 堆空间上产生隐式增长。
