//! High-level [`CodeEditorCommand`] execution, undo/redo, and viewport find/replace.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::ui::widgets::text_document::{TextDocument, TextEditError, TextEditKind};

use super::super::diagnostics::{
    find_line_matches, find_next_match, find_prev_match, range_matches_query, strip_line_ending,
};
use super::super::selection::EditorCursor;
use super::super::{CodeEditor, CodeEditorCommand, EditorHighlighter, EditorInputMode};
use super::editing::{insert_text_at_cursors, map_cursors_after_desc_edits};
use super::lines::{
    duplicate_selected_lines, indent_or_outdent, move_selected_lines, toggle_line_comment,
};
use super::motion::{add_cursor_vertical, select_all, select_next_occurrence};

pub(crate) fn apply_command_on_editor(
    editor: &mut CodeEditor,
    cmd: CodeEditorCommand,
) -> Result<bool, TextEditError> {
    editor.sync_runtime();
    let read_only = editor.config.input_mode == EditorInputMode::ReadOnly;
    match cmd {
        CodeEditorCommand::Undo if !read_only => {
            let changed = run_undo(editor);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::Redo if !read_only => {
            let changed = run_redo(editor);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::MarkSaved => {
            editor.mutate_document(TextDocument::mark_saved);
            Ok(true)
        }
        CodeEditorCommand::JumpToLine(line) => {
            let target = editor.read(|doc| {
                let idx = (line as usize).min(doc.line_count().saturating_sub(1));
                doc.line_range(idx).map_or(0, |r| r.start)
            });
            let mut rt = editor.runtime.borrow_mut();
            rt.selections.set_single(EditorCursor::caret(target));
            rt.pending_reveal = true;
            Ok(true)
        }
        CodeEditorCommand::RevealPrimaryCursor => {
            editor.runtime.borrow_mut().pending_reveal = true;
            Ok(true)
        }
        CodeEditorCommand::Indent if !read_only => {
            let changed = indent_or_outdent(editor, true, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::Outdent if !read_only => {
            let changed = indent_or_outdent(editor, false, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::ToggleLineComment if !read_only => {
            let changed = toggle_line_comment(editor, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::DuplicateLines if !read_only => {
            let changed = duplicate_selected_lines(editor, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::MoveLinesUp if !read_only => {
            let changed = move_selected_lines(editor, false, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::MoveLinesDown if !read_only => {
            let changed = move_selected_lines(editor, true, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::AddCursorAbove => {
            let changed = add_cursor_vertical(editor, false);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::AddCursorBelow => {
            let changed = add_cursor_vertical(editor, true);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::SelectNextOccurrence => {
            let changed = select_next_occurrence(editor);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::CollapseCursors => {
            let was_multi = editor.runtime.borrow().selections.is_multi();
            editor.runtime.borrow_mut().selections.collapse_to_primary();
            Ok(was_multi)
        }
        CodeEditorCommand::SelectAll => {
            select_all(editor);
            Ok(true)
        }
        CodeEditorCommand::InsertText(text) if !read_only => {
            let changed = insert_text_at_cursors(editor, &text, None);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::SetWrap(wrap) => {
            if editor.config.wrap != wrap {
                editor.config.wrap = wrap;
                let mut rt = editor.runtime.borrow_mut();
                rt.line_cache.invalidate_all();
                rt.scroll_extents_dirty = true;
                rt.pending_reveal = true;
                Ok(true)
            } else {
                Ok(false)
            }
        }
        CodeEditorCommand::SetInputMode(mode) => {
            editor.config.input_mode = mode;
            Ok(true)
        }
        CodeEditorCommand::SetLineNumbers(mode) => {
            editor.config.gutter.line_numbers = mode;
            editor.runtime.borrow_mut().scroll_extents_dirty = true;
            Ok(true)
        }
        CodeEditorCommand::SetSyntaxLanguage(lang) => {
            editor
                .runtime
                .borrow_mut()
                .set_highlighter(EditorHighlighter::builtin(lang));
            Ok(true)
        }
        CodeEditorCommand::SetSearch(query) => {
            editor.runtime.borrow_mut().search = query;
            Ok(true)
        }
        CodeEditorCommand::FindNext => Ok(run_find(editor, true)),
        CodeEditorCommand::FindPrev => Ok(run_find(editor, false)),
        CodeEditorCommand::ReplaceCurrent(replacement) if !read_only => {
            let changed = replace_current_match(editor, &replacement);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::ReplaceAll(replacement) if !read_only => {
            let changed = replace_all_matches(editor, &replacement);
            if changed {
                editor.runtime.borrow_mut().pending_reveal = true;
            }
            Ok(changed)
        }
        CodeEditorCommand::SetDiagnostics(diags) => {
            editor.runtime.borrow_mut().diagnostics = diags;
            Ok(true)
        }
        CodeEditorCommand::SetGutterMarks(marks) => {
            editor.runtime.borrow_mut().gutter_marks = marks;
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub(super) fn run_undo(editor: &mut CodeEditor) -> bool {
    let prev_rev = editor.read_document(TextDocument::revision);
    let mut restored = core::mem::take(&mut editor.runtime.borrow_mut().undo_sel_scratch);
    let ok = editor
        .mutate_document(|doc| doc.undo_into(&mut restored))
        .is_ok();
    let changed = ok && editor.read_document(TextDocument::revision) != prev_rev;
    let mut rt = editor.runtime.borrow_mut();
    if changed {
        editor.read_document(|doc| {
            rt.sync_document(doc, &editor.config, true);
            if !restored.is_empty() {
                doc.read(|s| rt.selections.restore_pairs(&restored, s));
            }
        });
    }
    rt.undo_sel_scratch = restored;
    changed
}

pub(super) fn run_redo(editor: &mut CodeEditor) -> bool {
    let prev_rev = editor.read_document(TextDocument::revision);
    let mut restored = core::mem::take(&mut editor.runtime.borrow_mut().undo_sel_scratch);
    let ok = editor
        .mutate_document(|doc| doc.redo_into(&mut restored))
        .is_ok();
    let changed = ok && editor.read_document(TextDocument::revision) != prev_rev;
    let mut rt = editor.runtime.borrow_mut();
    if changed {
        editor.read_document(|doc| {
            rt.sync_document(doc, &editor.config, true);
            if !restored.is_empty() {
                doc.read(|s| rt.selections.restore_pairs(&restored, s));
            }
        });
    }
    rt.undo_sel_scratch = restored;
    changed
}

fn run_find(editor: &mut CodeEditor, forward: bool) -> bool {
    let (query, cursor_range) = {
        let rt = editor.runtime.borrow();
        (rt.search.clone(), rt.selections.primary().range())
    };
    if query.is_empty() {
        return false;
    }
    let found = editor.read(|doc| {
        if forward {
            find_next_match(doc, &query, cursor_range.end)
        } else {
            find_prev_match(doc, &query, cursor_range.start)
        }
    });
    if let Some(m) = found {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.set_single(EditorCursor::new(m.start, m.end));
        rt.pending_reveal = true;
        true
    } else {
        false
    }
}

fn replace_current_match(editor: &mut CodeEditor, replacement: &str) -> bool {
    let (query, range, before_pairs) = {
        let rt = editor.runtime.borrow();
        (
            rt.search.clone(),
            rt.selections.primary().range(),
            rt.selections.to_pairs(),
        )
    };
    if query.is_empty() {
        return false;
    }
    let matches_current = if range.is_empty() {
        false
    } else {
        editor.read(|doc| {
            let line = doc.byte_to_line(range.start);
            let Some(lr) = doc.line_range(line) else {
                return false;
            };
            if range.end > lr.end {
                return false;
            }
            let slice = doc.slice(lr.clone());
            let mut owned = String::new();
            let line_text: &str = if let Some(s) = slice.as_str() {
                strip_line_ending(s)
            } else {
                for c in slice.chunks() {
                    owned.push_str(c);
                }
                strip_line_ending(&owned)
            };
            let rel_start = range.start.saturating_sub(lr.start);
            let rel_end = range.end.saturating_sub(lr.start);
            range_matches_query(line_text, rel_start, rel_end, &query)
        })
    };
    if !matches_current {
        return run_find(editor, true);
    }
    let prev_rev = editor.read_document(TextDocument::revision);
    let new_pos = range.start + replacement.len();
    let after_pairs = vec![(new_pos, new_pos)];
    let ok = editor
        .mutate_document(|doc| {
            doc.replace_with_history(
                range,
                replacement,
                TextEditKind::Other,
                before_pairs,
                after_pairs,
                None,
            )
        })
        .is_ok();
    if !ok {
        return false;
    }
    let changed = editor.read_document(TextDocument::revision) != prev_rev;
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.set_single(EditorCursor::caret(new_pos));
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
    }
    let _ = run_find(editor, true);
    changed
}

fn replace_all_matches(editor: &mut CodeEditor, replacement: &str) -> bool {
    let (query, before_pairs, cursors, primary_idx) = {
        let rt = editor.runtime.borrow();
        (
            rt.search.clone(),
            rt.selections.to_pairs(),
            rt.selections.as_slice().to_vec(),
            rt.selections.primary_index(),
        )
    };
    if query.is_empty() {
        return false;
    }
    let ranges: Vec<Range<usize>> = editor.read(|doc| {
        let mut all = Vec::new();
        let mut line_buf = String::new();
        let mut matches = Vec::new();
        for l in 0..doc.line_count() {
            let Some(lr) = doc.line_range(l) else {
                continue;
            };
            let slice = doc.slice(lr.clone());
            line_buf.clear();
            let text: &str = if let Some(s) = slice.as_str() {
                strip_line_ending(s)
            } else {
                for c in slice.chunks() {
                    line_buf.push_str(c);
                }
                strip_line_ending(&line_buf)
            };
            find_line_matches(text, &query, &mut matches);
            for m in &matches {
                all.push((lr.start + m.start)..(lr.start + m.end));
            }
        }
        all
    });
    if ranges.is_empty() {
        return false;
    }
    let edits: Vec<(Range<usize>, &str)> = ranges
        .iter()
        .rev()
        .map(|r| (r.clone(), replacement))
        .collect();
    let (after_cursors, after_pairs) = map_cursors_after_desc_edits(&cursors, &edits);
    if editor
        .mutate_document(|doc| doc.apply_batch(&edits, before_pairs, after_pairs, None))
        .is_ok()
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.replace_all(after_cursors, primary_idx);
        editor.read_document(|doc| rt.sync_document(doc, &editor.config, true));
        return true;
    }
    false
}
