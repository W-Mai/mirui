# Widget initialization, input, and notifications

For callback syntax, custom event payloads, routing, and capacity configuration, see [Events and callbacks](events.md).

<ArchFlow kind="widget-lifecycle" />

<MiruiSnippet recipe="vector" label="#[view]" file="recipes.rs" height="240px">

<<< @/examples/first-app/src/recipes.rs#recipe-vector{rust}

<template #exercise>

Tap any `VectorGlyph` tile to mutate its component in an `on Tap` handler and re-stroke the static vector path.

</template>

</MiruiSnippet>

## Text documents

`mirui::ui::widgets::TextDocument` stores UTF-8 content independently of an editor's selection, composition, and appearance. It can be registered with `app.add_model(document).finish()` or nested using `model!(owned TextDocument)`. Its default byte capacity is 32; `set_capacity` prepares larger buffers explicitly. Capacity changes are observable independently of the content revision.

`TextEditing::default()` owns a local inline document; `TextEditing::new(document.clone())` binds a registered document without copying its content. Each component retains its own `TextSelection`. `read` borrows content for a callback, and `set_selection` validates both UTF-8 byte endpoints atomically. Selection reads resolve external edits by clamping to the document's end and preceding UTF-8 boundaries; they do not transform positions using edit history. Register `text_editing::view()` to observe shared content and capacity changes through normal layout invalidation. This descriptor does not paint.

Use `with_capacity` and `with_text` to prepare a component before insertion. For a shared source, these constructors modify the bound document, while selection changes remain local. Registered document bindings retain their App ownership and lifetime rules; they do not fall back to an empty local document when the source expires.

The `TextEditing` View installs focus and hit-testing components and handles committed fragments, deletion, navigation, Shift selection, and Return independently of appearance. Its `Changed`, `SelectionChanged`, and `Submitted` notifications use the existing event callbacks. External selection corrections are retained at input and pre-render boundaries. Input rejects unavailable document bindings; shared edits release component borrows before Model effects and validate the source and revision before updating selection.

```rust,ignore
let document = app.add_model(TextDocument::new()).finish();
document.set_capacity(256)?;
document.set_text("Search")?;
document.replace(0..6, "Find")?;
document.read(|text| assert_eq!(text, "Find"));
```

`replace` uses UTF-8 byte ranges and rejects invalid boundaries, reversed ranges, and insufficient capacity before changing content. Successful content changes advance the observable `revision`; identical replacements and failures do not. `read` borrows text only during its callback and does not copy it; subscribe to `revision` when observing content changes. Documents accept multiline text; single-line restrictions belong to the editor. Prepared replacements do not allocate.

## Input delivery

Native and simulated input use the same delivery order. Recognized gestures, their deferred commands, business notifications, and reactive updates complete before the next raw input is handled. A Tap followed by a Key in one input batch therefore delivers Tap first. Callback changes that hide, remove, or rebind a node affect subsequent inputs. Systems and painting retain their frame schedule.

Spatial input refreshes stale layout or transformed hit geometry before dispatch. Unchanged geometry is reused; pending paint damage remains for the frame renderer. A layout failure skips spatial dispatch and cancels active input instead of hitting stale coordinates.

`Key` carries `code`, `pressed`, `modifiers: Option<KeyModifiers>`, and `repeat: Option<bool>`. Modifiers expose `shift`, `control`, `alt`, and `meta`. `Some(false)` identifies a non-repeated key event; `None` means the platform did not provide that information. SDL and Web supply both snapshots; WGPU modifiers remain unknown until a native modifier update and are cleared on focus loss or suspension. Linux uses the keyboard device state and native repeat flag. NuttX keyboard records do not provide modifiers or repeat metadata. Terminal (`CrosstermSurface`) negotiates Kitty Keyboard Protocol when available, reports `modifiers` and `repeat`, emits dual-track `Key` + zero-alloc `TextCommitted` for printable ASCII, and atomically coalesces non-ASCII IME bursts and combining clusters into one `TextCommitted`. Simulated input supplies the fields explicitly.

