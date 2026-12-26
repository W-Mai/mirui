//! Multi-cursor text insertion, paste, deletion, and auto-indent newline operations.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::ui::widgets::text_document::{TextDocument, TextEditKind};

use super::super::diagnostics::strip_line_ending;
use super::super::selection::{EditorCursor, next_word_boundary, prev_word_boundary};
use super::super::{CodeEditor, IndentStyle};
use super::lines::indent_string;

fn map_offset_after_desc_edits(off: usize, edits_desc: &[(Range<usize>, &str)]) -> usize {
    let mut shift = 0isize;
    for (r, repl) in edits_desc.iter().rev() {
        if off < r.start {
            break;
        }
        let delta = repl.len() as isize - r.len() as isize;
        if off <= r.end {
            return ((r.start as isize) + shift + repl.len() as isize).max(0) as usize;
        }
        shift += delta;
    }
    ((off as isize) + shift).max(0) as usize
}

pub(super) fn map_cursors_after_desc_edits(
    cursors: &[EditorCursor],
    edits_desc: &[(Range<usize>, &str)],
) -> (Vec<EditorCursor>, Vec<(usize, usize)>) {
    let mut after_cursors = Vec::with_capacity(cursors.len());
    let mut after_pairs = Vec::with_capacity(cursors.len());
    for cur in cursors {
        let a = map_offset_after_desc_edits(cur.anchor, edits_desc);
        let c = map_offset_after_desc_edits(cur.cursor, edits_desc);
        after_cursors.push(EditorCursor::new(a, c));
        after_pairs.push((a, c));
    }
    (after_cursors, after_pairs)
}

pub(super) fn insert_text_at_cursors(editor: &mut CodeEditor, text: &str, ts: Option<u64>) -> bool {
    let prev_rev = editor.read_document(TextDocument::revision);
    let (before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };

    if cursors.len() == 1 {
        let range = cursors[0].range();
        let new_pos = range.start + text.len();
        let after_pairs = vec![(new_pos, new_pos)];
        let res = editor.mutate_document(|doc| {
            doc.replace_with_history(
                range,
                text,
                TextEditKind::Insert,
                before_pairs,
                after_pairs,
                ts,
            )
        });
        if res.is_ok() {
            let mut rt = editor.runtime.borrow_mut();
            rt.selections.set_single(EditorCursor::caret(new_pos));
            editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
            return editor.read_document(TextDocument::revision) != prev_rev;
        }
        return false;
    }

    // Multi-cursor: apply from last offset to first in one atomic batch.
    let mut edits: Vec<(Range<usize>, &str)> = Vec::with_capacity(cursors.len());
    for cur in cursors.iter().rev() {
        edits.push((cur.range(), text));
    }
    let mut after_cursors = Vec::with_capacity(cursors.len());
    let mut shift = 0isize;
    for cur in &cursors {
        let r = cur.range();
        let pos = ((r.start as isize) + shift) as usize + text.len();
        after_cursors.push(EditorCursor::caret(pos));
        shift += text.len() as isize - r.len() as isize;
    }
    let after_pairs: Vec<(usize, usize)> =
        after_cursors.iter().map(|c| (c.anchor, c.cursor)).collect();
    let res = editor.mutate_document(|doc| doc.apply_batch(&edits, before_pairs, after_pairs, ts));
    if res.is_ok() {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return editor.read_document(TextDocument::revision) != prev_rev;
    }
    false
}

pub(super) fn paste_text_at_cursors(editor: &mut CodeEditor, data: &str, ts: Option<u64>) -> bool {
    let prev_rev = editor.read_document(TextDocument::revision);
    let (before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };
    if cursors.len() <= 1 {
        return insert_text_at_cursors(editor, data, ts);
    }
    // Strip one trailing line ending when checking 1-line-per-cursor paste so copying N full lines
    // (which end with `\n`) distributes cleanly across N cursors.
    let trimmed = strip_line_ending(data);
    let lines: Vec<&str> = trimmed.split('\n').collect();
    if lines.len() != cursors.len() {
        return insert_text_at_cursors(editor, data, ts);
    }
    let mut edits: Vec<(Range<usize>, &str)> = Vec::with_capacity(cursors.len());
    for (cur, &line) in cursors.iter().zip(lines.iter()).rev() {
        edits.push((cur.range(), strip_line_ending(line)));
    }
    let mut after_cursors = Vec::with_capacity(cursors.len());
    let mut shift = 0isize;
    for (cur, &line) in cursors.iter().zip(lines.iter()) {
        let piece = strip_line_ending(line);
        let r = cur.range();
        let pos = ((r.start as isize) + shift) as usize + piece.len();
        after_cursors.push(EditorCursor::caret(pos));
        shift += piece.len() as isize - r.len() as isize;
    }
    let after_pairs: Vec<(usize, usize)> =
        after_cursors.iter().map(|c| (c.anchor, c.cursor)).collect();
    if editor
        .mutate_document(|doc| doc.apply_batch(&edits, before_pairs, after_pairs, ts))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return editor.read_document(TextDocument::revision) != prev_rev;
    }
    false
}

