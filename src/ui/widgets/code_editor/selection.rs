//! Multi-cursor selection set with invariant preservation, delta remapping, and word motions.

use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::types::Fixed;
use crate::ui::widgets::text_document::{EditAffinity, TextEditDelta, TextSlice};

/// One directed cursor/selection inside [`super::CodeEditor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorCursor {
    pub anchor: usize,
    pub cursor: usize,
    /// Remembered horizontal visual column (`x` in logical units) preserved across vertical moves.
    pub preferred_x: Option<Fixed>,
}

impl EditorCursor {
    /// Create a collapsed caret at UTF-8 byte `offset`.
    #[inline]
    pub const fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            cursor: offset,
            preferred_x: None,
        }
    }

    /// Create a directed cursor spanning from `anchor` to active head `cursor`.
    #[inline]
    pub const fn new(anchor: usize, cursor: usize) -> Self {
        Self {
            anchor,
            cursor,
            preferred_x: None,
        }
    }

    /// Return the ordered byte range `min(anchor, cursor)..max(anchor, cursor)`.
    #[inline]
    pub const fn range(self) -> Range<usize> {
        if self.anchor <= self.cursor {
            self.anchor..self.cursor
        } else {
            self.cursor..self.anchor
        }
    }

    /// `true` when anchor and cursor coincide (no selected text).
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.anchor == self.cursor
    }

    /// `true` when the active head precedes the selection anchor.
    #[inline]
    pub const fn reversed(self) -> bool {
        self.cursor < self.anchor
    }
}

/// Sorted, non-overlapping multi-cursor selection set (always holds at least 1 cursor).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionSet {
    items: Vec<EditorCursor>,
    primary: usize,
}

impl Default for SelectionSet {
    fn default() -> Self {
        Self::single(EditorCursor::caret(0))
    }
}

impl SelectionSet {
    /// Construct a selection set containing a single cursor.
    #[must_use]
    pub fn single(cursor: EditorCursor) -> Self {
        Self {
            items: vec![cursor],
            primary: 0,
        }
    }

    /// Return a copy of the primary cursor.
    #[inline]
    #[must_use]
    pub fn primary(&self) -> EditorCursor {
        self.items[self.primary]
    }

    /// Mutably borrow the primary cursor.
    #[inline]
    pub fn primary_mut(&mut self) -> &mut EditorCursor {
        &mut self.items[self.primary]
    }

    /// Index of the primary cursor inside [`Self::as_slice`].
    #[inline]
    #[must_use]
    pub fn primary_index(&self) -> usize {
        self.primary
    }

