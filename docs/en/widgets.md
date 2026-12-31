# Built-in widgets catalog {#widgets}

A UI built with `ui!`, `UiScope::spawn`, or `UiScope::attach` installs the built-in Views it uses. The App starts with Children and Style. A declaration is installed once per App, including when the first instance appears in a conditional branch. Creating more instances reuses the same registration.

Use `app.with_widget(custom::view())` to install a custom View or provide a replacement system list before building the first instance. Each explicit registration adds a descriptor and its systems. For an additional View on an existing component, `cx.spawn(custom::bind(value))` requests the declaration as part of construction. Its behavior applies to all matching entities in that App. Low-level ECS code using `World::insert` must explicitly register its Views.

For generic routes, [the navigation forms of `ui!`](./navigation.md) install the View for the route type. If you pass a raw `PageView<Route>` or `NavigationStack<Route>` to `cx.spawn`, register `app.with_widget(page_view::view::<Route>())` or `app.with_widget(navigation::view::<Route>())` first. Both modules live under `mirui::ui::widgets`.

## Construction and default styles {#construction}

Choose the common preset on the component that creates the node. The same declaration works when a generic function forwards a value to `cx.spawn`.

```rust
#[mirui::component(default_style = StylePreset::EXPAND)]
#[derive(Default)]
struct Meter {
    #[property]
    pub level: i32,
}

// Inside a composition
let meter = cx.spawn(Meter { level: 7 });
let panel = ui! { View(height: 24) [Meter { level: 7 }] };
```

The meter grows into the available space. The panel keeps its height because attaching data leaves the host's layout rule in place. The same applies to dependencies supplied by `#[component(requires(...))]`. A tuple can contain one builder and additional components. Without a builder, at most one direct component may declare a default style.

Each direct attribute takes precedence over inline style, followed by classes and the construction defaults. An explicit zero counts. Use a single `.style(...)` for a preset or a tuple of presets. A whole `Style` supplies every ordinary style field, including values equal to their defaults. Dropping a class restores the next applicable value for each field.

**Layout builders**

Use `View`, `Row`, `Column`, `Stack`, `Scroll` or `Spacer` from `mirui::ui::widgets` to construct a layout in ordinary Rust. A spacer takes the available space on its parent’s main axis. It needs no child or dedicated component. A scroll container respects an explicit `ScrollConfig` or `ScrollOffset` in either tuple order.

```rust
use mirui::ui::widgets::{Row, Spacer, View};

cx.children(Row::build(), |cx| {
    cx.spawn(View::build().style(style!(width: 32)));
    cx.spawn(Spacer::build());
    cx.spawn(View::build().style(style!(width: 24)));
});
```

Every built-in widget uses semantic `ColorToken` defaults, supports reactive `${ ... }` attributes inside `ui!`, and composes cleanly inside flexbox containers.

<MiruiSnippet recipe="controls-gallery" label="Button, Switch, Checkbox, Slider & ProgressBar" file="recipes.rs" height="230px">

<template #exercise>

Toggle `Switch` and `Checkbox`, drag `Slider`, and click `Button` to observe how built-in controls emit typed notifications (`Toggled`, `ValueChanged`, `Tap`) and drive `ProgressBar` and `Text` reactively.

</template>

</MiruiSnippet>

<ArchFlow kind="widget-catalog" />

## Layout containers {#layout-containers}

| Widget | Layout Defaults | Typical Use |
| --- | --- | --- |
| **`View`** | `FlexDirection::Row` | Generic box, card background, or custom `#[view]` host. |
| **`Column`** | `FlexDirection::Column` | Vertical lists, forms, and page stacks. Supports `gap`, `padding`, `justify`, `align`. |
| **`Row`** | `FlexDirection::Row` | Toolbars, inline action rows, and status bars. |
| **`Stack`** | `FlexDirection::Stack`, children overlap in declaration order | Badges, layered cards, `DropShadow` + foreground panels, and floating HUD overlays. |
| **`Grid`** | Demand-linked multi-column grid (`columns: Track::...`, `row_gap`, `column_gap`, `col_span`) | Adaptive card grids (`Track::auto_fit(240)`), fixed column counts (`Track::count(3)`), and mixed `Track::px` / `percent` / `fr` / `auto` dashboards with stack-allocated column solving (0 steady-state allocs up to 16 columns). |
| **`Spacer`** | `grow: 1`, `min_width: 0`, `min_height: 0` | Pushes sibling items apart inside a `Row` or `Column`. Pointer input passes through empty space. Add `HitTarget` to opt in. |
| **`Scroll`** | `FlexDirection::Column`, `grow: 1`, `min_width: 0`, `min_height: 0`, `clip_children: true`, `ScrollOffset` + `ScrollConfig { elastic: false }` | Scrollable viewport with inertia (see [Scrolling](scrolling.md)). |

