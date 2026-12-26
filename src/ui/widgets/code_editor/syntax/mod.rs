//! Pluggable, zero-allocation line-incremental syntax highlighting seam and built-in
//! zero-dependency lexers (`no_std + alloc`).

use alloc::vec::Vec;

use crate::ui::theme::{ColorToken, Theme, ThemedColor, WidgetState};
use crate::ui::widgets::text::TextStyle;

mod rust_clike;
mod script_markup;

use rust_clike::{lex_clike_line, lex_rust_line};
use script_markup::{
    lex_diff_line, lex_json_line, lex_markdown_line, lex_python_line, lex_toml_line,
};

/// Opaque 64-bit lexer state carried across line boundaries with **0 heap allocations**.
///
/// Fits multi-line block comment nesting depth, Rust raw-string `#` delimiter counts,
/// triple-quoted string modes, Markdown fence delimiters, and template literal states.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LexState(pub u64);

/// Semantic syntax highlight category mapped automatically onto [`Theme`] via [`SyntaxTheme`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HighlightKind {
    #[default]
    Plain = 0,
    Keyword = 1,
    Type = 2,
    Function = 3,
    String = 4,
    Number = 5,
    Comment = 6,
    Operator = 7,
    Punctuation = 8,
    Macro = 9,
    Attribute = 10,
    Constant = 11,
    Variable = 12,
    Property = 13,
    Heading = 14,
    Added = 15,
    Removed = 16,
    Changed = 17,
}

impl HighlightKind {
    pub(crate) const COUNT: usize = 18;

    /// Dense table index (`0..18`) for this highlight category.
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Highlighted UTF-8 byte range within one logical line (relative to line start, excluding `\n`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: u32,
    pub end: u32,
    pub kind: HighlightKind,
}

impl HighlightSpan {
    /// Create a highlight span covering line-relative UTF-8 bytes `start..end`.
    #[inline]
    pub const fn new(start: usize, end: usize, kind: HighlightKind) -> Self {
        Self {
            start: start as u32,
            end: end as u32,
            kind,
        }
    }
}

/// Resolved foreground colour token and text emphasis for one [`HighlightKind`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxStyle {
    pub color: ThemedColor,
    pub style: TextStyle,
}

impl SyntaxStyle {
    /// Pair an explicit [`ThemedColor`] with text emphasis.
    #[inline]
    pub const fn new(color: ThemedColor, style: TextStyle) -> Self {
        Self { color, style }
    }

    /// Pair a semantic [`ColorToken`] with text emphasis.
    #[inline]
    pub const fn token(token: ColorToken, style: TextStyle) -> Self {
        Self {
            color: ThemedColor::Token(token),
            style,
        }
    }
}

/// Complete colour/style mapping for all [`HighlightKind`] categories.
///
/// Defaults derive purely from semantic [`ColorToken`]s so switching [`Theme::dark`],
/// [`Theme::light`], [`Theme::ansi16`], or [`Theme::monochrome`] updates highlighting cleanly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyntaxTheme {
    styles: [SyntaxStyle; HighlightKind::COUNT],
}

impl Default for SyntaxTheme {
    fn default() -> Self {
        Self::themed()
    }
}

impl SyntaxTheme {
    /// Theme-adaptive default mapping using semantic [`ColorToken`]s (automatically follows
    /// dark, light, ANSI-16, and monochrome themes).
    #[must_use]
    pub const fn themed() -> Self {
        use ColorToken::*;
        let mut styles = [SyntaxStyle::token(OnSurface, TextStyle::PLAIN); HighlightKind::COUNT];
        styles[HighlightKind::Plain.index()] = SyntaxStyle::token(OnSurface, TextStyle::PLAIN);
        styles[HighlightKind::Keyword.index()] = SyntaxStyle::token(Primary, TextStyle::BOLD);
        styles[HighlightKind::Type.index()] = SyntaxStyle::token(Secondary, TextStyle::PLAIN);
        styles[HighlightKind::Function.index()] = SyntaxStyle::token(Focus, TextStyle::PLAIN);
        styles[HighlightKind::String.index()] = SyntaxStyle::token(Success, TextStyle::PLAIN);
        styles[HighlightKind::Number.index()] = SyntaxStyle::token(Tertiary, TextStyle::PLAIN);
        styles[HighlightKind::Comment.index()] =
            SyntaxStyle::token(OnSurfaceVariant, TextStyle::ITALIC);
        styles[HighlightKind::Operator.index()] = SyntaxStyle::token(Secondary, TextStyle::PLAIN);
        styles[HighlightKind::Punctuation.index()] =
            SyntaxStyle::token(OnSurfaceVariant, TextStyle::PLAIN);
        styles[HighlightKind::Macro.index()] = SyntaxStyle::token(Tertiary, TextStyle::BOLD);
        styles[HighlightKind::Attribute.index()] =
            SyntaxStyle::token(OnSurfaceVariant, TextStyle::BOLD);
        styles[HighlightKind::Constant.index()] = SyntaxStyle::token(Tertiary, TextStyle::BOLD);
        styles[HighlightKind::Variable.index()] = SyntaxStyle::token(OnSurface, TextStyle::PLAIN);
        styles[HighlightKind::Property.index()] = SyntaxStyle::token(Secondary, TextStyle::PLAIN);
        styles[HighlightKind::Heading.index()] = SyntaxStyle::token(Primary, TextStyle::BOLD);
        styles[HighlightKind::Added.index()] = SyntaxStyle::token(Success, TextStyle::PLAIN);
        styles[HighlightKind::Removed.index()] = SyntaxStyle::token(Error, TextStyle::PLAIN);
        styles[HighlightKind::Changed.index()] = SyntaxStyle::token(Tertiary, TextStyle::PLAIN);
        Self { styles }
    }

