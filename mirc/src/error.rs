//! Compilation diagnostics for `mirc`.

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
    Encode(String),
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
            Self::Encode(msg) => write!(f, "MIRX encode failed: {msg}"),
        }
    }
}

impl std::error::Error for CompileError {}

impl From<VerifyError> for CompileError {
    fn from(value: VerifyError) -> Self {
        Self::Verify(value)
    }
}
