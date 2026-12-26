//! Built-in, cross-backend (`GUI` + `TUI` + `no_std + alloc`) virtualized [`CodeEditor`] widget.
//!
//! Automatically linker-DCE sliceable via `mirui`'s on-demand `ViewRegistry` registration:
//! applications that never instantiate `CodeEditor` pay zero Flash/RAM footprint.
//!
//! Reuses existing `mirui` core seams:
//! - Binds [`TextDocument`] (`IndexedTextBuffer` by default for local documents; shared
//!   `TextDocument` models allow split-view editing in [`super::SplitPane`]).
//! - Integrates with [`crate::input::event::scroll::ScrollConfig`] /
//!   [`crate::input::event::scroll::ScrollOffset`] / [`super::Scrollbar`].
//! - Syncs [`crate::ui::text_input::TextInputCaret`] for OS IME, TUI `DECSCUSR` cursor shapes,
//!   and [`super::Popover::at_caret`] autocomplete/hover overlays.
//! - Supports first-class soft wrap ([`CodeWrap`]) via `VisualRowMap`, bounded visible-line
//!   `LineCache` (0 steady-state heap allocations), pluggable [`SyntaxHighlighter`] with 8
//!   zero-dependency built-in languages, [`CodeDiagnostic`] curly undercurls + gutter signs,
//!   multi-cursor [`SelectionSet`], viewport search/replace, and [`CodeEditorCommand`] for modal
//!   keymaps.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::core::history::HistoryLimits;
use crate::core::model::{BindType, ModelHandle};
use crate::types::Rect;
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::{TextDocument, TextEditError, TextSlice};

mod builder;
pub(crate) mod config;
pub mod diagnostics;
mod geometry;
mod input;
mod paint;
mod runtime;
pub mod selection;
pub mod syntax;
pub mod wrap_layout;

pub use builder::CodeEditorBuilder;
pub use config::{
    Changed, CodeEditorCommand, CodeEditorConfig, CursorMoved, EditorInputMode, GutterConfig,
    IndentStyle, LineEnding, LineNumberMode,
};
pub use diagnostics::{
    CodeDiagnostic, DiagnosticSeverity, GutterMark, GutterMarkKind, SearchQuery,
};
pub use paint::view;
pub use selection::{EditorCursor, SelectionSet};
pub use syntax::{
    HighlightKind, HighlightSpan, LexState, SyntaxHighlighter, SyntaxLanguage, SyntaxStyle,
    SyntaxTheme,
};
pub use wrap_layout::CodeWrap;

pub(crate) use geometry::{estimate_byte_for_subrow_x, estimate_position_for_byte, safe_mul_fixed};
pub(crate) use paint::view_declaration;
pub(crate) use runtime::{EditorHighlighter, EditorRuntime, PreeditState, decimal_digits};

/// Virtualized cross-backend code editor component.
///
/// Supports both local indexed documents (`CodeEditor::new()` / `CodeEditor::from_text(...)`)
/// and shared [`TextDocument`] models (`CodeEditor::with_document(doc)`), enabling split views
/// over the same document with independent scroll, cursors, and wrap modes.
#[crate::component]
#[mirui::native(opaque(owned), component)]
pub struct CodeEditor {
    document: model!(optional TextDocument),
    local: Option<TextDocument>,
    #[native(skip)]
    pub config: CodeEditorConfig,
    #[native(skip)]
    pub syntax_theme: SyntaxTheme,
    pub(crate) runtime: Rc<RefCell<EditorRuntime>>,
}

impl Clone for CodeEditor {
    /// Clone the editor configuration with an independent internal runtime so cloned
    /// components never alias each other's cursors, scroll, or `LineCache`.
    fn clone(&self) -> Self {
        let src = self.runtime.borrow();
        let mut rt = EditorRuntime::new(src.highlighter.clone());
        rt.syntax_gen = src.syntax_gen;
        rt.selections = src.selections.clone();
        rt.diagnostics = src.diagnostics.clone();
        rt.gutter_marks = src.gutter_marks.clone();
        rt.search = src.search.clone();
        rt.line_ending_detected = src.line_ending_detected;
        let local = self.local.clone();
        if let Some(doc) = local.as_ref() {
            rt.sync_document(doc, &self.config, false);
        }
        Self {
            document: self.document.clone(),
            local,
            config: self.config,
            syntax_theme: self.syntax_theme,
            runtime: Rc::new(RefCell::new(rt)),
        }
    }
}

#[mirui::native]
impl Default for CodeEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl CodeEditor {
    /// Create a code editor owning an empty line-indexed local [`TextDocument`].
    #[must_use]
    pub fn new() -> Self {
        let mut doc = TextDocument::indexed();
        doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
        let config = CodeEditorConfig::new();
        let mut rt = EditorRuntime::default();
        rt.sync_document(&doc, &config, false);
        Self {
            document: None,
            local: Some(doc),
            config,
            syntax_theme: SyntaxTheme::default(),
            runtime: Rc::new(RefCell::new(rt)),
        }
    }

