# Effects, offscreen buffers, and 3D transforms {#effects-and-3d}

Attach visual effects directly as components on `ui!` nodes: frosted backdrop blur (`BackgroundBlur`), cast shadows and glows (`DropShadow`, `DropGlow`), retained offscreen pixel buffers (`OffscreenRender`), reflections (`MirrorOf`), temporal trails (`TemporalMix`), and Q48.16 perspective homographies (`WidgetTransform3D`).

<MiruiSnippet recipe="effects-glass" label="BackgroundBlur, DropShadow & 3D Tilt" file="recipes.rs" height="230px">

<template #exercise>

Click `Next Preset` to cycle blur radius (`6px`, `10px`, `4px`) and perspective Y-rotation (`+18°`, `0°`, `-18°`) on a frosted card with a paired `DropShadow` layer.

</template>

</MiruiSnippet>

<ArchFlow kind="effects-pipeline" />

## Built-in effect components {#effect-components}

| Component | Target Role | Key Parameters & Behavior |
| --- | --- | --- |
| **`BackgroundBlur`** | Attached directly to the translucent panel | `BackgroundBlur::new(radius)` (optional `.with_spread(px)`). Samples behind the clipped shape before drawing the panel's tint and children. |
| **`DropShadow`** | Attached to a sibling `View` behind the source | `DropShadow::new(id("source")).with_blur_radius(r).with_offset(x, y).with_color(token).with_opacity(a)`. Expands the dirty region to cover blur spread and offset. |
| **`DropGlow`** | Attached to a sibling `View` behind the source | `DropGlow::new(id("source")).with_blur_radius(r).with_color(token).with_opacity(a)`. Zero-offset colored halo around the source alpha silhouette. |
| **`OffscreenRender`** | Attached to a cached or group-opacity subtree | `OffscreenRender::new().with_scale(Fixed::HALF).with_opacity(180)`. Caches local pixels in `Outputs<WidgetTexture>` and reuses them when the subtree is unchanged. |
| **`MirrorOf`** | Attached to a reflection `View` | `MirrorOf::new(id("source")).with_fade(120)`. Composites a vertically flipped copy of the referenced source output with bottom fade. |
| **`TemporalMix`** | Attached to a trail / afterimage `View` | `TemporalMix::new(id("source")).with_mix(160)`. Retains a 2-slot ping-pong history (`previous(entity)`) to blend prior frames with the current output. |
| **`WidgetTransform3D`** | Attached to any 2.5D warped subtree | `WidgetTransform3D(Transform3D::rotate_y_perspective(deg, dist))` plus optional `TransformOrigin`. Maps both rendering and inverse-projected pointer hit-testing. |

## Frosted glass and drop shadows {#backdrop-and-shadows}

`DropShadow` and `DropGlow` reference a sibling source entity through `id("...")`. Place the shadow `View` before the source `View` inside a `Stack` so it paints underneath, then attach `BackgroundBlur` directly to the foreground glass panel:

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::{BackgroundBlur, DropShadow};

ui! {
    Stack (align: AlignItems::Center, justify: JustifyContent::Center) {
        View (frame: (180, 72)) [
            DropShadow::new(id("glass_card"))
                .with_blur_radius(8)
                .with_offset(0, 5)
                .with_color(ColorToken::Shadow)
                .with_opacity(96),
        ]
        View (
            id: "glass_card",
            frame: (180, 72),
            bg_color: Color::rgba(255, 255, 255, 44),
            border: (ColorToken::Outline, 1),
            border_radius: 12
        ) [
            BackgroundBlur::new(8),
        ] {
            Text ("Frosted surface", font_size: 13)
        }
    }
};
```

## Retained offscreen buffers and budgets {#offscreen-render}

`OffscreenRender`, `DropShadow`, `MirrorOf`, and `TemporalMix` allocate retained pixel slots from `Outputs<WidgetTexture>`. The default offscreen pool budget is `0` so embedded applications never incur hidden framebuffer RAM; configure it once on `App` before composing effect nodes:

```rust,ignore
use mirui::prelude::*;
use mirui::ui::OffscreenRender;

app.with_offscreen_pool_budget(512 * 1024); // bytes for all concurrent slots

ui! {
    View (width: 160, height: 80) [
        OffscreenRender::new()
            .with_scale(Fixed::HALF)
            .with_opacity(220),
    ] {
        Text ("Half-res cached group")
    }
};
```

- When an offscreen subtree's layout bounds, scale, format, and dirty generation stay unchanged, mirui skips subtree rasterization and blits the cached texture directly.
- `Outputs<WidgetTexture>` is readable inside typed callbacks and views via `res!(Outputs<WidgetTexture>)`.
- If the configured pool budget is exhausted, an explicit `OffscreenRender` falls back to inline rendering without aborting the frame.

## 3D perspective transforms and hit testing {#transform-3d}

`Transform3D` stores a 3×3 homography in `Fixed64` (Q48.16) so small perspective terms such as `1 / 320` retain precision without floating-point dependencies. Attach `WidgetTransform3D` (and optionally `TransformOrigin`) to tilt cards, dials, or carousels:

```rust,ignore
use mirui::prelude::*;
use mirui::types::Transform3D;
use mirui::ui::widgets::{TransformOrigin, WidgetTransform3D};

let tilt = Transform3D::rotate_y_perspective(
    Fixed::from_int(18),
    Fixed::from_int(320),
);

ui! {
    View (frame: (160, 96), border_radius: 12, bg_color: ColorToken::SurfaceVariant) [
        TransformOrigin::CENTER,
        WidgetTransform3D(tilt),
    ] {
        Button ("Click tilted target") on Tap { /* hit-test applies inverse homography */ }
    }
};
```

- Layout runs in normal 2D coordinates; `WidgetTransform3D` warps only the visual quad and expands dirty-rect bounds automatically.
- Pointer events pass through the inverse homography before matching child widgets, so buttons and sliders inside a tilted panel remain accurately clickable.
