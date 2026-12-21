---
pageClass: tutorial-page
aside: false
title: Common patterns
---

# Common patterns

Twelve self-contained interactive patterns organized into four groups: state and layout, interaction and controls, visual effects and vector graphics, and typography, 2.5D media, and audio.

---

## State & layout {#group-state-layout}

### Reactive state & threshold styling {#reactive}

Drive a numeric readout, a percentage bar width, and a threshold color from one observed integer field without manual callbacks.

<MiruiSnippet recipe="reactive" label="Model" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-reactive{rust}

<template #exercise>

Tap `+ 10` past `80 %` to watch the fill color switch automatically, or tap `42` to reset.

</template>

</MiruiSnippet>

Marking `level` with `#[observe]` generates the `gauge.level()` getter. Both `width: ${ Dimension::percent(gauge.level()) }` and `bg_color: ${ ... }` subscribe to that field and recompute only when `gauge.step(...)` mutates it.

---

### Flex sizing & space distribution {#layout}

Toggle a primary card between compact and expanded widths while its sibling claims the remaining row space with `grow: 1`.

<MiruiSnippet recipe="layout" label="Flexbox" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-layout{rust}

<template #exercise>

Tap `Toggle width`, or drag the circular grip at the bottom-right corner to resize the viewport and see `grow: 1` in action.

</template>

</MiruiSnippet>

Explicit dimensions (`Dimension::px`) coexist with flex distribution (`grow: 1`). When the reactive width changes, layout invalidates only the affected row.

---

### Theme palette & live locale switching {#theme-i18n}

Swap `Theme` semantic roles (`ColorToken`) and active `Locale` strings at runtime without rebuilding the UI tree.

<MiruiSnippet recipe="theme-i18n" label="Theme & I18n" file="recipes.rs" height="220px">

<template #exercise>

Click `Switch theme` to switch between Light and Dark palettes, or click the localized primary button to cycle `en-US`, `fr-FR`, and `de-DE` copy via `t!()`.

</template>

</MiruiSnippet>

`ColorToken` resolves against the active `Theme` during paint, while `i18n.locale_signal()` propagates locale changes to every `Text` reading `t!()` inside `${ ... }`.

---

## Interaction & controls {#group-interaction-controls}

### Interactive form controls {#controls}

Combine `Switch`, `Checkbox`, `Slider`, `ProgressBar`, and a reset `Button` bound to one shared `#[model]`.

<MiruiSnippet recipe="controls-gallery" label="Built-in Controls" file="recipes.rs" height="230px">

<template #exercise>

Toggle the `Switch` and `Checkbox`, drag the `Slider` to update the `ProgressBar`, or click `Reset` to restore defaults.

</template>

</MiruiSnippet>

Built-in controls emit typed `Toggled` / `ValueChanged` events that mutate observed model fields; sibling indicators subscribe automatically with zero manual invalidation.

---

### Spring selection rings (`FollowBounds`) {#spring}

Float a selection frame above a row of variable-width buttons so rapid taps retarget mid-flight while preserving velocity.

<MiruiSnippet recipe="spring" label="FollowBounds" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-spring{rust}

<template #exercise>

Tap quickly across `MCU`, `Desktop`, and `Web`—the outline reverses and resizes in mid-air without snapping.

</template>

</MiruiSnippet>

`FollowBounds` maps the target entity's layout rectangle into the follower's parent space. Updating `follower.target = target` inside an `#[event]` handler hands the new destination to the `INTERACTIVE` spring.

---

### Animated scroll containers (`ScrollOffset`) {#scroll}

Drive a clipped scroll container with `commands.scroll_to` and `ScrollConfig::with_transition` while keeping direct pointer and wheel scrolling active.

<MiruiSnippet recipe="scroll" label="ScrollOffset" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-scroll{rust}

<template #exercise>

Tap `Top (#1)`, `Middle (#4)`, or `Bottom (#7)` to smoothly scroll the container to that offset, or drag/wheel inside the list directly.

</template>

</MiruiSnippet>

Attaching `ScrollOffset::default()` and `ScrollConfig::default().with_transition(...)` turns a `Column(clip_children: true)` into a scrollable viewport; `commands.scroll_to(list, offset)` animates the container along that transition and redirects mid-flight if tapped again.

---

## Effects & vector graphics {#group-effects-vector}

### Frosted glass, shadows & 3D perspective (`WidgetTransform3D`) {#effects-glass}

Combine backdrop blur (`BackgroundBlur`), cast shadows (`DropShadow`), and Q48.16 perspective rotation (`WidgetTransform3D`) inside a single layout.