    /// Create a code editor owning a line-indexed local [`TextDocument`] initialized with `text`.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut doc = TextDocument::indexed_from(text);
        doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
        let mut config = CodeEditorConfig::new();
        let mut rt = EditorRuntime::default();
        if let Some(detected) = doc.read(LineEnding::detect) {
            config.line_ending = detected;
            rt.line_ending_detected = true;
        }
        rt.sync_document(&doc, &config, false);
        Self {
            document: None,
            local: Some(doc),
            config,
            syntax_theme: SyntaxTheme::default(),
            runtime: Rc::new(RefCell::new(rt)),
        }
    }

    /// Create a code editor bound to a shared registered [`TextDocument`] model handle.
    #[must_use]
    pub fn with_document(document: <TextDocument as BindType>::Shared) -> Self {
        Self {
            document: Some(document),
            local: None,
            config: CodeEditorConfig::new(),
            syntax_theme: SyntaxTheme::default(),
            runtime: Rc::new(RefCell::new(EditorRuntime::default())),
        }
    }

    /// Ergonomic chainable widget builder for non-macro or `ui!` usage.
    pub fn build() -> CodeEditorBuilder {
        CodeEditorBuilder::new(Self {
            document: None,
            local: None,
            config: CodeEditorConfig::new(),
            syntax_theme: SyntaxTheme::default(),
            runtime: Rc::new(RefCell::new(EditorRuntime::default())),
        })
    }

    /// Chainable widget builder bound to a shared [`TextDocument`] model handle.
    pub fn build_with(document: <TextDocument as BindType>::Shared) -> CodeEditorBuilder {
        CodeEditorBuilder::new(Self::with_document(document))
    }

    /// Configure soft-wrap mode ([`CodeWrap::None`], [`CodeWrap::Viewport`], or [`CodeWrap::Column`]).
    pub const fn with_wrap(mut self, wrap: CodeWrap) -> Self {
        self.config.wrap = wrap;
        self
    }

    /// Configure gutter line numbering mode.
    pub const fn with_line_numbers(mut self, mode: LineNumberMode) -> Self {
        self.config.gutter.line_numbers = mode;
        self
    }

    /// Replace the full gutter configuration.
    pub const fn with_gutter(mut self, gutter: GutterConfig) -> Self {
        self.config.gutter = gutter;
        self
    }

    /// Configure indentation style (spaces or tabs).
    pub const fn with_indent(mut self, indent: IndentStyle) -> Self {
        self.config.indent = indent;
        self
    }

    /// Configure visual tab-stop width.
    pub const fn with_tab_size(mut self, tab_size: TabSize) -> Self {
        self.config.tab_size = tab_size;
        self
    }

    /// Configure keyboard input mode (`Standard`, `ReadOnly`, or `Custom`).
    pub const fn with_input_mode(mut self, mode: EditorInputMode) -> Self {
        self.config.input_mode = mode;
        self
    }

    /// Configure an optional vertical column ruler guide.
    pub const fn with_ruler_column(mut self, col: Option<u16>) -> Self {
        self.config.ruler_column = col;
        self
    }

    /// Select one of the built-in zero-dependency syntax languages.
    pub fn with_syntax_language(self, lang: SyntaxLanguage) -> Self {
        self.runtime
            .borrow_mut()
            .set_highlighter(EditorHighlighter::builtin(lang));
        self
    }

    /// Attach a custom [`SyntaxHighlighter`] implementation.
    pub fn with_highlighter(self, highlighter: impl SyntaxHighlighter) -> Self {
        self.runtime
            .borrow_mut()
            .set_highlighter(EditorHighlighter::custom(highlighter));
        self
    }

    /// Replace the colour/style mapping for syntax token kinds.
    pub const fn with_syntax_theme(mut self, theme: SyntaxTheme) -> Self {
        self.syntax_theme = theme;
        self
    }

    /// Seed initial diagnostic underlines and gutter signs.
    pub fn with_diagnostics(self, diagnostics: Vec<CodeDiagnostic>) -> Self {
        self.runtime.borrow_mut().diagnostics = diagnostics;
        self
    }

    /// Seed initial gutter diff markers.
    pub fn with_gutter_marks(self, marks: Vec<GutterMark>) -> Self {
        self.runtime.borrow_mut().gutter_marks = marks;
        self
    }

    /// Read the bound document through a zero-copy [`TextSlice`].
    pub fn read<R>(&self, f: impl for<'a> FnOnce(TextSlice<'a>) -> R) -> R {
        self.read_document(|doc| doc.read(f))
    }

    /// Read the bound document as `&str`.
    pub fn read_str<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        self.read_document(|doc| doc.read_str(f))
    }

    /// Current primary cursor `(0-based line, 0-based UTF-8 byte column within line)`.
    #[must_use]
    pub fn primary_line_col(&self) -> (usize, usize) {
        self.sync_runtime();
        let cursor = self.runtime.borrow().selections.primary().cursor;
        self.read(|doc| {
            let pos = doc.floor_char_boundary(cursor);
            let line = doc.byte_to_line(pos);
            let col = doc
                .line_range(line)
                .map_or(0, |r| pos.saturating_sub(r.start));
            (line, col)
        })
    }

    /// Snapshot of all active cursors.
    #[must_use]
    pub fn selections(&self) -> SelectionSet {
        self.sync_runtime();
        self.runtime.borrow().selections.clone()
    }

    /// Update active cursors programmatically (clamped & merged).
    pub fn set_selections(&mut self, mut selections: SelectionSet) {
        self.sync_runtime();
        self.read(|doc| selections.clamp_to_doc(doc));
        self.runtime.borrow_mut().selections = selections;
    }

    /// Replace diagnostics shown as undercurls and gutter signs.
    pub fn set_diagnostics(&mut self, diagnostics: Vec<CodeDiagnostic>) {
        self.runtime.borrow_mut().diagnostics = diagnostics;
    }

    /// Replace gutter diff markers.
    pub fn set_gutter_marks(&mut self, marks: Vec<GutterMark>) {
        self.runtime.borrow_mut().gutter_marks = marks;
    }

    /// Set active search query for viewport highlighting & find/replace.
    pub fn set_search(&mut self, query: SearchQuery) {
        self.runtime.borrow_mut().search = query;
    }

    /// Replace syntax highlighter at runtime.
    pub fn set_highlighter(&mut self, highlighter: impl SyntaxHighlighter) {
        self.runtime
            .borrow_mut()
            .set_highlighter(EditorHighlighter::custom(highlighter));
    }

    /// Replace built-in syntax language at runtime.
    pub fn set_syntax_language(&mut self, lang: SyntaxLanguage) {
        self.runtime
            .borrow_mut()
            .set_highlighter(EditorHighlighter::builtin(lang));
    }

    /// Current wrapped visual row count (equals logical line count under [`CodeWrap::None`]).
    #[must_use]
    pub fn visual_row_count(&self) -> usize {
        self.sync_runtime();
        self.runtime.borrow().visual_rows.total_rows()
    }

    /// Current primary caret rect in surface-space coordinates, when available.
    #[must_use]
    pub fn caret_rect(&self) -> Option<Rect> {
        self.runtime.borrow().last_caret_rect
    }

    /// Whether this editor currently holds keyboard focus.
    #[must_use]
    pub fn focused(&self) -> bool {
        self.runtime.borrow().focused
    }

    /// Direct command execution helper (works cleanly in tests & `query!(mut CodeEditor)` handlers).
    pub fn execute_command(&mut self, command: CodeEditorCommand) -> Result<bool, TextEditError> {
        self.sync_runtime();
        input::apply_command_on_editor(self, command)
    }

    /// Reconcile cached runtime tables (`VisualRowMap`, `LineCache`, `SelectionSet`, diagnostics,
    /// `LexState`) with the bound [`TextDocument`] whenever external mutations occurred (`O(1)`
    /// no-op when already current).
    pub(crate) fn sync_runtime(&self) {
        let rev = self.read_document(TextDocument::revision);
        let needs_sync = {
            let rt = self.runtime.borrow();
            !rt.doc_initialized || rt.last_doc_revision != rev
        };
        if needs_sync {
            let mut rt = self.runtime.borrow_mut();
            self.read_document(|doc| rt.sync_document(doc, &self.config, false));
        }
    }

    pub(crate) fn document_handle(&self) -> Option<<TextDocument as BindType>::Shared> {
        self.document.clone()
    }

    pub(crate) fn read_document<R>(&self, f: impl FnOnce(&TextDocument) -> R) -> R {
        match &self.document {
            Some(document) => ModelHandle::read(document, f),
            None => f(self.local.as_ref().expect("local CodeEditor owns document")),
        }
    }

    pub(crate) fn mutate_document<R>(&mut self, f: impl FnOnce(&mut TextDocument) -> R) -> R {
        match &self.document {
            Some(document) => {
                let mut result = None;
                ModelHandle::update(document, |doc| {
                    result = Some(f(doc));
                });
                result.expect("ModelHandle::update executes closure once")
            }
            None => f(self.local.as_mut().expect("local CodeEditor owns document")),
        }
    }

    pub(crate) fn usable_by(&self, owner: Option<crate::ecs::world::WorldId>) -> bool {
        self.document.as_ref().is_none_or(|document| {
            owner.is_some()
                && crate::core::model::try_registered_owner(document) == owner
                && document.callback_ready()
        })
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/ui/widgets/code_editor/tests.rs"]
mod tests;