## Text editing

`TextCommitted` delivers one complete UTF-8 fragment through the focused node, its ancestors, and App fallback. Read it with `event.text()`. Inline `on TextCommitted`, closures, and `#[event]` callbacks share this route. Returning `false` lets the TextEditing handler apply the fragment; consuming it prevents default editing.

Construct simulated or custom input with `TextCommitted::new("你好").into()` or move an existing `String` into `TextCommitted::new(text)`. Static strings are borrowed and owned strings are moved. Callback execution and deferred editing borrow the event until the current invocation completes; retaining business data requires its own storage. Cloning owned event text copies it. Platform text conversion and input-queue growth are separate from prepared callback and editing storage.

SDL preserves each native text event as one fragment; WGPU preserves each text or IME commit fragment rather than splitting it into characters. Native fragments are not guaranteed to be entire composition sessions or grapheme clusters. The Web keyboard source leaves composing key events to the input method, including Enter, deletion, and navigation keys; it neither cancels their browser default nor dispatches them to editors or shortcuts. Composition lifecycle and candidate-window handling are not supplied by that keyboard source.

TextInput stores appearance only. Its attachment installs TextEditing when no capability was supplied on the node. The UI installs both Views automatically. TextEditing owns the document binding, directed selection, focus display state, and cursor animation. TextInput draws from those components and the prepared layout without copying the text.

Read content with `TextEditing::read`, and positions with `selection()` and `cursor()`. All lengths and positions are UTF-8 byte offsets. `set_selection(TextSelection { anchor, cursor })` validates both endpoints atomically and preserves reversed selections. The default is 32 inline bytes. `TextInput(capacity: 256)`, `TextInput::build().capacity(256)?`, and `TextEditing::default().with_capacity(256)?` prepare larger buffers before input. An explicit TextEditing attachment replaces the constructor's default capability.

To change content from application logic, bind a TextDocument and use its methods. Changes publish to all bound editors; selections remain independent. Input notifications describe accepted user actions, not programmatic document changes.

```rust,ignore
#[compose]
fn search(document: model!(TextDocument)) {
    ui! {
        TextInput(width: 240, height: 36) [
            TextEditing::new(document),
            Placeholder::new("Search"),
        ] on TextEditing::Submitted {
            // Handle the accepted Return press.
        }
    };
}

let document = app.add_model(TextDocument::new()).finish();
document.set_capacity(256)?;
document.set_text("Hello Mirui")?;
app.compose(root, search(document.clone()));
document.replace(6..11, "world")?;
```

Committed text replaces the current selection as one operation. An accepted fragment produces at most one `TextEditing::Changed { len: u32 }`; invalid or oversized fragments are rejected in full with a warning. Backspace and Delete remove a nonempty selection first; otherwise they remove one Unicode scalar. Left and Right collapse a selection to its beginning or end, and otherwise move by one scalar, not a full grapheme cluster. `Changed` reports content accepted by input handlers, not caret-only changes. Calling component methods directly updates component state without synthesizing input notifications.

Shift+Left, Shift+Right, Shift+Home, and Shift+End extend the selection while retaining its anchor. Without Shift metadata, navigation moves or collapses the selection normally. Movement at an unchanged boundary does not dirty the input or notify.

Tapping an editor moves the caret to the nearest prepared visual position and collapses its selection. Hit testing shares the text's horizontal scrolling and ancestor transforms. Missing or outdated text layouts leave the selection unchanged; pointer handling does not perform text layout. A changed caret emits `SelectionChanged`, not `Changed`.

TextInput paints the focused selection behind the text using its focus border color. Selection geometry uses the prepared visual runs and shares the text's scrolling, transforms, and clipping; placeholder text is not selected.

`TextEditing::SelectionChanged { anchor: u32, cursor: u32 }` reports the resulting directed UTF-8 byte offsets when an input handler changes the selection. An edit that changes both content and selection reports `Changed` first. Replacing selected text with identical text can collapse the selection without reporting a content change. Rejected and unchanged operations do not notify.

