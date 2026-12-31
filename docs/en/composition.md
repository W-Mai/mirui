# Composition, roles, and custom views {#composition-roles-and-custom-views}

How `#[compose]` functions, resource borrows (`res!`), forwarded props (`prop!`), ECS systems (`#[system]`), and custom view descriptors (`#[view]` / `ui!(compose Name)`) fit together.

For reactive models, signals, and stylesheets, see [Reactive state and styles](state-management.md). For event payload routing and gesture recognition, see [Events and callbacks](events.md).

<MiruiSnippet recipe="layout" label="Composition & Flexbox" file="recipes.rs" height="230px">

<template #exercise>

Tap `Toggle width` or drag the bottom-right grip to resize the viewport—the primary card switches between `96 px` and `156 px` while its `grow: 1.0` sibling claims the rest of the row.

</template>

</MiruiSnippet>

---

## Layout containers and sizing shorthands {#layout-containers-and-sizing-shorthands}

Six built-in layout primitives cover horizontal flow, vertical flow, Z-axis layering, scrolling, and flexible spacing inside `ui!`:

| Primitive | Default layout | Typical use |
| --- | --- | --- |
| `Row` | `FlexDirection::Row` | Toolbars, chips, horizontal controls (hugs content on main axis, propagates flexibility upward per axis) |
| `Column` | `FlexDirection::Column` | Pages, cards, vertical forms (hugs content on main axis, propagates flexibility upward per axis) |
| `Stack` | `FlexDirection::Stack` | Layered vector icons, tab decks, HUD overlays on top of a stage—non-absolute children overlap within the padded content rect without repeating `Position::Absolute` or `100%` dimensions |
| `Grid` | Demand-linked multi-column grid (`columns: Track::...`, `row_gap`, `column_gap`) | Adaptive multi-column card grids (`Track::auto_fit(240)`), fixed counts (`Track::count(3)`), or mixed `Track::px`/`percent`/`fr`/`auto` tracks with `col_span` and stack-allocated solving |
| `Spacer` | `grow: 1`, `min_width: 0`, `min_height: 0` | Flexible gap between siblings in a `Row` or `Column`. Pointer input passes through empty space. Add `HitTarget` to opt in. |
| `Scroll` | `FlexDirection::Column`, `grow: 1`, `min_width: 0`, `min_height: 0`, `clip_children: true`, `ScrollOffset` + `ScrollConfig` | Scrollable viewport that automatically fills remaining space when `Auto`-sized |
| `View` | `FlexDirection::Row` | Generic container or custom-painted box |

Sizing helpers and automatic layout propagation eliminate repetitive `grow: 1` and pixel-height boilerplate without changing `LayoutStyle` memory footprint:
- **Root, content hugging & upward flex propagation**: `App::spawn_root()` defaults to `FlexDirection::Stack` with `AlignItems::Stretch`, so top-level `Auto`-sized pages fill the viewport without `grow: 1`. Non-empty containers hug their children instead of collapsing to `0 px`, and automatically propagate flexibility upward along any axis where a descendant expands (`Spacer`, `Scroll`, `LazyList`, `PageView`, `NavigationStack`, `StackViewport`, or explicit `grow > 0`). Only weighted splits (`grow: 2` vs `grow: 1`) or equal-width strips need explicit `grow`.
- **Sizing, padding, border, and absolute shorthands**:
  - `frame: 24` sets both `width` and `height` to `24`; `frame: (Dimension::FULL, 32)` sets width and height from a 2-tuple. `Button::size` stays reserved for `ButtonSize` density (`Compact` / `Regular` / `Custom`).
  - `padding: 12` sets uniform pixel padding; `padding: (16, 8)` sets symmetric horizontal/vertical padding (equivalent to `Padding::hv(16, 8)`). `Padding` also provides `const` constructors `Padding::ZERO`, `Padding::px(v)`, `Padding::hv_px(h, v)`, `Padding::from_dim(d)`, `Padding::hv_dim(h, v)`, plus `Padding::all(v)`, `Padding::hv(h, v)`, `Padding::horizontal(h)`, `Padding::vertical(v)`.
  - `border: (color, width)` sets `border_color` and `border_width` together (in both `ui!` and `style!`), and `border_color` / `border_width` can be written in either order without overwriting each other. `mirui` uses the CSS `border-box` model: `border_width` is an inward layout inset (`Layout` invalidation) that shrinks the `padding-box` (`padding` starts inside the border, `clip_children` clips to the `padding-box`, and `Position::Absolute` resolves against the `padding-box`).
  - `outline: (color, width)` / `outline_color` / `outline_width` attaches a sparse `Outline` component (`Outline::new(color, width)` / `Outline::NONE`) that paints a CSS border-box inset overlay ring **after** children (`VisualDirty`-only, zero layout reflow, no effect on clipping or hit-testing, and never merges into neighboring TUI box-drawing borders). Use `outline` for reactive selection rings, hover highlights, and emphasis frames; active keyboard focus temporarily overrides the outline channel and restores it on blur.
  - `gap: 8` sets spacing on single-axis `Column`, `Scroll`, and `Row` containers (reserve `row_gap` / `column_gap` for wrapping containers or `Grid` layouts that need distinct spacing per axis).
  - Setting `left`, `top`, `right`, `bottom`, or `inset` without an explicit `position` automatically selects `Position::Absolute` (set `position: Position::Flex` to opt out). Cross-axis per-item override uses `align_self`, and sparse `AspectRatio` locks width/height proportions without bloating `LayoutStyle`.
  - **Responsive layout queries (`@`) & non-rectangular displays**: `@width` / `@height` read the widget's own laid-out size, `@parent.width` / `@parent.height` read the direct parent's size, and `@id(name).width` reads any named widget's size (no `container: true` flag is needed). On rounded/watch displays, attach `FollowContour`, `ConcentricRadius`, or `IgnoreSafeArea` to adapt automatically to `DisplayContour` and physical `screen_insets`.
