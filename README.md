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
    · <a href="https://mirui.rs/playground/">Playground Studio</a>
    · <a href="https://mirui.rs/docs/">Manual</a>
    · <a href="https://mirui.rs/llm.txt">llm.txt</a>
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
mirui = { version = "0.65", features = ["sdl"] }
```

```rust
use mirui::prelude::*;
use mirui::surface::sdl::SdlSurface;
use mirui::ui::widgets::{ParagraphStyle, Text};

fn main() -> Result<(), mirui::surface::sdl::SdlSurfaceError> {
    let backend = SdlSurface::new("hello mirui", 480, 320)?;
    let mut app = App::new(backend);

    // Root fills the viewport with Surface background and Stack + Stretch layout by default.
    let root = app.spawn_root().id();
    app.compose(root, build_root());
    app.run();
    Ok(())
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

- `mirui::prelude` exports `App`, `FramebufSurface` / `BandSurface`, layout types, `Color` / `Dimension` / `Fixed`, built-in icons, ECS roles, theme tokens, `KeyboardFocusPlugin` / `KeymapPlugin`, workbench widgets (`CodeEditor`, `SplitPane`, `Table`, `Popover`, `Scrollbar`, `TreeGuides`, `Divider`, `Spinner`, `HelpBar`), and authoring macros. Platform surface backends, optional plugins, and core controls (`Text`, `Button`, `Slider`, `TextInput`, `LazyList`) remain on their canonical module paths.
- Use `App::builder(backend).config(AppConfig::mcu_standard())` (or `AppConfig::desktop()`, which defaults to a lazy 64 MiB offscreen pool on `std`) to configure renderer mode (`.affine()` / `.projective()`), font caches, clocks, plugins, and budgets; default systems and the `std` monotonic clock are installed automatically. Drive low-power loops cleanly with `App::try_step() -> Result<StepOutcome, RenderError>`.
- `#[compose]` builds a stack-held composition executed via `app.compose(root, build_root())`. Inside a `ui!` tree, invoke another compose function directly (`status_row(model, "ready")`), or via `ui!(status_row(model, "ready"))` inside a composition body.
- Enable `sync` when sharing textures, pixel guards, byte sources, or immutable cache handles across threads. See [`docs/en/shared-textures.md`](docs/en/shared-textures.md).

---

## Architecture & Targets

<p align="center">
  <img src="docs/assets/readme-architecture.svg" alt="mirui architecture: a retained ui! component tree flows through ECS SystemSlot scheduling, Q24.8 fixed-point Flexbox layout, dirty-region diffing, and unified DrawCommand emission to MCU, NuttX, Linux, Desktop, Mobile, and WebAssembly targets" width="1200" />
</p>

- **`no_std` + `alloc` core** — runs on bare-metal MCUs (ESP32-C3, STM32) with no FPU required.
- **Q24.8 fixed-point pipeline** — Flexbox, absolute positioning, hit testing, HiDPI scaling, and dirty-region partial refresh share integer geometry.
- **Subpixel rendering & shaped typography** — scanline coverage anti-aliasing on arbitrary `Path`s, SDF / 2×2 supersample fast paths for transformed quads, plus bounded Unicode/bidi/curved-path layout via [TextFlow](https://github.com/W-Mai/textflow).
- **Declarative typed application API** — `ui!` DSL (powered by [xrune](https://github.com/W-Mai/xrune)), typed `#[model]` / `#[view]` / `#[system]` roles, and ordered ECS `SystemSlot` scheduling.
- **Dual-mode dynamic UI (`mircc` + `mirvm`)** — compile the exact same Rust UI source either statically into firmware (AOT) or into self-contained `.mirx` bytecode modules executed inside a `#![no_std]` zero-steady-state-allocation sandbox with atomic hot-swap.

### Backends

| Target | Host / OS | Backend / Feature |
| --- | --- | --- |
| **Bare-metal MCU** | RISC-V (ESP32-C3), ARM Cortex-M | `FramebufSurface` / `BandSurface` (`default-features = false`) |
| **RTOS** | NuttX (e.g. 1.28″ round 240×240) | `nuttx` |
| **Embedded Linux** | Headless fbdev / KMS-DRM | `linux-fb` / `linux-drm` |
| **Desktop** | macOS, Linux, Windows | `sdl`, `sdl-gpu`, `wgpu`, `softbuffer` |
| **Mobile** | Android, iOS | `wgpu`, `wgpu-android`, or software rasterizer |
| **Browser** | WebAssembly | `web-canvas` (+ `web-audio`) |
| **Terminal (TUI)** | macOS, Linux, Windows TTY & Headless | `crossterm` / `tui` |

See [`docs/en/quickstart.md`](docs/en/quickstart.md) for mobile, ESP32-C3, and multi-target workspace setup, and [`docs/en/backend-targets.md`](docs/en/backend-targets.md) for backend details.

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

The `default` field owns the target; routed fields implement `RenderEngine<Target>` with begin/end barriers around submission. See [`docs/en/backend-fallback.md`](docs/en/backend-fallback.md) and `gallery/examples/backends/compose_backend_dsl.rs`.

---

## Live Gallery & Examples

Try interactive browser demos at [mirui.rs](https://mirui.rs/), edit and hot-reload multi-file `.mirx` projects right in the browser with [Playground Studio](https://mirui.rs/playground/) (including the adaptive **Pace** watch, 2.5D **Flight PID Deck**, Web Audio **Chimes**, live `v1 ⇄ v2` **Telemetry HUD** hot-swap, `Format ui!`, and protocol-only **Web Serial / WebHID / Web BLE Live-Link**), or launch native builds from the workspace:

| Demo | Focus | Native Command |
| --- | --- | --- |
| **Iris** | Adaptive single-tree UI across 4 screen sizes | `cargo run -p gallery --example iris_demo --release --features wgpu` |
| **Orbit Console** | Multi-panel telemetry dashboard | `cargo run -p gallery --example orbit_console_demo --release --features wgpu` |
| **Workbench** | Multi-pane `SplitPane`, `Table`, `TreeGuides`, `Popover`, `Scrollbar` & `HelpBar` | `cargo run -p gallery --example workbench_demo --release --features wgpu` |
| **Material Studio** | System dark/light theme, `Disclosure`, `NumberInput`, `Select`, `ColorPicker`, `ContextMenu`, `FloatingPanel`, `Dialog`, `Tooltip`, Undo/Redo & `View::with_intrinsic_size` | `cargo run -p gallery --example material_studio_demo --release --features softbuffer` |
| **Code Editor** | Multi-line `CodeEditor` with syntax `spans`, LSP undercurl & IME | `cargo run -p gallery --example code_editor_demo --release --features wgpu` |
| **TUI Showcase** | 3-tab terminal workbench (`HalfBlock` / `Braille` / `Kitty` / inline viewport) | `cargo run -p gallery --no-default-features --features crossterm --example tui_showcase` |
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
<p align="center">
  <a href="https://mirui.rs/#showcase"><img src="docs/assets/showcase/marquee-en.svg" width="100%" alt="Built with mirui — HachimoDock, Howff, Cardputer Zero Pixel Flight, ATK-DNESP32S3, AIGO-RS, ESP32-S3 Five-UI, ESP32-S3 1.85C, mirui-live, P0NIC, Reflow, The Other Knock, PALINODE, Su, ICU" /></a>
</p>
<p align="center">
  <sub><a href="https://github.com/ai-maker-lab/HachimoDock">HachimoDock</a> · <a href="https://github.com/W-Mai/howff">Howff</a> · <a href="https://github.com/zzxzzk115/cardputer-zero-pixel-flight">Cardputer Zero Pixel Flight</a> · <a href="https://github.com/tricorelife/mirui-atk-dnesp32s3">ATK-DNESP32S3</a> · <a href="https://github.com/PushTracer/aigo-rs">AIGO-RS</a> · <a href="https://github.com/izumkineno/esp32s3-five-ui-comparison">ESP32-S3 Five-UI</a> · <a href="https://github.com/izumkineno/esp32-ws-driver-mirui">ESP32-S3 1.85C</a> · <a href="https://github.com/W-Mai/mirui-live">mirui-live</a> · <a href="https://github.com/W-Mai/P0NIC">P0NIC</a> · <a href="https://github.com/W-Mai/reflow">Reflow</a> · <a href="https://github.com/W-Mai/the-other-knock">The Other Knock</a> · <a href="https://github.com/W-Mai/palinode">PALINODE</a> · <a href="https://github.com/FrostMiKu/su">Su</a> · <a href="https://github.com/W-Mai/icu">ICU</a></sub>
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
        Column (grow: 1.0) {
            Text (
                "Adaptive title",
                font_size: @parent.width {
                    if parent.width < Fixed::from_int(520) { 18_u16 } else { 30_u16 }
                },
                padding: @(parent.width, parent.height) {
                    Padding::all(parent.width.min(parent.height) / 24)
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

- `$` binds signal-driven state; `@` binds layout-responsive geometry (`width` / `height` of the node itself, `parent.width` / `parent.height` of its direct parent, or `id(name).width` / `@id(stage).width as stage_width { ... }`). Up to 4 dependencies are stored inline and verified at compile time.
- Integer literals in attributes (`height: 40`) coerce to `Fixed` / `Dimension` via `Into`.

<details>
<summary>Common widget attributes</summary>

| Attribute | Type | Notes |
| --- | --- | --- |
| `bg_color` / `text_color` / `border_color` | `Color` or `ColorToken` | Solid color or theme token |
| `outline` | `(Color / ColorToken, Fixed)` | Zero-reflow post-children selection / focus outline |
| `text` / `spans` | `&str` / `TextSpan` slice | Plain or inline styled text (bold, italic, dim, strikethrough, colored LSP undercurl) |
| `border_radius` / `border_width` | `Fixed` | Subpixel-accurate |
| `width` / `height` | `Dimension` | `Px`, `Percent`, `Em`, `Auto`, `Content` |
| `grow` / `shrink` | `Fixed` | Flex factors |
| `direction` / `justify` / `align` | `FlexDirection` / `JustifyContent` / `AlignItems` | Flex axis layout |
| `padding` / `gap` | `Padding` / `Dimension` | Inner spacing |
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
- Deep dives: [State management](docs/en/state-management.md) · [Model collections](docs/en/model-collections.md) · [Events & callbacks](docs/en/events.md) · [Composition](docs/en/composition.md).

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

System parameters declare roles via `model!`, `res!`, `query!`, and `commands!`. `#[component(require(...))]` enforces same-entity companion components and constrained properties with compile-time cycle diagnostics. `query!` supports iteration and generation-checked point lookups (`rows.get(entity)`). `SystemSlot` defines standard execution order (`SimInput`, `DeltaTime`, `InteractionState`, `Animation`, `Timer`, `ScrollInertia`, `LazyList`, `TabPages`, `Normal`, `PreRender`).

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

let mut spring = Spring::preset(
    Fixed::ZERO,
    Fixed::from_int(100),
    SpringConfig { duration_ms: 220, bounce: Fixed::from_f32(0.3) },
);
spring.retarget(Fixed::from_int(200), None);

#[animate(component = AnimateOpacity)]
fn apply_opacity(value: motion!(), opacity: component!(mut Opacity)) {
    opacity.0 = value;
}

#[timer(every = 1_000)]
fn advance(counter: model!(Counter)) {
    counter.increment();
}
```

Register with `app.add_system(AnimateOpacity::system())` and `app.add_timer(advance::timer(counter))`. Multi-touch pinch/rotate gestures, `StreamingStorage` pinned snapshots, `ResourceManager::overlay` (`ResourceLayer`) / `SharedBytes` zero-copy mappings, and scripted `SimAction` tests are built in; see [`docs/en/scrolling.md`](docs/en/scrolling.md), [`docs/en/resources.md`](docs/en/resources.md), and [`docs/en/typography.md`](docs/en/typography.md).

### Built-in Plugins

| Plugin | Inserts |
| --- | --- |
| `AutoSuspendPlugin` | Bridges `AppSuspend` / `AppResume` into `SuspendRequest` |
| `PerfReportPlugin` | `SystemPerfSnapshot`, `PerfResetFlag`, `on_timing` hook |
| `FpsSummaryPlugin` | `on_timing` hook (operation wall time, phase time, callback cadence) |
| `BudgetReportPlugin` | Rolling average / p99 budget checks with `BudgetViolation` callbacks |
| `CacheReportPlugin` | Periodic cache residency & eviction telemetry |
| `InputFeedbackPlugin` | `InputFeedback` resources, cursor + rotary systems/views, `on_event` & `pre_render` hooks |
| `KeyboardFocusPlugin` | Tab / Shift+Tab / directional focus traversal across interactive widgets |
| `KeymapPlugin` | Scoped 1–3 key chords (`g g`, `Space f f`) emitting `KeymapTriggered`, synced live with `HelpBar` |
| `GamepadPlugin` (`gamepad`) | Gamepad input normalization and button/axis dispatch |
| `ResourcePlugin` | Named `AssetProvider` registry and shared `AssetCacheConfig` block cache |
| `ImageResourcesPlugin` | Bounded image `ResourceManager`, probes, and lazy `poll_pixels_in` decode pool |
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
- **First-class `#[preview]`, firmware profiles & Live-Link** — `#[preview(name, size, theme)]` drives headless simulation tests and multi-variant previews alike; `mircc link` + `ModuleResourcesPlugin::from_profile` + `VmLimits::mcu_standard()` trim firmware to only the native calls used by target modules; and [`mirui-live`](extensions/live) connects any target (USB/UART/BLE/TCP/WebHID) to [Playground Studio](https://mirui.rs/playground/) for zero-reflash OTA push, 2D X-Ray, remote logs, and bidirectional model sync.

```rust
// 1. Author once (compiles both AOT and via `mircc` into `hud.mirx`):
#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
}

#[model]
impl Telemetry {
    pub fn rev(&mut self, delta: i32) {
        self.rpm = (self.rpm + delta).clamp(0, 9_000);
    }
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
// 2. Host mounts the `.mirx` bundle via `ModuleResourcesPlugin`:
use mirvm::ModuleResourcesPlugin;

app.add_plugin(
    ModuleResourcesPlugin::new()
        .with_native_api::<SpriteStackApi>() // auto-registers `SpriteStackAsset` (use `.with_asset::<A>()` for standalone decoders)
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
| **`mircc`** | Safe Rust-subset compiler (`mircc::Compiler` & CLI: default compile/bundle/`--check`, `fmt`, `inspect`, `link`, `previews`, `completions`) | `std` & `wasm32` |
| **`mirvm`** | Single-pass bytecode verifier, native linker, `NativeProfile`, `ModuleResourcesPlugin`, `mirvm::mount`, and per-`World` `VmRuntime` | `#![no_std]` + `alloc` |
| **`mirx`** | Checked binary container bundling `MODULE` bytecode with `FONT`, `IMAGE`, `FRAMES`, `VECTOR`, `META` (i18n), and extension chunks | `#![no_std]` |
| **`mirui-live`** | Transport-agnostic COBS/CRC wire protocol, `#![no_std]` `LiveHost` / `LivePreview`, and `std` `HostClient` for live hardware hot-reload | `#![no_std]` / `std` |

</details>

See [`docs/en/dynamic-modules.md`](docs/en/dynamic-modules.md) for the full compiler subset, host binding, and OTA workflow.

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
use mirui::render::mirx::{ByteAlignment, MirxDecodeOptions, SurfaceRequirements};
use mirui::render::texture::Texture;

let options = MirxDecodeOptions::new().with_requirements(
    SurfaceRequirements::aligned(ByteAlignment::B64).with_stride_multiple(64),
);
let texture = Texture::from_mirx_with(include_bytes!("logo.mirx"), options)?;
```

- **Zero-allocation playback & fonts**: `Texture::plan_mirx`, `Frames::plan_mirx` / `FramesPlan::bind` (`FramesSession::{present, present_at_ticks}`), `Frames::from_mirx` (`present_at_ms` / `advance_ms` / `into_live`), and `MirxFontProvider::from_mirx_with_storage` bind caller-owned static buffers once and return borrowed rasters without hidden per-frame or per-glyph allocations.
- **2.5D Sprite Stack**: [`extensions/sprite-stack`](extensions/sprite-stack) renders layered MIRX and procedural `SolidStack` models in [`Pixel Flight`](gallery/pixel-flight), [`Flux Run`](gallery/flux-run), and [`Continuum`](gallery/continuum).
- **Contact-sheet tool**: `cargo run -p gallery --no-default-features --features snapshot --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm`.

---

## Performance & Diagnostics

<p align="center">
  <img src="docs/assets/readme-performance.svg" alt="Real silicon mirui-bench chart on ESP32-S3 (14.1 ms / 70.8 FPS at 128x128, Score 940; 32.7 ms / 30.6 FPS at 360x360 via 28.1 KiB SRAM BandSurface, Score 373) and ESP32-C3 no-FPU (28.1 ms / 35.6 FPS at 128x128, Score 588) alongside opt-in Perfetto span tracing" width="1200" />
</p>

Real-silicon [`mirui-bench`](benchmarks/mirui-bench) measurements (`RGB565Swapped`, Embedded Crisp preset: `SwQuality::CRISP` + 1:1 multi-strike `A4` fonts + `TextEngine::SIMPLE`, bit-exact verified against host reference):

| Device & Tier | Framebuffer | `mirui Score v1` *(Baseline)* | Orbit Cockpit Avg (FPS) | Dirty / Hit Floor (FPS) |
| --- | --- | --- | --- | --- |
| **ESP32-S31** (RV32IMAFC 320 MHz + Octal PSRAM + IRAM) — Compact `128×128` | `32 KiB` HP SRAM | **1,352** *(857)* | **9.3 ms** (`107.5 FPS`) | **1.6 ms** (`622 FPS`) |
| **ESP32-S31** (RV32IMAFC 320 MHz + 250 MHz Octal PSRAM) — Embedded `360×360` | `253 KiB` Octal PSRAM | **523** *(293)* | **21.9 ms** (`45.6 FPS`) | **1.6 ms** (`626 FPS`) |
| **ESP32-S3** (240 MHz + IRAM + PIE) — Compact `128×128` | `32 KiB` SRAM | **940** *(551)* | **14.1 ms** (`70.8 FPS`) | **3.3 ms** (`307 FPS`) |
| **ESP32-S3** (240 MHz + IRAM + PIE) — Embedded `360×360` | `28.1 KiB` SRAM (`Band-40`) | **373** *(143)* | **32.7 ms** (`30.6 FPS`) | **3.3 ms** (`306 FPS`) |
| **ESP32-C3** (RV32IMC 160 MHz, no FPU) — Compact `128×128` | `32 KiB` SRAM | **588** *(388)* | **28.1 ms** (`35.6 FPS`) | **4.5 ms** (`224 FPS`) |
| **ESP32-C3** (Zero-PSRAM) — Embedded `360×360` | `11.3 KiB` SRAM (`Band-16`) | **155** *(no PSRAM)* | **114.6 ms** (`8.7 FPS`) | **4.6 ms** (`218 FPS`) |
| **Host SW** (single-thread CPU `aarch64`) — `128×128` / `360×360` / `800×480` | Host RAM | **207,040** / **88,920** / **43,603** | **75.7 µs** / **144.2 µs** / **233.5 µs** | **9.3 µs** / **9.9 µs** / **9.8 µs** |

- **Standard cross-platform benchmarks (`mirui-bench`)**: 24 deterministic `#![no_std]` workloads produce a geometric-mean **`mirui Score v1`** Scorecard comparing Standard quality against Embedded Crisp (`SwQuality::CRISP` + 1:1 `A4` fonts + `TextEngine::SIMPLE`) and full-frame vs `BandSurface` strips on real ESP32-S31 / ESP32-S3 / ESP32-C3 silicon. Interactive explorer & methodology in [`docs/en/tuning/index.md`](docs/en/tuning/index.md).
- **Demand-driven timing**: collection runs only when requested by `FpsSummaryPlugin`, `BudgetReportPlugin`, an active trace capture, or `app.request_timings(true)` — zero clock cost otherwise.
- **Perfetto span export**: annotate with `mirui::trace_span!("name")` or `#[mirui::trace_fn("name")]`, collect via `PerfReportPlugin` or `mirui::core::perf::Capture`, and export Chrome trace JSON (`PerfReportPlugin::with_perfetto_writer` on `std`, or serial trace capture helpers in [`mirui-examples`](https://github.com/W-Mai/mirui-examples) on ESP32). See [`docs/en/timing-diagnostics.md`](docs/en/timing-diagnostics.md).

---

## Feature Flags

Default features are `["quad-aa", "log-stderr", "complex-scripts"]`. Bare-metal MCU targets should set `default-features = false`.

| Feature | Adds |
| --- | --- |
| `quad-aa` *(default)* | Anti-aliased 3D-transformed quads (Fixed64 SDF on `std`; 2×2 supersample on `no_std`) |
| `complex-scripts` *(default)* | Arabic, Devanagari, and Thai complex-script shapers via `textflow-rs` (disable on tight MCUs to save Flash & I-Cache) |
| `std` | Standard library clock and host integrations |
| `sdl` / `sdl-gpu` | Desktop SDL2 CPU framebuffer / SDL2 GPU + Lyon path tessellation |
| `wgpu` / `wgpu-android` | Cross-platform GPU renderer (`wgpu` + `winit`) |
| `softbuffer` | Zero-C-dependency desktop CPU window (`winit` + `softbuffer` / macOS `IOSurface`) |
| `web-canvas` | WebAssembly HTML Canvas backend |
| `linux-fb` / `linux-drm` | Headless Linux framebuffer / KMS-DRM with `evdev` input |
| `nuttx` | NuttX RTOS framebuffer and syslog backend |
| `tui` / `crossterm` | Headless cell-grid TUI core (`MemoryTuiSurface`) / live terminal backend (`CrosstermSurface`) |
| `runtime-ttf` | Paged-atlas runtime TrueType/OpenType rasterizer (`RuntimeTtfFontProvider`, `RuntimeTtfBytes::from_file_mmap`) |
| `audio` / `cpal-audio` / `sdl-audio` / `web-audio` | Integer PCM mixer, static scores, and `cpal` (`CpalAudioSink`) / SDL / Web Audio sinks |
| `gamepad` / `sdl-gamepad` / `web-gamepad` | Gamepad input layer (`GamepadPlugin`) and SDL2 / browser Gamepad API backends |
| `persistence` | `serde` + `postcard` state persistence |
| `sync` | Thread-safe textures, pixel guards, byte sources, and cache handles |
| `perf` | Internal framework & backend diagnostic probes (`DecisionTrace`, `AdmissionTrace`, `SwRenderer` / reactive / SDL-GPU spans) |
| `preview` / `preview-registry` | `#[preview]` metadata and optional link-time preview catalog (`linkme`, `std`) |
| `log-stderr` *(default)* / `log-nuttx-syslog` / `log-web-console` | Built-in stderr, NuttX syslog, and browser console log sinks |
| `log-max-level-*` / `log-bridge` / `tracing-bridge` | Compile-time log DCE caps and `log`/`tracing` bridges |

---

## Documentation

| Area | Guides |
| --- | --- |
| **Getting Started** | [Quick Start](docs/en/quickstart.md) · [Built-in Widgets](docs/en/widgets.md) · [Composition](docs/en/composition.md) · [Surface Sizing](docs/en/surface-sizing.md) |
| **State & Events** | [State Management](docs/en/state-management.md) · [Model Collections](docs/en/model-collections.md) · [Events](docs/en/events.md) · [Widget Events](docs/en/widget-events.md) · [Resources](docs/en/resources.md) · [Persistence](docs/en/persistence.md) |
| **UI, Effects & Text** | [Effects, Blur & 3D](docs/en/effects-3d.md) · [Vector Drawing & Icons](docs/en/vector-drawing.md) · [Theming & I18n](docs/en/theming-i18n.md) · [Typography & Text Paths](docs/en/typography.md) · [Text Editing](docs/en/text-editing.md) · [Scrolling](docs/en/scrolling.md) · [Navigation](docs/en/navigation.md) · [Clipboard](docs/en/clipboard.md) |
| **Media & Extensions** | [MIRX Media Assets](docs/en/mirx-media.md) · [Dynamic Modules (`mirvm` & `mircc`)](docs/en/dynamic-modules.md) · [2.5D Sprite Stack](docs/en/sprite-stack.md) · [Audio & PCM Mixing](docs/en/audio.md) · [Shared Textures](docs/en/shared-textures.md) |
| **Backends & Tooling** | [Backend Targets](docs/en/backend-targets.md) · [Backend Fallback](docs/en/backend-fallback.md) · [Terminal (TUI) Backend](docs/en/tui-backend.md) · [Porting](docs/en/porting.md) · [Performance Tuning](docs/en/tuning/index.md) · [Timing Diagnostics](docs/en/timing-diagnostics.md) · [Headless Testing](docs/en/testing.md) · [Logging & Features](docs/en/logging-features.md) |
| **Contributing** | [Automated Test Architecture](docs/en/test-architecture.md) · [CI & Verification Guide](docs/en/ci.md) |

---

## Development Checks

```sh
cargo xtask ci --list   # list selectable checks
cargo xtask ci          # run the full verification suite
```

See [`docs/en/ci.md`](docs/en/ci.md) for test groups, prerequisites, and parallel workflow execution.

## License

MIT
