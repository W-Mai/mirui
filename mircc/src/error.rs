//! Compilation diagnostics for `mircc`.

use std::fmt;

use mirvm::error::VerifyError;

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
    /// Front-end diagnostics, already rendered with file:line:col.
    Diagnostics {
        count: usize,
        rendered: String,
    },
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse { file, message } => write!(f, "parse error in `{file}`: {message}"),
            Self::Io { path, message } => write!(f, "I/O error for `{path}`: {message}"),
            Self::Denylist {
                file,
                feature,
                guidance,
            } => write!(
                f,
                "disallowed subset feature `{feature}` in `{file}`: {guidance}"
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
