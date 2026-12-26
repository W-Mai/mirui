//! Chainable [`CodeEditorBuilder`] widget recipe for non-macro and `ui!` composition.

use alloc::vec::Vec;

use crate::core::history::HistoryLimits;
use crate::core::model::BindType;
use crate::ecs::{Entity, World};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::TextDocument;

use super::CodeEditor;
use super::config::{
    CodeEditorConfig, EditorInputMode, GutterConfig, IndentStyle, LineEnding, LineNumberMode,
};
use super::diagnostics::{CodeDiagnostic, GutterMark};
use super::geometry::{live_caret_rect, scroll_metrics};
use super::runtime::EditorHighlighter;
use super::syntax::{SyntaxHighlighter, SyntaxLanguage, SyntaxTheme};
use super::wrap_layout::CodeWrap;

/// Chainable builder recipe for spawning a [`CodeEditor`] widget with style and event bindings.
pub struct CodeEditorBuilder<P = (), B = (), S = ()> {
    editor: CodeEditor,
    style: S,
    direct: Option<crate::ui::Style>,
    explicit: u64,
    properties: P,
    bindings: B,
}

impl CodeEditorBuilder {
    pub(super) fn new(editor: CodeEditor) -> Self {
        Self {
            editor,
            style: (),
            direct: None,
            explicit: 0,
            properties: (),
            bindings: (),
        }
    }
}

impl<P, B, S> CodeEditorBuilder<P, B, S> {
    /// Bind the editor to a shared registered [`TextDocument`] model handle.
    pub fn document(mut self, doc: <TextDocument as BindType>::Shared) -> Self {
        self.editor.document = Some(doc);
        self.editor.local = None;
        self
    }

    /// Initialize the editor's document content from `text`.
    pub fn text(mut self, text: &str) -> Self {
        if self.editor.document.is_some() {
            let _ = self.editor.mutate_document(|d| d.set_text(text));
        } else {
            let mut doc = TextDocument::indexed_from(text);
            doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
            let mut rt = self.editor.runtime.borrow_mut();
            if let Some(detected) = doc.read(LineEnding::detect) {
                self.editor.config.line_ending = detected;
                rt.line_ending_detected = true;
            }
            rt.doc_initialized = false;
            rt.sync_document(&doc, &self.editor.config, false);
            drop(rt);
            self.editor.local = Some(doc);
        }
        self
    }

    /// Replace the full [`CodeEditorConfig`].
    pub fn config(mut self, config: CodeEditorConfig) -> Self {
        self.editor.config = config;
        self
    }

    /// Configure soft-wrap mode ([`CodeWrap`]).
    pub fn soft_wrap(mut self, wrap: CodeWrap) -> Self {
        self.editor.config.wrap = wrap;
        self
    }

    /// Configure gutter line numbering mode.
    pub fn line_numbers(mut self, mode: LineNumberMode) -> Self {
        self.editor.config.gutter.line_numbers = mode;
        self
    }

    /// Replace the full gutter configuration.
    pub fn gutter(mut self, gutter: GutterConfig) -> Self {
        self.editor.config.gutter = gutter;
        self
    }

    /// Configure indentation style (spaces or tabs).
    pub fn indent(mut self, indent: IndentStyle) -> Self {
        self.editor.config.indent = indent;
        self
    }

    /// Configure visual tab-stop width.
    pub fn tab_size(mut self, tab_size: TabSize) -> Self {
        self.editor.config.tab_size = tab_size;
        self
    }

    /// Configure keyboard input mode (`Standard`, `ReadOnly`, or `Custom`).
    pub fn input_mode(mut self, mode: EditorInputMode) -> Self {
        self.editor.config.input_mode = mode;
        self
    }

    /// Configure an optional vertical column ruler guide.
    pub fn ruler_column(mut self, col: Option<u16>) -> Self {
        self.editor.config.ruler_column = col;
        self
    }

