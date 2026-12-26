//! Line-oriented editing operations: indent/outdent, line comments, duplicate lines, and move lines.

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use super::super::diagnostics::strip_line_ending;
use super::super::selection::EditorCursor;
use super::super::{CodeEditor, IndentStyle};
use super::editing::{insert_text_at_cursors, map_cursors_after_desc_edits};

pub(super) fn indent_string(style: IndentStyle) -> String {
    match style {
        IndentStyle::Tabs => String::from("\t"),
        IndentStyle::Spaces(n) => {
            let mut s = String::with_capacity(usize::from(n.get()));
            for _ in 0..n.get() {
                s.push(' ');
            }
            s
        }
    }
}

fn selected_line_indices(editor: &CodeEditor) -> Vec<usize> {
    let cursors = editor.runtime.borrow().selections.as_slice().to_vec();
    editor.read(|doc| {
        let mut lines = Vec::with_capacity(cursors.len());
        for cur in &cursors {
            let r = cur.range();
            let l0 = doc.byte_to_line(r.start);
            let mut l1 = doc.byte_to_line(r.end);
            if r.end > r.start && l1 > l0 && doc.line_range(l1).is_some_and(|lr| lr.start == r.end)
            {
                l1 -= 1;
            }
            lines.extend(l0..=l1);
        }
        lines.sort_unstable();
        lines.dedup();
        lines
    })
}

fn contiguous_line_blocks(lines: &[usize]) -> Vec<(usize, usize)> {
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    for &l in lines {
        if let Some(last) = blocks.last_mut()
            && l == last.1 + 1
        {
            last.1 = l;
        } else {
            blocks.push((l, l));
        }
    }
    blocks
}

pub(super) fn indent_or_outdent(editor: &mut CodeEditor, indent: bool, ts: Option<u64>) -> bool {
    let (before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };
    let unit = indent_string(editor.config.indent);
    // Single empty cursor + Tab -> insert indent unit at cursor.
    if indent && cursors.len() == 1 && cursors[0].is_empty() {
        return insert_text_at_cursors(editor, &unit, ts);
    }

    let lines = selected_line_indices(editor);
    let edits_owned: Vec<(Range<usize>, String)> = editor.read(|doc| {
        let mut out = Vec::new();
        for &l in lines.iter().rev() {
            let Some(lr) = doc.line_range(l) else {
                continue;
            };
            if indent {
                out.push((lr.start..lr.start, unit.clone()));
            } else {
                let mut remove = 0usize;
                let max_spaces = match editor.config.indent {
                    IndentStyle::Spaces(n) => usize::from(n.get()),
                    IndentStyle::Tabs => 4,
                };
                for ch in doc.slice(lr.clone()).chars() {
                    if ch == '\t' && remove == 0 {
                        remove = 1;
                        break;
                    } else if ch == ' ' && remove < max_spaces {
                        remove += 1;
                    } else {
                        break;
                    }
                }
                if remove > 0 {
                    out.push((lr.start..(lr.start + remove), String::new()));
                }
            }
        }
        out
    });
    if edits_owned.is_empty() {
        return false;
    }
    let refs: Vec<(Range<usize>, &str)> = edits_owned
        .iter()
        .map(|(r, s)| (r.clone(), s.as_str()))
        .collect();
    let (after_cursors, after_pairs) = map_cursors_after_desc_edits(&cursors, &refs);
    if editor
        .mutate_document(|doc| doc.apply_batch(&refs, before_pairs, after_pairs, ts))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return true;
    }
    false
}

