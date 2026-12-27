//! Context-aware autocomplete (`.` members, `::` paths, live buffer symbols) and hover inspector.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::prelude::*;

use super::analyzer::{
    CompletionCandidate, CompletionResult, RustAnalysis, byte_to_line_col, clamp_char_boundary,
    is_ident_continue,
};
use super::data::MAX_COMPLETIONS;

fn fuzzy_rank(candidate: &str, prefix: &str) -> Option<u8> {
    if prefix.is_empty() {
        return Some(2);
    }
    if candidate.starts_with(prefix) {
        return Some(0);
    }
    let cand_low = candidate.to_ascii_lowercase();
    let pref_low = prefix.to_ascii_lowercase();
    if cand_low.starts_with(&pref_low) {
        return Some(1);
    }
    if cand_low.contains(&pref_low) {
        return Some(3);
    }
    None
}

pub(crate) fn compute_completions(
    src: &str,
    cursor_byte: usize,
    analysis: &RustAnalysis,
    manual: bool,
) -> Option<CompletionResult> {
    let cursor = clamp_char_boundary(src, cursor_byte);
    let before = &src[..cursor];

    // Walk back across current identifier prefix.
    let mut prefix_start = cursor;
    for (idx, ch) in before.char_indices().rev() {
        if is_ident_continue(ch) {
            prefix_start = idx;
        } else {
            break;
        }
    }
    let prefix = &src[prefix_start..cursor];
    let pre_prefix = &src[..prefix_start];

    let mut raw_items: Vec<(u8, CompletionCandidate)> = Vec::new();
    let mut push_cand =
        |priority: u8, kind: &'static str, label: &str, insert: &str, detail: &str| {
            if let Some(rank) = fuzzy_rank(label, prefix) {
                raw_items.push((
                    priority.saturating_mul(4).saturating_add(rank),
                    CompletionCandidate {
                        kind,
                        label: String::from(label),
                        insert: String::from(insert),
                        detail: String::from(detail),
                    },
                ));
            }
        };

    let trigger_label: String;

    // Case 1: Path completion `<Type>::<prefix>`
    if let Some(path_head) = pre_prefix.strip_suffix("::") {
        let mut type_start = path_head.len();
        for (idx, ch) in path_head.char_indices().rev() {
            if is_ident_continue(ch) {
                type_start = idx;
            } else {
                break;
            }
        }
        let owner = &path_head[type_start..];
        trigger_label = format!("{owner}::{prefix}");
        match owner {
            "Fixed" => {
                push_cand(0, "cst", "ZERO", "ZERO", "Fixed = 0");
                push_cand(0, "cst", "ONE", "ONE", "Fixed = 1");
                push_cand(0, "cst", "HALF", "HALF", "Fixed = 0.5");
                push_cand(0, "fn ", "from_int", "from_int(0)", "fn(i32) -> Fixed");
                push_cand(0, "fn ", "from_f32", "from_f32(1.0)", "fn(f32) -> Fixed");
                push_cand(
                    0,
                    "fn ",
                    "from_ratio",
                    "from_ratio(1, 2)",
                    "fn(i32, i32) -> Fixed",
                );
            }
            "ColorToken" => {
                push_cand(0, "cst", "Primary", "Primary", "accent color");
                push_cand(0, "cst", "Secondary", "Secondary", "secondary color");
                push_cand(0, "cst", "Success", "Success", "positive status");
                push_cand(0, "cst", "Error", "Error", "error status");
                push_cand(0, "cst", "Surface", "Surface", "background surface");
                push_cand(0, "cst", "OnSurface", "OnSurface", "primary foreground");
                push_cand(0, "cst", "Outline", "Outline", "border / divider");
            }
            "CodeWrap" => {
                push_cand(0, "cst", "None", "None", "horizontal scroll");
                push_cand(0, "cst", "Viewport", "Viewport", "soft wrap to width");
                push_cand(
                    0,
                    "cst",
                    "Column",
                    "Column(NonZeroU16::new(80).unwrap())",
                    "fixed wrap col",
                );
            }
            "DiagnosticSeverity" => {
                push_cand(0, "cst", "Error", "Error", "red curly underline");
                push_cand(0, "cst", "Warning", "Warning", "warning squiggle");
                push_cand(0, "cst", "Info", "Info", "info diagnostic");
                push_cand(0, "cst", "Hint", "Hint", "subtle hint");
            }
            _ => {
                push_cand(1, "fn ", "new", "new()", "constructor");
                push_cand(1, "fn ", "default", "default()", "Default::default()");
            }
        }
    }
    // Case 2: Dot member completion `<receiver>.<prefix>`
    else if let Some(dot_head) = pre_prefix.strip_suffix('.') {
        let mut recv_start = dot_head.len();
        for (idx, ch) in dot_head.char_indices().rev() {
            if is_ident_continue(ch) {
                recv_start = idx;
            } else {
                break;
            }
        }
        let recv = &dot_head[recv_start..];
        let recv_ty = analysis
            .symbols
            .iter()
            .rev()
            .find(|s| s.name == recv)
            .map(|s| s.ty.as_str())
            .unwrap_or("");
        trigger_label = format!("{recv}.{prefix}");
        if recv_ty.contains("Grid") || recv == "grid" {
            push_cand(0, "fn ", "rows", "rows()", "fn(&self) -> usize");
            push_cand(0, "fn ", "cols", "cols()", "fn(&self) -> usize");
            push_cand(
                0,
                "fn ",
                "flush_row",
                "flush_row(row)",
                "fn(&mut self, usize)",
            );
            push_cand(0, "fn ", "clear", "clear()", "fn(&mut self)");
        } else if recv_ty.contains("Fixed") || recv == "aspect" {
            push_cand(0, "fn ", "to_int", "to_int()", "fn(self) -> i32");
            push_cand(0, "fn ", "to_f32", "to_f32()", "fn(self) -> f32");
            push_cand(
                0,
                "fn ",
                "clamp",
                "clamp(Fixed::ZERO, Fixed::ONE)",
                "fn(min, max) -> Fixed",
            );
            push_cand(0, "fn ", "floor", "floor()", "fn(self) -> Fixed");
            push_cand(0, "fn ", "round", "round()", "fn(self) -> Fixed");
        } else if recv_ty.contains("str") || recv_ty.contains("String") || recv == "greeting" {
            push_cand(0, "fn ", "len", "len()", "fn(&self) -> usize");
            push_cand(0, "fn ", "is_empty", "is_empty()", "fn(&self) -> bool");
            push_cand(0, "fn ", "chars", "chars()", "fn(&self) -> Chars<'_>");
            push_cand(0, "fn ", "trim", "trim()", "fn(&self) -> &str");
            push_cand(
                0,
                "fn ",
                "contains",
                "contains(\"mirui\")",
                "fn(&self, &str) -> bool",
            );
        } else {
            push_cand(
                0,
                "fn ",
                "saturating_add",
                "saturating_add(1)",
                "fn(self, rhs) -> Self",
            );
            push_cand(0, "fn ", "min", "min(other)", "fn(self, other) -> Self");
            push_cand(0, "fn ", "max", "max(other)", "fn(self, other) -> Self");
            push_cand(1, "fn ", "clone", "clone()", "Clone::clone(&self)");
        }
    }
    // Case 3: General identifier / live symbol / API / keyword completion
    else {
        if !manual && prefix.is_empty() {
            return None;
        }
        trigger_label = if prefix.is_empty() {
            String::from("symbols")
        } else {
            String::from(prefix)
        };
        // Live symbols extracted from the user's current buffer come first!
        for sym in &analysis.symbols {
            let insert = if sym.kind == "fn " {
                format!("{}()", sym.name)
            } else {
                sym.name.clone()
            };
            push_cand(0, sym.kind, &sym.name, &insert, &sym.detail);
        }
        // Built-in mirui & Rust snippets/APIs
        push_cand(1, "api", "Fixed::ONE", "Fixed::ONE", "Q24.8 1.0");
        push_cand(
            1,
            "api",
            "Fixed::from_int",
            "Fixed::from_int(1)",
            "fn(i32) -> Fixed",
        );
        push_cand(
            1,
            "api",
            "ColorToken::Primary",
            "ColorToken::Primary",
            "theme accent",
        );
        push_cand(
            1,
            "mac",
            "format!",
            "format!(\"{}\", drawn)",
            "format String",
        );
        push_cand(
            1,
            "mac",
            "println!",
            "println!(\"{}\", greeting)",
            "stdout print",
        );
        push_cand(1, "mac", "todo!", "todo!()", "placeholder macro");
        push_cand(2, "kw ", "pub fn", "pub fn ", "function item");
        push_cand(2, "kw ", "let mut", "let mut ", "mutable binding");
        push_cand(2, "kw ", "return", "return ", "return value");
        push_cand(2, "kw ", "match", "match ", "pattern match");
        push_cand(2, "kw ", "struct", "struct ", "struct item");
    }

    raw_items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.label.cmp(&b.1.label)));
    let mut deduped: Vec<CompletionCandidate> = Vec::with_capacity(MAX_COMPLETIONS);
    for (_, cand) in raw_items {
        if !deduped.iter().any(|c| c.label == cand.label) {
            deduped.push(cand);
            if deduped.len() >= MAX_COMPLETIONS {
                break;
            }
        }
    }
    if deduped.is_empty() {
        return None;
    }
    // Don't keep popup stuck open during typing when the word already matches the only candidate.
    if !manual && !prefix.is_empty() && deduped.len() == 1 && deduped[0].label == prefix {
        return None;
    }
    Some(CompletionResult {
        trigger: trigger_label,
        replace_start: prefix_start,
        replace_end: cursor,
        items: deduped,
    })
}

