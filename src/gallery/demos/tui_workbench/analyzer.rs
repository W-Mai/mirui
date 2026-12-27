//! Lightweight live Rust tokenizer, symbol extractor, diagnostics, and diff gutter markers.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use alloc::collections::BTreeMap as HashMap;

use crate::prelude::*;

use super::data::SAMPLE_RUST_SOURCE;

#[derive(Clone, Copy, PartialEq, Eq)]
enum MiniTokKind {
    Ident,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Dot,
    ColonColon,
    Colon,
    Bang,
    Arrow,
    Eq,
    Comma,
    Semi,
    Other,
}

#[derive(Clone, Copy)]
struct MiniTok {
    kind: MiniTokKind,
    start: usize,
    end: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct AnalyzedSymbol {
    pub(crate) kind: &'static str,
    pub(crate) name: String,
    pub(crate) ty: String,
    pub(crate) detail: String,
    pub(crate) line: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CompletionCandidate {
    pub(crate) kind: &'static str,
    pub(crate) label: String,
    pub(crate) insert: String,
    pub(crate) detail: String,
}

#[derive(Clone, Debug)]
pub(crate) struct CompletionResult {
    pub(crate) trigger: String,
    pub(crate) replace_start: usize,
    pub(crate) replace_end: usize,
    pub(crate) items: Vec<CompletionCandidate>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RustAnalysis {
    pub(crate) symbols: Vec<AnalyzedSymbol>,
    pub(crate) diagnostics: Vec<CodeDiagnostic>,
    pub(crate) gutter_marks: Vec<GutterMark>,
    pub(crate) fn_count: u16,
    pub(crate) var_count: u16,
    pub(crate) error_count: u16,
    pub(crate) warning_count: u16,
}

pub(crate) fn clamp_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

pub(crate) fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

pub(crate) fn is_ident_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn is_rust_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}

pub(crate) fn byte_to_line_col(src: &str, byte: usize) -> (usize, usize) {
    let clamped = clamp_char_boundary(src, byte);
    let prefix = &src[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |i| i + 1);
    (line, clamped - line_start)
}

fn scan_rust_tokens(src: &str) -> Vec<MiniTok> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut out = Vec::with_capacity(128);

    while i < len {
        let b = bytes[i];
        // Line comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Nested block comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < len && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                i = len;
            }
            continue;
        }
        // Raw string r#"..."#
        if b == b'r' {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < len && bytes[j] == b'"' && (hashes > 0 || (i + 1 < len && bytes[i + 1] == b'"'))
            {
                i = j + 1;
                while i < len {
                    if bytes[i] == b'"' {
                        let mut h = 0usize;
                        while h < hashes && i + 1 + h < len && bytes[i + 1 + h] == b'#' {
                            h += 1;
                        }
                        if h == hashes {
                            i += 1 + hashes;
                            break;
                        }
                    }
                    i += 1;
                }
                continue;
            }
        }
        // Normal string literal
        if b == b'"' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Char literal (avoid lifetimes like `'a`)
        if b == b'\'' {
            if i + 2 < len && bytes[i + 1] == b'\\' {
                let mut j = i + 3;
                while j < len && bytes[j] != b'\'' && bytes[j] != b'\n' && j - i < 12 {
                    j += 1;
                }
                if j < len && bytes[j] == b'\'' {
                    i = j + 1;
                    continue;
                }
            } else if i + 2 < len {
                let ch = src[i + 1..].chars().next();
                if let Some(c) = ch {
                    let after = i + 1 + c.len_utf8();
                    if after < len && bytes[after] == b'\'' {
                        i = after + 1;
                        continue;
                    }
                }
            }
        }
        // Whitespace
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Identifier / keyword
        let ch = src[i..].chars().next().unwrap_or(' ');
        if is_ident_start(ch) {
            let start = i;
            i += ch.len_utf8();
            while i < len {
                let next = src[i..].chars().next().unwrap_or(' ');
                if is_ident_continue(next) {
                    i += next.len_utf8();
                } else {
                    break;
                }
            }
            out.push(MiniTok {
                kind: MiniTokKind::Ident,
                start,
                end: i,
            });
            continue;
        }
        // Multi-char punctuation
        if b == b':' && i + 1 < len && bytes[i + 1] == b':' {
            out.push(MiniTok {
                kind: MiniTokKind::ColonColon,
                start: i,
                end: i + 2,
            });
            i += 2;
            continue;
        }
        if b == b'-' && i + 1 < len && bytes[i + 1] == b'>' {
            out.push(MiniTok {
                kind: MiniTokKind::Arrow,
                start: i,
                end: i + 2,
            });
            i += 2;
            continue;
        }
        let kind = match b {
            b'(' => MiniTokKind::LParen,
            b')' => MiniTokKind::RParen,
            b'{' => MiniTokKind::LBrace,
            b'}' => MiniTokKind::RBrace,
            b'[' => MiniTokKind::LBracket,
            b']' => MiniTokKind::RBracket,
            b'.' => MiniTokKind::Dot,
            b':' => MiniTokKind::Colon,
            b'!' => MiniTokKind::Bang,
            b'=' => MiniTokKind::Eq,
            b',' => MiniTokKind::Comma,
            b';' => MiniTokKind::Semi,
            _ => MiniTokKind::Other,
        };
        let step = ch.len_utf8().max(1);
        out.push(MiniTok {
            kind,
            start: i,
            end: i + step,
        });
        i += step;
    }
    out
}

