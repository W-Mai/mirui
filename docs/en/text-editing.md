# Composing text editors

TextEditing supplies editor-local selection, copying, acknowledged cutting, and selection-aware pasting through the [clipboard commands](clipboard.md). Shared documents retain independent selections in each editor.

`TextDocument` stores the UTF-8 content and its byte capacity. `TextEditing` binds that document to one editor's selection, focus, and input handling. `TextInput` draws the editor. Custom components can combine these capabilities on the same entity to inherit full editing and keyboard handling automatically.

Dragging from an editor fixes the selection anchor at the starting caret and extends the other endpoint. Release or cancellation retains the selected range. Dragging stops when the editor is no longer focused or its content or selection has changed externally. Editors install `TouchAction::PanY` unless an explicit policy is present, keeping horizontal drags available for selection and vertical drags available for ancestor scrolling.

Use `commands.selection().select_all(editor)` to select an editor's complete document without changing keyboard focus. `editor` is the target entity; `TextEditing` supplies its own selection behavior, including for custom editors that attach it. Other editors sharing the document retain their independent selections. Toolbars can attach `PointerFocus::Preserve` to keep the editor focused. Selection changes use the existing `SelectionChanged` notification.

## A custom search editor

This example owns the query in an application Model. `SearchEditor()` attaches the editing capability and standard appearance; a second `TextInput()` shares the query while keeping its own selection. Return invokes the application's submit method through the existing notification API.

<ArchFlow kind="uml-text-editing" />

<MiruiSnippet recipe="editor-shared" label="TextDocument & SearchEditor" file="recipes.rs" height="220px">

<template #exercise>

Type into either editor (or click `Set 'SPI'`): both editors share the same `TextDocument` while keeping independent carets and selections. Press Return or click `Submit` to increment the submission counter.

</template>

</MiruiSnippet>

Creating a TextInput installs both TextInput and TextEditing Views. A custom editor can use deferred component insertion to request the same behavior. The empty `search_view` body declares no paint hook. Its attachment preserves any editing and appearance components you supplied.

`SearchEditor()` without a document creates a local document with 32 inline bytes. For a larger local buffer, attach `TextEditing::default().with_capacity(256)?` explicitly when composing the node. For a shared document, prepare capacity on the registered document before composing its editors. Capacity is a UTF-8 byte limit, not a character count; rejected edits leave the content unchanged. Capacity preparation may allocate, while replacements within prepared storage reuse that storage.

Programmatic changes go through `form.query()` and publish to its observers. They do not synthesize `Changed` or `Submitted` input notifications. Each editor keeps its own UTF-8 selection; external changes clamp invalid positions rather than moving them relative to an edit history. To derive application values from the query, observe its `revision()` and borrow the content with `read`.

The `document` field supplies the binding when the custom component is attached. Replacing that field alone is not a request to rebind an already attached TextEditing; replace the TextEditing component through `commands.insert` when changing an existing editor's source.

## Pluggable document storage and Undo/Redo history {#document-backends-and-history}

`TextDocument::new()` uses a 32-byte inline stack buffer (zero heap allocation, zero vtable) and grows up to an explicit `set_capacity(...)` limit. Large or multi-line editors can swap the backing store without changing the `TextDocument` model type:

- **`IndexedTextBuffer` & `TextBufferBackend`**: `TextDocument::indexed()` and `TextDocument::indexed_from(text)` install `mirui::ui::widgets::IndexedTextBuffer`—a scalable, `no_std + alloc` line-indexed UTF-8 buffer with `O(1)` length/line-count/clone and `O(log N)` byte/line indexing and edits. External storage engines (ropes, piece tables, gap buffers) implement the object-safe `TextBufferBackend` trait (`len`, `capacity`, `set_capacity`, `is_char_boundary`, `line_count`, `byte_to_line`, `line_range`, `chunk_at`, `chunk_before`, `replace`, `clone_box`) and mount via `TextDocument::with_backend(backend)`. `TextDocument::edits_since(prev_rev)` exposes an inline 16-slot `TextEditDelta` ring so highlighters and split views sync incrementally.
- **Document Undo/Redo (`HistoryLimits`) & built-in `TextEditing` shortcuts**: call `doc.enable_history(HistoryLimits::EDITOR_DEFAULT)` (512 transactions, 256 KiB byte cap, 500 ms typing-burst merge window; or `HistoryLimits::UNBOUNDED` / `.with_max_entries` / `.with_max_bytes` / `.with_merge_window_ms`) or attach `TextEditing::default().with_history(HistoryLimits::EDITOR_DEFAULT)` (opt-in, zero allocation when disabled). Once history is enabled on a local or shared `TextDocument`, `TextEditing` automatically records typing-burst coalesced edits and handles **`Primary+Z`** (Undo), **`Primary+Shift+Z`** and **`Primary+Y`** (Redo)—restoring directed selections across single edits and multi-patch `apply_batch` transactions while keeping `Primary+Z` / `Primary+Y` bubbling to app shortcuts when history is disabled. Programmatic APIs (`doc.undo()`, `doc.redo()`, `doc.undo_into(&mut selections)`, `doc.redo_into(&mut selections)`, `doc.mark_saved()`, `doc.is_clean()`, `doc.seal_history()`, `doc.apply_batch(...)`, and observable `doc.history_summary()`) remain directly available.
- **Zero-heap `InlineHistory<T, const N: usize>`**: in `mirui::core::history`, `InlineHistory<T, N>` (`N <= 254`, `Copy` when `T: Copy`, 4 bytes of metadata) provides fixed-capacity inline ring Undo/Redo (`push`, `undo`, `redo`, `pop_undo`, `mark_saved`, `is_clean`, `summary`) with zero heap allocations for embedded `#[model]` structs and games.

## Auto-grow, tabs, independent selection colors, and caret integration {#auto-grow-tabs-caret}

- **Decoupled focus, selection, and IME colors**: `TextInput` separates `focus_border_color`, `selection_color`, and `preedit_underline_color` (and respects `[SuppressFocusRing]`), so borderless editors can make the focus border transparent without losing selection highlights or IME preedit underlines. Clicking non-focusable blank background clears keyboard focus automatically unless an ancestor opts into `PointerFocus::Preserve`.
- **Auto-growing `TextInput`**: `lines` sets the baseline visible row count (`1` = single-line field submitting on Return; `> 1` = wrapping multiline area). Setting `max_rows` (e.g. `TextInput (lines: 1, max_rows: 4)`, `TextInput::new().with_auto_grow(1, 4)`, or `TextInput::build().auto_grow(1, 4)`) wraps and grows automatically from `lines` up to `max_rows` before switching to vertical scrolling.
- **Tab handling (`TabKey` & `TabSize`)**: `TextEditing::with_tab_key(TabKey::Focus)` *(default)* leaves `Tab` unconsumed for focus cycling, while `TabKey::Insert` inserts `'\t'` directly into the document. `TextEditing::with_tab_size(TabSize::spaces(4))` (or `TabSize::px(w)` / `TabSize::None`; also on `TextInput::build().tab_key(...).tab_size(...)`) controls visual tab-stop expansion identically on GUI and 1×1 TUI grids.
- **Caret component & anchoring (`TextInputCaret` & `caret_rect`)**: `TextInputCaret` (`rect`, `shape: CursorShape::{Bar, Block, Underline, Hidden}`, `blinking`, `ime_enabled`, with `.with_shape(...)`, `.with_blinking(...)`, `.with_ime(...)`) drives both OS IME candidate positioning and terminal `DECSCUSR` cursor shapes. Built-in editors update `rect` while preserving author-chosen shape/blinking flags. Low-level consumers read the live surface-space caret rectangle with `TextEditing::caret_rect(world, entity)` (or `CodeEditor::caret_rect(&self)`); high-level compositions anchor autocomplete and hover popups directly via `[Popover::at_caret(id("editor"))]`.

## Built-in `CodeEditor` {#code-editor}

`mirui::ui::widgets::CodeEditor` is a virtualized cross-backend (`GUI`, `Web`, `no_std + alloc`, `TUI`) multi-line code editor that is linker-DCE sliceable via on-demand `ViewRegistry` registration:

- **Local or shared split-view documents**: `CodeEditor::new()` and `CodeEditor::from_text(src)` create a local `IndexedTextBuffer` with `HistoryLimits::EDITOR_DEFAULT`; `CodeEditor::with_document(doc)` or `CodeEditor (document: doc.clone(), ...)` binds a registered `TextDocument` model so multiple editors (such as two panes in a `SplitPane`) share content and undo history while keeping independent scroll offsets, cursors, and wrap modes.
- **Configuration (`CodeEditorConfig`)**:
  - **Soft wrap (`CodeWrap`)**: `CodeWrap::None` *(default, horizontal scroll, 0-byte row map)*, `CodeWrap::Viewport`, or `CodeWrap::Column(NonZeroU16)` (`CodeWrap::column(80)`).
  - **Pinned gutter (`GutterConfig`)**: `line_numbers: LineNumberMode::{None, Absolute, Relative, Hybrid}`, `diagnostics: bool`, `diff_markers: bool`, `min_digits: u8` (or `GutterConfig::hidden()`).
  - **Editing & display**: `indent: IndentStyle::{Spaces(NonZeroU8), Tabs}`, `tab_size: TabSize`, `input_mode: EditorInputMode::{Standard, ReadOnly, Custom}` (`Custom` mutes built-in typing/navigation so modal Vim/Helix `KeymapPlugin` layers drive edits via `CodeEditorCommand`), `highlight_active_line`, `match_brackets`, `indent_guides`, `auto_indent`, `copy_line_on_empty_selection`, `ruler_column: Option<u16>`, `line_ending: LineEnding::{Lf, CrLf}`, and `overscan_lines`.
- **Syntax highlighting (`SyntaxLanguage`, `SyntaxHighlighter`, `SyntaxTheme`)**: ships with **8 zero-dependency built-in lexers**—`SyntaxLanguage::{Plain, Rust, CLike, Python, Json, Toml, Markdown, Diff}`—using **64-line `LexState` checkpointing** (~12.5 KiB for 100,000 lines) plus a 1-line rolling cursor so sequential viewport painting performs zero re-lexing. Implement `SyntaxHighlighter` (`highlight_line`, optional `on_edits`, `line_comment_prefix`) to plug in external parsers such as `tree-sitter` or LSP semantic tokens, and customize colors via theme-adaptive `SyntaxTheme` (`SyntaxTheme::themed()`, `.with_kind(HighlightKind, color, TextStyle)`).
- **Diagnostics & gutter diff marks**: attach `CodeDiagnostic` (`CodeDiagnostic::error` / `warning` / `info` / `hint` with `DiagnosticSeverity::{Hint, Info, Warning, Error}`) for curly undercurls and gutter signs (automatically remapped across `TextEditDelta`s), and `GutterMark::new(line, GutterMarkKind::{Added, Modified, Deleted})` for working-tree diff bars.
- **Multi-cursor & search**: `SelectionSet` maintains sorted, non-overlapping `EditorCursor`s (with `add`, `collapse_to_primary`, `normalize_merge`, grapheme/word motion, and multi-cursor editing/copy/paste); `SearchQuery` (`SearchQuery::new(pat).with_case_sensitive(bool).with_whole_word(bool)`) highlights matches in the visible viewport and drives find/replace.
- **Semantic commands & notifications**: dispatch `CodeEditorCommand` (`Undo`, `Redo`, `MarkSaved`, `JumpToLine`, `RevealPrimaryCursor`, `Indent`, `Outdent`, `ToggleLineComment`, `DuplicateLines`, `MoveLinesUp`, `MoveLinesDown`, `AddCursorAbove`, `AddCursorBelow`, `SelectNextOccurrence`, `CollapseCursors`, `SelectAll`, `InsertText`, `SetWrap`, `SetInputMode`, `SetLineNumbers`, `SetSyntaxLanguage`, `SetSearch`, `FindNext`, `FindPrev`, `ReplaceCurrent`, `ReplaceAll`, `SetDiagnostics`, `SetGutterMarks`) through `commands.code_editor(target, cmd)` (explicit budgets use `CommandCapacity::code_editor(count)`) or `editor.execute_command(cmd)`. Subscribe to `on CodeEditor::Changed` (`{ revision, line_count }`) and `on CodeEditor::CursorMoved` (`{ line, column, cursors }`).

```rust,ignore
use mirui::prelude::*;
use mirui::ui::widgets::TextDocument;

#[compose]
fn rust_pane(doc: model!(TextDocument)) -> Entity {
    ui! {
        CodeEditor (
            id: "editor",
            grow: Fixed::ONE,
            document: doc,
            syntax: SyntaxLanguage::Rust,
            soft_wrap: CodeWrap::Viewport,
            line_numbers: LineNumberMode::Hybrid
        ) [
            Scrollbar::both(),
        ]
            on CodeEditor::Changed {
                let _ = (event.revision, event.line_count);
            }
            on CodeEditor::CursorMoved {
                let _ = (event.line, event.column, event.cursors);
            }
    }
}
```

