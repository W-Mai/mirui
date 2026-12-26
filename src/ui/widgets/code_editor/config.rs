//! Configuration enums, gutter settings, events, and [`CodeEditorCommand`] dispatch for [`super::CodeEditor`].

use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroU8;

use crate::ecs::commands::DeferredCommands;
use crate::ecs::{CommandCapacity, Entity, World};
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::{TextDocument, TextSlice};

use super::diagnostics::{CodeDiagnostic, GutterMark, SearchQuery};
use super::syntax::SyntaxLanguage;
use super::wrap_layout::CodeWrap;
use super::{CodeEditor, input};

/// Line number display style in [`CodeEditor`]'s pinned left gutter.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineNumberMode {
    None,
    #[default]
    Absolute,
    Relative,
    /// Absolute number on the primary cursor's line; relative distance on all other lines.
    Hybrid,
}

/// Indentation policy for `Tab` insertion and `Enter` auto-indent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IndentStyle {
    Spaces(NonZeroU8),
    Tabs,
}

impl IndentStyle {
    /// Soft spaces (`0` falls back to [`IndentStyle::Tabs`]).
    #[inline]
    #[must_use]
    pub const fn spaces(count: u8) -> Self {
        match NonZeroU8::new(count) {
            Some(n) => Self::Spaces(n),
            None => Self::Tabs,
        }
    }
}

impl Default for IndentStyle {
    fn default() -> Self {
        Self::spaces(4)
    }
}

/// How [`CodeEditor`] handles direct keyboard and text input.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EditorInputMode {
    /// Standard modeless code editing (typing, navigation, selection, clipboard, undo/redo).
    #[default]
    Standard,
    /// Selection, scrolling, search, and copy allowed; document mutations blocked (code/log viewer).
    ReadOnly,
    /// Built-in typing/navigation muted so an external modal layer (e.g. Vim/Helix via
    /// `KeymapPlugin`) drives edits via [`CodeEditorCommand`] while `CodeEditor` keeps rendering
    /// carets, IME, and scrolling.
    Custom,
}

/// Document line ending preserved on `Enter`.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    /// Return the literal newline byte sequence (`"\n"` or `"\r\n"`).
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }

    /// Detect line ending from the first newline in `doc` (`None` if `doc` contains no `\n`,
    /// preserving any explicitly configured [`LineEnding`]).
    pub(crate) fn detect(doc: TextSlice<'_>) -> Option<Self> {
        if let Some(range) = doc.line_range(0) {
            let line = doc.slice(range);
            let mut prev = 0u8;
            for b in line.bytes() {
                if b == b'\n' {
                    return Some(if prev == b'\r' { Self::CrLf } else { Self::Lf });
                }
                prev = b;
            }
        }
        None
    }
}

/// Configuration for [`CodeEditor`]'s pinned left gutter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GutterConfig {
    pub line_numbers: LineNumberMode,
    pub diagnostics: bool,
    pub diff_markers: bool,
    pub min_digits: u8,
}

impl GutterConfig {
    /// Create the default visible gutter configuration (absolute line numbers, diagnostics, diff bars).
    pub const fn new() -> Self {
        Self {
            line_numbers: LineNumberMode::Absolute,
            diagnostics: true,
            diff_markers: true,
            min_digits: 3,
        }
    }

    /// Create a hidden gutter configuration with line numbers, diagnostics, and diff markers disabled.
    pub const fn hidden() -> Self {
        Self {
            line_numbers: LineNumberMode::None,
            diagnostics: false,
            diff_markers: false,
            min_digits: 0,
        }
    }

    /// `true` when any gutter column (line numbers, diagnostics, or diff markers) is enabled.
    #[inline]
    pub const fn is_visible(self) -> bool {
        !matches!(self.line_numbers, LineNumberMode::None) || self.diagnostics || self.diff_markers
    }
}