pub(crate) fn inspect_at_cursor(
    src: &str,
    cursor_byte: usize,
    analysis: &RustAnalysis,
) -> (String, String, String, bool) {
    let cursor = clamp_char_boundary(src, cursor_byte);
    let (line, col) = byte_to_line_col(src, cursor);

    // Find word under or touching cursor.
    let mut w_start = cursor;
    for (idx, ch) in src[..cursor].char_indices().rev() {
        if is_ident_continue(ch) {
            w_start = idx;
        } else {
            break;
        }
    }
    let mut w_end = cursor;
    for (rel, ch) in src[cursor..].char_indices() {
        if is_ident_continue(ch) {
            w_end = cursor + rel + ch.len_utf8();
        } else {
            break;
        }
    }
    let word = &src[w_start..w_end];

    let diag_here = analysis
        .diagnostics
        .iter()
        .find(|d| cursor >= d.range.start && cursor <= d.range.end)
        .or_else(|| analysis.diagnostics.first());

    let sym_here = if !word.is_empty() {
        analysis.symbols.iter().find(|s| s.name == word)
    } else {
        None
    };

    let line1 = if let Some(sym) = sym_here {
        format!(
            "{} {}{} (Ln {})",
            sym.kind.trim(),
            sym.name,
            sym.detail,
            sym.line + 1
        )
    } else if !word.is_empty() {
        format!("Symbol `{word}` at Ln {}:{}", line + 1, col + 1)
    } else {
        format!("Rust Mini-Analyzer @ Ln {}:{}", line + 1, col + 1)
    };

    let (line2, has_error) = if let Some(diag) = diag_here {
        let sev = match diag.severity {
            DiagnosticSeverity::Error => "ERR",
            DiagnosticSeverity::Warning => "WARN",
            DiagnosticSeverity::Info => "INFO",
            DiagnosticSeverity::Hint => "HINT",
        };
        (
            format!("[{sev}] {}", diag.message),
            diag.severity == DiagnosticSeverity::Error,
        )
    } else {
        (String::from("No diagnostics — clean buffer"), false)
    };

    let line3 = format!(
        "Live: {} fn, {} var | {}E {}W (Ctrl+Space: Complete)",
        analysis.fn_count, analysis.var_count, analysis.error_count, analysis.warning_count
    );
    (line1, line2, line3, has_error)
}