`TextEditing::Submitted` reports a Return press accepted by the default key handler, including repeated presses. It does not insert a newline, clear content, move the selection, or change focus. An authored key handler can consume Return before the default handler. Both notifications support inline bodies, closures, typed callbacks, and widget builders. Notifications without listeners are skipped; queue failure does not roll back an edit or replay it later.

### Custom editor examples

See [Composing text editors](text-editing.md) for a complete custom Component, attachment callback, nested document Model, and View registration example.

<MiruiSnippet recipe="editor-shared" label="SearchEditor & TextDocument" file="recipes.rs" height="220px">

<template #exercise>

Type into either input box or click `Set 'SPI'` to see `SearchEditor` and `TextInput` share one `TextDocument` with independent carets.

</template>

</MiruiSnippet>

Gallery's `editor_lab` contains SearchEditor, CommandEditor, and SharedEditor. Each is a Component with a nonpainting View whose attach callback inserts TextEditing on the same node and reuses TextInput for appearance. Search observes document revisions to filter a fixed catalog; commands handle `TextEditing::Submitted`; two shared editors bind one owned TextDocument with independent selections. The source is split into [components](../../src/gallery/demos/editor_lab/editors.rs), [Models](../../src/gallery/demos/editor_lab/model.rs), and [composition](../../src/gallery/demos/editor_lab/composition.rs).

## Pointer identity

Raw `InputEvent` pointer records carry `kind: PointerKind` (`Mouse`, `Touch`, `Pen`, or `Unknown`) and `id`. Gesture and scroll capture match both fields; movement or release from another pointer cannot end that capture. Backends report the device category rather than inferring it from the slot number. Simulated cursor actions use `Mouse`; simulated pinch and rotation contacts use `Touch`.

`PointerEnter` and `PointerLeave` report surface boundaries without inventing coordinates. Entering waits for a position-bearing input before hit testing. Leaving clears hover and cursor feedback without releasing an active drag; captured movement still uses its actual coordinates. Touch does not produce hover feedback, and pen hover requires an explicit enter or non-contact movement.

Web and WGPU map active native pointers to stable slots: mouse uses 0, with up to 16 other pointers occupying separate slots. A full map ignores new contacts without replacing active ones. Touch slots retire on release or cancellation; Web hovering pointers retain their slots until leaving without an active press. Host focus/visibility loss clears the mapping. Web lost pointer capture cancels an active press; a capture-loss event following normal release does not cancel it again. Pointer slot numbers are not persistent device identifiers.

## Node hover

`HoverChanged { hovered, x, y }` reports whether a mouse or hovering pen's hit path includes the node. It supports inline bodies, closures, and `#[event]` callbacks:

```rust,ignore
#[event]
fn hovered(event: event!(HoverChanged), state: model!(CardState)) {
    state.set_hovered(event.hovered);
}

Column() {
    Button("Open") on Tap { open(); }
} on HoverChanged(hovered::callback(state))
```

Subscribing does not make an otherwise non-interactive node hit-testable or add visual feedback. Containers observe their existing interactive descendants. Touch and unknown pointer sources do not hover. Multiple hovering pointers share membership; a node leaves only when none remain. Pressing does not clear hover, and leaving the surface does not end drag capture.

Leaves are delivered from child to parent, followed by entries from parent to child. Shared ancestors do not toggle when moving between children. Coordinates are logical surface coordinates, not local node coordinates. Hidden, disabled, removed, and rebound nodes lose eligibility; published layout changes update stationary hover. Registering a listener does not replay prior transitions. Notifications share `EventCapacity`; failed enqueue attempts are logged and discarded without retry.

## Press lifecycle

`Pressed { pointer_id, x, y }` starts a single-pointer press. `Released` carries the same fields for a normal release, including releases outside the original bounds; it does not imply `Tap`. `PressCancelled` adds `reason: PressCancelReason`: `Scroll`, `Gesture`, `Platform`, `Suspended`, or `Unavailable`.