impl Default for GutterConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Behavioral and visual configuration for [`CodeEditor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeEditorConfig {
    pub gutter: GutterConfig,
    pub wrap: CodeWrap,
    pub indent: IndentStyle,
    pub tab_size: TabSize,
    pub input_mode: EditorInputMode,
    pub highlight_active_line: bool,
    pub match_brackets: bool,
    pub indent_guides: bool,
    pub auto_indent: bool,
    pub copy_line_on_empty_selection: bool,
    pub ruler_column: Option<u16>,
    pub line_ending: LineEnding,
    pub overscan_lines: u8,
}

impl CodeEditorConfig {
    /// Create the default code editor configuration (4-space indent, absolute gutter, standard input).
    pub const fn new() -> Self {
        Self {
            gutter: GutterConfig::new(),
            wrap: CodeWrap::None,
            indent: IndentStyle::spaces(4),
            tab_size: TabSize::spaces(4),
            input_mode: EditorInputMode::Standard,
            highlight_active_line: true,
            match_brackets: true,
            indent_guides: true,
            auto_indent: true,
            copy_line_on_empty_selection: true,
            ruler_column: None,
            line_ending: LineEnding::Lf,
            overscan_lines: 2,
        }
    }
}

impl Default for CodeEditorConfig {
    fn default() -> Self {
        Self::new()
    }
}

crate::input::event::contract::widget_events! {
    CodeEditor;
    /// Emitted when the editor mutates its bound document.
    Changed as "CodeEditorChanged" { revision: u64, line_count: u32 },
    /// Emitted when the primary cursor moves or multi-cursor count changes (0-based line & byte column).
    CursorMoved as "CodeEditorCursorMoved" { line: u32, column: u32, cursors: u16 },
}

/// High-level semantic command dispatched to a [`CodeEditor`] entity via `commands.emit(...)`
/// (enabling zero-`World` toolbar buttons, command palettes, LSP updates, and Vim/Helix modal layers).
#[derive(Clone, Debug)]
pub enum CodeEditorCommand {
    Undo,
    Redo,
    MarkSaved,
    JumpToLine(u32),
    RevealPrimaryCursor,
    Indent,
    Outdent,
    ToggleLineComment,
    DuplicateLines,
    MoveLinesUp,
    MoveLinesDown,
    AddCursorAbove,
    AddCursorBelow,
    SelectNextOccurrence,
    CollapseCursors,
    SelectAll,
    InsertText(String),
    SetWrap(CodeWrap),
    SetInputMode(EditorInputMode),
    SetLineNumbers(LineNumberMode),
    SetSyntaxLanguage(SyntaxLanguage),
    SetSearch(SearchQuery),
    FindNext,
    FindPrev,
    ReplaceCurrent(String),
    ReplaceAll(String),
    SetDiagnostics(Vec<CodeDiagnostic>),
    SetGutterMarks(Vec<GutterMark>),
}

impl DeferredCommands<'_> {
    /// Dispatch a high-level [`CodeEditorCommand`] to a [`CodeEditor`] entity without touching
    /// `World` (for toolbars, command palettes, LSP updates, and modal `KeymapPlugin` handlers).
    pub fn code_editor(&mut self, target: Entity, command: CodeEditorCommand) {
        self.apply(target, command, |world, entity, cmd| {
            apply_command_in_world(world, entity, cmd);
            Ok(())
        });
    }
}

impl CommandCapacity {
    /// Reserve deferred [`CodeEditorCommand`] operations.
    pub const fn code_editor(self, count: usize) -> Self {
        self.entity_value::<CodeEditorCommand>(count)
    }
}

pub(crate) fn apply_command_in_world(world: &mut World, entity: Entity, cmd: CodeEditorCommand) {
    let world_id = world.id();
    let Some(editor) = world.get_mut::<CodeEditor>(entity) else {
        return;
    };
    if !editor.usable_by(Some(world_id)) {
        return;
    }
    editor.sync_runtime();
    let prev_rev = editor.read_document(TextDocument::revision);
    let prev_pos = editor.primary_line_col();
    let prev_cursors = editor.runtime.borrow().selections.len();
    let changed = input::apply_command_on_editor(editor, cmd).unwrap_or(false);
    let next_rev = editor.read_document(TextDocument::revision);
    let doc_changed = next_rev != prev_rev;
    if !changed && !doc_changed {
        return;
    }
    let lines = editor.read(|doc| doc.line_count().max(1)) as u32;
    let (line, col) = editor.primary_line_col();
    let cursors = editor.runtime.borrow().selections.len();
    let cursor_changed = doc_changed || (line, col) != prev_pos || cursors != prev_cursors;
    world.insert(entity, crate::ui::dirty::Dirty);
    if doc_changed {
        let _ = crate::input::event::emission::submit_if_listened(
            world,
            entity,
            Changed {
                revision: next_rev,
                line_count: lines,
            },
        );
    }
    if cursor_changed {
        let _ = crate::input::event::emission::submit_if_listened(
            world,
            entity,
            CursorMoved {
                line: line as u32,
                column: col as u32,
                cursors: cursors as u16,
            },
        );
    }
}