fn infer_var_type(src: &str, init_slice: &str) -> String {
    let trimmed = init_slice.trim();
    if trimmed.starts_with('"') || trimmed.starts_with("r#\"") {
        String::from("&str")
    } else if trimmed.starts_with("String::") || trimmed.starts_with("format!(") {
        String::from("String")
    } else if trimmed.starts_with("Fixed::") {
        String::from("Fixed")
    } else if trimmed.ends_with("usize") {
        String::from("usize")
    } else if trimmed.ends_with("i32") {
        String::from("i32")
    } else if trimmed.ends_with("f32") {
        String::from("f32")
    } else if trimmed == "true" || trimmed == "false" {
        String::from("bool")
    } else if trimmed.starts_with("vec![") || trimmed.starts_with("Vec::") {
        String::from("Vec<_>")
    } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        let _ = src;
        String::from("i32")
    } else {
        String::from("_")
    }
}

pub(crate) fn analyze_rust_source(src: &str) -> RustAnalysis {
    let tokens = scan_rust_tokens(src);
    let mut analysis = RustAnalysis::default();
    let mut defined_fns: Vec<String> = Vec::new();
    let mut ident_counts: HashMap<&str, usize> = HashMap::new();

    for tok in &tokens {
        if tok.kind == MiniTokKind::Ident {
            let word = &src[tok.start..tok.end];
            *ident_counts.entry(word).or_insert(0) += 1;
        }
    }

    // 1. Delimiter balance check
    let mut delim_stack: Vec<(MiniTokKind, usize, usize)> = Vec::new();
    for tok in &tokens {
        match tok.kind {
            MiniTokKind::LParen | MiniTokKind::LBrace | MiniTokKind::LBracket => {
                delim_stack.push((tok.kind, tok.start, tok.end));
            }
            MiniTokKind::RParen | MiniTokKind::RBrace | MiniTokKind::RBracket => {
                let expected = match tok.kind {
                    MiniTokKind::RParen => MiniTokKind::LParen,
                    MiniTokKind::RBrace => MiniTokKind::LBrace,
                    _ => MiniTokKind::LBracket,
                };
                if delim_stack.last().is_some_and(|(k, _, _)| *k == expected) {
                    delim_stack.pop();
                } else {
                    analysis.diagnostics.push(CodeDiagnostic::error(
                        tok.start..tok.end,
                        "unexpected closing delimiter",
                    ));
                }
            }
            _ => {}
        }
    }
    for (_, start, end) in delim_stack {
        analysis
            .diagnostics
            .push(CodeDiagnostic::error(start..end, "unclosed delimiter"));
    }

    // 2. Symbol extraction: fn + params, let bindings, for bindings, struct/enum/const
    let mut idx = 0usize;
    while idx < tokens.len() {
        let tok = tokens[idx];
        if tok.kind != MiniTokKind::Ident {
            idx += 1;
            continue;
        }
        let word = &src[tok.start..tok.end];

        if word == "fn" && idx + 1 < tokens.len() && tokens[idx + 1].kind == MiniTokKind::Ident {
            let name_tok = tokens[idx + 1];
            let name = String::from(&src[name_tok.start..name_tok.end]);
            defined_fns.push(name.clone());
            let (line, _) = byte_to_line_col(src, name_tok.start);

            // Capture parameter list and optional return type.
            let mut sig = String::from("()");
            let mut p = idx + 2;
            if p < tokens.len() && tokens[p].kind == MiniTokKind::LParen {
                let lp_start = tokens[p].start;
                let mut depth = 1usize;
                let mut rp_idx = p;
                p += 1;
                while p < tokens.len() && depth > 0 {
                    match tokens[p].kind {
                        MiniTokKind::LParen => depth += 1,
                        MiniTokKind::RParen => {
                            depth -= 1;
                            if depth == 0 {
                                rp_idx = p;
                            }
                        }
                        _ => {}
                    }
                    p += 1;
                }
                if rp_idx > idx + 2 {
                    let params_raw = src[lp_start..tokens[rp_idx].end].trim();
                    sig = String::from(params_raw);
                    // Parse `param: Type` entries inside `(...)`.
                    let inner = &src[lp_start + 1..tokens[rp_idx].start];
                    for part in inner.split(',') {
                        if let Some((lhs, rhs)) = part.split_once(':') {
                            let pname = lhs
                                .split_whitespace()
                                .last()
                                .unwrap_or("")
                                .trim_start_matches('&');
                            let pty = rhs.trim();
                            if !pname.is_empty()
                                && !is_rust_keyword(pname)
                                && pname.chars().next().is_some_and(is_ident_start)
                            {
                                analysis.symbols.push(AnalyzedSymbol {
                                    kind: "arg",
                                    name: String::from(pname),
                                    ty: String::from(pty),
                                    detail: format!(": {pty}"),
                                    line,
                                });
                                analysis.var_count = analysis.var_count.saturating_add(1);
                            }
                        }
                    }
                }
                if p < tokens.len() && tokens[p].kind == MiniTokKind::Arrow {
                    let ret_start = tokens[p].start;
                    let mut r = p + 1;
                    while r < tokens.len()
                        && !matches!(tokens[r].kind, MiniTokKind::LBrace | MiniTokKind::Semi)
                    {
                        r += 1;
                    }
                    let ret_end = if r < tokens.len() {
                        tokens[r].start
                    } else {
                        src.len()
                    };
                    let ret_str = src[ret_start..ret_end].trim();
                    if !ret_str.is_empty() {
                        sig.push(' ');
                        sig.push_str(ret_str);
                    }
                }
            }

            analysis.symbols.push(AnalyzedSymbol {
                kind: "fn ",
                name,
                ty: String::from("fn"),
                detail: sig,
                line,
            });
            analysis.fn_count = analysis.fn_count.saturating_add(1);
        } else if word == "let" {
            let mut n = idx + 1;
            if n < tokens.len()
                && tokens[n].kind == MiniTokKind::Ident
                && &src[tokens[n].start..tokens[n].end] == "mut"
            {
                n += 1;
            }
            if n < tokens.len() && tokens[n].kind == MiniTokKind::Ident {
                let name_tok = tokens[n];
                let name = &src[name_tok.start..name_tok.end];
                if !is_rust_keyword(name) {
                    let (line, _) = byte_to_line_col(src, name_tok.start);
                    let mut ty = String::from("_");
                    let mut scan = n + 1;
                    if scan < tokens.len() && tokens[scan].kind == MiniTokKind::Colon {
                        let t_start = tokens[scan].end;
                        scan += 1;
                        while scan < tokens.len()
                            && !matches!(tokens[scan].kind, MiniTokKind::Eq | MiniTokKind::Semi)
                        {
                            scan += 1;
                        }
                        let t_end = if scan < tokens.len() {
                            tokens[scan].start
                        } else {
                            src.len()
                        };
                        ty = String::from(src[t_start..t_end].trim());
                    } else if scan < tokens.len() && tokens[scan].kind == MiniTokKind::Eq {
                        let e_start = tokens[scan].end;
                        let mut semi = scan + 1;
                        while semi < tokens.len() && tokens[semi].kind != MiniTokKind::Semi {
                            semi += 1;
                        }
                        let e_end = if semi < tokens.len() {
                            tokens[semi].start
                        } else {
                            src.len()
                        };
                        ty = infer_var_type(src, &src[e_start..e_end]);
                    }
                    if !name.starts_with('_') && ident_counts.get(name).copied().unwrap_or(0) <= 1 {
                        analysis.diagnostics.push(CodeDiagnostic::warning(
                            name_tok.start..name_tok.end,
                            format!("unused variable `{name}` (prefix with `_{name}` to silence)"),
                        ));
                    }
                    analysis.symbols.push(AnalyzedSymbol {
                        kind: "var",
                        name: String::from(name),
                        detail: format!(": {ty}"),
                        ty,
                        line,
                    });
                    analysis.var_count = analysis.var_count.saturating_add(1);
                }
            }
        } else if word == "for"
            && idx + 1 < tokens.len()
            && tokens[idx + 1].kind == MiniTokKind::Ident
        {
            let name_tok = tokens[idx + 1];
            let name = &src[name_tok.start..name_tok.end];
            if !is_rust_keyword(name) {
                let (line, _) = byte_to_line_col(src, name_tok.start);
                analysis.symbols.push(AnalyzedSymbol {
                    kind: "var",
                    name: String::from(name),
                    ty: String::from("usize"),
                    detail: String::from(": usize (loop)"),
                    line,
                });
                analysis.var_count = analysis.var_count.saturating_add(1);
            }
        } else if matches!(word, "struct" | "enum" | "const")
            && idx + 1 < tokens.len()
            && tokens[idx + 1].kind == MiniTokKind::Ident
        {
            let name_tok = tokens[idx + 1];
            let name = &src[name_tok.start..name_tok.end];
            if !is_rust_keyword(name) {
                let (line, _) = byte_to_line_col(src, name_tok.start);
                analysis.symbols.push(AnalyzedSymbol {
                    kind: if word == "const" { "cst" } else { "typ" },
                    name: String::from(name),
                    ty: String::from(name),
                    detail: format!("{word} {name}"),
                    line,
                });
            }
        }
        idx += 1;
    }

    // 3. Call & macro diagnostics: unresolved bare calls, `todo!()`, `.unwrap()`.
    for i in 0..tokens.len() {
        let tok = tokens[i];
        if tok.kind != MiniTokKind::Ident {
            continue;
        }
        let word = &src[tok.start..tok.end];
        let prev = i.checked_sub(1).map(|p| tokens[p].kind);
        let next = tokens.get(i + 1).map(|t| t.kind);

        if next == Some(MiniTokKind::Bang) && matches!(word, "todo" | "unimplemented") {
            let bang_end = tokens[i + 1].end;
            analysis.diagnostics.push(CodeDiagnostic::warning(
                tok.start..bang_end,
                format!("unfinished `{word}!()` macro"),
            ));
        } else if prev == Some(MiniTokKind::Dot)
            && word == "unwrap"
            && next == Some(MiniTokKind::LParen)
        {
            analysis.diagnostics.push(CodeDiagnostic::hint(
                tok.start..tok.end,
                "consider handling Result/Option instead of `.unwrap()`",
            ));
        } else if next == Some(MiniTokKind::LParen)
            && !matches!(prev, Some(MiniTokKind::Dot | MiniTokKind::ColonColon))
            && !is_rust_keyword(word)
            && !matches!(prev, Some(MiniTokKind::Ident) if &src[tokens[i - 1].start..tokens[i - 1].end] == "fn")
            && !matches!(
                word,
                "Some" | "Ok" | "Err" | "Box" | "Vec" | "String" | "Fixed"
            )
            && !defined_fns.iter().any(|f| f == word)
        {
            analysis.diagnostics.push(CodeDiagnostic::error(
                tok.start..tok.end,
                format!("E0425: cannot find function `{word}` in this scope"),
            ));
        }
    }

    // Count errors & warnings for live status bar.
    for diag in &analysis.diagnostics {
        match diag.severity {
            DiagnosticSeverity::Error => {
                analysis.error_count = analysis.error_count.saturating_add(1);
            }
            DiagnosticSeverity::Warning => {
                analysis.warning_count = analysis.warning_count.saturating_add(1);
            }
            DiagnosticSeverity::Info | DiagnosticSeverity::Hint => {}
        }
    }

    // 4. Live git-style diff markers compared against `SAMPLE_RUST_SOURCE`.
    let base_lines: Vec<&str> = SAMPLE_RUST_SOURCE.lines().collect();
    for (line_idx, line) in src.lines().enumerate() {
        match base_lines.get(line_idx) {
            None => analysis
                .gutter_marks
                .push(GutterMark::new(line_idx, GutterMarkKind::Added)),
            Some(&orig) if orig != line => analysis
                .gutter_marks
                .push(GutterMark::new(line_idx, GutterMarkKind::Modified)),
            Some(_) => {}
        }
    }

    analysis
}
