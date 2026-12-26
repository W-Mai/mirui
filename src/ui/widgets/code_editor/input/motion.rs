//! Cursor motion, hit-testing, viewport reveal scrolling, and multi-cursor creation.

use alloc::string::String;
use core::ops::Range;

use crate::input::event::scroll::ScrollOffset;
use crate::types::{Fixed, Point};
use crate::ui::widgets::text_document::{TextDocument, TextSlice};

use super::super::diagnostics::find_next_match;
use super::super::selection::{
    EditorCursor, next_word_boundary, prev_word_boundary, word_range_at,
};
use super::super::wrap_layout::LineCache;
use super::super::{
    CodeEditor, CodeWrap, EditorRuntime, SearchQuery, estimate_byte_for_subrow_x,
    estimate_position_for_byte, safe_mul_fixed,
};

pub(super) fn compute_reveal_scroll(
    editor: &CodeEditor,
    rt: &EditorRuntime,
    current: ScrollOffset,
) -> ScrollOffset {
    let lh = rt.last_line_height.max(Fixed::ONE);
    let space_adv = rt.effective_space_adv();
    let view_h = rt.last_code_viewport_h.max(lh);
    let view_w = rt.last_code_viewport_w.max(space_adv);
    let wrap_w = editor.config.wrap.resolve_width(view_w, space_adv);
    let cursor = rt.selections.primary().cursor;

    let (line_idx, sub_row, caret_x) = editor.read(|doc| {
        let pos = doc.floor_char_boundary(cursor);
        let l = doc.byte_to_line(pos);
        let rel = doc.line_range(l).map_or(0, |r| pos.saturating_sub(r.start));
        let (sr, cx) = if let Some(cached) = rt.line_cache.find_valid(l) {
            cached.position_for_byte(rel)
        } else {
            estimate_position_for_byte(doc, l, rel, wrap_w, space_adv, editor.config.tab_size)
        };
        (l, sr, cx)
    });
    let vrow = rt.visual_rows.line_to_visual_row(line_idx) + sub_row;
    let caret_y = safe_mul_fixed(vrow, lh);

    let mut next_y = current.y;
    if caret_y < next_y {
        next_y = caret_y;
    } else if caret_y + lh > next_y + view_h {
        next_y = (caret_y + lh - view_h).max(Fixed::ZERO);
    }

    let mut next_x = if matches!(editor.config.wrap, CodeWrap::Viewport) {
        Fixed::ZERO
    } else {
        current.x
    };
    if !matches!(editor.config.wrap, CodeWrap::Viewport) {
        let margin = space_adv * Fixed::from_int(2);
        if caret_x < next_x {
            next_x = (caret_x - margin).max(Fixed::ZERO);
        } else if caret_x + margin > next_x + view_w {
            next_x = (caret_x + margin - view_w).max(Fixed::ZERO);
        }
    }

    ScrollOffset {
        x: next_x,
        y: next_y,
    }
}

pub(super) fn page_rows(editor: &CodeEditor) -> isize {
    let rt = editor.runtime.borrow();
    let lh = rt.last_line_height.max(Fixed::ONE);
    let view_h = rt.last_code_viewport_h.max(lh);
    (view_h / lh).floor().to_int().max(1) as isize
}

pub(super) fn hit_test_point(editor: &CodeEditor, abs_pt: Point) -> Option<usize> {
    let rt = editor.runtime.borrow();
    let lh = rt.last_line_height.max(Fixed::ONE);
    let space_adv = rt.effective_space_adv();
    let scroll_y = rt.last_scroll.y.max(Fixed::ZERO);
    let scroll_x = if matches!(editor.config.wrap, CodeWrap::Viewport) {
        Fixed::ZERO
    } else {
        rt.last_scroll.x.max(Fixed::ZERO)
    };
    let rel_y = (abs_pt.y - rt.last_code_origin.y + scroll_y).max(Fixed::ZERO);
    let vrow = (rel_y / lh).floor().to_int().max(0) as usize;
    let (line_idx, sub_row) = rt.visual_rows.visual_row_to_line(vrow);
    // Clicking inside the pinned gutter snaps to column 0 rather than scrolling into mid-line.
    let local_x = if abs_pt.x < rt.last_code_origin.x {
        Fixed::ZERO
    } else {
        (abs_pt.x - rt.last_code_origin.x) + scroll_x
    };
    let wrap_w = editor
        .config
        .wrap
        .resolve_width(rt.last_code_viewport_w.max(space_adv), space_adv);

    editor.read(|doc| {
        let range = doc.line_range(line_idx)?;
        if let Some(cached) = rt.line_cache.find_valid(line_idx) {
            let rel_byte = cached.byte_for_x(sub_row, local_x);
            Some((range.start + rel_byte).min(doc.len()))
        } else {
            Some(estimate_byte_for_subrow_x(
                doc,
                line_idx,
                sub_row,
                local_x,
                wrap_w,
                space_adv,
                editor.config.tab_size,
            ))
        }
    })
}

