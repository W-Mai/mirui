# Headless testing and input simulation {#testing}

Mirui applications run identically without a windowing system or GPU driver by pairing `App::headless(width, height)` with a deterministic monotonic clock, simulated input schedules (`SimulatedInput` or `SimTimeline`), and pixel readbacks (`App::snapshot` and `App::snapshot_widget`).

<MiruiSnippet recipe="sim-testing" label="SimTimeline Anchored Replay" file="recipes.rs" height="160px">

<template #exercise>

Click `Replay 3× Tap` to install a live `SimTimeline` anchored to `+1 Target`. The framework's `sim_timeline_system` dispatches three timed pointer taps directly through the real hit-testing and gesture pipeline.

</template>

</MiruiSnippet>

<ArchFlow kind="headless-testing" />

## Headless app and deterministic clock {#headless-app}

`App::headless(width, height)` constructs an `App` backed by an in-memory software framebuffer (`FramebufSurface` + `SwRendererFactory`). Because animations, springs, scroll momentum, timers, and input simulation read monotonic time from `MonoClock`, tests can install a deterministic manual clock via `AppBuilder::manual_clock()` and drive time explicitly with `app.advance_ms(ms)` (or `app.advance_clock_ns(delta_ns)` for sub-millisecond control) with zero wall-clock sleeps:

```rust,ignore
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;

let mut app = App::builder(FramebufSurface::headless(320, 240))
    .manual_clock()
    .build();

let root = app.spawn_root().id();
// Compose models and views onto `root`, then render the initial frame:
assert!(!app.tick());
app.render().unwrap();

// Advance exactly one 60 Hz frame (16 ms) via `app.step()` slices and re-render only dirty regions:
app.advance_ms(16);
app.render_dirty().unwrap();
```

- `App::headless(width, height)` starts with `.without_clock()` so plain `app.tick()` steps at a fixed 16 ms; calling `app.advance_ms(ms)` or `app.advance_clock_ns(delta_ns)` lazily installs `MonoClock::manual(0)` and advances deterministically (for custom external time sources, use `AppBuilder::clock(fn() -> u64)`).
- Prefer `app.render_dirty().unwrap()` after the initial `app.render().unwrap()` in behavioral tests. `render_dirty()` exercises the same incremental damage-tracking path used on live displays and catches missing `#[observe]` or `watch(...)` subscriptions that a full-frame `render()` would mask.
- `App::headless` requires no display server, SDL library, or browser environment, and runs under standard `cargo test`.

## Headless TUI testing with `MemoryTuiSurface` {#headless-tui-testing}

Enable `feature = "tui"` (zero terminal, PTY, or `std` dependencies) to test terminal layouts, CJK/Emoji widths, subcell graphics, keyboard focus, and ANSI output deterministically through `MemoryTuiSurface`:

```rust,ignore
use mirui::prelude::*;
use mirui::surface::{MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder};
use mirui::ui::widgets::Text;

let surface = MemoryTuiSurface::builder(40, 4)
    .color(TuiColor::TrueColor)
    .graphics(TuiGraphics::HalfBlock)
    .build();
let mut app = App::builder(surface).manual_clock().build();
let root = app.spawn_root().direction(FlexDirection::Column).id();
app.compose(root, |cx| {
    ui! {
        Column {
            Text ("Hello 你好 👍🏽", text_color: ColorToken::Primary)
        }
    };
});
app.advance_ms(16);
app.render().unwrap();

assert_eq!(app.backend.row_text(0), "Hello 你好 👍🏽");
assert!(!app.backend.last_ansi_frame().is_empty());

// Re-rendering an unchanged frame emits 0 ANSI diff bytes:
app.render().unwrap();
assert!(app.backend.last_ansi_frame().is_empty());
```

