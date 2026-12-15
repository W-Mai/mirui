# Vector drawing, gradients, and icons {#vector-drawing}

Mirui renders 2D vector geometry natively across software (`SwRenderer`), GPU (`wgpu`), and hardware vector accelerators (such as VG-Lite) using compile-time `path!` commands, `Paint` shaders (`Color`, `LinearGradient`, `RadialGradient`), configurable `FillRule` and stroke styles, clip stacks, and the `Icon` widget.

<MiruiSnippet recipe="vector-paint" label="FillPath, StrokePath, Gradients & Icon" file="recipes.rs" height="200px">

<template #exercise>

Toggle `FillRule` between `NonZero` and `EvenOdd` on a self-intersecting static `path!` star, and toggle `Gradient` between `Paint::Color` and `Paint::LinearGradient` alongside a scaled `Icon` widget.

</template>

</MiruiSnippet>

<ArchFlow kind="vector-raster" />

## Compile-time paths and `PathBuilder` {#paths}

Static geometry should be compiled with the `path!` macro so it lives in `.rodata` / flash as borrowed `Cow::Borrowed(&[PathCmd])` with zero heap allocation per frame:

```rust,ignore
use mirui::prelude::*;
use mirui::prelude::draw::path;

// Compiled into a static slice at build time (no runtime SVG parser, no alloc).
static STAR: Path = path!("M 44 6 L 54 32 L 82 32 L 60 48 L 68 76 L 44 58 L 20 76 L 28 48 L 6 32 L 34 32 Z");
static BOLT: Path = path!("M 13 2 L 4 14 H 11 L 10 22 L 20 10 H 13 Z");
```

`path!` supports standard SVG path syntax (`M/m`, `L/l`, `H/h`, `V/v`, `Q/q`, `T/t`, `C/c`, `S/s`, `A/a`, `Z/z`) and lowers curves directly into `PathCmd` fixed-point primitives. For dynamic curves updated at runtime (such as live charts or animated splines), mutate a reusable `PathStore` slot and pass the borrowed `&Path` to `DrawCommand::FillPath` or `DrawCommand::StrokePath`.

## Paints, gradients, and fill/stroke commands {#paints-and-strokes}

Inside a `#[view]` function, draw vector paths with `DrawCommand::FillPath` and `DrawCommand::StrokePath`. Never allocate a new transformed `Path` per frame—compose `paint.transform()` with `Transform::translate` / `scale` / `rotate` and let the rasterizer transform vertices on the fly:

```rust,ignore
use std::borrow::Cow;
use mirui::prelude::*;
use mirui::render::command::DrawCommand;
use mirui::render::raster::FillRule;
use mirui::render::scene::{
    GradientStop, GradientUnits, LineCap, LineJoin, LinearGradient, MirxColor, MirxFixed, Paint,
    SpreadMode,
};
use mirui::types::Transform;

static STOPS: &[GradientStop] = &[
    GradientStop { offset: MirxFixed::ZERO, color: MirxColor::rgb(52, 82, 255) },
    GradientStop { offset: MirxFixed::ONE, color: MirxColor::rgb(207, 67, 43) },
];

let xform = paint.transform().compose(&Transform::translate(rect.x, rect.y));
let fill = Paint::LinearGradient(LinearGradient {
    start: Point::new(0, 0).into(),
    end: Point::new(88, 84).into(),
    stops: Cow::Borrowed(STOPS),
    spread: SpreadMode::Pad,
    units: GradientUnits::UserSpaceOnUse,
    transform: Transform::IDENTITY.into(),
});

paint.draw(&DrawCommand::FillPath {
    path: &STAR,
    transform: xform,
    paint: &fill,
    opa: 255,
    fill_rule: FillRule::EvenOdd,
});

let outline = Paint::Color(MirxColor::rgb(240, 244, 252));
paint.draw(&DrawCommand::StrokePath {
    path: &STAR,
    transform: xform,
    paint: &outline,
    width: Fixed::from_int(2),
    opa: 220,
    line_cap: LineCap::Round,
    line_join: LineJoin::Round,
    miter_limit: Fixed::from_int(4),
    dash: &[],
});
```

| Primitive / Option | Values | Notes |
| --- | --- | --- |
| **`Paint`** | `Color`, `LinearGradient`, `RadialGradient` | `stops` uses `Cow<'static, [GradientStop]>` so static palettes incur zero heap allocation. |
| **`FillRule`** | `NonZero`, `EvenOdd` | Controls winding polarity on self-intersecting polygons and compound rings. |
| **`LineCap` / `LineJoin`** | `Butt`, `Round`, `Square` · `Miter`, `Round`, `Bevel` | Applies to `StrokePath` joins, endpoints, and optional `dash: &[Fixed]` intervals. |
| **`CompositeMode`** | `SourceOver`, `Multiply`, `Screen`, `DestinationIn`, … | Controls blending for blits and composited layers. |

## Clip stacks and `Icon` widgets {#clip-and-icons}

- **Arbitrary clipping**: Wrap nested draw commands in `DrawCommand::PushClip { ... }` and `DrawCommand::PopClip` to restrict painting to a rounded rect or vector path mask without allocating an intermediate offscreen buffer.
- **Vector icons in `ui!`**: Use the built-in `Icon` widget for static 24×24 (or custom `viewbox`) vector glyphs tinted by `ColorToken`:

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::Icon;

ui! {
    Row (gap: 8, align: AlignItems::Center) {
        Icon (ICON_STAR, color: ColorToken::Primary)
        Icon (path: BOLT.clone(), frame: 20, color: ColorToken::Primary)
        Text ("Vector icon scaled at draw time")
    }
};
```

The first positional argument to `Icon` is its `path`. Icons have a natural size of 24 × 24 logical pixels. Set `size: 18` for an 18-pixel edge, or use `frame` or explicit dimensions to define the layout box. The `scale` multiplier only affects painting.

`Icon` scales directly via the draw transform instead of copying or mutating path vertices, keeping static `path!` icons zero-allocation during every repaint.
