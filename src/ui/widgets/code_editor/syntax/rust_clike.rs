//! Built-in line-incremental lexers for Rust and C-like languages, plus shared lex helpers.

use alloc::vec::Vec;

use super::{HighlightKind, HighlightSpan, LexState};

#[inline]
pub(super) fn push_span(
    out: &mut Vec<HighlightSpan>,
    start: usize,
    end: usize,
    kind: HighlightKind,
) {
    if start < end {
        out.push(HighlightSpan::new(start, end, kind));
    }
}

#[inline]
pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
pub(super) fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub(super) fn scan_number(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    if i + 1 < bytes.len()
        && bytes[i] == b'0'
        && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
    {
        i += 2;
        while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
            i += 1;
        }
    } else {
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
        if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
        }
        if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
            let mut j = i + 1;
            if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
                j += 1;
            }
            if j < bytes.len() && bytes[j].is_ascii_digit() {
                i = j + 1;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
            }
        }
    }
    // Optional numeric type suffix (e.g. u32, usize, f64, i16).
    while i < bytes.len() && is_ident_continue(bytes[i]) {
        i += 1;
    }
    i
}

// --- Rust Lexer (LexState encoding: bits 0..8 = tag: 0=Normal, 1=BlockComment(depth in bits 8..24), 2=RawString(hashes in bits 8..24), 3=DoubleQuote) ---

const RUST_TAG_NORMAL: u64 = 0;
const RUST_TAG_COMMENT: u64 = 1;
const RUST_TAG_RAW_STR: u64 = 2;
const RUST_TAG_STR: u64 = 3;

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "type", "unsafe", "use", "where",
    "while",
];

const RUST_CONSTANTS: &[&str] = &["true", "false", "None", "Some", "Ok", "Err", "Self"];

const RUST_PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64",
    "u128", "usize", "f32", "f64",
];