pub(super) fn toggle_line_comment(editor: &mut CodeEditor, ts: Option<u64>) -> bool {
    let prefix = editor.runtime.borrow().highlighter.line_comment_prefix();
    let Some(prefix) = prefix else {
        return false;
    };
    let lines = selected_line_indices(editor);
    let (before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };
    let prefix_space = alloc::format!("{prefix} ");

    let (all_commented, any_commented, line_starts): (bool, bool, Vec<(usize, usize, usize)>) =
        editor.read(|doc| {
            let mut all = true;
            let mut any = false;
            let mut info = Vec::with_capacity(lines.len());
            for &l in &lines {
                let Some(lr) = doc.line_range(l) else {
                    continue;
                };
                let mut ws_end = lr.start;
                for ch in doc.slice(lr.clone()).chars() {
                    if ch == ' ' || ch == '\t' {
                        ws_end += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let rest = doc.slice(ws_end..lr.end);
                let mut rest_str = String::new();
                for c in rest.chunks() {
                    rest_str.push_str(c);
                    if rest_str.len() > prefix.len() {
                        break;
                    }
                }
                let has_pref = rest_str.starts_with(prefix);
                let remove_len = if rest_str.starts_with(&prefix_space) {
                    prefix_space.len()
                } else if has_pref {
                    prefix.len()
                } else {
                    0
                };
                if has_pref {
                    any = true;
                } else if !strip_line_ending(&rest_str).is_empty() {
                    all = false;
                }
                info.push((lr.start, ws_end, remove_len));
            }
            (all, any, info)
        });

    let uncomment = all_commented && any_commented;
    let mut edits_owned: Vec<(Range<usize>, String)> = Vec::new();
    for &(_lstart, ws_end, remove_len) in line_starts.iter().rev() {
        if uncomment {
            if remove_len > 0 {
                edits_owned.push((ws_end..(ws_end + remove_len), String::new()));
            }
        } else {
            edits_owned.push((ws_end..ws_end, prefix_space.clone()));
        }
    }
    if edits_owned.is_empty() {
        return false;
    }
    let refs: Vec<(Range<usize>, &str)> = edits_owned
        .iter()
        .map(|(r, s)| (r.clone(), s.as_str()))
        .collect();
    let (after_cursors, after_pairs) = map_cursors_after_desc_edits(&cursors, &refs);
    if editor
        .mutate_document(|doc| doc.apply_batch(&refs, before_pairs, after_pairs, ts))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return true;
    }
    false
}

pub(super) fn duplicate_selected_lines(editor: &mut CodeEditor, ts: Option<u64>) -> bool {
    let lines = selected_line_indices(editor);
    let blocks = contiguous_line_blocks(&lines);
    if blocks.is_empty() {
        return false;
    }
    let eol = editor.config.line_ending.as_str();
    let (before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };
    let edits_owned: Vec<(Range<usize>, String)> = editor.read(|doc| {
        let mut out = Vec::with_capacity(blocks.len());
        for &(first_l, last_l) in blocks.iter().rev() {
            let start = doc.line_range(first_l).map_or(0, |r| r.start);
            let end = doc.line_range(last_l).map_or(doc.len(), |r| r.end);
            let mut block = String::with_capacity(end - start + eol.len());
            for ch in doc.slice(start..end).chunks() {
                block.push_str(ch);
            }
            if !block.ends_with('\n') {
                let mut prefixed = String::with_capacity(block.len() + eol.len());
                prefixed.push_str(eol);
                prefixed.push_str(&block);
                out.push((end..end, prefixed));
            } else {
                out.push((end..end, block));
            }
        }
        out
    });
    let refs: Vec<(Range<usize>, &str)> = edits_owned
        .iter()
        .map(|(r, s)| (r.clone(), s.as_str()))
        .collect();
    // Move each cursor down into the newly duplicated copy of its line block.
    let mut after_cursors = Vec::with_capacity(cursors.len());
    let mut after_pairs = Vec::with_capacity(cursors.len());
    for cur in &cursors {
        let mut a_shift = 0usize;
        let mut c_shift = 0usize;
        for (r, repl) in refs.iter().rev() {
            if cur.anchor <= r.start {
                a_shift += repl.len();
                break;
            }
            a_shift += repl.len();
        }
        for (r, repl) in refs.iter().rev() {
            if cur.cursor <= r.start {
                c_shift += repl.len();
                break;
            }
            c_shift += repl.len();
        }
        let a = cur.anchor + a_shift;
        let c = cur.cursor + c_shift;
        after_cursors.push(EditorCursor::new(a, c));
        after_pairs.push((a, c));
    }
    if editor
        .mutate_document(|doc| doc.apply_batch(&refs, before_pairs, after_pairs, ts))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return true;
    }
    false
}

