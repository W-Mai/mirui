# Terminal (TUI) backend {#tui-backend}

<script setup>
import TerminalExample from '../.vitepress/theme/manual/TerminalExample.vue';
</script>

Build tables, editors and command palettes with `ui!`. Mirui draws widgets on a character grid, handles keyboard and mouse input, and sends only the changes to the terminal.

<details>
<summary>Backend interfaces and supported widgets</summary>

`mirui` treats the terminal as a first-class [`Surface`](https://docs.rs/mirui/latest/mirui/surface/trait.Surface.html) + [`Renderer`](https://docs.rs/mirui/latest/mirui/render/trait.Renderer.html) backend. Applications author standard `ui!`, `#[model]`, `#[system]`, `Canvas`, `TextInput`, `CodeEditor`, `Scroll` + `Scrollbar`, `Table`, `SplitPane`, `Popover`, `TreeProjection`, `Spinner`, `Divider`, `TabBar`, `HelpBar`, and `AppLayer::Top` modals once, and the terminal renderer drives the cell grid and ANSI output automatically.

</details>

<TerminalExample />

## Features and surfaces {#features-and-surfaces}

| Cargo feature | Extra dependencies | Surface | Purpose |
| --- | --- | --- | --- |
| `tui` | None (`no_std + alloc`; `TuiColor::Auto` gates `std::env` behind `std` and defaults to `TrueColor` on `no_std`) | `MemoryTuiSurface` | Headless deterministic cell grid, ANSI diff output, golden snapshots, SSH/virtual-TTY bridges |
| `crossterm` | `crossterm` (`0.29`) + `std` + `tui` | `CrosstermSurface` | Live terminal (macOS, Linux, Windows) with raw mode, SGR mouse, Kitty keyboard, DEC Mode 2027, OSC 52, and panic-safe restore |

Both surfaces implement `DefaultRenderer` pairing `TuiRendererFactory`, whose `default_fonts()` automatically installs `TerminalFontProvider` (powered by `textflow::unicode`—no font files required).

## Quick start {#quick-start}

```rust,no_run
use mirui::app::App;
use mirui::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use mirui::prelude::*;
use mirui::surface::{CrosstermSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder};
use mirui::ui::layout::FlexDirection;
use mirui::ui::theme::{ColorToken, Theme};
use mirui::ui::widgets::Text;

fn main() -> std::io::Result<()> {
    let surface = CrosstermSurface::builder()
        .color(TuiColor::Auto)
        .graphics(TuiGraphics::HalfBlock)
        .open()?;

    let mut app = App::builder(surface)
        .theme(Theme::dark())
        .max_fps(60)
        .build();
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

    let root = app.spawn_root().direction(FlexDirection::Column).id();
    app.compose(root, |cx| {
        ui! {
            Column (padding: (1, 0), border_width: 1, border_color: ColorToken::Outline, gap: 1) {
                Text ("mirui TUI", text_color: ColorToken::Primary)
                Text ("你好世界 👍🏽 · Press Ctrl+C to quit")
            }
        };
    });
    app.run();
    Ok(())
}
```

Run the interactive 3-tab workbench example—**Telemetry** (60 FPS multi-series waveform, 1:1 donut gauges, latency histogram, and interactive controls), **Code** (live `CodeEditor` with Rust syntax highlighting, soft wrap, undo/redo, a live Rust mini-analyzer driving diagnostic undercurls and gutter diff bars, caret-anchored autocomplete and LSP hover via `Popover::at_caret`, `TreeGuides` explorer, and shared-document `TextInput`), and **Tasks & Logs** (reactive task list, virtualized scroll log, and `AppLayer::Top` `FocusScope::modal()` command palette):

```sh
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --braille
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --kitty
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --inline 24
cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --tab 1 --fps 60
```

## Coordinate systems and aspect ratio {#coordinate-systems-and-aspect-ratio}

`TuiOptions::metrics` selects how logical coordinates map to terminal cells:

- **`CellMetrics::Native` (default)** — `1×1` logical unit per terminal cell. `padding`, `gap`, `frame`, and `height` work directly in columns and rows (`1` line of text = `1` row).
- **`CellMetrics::VIRTUAL_8X16`** — `8×16` logical units per cell, letting existing pixel-sized layouts run unmodified at lower resolution.
- **Relative typography units (`Dimension::Em`)** — `1.em()` / `Dimension::em(n)` / `Dimension::em_f32(f)` resolves against the node's inherited `line_height` (`1` row in TUI `Native`, `font_size * line_height` in GUI), letting shared cross-backend layouts scale naturally without per-backend branches.

Because terminal cells are typically taller than they are wide (`~1:2`), `CrosstermSurface` probes the live terminal's physical cell ratio via non-blocking `TIOCGWINSZ` (`xpixel / ypixel`, falling back to `0.5`) and publishes `DisplayInfo::pixel_aspect`. Vector widgets—`Canvas` with `view_box`, `Icon`, and vector `Image`—automatically compensate using `DisplayInfo::effective_pixel_aspect()` so circles, arcs, and emblems stay 1:1 round across GUI, HalfBlock, and Braille:

```rust,ignore
Canvas (frame: (32, 5), view_box: (240, 100), fit: CanvasFit::Contain)
```

> [!NOTE]
> `mirui` uses the CSS `border-box` model: `border_width: 1` reserves the outer 1-cell ring automatically. Because terminal cells are ~1:2 tall and box-drawing strokes sit at the cell center (already leaving half a row of vertical margin), `padding: (1, 0)` gives visually 1:1 balanced inner padding inside a 1-cell TUI border (use `padding: (2, 1)` for roomier modal dialogs). For zero-reflow selection rings or `Heavy`/`Double` emphasis (`outline_width: 2` / `3`) that never shift content or merge into adjacent borders, use `outline: (color, width)` (see [Composition](./composition.md#layout-containers-and-sizing-shorthands)). Built-in controls (`Switch`, `Checkbox`, `Slider`, `ProgressBar`) also derive default intrinsic sizes from the active font's `line_height` and `DisplayInfo::effective_pixel_aspect()` so they stay legible in both GUI and 1×1 TUI without hardcoded `frame` values.

## Subcell graphics and color tiers {#subcell-graphics-and-color-tiers}

| `TuiGraphics` mode | Resolution per cell | Best for |
| --- | --- | --- |
| `HalfBlock` *(default)* | `1×2` TrueColor (`▀`) | Colored charts, smooth gauges, filled bars, emblems |
| `Braille` | `2×4` monochrome-fg dots (`⠀`–`⣿`) | High-density line plots, fine curves, low ANSI bandwidth |
| `Kitty` | Native pixel APC (`ESC _ G`) | High-resolution RGBA `Image` widgets in Kitty / Ghostty / WezTerm (auto-falls back to `HalfBlock` on unsupported terminals & vector draw commands) |
| `Sixel` | Native pixel DCS (`ESC P q`) | 216-color RLE raster `Image` widgets in Sixel terminals (auto-falls back to `HalfBlock` on unsupported terminals & vector draw commands) |
| `Placeholder` | Box outline + `IMG` | Text-only terminals without Unicode block/Braille fonts |
| `Off` | Skips vector graphics | Pure text dashboards |

Unscaled UI controls (`ProgressBar`, `Slider`, `TabBar`, `Button`, `Switch`, `Checkbox`) stay crisp whole-cell fills even in `Braille` mode, while scaled `Canvas::view_box` and rounded vector shapes route through the retained `<= 64 KB` subcell rasterizer (`0` steady-state heap allocations).

`TuiColor` supports `Auto` (detects `$COLORTERM`, `$TERM`, `$NO_COLOR`), `TrueColor`, `Ansi256`, `Ansi16`, and `Monochrome`. Pair constrained terminals with `Theme::ansi16()` or `Theme::monochrome()`.

## Viewport modes and shell handoff {#viewport-modes-and-shell-handoff}

- **`TuiViewport::Fullscreen` (default)** — enters the alternate screen buffer and restores the shell on exit or panic.
- **`TuiViewport::inline(rows)`** — reserves `rows` lines directly below the current prompt without clearing terminal scrollback, and parks the cursor cleanly below the inline region on exit.
  - **`resize_inline(rows)`** dynamically grows or shrinks the live inline height at runtime (e.g., following an auto-growing `TextInput` prompt or transient picker), clearing freed rows on shrink.
  - **`insert_before(&[&str])`** streams permanent completed lines (assistant replies, build logs, diffs) into native terminal scrollback directly above the live inline viewport (`MemoryTuiSurface::scrollback()` captures them deterministically in tests).
- **Subprocess handoff** — `CrosstermSurface` implements `Surface::{on_suspend, on_resume}` and handles `SIGTSTP`/`SIGCONT`. Wrap external interactive commands (such as `$EDITOR` or `git diff`) in `app.while_suspended(|| ...)` to release raw mode and restore cleanly afterward.

## Cross-backend widgets & capabilities {#cross-backend-widgets}

All high-level workbench primitives share identical semantics across GUI, Web, Embedded (`no_std + alloc`), and TUI (`CellMetrics::Native` box-drawing / Braille rendering):

- **`Scrollbar`** — component-attached on any `Scroll` (`Scroll [Scrollbar::vertical()]`) via `PaintPhase::AfterChildren`; defaults to layout-stable `Reserve` gutter (`Overlay` also supported), with `.custom_paint()` hook and pure `Scrollbar::geometry(...)`.
- **`Divider` & `SplitPane`** — horizontal/vertical rules with optional centered label (`Divider`), and overflow-proof resizable two-pane splits (`SplitPane`) supporting drag, double-tap reset, keyboard arrows, and auto-collapse when one pane is `Hidden`.
- **`ListSelection` & `Table`** — attached single/multi selection with O(1) slot invalidation & keyboard navigation (`ListSelection`) on `LazyList` and virtualized multi-column `Table` (sticky header, sortable columns, aligned `Reserve` scrollbar gutter).
- **`Popover`** — cross-layer (`AppLayer::Top`) anchored overlay (`Entity`, `Caret(Entity)` via `TextEditing::caret_rect()`, or `Point`) with 12 placements, viewport flip/clamp, and configurable `DismissPolicy`.
- **`TreeProjection`, `TreeGuides`, `TreeNavigation` & `Spinner`** — flat virtualized tree projection over `LazyList` (`├─`/`└─`/`│ ` guides in TUI, vector lines in GUI) and `MonoClock`-driven `Spinner` (GUI arc / TUI Braille `⠋⠙⠹…`).
- **`TextInput` auto-grow, `CodeEditor`, & recipes** — `TextInput` supports `max_rows` / `.with_auto_grow(min, max)` before switching to vertical scroll, while `CodeEditor` adds virtualized syntax highlighting, soft wrap, multi-cursor editing, and curly diagnostic undercurls (see [Text editing](text-editing.md#code-editor)). Pure headless helpers in `mirui::ui::widgets::recipes` (`PickerFilter`, `fuzzy_score`, `ToastQueue`, `ToastEntry`, `ToastTone`) keep fuzzy command palettes and timed toast notifications declarative with zero steady-state heap churn.
- **`KeymapPlugin` & `HelpBar`** — scoped 1–3 key chords (`g g`, `Space f f`) with timeout and `Escape` cancellation emitting `KeymapTriggered` notices, synchronized live with `HelpBar`.

## Input, CJK/Emoji, clipboard, and 60 FPS pacing {#input-unicode-clipboard-and-pacing}

- **CJK & Emoji width safety**: `TerminalFontProvider` and `DoubleCellGrid` (20 bytes/cell) use `textflow::unicode::CellWidth` for wide CJK, fullwidth punctuation, skin-tone modifiers, ZWJ families, flags, and keycaps. DEC Mode 2027 is enabled on supporting terminals (Kitty, WezTerm, Ghostty, Foot, Contour), while `AnsiDiffEncoder`'s Column-Drift Firewall forces explicit cursor positioning after terminal-dependent clusters so older terminals never drift.
- **Dual-track input & protocols**: negotiates Kitty Keyboard Protocol, bracketed paste, focus events, and SGR mouse click/drag/wheel. Printable ASCII emits both `Key` (shortcuts/Vim chords) and zero-alloc `TextCommitted`; non-ASCII IME bursts and combining sequences coalesce atomically.
- **Rich text & LSP undercurl**: `TextSpan` styles map directly to SGR bold, dim, italic, strikethrough, and colored underline/undercurl (`CSI 4:3 m` + `CSI 58:2:r:g:b m`).
- **Clipboard**: `write_clipboard` emits OSC 52 (with automatic `$TMUX` DCS passthrough) and caches plain text in-process so `read_clipboard` supports in-app Copy/Paste even when the terminal blocks OSC 52 reads.
- **60/120 FPS & idle power**: `AnsiDiffEncoder` wraps non-empty frames in DEC 2026 synchronized output (`?2026h`/`?2026l`) and emits 0 bytes on identical frames. `CrosstermSurface` paces active animations cleanly via `AppBuilder::max_fps(60)` (up to 120+ FPS) and automatically drops into interruptible idle waiting (~0% CPU, instant key wake) after two quiet frames.

## Headless testing {#headless-testing}

`MemoryTuiSurface` requires only `feature = "tui"` (zero terminal/PTY dependency) and exposes `grid()`, `row_text(row)`, `to_plain_text()`, `ansi_output()`, `last_ansi_frame()`, `cursor_position()`, and `clipboard_text()`:

```rust,ignore
use mirui::app::App;
use mirui::surface::MemoryTuiSurface;
use mirui::ui;
use mirui::ui::widgets::Text;

let mut app = App::new(MemoryTuiSurface::new(40, 4));
let root = app.spawn_root().id();
app.compose(root, |cx| {
    ui! { Text ("Hello 你好 👍🏽") };
});
app.render().unwrap();
assert_eq!(app.backend.row_text(0), "Hello 你好 👍🏽");
```
