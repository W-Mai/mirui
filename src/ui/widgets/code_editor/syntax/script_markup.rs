//! Built-in line-incremental lexers for Python, JSON, TOML, Markdown, and unified Diff.

use alloc::vec::Vec;

use super::rust_clike::{is_ident_continue, is_ident_start, push_span, scan_number};
use super::{HighlightKind, HighlightSpan, LexState};

// --- Python Lexer (state: 0=normal, 1=""" triple double, 2=''' triple single) ---

const PY_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del",
    "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with",
    "yield",
];

const PY_CONSTANTS: &[&str] = &["True", "False", "None", "self", "cls"];

pub(super) fn lex_python_line(
    line: &str,
    state_in: LexState,
    out: &mut Vec<HighlightSpan>,
) -> LexState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut state = state_in.0;

    while i < len {
        if state == 1 || state == 2 {
            let q = if state == 1 { b'"' } else { b'\'' };
            let start = i;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if i + 2 < len && bytes[i] == q && bytes[i + 1] == q && bytes[i + 2] == q {
                    i += 3;
                    state = 0;
                    break;
                } else {
                    i += 1;
                }
            }
            push_span(out, start, i, HighlightKind::String);
        } else {
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                i += 1;
            } else if b == b'#' {
                push_span(out, i, len, HighlightKind::Comment);
                i = len;
            } else if b == b'@' && bytes[..i].iter().all(u8::is_ascii_whitespace) {
                let start = i;
                i += 1;
                while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'.') {
                    i += 1;
                }
                push_span(out, start, i, HighlightKind::Attribute);
            } else if (b == b'"' || b == b'\'')
                && i + 2 < len
                && bytes[i + 1] == b
                && bytes[i + 2] == b
            {
                let start = i;
                let q = b;
                i += 3;
                state = if q == b'"' { 1 } else { 2 };
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if i + 2 < len && bytes[i] == q && bytes[i + 1] == q && bytes[i + 2] == q
                    {
                        i += 3;
                        state = 0;
                        break;
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::String);
            } else if b == b'"' || b == b'\'' {
                let q = b;
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if bytes[i] == q {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::String);
            } else if b.is_ascii_digit() {
                let start = i;
                i = scan_number(bytes, i);
                push_span(out, start, i, HighlightKind::Number);
            } else if is_ident_start(b) {
                let start = i;
                i += 1;
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                let word = &line[start..i];
                if PY_KEYWORDS.contains(&word) {
                    push_span(out, start, i, HighlightKind::Keyword);
                } else if PY_CONSTANTS.contains(&word) {
                    push_span(out, start, i, HighlightKind::Constant);
                } else if bytes.get(i) == Some(&b'(') {
                    push_span(out, start, i, HighlightKind::Function);
                } else if word.bytes().next().is_some_and(|c| c.is_ascii_uppercase()) {
                    push_span(out, start, i, HighlightKind::Type);
                }
            } else if b.is_ascii_punctuation() {
                let kind = match b {
                    b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b':' => {
                        HighlightKind::Punctuation
                    }
                    _ => HighlightKind::Operator,
                };
                push_span(out, i, i + 1, kind);
                i += 1;
            } else {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
    }
    LexState(state)
}

// --- JSON Lexer ---

pub(super) fn lex_json_line(
    line: &str,
    _state_in: LexState,
    out: &mut Vec<HighlightSpan>,
) -> LexState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'"' {
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            let mut look = i;
            while look < len && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let kind = if bytes.get(look) == Some(&b':') {
                HighlightKind::Property
            } else {
                HighlightKind::String
            };
            push_span(out, start, i, kind);
        } else if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit())
        {
            let start = i;
            if b == b'-' {
                i += 1;
            }
            i = scan_number(bytes, i);
            push_span(out, start, i, HighlightKind::Number);
        } else if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = &line[start..i];
            if matches!(word, "true" | "false" | "null") {
                push_span(out, start, i, HighlightKind::Constant);
            }
        } else if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            push_span(out, i, i + 1, HighlightKind::Punctuation);
            i += 1;
        } else {
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        }
    }
    LexState(0)
}

// --- TOML Lexer ---

