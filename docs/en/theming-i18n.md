# Theming and internationalization {#theming-i18n}

Built-in and custom widgets separate semantic color roles (`ColorToken`) from interaction overlays (`WidgetState`) and localize strings through a static translation table (`I18n` + `Locale`). Switching either the active theme or locale repaints affected widgets without rebuilding the component tree.

<MiruiSnippet recipe="theme-i18n" label="Live Theme & Locale Switch" file="recipes.rs" height="220px">

<template #exercise>

Click `Switch theme` to cycle `Light`, `Dark`, and `Warm` palettes via `commands.set_theme(...)`, and click the primary button to cycle `en-US`, `fr-FR`, and `de-DE` translations resolved through `t!(...)`. A theme built at run time takes owned metadata through `ThemeInfo::from_owned(id, name, description)`, and `set_theme` and `ThemeCatalog::get` accept an owned or borrowed string id.

</template>

</MiruiSnippet>

<ArchFlow kind="theming-i18n-layers" />

## Semantic palettes and `ColorToken` {#color-tokens}

Built-in palettes cover desktop, mobile, embedded, and terminal displays—all are ordinary editable `Theme` values:

- **`Theme::dark()`** and **`Theme::light()`** — bundled full-color palettes (pre-registered in `ThemeCatalog` as `"dark"` and `"light"`). By default, `App::new` and `App::builder` start with **`ThemeSource::system()`**, which selects `"light"` or `"dark"` from the host OS and falls back to `"dark"` on embedded or headless surfaces without a system scheme.
- **`Theme::ansi16()`** (id `"ansi16"`) — canonical 16-color VGA/ANSI palette designed to round-trip through TUI ANSI-16 quantization with zero drift, and suitable for basic terminals and 4-bit displays.
- **`Theme::monochrome()`** (id `"monochrome"`) — high-contrast black-and-white palette for 1-bit OLEDs, e-ink panels, and `NO_COLOR` terminals.

## System color scheme and OS window chrome {#system-color-scheme}

`ColorScheme` (`Dark` | `Light`) is the single bridge between host OS appearance and `Theme`:

- **Follow OS automatically *(default)***: `App::new(surface)` and `App::builder(surface)` default to `ThemeSource::system()` (mapping `Dark` → `"dark"` and `Light` → `"light"`). Whenever the host reports `InputEvent::ColorSchemeChanged(scheme)`, `App` switches the active theme in place and leaves native window chrome inheriting the OS appearance (`Surface::set_window_theme(None)`).
- **Custom dark/light pairs**: call `.theme(ThemeSource::system_pair("studio-dark", "studio-light"))` (or `app.set_theme(ThemeSource::system_pair(...))`). Registering custom themes either before `set_theme` or right after `AppBuilder::build()` activates the matching scheme immediately.
- **Lock a fixed theme**: pass `.theme(Theme::dark())`, `.theme("light")`, or call `app.set_theme("ocean")` / `commands.set_theme("light")`. Locking exits System mode and synchronizes native window chrome via `Surface::set_window_theme(Some(theme.color_scheme()))` so the titlebar never clashes with the canvas.
- **Inspect runtime appearance**: read `app.system_color_scheme() -> Option<ColorScheme>` and `theme.color_scheme() -> ColorScheme` (derived from `ColorToken::Surface` luminance for custom palettes).

```rust,ignore
use mirui::prelude::*;

// 1. Default: automatically tracks macOS / Windows / Linux / Web / Terminal appearance.
let mut app = App::new(surface);

// 2. Or track a custom dark/light pair:
let mut app = App::builder(surface)
    .theme(ThemeSource::system_pair("ocean-dark", "ocean-light"))
    .build();
app.register_theme(ocean_dark).register_theme(ocean_light);

// 3. Or lock a fixed theme and sync native window chrome:
app.set_theme("ocean-dark").unwrap();
// Re-enter OS tracking at any time:
app.set_theme(ThemeSource::system()).unwrap();
```

