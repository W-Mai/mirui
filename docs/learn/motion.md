---
pageClass: tutorial-page
aside: false
---

# Give the interface motion

A progress bar can reverse smoothly from its current position when a second tap changes the target mid-animation.

## Property transitions {#property-transitions}

Keep the target in the model and declare how the widget reaches it. A reactive property takes its initial value immediately. Later changes animate from the presented value, so another update can retarget an animation in flight.

```rust,ignore
const CARD: StylePreset = style! {
    bg_color: ColorToken::Surface,
    border_radius: 8,
    animate: (bg_color = SNAPPY, border_radius = INTERACTIVE),
};

#[compose]
fn card(model: model!(CardModel)) {
    ui! {
        View (
            style: CARD,
            bg_color: ${ if model.active() { ColorToken::Primary } else { ColorToken::Surface } },
            scale: ${ if model.active() { 1.0 } else { 0.95 } },
            animate: (scale = BOUNCY),
        )
    }
}
```

A `StyleSheet` class can supply transitions through a `style!` preset or a `ClassRule`. Register it with `sheet.set("card", CARD)` and select it with `class: "card"` or a reactive `class:` binding. For each property, an element's `animate:` takes precedence over its inline `style:` preset, then the last matching class that declares the property wins. A property without a transition snaps to its target. Use `SMOOTH`, `SNAPPY`, `BOUNCY`, `INTERACTIVE`, or a custom `Transition`.

`translate: (x, y)` sets both translation channels. `scale` takes a uniform factor or an `(x, y)` pair. The `translate_x`, `translate_y`, `scale_x`, and `scale_y` fields control individual axes. `rotate` and `rotate_deg` take degrees. The local transform is composed as `Translate * Rotate * Scale`. Set the pivot with `origin: TransformOrigin::TOP_LEFT` or a normalized `TransformOrigin::new(x, y)`. The default is the centre. Use either a raw `transform:` or the decomposed channels on a widget. On a widget with `OffscreenRender`, `opacity` takes a value from 0 to 255 and reuses the offscreen texture during the transition.

Colors, border widths, and corner radii update paint. Transform channels update geometry without recomputing layout. Setting a transition on `width`, `height`, or another layout property opts into layout work on each update. A `Dimension` interpolates within pixels or within percentages and snaps when the units change. Animating inherited `text_color` or `font_size` on a container can also invalidate descendants.

For custom widgets, declare a bare `#[property]` field on a `#[component]`. A field whose type implements `Animatable` can use the same declaration, for example `Canvas (yaw: ${ model.yaw() }, animate: (yaw = SNAPPY))` for a `yaw: Fixed` field. Bare properties invalidate paint by default. Use `#[property(layout)]` or `#[property(transform)]` when the field affects layout or transforms.

## Shared animated values {#animated-values}

Use `animated!` in a `#[compose]` prologue when several consumers need the same presented value. The `Copy` handle `AnimatedValue<T>` can be captured by several bindings, so a rolling number and its progress indicator sample one animation.

```rust,ignore
#[compose]
fn gauge(model: model!(GaugeModel)) {
    let smooth = animated!(SNAPPY, model.percent());
    ui! {
        Column () {
            Text ("{:04}", capacity: 8, smooth.get())
            ProgressBar (value: ${ smooth.get() as f32 / 100.0 })
        }
    }
}
```

## Motion policy and action scopes {#motion-policy}

Wrap the model edits for a single action in `without_animation(|| { ... })` to snap or `with_transition(BOUNCY, || { ... })` to override declared transitions. The scope travels with deferred reactive updates, including updates that flush after the closure returns. The innermost scope takes precedence. Set `app.set_motion_policy(MotionPolicy::Reduced)` to snap all property transitions and projected values across the App, including active tracks.

Use function-level `#[animate(component = ...)]` for continuous loops or procedural motion that coordinates multiple components.

## 1. Minimal demo: `FollowBounds` spring selection ring {#concept}

Three filter buttons have different widths, and a trailing `View` attaches `FollowBounds::new(id("spring_first")).with_transition(...)`. When a button is tapped, `pick_tab` sets `follower.target = target` and the critically damped spring interpolates both position and width:

<MiruiSnippet recipe="mini-motion" label="CONCEPT" file="recipes.rs" height="220px">

<template #exercise>

Tap rapidly across `MCU`, `Desktop`, and `Web`—watch the blue outline reverse mid-flight while preserving velocity and resizing to the new target.

</template>

</MiruiSnippet>

---

## 2. In the task list: retargetable progress tween + filter spring {#app}

The task list uses a `FollowBounds` ring in `filters` (`interface.rs`) and a header `Progress` view driven by `aim_progress` and `#[animate]` (`motion.rs`).

<ArchFlow kind="uml-ch5-motion" />

<TutorialWorkspace :chapter="5" file="motion.rs">

<template #exercise>

Double-tap a row while the progress bar is still moving—watch it reverse smoothly from mid-flight. Then switch between `Open` and `Done`.

</template>

</TutorialWorkspace>

### Procedural motion in the task list {#source}

1. **Retargeting from the displayed value**: In `motion.rs`, whenever `goal` changes, `aim_progress` starts a new tween from the **currently displayed** `progress.0` (`settings.0.motion(progress.0, goal)`).
2. **Zero cost at rest**: `#[animate(component = AnimateProgress)]` updates `Progress` each frame and removes `AnimateProgress` from the entity as soon as the tween settles.

## Run on your machine {#run}

```sh
cargo run -p mirui-first-app --features desktop --example desktop -- 5
```
