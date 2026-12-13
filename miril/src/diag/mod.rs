//! Diagnostics shared by every front-end phase.
//!
//! Each phase pushes into one [`Diagnostics`] collector instead of returning on
//! the first problem. A failed item is given the error type so later phases do
//! not report follow-on errors; code generation only runs when the collector
//! holds no error.

pub mod codes;

use std::fmt;

pub use codes::Code;

/// Index of a source file in a [`SourceMap`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub u32);

/// A half-open range in one source file. Lines and Unicode scalar columns start at one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub file: FileId,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

impl Span {
    /// Synthetic call sites and missing locations have no authored extent.
    pub fn is_empty(self) -> bool {
        self.line == 0 || self.col == 0 || (self.line, self.col) >= (self.end_line, self.end_col)
    }

    /// Position of a token span inside `file`.
    pub fn of(file: FileId, span: proc_macro2::Span) -> Self {
        let start = span.start();
        let end = span.end();
        Self {
            file,
            line: start.line as u32,
            col: start.column as u32 + 1,
            end_line: end.line as u32,
            end_col: end.column as u32 + 1,
        }
    }

    /// Source range of a syntax node.
    pub fn of_node(file: FileId, node: &impl syn::spanned::Spanned) -> Self {
        Self::of(file, node.span())
    }
}

/// Files that took part in one compilation.
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    files: Vec<String>,
}

impl SourceMap {
    pub fn add(&mut self, path: impl Into<String>) -> FileId {
        self.files.push(path.into());
        FileId(self.files.len() as u32 - 1)
    }

    pub fn path(&self, file: FileId) -> &str {
        self.files
            .get(file.0 as usize)
            .map(String::as_str)
            .unwrap_or("<unknown>")
    }

    /// All source paths recorded in load order.
    pub fn files(&self) -> &[String] {
        &self.files
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

/// One diagnostic: location, code, message, notes and a suggested alternative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub span: Span,
    pub code: Code,
    pub message: String,
    pub notes: Vec<String>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn error(code: Code, span: Span, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            span,
            code,
            message: message.into(),
            notes: Vec::new(),
            help: code.default_help().map(str::to_string),
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Render as `file:line:col: error[CODE]: message` plus note / help lines.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = format!(
            "{}:{}:{}: {}[{}]: {}",
            sources.path(self.span.file),
            self.span.line,
            self.span.col,
            match self.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            },
            self.code.as_str(),
            self.message
        );
        for note in &self.notes {
            out.push_str("\n  = note: ");
            out.push_str(note);
        }
        if let Some(help) = &self.help {
            out.push_str("\n  = help: ");
            out.push_str(help);
        }
        out
    }
}

/// Collector shared by all phases.
#[derive(Clone, Debug, Default)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn push(&mut self, diag: Diagnostic) {
        if !self.items.contains(&diag) {
            self.items.push(diag);
        }
    }

    pub fn error(&mut self, code: Code, span: Span, message: impl Into<String>) {
        self.push(Diagnostic::error(code, span, message));
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn extend(&mut self, other: Diagnostics) {
        for diag in other.items {
            self.push(diag);
        }
    }

    /// Diagnostics sorted by file, line and column.
    pub fn sorted(&self) -> Vec<&Diagnostic> {
        let mut out: Vec<_> = self.items.iter().collect();
        out.sort_by_key(|d| (d.span, d.code));
        out
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter()
    }

    pub fn codes(&self) -> Vec<Code> {
        self.sorted().into_iter().map(|d| d.code).collect()
    }

    /// All diagnostics sorted by position, followed by a summary line.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = String::new();
        for diag in self.sorted() {
            out.push_str(&diag.render(sources));
            out.push('\n');
        }
        let errors = self.error_count();
        if errors > 0 {
            out.push_str(&format!(
                "error: aborting due to {errors} previous error{}\n",
                if errors == 1 { "" } else { "s" }
            ));
        }
        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {}", self.code.as_str(), self.message)
    }
}