## Software input methods

`InputMethod::software` installs a `TextInputChanged` callback and an optional `Key` callback once per App. `TextInputChanged::state` contains the focused editor's session and caret geometry when available. A changed session invalidates old candidates; changes to caret geometry alone do not. `None` means the provider has no active editor.

```rust
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text, TextInput};

#[model]
#[derive(Default)]
struct Keyboard { session: Option<TextInputSession> }

#[model]
impl Keyboard {
    fn session(&self) -> Option<TextInputSession> { self.session }
    fn set_session(&mut self, session: Option<TextInputSession>) { self.session = session; }
}

#[event]
fn context(event: event!(TextInputChanged), keyboard: model!(Keyboard)) {
    keyboard.set_session(event.state.map(|state| state.session));
}

#[compose]
fn keyboard_panel(keyboard: model!(Keyboard)) {
    ui! {
        Column(row_gap: 8) {
            TextInput(width: 240, height: 36, capacity: 128, preedit_capacity: 256)
            Row(height: 36, column_gap: 8) [PointerFocus::Preserve] {
                Button(width: 80) [Text::label("ni")]
                    on Tap {
                        if let Some(session) = keyboard.session() {
                            commands!().text_input().preedit(session, "ni", Some(2..2));
                        }
                    }
                Button(width: 80) [Text::label("你")]
                    on Tap {
                        if let Some(session) = keyboard.session() {
                            commands!().text_input().commit(session, "你");
                        }
                    }
            }
        }
    };
}

# fn main() {
let mut app = App::headless(320, 160);

let keyboard = app.add_model(Keyboard::default()).finish();
app.with_input_method(InputMethod::software((context::callback(keyboard.clone()),)));
let root = app.spawn_root().id();
app.compose(root, keyboard_panel(keyboard));
# }
```

Select the editor, then use the keyboard buttons. Preedit replaces the selected range only in that editor's display; other editors sharing the document retain its committed content. `commit` sends `TextCommitted` through the original editor's normal interception and editing route. `cancel` clears the preview without editing the document. `key` sends an editing key to the editor without returning it to the software provider.

`commands.text_input().set_mode(TextInputMode::Native)` selects platform text input; `Software` selects the installed software provider. Switching modes cancels the current composition and invalidates its session. Software mode ignores platform-committed text. The optional provider `Key` callback handles supported editing keys before the editor; returning `false` leaves normal editor handling enabled. This callback does not supply raw character translation or keyboard-layout mapping.

`capacity` limits committed UTF-8 bytes. `preedit_capacity` limits the uncommitted fragment and defaults to twice `capacity`; explicit values are independent. Display storage is prepared at attachment or explicit capacity changes and reused for updates. Oversized previews are cleared, not truncated, and a later valid preview can display normally. Static fragments are borrowed; an existing `String` can be moved into a request. Dynamically constructing text remains the input source's responsibility.

Requests are delivered after callback borrows are released. The default event preset includes text-input commands; explicit configurations use `CommandCapacity::text_input(count)` and a nonzero flush limit. The software request queue is prepared from the configured command record count. Invalid sessions are discarded; capacity exhaustion logs a warning and drops the new request without replay or rollback.

See [Widget input and notifications](widget-events.md) for notification ordering. Gallery's [Editor Lab](../../src/gallery/demos/editor_lab) includes search filtering, command submission, shared-document editing, and a software keyboard with a static n → ni → 你 sequence.

Run Editor Lab with SDL or WGPU, then select **System** to use the operating system's input method:

```bash
cargo run -p gallery --example editor_lab_demo --no-default-features --features sdl
cargo run -p gallery --example editor_lab_demo --no-default-features --features wgpu
```

## Native input backends {#native-input-backends}