`MemoryTuiSurface` exposes `grid()` (`CellGrid::get(col, row)` for exact glyph, color, width, and `GlyphStyle` assertions), `row_text(row)`, `to_plain_text()`, `ansi_output()`, `last_ansi_frame()`, `cursor_position()`, `cursor_shape()`, `clipboard_text()` / `set_clipboard_text(...)`, and `insert_before(...)` / `scrollback()`. See [Terminal (TUI) backend](tui-backend.md#headless-testing) for surface configuration options.

## Simulating raw input with SimulatedInput {#simulated-input}

For exact event-level regression tests (pointer down/move/up bursts, multi-touch IDs, physical key presses, rotary detents), schedule `SimCommand` entries inside `SimulatedInput` and install `sim_input_system::system()`:

```rust,ignore
use mirui::input::event::sim::{SimCommand, SimulatedInput, sim_input_system};
use mirui::surface::{InputEvent, PointerKind};

app.add_system(sim_input_system::system());
app.add_resource(SimulatedInput::new(vec![
    SimCommand::at(0, InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(40),
    }),
    SimCommand::after(40, InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(60),
        y: Fixed::from_int(40),
    }),
]));
```

- `SimCommand::at(ms, event)` pins an event to an absolute millisecond offset from the first tick after installation; `SimCommand::after(ms, event)` advances relative to the preceding command.
- Call `.looping(true)` on `SimulatedInput` for continuous soak tests or demo recordings, and `.with_root(entity)` to target a specific overlay root.
- `sim_input_system` dispatches events through the exact same `deliver_input` and `dispatch_pending_gestures` pipeline as real platform surfaces.

## High-level scripted journeys with SimTimeline {#sim-timeline}

`SimTimeline` + `sim_timeline_system::system()` drives multi-step user journeys (taps, eased drags, hover moves, pinches, rotary turns, waits) and supports entity-anchored percentage coordinates so test scripts stay resilient across viewport resizes:

| Constructor | Timing & Emitted Sequence | Anchoring |
| --- | --- | --- |
| `SimAction::tap(point)` | Emits `PointerDown` then `PointerUp` over `100 ms` | `.on(entity)` resolves `Dimension::percent` against `ComputedRect` |
| `SimAction::drag(from, to, duration_ms, ease)` | Interpolates `PointerDown` → `PointerMove` → `PointerUp` using `EaseFn` | `.on(entity)` keeps start/end inside the widget bounds |
| `SimAction::move_to(from, to, duration_ms, ease)` | Emits `PointerMove` without pressing to verify `Hovered` transitions | `.on(entity)` |
| `SimAction::pinch(center, from_dist, to_dist, ms, ease)` | Synthesizes two-finger symmetric pinch movement | `.on(entity)` clamps distance to widget bounds |
| `SimAction::rotate_gesture(center, radius, a0, a1, ms, ease)` | Synthesizes two-finger angular rotation around `center` | `.on(entity)` clamps radius to widget bounds |
| `SimAction::rotate(ticks, step_ms)` / `rotate_smooth(...)` | Dispatches fixed-step or eased rotary encoder detents | Global (ignores `.on`) |
| `SimAction::rotary_click()` | Presses and releases `KEY_ROTARY_PRESS` (`50 ms` hold) | Global |
| `SimAction::wait(ms)` | Pauses timeline progression while springs and animations settle | Global |

```rust,ignore
use mirui::anim::ease;
use mirui::input::event::sim::{SimAction, SimTimeline, sim_timeline_system};

app.add_system(sim_timeline_system::system());
app.add_resource(SimTimeline::new(vec![
    SimAction::tap((Dimension::percent(50), Dimension::percent(50))).on(button_entity),
    SimAction::wait(200),
    SimAction::drag(
        (Dimension::percent(15), Dimension::percent(50)),
        (Dimension::percent(85), Dimension::percent(50)),
        300,
        ease::ease_out_cubic,
    )
    .on(slider_entity),
]));
```

## Visual snapshots and widget assertions {#snapshots}

Mirui exposes two readback methods on `App` for pixel-level verification without custom surface boilerplate:

- **`App::snapshot(&mut self)`**: Renders and presents one frame, returning `Result<Option<Texture<'static>>, RenderError>` containing the full physical framebuffer in the backend's pixel format (`RGBA8888` on `App::headless`). Returns `Ok(None)` when no root is attached.
- **`App::snapshot_widget(&mut self, entity)`**: Copies a single widget's completed offscreen output into an owned `Texture<'static>`. If the entity does not already carry `OffscreenRender`, `snapshot_widget` temporarily attaches one, renders, clones the texture, and cleans up the temporary component. Requires an offscreen budget (`AppConfig::desktop()` defaults to 64 MiB; override via `AppConfig::offscreen_pool_budget`).

```rust,ignore
let mut app = App::builder(surface)
    .config(AppConfig::default().offscreen_pool_budget(256 * 1024))
    .build();
let card_entity = mount_card(&mut app);
let frame = app.snapshot()?.expect("root mounted");
let pixels = frame.read_pixels()?;
let center = pixels.get_pixel(160, 120);
assert_ne!(center, Color::rgb(0, 0, 0));

// Single-widget isolated snapshot:
let card_tex = app.snapshot_widget(card_entity)?.expect("offscreen output");
assert_eq!(card_tex.width(), 160);
```

## Verification checklist for interactive scenes {#verification-checklist}

- **Visibility and bounds**: After `app.render()`, verify interactive widgets have non-collapsed `ComputedRect` dimensions and lie strictly within `(0..width, 0..height)` across both compact and wide viewports.
- **Dirty-rect fidelity**: Capture `app.snapshot()` before and after a simulated tap, calling `app.render_dirty()` (not `app.render()`), and assert pixels change both inside custom `#[view]` canvases and outside the tapped button.
- **Animation progression**: Advance `MonoClock` in `16 ms` steps and assert mid-flight frames differ from both the start frame and the settled end frame, including mid-flight retargeting.
- **Dark and light themes**: Run layout and pixel assertions under both `app.set_theme("light")` and `app.set_theme("dark")` to catch hardcoded colors that disappear against dark surfaces.

For Mirui's own workspace test pyramid, externalized `tests/unit/` rules, grouped integration binaries, and the `cargo xtask ci test-layout` gate, see [Automated test architecture and guidelines](./test-architecture.md).
