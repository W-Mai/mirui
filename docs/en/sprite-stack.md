# 2.5D Sprite Stack extension {#sprite-stack}

`mirui-sprite-stack` (`extensions/sprite-stack`) is a `no_std + alloc` extension crate for layered 2.5D rendering inside any mirui `ui!` tree. It drives both MIRX atlas assets (`SpriteStackAsset`) and zero-asset procedural voxel stacks (`SolidStack`), powering gallery applications such as [Pixel Flight](https://mirui.rs/?demo=pixel_flight), [Flux Run](https://mirui.rs/?demo=flux_run), and [Continuum](https://mirui.rs/?demo=continuum) from desktop windows down to `128×128` embedded panels.

<MiruiSnippet recipe="sprite-stack-demo" label="Layered 2.5D Stack & Post-Pass" file="recipes.rs" height="230px">

<template #exercise>

Rotate the 12-layer 2.5D voxel starfighter with `-45°` / `+45°` and toggle the post-pass across `Normal`, `Ink Outline`, and `Woodblock` to see rotated slice stacking and screen-space silhouette stylization inside a standard mirui `ui!` tree. Open [Pixel Flight](https://mirui.rs/?demo=pixel_flight), [Flux Run](https://mirui.rs/?demo=flux_run), or [Continuum](https://mirui.rs/?demo=continuum) in the live gallery for full `mirui-sprite-stack` scenes.

</template>

</MiruiSnippet>

<ArchFlow kind="sprite-stack-layers" />

## Plugin registration and widget tree {#plugin-registration}

Install `SpriteStackPlugin` on `App` once to register the `SpriteStack` and `StackViewport` views, then embed `StackViewport` directly inside a `ui!` composition with normal mirui HUD overlays layered as children:

```rust,ignore
use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui_sprite_stack::{
    Resolution, SpriteStackPlugin, StackViewport, ViewportContent, ViewportOverlay,
};

app.add_plugin(SpriteStackPlugin);

let resolution = Resolution::Integer {
    limit: [480, 280].map(|side| NonZeroU16::new(side).unwrap()),
    minimum: [160, 120],
    scale: NonZeroU16::new(2).unwrap(),
};

ui! {
    StackViewport (
        stage: stage_handle,
        resolution: resolution,
        grow: 1.0,
        width: Dimension::percent(100),
        clip_children: true
    ) [
        content,
        overlay,
    ] {
        // Standard mirui HUD widgets sit directly over the 2.5D viewport.
    }
}
```

## MIRX atlases and procedural `SolidStack` {#stack-sources}

Two asset paths share the same depth-buffered rasterizer:

- **MIRX sprite-stack atlas (`SpriteStackAsset`)**: horizontal layer strips packed into a `.mirx` image chunk and prepared as sparse level runs (`PreparedSpriteStack`), ideal for authored pixel-art vehicles, buildings, and props (used in `gallery/pixel-flight` and `gallery/flux-run`).
- **Procedural voxel stack (`SolidStack`)**: constructed in code at startup from pure integer coordinates and RGBA colors with zero external image assets (used in `gallery/continuum`). Models can be split into independent articulated parts (such as a vehicle body and pivoting wheel pods) and transformed per frame via `Pose` without allocating intermediate vertex buffers.

## Depth passes and `SceneLayers::post_tile` {#post-tile}

`FrameContent::prepare` receives the frame dimensions and active `Camera` (including any roll transform supplied by `RollMapping`) and populates `SceneLayers` with custom backdrop, terrain, and foreground draws alongside stacked models.

To apply depth-aware screen effects (such as ink outlines, cel shading, woodblock quantization, or Bayer dithering) without allocating a full-screen scratch buffer, attach a `post_tile` callback on `SceneLayers`:

- `post_tile` runs in place over each `SceneCanvas` tile (`color` + `Fixed` depth buffer) after all layers and models finish rasterizing and before `RollMapping` rotation or surface blitting.
- Because the hook operates per tile, identical stylizer code works unchanged on desktop viewports and `32×32` tiled `128×128` MCU panels with zero per-frame heap allocations.

## Resolution policies and Compact displays {#compact-mode}

`Resolution` separates internal render cost from logical widget size:

| Policy | Behavior | Typical Target |
| --- | --- | --- |
| `Resolution::Integer { limit, minimum, scale }` | Renders at integer pixel scale (`2×`) clamped inside `limit` | Desktop & Web Gallery (`480×280` internal → `960×560` crisp pixel art) |
| `Resolution::Native` | Renders at 1:1 logical pixels with tiled scanout | Small embedded screens (`128×128` ST7735S, `240×240` watch) |

Keep `SolidStack` / `SpriteStackAsset` storage immutable after initialization and reuse stage scratch resources across frames so steady-state ticks stay allocation-free.

## In the wild {#in-the-wild}

- **[HachimoDock](https://github.com/ai-maker-lab/HachimoDock)** cross-compiles `mirui-sprite-stack` as a `no_std` RISC-V static archive (`riscv32imafc-unknown-none-elf`) and links it into its ESP32-P4 WAMR firmware host, giving device-side C/C++ WASM mini-apps and games native 2.5D/3D Sprite Stack, height-field terrain, textured walls, billboards, and procedural space rendering in RGB565.
- **[Cardputer Zero Pixel Flight](https://github.com/zzxzzk115/cardputer-zero-pixel-flight)** runs a tilt-controlled Pixel Flight port directly on the M5Stack Cardputer Zero's `320×170` display via mirui's single-buffer Linux DRM backend, with three camera views, air combat, and SDL2 chiptune audio.

<!-- showcase:start -->
<p>
  <a href="https://github.com/ai-maker-lab/HachimoDock" target="_blank" rel="noopener"><img src="../assets/showcase/hachimodock.svg" width="49%" alt="HachimoDock — ESP32-P4 AI Agent desktop companion (480×640 · keys &amp; joystick)." /></a>
  <a href="https://github.com/zzxzzk115/cardputer-zero-pixel-flight" target="_blank" rel="noopener"><img src="../assets/showcase/cardputer-zero-pixel-flight.svg" width="49%" alt="Cardputer Zero Pixel Flight — Tilt-controlled Pixel Flight on M5Stack Cardputer Zero (320×170)." /></a>
  <a href="https://github.com/W-Mai/P0NIC" target="_blank" rel="noopener"><img src="../assets/showcase/p0nic.svg" width="49%" alt="P0NIC — 3D voxel sprite-stack arena survivor built in pure Rust &amp; mirui." /></a>
</p>
<!-- showcase:end -->
