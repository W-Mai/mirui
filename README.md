<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-hero-dark.svg" />
  <img src="docs/assets/readme-hero-light.svg" alt="mirui — the Iris lens demo running at 128×160, 240×240, 390×844 and 1280×800" width="1280" />
</picture>

<div align="center">
  <p><strong>A <code>no_std</code>, ECS-driven UI framework for embedded, mobile, desktop, Linux, and WebAssembly</strong></p>

  <p>Q24.8 fixed-point layout · dirty-region redraw · hot-swappable <code>no_std</code> VM · software, GPU &amp; Web backends</p>

  <p>
    <a href="https://crates.io/crates/mirui"><img src="https://img.shields.io/crates/v/mirui?style=flat-square&amp;logo=rust&amp;color=ce422b" alt="Crates.io" /></a>
    <a href="https://docs.rs/mirui"><img src="https://img.shields.io/docsrs/mirui?style=flat-square&amp;color=3949b8" alt="docs.rs" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/crates/l/mirui?style=flat-square&amp;color=00a38c" alt="License: MIT" /></a>
    <a href="#feature-flags"><img src="https://img.shields.io/badge/no__std-alloc-3949b8?style=flat-square" alt="no_std + alloc" /></a>
    <a href="Cargo.toml"><img src="https://img.shields.io/badge/MSRV-1.85-2479c4?style=flat-square" alt="MSRV 1.85" /></a>
  </p>

  <p>
    <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <a href="https://mirui.rs/">Live Gallery</a>
    · <a href="https://mirui.rs/docs/playground/">Playground Studio</a>
    · <a href="https://mirui.rs/docs/">Manual</a>
    · <a href="#quick-start">Quick Start</a>
    · <a href="#architecture--targets">Architecture</a>
    · <a href="#dynamic-modules--live-previews-mircc--mirvm">Dynamic Modules</a>
    · <a href="#live-gallery--examples">Examples</a>
    · <a href="#feature-flags">Features</a>
    · <a href="#documentation">Docs</a>
  </p>
</div>

> The hero artwork above is the **Iris** demo — one component tree rendered by mirui at `128×160`, `240×240`, `390×844`, and `1280×800`.

---

## Quick Start

Add `mirui` to `Cargo.toml`:

```toml
[dependencies]
mirui = { version = "0.61", features = ["sdl"] }
```

```rust
use mirui::prelude::*;
use mirui::surface::sdl::SdlSurface;
use mirui::ui::widgets::{ParagraphStyle, Text};

fn main() {
    let backend = SdlSurface::new("hello mirui", 480, 320);
    let mut app = App::new(backend);
    app.with_default_widgets().with_default_systems();

    // Root fills the viewport with Surface background and Stack + Stretch layout by default.
    let root = app.spawn_root().id();
    app.compose(root, build_root());
    app.run();
}

#[compose]
fn build_root() {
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
```

- `mirui::prelude` exports `App`, layout types, `Color` / `Dimension` / `Fixed`, ECS roles, theme tokens, and authoring macros. Surface backends, plugins, and widget kinds remain on their canonical module paths.
- `#[compose]` builds a stack-held composition executed via `app.compose(root, build_root())`. Inside a `ui!` tree, invoke another compose function directly (`status_row(model, "ready")`), or via `ui!(status_row(model, "ready"))` inside a composition body.
- Enable `sync` when sharing textures, pixel guards, byte sources, or immutable cache handles across threads. See [`docs/shared-textures.md`](docs/shared-textures.md).

---

## Architecture & Targets

<p align="center">
  <img src="docs/assets/readme-architecture.svg" alt="mirui architecture: a retained ui! component tree flows through ECS SystemSlot scheduling, Q24.8 fixed-point Flexbox layout, dirty-region diffing, and unified DrawCommand emission to MCU, NuttX, Linux, Desktop, Mobile, and WebAssembly targets" width="1200" />
</p>