pub(super) fn lex_rust_line(
    line: &str,
    state_in: LexState,
    out: &mut Vec<HighlightSpan>,
) -> LexState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut tag = state_in.0 & 0xFF;
    let mut aux = ((state_in.0 >> 8) & 0xFFFF) as usize;

    while i < len {
        match tag {
            RUST_TAG_COMMENT => {
                let start = i;
                while i < len {
                    if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                        aux = aux.saturating_add(1).min(0xFFFF);
                        i += 2;
                    } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        i += 2;
                        aux = aux.saturating_sub(1);
                        if aux == 0 {
                            tag = RUST_TAG_NORMAL;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::Comment);
            }
            RUST_TAG_RAW_STR => {
                let start = i;
                while i < len {
                    if bytes[i] == b'"' {
                        let mut hashes = 0usize;
                        while i + 1 + hashes < len && hashes < aux && bytes[i + 1 + hashes] == b'#'
                        {
                            hashes += 1;
                        }
                        if hashes == aux {
                            i += 1 + hashes;
                            tag = RUST_TAG_NORMAL;
                            aux = 0;
                            break;
                        }
                    }
                    i += 1;
                }
                push_span(out, start, i, HighlightKind::String);
            }
            RUST_TAG_STR => {
                let start = i;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        tag = RUST_TAG_NORMAL;
                        break;
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::String);
            }
            _ => {
                let b = bytes[i];
                if b.is_ascii_whitespace() {
                    i += 1;
                } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                    push_span(out, i, len, HighlightKind::Comment);
                    i = len;
                } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    tag = RUST_TAG_COMMENT;
                    aux = 1;
                    let start = i;
                    i += 2;
                    while i < len {
                        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                            aux = aux.saturating_add(1);
                            i += 2;
                        } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                            i += 2;
                            aux = aux.saturating_sub(1);
                            if aux == 0 {
                                tag = RUST_TAG_NORMAL;
                                break;
                            }
                        } else {
                            i += 1;
                        }
                    }
                    push_span(out, start, i, HighlightKind::Comment);
                } else if b == b'#'
                    && ((i + 1 < len && bytes[i + 1] == b'[')
                        || (i + 2 < len && bytes[i + 1] == b'!' && bytes[i + 2] == b'['))
                {
                    let start = i;
                    let mut depth = 0usize;
                    while i < len {
                        if bytes[i] == b'[' {
                            depth += 1;
                        } else if bytes[i] == b']' {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                i += 1;
                                break;
                            }
                        }
                        i += 1;
                    }
                    push_span(out, start, i, HighlightKind::Attribute);
                } else if (b == b'r' || (b == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
                    && try_rust_raw_string_prefix(bytes, i).is_some()
                {
                    let (body_start, hashes) = try_rust_raw_string_prefix(bytes, i).unwrap();
                    let start = i;
                    i = body_start;
                    tag = RUST_TAG_RAW_STR;
                    aux = hashes;
                    while i < len {
                        if bytes[i] == b'"' {
                            let mut matched = 0usize;
                            while i + 1 + matched < len
                                && matched < aux
                                && bytes[i + 1 + matched] == b'#'
                            {
                                matched += 1;
                            }
                            if matched == aux {
                                i += 1 + matched;
                                tag = RUST_TAG_NORMAL;
                                aux = 0;
                                break;
                            }
                        }
                        i += 1;
                    }
                    push_span(out, start, i, HighlightKind::String);
                } else if b == b'"' || (b == b'b' && i + 1 < len && bytes[i + 1] == b'"') {
                    let start = i;
                    i += if b == b'b' { 2 } else { 1 };
                    tag = RUST_TAG_STR;
                    while i < len {
                        if bytes[i] == b'\\' && i + 1 < len {
                            i += 2;
                        } else if bytes[i] == b'"' {
                            i += 1;
                            tag = RUST_TAG_NORMAL;
                            break;
                        } else {
                            i += 1;
                        }
                    }
                    push_span(out, start, i, HighlightKind::String);
                } else if b == b'\'' {
                    let start = i;
                    // Char literal vs lifetime ('a / 'static).
                    if i + 2 < len && bytes[i + 1] == b'\\' {
                        i += 2;
                        if i < len {
                            i += line[i..].chars().next().map_or(1, char::len_utf8);
                        }
                        while i < len && bytes[i] != b'\'' {
                            i += 1;
                        }
                        if i < len {
                            i += 1;
                        }
                        push_span(out, start, i, HighlightKind::String);
                    } else if i + 1 < len {
                        let rest = &line[i + 1..];
                        let ch_len = rest.chars().next().map_or(1, char::len_utf8);
                        if i + 1 + ch_len < len && bytes[i + 1 + ch_len] == b'\'' {
                            i += 2 + ch_len;
                            push_span(out, start, i, HighlightKind::String);
                        } else if is_ident_start(bytes[i + 1]) {
                            i += 2;
                            while i < len && is_ident_continue(bytes[i]) {
                                i += 1;
                            }
                            push_span(out, start, i, HighlightKind::Attribute);
                        } else {
                            i += 1;
                            push_span(out, start, i, HighlightKind::Punctuation);
                        }
                    } else {
                        i += 1;
                        push_span(out, start, i, HighlightKind::Punctuation);
                    }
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
                    if i < len && bytes[i] == b'!' && bytes.get(i + 1) != Some(&b'=') {
                        i += 1;
                        push_span(out, start, i, HighlightKind::Macro);
                    } else if RUST_KEYWORDS.contains(&word) {
                        push_span(out, start, i, HighlightKind::Keyword);
                    } else if RUST_CONSTANTS.contains(&word) {
                        push_span(out, start, i, HighlightKind::Constant);
                    } else if RUST_PRIMITIVES.contains(&word)
                        || word.bytes().next().is_some_and(|c| c.is_ascii_uppercase())
                    {
                        push_span(out, start, i, HighlightKind::Type);
                    } else if bytes.get(i) == Some(&b'(') {
                        push_span(out, start, i, HighlightKind::Function);
                    }
                } else if b.is_ascii_punctuation() {
                    let kind = match b {
                        b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' => {
                            HighlightKind::Punctuation
                        }
                        _ => HighlightKind::Operator,
                    };
                    push_span(out, i, i + 1, kind);
                    i += 1;
                } else {
                    // Advance one full UTF-8 character safely.
                    let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
            }
        }
    }

    LexState((tag & 0xFF) | ((aux.min(0xFFFF) as u64) << 8))
}