- **`Dimension` units, constants & `Fixed` integer comparisons**: `Dimension` supports pixels (`Dimension::Px` / `Dimension::px(n)` / `16.px()`), percentages (`Dimension::Percent` / `Dimension::percent(n)` / `50.pct()`), typography-relative **`Dimension::Em`** (`Dimension::em(n)` / `Dimension::em_f32(f)` / `1.em()` via `DimensionExt`, resolving against the node's inherited `line_height` via `resolve_em` so shared layouts scale seamlessly across GUI fonts, HiDPI, and 1×1 TUI `Native` cells), plus `Auto` and `Content`, and constants `Dimension::ZERO`, `Dimension::FULL` (`100%`), `Dimension::HALF` (`50%`). `Fixed` compares directly against `i32` (for example `node.width < 400` in `@id(...)` responsive expressions).
- **Integer flex factors & cross-axis stretch**: `grow: 1` and `shrink: 0` accept integer literals as well as floats. Setting `align: AlignItems::Stretch` on a `Column`, `Row`, or `Stack` stretches `Auto`-sized children—including `Text` and `Button`—across the container while respecting `min_*` and `max_*` bounds, moving `width: Dimension::FULL` from individual children onto the parent `Column`.
- **Text sizing & paragraph shorthands**: `Text` measures its own intrinsic width and wraps on a second pass against the resolved box width, so labels and wrapped paragraphs do not need hardcoded pixel heights. Put `align: AlignItems::Stretch` on a parent `Column` (or `style: StylePreset::FILL_W` on a single label) when text should span the available width, use `Spacer ()` or `style: StylePreset::EXPAND` inside a `Row`, and reserve explicit `width` / `frame` for fixed-width readouts. `ParagraphStyle` provides `const` presets (`ParagraphStyle::label()`, `label_start()`, `label_end()`) and builders (`with_align`, `with_wrap`, `with_overflow`, `with_max_lines`, `with_direction`), and `ui!` / `style!` accept zero-overhead `text_align`, `text_wrap`, `overflow`, `max_lines`, and `line_height` shorthands that fold onto `ParagraphStyle` at compile time.

```rust,ignore
ui! {
    Column (align: AlignItems::Stretch, padding: (12, 8), gap: 8) {
        Row (align: AlignItems::Center) {
            Text ("Layers", font_size: 14)
            Spacer ()
            Button ("Reset", size: ButtonSize::Compact, style: StylePreset::FIXED)
        }
        Scroll {
            // Claims all remaining vertical space automatically—zero `grow: 1` needed
            Stack (style: StylePreset::CENTER, border: (ColorToken::Outline, 1), border_radius: 10) {
                Image (src: path!(M 0 0 H 32 V 32 H 0 Z), viewbox: 32, color: ColorToken::SurfaceVariant)
                Text ("Centered badge", font_size: 12)
            }
        }
    }
};
```

---

## Choosing state and rendering roles {#choosing-state-and-rendering-roles}

<ArchFlow kind="uml-ecs-roles" />

| Role | Use | Update path |
| --- | --- | --- |
| `#[model]` | Registered business state, including multiple instances of one type | Generated handle methods compare `#[observe]` values, publish named revisions, and deliver typed effects |
| `Signal<T>` | A standalone reactive value or a value published by another owner | `set` / `update` notify reactive readers |
| `#[component]` | Data attached to an entity | World insertion and replacement drive component lifecycle; `model!(T)` fields retain registered model identity |
| `#[compose]` | Build a widget subtree | `model!(T)` parameters share instances; `prop!(T)` inputs forward static values or getters to consuming bindings |
| `com!(entity, T)` | Read a component during composition | Returns a short-lived `Option<&T>` without subscribing; event callbacks use `query!` parameters |
| `View` / `#[view]` | Register a widget kind; nonempty bodies supply painting and empty bodies omit it | Independent hooks provide painting, attachment, gestures, observation, and systems; typed roles declare model projections and resources |
| `#[system]` | Scheduled updates | `model!(T)` captures a registered instance; `res!`, `query!`, and `commands!` declare all other runtime access |
| `on Event { ... }` | Handle gesture and widget business events | `event` borrows the typed payload; `commands!()` defers structural changes; callback parameters provide resource and query access |
| `#[timer]` | Run a callback on a time schedule | `model!`, `entity!`, and `commands!` declare callback access |
| `#[animate]` | Apply a scalar motion to component state | `motion!`, `component!`, `model!`, `entity!`, and `commands!` declare frame access |
| `AudioHandle` | Shared output controls when the `audio` feature is enabled | Host UI and demo controls read one output state and submit to one bounded bus |
| `World` | Low-level entity, component, and resource store | For backend and framework integration; application state and UI callbacks use `#[model]`, `query!`, and `commands!` |

`#[model]` does not replace components: a model has application-level identity, while components attach behavior and model bindings to individual entities. `#[view]` does not replace composition: it declares a widget's behavior and optional paint callback, while `#[compose]` builds its surrounding widget tree. `Signal<T>` remains useful for a small independent value; a model does not need to wrap every signal.

`#[system]`, `#[event]`, `#[timer]`, `#[view]`, and `#[animate]` share callback attribute routing. Conditional compilation applies to every generated item. Function attributes such as `inline` apply to the callback body; documentation applies to its registration module or generated motion component. `cfg_attr` entries are split by that purpose, and malformed or nested entries are rejected.

System, event, timer, and View factories preserve authored `self::` and `super::` paths when generating their registration modules. This includes typed roles, access plans, View generic bounds and hooks, and timer schedule expressions. The body remains in its declaration scope. Generic Views forward type and const arguments explicitly, including types used through associated resource types.

### Required components {#required-components}

Declare the data a component needs on its own widget with `#[component(requires(...))]`. List the direct dependencies once. Each must implement `Component + Default`.

```rust
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;

#[component]
#[derive(Default)]
pub struct Selection(pub u32);

#[component(requires(ScrollConfig, Selection))]
pub struct Playlist;

#[compose(export)]
pub fn playlist() -> Entity {
    ui! { Column (height: 80) [Playlist, Selection(3)] }
}
```

`Playlist` supplies the missing scroll policy, which in turn supplies a [scroll position](scrolling.md#scrollable-widgets). The explicit selection stays at 3 in either order. `ui!` and `UiScope::spawn` install the explicit values on one widget before constructing any missing defaults. Shared requirements are constructed once. An existing target ends that branch, including a cycle.

`UiScope::attach` completes one attachment immediately. Each `commands.insert` completes when that command commits, before the next command. Removing a source leaves its requirements in place. Removing a target leaves it absent until a direct source is mounted again or the target is explicitly inserted.

Use `#[view]` for painting, interaction and systems. A query alone never creates data. Low-level ECS insertion through `World` or a bundle stores only the supplied values.

---

## Compositions and `prop!(T)` inputs {#compositions-and-prop-inputs}

Calling a `#[compose]` function prepares a stack-held composition without executing its body. All arguments remain owned or borrowed by that value until it is executed or dropped. Model validation, resource access, bindings, and widget creation run inside `App::compose`; preparing a composition does not require an active application owner. Composition outputs use concrete Rust types, including generics. Returned references may borrow application data supplied as arguments, but not the construction scope or its resources.

`App::compose` returns the composition's result, including entity IDs and owned values. `Computed` and `Effect` values created in that call belong to the application. Its construction scope does not escape the call; reactive ownership is restored and dirty storage is prepared before the result is returned. Structural World windows are internal to generated bindings and tree updates, not an authoring entry point.

Keep visual styling on the nodes a composition creates. Orbit Console sets its background on its own shell node without changing the caller's parent background.

### Zero-allocation prop forwarding (`Prop<T>` & `prop!(T)`) {#zero-allocation-prop-forwarding-prop-t-prop-t}

`Prop<T>` carries a static value or a shared read-only getter. `Prop::from(value)` stores a value; `Prop::new(move || source.get())` retains a getter without evaluating it. `get()` reads in the caller's reactive scope, so a widget binding subscribes to the original sources. Cloning a dynamic prop shares its getter without allocating or registering another consumer. Each read evaluates the getter; use `Computed` when a result needs caching. Static props add no framework allocation, while each dynamic prop allocates one shared closure during preparation.

Declare composition inputs with `prop!(T)`. Pass an ordinary value for static content or `${expression}` for a getter. Intermediate compositions forward the input directly; the final widget's `${text}` reads the prop in its existing binding. This registers no intermediate effects and does not reconstruct the subtree when a source changes. Static values and `${expression}` results convert to the declared input type through `Into`; String inputs accept `&str` and `String`.

```rust
use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[compose]
fn caption(text: prop!(String)) -> Entity {
    ui! { Text(text: ${text}) }
}

#[compose]
fn header(text: prop!(String)) -> Entity {
    ui! { caption(text) }
}

#[compose]
fn panel(title: model!(Signal<String>)) {
    ui! {
        Column {
            header("Static subtitle")
            header(${title.get()})
        }
    };
}
```

---

## Application resources (`res!`) {#application-resources}

`App::add_resource(value)` immediately installs a resource in the application's existing World storage. Values move into storage without a `Clone` or `Copy` requirement; adding the same type replaces and drops its previous value. Callbacks borrow the current value through `res!(T)` or `res!(mut T)`. Structural changes during a callback continue to use deferred `commands.insert_resource(value)` and `commands.remove_resource::<T>()` after parameter borrows end. Resource installation does not create model observations or a second resource registry.

Within a `#[compose]` Rust body, resource expressions access that composition's existing application storage. Each `with` closure borrows only for its call and returns a value independent of the resource reference.

| Operation | Expression | Result |
| --- | --- | --- |
| Read a required resource | `res!(T).with(read)` | `read` receives `ResourceRef<'_, T>` |
| Read an optional resource | `res!(optional T).with(read)` | `read` receives `Option<ResourceRef<'_, T>>` |
| Mutate a required resource | `res!(mut T).with(write)` | `write` receives `ResourceMut<'_, T>` |
| Install or replace a resource | `res!().insert(value)` | Immediate replacement; the previous value drops |
| Remove a resource | `res!().remove::<T>()` | `Option<T>` |

```rust,ignore
struct PanelConfig {
    gap: i32,
}

#[compose]
fn configured_panel() {
    let gap = res!(PanelConfig).with(|config| config.gap);
    ui! {
        Column (gap: gap) {}
    };
}

app.add_resource(PanelConfig { gap: 8 });
app.compose(root, configured_panel());
```

Only `res!(optional T)` permits an absent resource. Use required roles for dependencies installed by application or composition setup; use optional roles when absence is part of the callback's behavior, such as checking whether a clock is installed or reading a cache before its first update. Dereferencing a resource never creates a default value.

Compute resource-backed arguments before passing them to `ui!`, `format!`, or another macro; the composition attribute does not rewrite another macro's tokens.

---

## Named widget identities (`id`) {#named-widget-identities}

Application creation supplies the named-widget ID registry. Compositions declare `id: ...` without initializing that registry, and existing named entries remain available to later compositions.

The `id` expression runs once when a widget mounts. A string literal or an `&'static str` stays borrowed. Pass an owned `String` for a generated name. Give each mounted instance a unique name.

```rust,ignore
#[compose]
fn session_tile(name: String) -> Entity {
    ui! {
        View (id: name)
    }
}

ui! {
    Column () {
        session_tile (format!("run-{}", 7))
        session_tile (format!("run-{}", 8))
    }
}
```

Use a literal on the target for forward references. A computed name becomes available when its widget mounts and stays fixed for that mount.

`id("source")` and `id(source)` can reference a later named widget in the same static sibling sequence, including references inside an earlier sibling's children or child-composition arguments. The macro reserves that widget's identity before executing the sequence; it initializes components, attaches the widget, and appends children in declaration order. A forward reference supplies an `Entity`, not an already initialized component set. IDs declared inside a conditional branch, loop body, child composition, or Niche are not reserved outside that scope. Names remain unique across the application.

```rust,ignore
ui! {
    View () {
        View () [DropShadow::new(id("source"))]
        View (id: "source", width: 80, height: 40)
    }
}
```

---

## Programmatic builders (`App::compose` closures) {#programmatic-builders}

For construction without the UI DSL, pass a closure to `App::compose`. Its scope accepts components, typed widget builders, and tuples of both. `children` returns the container entity and the closure's result.

```rust,ignore
let (panel, slider) = app.compose(root, |tree| {
    tree.children(panel_style(), |column| {
        column.spawn(Text::build("Level").style(label_style()));
        let source = controls.clone();
        let slider = column.spawn(
            Slider::build(0, 100)
                .bind_property::<prop::SliderValue>(move || source.level())
                .fill_color(ColorToken::Primary)
                .style(slider_style())
                .on_event(Slider::ValueChanged, level_changed::callback(controls.clone())),
        );
        column.spawn((
            Button::build().on_event(Tap::EVENT, reset::callback(controls.clone())),
            Text::label("Reset"),
        ));
        slider
    })
});
```

Typed builders retain their widget type across `bind_property`, `on_event`, and style configuration. Properties use the existing reactive effects and property setters; programmatic updates do not emit widget input notifications. `tree.on_event(entity, key, callback)` installs a callback on an already constructed node and validates its attached source.

---

### Attaching components in a UI scope {#scope-components}

Inside `App::compose`, use `scope.attach(entity, component)` to attach or replace a component on a live widget. Use `scope.detach::<ComponentType>(entity)` to remove it and retrieve its value if present. The scope applies widget invalidation and keeps framework-managed attachments in sync.

### Grouping application setup {#application-setup}

An installer groups registration code behind `&mut Setup<'_>`. Pass the installer to `App::install` after binding its inputs. Use `with_style_sheet` on the application or on the setup context to apply a stylesheet.

```rust,ignore
#[install]
fn setup(app: &mut Setup<'_>) {
    app.add_system(AnimateOpacity::system());
}

app.install(setup);
app.with_style_sheet(sheet);
```

## Systems, queries, and timers (`#[system]`, `#[timer]`, `#[animate]`) {#systems-queries-and-timers}

Systems declare their model, resource, query, and deferred-command roles explicitly through typed parameters:

```rust,ignore
#[system(order = Animation)]
fn advance(
    counter: model!(Counter),
    delta: res!(mirui::ecs::DeltaTimeMs),
) {
    for _ in 0..delta.0 {
        counter.increment();
    }
}

app.add_system(advance::system(counter.clone()));
```

Queries also support point fetches via `rows.get(entity)`:

```rust,ignore
#[system]
fn update_selected(
    selected: res!(SelectedEntity),
    rows: query!(mut Position, optional Velocity),
) {
    if let Some((mut position, velocity)) = rows.get(selected.0) {
        if let Some(velocity) = velocity {
            position.x += velocity.x;
        }
    }
}
```

### Timers (`#[timer]`) {#timers-timer}

`#[timer]` declares one schedule (`after = ms`, `every = ms`, `repeat = (count, ms)`, or `until = (deadline, ms)`) and typed callback roles:

```rust,ignore
#[timer(every = 1_000)]
fn tick(
    counter: model!(Counter),
    timer: entity!(),
    commands: commands!(),
) {
    counter.increment();
    commands.insert(timer, Selected);
}

app.add_timer(tick::timer(counter));
```

### Scalar motion applicators (`#[animate]`) {#scalar-motion-applicators-animate}

`#[animate]` declares how a scalar `Motion` is applied. It generates the named motion component and a system constructor:

```rust,ignore
use mirui::anim::{Motion, Tween};

#[component]
struct Opacity(Fixed);

#[animate(component = AnimateOpacity)]
fn apply_opacity(value: motion!(), opacity: component!(mut Opacity)) {
    opacity.0 = value;
}

app.add_system(AnimateOpacity::system());
```

---

## Custom Views (`#[view]`) {#custom-views}

`#[view]` generates a filtered View from its component attribute and builds model subscriptions from typed parameter roles:

```rust,ignore
#[view(component = CounterTile, priority = 60, invalidation = Visual)]
fn paint_counter(
    counter: model!(component.counter, watch(count)),
    entity: entity!(),
    paint: paint!(),
) {
    let _ = (counter.count, entity, paint.rect());
}

app.with_widget(paint_counter::view());
```

- `model!(component.field, watch(selector, ...))` borrows that component's model during paint and subscribes the view to one or more comma-separated `#[observe]` fields, derived getters, or named revisions so partial redraws (`render_dirty`) invalidate and repaint the entity automatically. Reading a model handle through `component!()` alone does not register dirty-region invalidation.
- Component structs storing `model!(...)` fields use named fields (for example `struct Canvas { state: model!(MyState) }`).
- `invalidation = Layout` promotes watched changes from visual to layout invalidation; `Visual` is the default.
- `phase = AfterChildren` sets `PaintPhase::AfterChildren` (default is `PaintPhase::BeforeChildren`), running the paint hook **after** the entity's children paint and before `Outline` / focus ring overlays. Built-in `Scrollbar`, `Table` pinned headers, and `SplitPane` divider handles use this phase to composite cleanly above child content:

```rust,ignore
#[view(component = CustomBar, phase = AfterChildren, priority = 80)]
fn paint_bar(paint: paint!()) {
    let _ = paint.rect();
}
```

- `attach = initialize::callback()`, `input = (tap::callback(), key::callback())`, and `systems = [...]` declare widget lifecycle and input capabilities.
- A custom widget can also expose a reactive attribute on a component field with `#[property(P)]` where `P: Property`.
- An empty `#[view]` body (such as `TabPages` or `LazyList`) registers attachment, observation, and systems without a paint callback.

### Constrained properties {#constrained-properties}

Write the complete constraint call on the target field. The target name passes the requested value. Other arguments read the effective values of properties on the same component. If `level` is bounded by `cap` and `cap` by `ceiling`, the framework resolves `cap` first. A cycle between fields is a compile error. Initial bindings and each reactive refresh commit together, independent of declaration order.

```rust
#[derive(Default)]
#[component]
struct Gauge {
    #[property]
    cap: u8,
    #[property(constrain = Self::limit(level, cap))]
    level: u8,
}

impl Gauge {
    fn limit(requested: u8, cap: u8) -> u8 {
        requested.min(cap)
    }
}
```

When the binding requests 80 and the cap changes from 100 to 50 and back to 100, the displayed level goes from 80 to 50 and back to 80. A static initial level stays at 50. An explicit write to the target takes precedence until its binding publishes again.

Participating fields must implement `Copy` and `PartialEq`. Keep the function pure and use only field names as arguments. Write expressions in the function body. Use `#[property(layout, constrain = Self::limit(level, cap))]` for a change that affects layout. A custom `Property` owns its writes and cannot serve as a constraint input.

For an exported widget, place `#[native(widget)]` and `#[component]` in either order. The host applies the same constraint to native calls and compiled modules. A widget declared inside a module runs its own constraint function in the module. Its bound fields are sampled together before the component row is updated. Keep these expressions free of side effects.

The widget description comes from the declaration. Declare named inputs with `#[property]`, an explicit property type, or a forwarded `Prop<T>` field. Rust visibility alone grants no input. Use `#[native(skip)]` to omit an input from the module interface. Common layout names are reserved. Set a default style with `#[component(default_style = StylePreset::EXPAND)]`.

In a module, `use meters::Meter as Dial;` selects one export for the constructor, fields and events of `Dial(...)`. The `#[native(widget)]` role provides named construction. Bracket attachments require a component export and a way to construct the value. Run `mircc inspect meters.mrapi` to check the available operations.

---

## Reusable Niches (`ui!(compose Name)`) {#reusable-niches}

`ui!(compose Name { ... })` declares a Niche with tree and slot attachment (`@@slot_name` / `@slot_name { ... }`) but no paint hook. Register its descriptor with `app.with_widget(ui!(compose Name))`:

<MiruiSnippet recipe="compose-niche" label="ui!(compose Name)" file="recipes.rs" height="190px">

<template #exercise>

Click `Toggle` inside the injected `@body` slot—`StatusCard` updates its reactive `title: prop!(String)` while hosting the caller's slot children at `@@body`.

</template>

</MiruiSnippet>