pub(super) fn move_selected_lines(editor: &mut CodeEditor, down: bool, ts: Option<u64>) -> bool {
    let lines = selected_line_indices(editor);
    let blocks = contiguous_line_blocks(&lines);
    if blocks.is_empty() {
        return false;
    }
    let eol = editor.config.line_ending.as_str();
    let (before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };

    // Plan disjoint swaps for each contiguous selected block in descending byte order.
    struct BlockSwap {
        replace_range: Range<usize>,
        block_range: Range<usize>,
        replacement: String,
        cursor_delta: isize,
    }
    let swaps: Vec<BlockSwap> = editor.read(|doc| {
        let total = doc.line_count();
        let mut out = Vec::new();
        for &(first_l, last_l) in blocks.iter().rev() {
            if (!down && first_l == 0) || (down && last_l + 1 >= total) {
                continue;
            }
            let Some(first_r) = doc.line_range(first_l) else {
                continue;
            };
            let Some(last_r) = doc.line_range(last_l) else {
                continue;
            };
            let block_start = first_r.start;
            let block_end = last_r.end;
            let mut block = String::with_capacity(block_end - block_start);
            for c in doc.slice(block_start..block_end).chunks() {
                block.push_str(c);
            }
            if down {
                let Some(next_r) = doc.line_range(last_l + 1) else {
                    continue;
                };
                // Do not swap a real line below a synthetic empty trailing line after EOF `\n`.
                if last_l + 1 == total - 1 && next_r.is_empty() {
                    continue;
                }
                let mut next_line = String::with_capacity(next_r.len());
                for c in doc.slice(next_r.clone()).chunks() {
                    next_line.push_str(c);
                }
                let block_body = strip_line_ending(&block);
                let next_body = strip_line_ending(&next_line);
                let next_eol = if next_line.ends_with("\r\n") {
                    "\r\n"
                } else if next_line.ends_with('\n') {
                    "\n"
                } else {
                    eol
                };
                let block_eol = if block.ends_with("\r\n") {
                    "\r\n"
                } else if block.ends_with('\n') {
                    "\n"
                } else {
                    eol
                };
                let mut replaced = String::with_capacity(block.len() + next_line.len() + 2);
                replaced.push_str(next_body);
                replaced.push_str(next_eol);
                replaced.push_str(block_body);
                if next_line.ends_with('\n') {
                    replaced.push_str(block_eol);
                }
                let delta = (next_body.len() + next_eol.len()) as isize;
                out.push(BlockSwap {
                    replace_range: block_start..next_r.end,
                    block_range: block_start..block_end,
                    replacement: replaced,
                    cursor_delta: delta,
                });
            } else {
                let Some(prev_r) = doc.line_range(first_l - 1) else {
                    continue;
                };
                let mut prev_line = String::with_capacity(prev_r.len());
                for c in doc.slice(prev_r.clone()).chunks() {
                    prev_line.push_str(c);
                }
                let block_body = strip_line_ending(&block);
                let prev_body = strip_line_ending(&prev_line);
                let prev_eol = if prev_line.ends_with("\r\n") {
                    "\r\n"
                } else if prev_line.ends_with('\n') {
                    "\n"
                } else {
                    eol
                };
                let block_eol = if block.ends_with("\r\n") {
                    "\r\n"
                } else if block.ends_with('\n') {
                    "\n"
                } else {
                    eol
                };
                let mut replaced = String::with_capacity(block.len() + prev_line.len() + 2);
                replaced.push_str(block_body);
                replaced.push_str(block_eol);
                replaced.push_str(prev_body);
                if block.ends_with('\n') {
                    replaced.push_str(prev_eol);
                }
                let delta = -((prev_body.len() + prev_eol.len()) as isize);
                out.push(BlockSwap {
                    replace_range: prev_r.start..block_end,
                    block_range: block_start..block_end,
                    replacement: replaced,
                    cursor_delta: delta,
                });
            }
        }
        out
    });

    if swaps.is_empty() {
        return false;
    }

    // Compute exact post-swap offsets for each cursor accounting for both its own block's swap
    // delta and any length delta from earlier swaps.
    let map_pos = |pos: usize| -> usize {
        let mut net_shift = 0isize;
        for sw in swaps.iter().rev() {
            let len_delta = sw.replacement.len() as isize - sw.replace_range.len() as isize;
            if pos >= sw.block_range.start && pos <= sw.block_range.end {
                return ((pos as isize) + net_shift + sw.cursor_delta).max(0) as usize;
            }
            if pos > sw.replace_range.end {
                net_shift += len_delta;
            }
        }
        ((pos as isize) + net_shift).max(0) as usize
    };

    let after_cursors: Vec<EditorCursor> = cursors
        .iter()
        .map(|c| EditorCursor::new(map_pos(c.anchor), map_pos(c.cursor)))
        .collect();
    let after_pairs: Vec<(usize, usize)> =
        after_cursors.iter().map(|c| (c.anchor, c.cursor)).collect();
    let refs: Vec<(Range<usize>, &str)> = swaps
        .iter()
        .map(|s| (s.replace_range.clone(), s.replacement.as_str()))
        .collect();

    if editor
        .mutate_document(|doc| doc.apply_batch(&refs, before_pairs, after_pairs, ts))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| {
            rt.sync_document(doc, &editor.config, true);
            doc.read(|s| rt.selections.clamp_to_doc(s));
        });
        return true;
    }
    false
}