| Backend | Preedit / IME | Caret Anchoring & Cursor Shape | Notes |
| --- | --- | --- | --- |
| **SDL (Software / GPU)** | Fixed-size native text events | Logical caret rect to OS IME | Session switch clears platform composition & queued text |
| **WGPU (Desktop)** | Full Winit 0.30 preedit + commit | Logical caret rect to OS IME | Retains capture-time session across focus changes |
| **WGPU (iOS / Android)** | Keyboard text commits & soft-keyboard visibility | Not exposed by Winit 0.30 mobile adapter | Use `InputMethod::software` when in-app preedit is needed |
| **Web Canvas** | DOM `<textarea>` `compositionupdate`/`end` | Positioned via canvas CSS bounds | UTF-16 ↔ UTF-8 selection conversion |
| **TUI (`CrosstermSurface`)** | Bracketed paste + coalesced non-ASCII IME bursts | Terminal hardware cursor (`DECSCUSR` `Bar`/`Block`/`Underline`/`Hidden`, blink) + OS terminal IME anchor | Dual-track ASCII `Key` + zero-alloc `TextCommitted`; Kitty Keyboard Protocol negotiated |
| **Headless TUI (`MemoryTuiSurface`)** | Deterministic injected `InputEvent` / `TextCommitted` | Captured via `cursor_position()` & `cursor_shape()` | Zero terminal/PTY dependency (`feature = "tui"`) |

App calls `Surface::set_text_input(Option<TextInputState>)` before polling input and after layout and rendering. `Some` selects a native editor session and its logical surface-space caret rectangle; `None` stops native text input. Moving the caret does not replace the session. Surfaces without a text-input service can use the default no-op implementation.

A backend captures `state.session` with its native input and returns `session.preedit(text, selection)`, `session.commit(text)`, or `session.cancel()` from `poll_event`. Preedit selections use UTF-8 byte offsets. These constructors move owned strings or borrow static strings; dispatch borrows the payload. Retired sessions are discarded rather than reassigned to the currently focused editor.

SDL software and GPU surfaces share this protocol. Session changes clear platform composition and queued text events before restarting the native input method. Caret-only updates do not restart it. Empty previews remain part of the composition until a queued commit arrives or the SDL queue becomes idle. SDL does not attach an editor identity to later OS callbacks; the adapter relies on platform cancellation for input not yet captured. The SDL binding exposes fixed-size native text events, not extended preedit events.

WGPU surfaces capture the editor session when Winit enables composition. Preedit, commit and disable events retain that session; changing focus does not retag captured input. Ordinary keyboard text also carries its capture-time session. Empty preedit is cancelled at the end of the native event batch unless a commit follows in that batch. `MobileSurface::finish_input_batch` connects this boundary to the platform loop.

Winit 0.30 provides desktop preedit and caret positioning. Its iOS and Android implementations expose keyboard text and soft-keyboard visibility, but do not deliver preedit events or support the caret-area API. Native text composition on these mobile backends is therefore limited by the platform adapter. Application-owned software input methods use the same editor sessions on all three paths.

Web Canvas uses a transparent DOM textarea for each native editor session. Composition input updates the preview; composition end commits or cancels it. Ordinary DOM input commits text, while keyboard events carry editing keys rather than duplicate characters. DOM UTF-16 selection offsets are converted to UTF-8 boundaries. Replacing a session removes its textarea and listeners; captured events retain their original session.

The web runner delivers input during browser event bubbling and renders on animation frames. Canvas and its textarea share host focus; switching between them does not cancel the editor. The textarea is positioned at the logical caret through the canvas CSS bounds. Browser activation policies still govern software-keyboard display. CSS rotation and skew are not represented by this axis-aligned candidate anchor.

The DOM textarea transports new text, not a copy of the document. Native surrounding-text prediction, document-wide DOM selection and rich clipboard operations are not provided by this transport. Creating a session allocates its DOM node and listeners; browser string conversion and CSS caret updates may allocate. Model/View updates and editor buffer reuse retain their existing memory contracts.

On terminal backends, `CrosstermSurface` maps `TextInputState.caret` from logical coordinates to terminal `(col, row)` cells and emits `DECSCUSR` cursor shape and blink sequences matching `TextInputCaret` (`CursorShape::{Bar, Block, Underline, Hidden}`), positioning the terminal emulator's native IME candidate window at the active caret. When supported by the host terminal, `CrosstermSurface` negotiates Kitty Keyboard Protocol and bracketed paste: printable ASCII emits both `Key` (for shortcuts/chords) and zero-alloc `TextCommitted`, while non-ASCII IME bursts and multi-codepoint combining/emoji clusters coalesce atomically into a single `TextCommitted`. `MemoryTuiSurface` mirrors the exact same `set_text_input` mapping in memory and exposes `cursor_position()` and `cursor_shape()` for deterministic tests.