<MiruiSnippet recipe="effects-glass" label="Effects & 3D Tilt" file="recipes.rs" height="230px">

<template #exercise>

Click `Next Preset` to cycle backdrop blur radius (`6px`, `12px`, `3px`) and Y-axis perspective tilt (`+20°`, `0°`, `-20°`) with live `DropShadow` updates.

</template>

</MiruiSnippet>

Keep `BackgroundBlur` on a sibling overlay above the backdrop content rather than on an offscreen-isolated `DropShadow` or `WidgetTransform3D` node, and reserve a `ProjectiveFallback` workspace on `WebCanvasRendererFactory` / `SdlGpuRendererFactory` (or via `AppBuilder::projective_fallback`).

---

### Custom vector widgets (`#[view]`) {#vector}

Author a custom widget tag for `ui!` that strokes static vector paths scaled to the widget's layout box.

<MiruiSnippet recipe="vector" label="#[view]" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-vector{rust}

<template #exercise>

Tap any of the three tiles to cycle its stroke width (`2 px → 3 px → 4 px`) and color.

</template>

</MiruiSnippet>

`path!(...)` builds a zero-allocation static `Path`. `#[view(component = VectorGlyph)]` exposes `VectorGlyph` directly inside `ui!` and scales its `100 × 100` local coordinates to `paint.rect()` during rendering.

---

### Fill rules, gradients & icons (`FillPath`) {#vector-paint}

Switch between `FillRule::NonZero` and `FillRule::EvenOdd` winding rules and toggle solid vs `Paint::LinearGradient` fills alongside a compile-time `Icon`.

<MiruiSnippet recipe="vector-paint" label="FillRule & Gradient" file="recipes.rs" height="200px">

<template #exercise>

Click `FillRule` to open or fill the star's center pentagon, and `Gradient` to swap between `Paint::Color` and `Paint::LinearGradient`.

</template>

</MiruiSnippet>

A custom `#[view]` reading model fields inside paint must list every observed field in `model!(component.state, watch(even_odd, gradient))` so `render_dirty()` repaints only the affected canvas rectangle.

---

## Typography, 2.5D media & audio {#group-media-audio}

### Text along Bézier curves (`TextPath`) {#curve}

Place shaped text along a static or reactive vector curve and slide its leading offset without copying path commands.

<MiruiSnippet recipe="curve" label="TextPath" file="recipes.rs" height="230px">

<<< @/examples/first-app/src/recipes.rs#recipe-curve{rust}

<template #exercise>

Tap `Slide +18` to advance the text along the wave, or tap `Flip wave` to switch between crest and valley paths.

</template>

</MiruiSnippet>

`app.paths().insert_static(...)` registers a compile-time `Path` and returns a lightweight `PathId`. Binding `path: ${ route.placement() }` updates glyph placement whenever the model's `TextPath` offset or curve selection changes.

---

### 2.5D voxel sprite stack with spring yaw {#sprite-stack}

Render a 12-layer pixel-art starfighter in a fixed `96 × 54` offscreen buffer, animate its yaw with the `SNAPPY` spring, and apply crisp pixel outlines.

<MiruiSnippet recipe="sprite-stack-demo" label="Sprite Stack + Spring" file="recipes.rs" height="230px">

<template #exercise>

Click `-45°` or `+45°` rapidly to see the `SNAPPY` spring retarget mid-flight. Click the button showing the angle and style to cycle `Normal`, `Ink Outline`, and `Woodblock`.

</template>

</MiruiSnippet>

The canvas declares `yaw` and `post_style` with `#[property]`. The reactive yaw binding supplies the target, and `animate: (yaw = SNAPPY)` interpolates the displayed angle. Changes to either field invalidate the canvas for repaint.

---

### Polyphonic integer PCM synth & soundtrack {#audio-synth}

Trigger low-latency static SFX cues (`AudioBank`) and loop a multi-track chiptune `Score` through the `no_std` integer `AudioMixer`.

<MiruiSnippet recipe="audio-synth" label="AudioPlugin" file="recipes.rs" height="210px">

<template #exercise>

Tap `Chime`, `Pulse`, `Cadence`, or `Tone` to fire polyphonic synth cues and scores, toggle `Mute`, or cycle master `Gain`.

</template>

</MiruiSnippet>

`AudioPlugin` owns the audio sink and mixer on the application thread while `AudioHandle` exposes non-blocking `play()`, `play_with_gain()`, `tone()`, `set_master_gain()`, and `set_muted()` calls inside `#[event]` handlers.
