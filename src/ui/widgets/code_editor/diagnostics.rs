//! Diagnostics, gutter diff markers, matching brackets, and viewport-local search for [`super::CodeEditor`].

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use crate::ui::widgets::text_document::{EditAffinity, TextEditDelta, TextSlice};

/// Diagnostic severity level mapped onto squiggle colour and gutter sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiagnosticSeverity {
    Hint = 0,
    Info = 1,
    Warning = 2,
    Error = 3,
}

/// Inline diagnostic range (LSP / compiler / linter) auto-tracked across [`TextEditDelta`]s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeDiagnostic {
    /// UTF-8 byte range inside the bound [`super::TextDocument`].
    pub range: Range<usize>,
    pub severity: DiagnosticSeverity,
    pub message: Cow<'static, str>,
}

impl CodeDiagnostic {
    /// Create a diagnostic covering UTF-8 byte `range` with `severity` and `message`.
    pub fn new(
        range: Range<usize>,
        severity: DiagnosticSeverity,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            range,
            severity,
            message: message.into(),
        }
    }

    /// Convenience constructor for a [`DiagnosticSeverity::Error`] diagnostic.
    pub fn error(range: Range<usize>, message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(range, DiagnosticSeverity::Error, message)
    }

    /// Convenience constructor for a [`DiagnosticSeverity::Warning`] diagnostic.
    pub fn warning(range: Range<usize>, message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(range, DiagnosticSeverity::Warning, message)
    }

    /// Convenience constructor for a [`DiagnosticSeverity::Info`] diagnostic.
    pub fn info(range: Range<usize>, message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(range, DiagnosticSeverity::Info, message)
    }

    /// Convenience constructor for a [`DiagnosticSeverity::Hint`] diagnostic.
    pub fn hint(range: Range<usize>, message: impl Into<Cow<'static, str>>) -> Self {
        Self::new(range, DiagnosticSeverity::Hint, message)
    }
}

/// Vertical gutter change indicator (e.g. Git working-tree diff).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GutterMarkKind {
    Added,
    Modified,
    Deleted,
}

/// Gutter marker attached to a 0-based logical line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GutterMark {
    pub line: usize,
    pub kind: GutterMarkKind,
}

impl GutterMark {
    /// Create a gutter diff marker on 0-based logical `line`.
    pub const fn new(line: usize, kind: GutterMarkKind) -> Self {
        Self { line, kind }
    }
}

/// Substring search query highlighted in the visible viewport and navigated via find/replace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub pattern: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

impl SearchQuery {
    /// Create a case-insensitive substring search query for `pattern`.
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            case_sensitive: false,
            whole_word: false,
        }
    }

    /// Toggle case-sensitive matching.
    pub const fn with_case_sensitive(mut self, enabled: bool) -> Self {
        self.case_sensitive = enabled;
        self
    }

    /// Restrict matches to whole identifier words.
    pub const fn with_whole_word(mut self, enabled: bool) -> Self {
        self.whole_word = enabled;
        self
    }

    /// `true` when the search pattern is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.pattern.is_empty()
    }
}

/// Remap diagnostic byte ranges across one [`TextEditDelta`] without premature clamping (for
/// multi-delta batches; follow with [`clamp_diagnostics`] once against the final document).
/// Non-empty diagnostics whose spanned text is entirely deleted are pruned so they do not leave
/// ghost undercurls on unrelated surviving characters.
pub(crate) fn remap_diagnostics_raw(diagnostics: &mut Vec<CodeDiagnostic>, delta: TextEditDelta) {
    diagnostics.retain_mut(|diag| {
        let was_non_empty = !diag.range.is_empty();
        let start = delta.map_offset(diag.range.start, EditAffinity::After);
        let end = delta
            .map_offset(diag.range.end, EditAffinity::Before)
            .max(start);
        diag.range = start..end;
        !(was_non_empty && diag.range.is_empty())
    });
}