- **`no_std` + `alloc` core** — runs on bare-metal MCUs (ESP32-C3, STM32) with no FPU required.
- **Q24.8 fixed-point pipeline** — Flexbox, absolute positioning, hit testing, HiDPI scaling, and dirty-region partial refresh share integer geometry.
- **Subpixel rendering & shaped typography** — scanline coverage anti-aliasing on arbitrary `Path`s, SDF / 2×2 supersample fast paths for transformed quads, plus bounded Unicode/bidi/curved-path layout via [TextFlow](https://github.com/W-Mai/textflow).
- **Zero-`World` application API** — declarative `ui!` DSL (powered by [xrune](https://github.com/W-Mai/xrune)), typed `#[model]` / `#[view]` hooks, and ordered ECS `SystemSlot` scheduling.
- **Dual-mode dynamic UI (`mircc` + `mirvm`)** — compile the exact same Rust UI source either statically into firmware (AOT) or into self-contained `.mirx` bytecode modules executed inside a `#![no_std]` zero-steady-state-allocation sandbox with atomic hot-swap.

### Backends

| Target | Host / OS | Backend / Feature |
| --- | --- | --- |
| **Bare-metal MCU** | RISC-V (ESP32-C3), ARM Cortex-M | `FramebufSurface` (`default-features = false`) |
| **RTOS** | NuttX (e.g. 1.28″ round 240×240) | `nuttx` |
| **Embedded Linux** | Headless fbdev / KMS-DRM | `linux-fb` / `linux-drm` |
| **Desktop** | macOS, Linux, Windows | `sdl`, `sdl-gpu`, `wgpu` |
| **Mobile** | Android, iOS | `wgpu`, `wgpu-android`, or software rasterizer |
| **Browser** | WebAssembly | `web-canvas` (+ `web-audio`) |

See [`docs/quickstart.md`](docs/quickstart.md) for mobile, ESP32-C3, and multi-target workspace setup, and [`docs/backend-targets.md`](docs/backend-targets.md) for backend details.

### Hybrid Routing (`compose_backend!`)

Route selected command classes through hardware accelerators while sharing one output target:

```rust
use mirui_macros::compose_backend;

compose_backend! {
    pub struct Hybrid {
        sw: SwRenderer,
        blitter: DmaBlitEngine,
    }
    route {
        default => sw,
        blit => blitter,
    }
}

let renderer = Hybrid::new(sw_renderer, dma_blitter);
```

The `default` field owns the target; routed fields implement `RenderEngine<Target>` with begin/end barriers around submission. See [`docs/backend-fallback.md`](docs/backend-fallback.md) and `gallery/examples/backends/compose_backend_dsl.rs`.

---

## Live Gallery & Examples

Try interactive browser demos at [mirui.rs](https://mirui.rs/), edit and hot-reload multi-file `.mirx` projects right in the browser with [Playground Studio](https://mirui.rs/docs/playground/) (including the 2.5D **Flight PID Deck** and live `v1 ⇄ v2` **Telemetry HUD** hot-swap), or launch native builds from the workspace:

| Demo | Focus | Native Command |
| --- | --- | --- |
| **Iris** | Adaptive single-tree UI across 4 screen sizes | `cargo run -p gallery --example iris_demo --release --features wgpu` |
| **Orbit Console** | Multi-panel telemetry dashboard | `cargo run -p gallery --example orbit_console_demo --release --features wgpu` |
| **Glass Light Toggle** | Interactive glass shader, drag & keyboard controls | `cargo run -p gallery --example glass_light_toggle_demo --release --no-default-features --features sdl-gpu` |
| **Pixel Flight** | Layered MIRX sprite-stack flight game | `cargo run -p gallery --example pixel_flight_demo --release --no-default-features --features wgpu,pixel-flight` |
| **Flux Run** | Fixed-point magnetic-tether harbor salvage game | `cargo run -p gallery --example flux_run_demo --release --no-default-features --features wgpu,flux-run` |
| **Continuum** | Zero-float procedural 12-world highway & 8 depth styles | `cargo run -p gallery --example continuum_demo --release --no-default-features --features wgpu,continuum` |

### ESP32-C3 Hardware Demos

[mirui-examples](https://github.com/W-Mai/mirui-examples) hosts ready-to-flash ESP32-C3 demos (`cargo run --release --features demo-XXX --no-default-features`):

`demo-threebody` (default) · `demo-particles` · `demo-subpixel` · `demo-shapes` · `demo-butterfly` · `demo-coverflow` · `demo-flipcard` · `demo-gesture` · `demo-widgets` · `demo-hidpi-downscale` · `demo-hidpi-upscale`

---

## Built with mirui

<!-- showcase:start -->
<p>
  <a href="https://github.com/ai-maker-lab/HachimoDock"><img src="docs/assets/showcase/hachimodock.svg" width="49%" alt="HachimoDock — ESP32-P4 AI Agent desktop companion (480×640 · keys &amp; joystick)." /></a>
  <a href="https://github.com/zzxzzk115/cardputer-zero-pixel-flight"><img src="docs/assets/showcase/cardputer-zero-pixel-flight.svg" width="49%" alt="Cardputer Zero Pixel Flight — Tilt-controlled Pixel Flight on M5Stack Cardputer Zero (320×170)." /></a>
  <a href="https://github.com/smart-foundation/mirui-kit"><img src="docs/assets/showcase/mirui-kit.svg" width="49%" alt="mirui-kit — Desktop-class #![no_std] UI kit, file manager &amp; Studio prototype." /></a>
  <a href="https://github.com/tricorelife/mirui-atk-dnesp32s3"><img src="docs/assets/showcase/mirui-atk-dnesp32s3.svg" width="49%" alt="ATK-DNESP32S3 — no_std Rust firmware on ALIENTEK ESP32-S3 (8 MB PSRAM)." /></a>
  <a href="https://github.com/W-Mai/howff"><img src="docs/assets/showcase/howff.svg" width="49%" alt="Howff — R36S handheld game launcher &amp; Wi-Fi Direct nearby netplay UI." /></a>
</p>
<!-- showcase:end -->

---

## Authoring: DSL, Models & ECS

<p align="center">
  <img src="docs/assets/readme-reactivity.svg" alt="mirui two-channel reactivity: registered #[model] and owned child state drive $ bindings and #[view] watch selectors, while @ layout queries evaluate responsive geometry, converging into bounded dirty-rect redraws" width="1200" />
</p>

### `ui!` DSL & Layout Queries (`@`)

```rust
#[compose]
fn dashboard(items: &[Item], show_footer: bool) {
    ui! {
        Column (container: true, grow: 1.0) {
            Text (
                "Adaptive title",
                font_size: @width {
                    if width < Fixed::from_int(520) { 18_u16 } else { 30_u16 }
                },
                padding: @(width, height) {
                    Padding::all(width.min(height) / 24)
                }
            )
            // Enchants attach extra ECS components to the spawned entity
            View (width: 16, height: 16) [
                PhysicsBody { position: Fixed::ZERO },
                Velocity(Fixed::ONE),
            ]
            walk items.iter() with item {
                Text (item.name, bg_color: item.color)
            }
            if show_footer {
                Text ("visible")
            }
        }
    };
}
```

- `$` binds signal-driven state; `@` binds layout-responsive geometry (`width` / `height` from the nearest `container: true` ancestor, or `id(name).width` / `@id(stage).width as stage_width { ... }`). Up to 4 dependencies are stored inline and verified at compile time.
- Integer literals in attributes (`height: 40`) coerce to `Fixed` / `Dimension` via `Into`.

<details>
<summary>Common widget attributes</summary>

| Attribute | Type | Notes |
| --- | --- | --- |
| `bg_color` / `text_color` / `border_color` | `Color` or `ColorToken` | Solid color or theme token |
| `text` | `&str` | Text-bearing widgets |
| `border_radius` / `border_width` | `Fixed` | Subpixel-accurate |
| `width` / `height` | `Dimension` | `Px`, `Percent`, `Auto`, `Content` |
| `grow` / `shrink` | `f32` | Flex factors |
| `direction` / `justify` / `align` | `FlexDirection` / `JustifyContent` / `AlignItems` | Flex axis layout |
| `padding` / `gap` | `Padding` / `Fixed` | Inner spacing |
| `position` / `left` / `top` | `Position` / `Dimension` | `Flex` or `Absolute` |
| `src` | `ImageSource` | Texture token, `Path`, or `IconAsset` |

</details>

### Models, Views & Owned Children

`#[model]` registers reactive application state; `#[observe]` marks small fields watched by `$` expressions; `model!(T)` passes a registered instance without exposing handle internals:

```rust
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model]
struct Counter {
    #[observe]
    value: i32,
}

#[model]
impl Counter {
    fn increment(&mut self) { self.value += 1; }
}

#[compose]
fn counter_panel(counter: model!(Counter)) {
    ui! {
        Row {
            Button (text: "+") on Tap { counter.increment(); }
            Text (text: ${ format!("count: {}", counter.value()) })
        }
    };
}

fn install_counter<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, root: Entity) {
    let counter = app.add_model(Counter { value: 0 }).finish();
    app.compose(root, counter_panel(counter));
}
```

- Attach models to entities with `#[component]` and consume them in typed `#[view(component = T)]` paint/attach/input/system hooks (`watch(...)`, `view().with_systems([...])`).
- Nest child state with `child: model!(owned Child)`: one registration, single-tree atomic notifications, and preserved field identity across data replacement.
- Mutable model methods returning `Result<T, E>` discard pending notifications and effects on `Err`.
- Deep dives: [State management](docs/state-management.md) · [Model collections](docs/model-collections.md) · [Events & callbacks](docs/events.md) · [Composition](docs/composition.md).

### ECS Systems & Queries

```rust
use mirui::prelude::*;

#[component]
struct PhysicsBody { position: Fixed }

#[component]
struct Velocity(Fixed);

struct MotionStep(Fixed);

#[system(order = Animation)]
fn physics_system(step: res!(MotionStep), bodies: query!(mut PhysicsBody, optional Velocity)) {
    for (body, velocity) in bodies {
        if let Some(velocity) = velocity {
            body.position += velocity.0 * step.0;
        }
    }
}
```

System parameters declare roles via `model!`, `res!`, `query!`, and `commands!`. `query!` supports iteration and generation-checked point lookups (`rows.get(entity)`). `SystemSlot` defines standard execution order (`SimInput`, `DeltaTime`, `InteractionState`, `Animation`, `Timer`, `ScrollInertia`, `LazyList`, `TabPages`, `Normal`, `PreRender`).

---

## UI Essentials & Plugins

### Theme, Images & ScrollView

```rust
// Editable palette with automatic WidgetState (Hovered / Pressed / Error / Disabled) overlays
let theme = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200));
app.register_theme(theme);
app.set_theme("ocean").unwrap();
```

```rust
// Images & vector icons scale on the fly without per-frame command allocation;
// Scroll derives bounds from retained layout with inertia, bounce & nested chaining.
ui! {
    Scroll (grow: 1.0) {
        Image ("avatar")
        Image (src: ICON_HOME, color: ColorToken::Primary, viewbox: 24)
        walk items.iter() with item {
            Text (item.label, height: 60, bg_color: item.color)
        }
    }
};
```

### Animation & Timers

```rust
use mirui::anim::{Spring, SpringConfig};

let mut spring = Spring::new(SpringConfig::new(220, 0.3), Fixed::ZERO);
spring.target(Fixed::from_int(100));

#[animate(component = AnimateOpacity)]
fn apply_opacity(value: motion!(), opacity: component!(mut Opacity)) {
    opacity.0 = value;
}

#[timer(every = 1_000)]
fn advance(counter: model!(Counter)) {
    counter.increment();
}
```

Register with `app.add_system(AnimateOpacity::system())` and `app.add_timer(advance::timer(counter))`. Multi-touch pinch/rotate gestures and scripted `SimAction` tests are built in; see [`docs/scrolling.md`](docs/scrolling.md) and [`docs/typography.md`](docs/typography.md).

### Built-in Plugins

| Plugin | Inserts |
| --- | --- |
| `StdInstantClockPlugin` | `MonoClock` resource (`std`) |
| `PerfReportPlugin` | `SystemPerfSnapshot`, `PerfResetFlag`, `on_timing` hook |
| `FpsSummaryPlugin` | `on_timing` hook (operation wall time, phase time, callback cadence) |
| `InputFeedbackPlugin` | `InputFeedback` resources, cursor + rotary systems/views, `on_event` & `pre_render` hooks |
| `AudioPlugin` (`audio`) | `AudioHandle`, `AudioStateSignal`, lifecycle & frame hooks |

Custom plugins implement `mirui::app::plugin::Plugin`.

---

## Dynamic Modules & Live Previews (`mircc` + `mirvm`)

<p align="center">
  <img src="docs/assets/readme-mirvm.svg" alt="mirui dual-mode dynamic modules: a single Rust source with #[model(export)], #[compose(export)], #[preview], and mirvm.toml compiles either statically via mirui-macros or through miril and mircc into a self-contained .mirx bundle executed by the no_std mirvm sandbox with atomic hot-swap and browser WebAssembly Studio previews" width="1200" />
</p>

`mircc` and `mirvm` bring hot-swappable, sandboxed dynamic UI to embedded and desktop Rust without leaving the mirui authoring model:

- **Dual-mode single source** — one module written with `#[model(export)]`, `#[compose(export)]`, `#[system(..., export)]`, `#[timer(..., export)]`, `style!`, and `ui!` compiles statically into firmware via `mirui-macros` or into `MRVM` bytecode via `mircc`. Both paths share the `miril` frontend and deterministic `mirui-schema` ABI fingerprint.
- **`#![no_std]` zero-steady-state-alloc sandbox** — `mirvm` runs a single-pass bytecode verifier, enforces instruction and stack budgets with zero `unsafe`, and isolates mount faults (`mirvm::mount` renders a non-panicking fault box instead of taking down host firmware).
- **Atomic hot-swap with state preservation** — reloading a `.mirx` module atomically replaces its UI trees, systems, and timers while preserving live `#[model]` field state across compatible schemas, enabling OTA skin/feature updates without resetting user state.
- **Self-contained `.mirx` bundles & extension seams** — `mirvm.toml` packages multi-file Rust sources alongside fonts, images, vectors, i18n tables, and extension assets (such as 2.5D `SpriteStack` models) into one `.mirx` file, auto-generating typed `mod assets;` constants. Extensions plug in without hand-written glue via `#[mirui::native(commands(...))]`, `mirui::ecs::DeferredCommands`, and `ModuleResourcesPlugin::with_asset::<A>()`.
- **First-class `#[preview]` & browser Studio** — `#[preview(name, size, theme)]` drives headless simulation tests and multi-variant previews alike; the full `mircc` + `mirvm` stack runs compiled to WebAssembly in [Playground Studio](https://mirui.rs/docs/playground/) with multi-file editing, 2D/3D layer inspection, live State/Theme injection, and `.mirx` export.

```rust
// 1. Author once (compiles both AOT and via `mircc` into `hud.mirx`):
#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (padding: 14, gap: 10, bg_color: ColorToken::Surface) {
            Text (font_size: 28, ${ format_args!("{} RPM", state.rpm()) })
            Button ("+400 RPM") on Tap { state.rev(400); }
        }
    }
}

#[preview(name = "HUD · Dark", size = (440, 260), theme = "dark")]
pub fn hud_preview(state: model!(Telemetry)) -> Entity {
    ui! { panel(state) }
}
```

```rust
// 2. Host mounts the `.mirx` bundle with zero `World` boilerplate:
use mirvm::ModuleResourcesPlugin;

app.add_plugin(
    ModuleResourcesPlugin::new()
        .with_native_api::<SpriteStackApi>()
        .with_asset::<SpriteStackAssets>()
        .with_watched_file("hud", "hud.mirx"), // or `.with_mirx("hud", include_bytes!("hud.mirx").as_slice())`
);

// Inside any `#[compose]` tree — hot-reloads in place while keeping `Telemetry::rpm`:
ui! {
    Column (grow: 1.0) {
        mirvm::mount("hud::panel")
    }
};
```

<details>
<summary>Dynamic module crate architecture</summary>

| Crate | Responsibility | Target |
| --- | --- | --- |
| **`mirui-schema`** | Stable numeric IDs for widgets, styles, events, tokens, icons, `schema_abi_fingerprint()`, and native `ApiCatalog` wire format | `#![no_std]` |
| **`miril`** | Shared `syn` + `xrune` frontend, HIR/name resolution, `ApiCatalog`-driven type inference, and THIR lowering for AOT & VM | Host / build |
| **`mircc`** | Safe Rust-subset compiler (`mircc::Compiler` & CLI) emitting verified `MRVM` bytecode, `#[preview]` tables, and typed `.bind.rs` | `std` & `wasm32` |
| **`mirvm`** | Single-pass bytecode verifier, native linker, `ModuleResourcesPlugin`, `mirvm::mount`, and per-`World` `VmRuntime` | `#![no_std]` + `alloc` |
| **`mirx`** | Checked binary container bundling `MODULE` bytecode with `FONT`, `IMAGE`, `FRAMES`, `VECTOR`, `META` (i18n), and extension chunks | `#![no_std]` |

</details>

See [`docs/dynamic-modules.md`](docs/dynamic-modules.md) for the full compiler subset, host binding, and OTA workflow.

---

## MIRX Assets & Sprite Stack

<p align="center">
  <img src="docs/assets/readme-mirx.svg" alt="MIRX checked media pipeline: gen-mirx encodes images, fonts, and tile frames into checked MIRX containers planned under DecodeRequest for zero-copy flash borrowing and caller-owned workspace playback" width="1200" />
</p>

`mirx` is the checked binary container behind both static media (`IMAGE`, `FONT`, `FRAMES`) and self-contained dynamic UI packages (`MODULE` + extension chunks), supporting RAW (zero-copy borrowed), native pixel, RLE, LZ4, reversible frequency, and quantized frequency coding with explicit `DecodeRequest` memory, alignment, and cache contracts:

```sh
cargo xtask gen-mirx image  --in logo.png --out logo.mirx --format rgba8888 --coding frequency-quantized --quality 75
cargo xtask gen-mirx frames --in frame-000.png --in frame-001.png --out animation.mirx --format rgba8888 --tile 32x32
```

<details>
<summary>Explicit flash, DMA alignment &amp; cache-boundary CLI options</summary>

```sh
cargo xtask gen-mirx image --in logo.png --out logo.mirx --format rgba8888 \
  --coding frequency-quantized --quality 75 --input-memory flash \
  --output-align 64 --stride-multiple 64 --output-memory shared-noncoherent \
  --workspace-align 64 --workspace-memory shared-coherent

cargo xtask gen-mirx frames --in frame-000.png --in frame-001.png --out animation.mirx \
  --format rgba8888 --tile 32x32 --input-align 64 --input-memory flash \
  --output-align 64 --stride-multiple 64 --output-memory shared-noncoherent \
  --workspace-align 64 --workspace-memory shared-coherent
```

</details>

```rust
use mirui::render::texture::{MirxTextureOptions, Texture};
use mirx::types::ByteAlignment;

let options = MirxTextureOptions::new()
    .with_base_alignment(ByteAlignment::new(64).unwrap())
    .with_plane_alignment(ByteAlignment::new(64).unwrap())
    .with_stride_multiple(64);
let texture = Texture::from_mirx_with(include_bytes!("logo.mirx"), options)?;
```

- **Zero-allocation playback & fonts**: `Texture::plan_mirx`, `MirxFramesPlan::open` / `MirxFramesSession::present`, and `MirxFontProvider::from_mirx_with_storage` bind caller-owned static buffers once and return borrowed rasters without hidden per-frame or per-glyph allocations.
- **2.5D Sprite Stack**: [`extensions/sprite-stack`](extensions/sprite-stack) renders layered MIRX and procedural `SolidStack` models in [`Pixel Flight`](gallery/pixel-flight), [`Flux Run`](gallery/flux-run), and [`Continuum`](gallery/continuum).
- **Contact-sheet tool**: `cargo run -p gallery --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm`.

---

## Performance & Diagnostics

<p align="center">
  <img src="docs/assets/readme-performance.svg" alt="ESP32-C3 160 MHz no-FPU benchmark chart showing ~13 ms (~77 FPS) for Three-body widgets with dirty rects and ~52 ms (~19 FPS) for Cover-flow 3D quads alongside opt-in Perfetto span tracing" width="1200" />
</p>

ESP32-C3 (RV32IMC 160 MHz, no FPU) + ST7735S 128×128 SPI:

| Demo | Frame Avg | FPS | Notes |
| --- | --- | --- | --- |
| Three-body (widgets + dirty rect) | ~13 ms | ~77 | `quad-aa` off; partial refresh |
| Cover-flow (3D quad transforms) | ~52 ms | ~19 | `default-features = false` |

- **Demand-driven timing**: collection runs only when requested by `FpsSummaryPlugin`, `BudgetReportPlugin`, an active trace capture, or `app.request_timings(true)` — zero clock cost otherwise.
- **Perfetto span export**: annotate with `mirui::trace_span!("name")` or `#[mirui::trace_fn("name")]`, collect via `PerfReportPlugin` or `mirui::core::perf::Capture`, and export Chrome trace JSON (`PerfReportPlugin::with_perfetto_writer` on `std`, or `tools/esp-trace.py` on ESP32). See [`docs/timing-diagnostics.md`](docs/timing-diagnostics.md).

---

## Feature Flags

Default features are `["quad-aa", "log-stderr"]`. Bare-metal MCU targets should set `default-features = false`.

| Feature | Adds |
| --- | --- |
| `quad-aa` *(default)* | Anti-aliased 3D-transformed quads (Fixed64 SDF on `std`; 2×2 supersample on `no_std`) |
| `std` | Standard library clock and host integrations |
| `sdl` / `sdl-gpu` | Desktop SDL2 CPU framebuffer / SDL2 GPU + Lyon path tessellation |
| `wgpu` / `wgpu-android` | Cross-platform GPU renderer (`wgpu` + `winit`) |
| `web-canvas` | WebAssembly HTML Canvas backend |
| `linux-fb` / `linux-drm` | Headless Linux framebuffer / KMS-DRM with `evdev` input |
| `nuttx` | NuttX RTOS framebuffer and syslog backend |
| `audio` / `sdl-audio` / `web-audio` | Integer PCM mixer, static scores, and SDL/Web Audio sinks |
| `persistence` | `serde` + `postcard` state persistence |
| `sync` | Thread-safe textures, pixel guards, byte sources, and cache handles |
| `perf` | Fine-grained performance trace counters |
| `log-max-level-*` / `log-bridge` / `tracing-bridge` | Compile-time log DCE caps and `log`/`tracing` bridges |

---

## Documentation

| Area | Guides |
| --- | --- |
| **Getting Started** | [Quick Start](docs/quickstart.md) · [Built-in Widgets](docs/widgets.md) · [Composition](docs/composition.md) · [Surface Sizing](docs/surface-sizing.md) |
| **State & Events** | [State Management](docs/state-management.md) · [Model Collections](docs/model-collections.md) · [Events](docs/events.md) · [Widget Events](docs/widget-events.md) · [Resources](docs/resources.md) · [Persistence](docs/persistence.md) |
| **UI, Effects & Text** | [Effects, Blur & 3D](docs/effects-3d.md) · [Vector Drawing & Icons](docs/vector-drawing.md) · [Theming & I18n](docs/theming-i18n.md) · [Typography & Text Paths](docs/typography.md) · [Text Editing](docs/text-editing.md) · [Scrolling](docs/scrolling.md) · [Navigation](docs/navigation.md) · [Clipboard](docs/clipboard.md) |
| **Media & Extensions** | [MIRX Media Assets](docs/mirx-media.md) · [Dynamic Modules (`mirvm` & `mircc`)](docs/dynamic-modules.md) · [2.5D Sprite Stack](docs/sprite-stack.md) · [Audio & PCM Mixing](docs/audio.md) · [Shared Textures](docs/shared-textures.md) |
| **Backends & Tooling** | [Backend Targets](docs/backend-targets.md) · [Backend Fallback](docs/backend-fallback.md) · [Porting](docs/porting.md) · [Timing Diagnostics](docs/timing-diagnostics.md) · [Headless Testing](docs/testing.md) · [Logging & Features](docs/logging-features.md) |
| **Contributing** | [CI & Verification Guide](docs/ci.md) |

---

## Development Checks

```sh
cargo xtask ci --list   # list selectable checks
cargo xtask ci          # run the full verification suite
```

See [`docs/ci.md`](docs/ci.md) for test groups, prerequisites, and parallel workflow execution.

## License

MIT
