<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme-hero-dark.svg" />
  <img src="docs/assets/readme-hero-light.svg" alt="mirui — the Iris lens demo running at 128×160, 240×240, 390×844 and 1280×800" width="1280" />
</picture>

[![Crates.io](https://img.shields.io/crates/v/mirui.svg)](https://crates.io/crates/mirui)
[![docs.rs](https://docs.rs/mirui/badge.svg)](https://docs.rs/mirui)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**A `no_std`, ECS-driven UI framework for embedded, mobile, desktop, Linux, and WebAssembly targets.**  
Layout, hit testing, and draw geometry run in Q24.8 fixed point before submission to software rasterization, SDL2 CPU/GPU, WGPU, Web Canvas, Linux fbdev/DRM, and NuttX backends.

[Live Gallery (`mirui.rs`)](https://mirui.rs/) · [Manual](https://mirui.rs/docs/) · [API Docs](https://docs.rs/mirui) · [Quick Start](docs/quickstart.md) · [ESP32-C3 Examples](https://github.com/W-Mai/mirui-examples)

> The hero artwork above is the **Iris** demo — one component tree rendered at `128×160`, `240×240`, `390×844`, and `1280×800`.

<p align="center">
  <img src="docs/assets/readme-architecture.svg" alt="mirui architecture: a retained ui! component tree flows through ECS SystemSlot scheduling, Q24.8 fixed-point Flexbox layout, dirty-region diffing, and unified DrawCommand emission to MCU, NuttX, Linux, Desktop, Mobile, and WebAssembly targets" width="1200" />
</p>

---

## Highlights

- **Core & Layout**
  - **`no_std` + `alloc` core** — runs on bare-metal MCUs (ESP32-C3, STM32) with no FPU required.
  - **ECS architecture** — typed components, systems, resources, queries, and named priority slots (`SystemSlot`).
  - **Q24.8 fixed-point pipeline** — Flexbox, absolute positioning, `Dimension::{Px, Percent, Auto, Content}`, hit testing, and dirty-region partial refresh.
  - **HiDPI & responsive geometry** — automatic scale factor propagation and compile-time checked `@` layout queries.
- **Rendering & Media**
  - **Subpixel vector & quad rasterizer** — scanline coverage anti-aliasing on arbitrary `Path`s, plus SDF / 2×2 supersample fast paths for transformed quads.
  - **Typography** — bounded shaped layout, fallback fonts, bidirectional scripts, curved text paths, oriented carets, selection geometry, and path-aware hit testing.
  - **MIRX binary assets & Sprite Stack** — checked `IMAGE`, `FONT`, and `FRAMES` storage with explicit alignment/cache planning, plus layered 2.5D rendering in [`extensions/sprite-stack`](extensions/sprite-stack).
  - **Optional audio** — fixed-capacity commands, static scores, parameterized tones, integer PCM mixing, Web Audio / SDL sinks, and caller-owned embedded output.
- **Authoring & State**
  - **Declarative `ui!` DSL** — widget trees, ECS enchants `[...]`, `walk` loops, conditionals, `$` reactive bindings, and `@` layout-responsive expressions (powered by [xrune](https://github.com/W-Mai/xrune)).
  - **Typed models & views** — `#[model]`, `#[observe]`, `model!(T)`, owned child models (`model!(owned Child)`), and `#[view]` hooks without exposing raw `World`.
  - **Motion, themes & interaction** — retargetable `Spring` / `Tween` (`#[animate]`, `#[timer]`), `ColorToken` themes with automatic `WidgetState` overlays, multi-touch pinch/rotate gestures, `Scroll` with inertia/chaining, and opt-in `InputFeedbackPlugin`.
- **Targets & Diagnostics**
  - **Pluggable & hybrid backends** — software framebuffer, SDL2 CPU/GPU, WGPU, Web Canvas, Linux fbdev/DRM, NuttX, and `compose_backend!` hybrid command routing.
  - **Zero-cost opt-in profiling** — `FrameStats`, `BudgetReportPlugin`, `trace_span!`, and Chrome/Perfetto trace export (including ESP32 serial capture).

---

## Quick Start

Add `mirui` to `Cargo.toml`:

```toml
[dependencies]
mirui = { version = "0.57", features = ["sdl"] }
```

```rust
use mirui::prelude::*;
use mirui::surface::sdl::SdlSurface;
use mirui::ui::widgets::{ParagraphStyle, Text};

fn main() {
    let backend = SdlSurface::new("hello mirui", 480, 320);
    let mut app = App::new(backend);
    app.with_default_widgets().with_default_systems();

    // Root fills the viewport with Surface background and Column layout by default.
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
- Enable the `sync` feature when sharing textures, pixel guards, byte sources, or immutable cache handles across threads. See [shared textures](docs/shared-textures.md).

---

## Targets & Backends

One component tree runs across microcontrollers, RTOS, embedded Linux, mobile, desktop, and browsers:

| Target | Host / OS | Backend / Feature |
| --- | --- | --- |
| **Bare-metal MCU** | RISC-V (ESP32-C3), ARM Cortex-M | `FramebufSurface` (`default-features = false`) |
| **RTOS** | NuttX (e.g. 1.28″ round 240×240) | `nuttx` |
| **Embedded Linux** | Headless fbdev / KMS-DRM | `linux-fb` / `linux-drm` |
| **Desktop** | macOS, Linux, Windows | `sdl`, `sdl-gpu`, `wgpu` |
| **Mobile** | Android, iOS | `wgpu`, `wgpu-android`, or software rasterizer |
| **Browser** | WebAssembly | `web-canvas` (+ `web-audio`) |

See [`docs/quickstart.md`](docs/quickstart.md) for mobile, ESP32-C3, and multi-target workspace setup, and [`docs/backend-targets.md`](docs/backend-targets.md) for backend details.

### Hybrid Backends (`compose_backend!`)

Route specific command classes through hardware accelerators while sharing one output target:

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

Run interactive browser demos with live Rust source at [mirui.rs](https://mirui.rs/), or launch native builds from the workspace:

| Demo | Focus | Native Command |
| --- | --- | --- |
| **Iris** | Adaptive single-tree UI across 4 screen sizes | `cargo run -p gallery --example iris_demo --release --features wgpu` |
| **Orbit Console** | Multi-panel telemetry dashboard | `cargo run -p gallery --example orbit_console_demo --release --features wgpu` |
| **Glass Light Toggle** | Interactive glass shader, drag & keyboard controls | `cargo run -p gallery --example glass_light_toggle_demo --release --no-default-features --features sdl-gpu` |
| **Pixel Flight** | Layered MIRX sprite-stack flight game | `cargo run -p gallery --example pixel_flight_demo --release --no-default-features --features wgpu,pixel-flight` |
| **Flux Run** | Fixed-point magnetic-tether harbor salvage game | `cargo run -p gallery --example flux_run_demo --release --no-default-features --features wgpu,flux-run` |
| **Continuum** | Zero-float procedural 12-world highway & 8 depth styles | `cargo run -p gallery --example continuum_demo --release --no-default-features --features wgpu,continuum` |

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

### Common Attributes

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

## Theme, Images, Scrolling & Motion

### Theme

`Theme::light()` and `Theme::dark()` are editable palettes applied with `app.set_theme(...)` or updated in place with `app.edit_theme(...)`:

```rust
let theme = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200));
app.register_theme(theme);
app.set_theme("ocean").unwrap();
```

`WidgetState` (`Hovered`, `Pressed`, `Error`, `Disabled`) routes overlays automatically without per-widget state styling.

### Images & Icons

`Image` accepts texture resource names, vector `Path`s, and `IconAsset`s through `src`; static vector geometry remains borrowed and scales on the fly during rendering with zero per-frame command allocation:

```rust
Image("avatar")
Image(src: ICON_HOME, color: ColorToken::Primary, viewbox: 24)
```

### ScrollView

```rust
ui! {
    Scroll (grow: 1.0) {
        walk items.iter() with item {
            Text (item.label, height: 60, bg_color: item.color)
        }
    }
};
```

`Scroll` derives content bounds directly from retained layout and handles drag scrolling, inertia, elastic bounce, and nested scroll chaining. See [`docs/scrolling.md`](docs/scrolling.md).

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

Register with `app.add_system(AnimateOpacity::system())` and `app.add_timer(advance::timer(counter))`.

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

## MIRX Assets & Sprite Stack

<p align="center">
  <img src="docs/assets/readme-mirx.svg" alt="MIRX checked media pipeline: gen-mirx encodes images, fonts, and tile frames into checked MIRX containers planned under DecodeRequest for zero-copy flash borrowing and caller-owned workspace playback" width="1200" />
</p>

`mirx` is the checked binary asset format for `IMAGE`, `FONT`, and `FRAMES` timelines, supporting RAW (zero-copy borrowed), native pixel, RLE, LZ4, reversible frequency, and quantized frequency coding with explicit `DecodeRequest` memory/alignment/cache planning:

```sh
# Encode a single image with explicit flash/DMA alignment constraints
cargo xtask gen-mirx image --in logo.png --out logo.mirx --format rgba8888 \
  --coding frequency-quantized --quality 75 --input-memory flash \
  --output-align 64 --stride-multiple 64 --output-memory shared-noncoherent \
  --workspace-align 64 --workspace-memory shared-coherent

# Encode an animated tile-compressed sequence
cargo xtask gen-mirx frames --in frame-000.png --in frame-001.png --out animation.mirx \
  --format rgba8888 --tile 32x32 --input-align 64 --input-memory flash \
  --output-align 64 --stride-multiple 64
```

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
- **Frames contact-sheet example**: `cargo run -p gallery --example mirx_frames_snapshot -- /tmp/mirx-frames.ppm`.

---

## Performance & Diagnostics

<p align="center">
  <img src="docs/assets/readme-performance.svg" alt="ESP32-C3 160 MHz no-FPU benchmark chart showing ~13 ms (~77 FPS) for Three-body widgets with dirty rects and ~52 ms (~19 FPS) for Cover-flow 3D quads alongside opt-in Perfetto span tracing" width="1200" />
</p>

### ESP32-C3 Benchmark

ESP32-C3 (RV32IMC 160 MHz, no FPU) + ST7735S 128×128 SPI:

| Demo | Frame Avg | FPS | Notes |
| --- | --- | --- | --- |
| Three-body (widgets + dirty rect) | ~13 ms | ~77 | `quad-aa` off; partial refresh |
| Cover-flow (3D quad transforms) | ~52 ms | ~19 | `default-features = false` |

### Timing & Span Tracing

- Timing collection is demand-driven (`FpsSummaryPlugin`, `BudgetReportPlugin`, active trace capture, or `app.request_timings(true)`), adding zero clock overhead when disabled.
- Instrument code with `mirui::trace_span!("name")` or `#[mirui::trace_fn("name")]`, collect bounded traces via `PerfReportPlugin` or `mirui::core::perf::Capture`, and export Chrome trace JSON for [Perfetto](https://ui.perfetto.dev) (`PerfReportPlugin::with_perfetto_writer` on `std`, or `tools/esp-trace.py` on ESP32).
- Full guide: [`docs/timing-diagnostics.md`](docs/timing-diagnostics.md).

---

## Hardware Examples

[mirui-examples](https://github.com/W-Mai/mirui-examples) hosts ready-to-flash ESP32-C3 demos (`cargo run --release --features demo-XXX --no-default-features`):

- `demo-threebody` (default) · `demo-particles` · `demo-subpixel` · `demo-shapes`
- `demo-butterfly` · `demo-coverflow` · `demo-flipcard` · `demo-gesture` · `demo-widgets`
- `demo-hidpi-downscale` · `demo-hidpi-upscale`

---

## Documentation

| Area | Guides |
| --- | --- |
| **Getting Started** | [Quick Start](docs/quickstart.md) · [Composition](docs/composition.md) · [Surface Sizing](docs/surface-sizing.md) |
| **State & Events** | [State Management](docs/state-management.md) · [Model Collections](docs/model-collections.md) · [Events](docs/events.md) · [Widget Events](docs/widget-events.md) · [Resources](docs/resources.md) · [Persistence](docs/persistence.md) |
| **UI & Text** | [Typography & Text Paths](docs/typography.md) · [Text Editing](docs/text-editing.md) · [Scrolling](docs/scrolling.md) · [Navigation](docs/navigation.md) · [Clipboard](docs/clipboard.md) |
| **Backends & Performance** | [Backend Targets](docs/backend-targets.md) · [Backend Fallback](docs/backend-fallback.md) · [Shared Textures](docs/shared-textures.md) · [Porting](docs/porting.md) · [Timing Diagnostics](docs/timing-diagnostics.md) |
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