/// Clamp diagnostic byte ranges against the final document length.
pub(crate) fn clamp_diagnostics(diagnostics: &mut [CodeDiagnostic], doc_len: usize) {
    for diag in diagnostics {
        let start = diag.range.start.min(doc_len);
        let end = diag.range.end.min(doc_len).max(start);
        diag.range = start..end;
    }
}

/// Remap and clamp diagnostic byte ranges across a single [`TextEditDelta`].
#[allow(dead_code)]
pub(crate) fn remap_diagnostics(
    diagnostics: &mut Vec<CodeDiagnostic>,
    delta: TextEditDelta,
    doc_len: usize,
) {
    remap_diagnostics_raw(diagnostics, delta);
    clamp_diagnostics(diagnostics, doc_len);
}

/// Remap 0-based gutter line marks across one [`TextEditDelta`] without premature clamping.
pub(crate) fn remap_gutter_marks_raw(marks: &mut [GutterMark], delta: TextEditDelta) {
    let old_lines = delta.old_lines();
    let new_lines = delta.new_lines();
    let old_span = old_lines.len();
    let new_span = new_lines.len();
    for mark in marks.iter_mut() {
        if mark.line >= old_lines.end {
            mark.line = mark.line.saturating_sub(old_span).saturating_add(new_span);
        } else if mark.line >= old_lines.start {
            mark.line = new_lines.start;
        }
    }
}

/// Clamp 0-based gutter line marks against the final document line count.
pub(crate) fn clamp_gutter_marks(marks: &mut [GutterMark], line_count: usize) {
    if line_count == 0 {
        return;
    }
    let last = line_count - 1;
    for mark in marks.iter_mut() {
        mark.line = mark.line.min(last);
    }
}

/// Remap and clamp 0-based gutter line marks across a single [`TextEditDelta`].
#[allow(dead_code)]
pub(crate) fn remap_gutter_marks(
    marks: &mut [GutterMark],
    delta: TextEditDelta,
    line_count: usize,
) {
    remap_gutter_marks_raw(marks, delta);
    clamp_gutter_marks(marks, line_count);
}

#[inline]
fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn check_whole_word(haystack: &str, start: usize, end: usize) -> bool {
    let left_ok = haystack[..start]
        .chars()
        .next_back()
        .is_none_or(|c| !is_word_char(c));
    let right_ok = haystack[end..]
        .chars()
        .next()
        .is_none_or(|c| !is_word_char(c));
    left_ok && right_ok
}

/// Append all byte-range matches of `query` inside `line_text` into `out` (0 heap allocs once warm).
pub(crate) fn find_line_matches(line_text: &str, query: &SearchQuery, out: &mut Vec<Range<usize>>) {
    let mut fold_scratch = Vec::new();
    find_line_matches_into(line_text, query, out, &mut fold_scratch);
}

