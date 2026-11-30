# 2.5D Sprite Stack extension {#sprite-stack}

`mirui-sprite-stack` (`extensions/sprite-stack`) is a `no_std + alloc` extension crate for layered 2.5D rendering inside any mirui `ui!` tree. It drives both MIRX atlas assets (`SpriteStackAsset`) and zero-asset procedural voxel stacks (`SolidStack`), powering gallery applications such as `Pixel Flight`, `Flux Run`, and `Continuum` from desktop windows down to `128×128` embedded panels.

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 260" role="img" aria-label="Sprite Stack rendering pipeline">
  <defs>
    <linearGradient id="ss-in" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ef8a68"/><stop offset="1" stop-color="#ce422b"/></linearGradient>
    <linearGradient id="ss-out" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2479c4"/><stop offset="1" stop-color="#00a38c"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="1118" height="258" rx="22" fill="var(--vp-c-bg-soft)" stroke="var(--vp-c-divider)"/>
  <text x="32" y="38" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600" letter-spacing="1.2">MIRUI-SPRITE-STACK PIPELINE</text>
  <text x="32" y="64" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="20" font-weight="700">Layered assets and procedural SolidStacks in one bounded scene</text>
  <rect x="32" y="92" width="196" height="132" rx="14" fill="url(#ss-in)"/>
  <text x="48" y="122" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">MODELS</text>
  <text x="48" y="148" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">Stack Sources</text>
  <text x="48" y="172" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">MIRX atlas slices</text>
  <text x="48" y="192" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Procedural SolidStack</text>
  <path d="M228 158H264" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="266" y="92" width="218" height="132" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="282" y="122" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">STAGE + CAMERA</text>
  <text x="282" y="148" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">StackViewport</text>
  <text x="282" y="172" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">FrameContent · Pose</text>
  <text x="282" y="192" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">HeightField · RollMapping</text>
  <path d="M484 158H520" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="522" y="92" width="240" height="132" rx="14" fill="var(--vp-c-bg)" stroke="var(--vp-c-divider)"/>
  <text x="538" y="122" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">TILE RASTER + PASS</text>
  <text x="538" y="148" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">SceneLayers</text>
  <text x="538" y="172" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Color + Fixed depth buffer</text>
  <text x="538" y="192" fill="var(--vp-c-text-2)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">post_tile depth stylizer hook</text>
  <path d="M762 158H798" stroke="var(--vp-c-text-3)" stroke-width="2"/>
  <rect x="800" y="92" width="288" height="132" rx="14" fill="url(#ss-out)"/>
  <text x="816" y="122" fill="#d9fff6" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">OUTPUT</text>
  <text x="816" y="148" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">Desktop &amp; Compact</text>
  <text x="816" y="172" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Integer-scaled 2× pixel art</text>
  <text x="816" y="192" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">32×32 bounded tiles · 0 frame alloc</text>
</svg>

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
