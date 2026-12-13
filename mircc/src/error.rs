//! Compilation diagnostics for `mircc`.

use std::fmt;

use mirvm::error::VerifyError;

/// Structured source diagnostic for editors, LSPs, and CLI JSON output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructuredDiagnostic {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub severity: &'static str,
    pub code: String,
    pub message: String,
    pub notes: Vec<String>,
    pub help: Option<String>,
}

#[derive(Debug)]
pub enum CompileError {
    Parse {
        file: String,
        message: String,
    },
    Io {
        path: String,
        message: String,
    },
    Denylist {
        file: String,
        line: u32,
        col: u32,
        feature: &'static str,
        guidance: &'static str,
    },
    Unsupported {
        detail: String,
    },
    UndefinedSymbol {
        name: String,
    },
    TypeMismatch {
        detail: String,
    },
    Verify(VerifyError),
    /// Front-end diagnostics, already rendered with file:line:col and structured records.
    Diagnostics {
        count: usize,
        rendered: String,
        items: Vec<StructuredDiagnostic>,
    },
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse { file, message } => write!(f, "parse error in `{file}`: {message}"),
            Self::Io { path, message } => write!(f, "I/O error for `{path}`: {message}"),
            Self::Denylist {
                file,
                line,
                col,
                feature,
                guidance,
            } => write!(
                f,
                "disallowed subset feature `{feature}` in `{file}:{line}:{col}`: {guidance}"
            ),
            Self::Unsupported { detail } => write!(f, "unsupported construct: {detail}"),
            Self::UndefinedSymbol { name } => write!(f, "undefined symbol `{name}`"),
            Self::TypeMismatch { detail } => write!(f, "type mismatch: {detail}"),
            Self::Verify(err) => write!(f, "bytecode self-verification failed: {err:?}"),
            Self::Diagnostics { rendered, .. } => f.write_str(rendered.trim_end()),
        }
    }
}

impl CompileError {
    /// Structured diagnostics suitable for editor squiggles, hover popups, and JSON export.
    pub fn structured_diagnostics(&self) -> Vec<StructuredDiagnostic> {
        match self {
            Self::Diagnostics { items, .. } if !items.is_empty() => items.clone(),
            Self::Parse { file, message } => vec![StructuredDiagnostic {
                file: file.clone(),
                line: 1,
                col: 1,
                severity: "error",
                code: "PARSE".to_string(),
                message: message.clone(),
                notes: Vec::new(),
                help: None,
            }],
            Self::Denylist {
                file,
                line,
                col,
                feature,
                guidance,
            } => vec![StructuredDiagnostic {
                file: file.clone(),
                line: *line,
                col: *col,
                severity: "error",
                code: "SUBSET".to_string(),
                message: format!("disallowed subset feature `{feature}`"),
                notes: Vec::new(),
                help: Some((*guidance).to_string()),
            }],
            other => {
                let text = other.to_string();
                let (line, col) = extract_line_col(&text).unwrap_or((1, 1));
                vec![StructuredDiagnostic {
                    file: "lib.rs".to_string(),
                    line,
                    col,
                    severity: "error",
                    code: "COMPILE".to_string(),
                    message: text,
                    notes: Vec::new(),
                    help: None,
                }]
            }
        }
    }

    /// Append the source position of `span` to a diagnostic that has none yet.
    pub(crate) fn at(mut self, span: proc_macro2::Span, module: &str) -> Self {
        let start = span.start();
        if start.line != 0
            && let Self::UndefinedSymbol { name } = &self
        {
            self = Self::Unsupported {
                detail: format!("undefined symbol `{name}`"),
            };
        }
        if let Self::Unsupported { detail }
        | Self::TypeMismatch { detail }
        | Self::Parse {
            message: detail, ..
        } = &mut self
            && start.line != 0
            && !detail.contains(" (line ")
        {
            use fmt::Write;
            let _ = write!(detail, " (line {}, column {}", start.line, start.column + 1);
            if !module.is_empty() {
                let _ = write!(detail, " in module `{module}`");
            }
            detail.push(')');
        }
        self
    }
}

impl std::error::Error for CompileError {}

impl From<VerifyError> for CompileError {
    fn from(value: VerifyError) -> Self {
        Self::Verify(value)
    }
}

fn extract_line_col(msg: &str) -> Option<(u32, u32)> {
    let idx = msg.find("(line ")?;
    let rest = &msg[idx + 6..];
    let comma = rest.find(", column ")?;
    let line = rest[..comma].trim().parse::<u32>().ok()?;
    let col_rest = &rest[comma + 9..];
    let col_digits: String = col_rest
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let col = col_digits.parse::<u32>().ok().unwrap_or(1);
    Some((line, col))
}