| Backend | Startup Detection | Live OS Tracking | Window Chrome Sync |
| --- | --- | --- | --- |
| **Softbuffer / WGPU / WgpuHost / MobileWgpu** (`winit`) | `window.theme()` | `WindowEvent::ThemeChanged` | `Window::set_theme(...)` |
| **SDL / SDL-GPU** (macOS) | `NSAppearance` | Window activation + throttled poll | `NSWindow.appearance` |
| **Web Canvas** | `prefers-color-scheme` | `MediaQueryList` `"change"` listener | Canvas color scheme |
| **Terminal (`CrosstermSurface`)** | Bounded OSC 11 + `$COLORFGBG` | Initial probe | Terminal-owned |
| **MCU / Headless** | `None` (defaults to `"dark"`) | Optional `InputEvent::ColorSchemeChanged` | No-op |

Widgets accept `ThemedColor` (either a semantic `ColorToken` role—`Primary`/`OnPrimary`, `Secondary`/`OnSecondary`, `Tertiary`/`OnTertiary`, `Surface`/`OnSurface`, `SurfaceVariant`/`OnSurfaceVariant`, `Success`, `Error`, `Outline`, `Shadow`, **`Focus`** for keyboard focus rings and active highlights, or `ColorToken::custom(...)`—or a literal `Color::rgb(...)`) and resolve against the active `Theme` during painting:

```rust,ignore
use mirui::prelude::*;

let ocean = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200))
    .with(ColorToken::Focus, Color::rgb(120, 232, 224))
    .with(ColorToken::custom("accent.live"), Color::rgb(120, 240, 216));

app.register_theme(ocean);
app.register_theme(Theme::ansi16());
app.register_theme(Theme::monochrome());
app.set_theme("ocean").unwrap();

// Mutate tokens in place with a single repaint:
app.edit_theme(|theme| {
    theme.set(ColorToken::Primary, Color::rgb(96, 230, 214));
});
```

Unbound `ColorToken::custom(...)` keys paint bright magenta (`rgb(255, 0, 255)`) so missing tokens are caught visually immediately. Inside event callbacks and systems, inspect `res!(Theme)` / `res!(ThemeCatalog)` and switch themes through `commands.set_theme(...)`.

## Automatic `WidgetState` overlays {#widget-states}

<ThemeTokenStudio />

`ThemedColor::resolve_in(theme, state)` routes interaction states automatically so individual widgets do not duplicate per-state color tables:

| `WidgetState` | Automatic Overlay Rule |
| --- | --- |
| `Enabled` | Base token or literal color unchanged |
| `Hovered` | Blends 8% `OnSurface` over the base color |
| `Pressed` | Blends 12% `OnSurface` over the base color |
| `Error` | Blends 16% `Error` over the base color |
| `Disabled` | Blends text/icon roles to 38% and container roles to 12% on `Surface` |

## Static translations and runtime `Locale` {#i18n-locale}

`I18n` stores a reactive `Signal<Locale>` alongside a `&'static [(Locale, &'static str, &'static str)]` translation table. Missing keys in the active locale automatically fall back to `Locale::EnUs`:

```rust,ignore
use mirui::core::i18n::{I18n, Locale, Translation};

static STRINGS: &[Translation] = &[
    (Locale::EnUs, "action.start", "Start"),
    (Locale::ZhCn, "action.start", "开始"),
];

app.add_resource(I18n::new(Locale::EnUs).with_translations(STRINGS));
```

- Calling `i18n.set_locale(Locale::ZhCn)` updates the reactive signal and triggers `i18n_dirty_system`, marking every `Localized` `Text` entity `Dirty` so layout and rendering pick up the new strings immediately.
- Use `i18n.observe_locale()` inside `${...}` reactive expressions when non-text attributes (such as unit labels or layout tweaks) also depend on the active language.
- Parse browser or OS language tags such as `"zh-CN"` or `"en-US"` with `Locale::from_tag(tag)`.