pub(super) fn lex_toml_line(
    line: &str,
    state_in: LexState,
    out: &mut Vec<HighlightSpan>,
) -> LexState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut state = state_in.0; // 0=normal, 1=""" multi-line

    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if state == 0 && i < len && bytes[i] == b'[' {
        // Section header `[package]` or `[[example]]`
        let start = i;
        while i < len && bytes[i] != b'#' {
            i += 1;
        }
        push_span(out, start, i, HighlightKind::Heading);
        if i < len && bytes[i] == b'#' {
            push_span(out, i, len, HighlightKind::Comment);
        }
        return LexState(0);
    }

    let mut seen_eq = false;
    while i < len {
        if state == 1 {
            let start = i;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if i + 2 < len
                    && bytes[i] == b'"'
                    && bytes[i + 1] == b'"'
                    && bytes[i + 2] == b'"'
                {
                    i += 3;
                    state = 0;
                    break;
                } else {
                    i += 1;
                }
            }
            push_span(out, start, i, HighlightKind::String);
        } else if state == 2 {
            let start = i;
            while i < len {
                if i + 2 < len
                    && bytes[i] == b'\''
                    && bytes[i + 1] == b'\''
                    && bytes[i + 2] == b'\''
                {
                    i += 3;
                    state = 0;
                    break;
                }
                i += 1;
            }
            push_span(out, start, i, HighlightKind::String);
        } else {
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                i += 1;
            } else if b == b'#' {
                push_span(out, i, len, HighlightKind::Comment);
                i = len;
            } else if b == b'=' {
                seen_eq = true;
                push_span(out, i, i + 1, HighlightKind::Operator);
                i += 1;
            } else if b == b'"' && i + 2 < len && bytes[i + 1] == b'"' && bytes[i + 2] == b'"' {
                let start = i;
                i += 3;
                state = 1;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if i + 2 < len
                        && bytes[i] == b'"'
                        && bytes[i + 1] == b'"'
                        && bytes[i + 2] == b'"'
                    {
                        i += 3;
                        state = 0;
                        break;
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::String);
            } else if b == b'\'' && i + 2 < len && bytes[i + 1] == b'\'' && bytes[i + 2] == b'\'' {
                let start = i;
                i += 3;
                state = 2;
                while i < len {
                    if i + 2 < len
                        && bytes[i] == b'\''
                        && bytes[i + 1] == b'\''
                        && bytes[i + 2] == b'\''
                    {
                        i += 3;
                        state = 0;
                        break;
                    }
                    i += 1;
                }
                push_span(out, start, i, HighlightKind::String);
            } else if b == b'"' || b == b'\'' {
                let q = b;
                let start = i;
                i += 1;
                while i < len {
                    if q == b'"' && bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if bytes[i] == q {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::String);
            } else if seen_eq
                && (b.is_ascii_digit()
                    || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit()))
            {
                let start = i;
                if b == b'-' {
                    i += 1;
                }
                i = scan_number(bytes, i);
                push_span(out, start, i, HighlightKind::Number);
            } else if is_ident_start(b) || b == b'-' {
                let start = i;
                i += 1;
                while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'-') {
                    i += 1;
                }
                let word = &line[start..i];
                if !seen_eq {
                    push_span(out, start, i, HighlightKind::Property);
                } else if matches!(word, "true" | "false") {
                    push_span(out, start, i, HighlightKind::Constant);
                }
            } else if b.is_ascii_punctuation() {
                push_span(out, i, i + 1, HighlightKind::Punctuation);
                i += 1;
            } else {
                let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                i += ch_len;
            }
        }
    }
    LexState(state)
}

// --- Markdown Lexer (state: 0=normal, 1=``` fence, 2=~~~ fence) ---

pub(super) fn lex_markdown_line(
    line: &str,
    state_in: LexState,
    out: &mut Vec<HighlightSpan>,
) -> LexState {
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") {
        push_span(out, 0, line.len(), HighlightKind::Attribute);
        return match state_in.0 {
            0 => LexState(1),
            1 => LexState(0),
            other => LexState(other),
        };
    }
    if trimmed.starts_with("~~~") {
        push_span(out, 0, line.len(), HighlightKind::Attribute);
        return match state_in.0 {
            0 => LexState(2),
            2 => LexState(0),
            other => LexState(other),
        };
    }
    if state_in.0 == 1 || state_in.0 == 2 {
        push_span(out, 0, line.len(), HighlightKind::String);
        return state_in;
    }
    if trimmed.starts_with('#') {
        push_span(out, 0, line.len(), HighlightKind::Heading);
        return LexState(0);
    }
    if trimmed.starts_with('>') {
        push_span(out, 0, line.len(), HighlightKind::Comment);
        return LexState(0);
    }
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'`' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'`' {
                i += 1;
            }
            if i < len {
                i += 1;
            }
            push_span(out, start, i, HighlightKind::String);
        } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'*') {
                i += 1;
            }
            if i + 1 < len {
                i += 2;
            } else {
                // Consume the trailing byte cleanly so `i` never lands mid-UTF-8 character.
                i = len;
            }
            push_span(out, start, i, HighlightKind::Keyword);
        } else {
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        }
    }
    LexState(0)
}

// --- Unified Diff Lexer ---

pub(super) fn lex_diff_line(line: &str, out: &mut Vec<HighlightSpan>) -> LexState {
    if line.starts_with("@@") {
        push_span(out, 0, line.len(), HighlightKind::Heading);
    } else if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") {
        push_span(out, 0, line.len(), HighlightKind::Attribute);
    } else if line.starts_with('+') {
        push_span(out, 0, line.len(), HighlightKind::Added);
    } else if line.starts_with('-') {
        push_span(out, 0, line.len(), HighlightKind::Removed);
    } else if line.starts_with("index ") {
        push_span(out, 0, line.len(), HighlightKind::Comment);
    }
    LexState(0)
}