    /// Number of active cursors (always `>= 1`).
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` when the internal cursor slice is empty (invariant keeps this `false`).
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// `true` when more than one cursor is active.
    #[inline]
    #[must_use]
    pub fn is_multi(&self) -> bool {
        self.items.len() > 1
    }

    /// Borrow all cursors in ascending document order.
    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[EditorCursor] {
        &self.items
    }

    /// Mutably borrow all cursors in ascending document order.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [EditorCursor] {
        &mut self.items
    }

    /// Replace all cursors with a single cursor.
    pub fn set_single(&mut self, cursor: EditorCursor) {
        self.items.clear();
        self.items.push(cursor);
        self.primary = 0;
    }

    /// Collapse all secondary cursors down to the primary cursor (e.g. on `Escape`).
    pub fn collapse_to_primary(&mut self) {
        let p = self.primary();
        self.set_single(p);
    }

    /// Add a new cursor and promote it to primary, normalizing and merging overlaps.
    pub fn add(&mut self, cursor: EditorCursor) {
        self.items.push(cursor);
        self.primary = self.items.len() - 1;
        self.normalize_merge();
    }

    /// Replace all cursors in one pass and normalize once (`O(K log K)` instead of `O(K² log K)`),
    /// preserving the requested `primary_index`.
    pub fn replace_all(&mut self, items: Vec<EditorCursor>, primary_index: usize) {
        self.items = items;
        if self.items.is_empty() {
            self.items.push(EditorCursor::caret(0));
            self.primary = 0;
            return;
        }
        self.primary = primary_index.min(self.items.len() - 1);
        self.normalize_merge();
    }

    /// Snapshot directed `(anchor, cursor)` pairs for [`crate::ui::widgets::TextDocument`] history.
    #[must_use]
    pub fn to_pairs(&self) -> Vec<(usize, usize)> {
        self.items.iter().map(|c| (c.anchor, c.cursor)).collect()
    }

    /// Restore cursors from history `(anchor, cursor)` pairs, clamping to valid UTF-8 boundaries.
    pub fn restore_pairs(&mut self, pairs: &[(usize, usize)], doc: TextSlice<'_>) {
        if pairs.is_empty() {
            self.clamp_to_doc(doc);
            return;
        }
        self.items.clear();
        for &(anchor, cursor) in pairs {
            self.items.push(EditorCursor::new(
                doc.floor_char_boundary(anchor),
                doc.floor_char_boundary(cursor),
            ));
        }
        self.primary = self.primary.min(self.items.len().saturating_sub(1));
        self.normalize_merge();
    }

    /// Clamp every endpoint onto valid UTF-8 char boundaries in `doc` and merge overlaps.
    pub fn clamp_to_doc(&mut self, doc: TextSlice<'_>) {
        if self.items.is_empty() {
            self.items.push(EditorCursor::caret(0));
            self.primary = 0;
            return;
        }
        for c in &mut self.items {
            c.anchor = doc.floor_char_boundary(c.anchor);
            c.cursor = doc.floor_char_boundary(c.cursor);
        }
        self.normalize_merge();
    }

    /// Remap raw cursor byte offsets across one [`TextEditDelta`] without premature clamping or
    /// merging (follow with [`Self::clamp_to_doc`] once after applying all deltas).
    pub fn remap_delta_raw(&mut self, delta: TextEditDelta) {
        for c in &mut self.items {
            c.anchor = delta.map_offset(c.anchor, EditAffinity::After);
            c.cursor = delta.map_offset(c.cursor, EditAffinity::After);
            c.preferred_x = None;
        }
    }

    /// Remap all cursors across an external [`TextEditDelta`] (e.g. split-view sibling edit).
    #[allow(dead_code)]
    pub fn remap_delta(&mut self, delta: TextEditDelta, doc: TextSlice<'_>) {
        self.remap_delta_raw(delta);
        self.clamp_to_doc(doc);
    }

    /// Sort cursors by start offset and merge touching/overlapping selections while preserving
    /// the identity of the primary cursor.
    pub fn normalize_merge(&mut self) {
        if self.items.is_empty() {
            self.items.push(EditorCursor::caret(0));
            self.primary = 0;
            return;
        }
        let primary_val = self.items[self.primary.min(self.items.len() - 1)];
        self.items
            .sort_unstable_by_key(|c| (c.range().start, c.range().end));

        // Track primary after sorting before in-place merge.
        let mut primary_idx = self
            .items
            .iter()
            .position(|c| *c == primary_val)
            .unwrap_or(0);

        let mut write = 0usize;
        for read in 1..self.items.len() {
            let prev = self.items[write];
            let next = self.items[read];
            let pr = prev.range();
            let nr = next.range();
            let overlaps = if pr.is_empty() && nr.is_empty() {
                pr.start == nr.start
            } else {
                nr.start < pr.end || ((pr.is_empty() || nr.is_empty()) && nr.start == pr.end)
            };
            if overlaps {
                let start = pr.start.min(nr.start);
                let end = pr.end.max(nr.end);
                let reversed = if read == primary_idx {
                    next.reversed()
                } else {
                    prev.reversed()
                };
                self.items[write] = if reversed {
                    EditorCursor {
                        anchor: end,
                        cursor: start,
                        preferred_x: next.preferred_x.or(prev.preferred_x),
                    }
                } else {
                    EditorCursor {
                        anchor: start,
                        cursor: end,
                        preferred_x: next.preferred_x.or(prev.preferred_x),
                    }
                };
                if read == primary_idx {
                    primary_idx = write;
                }
            } else {
                write += 1;
                if write != read {
                    self.items[write] = next;
                }
                if read == primary_idx {
                    primary_idx = write;
                }
            }
        }
        self.items.truncate(write + 1);
        self.primary = primary_idx.min(self.items.len() - 1);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Whitespace,
    Word,
    Punct,
}

#[inline]
fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// Classify the leading scalar of the grapheme starting at `offset` (`None` at EOF or newline).
fn grapheme_class_at(doc: TextSlice<'_>, offset: usize) -> Option<CharClass> {
    let ch = doc.slice(offset..doc.len()).chars().next()?;
    if ch == '\n' || ch == '\r' {
        return None;
    }
    Some(char_class(ch))
}

/// Find the word / punctuation / whitespace run containing `offset` (for double-click selection),
/// stepping strictly on UAX #29 grapheme boundaries so combining marks and emoji never split.
pub(crate) fn word_range_at(doc: TextSlice<'_>, offset: usize) -> Range<usize> {
    let len = doc.len();
    if len == 0 {
        return 0..0;
    }
    let pos = doc.floor_char_boundary(offset.min(len));
    // Double-clicking on an empty trailing line after `\n` stays on that empty line instead of
    // jumping up onto the previous line.
    if pos == len && doc.slice(0..len).chars().next_back() == Some('\n') {
        return len..len;
    }
    let pivot = if pos < len {
        // Snap mid-grapheme offsets back to the start of their grapheme cluster.
        if let Some(next_g) = doc.next_grapheme_boundary(pos)
            && let Some(start_g) = doc.prev_grapheme_boundary(next_g)
        {
            start_g
        } else {
            pos
        }
    } else {
        doc.prev_grapheme_boundary(len).unwrap_or(0)
    };
    let Some(cls) = grapheme_class_at(doc, pivot) else {
        return pos..pos;
    };
    let mut start = pivot;
    while start > 0 {
        let Some(prev) = doc.prev_grapheme_boundary(start) else {
            break;
        };
        if grapheme_class_at(doc, prev) != Some(cls) {
            break;
        }
        start = prev;
    }
    let mut end = doc.next_grapheme_boundary(pivot).unwrap_or(len);
    while end < len {
        if grapheme_class_at(doc, end) != Some(cls) {
            break;
        }
        match doc.next_grapheme_boundary(end) {
            Some(next) if next > end => end = next,
            _ => break,
        }
    }
    start..end
}

/// Move one word boundary left from `offset` (`Ctrl/Alt+Left`), respecting grapheme clusters and CRLF.
pub(crate) fn prev_word_boundary(doc: TextSlice<'_>, offset: usize) -> usize {
    let pos = doc.floor_char_boundary(offset.min(doc.len()));
    if pos == 0 {
        return 0;
    }
    let Some(mut cur) = doc.prev_grapheme_boundary(pos) else {
        return 0;
    };
    let Some(first_cls) = grapheme_class_at(doc, cur) else {
        // Crossed a newline (`\n` or atomic `\r\n` grapheme).
        return cur;
    };
    let mut cls = first_cls;
    if cls == CharClass::Whitespace {
        while cur > 0 {
            let Some(prev) = doc.prev_grapheme_boundary(cur) else {
                break;
            };
            match grapheme_class_at(doc, prev) {
                None => return cur,
                Some(CharClass::Whitespace) => cur = prev,
                Some(next_cls) => {
                    cls = next_cls;
                    cur = prev;
                    break;
                }
            }
        }
    }
    while cur > 0 {
        let Some(prev) = doc.prev_grapheme_boundary(cur) else {
            break;
        };
        if grapheme_class_at(doc, prev) != Some(cls) {
            break;
        }
        cur = prev;
    }
    cur
}

/// Move one word boundary right from `offset` (`Ctrl/Alt+Right`), respecting grapheme clusters and CRLF.
pub(crate) fn next_word_boundary(doc: TextSlice<'_>, offset: usize) -> usize {
    let len = doc.len();
    let pos = doc.floor_char_boundary(offset.min(len));
    if pos >= len {
        return len;
    }
    let first_cls = grapheme_class_at(doc, pos);
    let mut cur = doc.next_grapheme_boundary(pos).unwrap_or(len);
    let Some(mut cls) = first_cls else {
        // Crossed `\n` or atomic `\r\n` grapheme.
        return cur;
    };
    if cls == CharClass::Whitespace {
        while cur < len {
            match grapheme_class_at(doc, cur) {
                None => return cur,
                Some(CharClass::Whitespace) => {
                    cur = doc.next_grapheme_boundary(cur).unwrap_or(len);
                }
                Some(next_cls) => {
                    cls = next_cls;
                    cur = doc.next_grapheme_boundary(cur).unwrap_or(len);
                    break;
                }
            }
        }
    }
    while cur < len {
        if grapheme_class_at(doc, cur) != Some(cls) {
            break;
        }
        match doc.next_grapheme_boundary(cur) {
            Some(next) if next > cur => cur = next,
            _ => break,
        }
    }
    cur
}