pub(super) fn delete_backward(editor: &mut CodeEditor, word: bool, ts: Option<u64>) -> bool {
    let before_pairs = editor.runtime.borrow().selections.to_pairs();
    let cursors = editor.runtime.borrow().selections.as_slice().to_vec();
    let indent_spaces = match editor.config.indent {
        IndentStyle::Spaces(n) => usize::from(n.get()),
        IndentStyle::Tabs => 0,
    };

    let ranges: Vec<Range<usize>> = editor.read(|doc| {
        cursors
            .iter()
            .map(|cur| {
                let r = cur.range();
                if !r.is_empty() {
                    return r;
                }
                if r.start == 0 {
                    return 0..0;
                }
                if word {
                    return prev_word_boundary(doc, r.start)..r.start;
                }
                // Smart soft-tab dedent when backspacing inside pure leading spaces.
                if indent_spaces > 1 {
                    let line = doc.byte_to_line(r.start);
                    if let Some(lr) = doc.line_range(line) {
                        let prefix = doc.slice(lr.start..r.start);
                        let prefix_len = r.start - lr.start;
                        if prefix_len > 0 && prefix.bytes().all(|b| b == b' ') {
                            let rem = prefix_len % indent_spaces;
                            let step = if rem == 0 { indent_spaces } else { rem };
                            return (r.start - step)..r.start;
                        }
                    }
                }
                let prev = doc.prev_grapheme_boundary(r.start).unwrap_or(0);
                prev..r.start
            })
            .collect()
    });
    apply_delete_ranges(editor, &ranges, before_pairs, ts)
}

pub(super) fn delete_forward(editor: &mut CodeEditor, word: bool, ts: Option<u64>) -> bool {
    let before_pairs = editor.runtime.borrow().selections.to_pairs();
    let cursors = editor.runtime.borrow().selections.as_slice().to_vec();
    let ranges: Vec<Range<usize>> = editor.read(|doc| {
        let len = doc.len();
        cursors
            .iter()
            .map(|cur| {
                let r = cur.range();
                if !r.is_empty() {
                    return r;
                }
                if r.end >= len {
                    return len..len;
                }
                if word {
                    r.start..next_word_boundary(doc, r.start)
                } else {
                    let next = doc.next_grapheme_boundary(r.start).unwrap_or(len);
                    r.start..next
                }
            })
            .collect()
    });
    apply_delete_ranges(editor, &ranges, before_pairs, ts)
}

fn map_offset_after_deletes(pos: usize, merged: &[Range<usize>]) -> usize {
    let mut removed = 0usize;
    for d in merged {
        if pos <= d.start {
            break;
        } else if pos <= d.end {
            return d.start - removed;
        } else {
            removed += d.len();
        }
    }
    pos - removed
}

