# Logging, sinks, and feature flags {#logging-and-features}

Mirui ships a zero-dependency `no_std` logging and span dispatcher (`mirui::core::log`) paired with compile-time dead-code elimination (DCE) level caps and fine-grained Cargo feature flags so embedded firmware pays zero Flash or RAM for disabled diagnostics and backends.

<FeatureConfigurator />

<ArchFlow kind="logging-pipeline" />

## Logging macros and compile-time DCE {#logging-macros}

Five macros (`mirui::error!`, `mirui::warn!`, `mirui::info!`, `mirui::debug!`, `mirui::trace!`) accept standard `core::format_args!` syntax and an optional explicit `target: "..."` prefix. Each call site gates formatting behind two checks:

1. **Compile-time constant `STATIC_MAX_LEVEL`**: Controlled by the mutually exclusive `log-max-level-*` Cargo features. When a macro's level exceeds `STATIC_MAX_LEVEL`, the branch evaluates to `if false` at compile time and LLVM strips both the formatting code and format string literals from the binary.
2. **Runtime atomic `set_max_level(Level)`**: Defaults to `Level::Info`. Calls above the runtime level skip `format_args!` evaluation and sink dispatch completely.

| Feature Flag | `STATIC_MAX_LEVEL` | Compile-Time Effect |
| --- | --- | --- |
| *(none set)* | `u8::MAX` | Runtime `set_max_level()` controls filtering; all levels kept in binary |
| `log-max-level-off` | `0` | Strips all log call sites and format strings (smallest MCU Flash) |
| `log-max-level-error` | `1` (`Error`) | Retains `error!` only |
| `log-max-level-warn` | `2` (`Warn`) | Retains `error!`, `warn!` |
| `log-max-level-info` | `3` (`Info`) | Retains `error!`, `warn!`, `info!` |
| `log-max-level-debug` | `4` (`Debug`) | Retains up to `debug!` |
| `log-max-level-trace` | `5` (`Trace`) | Retains all levels including `trace!` |

```rust,ignore
use mirui::core::log::{self, Level};

log::set_max_level(Level::Debug);
mirui::info!(target: "app::boot", "viewport {}x{}", 320, 240);
mirui::debug!("dirty rects: {}", 2);
```

## Built-in sinks and custom observers {#sinks}

Log events and span timings go to all registered sinks in the process. Use `app.with_log(sink)` or `log::install_sink(Box::new(sink))` for a permanent sink. Use `let listener = log::subscribe(sink);` for a temporary one. Dropping `listener` removes only that subscription. `log::clear_sinks()` removes both kinds. Change registrations outside sink callbacks, which run under a shared lock on `std` or in a critical section on `no_std`.

| Sink Type | Feature & Target | Output Destination |
| --- | --- | --- |
| `StderrSink` | `std` (auto-enabled by default `log-stderr`) | Formatted lines to `std::io::stderr` |
| `WebConsoleSink` | `log-web-console` (enabled by `web-canvas`) on `wasm32` | Routes levels to `console.error` / `warn` / `info` / `debug` |
| `NuttxSyslogSink` | `log-nuttx-syslog` (enabled by `nuttx`) on `target_os = "nuttx"` | NuttX kernel `syslog` ring |
| `RingBufferSink` | `std` | Fixed-capacity in-memory `VecDeque<LoggedRecord>` inspected via `RingBufferHandle` |
| `LogBridge` | `log-bridge` (`std` + `log` crate) | Forwards Mirui events into the standard `log` facade |
| `TracingBridge` | `tracing-bridge` (`std` + `tracing` crate) | Forwards Mirui events into `tracing` subscribers |

Custom embedded transports (UART, RTT, SWO, or a custom flash logger) implement the `Sink` trait directly without `std`:

