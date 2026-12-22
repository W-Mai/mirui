# Quickstart {#quickstart}

How to go from zero to a running mirui application on desktop, mobile, WebAssembly, or embedded hardware while sharing the same UI model.

This guide is the long-form companion to the README and the docs.rs crate-level introduction. It expects familiarity with `cargo` and basic Rust, plus an SPI datasheet reading habit if you target an MCU.

| Target / Task | Jump to |
| --- | --- |
| Install Rust, SDL2, and cross targets | [Toolchain prerequisites](#toolchain-prerequisites) |
| Run a desktop window with SDL2 | [Desktop SDL](#desktop-sdl) |
| Flash a bare-metal ESP32-C3 SPI screen | [ESP32-C3 embedded](#esp32-c3-embedded) |
| Share one `no_std` UI crate across targets | [Cargo workspace](#cargo-workspace) |
| Enable GPU rendering or build Android / iOS | [WGPU](#wgpu-configuration) · [Android and iOS](#android-and-ios) |
| Generate a ready-to-run project template | [Skip the boilerplate](#skip-the-boilerplate) |

<MiruiSnippet recipe="template-preview" label="Shared Starter UI Card" file="recipes.rs" height="210px">

<template #exercise>

Drag the slider and tap `Switch mode` to interact with the same `no_std` starter UI card materialized across all `mirui-templates` targets (desktop, WebAssembly, Android, iOS, and ESP32-C3).

</template>

</MiruiSnippet>

<ArchFlow kind="target-quickstart" />

## Toolchain prerequisites {#toolchain-prerequisites}

<FeatureConfigurator />

Stable Rust (1.85 or newer) is enough for the desktop path:

```bash
rustup default stable
rustup update
```

The ESP32-C3 path also wants a `riscv32imc` target and the `espflash` flasher. Both work on stable:

```bash
rustup target add riscv32imc-unknown-none-elf
cargo install espflash
```

The desktop and ESP32-C3 targets in the workspace template use stable Rust; browser and mobile targets need their respective toolchains.

## Desktop SDL {#desktop-sdl}

The SDL backend links SDL2 dynamically; install the runtime and headers with the platform package manager:

```bash
brew install sdl2-compat sdl3 # macOS
apt-get install libsdl2-dev   # Debian / Ubuntu
```

macOS desktop builds require macOS 11 or newer. Use sdl2-compat with SDL 3.4.14 or newer for high-resolution trackpad scrolling. Mirui enables native momentum on this runtime; the original SDL2 runtime does not support that setting. The Rust `sdl2` crate version is independent of the native library version. After upgrading the native libraries, restart the application.

Both SDL backends enable renderer command batching by default. An explicit `SDL_RENDER_BATCHING` environment variable or SDL hint overrides this default. Readback synchronizes queued rendering; exclude snapshots from normal frame-time measurements.

The `sdl-gpu` backend exposes driver, multisampling, presentation and window options:

```rust,no_run
use mirui::prelude::*;
use mirui::surface::sdl_gpu::{SdlGpuDriver, SdlGpuSurface};

let surface = SdlGpuSurface::builder()
    .title("Demo")
    .size(640, 480)
    .driver(SdlGpuDriver::OpenGl)
    .msaa(Msaa::Samples(4))
    .resizable(true)
    .vsync(true)
    .build()?;
println!("Renderer: {}", surface.renderer_name());
# Ok::<(), mirui::surface::sdl_gpu::SdlGpuError>(())
```

`SdlGpuSurface::new(title, width, height)` uses windowed OpenGL with 4× MSAA and vsync. Both `new` and `builder().build()` return `Result`. Explicit `OpenGl` and `OpenGles2` selections do not fall back to another renderer; `Auto` lets SDL select an accelerated driver with `Msaa::Off` by default. `Msaa::Off` disables MSAA, `Msaa::Samples(0 | 1)` is rejected, and larger counts request at least that sample count. Unsupported settings return an error rather than silently reducing quality. `WindowMode::FullscreenDesktop` uses the desktop display mode; requested window dimensions do not override its actual size. Window geometry and pointer coordinates follow the current logical size, including resize and display changes.

Single-sample windows with render-target support retain their GPU pixels for partial redraws. Multisampled windows keep window MSAA and redraw the full frame when damaged; both paths remain idle when unchanged. Retained target memory and composite fallback requirements are described in [backend behavior](backend-fallback.md#backend-behavior).

`SdlGpuSurface::builder().texture_cache_budget(bytes)` / `WgpuSurface::builder().texture_cache_budget(bytes)` (or the matching `.texture_cache_budget(bytes)` methods on `SdlGpuRendererFactory` and `WgpuRendererFactory`) configure retained image uploads, separately from glyph caches and target-edit buffers. Both default to 16 MiB, allocated on demand; zero disables retention and oversized textures still draw without being cached. The SDL budget estimates four pixel bytes per texel, including formats that the driver may expand; driver allocation overhead is not included. Static textures and explicitly revised contents can be reused. Borrowed or mutable textures remain transient unless the producer supplies a content revision; reusing a buffer with changed pixels requires a new revision.

Create a fresh project:

```bash
cargo new hello-mirui
cd hello-mirui
```

`Cargo.toml`:

```toml
[package]
name = "hello-mirui"
version = "0.1.0"
edition = "2024"

[dependencies]
mirui = { version = "0.63", features = ["sdl"] }
```

`src/main.rs`:

```rust
use mirui::prelude::*;
use mirui::surface::sdl::SdlSurface;
use mirui::ui::widgets::{ParagraphStyle, Text};

#[compose]
fn build_ui() {
    ui! {
        Column (grow: 1.0) {
            View (
                bg_color: ColorToken::Primary,
                text_color: ColorToken::OnPrimary,
                height: 40,
                border_radius: 8,
                padding: Padding::all(10)
            ) {
                Text ("Hello mirui!")
            }
            View (bg_color: ColorToken::SurfaceVariant, grow: 1.0)
            Text ("ECS + DSL", height: 30, paragraph: ParagraphStyle::label())
        }
    };
}

fn main() -> Result<(), mirui::surface::sdl::SdlSurfaceError> {
    let backend = SdlSurface::new("hello mirui", 480, 320)?;
    let mut app = App::new(backend);

    let root = app.spawn_root().id();
    app.compose(root, build_ui());

    app.run();
    Ok(())
}
```

Run it:

```bash
cargo run
```

A 480x320 window appears with a blue header, a darker content area, and a footer strip — three widgets stacked inside a column container.

If `cargo run` fails to find `libSDL2.dylib` on macOS (Apple Silicon), add the Homebrew lib path:

```bash
export LIBRARY_PATH="/opt/homebrew/lib:$LIBRARY_PATH"
```

### Optional audio {#optional-audio}

Use `sdl-audio` on desktop or `web-audio` in the browser. `AudioPlugin` owns one fixed-capacity command bus and exposes `AudioHandle` through `app.audio()`. Bare-metal applications can fill a caller-owned PCM buffer with `AudioMixer` or implement `AudioSink` for an I2S/DMA driver.

```rust
use mirui::app::plugins::AudioPlugin;
use mirui::audio::{AudioBank, AudioTone, SdlAudioSink, Waveform};

static AUDIO: AudioBank = AudioBank::new(&[]);

app.add_plugin(AudioPlugin::new(SdlAudioSink::new(), &AUDIO));

if let Some(audio) = app.audio() {
    audio.tone(AudioTone::new(72, Waveform::Sine, 240, 190));
}
```

`audio.state()` returns a snapshot. `audio.state_signal()` returns the same read-only state as a reactive source; call `get()` inside a `ui!` property to follow mute and output changes. Cloned handles stop accepting commands after the app is dropped. `AudioBus<N>` remains available for standalone use.

## ESP32-C3 embedded {#esp32-c3-embedded}

The embedded path takes a hardware kit, an SPI display, and a USB cable. The shape of an mirui ESP project is small — `no_std` `main`, esp-hal peripherals, and a `FramebufSurface` whose flush closure speaks SPI to the panel — but the BSP wiring (clock setup, SPI mode + DMA buffers, ST7735/ST7789/GC9A01 init sequence, panel reset) is dozens of lines and moves with each esp-hal release.

Rather than reproduce that wiring here and let it bit-rot, the canonical reference is the [mirui-examples](https://github.com/W-Mai/mirui-examples) project, which this guide tracks. Start there:

```bash
git clone https://github.com/W-Mai/mirui-examples
cd mirui-examples/examples/esp32c3-animation
cargo build --release --no-default-features --features=demo-threebody
```

The `esp32c3-animation` crate's `src/board.rs` carries the SPI + ST7735 driver, `src/main.rs` ties it into `App::new(FramebufSurface::…)`, and `Cargo.toml` pins compatible esp-hal / esp-alloc / esp-bootloader-esp-idf versions. Copy that repository, point `board.rs` at the target panel's pinout, and replace the demo widgets with an application `ui!` tree.

Once it builds, flash with:

```bash
espflash flash --monitor target/riscv32imc-unknown-none-elf/release/mirui-esp32c3
```

The piece that's universal across boards is the mirui side:

```rust
let backend = FramebufSurface::builder(
    W,
    H,
    |bytes: &[u8], area: mirui::types::PhysicalRect| {
        // Transfer `bytes` to the LCD over SPI for the window described by `area`.
    },
)
.format(mirui::render::texture::ColorFormat::RGB565Swapped) // or RGB565
.build();

let mut app = App::new(backend);
// Or borrow a static/DMA framebuffer with zero heap allocation:
// FramebufSurface::from_buffer(&mut dma_buf, W, H, ColorFormat::RGB565Swapped, flush).build()?;
// app.spawn_root(), build the ui! tree, app.run() — same as the desktop hello.
```

`ColorFormat::RGB565Swapped` is the byte order most ST7735/ST7789 panels expect when the host MCU is little-endian; use `RGB565` if the panel takes the bytes the other way around. mirui's [Surface trait docs](../../src/surface/mod.rs) cover the rest of the contract — `display_info`, `flush`, `poll_event`, persistence — and which to override for a custom backend.

## App budgets at startup {#app-config}

Choose all startup policies on `AppConfig`. Use `App::builder` to assemble the surface, an optional renderer factory, the config and an optional font manager. `try_build()` reports an invalid declaration or failed reservation as `AppConfigError`. `build()` panics on these errors.

```rust
use mirui::prelude::*;

const CONFIG: AppConfig = AppConfig::mcu_standard().path_capacity(8);
let surface = FramebufSurface::headless(128, 128);
let mut app = App::builder(surface).config(CONFIG).build();
```

The default is `mcu_standard()` without the `std` feature and `desktop()` with it. You can select either explicitly. A device preset allows 32 live dynamic paths, a 32 KiB text layout cache, and a `0`-byte offscreen pool budget. A desktop preset allows 4,096 paths, a 128 MiB text layout cache, and a lazy `64 MiB` offscreen pool budget (`AppConfig::DESKTOP_OFFSCREEN_POOL_BYTES`, allocating zero pixel bytes until offscreen nodes are rendered). These limits grow storage on demand. For a fixed shaping workspace and layout cache, supply [a text capacity](./typography.md) alongside the layout limits.

Both presets start with normal motion and lazily prepared event buffers. Set `event_capacity` to reserve the declared buffers at build time. `offscreen_pool_budget` overrides the widget texture pool limit. Default systems and (on `std`) the monotonic clock are installed automatically; opt out with `.without_default_systems()` or `.without_clock()`. The framebuffer, fonts and [VM execution budgets](./dynamic-modules.md#execution-budgets) are independent. Pass an existing `FontManager` with `App::builder(surface).fonts(fonts)` to keep its fallback font and cache policy.

## Cargo workspace {#cargo-workspace}

When the same UI code should drive both a desktop window and an MCU panel, put the UI in a shared library crate and let one binary crate per target consume it. mirui ships a Cargo workspace template that sets this up; you can also build it by hand. The layout below shows the desktop and ESP32-C3 targets only. The generated workspace also includes WebAssembly, Android, and iOS targets.

Layout:

```
my-app/
├── Cargo.toml             # [workspace] members = ["app", "targets/*"]
├── app/                   # shared UI library, std/no_std dual
│   ├── Cargo.toml
│   └── src/lib.rs
└── targets/               # one crate per target, glob-matched
    ├── desktop/           # SDL bin
    │   ├── Cargo.toml
    │   └── src/main.rs
    └── esp32c3/           # ESP32-C3 bin
        ├── Cargo.toml
        ├── .cargo/config.toml
        ├── rust-toolchain.toml
        └── src/main.rs
```

Root `Cargo.toml`:

```toml
[workspace]
resolver = "2"
members = ["app", "targets/*"]
default-members = ["app", "targets/desktop"]
```

The `targets/*` glob means a new target crate dropped into `targets/<name>/` is picked up without editing the workspace manifest. Plain `cargo check` at the root checks the shared app and desktop target; build each other target with its own platform toolchain and target triple.

`app/Cargo.toml`:

```toml
[package]
name = "app"
version = "0.1.0"
edition = "2024"

[features]
default = []
std = ["mirui/std"]

[dependencies]
mirui = { version = "0.63", default-features = false, features = ["quad-aa"] }
```

`app/src/lib.rs`:

```rust
#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[compose]
pub fn build_ui() -> Entity {
    ui! {
        View (bg_color: ColorToken::Surface) {
            Text ("Hello mirui!", text_color: ColorToken::OnSurface)
        }
    }
}
```

`targets/desktop/Cargo.toml` enables `sdl` on mirui and `std` on `app`; `targets/esp32c3/Cargo.toml` keeps both at `default-features = false` and adds the esp-hal stack. Each target's `main.rs` opens a Surface, constructs `App`, then registers the shared composition with `app.compose(root, app::build_ui())`.

### Adding a new target {#adding-a-new-target}

The workspace is meant to grow. To add ESP32-S3, RP2040, STM32, or any other MCU:

1. Copy an existing target as a starting point: `cp -r targets/esp32c3 targets/esp32s3`.
2. Update the new crate's `Cargo.toml` with the right `[package].name` and BSP dependencies.
3. Update `.cargo/config.toml` and `rust-toolchain.toml` for the new target triple and linker script.
4. Adjust `src/main.rs` to talk to the new chip's clocks, SPI, and panel.

Build it with `cargo build -p esp32s3`. Workspace membership is automatic — the glob picks the new directory up on the next `cargo` invocation.

## WGPU configuration {#wgpu-configuration}

`WgpuSurface::new` and `MobileWgpuSurface::new` return initialization errors. Use `builder()` for custom window, device, MSAA, presentation, and GPU cache settings:

```rust
use mirui::prelude::*;
use mirui::surface::wgpu_surface::{PowerPreference, PresentMode, WgpuSurface};

let surface = WgpuSurface::builder()
    .title("Demo")
    .size(640, 480)
    .present_mode(PresentMode::Fifo)
    .power_preference(PowerPreference::LowPower)
    .maximum_frame_latency(2)
    .msaa(Msaa::Samples(4))
    .build()?;
```

The default presentation preference is Mailbox, Immediate, then Fifo; explicit modes must be supported, while `vsync(true/false)` selects `AutoVsync` / `AutoNoVsync` (retaining WGPU's fallback behavior). Frame latency must be nonzero and is a platform-clamped hint, not a guaranteed queue depth. MSAA defaults to `Msaa::Samples(4)` on desktop and `Msaa::Off` on mobile; unsupported counts return an error. Window restoration reuses the selected device and configuration. Render pipelines use the actual attachment sample count.

For a configured mobile host, use `MobileHost::new(title, move |window| MobileWgpuSurface::builder(window).msaa(Msaa::Off).build(), build_app)`. The existing `wgpu_mobile_host(title, build_app)` uses defaults. `SoftwareUploadSurface::builder(window)` exposes the same presentation and power options for software-upload hosts (single-sample because the uploaded image has already been rasterized), alongside `PresentationSurfaceBuilder` (`.scale_policy(...)`, `.present_filter(...)`) and `.framebuffer_budget(...)`.

Presentation pacing is separate from logical updates: configure `AppBuilder::max_fps(60)` (or update at runtime via `App::set_max_fps(...)` or the `FpsLimit` resource) to cap ticks, including idle or failed frames (`std` apps auto-install the monotonic clock and sleep pacing; `no_std` apps supply `.clock(...)` and `.sleep(...)`). Without an explicit cap, native hosts remain uncapped. Desktop window surfaces that support vsync implement `VsyncSurfaceBuilder::vsync(bool)`; Web uses browser animation frames. Neither presentation mode nor a frame cap reduces rendering resolution. `.texture_cache_budget(bytes)` on either GPU surface builder or renderer factory limits retained image uploads, not the window target or glyph cache. Capture and readback can synchronize GPU work and should be excluded from ordinary frame-time measurements.

## Android and iOS {#android-and-ios}

The `android` and `ios` generator templates ask for a rendering path. `wgpu` submits mirui draw commands directly to the platform WGPU surface. `sw` retains one caller-budgeted RGBA framebuffer, rasterizes with the software backend, uploads dirty regions, and uses WGPU only for presentation. Both paths keep the `App`, ECS world, and reactive state alive across native suspend and resume while recreating the platform surface.

```bash
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/android --name hello-mirui-android
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/ios --name hello-mirui-ios
```

Android uses a NativeActivity entry point, builds Rust through `cargo-ndk`, and packages the application with the included Gradle wrapper. iOS generates a Rust static library plus a minimal Xcode application host for simulator and device targets. The generated READMEs contain the required Rust targets and launch commands.

iOS builds require iOS 14 or newer. Set the application's deployment target accordingly; standalone Cargo builds can use `IPHONEOS_DEPLOYMENT_TARGET=14.0`.

The iOS application's `Info.plist` declares one application scene. `MobileHost` attaches the Winit window to that scene before creating or resuming either rendering path. No custom scene delegate or additional application loop is required.

```xml
<key>UIApplicationSceneManifest</key>
<dict>
    <key>UIApplicationSupportsMultipleScenes</key>
    <false/>
    <key>UISceneConfigurations</key>
    <dict>
        <key>UIWindowSceneSessionRoleApplication</key>
        <array>
            <dict>
                <key>UISceneConfigurationName</key>
                <string>Default Configuration</string>
            </dict>
        </array>
    </dict>
</dict>
```

Mobile applications retain their world and renderer state across suspend and resume. Touch contacts are mapped to stable compact pointer IDs for their full lifetime, and a focused `TextInput` opens the native software keyboard while preserving UTF-8 text delivered by native input events. Custom editors attach `TextEditing` and register its View to share editing, focus, and native keyboard behavior.

Software-rendered hosts use native device density within an explicit framebuffer budget. Resize admission is transactional: an allocation or budget failure leaves the last valid framebuffer active. WGPU acquisition recovers once from outdated or lost surfaces and skips transient timeout or occlusion frames. Native memory warnings release reconstructible text, path-placement, offscreen, software-raster, and GPU caches while preserving application state; plugins can release their own caches through `Plugin::on_memory_warning`.

`app.spawn_root()` keeps children inside the current safe area by default; fullscreen content can opt out with `app.spawn_root().ignore_safe_area().id()`. iOS renders against the full drawable while publishing logical safe-area insets separately, so edge-to-edge backgrounds and inset content share one coordinate space.

## Skip the boilerplate {#skip-the-boilerplate}

The same templates this guide walks through by hand are published as a [`cargo-generate`](https://github.com/cargo-generate/cargo-generate) template repository. After installing the tool:

```bash
cargo install cargo-generate
```

Generate a project from any of the templates:

```bash
# Desktop; choose WGPU or SDL when prompted
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/desktop --name hello-mirui

# Single-target ESP32-C3
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/esp32c3 --name hello-mirui-esp32c3

# Multi-target Cargo workspace (shared app + desktop, WebAssembly, ESP32-C3, Android, and iOS targets)
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/workspace --name my-app

# Browser Canvas 2D
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/wasm --name hello-mirui-web

# Android NativeActivity; choose WGPU or software rendering when prompted
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/android --name hello-mirui-android

# iPhone and iPad Xcode project; choose WGPU or software rendering when prompted
cargo generate --git https://github.com/W-Mai/mirui-templates.git templates/ios --name hello-mirui-ios
```

`--name` supplies the generated package name. The generator asks for the mirui version and, where applicable, the rendering backend, then fills the Cargo manifests and source files.

| Template | Targets & Features | Build Notes |
| --- | --- | --- |
| **`templates/workspace`** | Shared `no_std` `app` crate + `desktop`, `wasm`, `esp32c3`, `android`, `ios` | Single `#[compose]` entry shared across every target. |
| **`templates/desktop`** | `wgpu` or `sdl` | SDL builds use `sdl2` `bundled` + `static-link` (requires a C compiler and CMake; no separate system SDL2 package or `LIBRARY_PATH` needed). |
| **`templates/wasm`** | `web-canvas` | Browser Canvas 2D served locally via `trunk`. |
| **`templates/esp32c3`** | Bare-metal `FramebufSurface` (`no_std`) | `quad-aa` and `perf` stay opt-in to minimize flash footprint. |
| **`templates/android`** | `wgpu-android` (`wgpu` or software framebuffer) | NativeActivity + `cargo-ndk` + Gradle wrapper. |
| **`templates/ios`** | `wgpu` (`wgpu` or software framebuffer) | Xcode host for iOS 14+ Simulator and devices. |

Prebuilt test-signed Android APKs and unsigned arm64 iOS Simulator archives are published on every `main` build at [`mirui-templates` `mobile-preview`](https://github.com/W-Mai/mirui-templates/releases/tag/mobile-preview). For full hardware board setups, see [`mirui-examples`](https://github.com/W-Mai/mirui-examples) (`esp32c3-animation`, `esp32c3-chord-prompter`, and `nuttx_demo`).

## Where to go next {#where-to-go-next}

You have a running mirui app. The next steps depend on what you want to build:

- **Add a custom widget** — inspect the built-in widgets and Gallery compositions for rendering, theme integration, typed properties, and animation contracts.
- **Compose a text editor** — [`text-editing.md`](text-editing.md) combines a custom Component, TextEditing, TextInput, and a shared document owned by an application Model.
- **Drive an LCD, touch IC, or 2D DMA engine** — [`porting.md`](porting.md) walks through `FramebufSurface` SPI windows, custom `Surface` + `FramebufferAccess` double buffering, touch/rotary/key events, and `compose_backend!` hardware acceleration.
- **React to state changes declaratively** — [`state-management.md`](state-management.md) covers registered models, model-backed components, typed Views, `Signal<T>`, `Computed<T>`, `Effect`, and DSL bindings.
- **Handle input and notifications** — [`events.md`](events.md) covers typed callbacks, delivery order, and event capacity; [`widget-events.md`](widget-events.md) lists widget input and notifications.
- **Persist user state across runs** — the `persistence_settings` Gallery demo saves Model preferences while keeping preview expansion local to the session. See [Persistence](persistence.md) for field declarations and storage configuration.

The working examples in [`gallery/examples/`](../../gallery/examples/) and [`mirui-examples`](https://github.com/W-Mai/mirui-examples) exercise the same public APIs across desktop, browser, and embedded targets.