fn try_rust_raw_string_prefix(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut i = start;
    if bytes.get(i) == Some(&b'b') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'r') {
        return None;
    }
    i += 1;
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    if bytes.get(i) == Some(&b'"') {
        Some((i + 1, hashes))
    } else {
        None
    }
}

// --- C-Like Lexer (C / C++ / JS / TS / Go / Java / Zig) ---

const CLIKE_KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "extern",
    "finally",
    "fn",
    "for",
    "from",
    "func",
    "function",
    "go",
    "goto",
    "if",
    "implements",
    "import",
    "in",
    "inline",
    "interface",
    "let",
    "namespace",
    "new",
    "package",
    "private",
    "protected",
    "pub",
    "public",
    "range",
    "return",
    "select",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "throw",
    "try",
    "type",
    "typedef",
    "typename",
    "union",
    "using",
    "var",
    "virtual",
    "void",
    "volatile",
    "while",
    "yield",
];

const CLIKE_CONSTANTS: &[&str] = &[
    "true",
    "false",
    "null",
    "nullptr",
    "nil",
    "undefined",
    "NULL",
];

const CLIKE_TYPES: &[&str] = &[
    "bool", "byte", "char", "double", "f32", "f64", "float", "i8", "i16", "i32", "i64", "int",
    "int8_t", "int16_t", "int32_t", "int64_t", "isize", "long", "number", "short", "signed",
    "size_t", "string", "u8", "u16", "u32", "u64", "uint", "uint8_t", "uint16_t", "uint32_t",
    "uint64_t", "unsigned", "usize",
];

pub(super) fn lex_clike_line(
    line: &str,
    state_in: LexState,
    out: &mut Vec<HighlightSpan>,
) -> LexState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut state = state_in.0; // 0=normal, 1=block_comment, 2=backtick_template

    while i < len {
        if state == 1 {
            let start = i;
            while i < len {
                if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    i += 2;
                    state = 0;
                    break;
                }
                i += 1;
            }
            push_span(out, start, i, HighlightKind::Comment);
        } else if state == 2 {
            let start = i;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                } else if bytes[i] == b'`' {
                    i += 1;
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
            } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                push_span(out, i, len, HighlightKind::Comment);
                i = len;
            } else if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                let start = i;
                i += 2;
                state = 1;
                while i < len {
                    if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        i += 2;
                        state = 0;
                        break;
                    }
                    i += 1;
                }
                push_span(out, start, i, HighlightKind::Comment);
            } else if b == b'#' && bytes[..i].iter().all(u8::is_ascii_whitespace) {
                let start = i;
                i += 1;
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                push_span(out, start, i, HighlightKind::Attribute);
            } else if b == b'"' || b == b'\'' {
                let quote = b;
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if bytes[i] == quote {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                push_span(out, start, i, HighlightKind::String);
            } else if b == b'`' {
                let start = i;
                i += 1;
                state = 2;
                while i < len {
                    if bytes[i] == b'\\' && i + 1 < len {
                        i += 2;
                    } else if bytes[i] == b'`' {
                        i += 1;
                        state = 0;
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
                if CLIKE_KEYWORDS.contains(&word) {
                    push_span(out, start, i, HighlightKind::Keyword);
                } else if CLIKE_CONSTANTS.contains(&word) {
                    push_span(out, start, i, HighlightKind::Constant);
                } else if CLIKE_TYPES.contains(&word)
                    || word.bytes().next().is_some_and(|c| c.is_ascii_uppercase())
                {
                    push_span(out, start, i, HighlightKind::Type);
                } else if bytes.get(i) == Some(&b'(') {
                    push_span(out, start, i, HighlightKind::Function);
                }
            } else if b.is_ascii_punctuation() {
                let kind = match b {
                    b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' => {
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