pub(super) fn select_all(editor: &mut CodeEditor) {
    let len = editor.read(|doc| doc.len());
    editor
        .runtime
        .borrow_mut()
        .selections
        .set_single(EditorCursor::new(0, len));
}

pub(super) fn move_horizontal(editor: &mut CodeEditor, right: bool, word: bool, extend: bool) {
    editor.mutate_document(TextDocument::seal_history);
    let mut rt = editor.runtime.borrow_mut();
    editor.read(|doc| {
        for cur in rt.selections.as_mut_slice() {
            let next_pos = if !extend && !cur.is_empty() && !word {
                if right {
                    cur.range().end
                } else {
                    cur.range().start
                }
            } else if word {
                if right {
                    next_word_boundary(doc, cur.cursor)
                } else {
                    prev_word_boundary(doc, cur.cursor)
                }
            } else if right {
                doc.next_grapheme_boundary(cur.cursor).unwrap_or(doc.len())
            } else {
                doc.prev_grapheme_boundary(cur.cursor).unwrap_or(0)
            };
            cur.cursor = next_pos;
            if !extend {
                cur.anchor = next_pos;
            }
            cur.preferred_x = None;
        }
    });
    rt.selections.normalize_merge();
}

/// Visual-row aware vertical navigation (moves across soft-wrapped continuation sub-rows first
/// before stepping to adjacent logical lines, preserving each cursor's `preferred_x`).
pub(super) fn move_vertical(editor: &mut CodeEditor, delta_vrows: isize, extend: bool) {
    editor.mutate_document(TextDocument::seal_history);
    let mut rt_guard = editor.runtime.borrow_mut();
    let rt = &mut *rt_guard;
    let total_vrows = rt.visual_rows.total_rows().max(1);
    let space_adv = rt.effective_space_adv();
    let wrap_w = editor
        .config
        .wrap
        .resolve_width(rt.last_code_viewport_w.max(space_adv), space_adv);
    let tab_size = editor.config.tab_size;
    let line_cache = &rt.line_cache;
    let visual_rows = &rt.visual_rows;

    editor.read(|doc| {
        for cur in rt.selections.as_mut_slice() {
            let pos = doc.floor_char_boundary(cur.cursor);
            let line = doc.byte_to_line(pos);
            let line_start = doc.line_range(line).map_or(0, |r| r.start);
            let rel = pos.saturating_sub(line_start);

            let (cur_sub, cur_x) = if let Some(cached) = line_cache.find_valid(line) {
                cached.position_for_byte(rel)
            } else {
                estimate_position_for_byte(doc, line, rel, wrap_w, space_adv, tab_size)
            };
            let pref_x = cur.preferred_x.unwrap_or(cur_x);
            let cur_vrow = visual_rows.line_to_visual_row(line) + cur_sub;
            let next_vrow =
                (cur_vrow as isize + delta_vrows).clamp(0, (total_vrows - 1) as isize) as usize;
            let (next_line, next_sub) = visual_rows.visual_row_to_line(next_vrow);
            let next_offset = byte_for_line_subrow_x(
                doc, line_cache, next_line, next_sub, pref_x, wrap_w, space_adv, tab_size,
            );

            cur.cursor = next_offset;
            if !extend {
                cur.anchor = next_offset;
            }
            cur.preferred_x = Some(pref_x);
        }
    });
    rt.selections.normalize_merge();
}

#[allow(clippy::too_many_arguments)]
fn byte_for_line_subrow_x(
    doc: TextSlice<'_>,
    line_cache: &LineCache,
    line: usize,
    sub_row: usize,
    target_x: Fixed,
    wrap_w: Option<Fixed>,
    space_adv: Fixed,
    tab_size: crate::ui::widgets::TabSize,
) -> usize {
    let Some(range) = doc.line_range(line) else {
        return doc.len();
    };
    if let Some(cached) = line_cache.find_valid(line) {
        return (range.start + cached.byte_for_x(sub_row, target_x)).min(doc.len());
    }
    estimate_byte_for_subrow_x(doc, line, sub_row, target_x, wrap_w, space_adv, tab_size)
}