```rust,ignore
Button("Open")
    on Pressed { state.set_pressed(true); }
    on Released { state.set_pressed(false); }
    on PressCancelled { state.set_pressed(false); }
```

All three notifications also accept closures and `#[event]` callbacks. They do not consume input, add hit targets, or enable visual feedback. Coordinates are logical surface coordinates; `pointer_id` is a backend contact slot, not a persistent device identifier. Capture internally distinguishes pointer kinds as well as slots.

The hit node and its listening ancestors are captured at the initial down and notified from child to parent. Moving, leaving the surface, reparenting, or adding a listener does not redirect that path. Long press retains capture. Scroll takeover, drag or multi-pointer recognition, platform cancellation, suspension, and target invalidation cancel it instead of releasing it. Removed or rebound receivers do not receive notifications for their old identities. Each press has at most one termination; a full notification queue discards delivery without retrying or changing recognition.

## Scroll geometry

Adding a `ScrollOffset` or a `LazyList` through `ui!` or a typed builder prepares drag and motion state in that App. Default systems are installed automatically by `App::new` / `App::builder` (or manually via `app.enable_default_systems()` after `.without_default_systems()`) and enable inertia once the first scrolling view is installed. The order of those two steps is flexible. The state and systems stay with the App when a list is hidden or removed.

For a container built with raw ECS insertion, register `app.with_widget(mirui::input::event::scroll::view())` explicitly. Replacing this view's systems replaces its programmatic scrolling system. It leaves input state and default inertia intact.

`mirui::input::event::scroll::ScrollBounds` is a layout-produced component with `viewport_width`, `viewport_height`, `content_width`, `content_height`, `max_x`, and `max_y`. Read it through `query!(ScrollBounds)` in events, systems, or views. It is absent before the first successful layout; configuration edits take effect in this snapshot after layout succeeds. A failed layout leaves the previous value available.

```rust,ignore
#[event]
fn inspect_scroll(node: entity!(), bounds: query!(ScrollBounds), state: model!(ScrollReadout)) {
    if let Some(bounds) = bounds.get(node) {
        state.set_max_offset(bounds.max_y);
    }
}
```

Configure scrollable content through `ScrollConfig`, not `ScrollBounds`. Retained descendants, clipping, and explicit extents determine the range; LazyList uses the entire logical item extent rather than the visible cell pool. A successful layout removes published bounds for nodes no longer in its tree or without `ScrollOffset`.

## Scroll notifications

`ScrollStarted { offset }` marks the first actual displacement. `ScrollChanged { old, new }` reports content offsets, including fractional and elastic positions. `ScrollEnded { offset, reason }` follows completion of input, inertia, and rebound; `reason` is `ScrollEndReason::Settled` or `Cancelled`. Releasing a pointer does not end a segment while its content still moves.

```rust,ignore
#[event]
fn track_scroll(change: event!(ScrollChanged), readout: model!(ScrollReadout)) {
    readout.set_position(change.new.y);
}

#[compose]
fn panel(readout: model!(ScrollReadout)) {
    ui! {
        Column(height: 240, clip_children: true) [
            ScrollOffset::default(), ScrollConfig::default(),
        ] on ScrollChanged(track_scroll::callback(readout)) {
            Text("Content", height: 480)
        }
    };
}
```

Inline bodies and closures use the same notifications. Nodes must have `ScrollOffset`; subscriptions do not add hit targets, input consumption, or visual feedback. Wheel, pointer, rotary, and programmatic writes share observation after callback completion. A discrete write without an active motion produces `Started`, `Changed`, then `Ended`; writes restored to their original offset within the same callback produce no notification.

Switching scroll targets or cancelling input ends the old segment with `Cancelled`. Removed, hidden, detached, or rebound sources discard their old observation. New listeners do not replay earlier movement, and a full notification budget drops delivery without retrying or rolling back the scroll position.

