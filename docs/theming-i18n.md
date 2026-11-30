# Theming and internationalization {#theming-i18n}

Built-in and custom widgets separate semantic color roles (`ColorToken`) from interaction overlays (`WidgetState`) and localize strings through a static translation table (`I18n` + `Locale`). Switching either the active theme or locale repaints affected widgets without rebuilding the component tree.

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1120 250" role="img" aria-label="Theme and I18n resolution flow">
  <defs>
    <linearGradient id="ti-left" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#ef8a68"/><stop offset="1" stop-color="#ce422b"/></linearGradient>
    <linearGradient id="ti-right" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#2479c4"/><stop offset="1" stop-color="#00a38c"/></linearGradient>
  </defs>
  <rect x="1" y="1" width="1118" height="248" rx="22" fill="var(--vp-c-bg-soft)" stroke="var(--vp-c-divider)"/>
  <text x="32" y="38" fill="var(--vp-c-text-2)" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600" letter-spacing="1.2">THEMING &amp; LOCALIZATION</text>
  <text x="32" y="64" fill="var(--vp-c-text-1)" font-family="ui-sans-serif,system-ui,sans-serif" font-size="20" font-weight="700">Live palette swaps and static translation tables without tree rebuilds</text>
  <rect x="32" y="90" width="504" height="126" rx="14" fill="url(#ti-left)"/>
  <text x="50" y="120" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">THEME CHANNEL</text>
  <text x="50" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">Theme · ColorToken · WidgetState</text>
  <text x="50" y="170" fill="#fff1ec" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">ThemedColor resolves semantic tokens + Hovered / Pressed / Error / Disabled</text>
  <text x="50" y="192" fill="#fff1ec" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11">app.set_theme("ocean") · app.edit_theme(|t| ...) · commands.set_theme(...)</text>
  <rect x="564" y="90" width="524" height="126" rx="14" fill="url(#ti-right)"/>
  <text x="582" y="120" fill="#d9fff6" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11" font-weight="600">I18N CHANNEL</text>
  <text x="582" y="146" fill="#fff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="15" font-weight="700">I18n · Locale · i18n_dirty_system</text>
  <text x="582" y="170" fill="#e5fbff" font-family="ui-sans-serif,system-ui,sans-serif" font-size="12">Static (Locale, key, value) slice with EnUs fallback and tracked Signal</text>
  <text x="582" y="192" fill="#e5fbff" font-family="ui-monospace,SFMono-Regular,Menlo,monospace" font-size="11">i18n.set_locale(Locale::ZhCn) → marks Localized Text dirty</text>
</svg>

## Semantic palettes and `ColorToken` {#color-tokens}

`Theme::light()` and `Theme::dark()` are ordinary editable palettes. Widgets accept `ThemedColor` (either a `ColorToken` role or a literal `Color::rgb(...)`) and resolve against the active `Theme` during painting:

```rust,ignore
use mirui::prelude::*;

let ocean = Theme::dark()
    .with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"))
    .with(ColorToken::Primary, Color::rgb(72, 214, 200))
    .with(ColorToken::custom("accent.live"), Color::rgb(120, 240, 216));

app.register_theme(ocean);
app.set_theme("ocean").unwrap();

// Mutate tokens in place with a single repaint:
app.edit_theme(|theme| {
    theme.set(ColorToken::Primary, Color::rgb(96, 230, 214));
});
```

Unbound `ColorToken::Custom(...)` keys paint bright magenta (`rgb(255, 0, 255)`) so missing tokens are caught visually immediately. Inside event callbacks and systems, inspect `res!(Theme)` / `res!(ThemeCatalog)` and switch themes through `commands.set_theme(...)`.

## Automatic `WidgetState` overlays {#widget-states}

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