fn apply_delete_ranges(
    editor: &mut CodeEditor,
    ranges: &[Range<usize>],
    before_pairs: Vec<(usize, usize)>,
    ts: Option<u64>,
) -> bool {
    let prev_rev = editor.read_document(TextDocument::revision);
    let primary_idx = editor.runtime.borrow().selections.primary_index();
    let mut non_empty: Vec<Range<usize>> =
        ranges.iter().filter(|r| !r.is_empty()).cloned().collect();
    if non_empty.is_empty() {
        return false;
    }
    non_empty.sort_unstable_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(non_empty.len());
    for r in non_empty {
        if let Some(last) = merged.last_mut()
            && r.start <= last.end
        {
            last.end = last.end.max(r.end);
        } else {
            merged.push(r);
        }
    }

    let after_cursors: Vec<EditorCursor> = ranges
        .iter()
        .map(|r| EditorCursor::caret(map_offset_after_deletes(r.start, &merged)))
        .collect();
    let after_pairs: Vec<(usize, usize)> =
        after_cursors.iter().map(|c| (c.anchor, c.cursor)).collect();

    if merged.len() == 1 && after_cursors.len() == 1 {
        let r = merged[0].clone();
        if editor
            .mutate_document(|doc| {
                doc.replace_with_history(
                    r.clone(),
                    "",
                    TextEditKind::Delete,
                    before_pairs,
                    after_pairs,
                    ts,
                )
            })
            .is_ok()
        {
            let mut rt = editor.runtime.borrow_mut();
            rt.selections.set_single(EditorCursor::caret(r.start));
            editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
            return editor.read_document(TextDocument::revision) != prev_rev;
        }
        return false;
    }

    let edits: Vec<(Range<usize>, &str)> = merged.iter().rev().map(|r| (r.clone(), "")).collect();
    if editor
        .mutate_document(|doc| doc.apply_batch(&edits, before_pairs, after_pairs, ts))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return editor.read_document(TextDocument::revision) != prev_rev;
    }
    false
}

pub(super) fn insert_newline_auto_indent(editor: &mut CodeEditor, ts: Option<u64>) -> bool {
    let eol = editor.config.line_ending.as_str();
    if !editor.config.auto_indent || editor.runtime.borrow().selections.is_multi() {
        return insert_text_at_cursors(editor, eol, ts);
    }
    let cur = editor.runtime.borrow().selections.primary();
    let range = cur.range();
    let indent_unit = indent_string(editor.config.indent);
    let insert_str = editor.read(|doc| {
        let line = doc.byte_to_line(range.start);
        let lr = doc.line_range(line).unwrap_or(0..0);
        let mut out = String::from(eol);
        let prefix = doc.slice(lr.start..range.start);
        for ch in prefix.chars() {
            if ch == ' ' || ch == '\t' {
                out.push(ch);
            } else {
                break;
            }
        }
        // Extra indent after opening delimiter `{`, `(`, `[`, or `:`.
        if let Some(prev_ch) = prefix.chars().rev().find(|c| !c.is_whitespace())
            && matches!(prev_ch, '{' | '(' | '[' | ':')
        {
            out.push_str(&indent_unit);
        }
        out
    });
    editor.mutate_document(TextDocument::seal_history);
    insert_text_at_cursors(editor, &insert_str, ts)
}

pub(super) fn collect_selected_text(editor: &CodeEditor) -> String {
    let cursors = editor.runtime.borrow().selections.as_slice().to_vec();
    let copy_line = editor.config.copy_line_on_empty_selection;
    editor.read(|doc| {
        let mut out = String::new();
        let mut seen_empty_lines: Vec<usize> = Vec::new();
        let mut appended_any = false;
        for cur in &cursors {
            let range = if !cur.is_empty() {
                cur.range()
            } else if copy_line {
                let l = doc.byte_to_line(cur.cursor);
                if seen_empty_lines.contains(&l) {
                    continue;
                }
                seen_empty_lines.push(l);
                doc.line_range(l).unwrap_or(0..0)
            } else {
                continue;
            };
            if appended_any && !out.ends_with('\n') {
                out.push('\n');
            }
            for ch in doc.slice(range).chunks() {
                out.push_str(ch);
            }
            appended_any = true;
        }
        out
    })
}

pub(super) fn delete_selected_or_lines(editor: &mut CodeEditor, ts: Option<u64>) -> bool {
    let before_pairs = editor.runtime.borrow().selections.to_pairs();
    let cursors = editor.runtime.borrow().selections.as_slice().to_vec();
    let cut_line = editor.config.copy_line_on_empty_selection;
    let ranges: Vec<Range<usize>> = editor.read(|doc| {
        cursors
            .iter()
            .map(|cur| {
                if !cur.is_empty() {
                    cur.range()
                } else if cut_line {
                    let l = doc.byte_to_line(cur.cursor);
                    doc.line_range(l).unwrap_or(0..0)
                } else {
                    0..0
                }
            })
            .collect()
    });
    apply_delete_ranges(editor, &ranges, before_pairs, ts)
}