pub(super) fn move_home_end(editor: &mut CodeEditor, home: bool, doc_bound: bool, extend: bool) {
    editor.mutate_document(TextDocument::seal_history);
    let mut rt = editor.runtime.borrow_mut();
    editor.read(|doc| {
        for cur in rt.selections.as_mut_slice() {
            let next = if doc_bound {
                if home { 0 } else { doc.len() }
            } else {
                let pos = doc.floor_char_boundary(cur.cursor);
                let line = doc.byte_to_line(pos);
                let range = doc.line_range(line).unwrap_or(0..doc.len());
                let line_slice = doc.slice(range.clone());
                let content_end = {
                    let mut end = range.end;
                    if end > range.start
                        && doc.slice(range.start..end).chars().next_back() == Some('\n')
                    {
                        end -= 1;
                        if end > range.start
                            && doc.slice(range.start..end).chars().next_back() == Some('\r')
                        {
                            end -= 1;
                        }
                    }
                    end
                };
                if home {
                    // Smart Home: toggle between first non-whitespace char and col 0.
                    let mut first_non_ws = range.start;
                    for ch in line_slice.chars() {
                        if ch == ' ' || ch == '\t' {
                            first_non_ws += ch.len_utf8();
                        } else {
                            break;
                        }
                    }
                    if pos == first_non_ws || first_non_ws >= content_end {
                        range.start
                    } else {
                        first_non_ws
                    }
                } else {
                    content_end
                }
            };
            cur.cursor = next;
            if !extend {
                cur.anchor = next;
            }
            cur.preferred_x = None;
        }
    });
    rt.selections.normalize_merge();
}

pub(super) fn add_cursor_vertical(editor: &mut CodeEditor, down: bool) -> bool {
    let mut rt = editor.runtime.borrow_mut();
    let space_adv = rt.effective_space_adv();
    let wrap_w = editor
        .config
        .wrap
        .resolve_width(rt.last_code_viewport_w.max(space_adv), space_adv);
    let tab_size = editor.config.tab_size;
    let primary = rt.selections.primary();
    let new_cur = editor.read(|doc| {
        let line_count = doc.line_count().max(1);
        let pos = doc.floor_char_boundary(primary.cursor);
        let line = doc.byte_to_line(pos);
        let target_line = if down {
            if line + 1 >= line_count {
                return None;
            }
            line + 1
        } else {
            line.checked_sub(1)?
        };
        let line_start = doc.line_range(line).map_or(0, |r| r.start);
        let rel = pos.saturating_sub(line_start);
        let col_x = primary.preferred_x.unwrap_or_else(|| {
            if let Some(cached) = rt.line_cache.find_valid(line) {
                cached.position_for_byte(rel).1
            } else {
                estimate_position_for_byte(doc, line, rel, wrap_w, space_adv, tab_size).1
            }
        });
        let next_off = byte_for_line_subrow_x(
            doc,
            &rt.line_cache,
            target_line,
            0,
            col_x,
            wrap_w,
            space_adv,
            tab_size,
        );
        Some(EditorCursor {
            anchor: next_off,
            cursor: next_off,
            preferred_x: Some(col_x),
        })
    });
    if let Some(cur) = new_cur {
        rt.selections.add(cur);
        true
    } else {
        false
    }
}

pub(super) fn select_next_occurrence(editor: &mut CodeEditor) -> bool {
    let mut rt = editor.runtime.borrow_mut();
    let primary = rt.selections.primary();
    if primary.is_empty() {
        let range = editor.read(|doc| word_range_at(doc, primary.cursor));
        if range.is_empty() {
            return false;
        }
        rt.selections.primary_mut().anchor = range.start;
        rt.selections.primary_mut().cursor = range.end;
        rt.selections.normalize_merge();
        return true;
    }
    let range = primary.range();
    let needle = editor.read(|doc| {
        let mut s = String::with_capacity(range.len());
        for ch in doc.slice(range.clone()).chunks() {
            s.push_str(ch);
        }
        s
    });
    let query = SearchQuery::new(needle).with_case_sensitive(true);
    let max_hops = rt.selections.len().saturating_add(2);
    let mut search_from = range.end;
    let mut first_seen: Option<Range<usize>> = None;
    for _ in 0..max_hops {
        let Some(next_r) = editor.read(|doc| find_next_match(doc, &query, search_from)) else {
            return false;
        };
        if first_seen.as_ref() == Some(&next_r) {
            return false;
        }
        if first_seen.is_none() {
            first_seen = Some(next_r.clone());
        }
        if !rt.selections.as_slice().iter().any(|c| c.range() == next_r) {
            rt.selections
                .add(EditorCursor::new(next_r.start, next_r.end));
            return true;
        }
        search_from = next_r.end;
    }
    false
}