## Node focus

Attach `PointerFocus::Preserve` to an editing toolbar or on-screen keyboard to keep keyboard focus while its buttons receive pointer input. The closest explicit policy on the hit node or its ancestors applies; `PointerFocus::Automatic` overrides a preserving ancestor. Without a policy, pointer activation focuses the closest focusable node or clears focus. Preservation does not restore hidden, removed, or otherwise cleared targets, and does not change keyboard or programmatic focus changes.

```rust,ignore
Row() [PointerFocus::Preserve] {
    Button() [Text::label("Replace")] on Tap(replace_document::callback(document.clone()))
}
```

`FocusChanged { focused, related }` is a direct node notification. `related` identifies the other node in the transition and may no longer exist when read. Subscribe with an inline body, closure, or `#[event]` callback:

```rust,ignore
#[event]
fn focus_changed(event: event!(FocusChanged), state: model!(EditorState)) {
    state.set_active(event.focused);
}

TextInput() on FocusChanged(focus_changed::callback(state))
```

`FocusState.focused` remains the focus resource. Writes within one callback publish the final value; separate Event, System, and Timer callbacks preserve separate transitions. The previous node loses focus before the new node gains it. Tap selects focus and delivers its notifications before authored Tap handlers. Changes made by focus listeners are queued, not delivered recursively. Hidden, disabled, removed, or rebound targets lose eligibility; notifications for destroyed or retired identities are discarded. Registering a listener does not replay existing focus or add pointer feedback. Host focus remains independent.

Focus notifications share `EventCapacity` storage and its flush limit. Failed enqueue attempts are logged and discarded without rolling back focus or retrying the notification.