```rust,ignore
use mirui::core::log::{Event, Level, Sink, SpanRecord, install_sink};

struct UartSink;

impl Sink for UartSink {
    fn enabled(&self, level: Level, _target: &'static str) -> bool {
        level <= Level::Warn
    }

    fn emit(&self, event: &Event<'_>) {
        // Write `event.meta.level.as_str()`, `event.meta.target`, and `event.args`
        // directly to the board's serial writer without heap allocation.
        let _ = (event.time_ns, event.meta.target, event.args);
    }

    fn emit_span(&self, _span: &SpanRecord) {}
}

install_sink(alloc::boxed::Box::new(UartSink));
```

## View device logs in Studio {#live-logs}

Your application can use local sinks on their own. Calling `live.attach(&mut app)` or `live.attach_with_profile(&mut app, profile)` adds a listener for process-wide log events. It preserves existing sinks and level settings. Dropping the `LiveHost` removes its listener.

```rust,ignore
app.with_log(UartSink); // Optional. Use a separate UART for local output.
live.attach(&mut app);

// In an application callback after the handshake
mirui::info!(target: "board", "sensor = {}", 42);
```

Keep calling `live.tick` or `live.poll`. Connect the device in Studio and expand **Device logs** below the editor to see `INFO [board] sensor = 42`. Modules compiled with mircc use the same macros and level filters. Every connected client that completes the handshake can receive process-wide events. Connect only trusted clients and remove sensitive data before logging.

The device forwards events after the handshake. It truncates each line at a UTF-8 character boundary to fit the link, up to 180 bytes including the target prefix. Each host reserves 728 bytes, enough for four full lines or a larger burst of short messages. A busy link retries the oldest buffered line after 250 ms. Module transfers take priority. A full queue keeps the newest lines and reports losses once traffic subsides. Studio keeps the latest 200 records in memory, using local receive times. Filter, clear, or scroll back to review them. Choose **Latest** to resume following new lines. Disconnecting or starting a new session clears the list.

## Cargo feature matrix and memory footprint {#feature-matrix}

Mirui's default feature set is `default = ["quad-aa", "log-stderr", "complex-scripts"]` (which pulls in `std`). Always specify `default-features = false` on bare-metal MCUs and enable only the capabilities your target needs:

| Feature | Implies | Purpose & Runtime / Footprint Impact |
| --- | --- | --- |
| `std` | `critical-section/std`, `web-time`, `libc`/`windows-sys` | Host OS clocks, `RwLock` log registry, file storage |
| `quad-aa` *(default)* | *(none)* | Smooth anti-aliasing for 3D-transformed quads (`Fixed64` SDF on `std`, 2×2 supersampling on `no_std`); disable on tight MCUs for hard-edge fills |
| `complex-scripts` *(default)* | `textflow-rs/script-arabic`, `script-devanagari`, `script-thai` | Complex script shapers (Arabic, Devanagari, Thai); disable via `default-features = false` on minimal embedded targets to save Flash and I-Cache (unsupported scripts return `ShapeError::UnsupportedScript`) |
| `perf` | *(none)* | Enables internal framework & backend diagnostic probes (`DecisionTrace`, `AdmissionTrace`, `SwRenderer` quad perf, reactive/text-input/lifecycle `trace_fn` hooks, SDL-GPU transfer spans); `FrameTimings`, `PerfReportPlugin`, and `trace_span!` compile even without `perf` |
| `preview` / `preview-registry` | `preview-registry` implies `preview`, `std`, `linkme` | `#[preview]` metadata and optional link-time preview catalog for hosts and tooling |
| `sync` | *(none)* | Enables `Send + Sync` on `Texture`, `cache::Handle<T>`, `ImageSource`, and `AssetSource` (requires pointer-width atomics) |
| `persistence` | `serde`, `postcard` | `#[persist]` fields and `PersistencePlugin` automatic binary snapshots |
| `audio` / `cpal-audio` | `cpal-audio` implies `audio`, `cpal`, `std` (non-WASM) | Integer `no_std` PCM mixer (`AudioMixer<V>`, `AudioBank`, `AudioPlugin`) and cross-platform native audio output (`CpalAudioSink` — CoreAudio, WASAPI, ALSA/JACK, AAudio) |
| `gamepad` / `sdl-gamepad` / `web-gamepad` | `sdl-gamepad` implies `gamepad` + `sdl`; `web-gamepad` implies `gamepad` + `web-canvas` | Gamepad input events (`GamepadPlugin`) and SDL2 / browser Gamepad API backends |
| `sdl` / `sdl-gpu` / `sdl-audio` | `std`, `sdl2` (`sdl-gpu` adds `sdl2-sys`, `lyon`; `sdl-audio` implies `audio` + `sdl`) | Desktop SDL2 software/GPU display, input, clipboard, and SDL2 audio sink |
| `wgpu` / `wgpu-android` | `std`, `wgpu`, `winit`, `bytemuck`, `lyon`, `pollster` | Hardware-accelerated GPU backend for desktop, iOS, and Android |
| `softbuffer` | `std`, `winit`, `softbuffer` (macOS uses `IOSurface` + `CALayer`) | Zero-C-dependency CPU-rasterized desktop window surface (`SoftbufferSurface`) |
| `tui` / `crossterm` | `tui`: *(none)*; `crossterm` implies `std`, `tui`, `crossterm` | Headless cell-grid TUI core (`MemoryTuiSurface`) and live terminal backend (`CrosstermSurface`) |
| `web-canvas` / `web-audio` | `std`, `web-sys`, `wasm-bindgen`, `log-web-console` (`web-audio` implies `audio` + `web-canvas`) | Browser Canvas 2D surface/renderer and Web Audio API output |
| `linux-fb` / `linux-drm` | `std`, `evdev`, `libc`, `signal-hook`, `memmap2` / `drm` | Embedded Linux framebuffer (`fbdev`) or DRM/KMS scanout |
| `nuttx` | `std`, `libc`, `log-nuttx-syslog` | Apache NuttX framebuffer and input drivers |

Typical `Cargo.toml` profiles by target class:

```toml
# 1. Bare-metal MCU (ESP32-C3 / Cortex-M, smallest Flash & zero log strings)
mirui = { version = "0.66", default-features = false, features = ["log-max-level-off"] }

# 2. Desktop development with GPU acceleration, profiling, and audio
mirui = { version = "0.66", features = ["wgpu", "perf", "persistence", "audio"] }

# 3. Browser WASM build (Canvas 2D + Web Audio + console logger)
mirui = { version = "0.66", default-features = false, features = ["web-canvas", "web-audio", "quad-aa", "persistence"] }
```

## Embedded size-budget rules {#embedded-budgets}

- **Disable `default-features` on `no_std`**: Default features pull in `log-stderr` (and transitively `std`), `quad-aa`, and `complex-scripts`. Starting from `default-features = false` keeps `no_std + alloc` targets compiling cleanly even on RV32IMC chips without hardware atomics (`riscv32imc-unknown-none-elf`) while trimming Arabic/Devanagari/Thai shaper tables when not needed.
- **Pick at most one `log-max-level-*` feature**: Combining multiple level-cap features resolves in priority order (`off` → `error` → `warn` → `info` → `debug` → `trace`); set a single cap in the final binary crate rather than in shared UI libraries.
- **Pair `quad-aa` with actual 3D usage**: If an embedded UI never attaches `WidgetTransform3D`, omitting `quad-aa` removes the signed-distance / supersampled quad rasterizer code paths and saves Flash space.
- **Explicit cache & offscreen budgets**: `AppConfig::mcu_standard()` defaults `OffscreenRender` to a `0`-byte pool budget (configurable via `AppConfig::offscreen_pool_budget`), and `ResourceManager` / `AssetCacheConfig` enforce explicit byte or count caps so heap usage stays bounded on 100–200 KiB MCU heaps.