Note that `App::spawn_root()` uses `FlexDirection::Stack` + `AlignItems::Stretch` so top-level content and modal overlays share the full viewport; call `app.spawn_root().direction(FlexDirection::Column).id()` if a single-column root is preferred.

## Display widgets {#display-widgets}

| Widget | Key Props / Components | Notes |
| --- | --- | --- |
| **`Text`** | `text`, `capacity`, `spans`, `font_size`, `text_color`, `text_align`, `overflow`, `max_lines`, `paragraph` | Shaped paragraphs, inline styled `TextSpan` runs, ellipsis truncation, CJK fallback, and `TextPath` curved layout (see [Typography](typography.md)). |
| **`Icon`** | `path`, `frame` / `size`, `color`, `viewbox`, `scale` | Renders compile-time `path!` vector icons via draw transform with zero per-frame allocation (see [Vector drawing](vector-drawing.md)). |
| **`Image`** | `ImageSource` (texture token, vector `Path`, or `Handle<Texture>`), `composite`, `radius` | Textures stretch to the widget rect with optional rounded clipping; supports Kitty Graphics / Sixel passthrough on terminal backends (see [MIRX media assets](mirx-media.md)). |
| **`ProgressBar`** | `value: Fixed` (`0..=1`), `border_radius`, `frame`, theme colors | Smooth animated or direct linear progress indicator. |
| **`Divider`** | `orientation`, `label`, `color`, `thickness` | Horizontal or vertical separator rule with optional centered label; merges into adjacent terminal box-drawing borders (`├┤┬┴┼`). |
| **`Spinner`** | `active`, `color`, `track_color`, `thickness`, `frames`, `interval_ms` | `MonoClock`-driven activity indicator: rotating arc on pixel backends and Braille/ASCII animation on terminal cell grids. |
| **`HelpBar`** | `hints`, `max_items`, `separator`, `key_color`, `label_color` | Compact keybinding status strip reading active bindings from `KeymapPlugin` (narrowing live during multi-key chords) plus static `HelpHint` entries. |
| **`Canvas`** | `clear`, `view_box`, `fit`, `fill_rect`, `fill_rounded_rect`, `stroke_rect`, `fill_circle`, `stroke_circle`, `line`, `arc` | Retained `#![no_std]` 2D drawing surface clipped to widget bounds with aspect-aware `view_box` scaling; reuses its internal op buffer across frames via `clear()` and works identically across pixel backends, TUI subcell graphics, and `mirvm` dynamic modules. |

```rust,ignore
use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::Canvas;

#[component]
struct RadarStage;

#[system(order = Animation)]
fn paint_radar(rows: query!(mut Canvas, optional ComputedRect; with RadarStage;)) {
    for (mut canvas, rect) in rows {
        let (w, h) = rect.map_or((Fixed::from_int(200), Fixed::from_int(120)), |r| {
            (r.0.w, r.0.h)
        });
        let cx = w / Fixed::from_int(2);
        let cy = h / Fixed::from_int(2);
        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, ColorToken::SurfaceVariant);
        canvas.stroke_circle(cx, cy, 28, 2, ColorToken::Primary);
        canvas.arc(cx, cy, 28, 0, 120, 3, ColorToken::Secondary);
    }
}
```

## Interactive controls {#interactive-controls}

