# Scrolling

Framebuffer transfers use the difference between the current scroll offset and the last successfully painted offset. Nested transfers use the painted source window; a changed clip or incompatible geometry repaints instead. Input handlers do not maintain a separate render delta.

<MiruiSnippet recipe="scroll" label="ScrollOffset" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-scroll{rust}

<template #exercise>

Tap `Top (#1)`, `Middle (#4)`, or `Bottom (#7)` to call `commands.scroll_to` with `ScrollConfig::with_transition`, or drag/wheel inside the list directly.

</template>

</MiruiSnippet>

## Scrolling an existing widget {#scrollable-widgets}

Attach `ScrollConfig` to an ordinary container. Give it a bounded viewport and allow the content to exceed it. Here the second panel is partly visible until you scroll.

```rust
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;

#[compose(export)]
pub fn swatches() -> Entity {
    ui! {
        Column (width: 120, height: 80) [ScrollConfig::default()] {
            View (width: 120, height: 64, shrink: 0.0, bg_color: Color::rgb(94, 210, 181))
            View (width: 120, height: 64, shrink: 0.0, bg_color: Color::rgb(129, 173, 249))
        }
    }
}
```

`ScrollConfig` [requires](composition.md#required-components) a `ScrollOffset` on the same widget. The offset clips painting and hit testing to the viewport and enables scrolling. An explicit offset in either order sets the initial position. The `scroll_offset:` property writes an existing position. Use `clip_children: true` alone for a fixed clip without scrolling.

`ScrollConfig::default()` enables vertical scrolling with elastic edges. The `Scroll` container supplies a nonelastic policy when you omit one. Removing the policy leaves the offset active. Removing the offset stops motion and cancels pending positioning. Mount the policy again to restore a missing offset.

<ArchFlow kind="scroll-inertia" />

## Inspecting pending drawing

`app.dirty_regions()?` borrows the pending redraw rectangles and scroll transfers in logical pixels. `affected_regions()` includes both kinds of coverage; `app.dirty_region()?` returns their bounding rectangle. Queries prepare reactive state and layout without advancing animation or consuming pending drawing. Changes made after a query are included when `render_dirty()` prepares its plan again.

```rust
use mirui::prelude::*;

let mut app = App::headless(240, 120);

app.spawn_root().id();
let coverage = app.dirty_region()?;
let pending = app.dirty_regions()?;
assert_eq!(coverage, pending.bounding_rect());
app.render_dirty()?;
# Ok::<(), mirui::render::RenderError>(())
```

The query is not a frozen rendering command or a promise of exact surface flush rectangles. Render hooks, subsequent changes and backend capabilities can change the final plan. Successful drawing acknowledges prepared damage; preparation or drawing failures retain pending work. First frames, resized surfaces and transient backbuffers require full coverage.

An independently held Model can still change while a query result is borrowed. That result remains a snapshot; query again to inspect the new state, or call `render_dirty()` to draw it.

Redraw rectangles are normalized into non-overlapping areas. Intersecting regions retain their gaps when the prepared region capacity permits; excess fragmentation is conservatively merged. Scroll-transfer areas remain ordered and may overlap redraw areas.

Unfilled borders retain their untouched center in the painted baseline. Transparent layout containers do not add their whole layout rectangle to damage; their children are measured independently. Scroll movement that cannot transfer framebuffer pixels contributes the children's old and new coverage, including movement inside rounded clipping. Custom drawing without a known coverage measurement retains conservative bounds.

Hidden or deleted subtrees contribute their last painted coverage before removal from the layout tree. Pending scroll transfers map those regions before erasure; successful drawing clears hidden baselines.

## Input and viewport

Scrolling does not snap to cell boundaries. Pointer and wheel input share elastic resistance and released motion; continued input controls the content without a concurrent rebound. Pointer-release inertia follows recent content movement and expires after the pointer stops. Within scroll bounds, wheel and trackpad input quantizes deltas onto the display's physical pixel grid with a subpixel residual accumulator, preserving smooth slow-scrolling while keeping framebuffer scroll-blit reuse active across fractional HiDPI and Retina trackpads. Scroll offsets invalidate painting and hit geometry, while cell reassignment or size changes still update layout. Framebuffer reuse supports untransformed rectangular viewports—including the straight middle band of `FollowContour` rounded displays and Age-1 previous-framebuffer copies via `PixelTransport::transfer_slice` on double-buffered scanout—while curved corner bands and incompatible geometry repaint automatically.

Elastic scrolling applies only on axes where the content exceeds the viewport. When a resize makes the content fit, that axis returns to zero. A nested list can still scroll and rebound independently.

`InputEvent::Wheel` and the typed `Wheel` payload use logical pixels for `dx`, `dy`, `x`, and `y`. Positive `dx` increases the horizontal scroll offset; positive `dy` decreases the vertical offset. Backends normalize displacement before converting it to fixed point. Custom surfaces and simulated wheel input must provide pixel displacement, not wheel ticks. `Rotary.delta` remains an encoder step count.

Web pixel deltas follow the canvas's current CSS-to-logical scale; line deltas use 20 logical pixels per line, and page deltas use the surface's logical width and height. WGPU pixel deltas are divided by the window scale factor once. SDL precise wheel values and integer wheel ticks from Linux/NuttX use the same 20-pixel step. No additional in-bounds momentum is applied to wheel input. Linux's integer wheel adapter does not consume high-resolution evdev wheel events.

For SDL runtime requirements and macOS trackpad setup, see the [desktop setup](quickstart.md#desktop-sdl).

### Keyboard scrolling (`ScrollConfig.keyboard`) {#keyboard-scrolling}

`ScrollConfig.keyboard` defaults to `true` on `ScrollConfig::default()` and enables built-in keyboard scrolling (`ArrowUp` / `ArrowDown` / `ArrowLeft` / `ArrowRight`, `PageUp` / `PageDown`, `Home` / `End`) whenever the scroll container holds keyboard focus. Because a plain `Scroll` container is not focusable by default, attach `[Focusable]` to the scroll container and install `KeyboardFocusPlugin` (see [Events and callbacks](events.md#keyboard-focus-and-keymaps))—or focus the node programmatically via `app.focus(entity)`—so keyboard navigation can land on it:

```rust,ignore
use mirui::prelude::*;

ui! {
    Scroll (height: 200) [Focusable, Scrollbar::vertical()] {
        // Scrollable children...
    }
};
```

Widgets that own their own keyboard navigation (such as `CodeEditor`) set `ScrollConfig { keyboard: false, .. }` so arrow and page keys move cursors instead of scrolling directly.

## Scrollbars (`Scrollbar`) {#scrollbars}

Attach `Scrollbar` to any scrollable widget (`Scroll`, `LazyList`, `Table`, `CodeEditor`, or any container with `ScrollConfig` + `ScrollOffset`) using `Scrollbar::vertical()`, `Scrollbar::horizontal()`, `Scrollbar::both()`, or `Scrollbar::new(ScrollbarAxes)`:

```rust,ignore
use mirui::prelude::*;

ui! {
    Scroll (height: 240) [
        Scrollbar::vertical()
            .with_placement(ScrollbarPlacement::Reserve)
            .with_visibility(ScrollbarVisibility::Auto)
    ] {
        // Scrollable children...
    }
};
```

- **Placement (`ScrollbarPlacement`)**:
  - `Reserve` *(default)* — reserves a stable layout gutter flush inside `padding_rect`, shrinking `content_rect`, `child_clip`, and `ScrollBounds` so children never overlap the track or thumb (ideal for desktop and TUI layouts).
  - `Overlay` — floats the scrollbar over children inside `padding_rect` without shifting layout.
- **Visibility (`ScrollbarVisibility`)**:
  - `Auto` *(default)* — hides track/thumb visuals when `max_scroll <= 0` while keeping the `Reserve` gutter stable so content never oscillates or reflows.
  - `Always` — always paints the track and thumb when the track has non-zero extent.
  - `Hidden` — suppresses both gutter reservation and painting (bindable reactively).
- **Interaction & painting**: `Scrollbar` paints in `PaintPhase::AfterChildren`, supports thumb dragging, track click-to-jump, and hover highlighting, and derives default thickness and minimum thumb size from inherited `line_height` and `DisplayInfo::effective_pixel_aspect()` (override with `.with_thickness(...)`, `.with_min_thumb(...)`, `.with_track_color(...)`, `.with_thumb_color(...)`, `.with_active_thumb_color(...)`).
- **Custom rendering**: call `.custom_paint()` to suppress the built-in painter while retaining layout gutter reservation, hit-testing, and thumb drag logic, then render custom visuals in a `#[view(component = MyBar, phase = AfterChildren)]` using `Scrollbar::geometry(...)` and `ScrollbarState`.

## Observing content movement

Use `commands.scroll_into(row)` to reveal an existing widget with the smallest movement of its scrollable ancestors. An already visible target leaves its position and active motion unchanged. `commands.scroll_to(container, row)` instead aligns that descendant with the container's leading edge; `commands.scroll_to(container, ScrollOffset { x, y })` sets a content position. Positions clamp to the content bounds and respect the configured axes. Requests run after layout, so they also account for changes made in the same callback.

```rust,ignore
#[event]
fn show_selected(row: Entity, commands: commands!()) {
    commands.scroll_into(row);
}
```

The latest request for each container replaces its pending request. Hidden, retired or reparented targets are skipped. User scrolling takes over pending requests. Showing a retained page leaves its scroll position unchanged. Creating a scroll container installs its scrolling behavior. Explicit callback budgets use `CommandCapacity::scroll_into(count)` and `scroll_to(count)`.

Fixed-extent `LazyList` targets also accept a data index or stable `ModelItemId`, without requiring a realized cell:

```rust,ignore
commands.scroll_into((list, 50_000_u32));
commands.scroll_into((list, selected_id));
commands.scroll_to(list, selected_id);
commands.scroll_to(list, 50_000_u32);
```

An index into a collection resolves to its current member when the deferred command commits. Reordering preserves that target; removal, source replacement or creation-callback replacement invalidates the request. Generated lists retain the index while the source remains generated and the index remains valid. The existing row pool realizes only the required cells. Ordinary containers do not interpret an integer as a child index; pixel positions use `ScrollOffset` explicitly.

### Programmatic motion

Configure animation on the existing container capability:

```rust
use mirui::anim::{SNAPPY, TweenConfig, ease};
use mirui::input::event::scroll::ScrollConfig;

let spring = ScrollConfig::default().with_transition(SNAPPY);
let tween = ScrollConfig::default().with_transition(TweenConfig::new(160, &ease::OUT_QUAD));
```

The default `transition: None` applies commands immediately. The setting affects `scroll_into` and `scroll_to`; direct position properties remain explicit assignments, and pointer/wheel inertia and elasticity retain their input physics. Both variants use the shared `Motion`, animation slot and frame delta. Repeated destinations preserve progress; spring redirection retains velocity, while tween redirection follows its configured duration from the displayed position.

Nested reveal requests plan against inner containers' destination offsets without changing their displayed offsets. Painting and hit testing use the current offsets. Moving into view does not end an animation early; its chosen leading or trailing alignment remains stable until completion. Layout changes update the destination, and changed bounds constrain displayed positions before painting. Hidden, retired or rebound targets cancel active motion. User input and different explicit position assignments take over the affected motion.

Animated containers prepare reusable per-container motion storage. Containers with no transition do not create that motion storage. Pending requests and active motion retain source identities only until completion or cancellation; completed requests do not continuously track selection. Position-only updates reuse layout and text preparation, and idle retained state does not force preparation. Dirty-region queries do not advance animation. `ScrollStarted`, `ScrollChanged` and `ScrollEnded` cover the complete motion through the existing operation boundary.

For programmatic movement, use the existing typed property command: `commands.set::<mirui::ui::property::prop::ScrollOffset>(node, ScrollOffset { x, y })`. It updates an existing scroll component and invalidates painting without requesting layout. Equal offsets leave the component unchanged and preserve active motion. Changed positions take over that node's active motion. Values retain both axes, fractional precision and elastic positions; this assignment does not clamp to bounds. In compositions, `scroll_offset: ${position}` uses the same property and accepts inputs forwarded through `prop!(ScrollOffset)`.

### Scroll notifications

Use `on ScrollChanged` to observe actual offsets and `on ScrollStarted` / `on ScrollEnded` to observe motion segments. These notifications include programmatic writes and retain fractional and elastic positions. `ScrollEnded` follows inertia and rebound, not the pointer release. All three support inline bodies, closures, and `#[event]` callbacks on nodes with `ScrollOffset`; see [scroll notifications](widget-events.md#scroll-notifications).

Read `query!(ScrollBounds)` for the viewport, content extent, and maximum offsets from the last successful layout. Configuration changes appear after layout succeeds; reading this component does not perform layout.

## Virtualized cells

`LazyList` creates cells after its first nonempty layout and retains them across scrolling. Supply `items`, the cell extent, and one `on CreateCell` callback returning a new cell root. `items` accepts a row count (`u32`) or a registered ModelList/ModelMap instance through automatic `Into` conversion. A count generates indexed rows without creating Models. The list owns pool sizing, positions, and recycling; authors do not prebuild slots or maintain a pool.

Visible rows intersect the viewport with positive area, including partial rows at either edge. `visible_start` is the first intersecting data index, not the start of the retained buffer. Spare slots hold up to two extra rows on either side without displacing visible rows or filling past the data range. Elastic offsets remain unchanged; empty viewports and offsets entirely outside the data hide retained rows. The total content extent must fit layout coordinates.

Cells already bound inside the retained range keep their entities when the viewport changes. Missing indices use free cells; unused cells remain hidden for reuse. `item_extent` specifies height for a vertical list and width for a horizontal list, selected by `ScrollConfig.direction`. The list derives the virtual content extent from its count and cell extent.

`CreateCell` runs only when a new physical cell is needed. Its `item` is a library-owned `ListItem` Model whose observed `index()` changes when that cell is reused. Property bindings read the current index and update through the normal reactive and dirty mechanisms. Input callbacks also read the index when invoked, rather than capturing a construction-time integer.

```rust,ignore
use mirui::ui::widgets::lazy_list::CreateCell;

#[event]
fn create_row(event: event!(CreateCell)) -> Entity {
    const LABELS: [&str; 4] = ["ALPHA", "BETA", "GAMMA", "DELTA"];
    let item = event.item.clone();
    ui! {
        Text(text: ${ LABELS[item.index() as usize % LABELS.len()] })
    }
}

#[compose]
fn rows_panel() {
    ui! {
        LazyList (height: 240, items: 100_u32, item_extent: Fixed::from_int(24))
        on CreateCell(create_row::callback())
    };
}
```

Blocks, typed inline callbacks, named callback factories, and `tree.on_event` use the same construction route. `entity!()` identifies the list. Cell attachment sees the list as its parent. The callback returns exactly one new root; existing roots and construction of multiple roots are rejected. Invalid construction, unwinding, and failed deferred command submission dispose the newly created subtree. Replacing the callback retires the old pool and constructs cells with the new callback. The request does not bubble, add input feedback, or consume business notification records; App listeners and `commands.emit` cannot produce it.

Construction callbacks use Model and value captures, event/entity roles, and deferred commands. They cannot retain `query!` or parameter `res!` borrows while creating nodes. Short resource operations use the same `res!(T).with(...)` expressions as composition, so the borrow ends before construction continues. Ordinary input and notification callbacks retain their typed query/resource capabilities.

Complex cells can call a `#[compose]` function with `item: model!(ListItem)` and a separate business Model. Pass the collection directly: `LazyList(items: todo.items(), item_extent: 40)`. The list subscribes to membership changes; `item.id()` supplies the current stable member identity, and `collection.get_by_id(id)` reads that member. Maps follow key order. Read the current ID inside properties and callbacks instead of capturing a member once during cell creation. Generated lists can bind a changing count with `items: ${data.count()}`.

Ancestor property updates precede retained-cell effects. Inactive or mismatched cells stop evaluating properties and accepting input until rebound. Index and ID update together. Rebinding cancels old pointer capture, focus, and pending input without cancelling an ancestor list's scroll drag. Appending unrelated members and editing member fields preserve a cell's current press. Persistent selection and editing state belong in the business Model, keyed by data identity rather than the recycled Entity.

Changing the source instance or switching between generated and collection-backed rows retires the old pool. Replace any creation callback that captured the old source as well; ordinary Rust captures are not rewritten. Collection sources must belong to the same App. A retired source cannot supply rows. Source conversion, subscription, callback replacement, and pool construction are cold operations; repeated cell rebinding reuses prepared storage.

First layout and resize settle cell creation, positions, and reactive properties before drawing and hit testing. List and cell snapshots retain their capacity; warmed scrolling, including hiding and restoring cells, adds no framework heap allocations. Callback installation, Model registration, and pool growth allocate during construction. User-owned formatted strings have separate allocation costs. Removing a list releases its cells, Model registrations, and owned effects.