    /// Select one of the built-in zero-dependency syntax languages.
    pub fn syntax(self, lang: SyntaxLanguage) -> Self {
        self.editor
            .runtime
            .borrow_mut()
            .set_highlighter(EditorHighlighter::builtin(lang));
        self
    }

    /// Attach a custom [`SyntaxHighlighter`] implementation.
    pub fn highlighter(self, highlighter: impl SyntaxHighlighter) -> Self {
        self.editor
            .runtime
            .borrow_mut()
            .set_highlighter(EditorHighlighter::custom(highlighter));
        self
    }

    /// Replace the colour/style mapping for syntax token kinds.
    pub fn syntax_theme(mut self, theme: SyntaxTheme) -> Self {
        self.editor.syntax_theme = theme;
        self
    }

    /// Seed initial diagnostic underlines and gutter signs.
    pub fn diagnostics(self, diagnostics: Vec<CodeDiagnostic>) -> Self {
        self.editor.runtime.borrow_mut().diagnostics = diagnostics;
        self
    }

    /// Seed initial gutter diff markers.
    pub fn gutter_marks(self, marks: Vec<GutterMark>) -> Self {
        self.editor.runtime.borrow_mut().gutter_marks = marks;
        self
    }

    /// Set the editor's direct font token style property.
    pub fn font(mut self, token: impl Into<crate::render::font::FontToken>) -> Self {
        let bit = crate::ui::style::StyleField::font_stack.bit();
        assert!(self.explicit & bit == 0, "duplicate direct style property");
        self.explicit |= bit;
        self.direct.get_or_insert_default().set_font_token(token);
        self
    }

    /// Set the editor's direct font size style property.
    pub fn font_size(mut self, size: impl Into<crate::ui::FontSize>) -> Self {
        let bit = crate::ui::style::StyleField::font_size.bit();
        assert!(self.explicit & bit == 0, "duplicate direct style property");
        self.explicit |= bit;
        self.direct.get_or_insert_default().set_font_size(size);
        self
    }

    #[doc(hidden)]
    pub fn into_component(mut self) -> CodeEditor {
        if self.editor.document.is_none() && self.editor.local.is_none() {
            let mut doc = TextDocument::indexed();
            doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
            self.editor.local = Some(doc);
        }
        self.editor
    }
}

crate::ui::recipe::widget_builder_bindings!(
    CodeEditorBuilder,
    CodeEditor,
    data(editor, direct, explicit)
);

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for CodeEditorBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(mut self, world: &mut World, entity: Entity) -> ((S, P), B) {
        if self.editor.document.is_none() && self.editor.local.is_none() {
            let mut doc = TextDocument::indexed();
            doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
            self.editor.local = Some(doc);
        }
        crate::ui::view::insert_component(world, entity, self.editor);
        if !world.has::<ScrollConfig>(entity) {
            crate::ui::view::attach_component(
                world,
                entity,
                ScrollConfig {
                    direction: ScrollAxis::Both,
                    elastic: false,
                    keyboard: false,
                    ..ScrollConfig::default()
                },
            );
        }
        if !world.has::<ScrollOffset>(entity) {
            world.insert(entity, ScrollOffset::default());
        }
        if !world.has::<crate::input::event::scroll::VirtualScrollMetrics>(entity) {
            world.insert(
                entity,
                crate::input::event::scroll::VirtualScrollMetrics(scroll_metrics),
            );
        }
        if !world.has::<crate::ui::text_input::TextInputCaret>(entity) {
            world.insert(entity, crate::ui::text_input::TextInputCaret::default());
        }
        if !world.has::<crate::ui::text_input::LiveCaretProvider>(entity) {
            world.insert(
                entity,
                crate::ui::text_input::LiveCaretProvider(live_caret_rect),
            );
        }
        if let Some(style) = self.direct {
            if let Some(node) = world.get_mut::<crate::ui::Widget>(entity) {
                node.claim(self.explicit);
            }
            crate::ui::style::apply_direct(world, entity, style, self.explicit);
        }
        ((self.style, self.properties), self.bindings)
    }
}