| Widget | Primary Events | Key Props |
| --- | --- | --- |
| **`Button`** | `on Tap` | Label text or child content, `normal_color`, `pressed_color`, `text_color`, `ButtonSize`, `StylePreset<Button>`. |
| **`Switch`** | `on Toggled` (`event.now`) | Binary toggle pill with animated thumb; accepts `on: bool`. |
| **`Checkbox`** | `on Toggled` (`event.now`) | Square checkmark toggle; accepts `checked: bool`. |
| **`Slider`** | `on ValueChanged` (`event.new`) | Continuous `Fixed` range (`min`, `max`, `value`) supporting pointer drag and rotary/keyboard steps. |
| **`NumberInput`** | `on NumberChanged` (`event.new`, `event.old`) | Scrubbable numeric field with horizontal drag-scrub (`HoverCursor` ew-resize), keyboard arrow stepping, inline text edit, and reactive `value` / `min` / `max` / `step` / `precision` / `unit` bindings. |
| **`Select`** | `on SelectChanged` (`event.index`) | Anchored dropdown selector (`SelectOption` slice, keyboard navigation, scroll window, viewport flip, `FontToken::FALLBACK` CJK support, reactive `selected` / `open` / `placeholder`). |
| **`ColorPicker`** | `on ColorChanged` (`event.color`, `event.hsva`) | `Inline` or `Popover` swatch HSVA color picker with SV pad, hue/alpha sliders, `#RRGGBB`/`#RRGGBBAA` hex edit, and reactive `color` / `hsva` / `mode` / `open` bindings. |
| **`Disclosure`** | `on DisclosureToggled` (`event.open`) | Collapsible header + body section for inspector groups with animated chevron and reactive `title` / `open` binding. |
| **`TextInput`** | `TextEditing`, `on Key`, clipboard requests | Single-line or auto-growing multi-line editable text (`lines`, `max_rows` / `.with_auto_grow`), decoupled `focus_border_color` / `selection_color` / `preedit_underline_color`, `TabKey`, `TabSize`, `TextInputCaret`, built-in Primary Undo/Redo when history is enabled, backed by `TextDocument` and `Placeholder` (see [Text editing](text-editing.md)). |
| **`CodeEditor`** | `CodeEditor::Changed`, `CodeEditor::CursorMoved`, `on Key`, clipboard requests | Virtualized cross-backend code editor with `IndexedTextBuffer`, soft wrap (`CodeWrap`), 8 built-in `SyntaxLanguage` lexers + `SyntaxHighlighter`, `CodeDiagnostic` undercurls, `GutterConfig`/`GutterMark`, multi-cursor `SelectionSet`, `SearchQuery`, and `CodeEditorCommand` (see [Built-in CodeEditor](text-editing.md#code-editor)). |

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Checkbox, ProgressBar, Slider, Switch};

ui! {
    Column (padding: 14, gap: 10) {
        Row (gap: 10, align: AlignItems::Center) {
            Switch (on: ${ state.enabled() }) on Toggled { state.set_enabled(event.now); }
            Checkbox (checked: ${ state.agree() }) on Toggled { state.set_agree(event.now); }
        }
        Slider (
            frame: (Dimension::FULL, 24),
            min: Fixed::ZERO,
            max: Fixed::from_int(100),
            value: ${ state.level() }
        ) on ValueChanged {
            state.set_level(event.new);
        }
        ProgressBar (frame: (Dimension::FULL, 8), value: ${ state.level() / Fixed::from_int(100) })
        Button ("Reset") on Tap { state.reset(); }
    }
};
```

### Code editor (`CodeEditor`) {#code-editor}

`CodeEditor` is a built-in virtualized multi-line editor that works identically across GUI, Web, Embedded (`no_std + alloc`), and TUI without adding Flash/RAM overhead to apps that do not instantiate it:

- **Shared documents & split views**: `CodeEditor::new()` / `CodeEditor::from_text(...)` own a local `IndexedTextBuffer` with bounded undo/redo history (`HistoryLimits::EDITOR_DEFAULT`), while `CodeEditor::with_document(doc)` / `CodeEditor (document: doc.clone(), ...)` bind a shared `TextDocument` model so multiple panes (e.g. inside `SplitPane`) edit the same file with independent scroll offsets, cursors, and wrap modes.
- **Configuration (`CodeEditorConfig`)**: soft wrap (`CodeWrap::{None, Viewport, Column}`), pinned gutter (`GutterConfig` with `LineNumberMode::{None, Absolute, Relative, Hybrid}`, diagnostic signs, and `GutterMark` diff bars), `IndentStyle`, `TabSize`, `EditorInputMode::{Standard, ReadOnly, Custom}`, active-line highlight, bracket matching, indent guides, and optional `ruler_column`.
- **Syntax, diagnostics, multi-cursor & search**: 8 zero-dependency built-in `SyntaxLanguage` lexers (`Plain`, `Rust`, `CLike`, `Python`, `Json`, `Toml`, `Markdown`, `Diff`) with 64-line `LexState` checkpointing, pluggable `SyntaxHighlighter`, theme-adaptive `SyntaxTheme`, `CodeDiagnostic` (`DiagnosticSeverity`) curly undercurls, multi-cursor `SelectionSet`, `SearchQuery`, and typed semantic commands via `commands.code_editor(target, CodeEditorCommand::...)`.

See [Built-in CodeEditor](text-editing.md#code-editor) for full configuration, syntax, command, and example details.

## Collections and navigation widgets {#collections-and-navigation}

| Widget | Purpose | Guide |
| --- | --- | --- |
| **`TabBar` & `TabContent`** | Segmented tab strip paired with indexed content panels and optional `FollowBounds` sliding indicator. | [Navigation and motion](navigation.md) |
| **`NavigationStack`** | Push/pop hierarchical page stack driven by `NavigationPath` with configurable `PageTransition`. | [Navigation and motion](navigation.md) |
| **`PageView`** | Horizontal swipeable pager with snap physics and page index binding. | [Navigation and motion](navigation.md) |
| **`LazyList`** | Windowed virtualized list (`ListItems` / `ListItem`) that materializes only visible rows; the list is its own scroll viewport. | [Virtualized rows](model-collections.md#virtualized-rows) |
| **`ListSelection`** | Attachable single/multi-row cursor and selection capability on `LazyList` or `Table` (`ListKey`, `ListActiveChanged`, `ListSelectionChanged`, `ListActivated`) with keyboard navigation, auto-scroll, and double-tap activation. | [List selection](model-collections.md#list-selection) |
| **`Table`** | Virtualized multi-column data grid (`TableColumn`, `ColumnWidth::{Px, Percent, Fill}`, sticky sortable header `SortChanged`, horizontal scroll sync, and `CreateRow` recycling). | [Virtualized data tables](model-collections.md#table) |
| **`TreeProjection`, `TreeGuides` & `TreeNavigation`** | Flat visible-row tree adapter over `LazyList` + `ListSelection`, rendering GUI indent guides or TUI box connectors (`├─`/`└─`/`│`) and handling `Left`/`Right` expand/collapse/parent navigation. | [Virtualized trees](model-collections.md#tree-views) |

## Overlays, panes, scrollbars, and recipes {#overlays-panes-recipes}

| Component / Helper | Purpose |
| --- | --- |
| **`Scrollbar`** | Attachable vertical/horizontal scrollbar (`ScrollbarPlacement::{Reserve, Overlay}`, `ScrollbarVisibility::{Auto, Always, Hidden}`) supporting thumb drag, track jump, and custom `PaintPhase::AfterChildren` rendering via `Scrollbar::geometry()` (see [Scrollbars](scrolling.md#scrollbars)). |
| **`SplitPane`** | Horizontal or vertical two-pane resizable container (`ratio`, `min_first`, `min_second`, `handle_size`) supporting pointer drag, double-tap reset, keyboard stepping, and automatic collapse when one pane is `Hidden`. |
| **`Popover`** | Cross-layer anchored floating overlay (`AnchorTarget::{Entity, Caret, Point}`, 12 `Placement`s, viewport flip/clamp, scroll/clip tracking, `DismissPolicy`, and `PopoverDismissed`). |
| **`Tooltip`** | Attachable hover hint (`Tooltip::const_new("...")` / `Tooltip::new(...)`, reactive `text` / `placement` / `delay_ms` / `offset`) with idle-loop hover delay wakeup (`App::tick_wait_ns`) and inherited target typography + `FontToken::FALLBACK`. |
| **`Dialog`** | Modal dialog overlay (`AppLayer::Top`, dimmed backdrop, `Escape` / outside-click `DismissPolicy`, `DialogDismissed`, reactive `open` via `BindingRole::Maintenance` so closed dialogs reopen reactively). |
| **`FloatingPanel`** | Draggable non-modal inspector/palette window (`title`, `closable`, `FloatingPanelClosed`, viewport clamping, reactive `open` / `pos_x` / `pos_y`). |
| **`ContextMenu`** | Secondary-click and programmatic contextual menu (`ContextMenuItem::{action, action_with_shortcut, divider}`, disabled rows, keyboard navigation, `ContextMenuSelected`, `ContextMenuOpened`, reactive `open` / `anchor_point`). |
| **`SuppressFocusRing`** | Zero-sized marker component suppressing the automatic focus outline on custom focusable editors or canvases while preserving full keyboard focus routing. |
| **`mirui-asset-viewport`** *(extension crate)* | Opt-in standalone crate (`AssetViewport`, `SharedCanvasCamera`, `AssetViewportPlugin`) providing interactive zoom/pan, checkerboard/grid backdrops, pixel rulers, and marquee selection for asset/image/CAD tools with zero cost to apps that do not depend on it. |
| **`KeymapPlugin`** | Scoped multi-key chord recognizer (`KeyStroke`, `KeyChord`, `KeyBinding`, `KeymapTriggered`, prefix-shadowed timeout/mismatch handling) on the App fallback `Key` channel (see [Keyboard focus and scoped keymaps](events.md#keyboard-focus-and-keymaps)). |
| **`PickerFilter` & `ToastQueue`** | Zero-churn `no_std + alloc` fuzzy subsequence filter (`PickerFilter`, `fuzzy_score`, designed for command palettes over `LazyList`) and `MonoClock`-driven bounded toast queue (`ToastQueue`, `ToastEntry`, `ToastTone::{Info, Success, Warning, Error}`). |

For building custom interactive controls with typed events and custom `#[view]` draw code, see [Building custom widgets](widget-events.md).