    /// Override the colour and emphasis for a specific [`HighlightKind`].
    #[must_use]
    pub fn with_kind(
        mut self,
        kind: HighlightKind,
        color: impl Into<ThemedColor>,
        style: TextStyle,
    ) -> Self {
        self.styles[kind.index()] = SyntaxStyle::new(color.into(), style);
        self
    }

    /// Look up the configured [`SyntaxStyle`] for `kind`.
    #[inline]
    #[must_use]
    pub const fn style_for(&self, kind: HighlightKind) -> SyntaxStyle {
        self.styles[kind.index()]
    }

    /// Resolve `kind` against `theme` and `state` into concrete colour and glyph styling.
    #[inline]
    #[must_use]
    pub fn resolve(
        &self,
        kind: HighlightKind,
        theme: &Theme,
        state: WidgetState,
    ) -> (crate::types::Color, crate::render::GlyphStyle) {
        let s = self.styles[kind.index()];
        (
            s.color.resolve_in(theme, state),
            s.style.resolve_in(theme, state),
        )
    }
}

/// Pluggable syntax highlighter driving [`super::CodeEditor`] token colouring.
///
/// Designed to support both zero-allocation stateful line lexers (O(changed lines) with
/// [`LexState`] convergence early-stop) and full external incremental parsers (such as
/// `tree-sitter` or LSP semantic tokens) via [`Self::on_edits`].
pub trait SyntaxHighlighter: 'static {
    /// Optional notification invoked when the bound [`super::TextDocument`] changes.
    /// `deltas == None` signals a full document reset or >16 edits since the last sync.
    fn on_edits(
        &mut self,
        _doc: crate::ui::widgets::TextSlice<'_>,
        _deltas: Option<crate::ui::widgets::TextEditDeltas>,
    ) {
    }

    /// Highlight 0-based `line` (`line_text` excludes trailing `\n`/`\r\n`) starting from
    /// `state_in`, appending sorted non-overlapping spans into caller-owned `out` and returning
    /// the [`LexState`] at end-of-line.
    fn highlight_line(
        &self,
        line: usize,
        line_text: &str,
        state_in: LexState,
        out: &mut Vec<HighlightSpan>,
    ) -> LexState;

    /// Optional single-line comment prefix (e.g. `"//"` or `"#"`) used by `ToggleLineComment`.
    fn line_comment_prefix(&self) -> Option<&'static str> {
        None
    }
}

/// Built-in zero-dependency syntax languages included in `mirui`.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SyntaxLanguage {
    #[default]
    Plain,
    Rust,
    CLike,
    Python,
    Json,
    Toml,
    Markdown,
    Diff,
}

impl SyntaxLanguage {
    /// Default single-line comment prefix for this language (used by `ToggleLineComment`).
    #[inline]
    #[must_use]
    pub const fn comment_prefix(self) -> Option<&'static str> {
        match self {
            Self::Rust | Self::CLike => Some("//"),
            Self::Python | Self::Toml => Some("#"),
            Self::Plain | Self::Json | Self::Markdown | Self::Diff => None,
        }
    }
}

impl SyntaxHighlighter for SyntaxLanguage {
    fn highlight_line(
        &self,
        _line: usize,
        line_text: &str,
        state_in: LexState,
        out: &mut Vec<HighlightSpan>,
    ) -> LexState {
        match *self {
            Self::Plain => LexState(0),
            Self::Rust => lex_rust_line(line_text, state_in, out),
            Self::CLike => lex_clike_line(line_text, state_in, out),
            Self::Python => lex_python_line(line_text, state_in, out),
            Self::Json => lex_json_line(line_text, state_in, out),
            Self::Toml => lex_toml_line(line_text, state_in, out),
            Self::Markdown => lex_markdown_line(line_text, state_in, out),
            Self::Diff => lex_diff_line(line_text, out),
        }
    }

    fn line_comment_prefix(&self) -> Option<&'static str> {
        self.comment_prefix()
    }
}