Install `KeyboardFocusPlugin` (`.with_arrows(ArrowFocus::{Fallback, AltOnly, Off})`, `.with_escape_blur(bool)`) to drive `Tab` / `Shift+Tab` cycling, 2D spatial arrow movement, and optional `Escape` blur across `[Focusable]` nodes. Because `KeyboardFocusPlugin` attaches to the App `InputFallback` `Key` channel, focused widgets always handle keys first; see [Keyboard focus and scoped keymaps](events.md#keyboard-focus-and-keymaps).

## Surface changes

Register `ViewportChanged` and `SafeAreaChanged` through `App::on_event`. Both carry `old` and `new` values. `ViewportChanged` includes changes to physical size or scale even when logical dimensions stay the same; safe-area insets are in logical pixels.

```rust,ignore
app.on_event(ViewportChanged::EVENT, resized::callback());
```

Surface resources are updated before these callbacks and before subsequent input dispatch. Node layout may still be pending; use `SizeChanged` to observe a node's resolved size. Initial state and unchanged values do not emit notifications, and later subscribers receive no replay. App payload storage is prepared when listeners are installed, independently of the business notification budget.

## Host state

`HostFocusChanged { focused }` and `HostVisibilityChanged { visible }` are App notifications. The first platform report establishes the state; repeated values are ignored and later listeners receive no replay. Platforms without a report leave that state unknown.

SDL reports window focus and shown/minimized state. WGPU reports window focus and occlusion. Web reports canvas focus while its document is focused, and document visibility; it does not infer CSS visibility or overlapping elements.

Losing host focus or visibility cancels active input before delivering the notification. Widget focus is retained. Neither notification suspends or resumes the App; `AutoSuspendPlugin` responds only to explicit platform suspend/resume requests.

## Initialization

Use `attach = initialize::callback()` for initialization during widget assembly. The callback uses `#[event]` with the same entity, query, resource, Model, and command roles as other callbacks. It does not require an event payload.

```rust,ignore
#[event]
fn initialize(node: entity!(), commands: commands!()) {
    commands.insert(node, TouchAction::PanY);
}

#[view(component = Slider, attach = initialize::callback())]
fn slider_behavior() {}
```

Static components, parent links, and IDs are installed before initialization runs. Callback borrows end and deferred commands commit before the next attachment executes. Reactive properties, authored event bindings, and children follow their normal assembly order. Initialization does not bubble, add pointer feedback, or consume business notification storage.

Each registered View prepares its initializer on the first matching entity and reuses it for later instances in that App. Initialization runs once per component attachment: ordinary field writes retain the attachment, while component replacement or removal followed by insertion creates a new one. Components installed by an initializer receive their own registered initialization regardless of View registration order. Newly registered Views also initialize existing assembled widgets at the next input or render boundary.

UI delivery prepares pending attachments before freezing each input or notification route. A callback can install a component for the next event without adding its input hooks to the event already being delivered. Initialization also runs at render preparation when no input is pending.

Configure event capacity before constructing widgets. Preparation failure logs a warning and disables that initializer; execution failure leaves the instance unavailable for View input without rolling back completed mutations or retrying automatically. Repeated structural feedback is bounded and logged. Niche declarations retain their composition lifecycle and slot construction.

## Input

Declare a widget's default input behavior with `#[view(input = ...)]`. Each handler uses the existing `#[event]` parameters; `entity!()` identifies the current widget and the gesture payload retains the original hit target.

```rust,ignore
#[event]
fn toggle(
    node: entity!(),
    _tap: event!(Tap),
    boxes: query!(Checkbox),
    commands: commands!(),
) -> bool {
    let Some(checkbox) = boxes.get(node) else {
        return false;
    };
    let now = !checkbox.checked;
    commands.set::<mirui::ui::property::prop::CheckboxChecked>(node, now);
    commands.emit(node, mirui::ui::widgets::checkbox::Toggled { now });
    true
}

#[view(component = Checkbox, input = toggle::callback())]
fn checkbox_input() {}
```

Register this descriptor through `App::with_widget`. A custom descriptor for an existing component replaces its default input implementation only when the default descriptor is not also registered. An empty body supplies no painting. Input and painting can belong to the same descriptor—add `phase = AfterChildren` (`PaintPhase::AfterChildren`) when a widget paints post-children overlays such as `Scrollbar`, `Table` pinned headers, or `SplitPane` handles (see [Custom Views](composition.md#custom-views)).

Use a tuple for multiple input callbacks: `input = (tap::callback(), drag::callback(), key::callback())`. Handlers declare their payload with `event!(Tap)`, `event!(DragMove)`, `event!(Key)`, or another supported input type. Supported gestures are Tap, LongPress, DragStart, DragMove, DragEnd, DragCancel, Pinch, and Rotate; keyboard inputs are Key and TextCommitted. Business notifications remain authored `on` bindings, not View input hooks.

Callbacks are prepared when the first matching widget is assembled, after the App's event capacity has been configured. Matching instances share prepared callback storage; they do not each allocate command queues. Each callback invocation receives its current entity and borrows parameters afresh. Stable input dispatch reuses prepared storage.

Gesture hooks run before authored listeners on the same node. Keyboard hooks run after authored listeners on the focused node and its ancestors, before App fallback. Within a View, matching hooks run in tuple order. Returning `true` or `()` consumes input; returning `false` continues the route. Keyboard-only hooks do not add pointer hit targets or interaction feedback. Entity lifetime and retained-cell guards apply to the frozen route. View hooks additionally require a successfully initialized, unchanged component attachment; replacing or removing that component invalidates its remaining frozen hooks even if a replacement is initialized before dispatch resumes.

## Notification delivery {#notification-delivery}

<MiruiSnippet recipe="controls-gallery" label="Slider, Switch & Checkbox" file="recipes.rs" height="220px">

<template #exercise>

Toggle the `Switch` (`on Toggled`) or `Checkbox` (`Limiter`) and drag the `Slider` (`on ValueChanged`) to see built-in widget notifications update `ControlDeck` and drive the `ProgressBar` in real time.

</template>

</MiruiSnippet>

| Built-in Widget / Plugin | Notification Payload(s) | Emitted When |
| --- | --- | --- |
| **`Slider`** | `ValueChanged { new, old }`, `DragStarted`, `DragEnded`, `DragCancelled` | User drags or taps the track; cancellation preserves the last value without emitting `DragEnded` |
| **`Switch`** | `Toggled { now: bool }` | User taps the switch (`WidgetSource<Switch>`) |
| **`Checkbox`** | `Toggled { now: bool }` | User taps the checkbox (`WidgetSource<Checkbox>`) |
| **`ProgressBar`** | `ValueChanged { new: Fixed, old: Fixed }` | Interactive scrub changes normalized progress (`0..=1`) |
| **`TabBar`** | `SelectionChanged { new: u8, old: u8 }` | User selects a different tab index |
| **`TextEditing`** | `Changed { len }`, `SelectionChanged { anchor, cursor }`, `Submitted` | User commits/deletes text, moves caret/selection, or presses Return |
| **`CodeEditor`** | `CodeEditorChanged { revision, line_count }` (`code_editor::Changed`), `CodeEditorCursorMoved { line, column, cursors }` (`code_editor::CursorMoved`) | Editor mutates its bound document or moves/changes its cursor set |
| **`ListSelection`** | `ListActiveChanged { key, index }` (`list_selection::ActiveChanged`), `ListSelectionChanged { count }` (`list_selection::SelectionChanged`), `ListActivated { key, index }` (`list_selection::Activated`) | Active cursor moves, multi-selection count changes, or user activates a row via Return/double-tap on `LazyList` or `Table` |
| **`Table`** | `SortChanged { column, descending }` (`table::SortChanged`) | User taps a sortable column header |
| **`SplitPane`** | `SplitRatioChanged { new, old }` (`split_pane::RatioChanged`) | User drags the divider handle, double-taps to reset, or steps with arrow keys |
| **`Popover`** | `PopoverDismissed { reason }` (`popover::Dismissed`) | Outside pointer click or `Escape` requests dismissal under `DismissPolicy` |
| **`Disclosure`** | `DisclosureToggled { open }` | User toggles a collapsible inspector section |
| **`NumberInput`** | `NumberChanged { new, old }` | User scrubs, steps, or commits a numeric value |
| **`Select`** | `SelectChanged { index }` | User selects an option from the dropdown popover |
| **`ColorPicker`** | `ColorChanged { color, hsva }` | User drags SV/hue/alpha controls or edits the hex field |
| **`Dialog` / `FloatingPanel`** | `DialogDismissed { reason }` / `FloatingPanelClosed` | User dismisses a modal dialog or closes a floating panel |
| **`ContextMenu`** | `ContextMenuSelected { id }` / `ContextMenuOpened { anchor }` | User picks an action item or opens a secondary-click menu |
| **`TreeNavigation`** | `TreeExpandRequested { index }`, `TreeCollapseRequested { index }` | User presses `ArrowRight` or `ArrowLeft` on an active `LazyList` / `Table` row with `ListSelection` |
| **`KeymapPlugin`** *(App)* | `KeymapTriggered { action, scope }` (`AppNotification`) | Scoped 1–3 key chord completes (listen via `App::on_event(KeymapTriggered::EVENT, ...)`) |

## Custom intrinsic sizing (`View::with_intrinsic_size`) {#custom-intrinsic-sizing}

External crates and custom leaf widgets can report content-driven intrinsic dimensions cleanly without accessing `ecs::World` or internal snapshot types by attaching `.with_intrinsic_size(...)` to their `View` descriptor:

```rust,ignore
use mirui::prelude::*;
use mirui::ui::{IntrinsicSize, IntrinsicSizeCtx};

pub fn badge_view() -> View {
    raw_badge_view::view().with_intrinsic_size(|ctx: &IntrinsicSizeCtx<'_>| {
        let badge = ctx.component::<StatusBadge>()?;
        let pad_x = ctx.line_height();
        let width = Fixed::from_int(badge.label.len() as i32 * 8) + pad_x;
        let height = (ctx.line_height() + Fixed::from_int(8)).max(Fixed::from_int(22));
        Some(IntrinsicSize::new(width, height))
    })
}
```

`IntrinsicSizeCtx` provides read-only access to `entity()`, `component::<T>()`, `style()`, `available_width()`, `available_height()`, and `line_height()`. Returning `None` leaves the widget's explicit or default layout size untouched.

## Desktop window chrome, cursors, and file drops {#desktop-window-chrome}

Desktop surfaces (`Softbuffer`, `Wgpu`, `WgpuHost`, `SdlSurface`, `SdlGpuSurface`, and `WebCanvasSurface` for cursors) share unified high-level components:

- **`WindowChrome` & `WindowControl`**: configure custom titlebars (`WindowChrome::borderless()` / `WindowChrome::unified_titlebar(height)`) and attach `[WindowDragRegion]` or `[WindowControl::Close | Minimize | Maximize | Fullscreen | TitleBarDoubleClick]` (macOS `TitleBarDoubleClick` honors the user's `AppleActionOnDoubleClick` system preference for Minimize vs Zoom).
- **`HoverCursor` & `CursorIcon`**: attach `[HoverCursor(CursorIcon::Pointer)]` (or return a dynamic cursor from custom widgets) to update the OS pointer cursor automatically across `winit`, SDL, and Web Canvas.
- **`FileDrop` events**: subscribe to `InputEvent::FileDrop` (`FileDropEvent::{Hovered, Dropped, Cancelled}`) on desktop windowed hosts.

Slider reports `DragStarted`, `ValueChanged`, and either `DragEnded` or `DragCancelled`. Cancellation preserves the last value and does not also report a normal end.

`commands.emit(node, payload)` records a deferred command. At command commit, a matching listener must exist for that exact entity and payload type; otherwise the payload is dropped. Skipped events do not occupy business notification storage, and later subscribers do not receive them. Payload expressions still execute normally when the command is recorded.

`commands.emit_always(node, payload)` records an unconditional enqueue request. A listener installed after enqueue but before dispatch can receive the notification. Dispatch without listeners discards the event; the queue does not preserve history. Invalid entities, missing source components, and insufficient notification capacity still fail through the normal callback error path.

Both methods use `CommandCapacity::emit::<Payload>(count)` for command records and payload storage. Notifications that are actually enqueued also use the App's business notification budget. Recording or submission errors are handled by the common executor; completed mutations are not rolled back. Commands run in order after callback borrows end, so a property update recorded before a notification is applied before that notification is dispatched.

Queued notifications retain the source cell's data-binding identity. Rebinding or deactivating that cell discards its older notifications, including unread callbacks of a notification already being dispatched. New notifications use the current binding. Discarded payloads are released without replay.

An explicit `EventCapacity` replaces the App's default preset. Its command budget also applies to registered widget initialization and input callbacks, including component insertion, property changes, animation commands, and emitted notifications; it is not limited to authored `on` handlers.

Native and software text-input sessions deliver `CompositionStarted`, `CompositionUpdated`, and `CompositionEnded` directly to the original editor. These callbacks return `()`, do not bubble, and cannot be emitted as business notifications. The editor's View input hook runs before authored listeners. `CompositionUpdated::text()` borrows the preview; `selection()` returns its optional UTF-8 byte range. `CompositionEnded::reason` distinguishes `Committed`, `Cancelled`, and `Interrupted`.

`TextCommitted` remains consumable: rejecting it prevents the default insertion but still ends the composition. Committing clears the preview before interception, publishes resulting document/selection notifications, then reports `CompositionEnded`. `Committed` describes delivery of the fragment, not successful insertion. Changing focus, replacing the editor or document, rebinding a retained cell, or externally editing the composing document invalidates older session requests.

Use a Model subscription when a later subscriber needs current state. A notification describes an occurrence; neither emission method stores past occurrences for future subscribers.