/// Append all byte-range matches of `query` inside `line_text` into `out`, reusing `fold_scratch`
/// so Unicode case-insensitive viewport highlighting allocates 0 heap blocks per frame.
pub(crate) fn find_line_matches_into(
    line_text: &str,
    query: &SearchQuery,
    out: &mut Vec<Range<usize>>,
    fold_scratch: &mut Vec<char>,
) {
    out.clear();
    if query.pattern.is_empty() || line_text.is_empty() {
        return;
    }
    let pat = query.pattern.as_str();
    if query.case_sensitive {
        let mut from = 0usize;
        while from + pat.len() <= line_text.len() {
            let Some(rel) = line_text[from..].find(pat) else {
                break;
            };
            let start = from + rel;
            let end = start + pat.len();
            if !query.whole_word || check_whole_word(line_text, start, end) {
                out.push(start..end);
                from = end;
            } else {
                from = start + line_text[start..].chars().next().map_or(1, char::len_utf8);
            }
        }
    } else if pat.is_ascii() {
        // Zero-alloc ASCII case-insensitive scan (works across UTF-8 haystacks because ASCII
        // bytes never appear inside multi-byte UTF-8 sequences).
        let hb = line_text.as_bytes();
        let pb = pat.as_bytes();
        let mut i = 0usize;
        while i + pb.len() <= hb.len() {
            if hb[i..i + pb.len()].eq_ignore_ascii_case(pb)
                && line_text.is_char_boundary(i)
                && line_text.is_char_boundary(i + pb.len())
            {
                let end = i + pb.len();
                if !query.whole_word || check_whole_word(line_text, i, end) {
                    out.push(i..end);
                    i = end;
                } else {
                    i += line_text[i..].chars().next().map_or(1, char::len_utf8);
                }
            } else {
                i += 1;
            }
        }
    } else {
        // General Unicode case-insensitive matcher supporting multi-char `.to_lowercase()`
        // expansions (e.g. `'İ'` -> `['i', '\u{0307}']`).
        fold_scratch.clear();
        fold_scratch.extend(pat.chars().flat_map(char::to_lowercase));
        if fold_scratch.is_empty() {
            return;
        }
        let mut idx = 0usize;
        while idx < line_text.len() {
            let mut matched = true;
            let mut cur = idx;
            let mut pi = 0usize;
            while pi < fold_scratch.len() {
                let Some(hc) = line_text[cur..].chars().next() else {
                    matched = false;
                    break;
                };
                for lc in hc.to_lowercase() {
                    if pi >= fold_scratch.len() || fold_scratch[pi] != lc {
                        matched = false;
                        break;
                    }
                    pi += 1;
                }
                if !matched {
                    break;
                }
                cur += hc.len_utf8();
            }
            if matched && pi == fold_scratch.len() {
                if !query.whole_word || check_whole_word(line_text, idx, cur) {
                    out.push(idx..cur);
                    idx = cur;
                } else {
                    idx += line_text[idx..].chars().next().map_or(1, char::len_utf8);
                }
            } else {
                idx += line_text[idx..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
}

/// Check whether `line_text[start..end]` is an exact match for `query` (respecting Unicode
/// case-insensitivity and `whole_word`).
pub(crate) fn range_matches_query(
    line_text: &str,
    start: usize,
    end: usize,
    query: &SearchQuery,
) -> bool {
    if start >= end || end > line_text.len() || query.is_empty() {
        return false;
    }
    let mut matches = Vec::new();
    find_line_matches(line_text, query, &mut matches);
    matches.iter().any(|m| m.start == start && m.end == end)
}

/// Find the next occurrence of `query` strictly after/at `from_offset`, wrapping around to 0.
pub(crate) fn find_next_match(
    doc: TextSlice<'_>,
    query: &SearchQuery,
    from_offset: usize,
) -> Option<Range<usize>> {
    if query.is_empty() || doc.is_empty() {
        return None;
    }
    let line_count = doc.line_count();
    let start_line = doc.byte_to_line(from_offset.min(doc.len()));
    let mut line_buf = String::new();
    let mut matches = Vec::new();

    for pass in 0..2 {
        let range = if pass == 0 {
            start_line..line_count
        } else {
            0..(start_line + 1).min(line_count)
        };
        for line_idx in range {
            let Some(lrange) = doc.line_range(line_idx) else {
                continue;
            };
            let line_slice = doc.slice(lrange.clone());
            line_buf.clear();
            let text: &str = if let Some(s) = line_slice.as_str() {
                strip_line_ending(s)
            } else {
                for ch in line_slice.chunks() {
                    line_buf.push_str(ch);
                }
                strip_line_ending(&line_buf)
            };
            find_line_matches(text, query, &mut matches);
            for m in &matches {
                let abs = (lrange.start + m.start)..(lrange.start + m.end);
                if pass == 0 && abs.start < from_offset {
                    continue;
                }
                return Some(abs);
            }
        }
    }
    None
}

/// Find the previous occurrence of `query` strictly before `before_offset`, wrapping around to end.
pub(crate) fn find_prev_match(
    doc: TextSlice<'_>,
    query: &SearchQuery,
    before_offset: usize,
) -> Option<Range<usize>> {
    if query.is_empty() || doc.is_empty() {
        return None;
    }
    let line_count = doc.line_count();
    let start_line = doc
        .byte_to_line(before_offset.min(doc.len()))
        .min(line_count.saturating_sub(1));
    let mut line_buf = String::new();
    let mut matches = Vec::new();

    for pass in 0..2 {
        let lines: Range<usize> = if pass == 0 {
            0..(start_line + 1)
        } else {
            start_line..line_count
        };
        for line_idx in lines.rev() {
            let Some(lrange) = doc.line_range(line_idx) else {
                continue;
            };
            let line_slice = doc.slice(lrange.clone());
            line_buf.clear();
            let text: &str = if let Some(s) = line_slice.as_str() {
                strip_line_ending(s)
            } else {
                for ch in line_slice.chunks() {
                    line_buf.push_str(ch);
                }
                strip_line_ending(&line_buf)
            };
            find_line_matches(text, query, &mut matches);
            for m in matches.iter().rev() {
                let abs = (lrange.start + m.start)..(lrange.start + m.end);
                if pass == 0 && abs.start >= before_offset {
                    continue;
                }
                return Some(abs);
            }
        }
    }
    None
}

#[inline]
pub(crate) fn strip_line_ending(s: &str) -> &str {
    s.strip_suffix("\r\n")
        .or_else(|| s.strip_suffix('\n'))
        .unwrap_or(s)
}

const BRACKET_SCAN_LIMIT: usize = 32 * 1024;

#[inline]
fn bracket_pair(b: u8) -> Option<(u8, bool)> {
    match b {
        b'(' => Some((b')', true)),
        b'[' => Some((b']', true)),
        b'{' => Some((b'}', true)),
        b')' => Some((b'(', false)),
        b']' => Some((b'[', false)),
        b'}' => Some((b'{', false)),
        _ => None,
    }
}

/// Find the matching `()`, `[]`, or `{}` byte positions around `cursor` (bounded to 32 KiB
/// scan so huge minified files never stall a frame).
pub(crate) fn find_matching_bracket(doc: TextSlice<'_>, cursor: usize) -> Option<(usize, usize)> {
    let len = doc.len();
    if len < 2 {
        return None;
    }
    let cursor = doc.floor_char_boundary(cursor.min(len));
    let probe = |pos: usize| -> Option<(usize, u8, u8, bool)> {
        if pos >= len || !doc.is_char_boundary(pos) {
            return None;
        }
        let b = doc.slice(pos..len).bytes().next()?;
        let (partner, forward) = bracket_pair(b)?;
        Some((pos, b, partner, forward))
    };

    let (origin, open_b, close_b, forward) =
        probe(cursor).or_else(|| cursor.checked_sub(1).and_then(probe))?;

    let mut depth = 0usize;
    if forward {
        let limit = doc.floor_char_boundary(origin.saturating_add(BRACKET_SCAN_LIMIT).min(len));
        for (pos, b) in (origin..).zip(doc.slice(origin..limit).bytes()) {
            if b == open_b {
                depth += 1;
            } else if b == close_b {
                depth -= 1;
                if depth == 0 {
                    return Some((origin, pos));
                }
            }
        }
    } else {
        let start = doc.floor_char_boundary(origin.saturating_sub(BRACKET_SCAN_LIMIT));
        let mut pos = origin + 1;
        for b in doc.slice(start..(origin + 1)).bytes().rev() {
            pos -= 1;
            if b == open_b {
                depth += 1;
            } else if b == close_b {
                depth -= 1;
                if depth == 0 {
                    return Some((pos, origin));
                }
            }
        }
    }
    None
}
