use alloc::string::String;
use core::fmt;
use core::iter::FusedIterator;
use core::ops::{Bound, Range, RangeBounds};

use super::storage::Storage;

/// Zero-copy, `Copy` read-only view over a UTF-8 byte range of a [`super::TextDocument`].
///
/// Works uniformly across inline, heap-owned, and chunked custom backends (Rope, PieceTable,
/// GapBuffer). Contiguous documents resolve [`Self::as_str`] in `O(1)` with zero copy;
/// chunked backends support zero-allocation bidirectional iterators (`chunks`, `bytes`,
/// `chars`, `lines`), `PartialEq<&str>`, `Display`, and caller-reused [`Self::with_str`].
#[derive(Clone, Copy)]
pub struct TextSlice<'a> {
    storage: &'a Storage,
    doc_len: usize,
    start: usize,
    end: usize,
}

impl<'a> TextSlice<'a> {
    #[inline]
    pub(crate) fn new(storage: &'a Storage, doc_len: usize, start: usize, end: usize) -> Self {
        Self {
            storage,
            doc_len,
            start,
            end,
        }
    }

    /// Byte length of this slice.
    #[inline]
    #[must_use]
    pub const fn len(self) -> usize {
        self.end - self.start
    }

    /// Returns `true` if this slice contains zero bytes.
    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// Zero-copy `&str` fast path when this slice resides in a single contiguous buffer or chunk.
    ///
    /// Always returns `Some` for built-in inline and owned documents.
    #[inline]
    #[must_use]
    pub fn as_str(self) -> Option<&'a str> {
        self.storage
            .slice_contiguous(self.doc_len, self.start..self.end)
    }

    /// Borrow this slice as `&str` without copying when contiguous; only clears and fills
    /// caller-reused `scratch` when the slice straddles a chunk boundary.
    pub fn with_str<R>(self, scratch: &mut String, f: impl FnOnce(&str) -> R) -> R {
        if let Some(s) = self.as_str() {
            return f(s);
        }
        scratch.clear();
        scratch.reserve(self.len().saturating_sub(scratch.capacity()));
        for chunk in self.chunks() {
            scratch.push_str(chunk);
        }
        f(scratch.as_str())
    }

    /// Returns `true` if `offset` (relative to this slice) lies on a UTF-8 char boundary.
    #[inline]
    #[must_use]
    pub fn is_char_boundary(self, offset: usize) -> bool {
        offset <= self.len()
            && self
                .storage
                .is_char_boundary(self.doc_len, self.start + offset)
    }

    /// Nearest UTF-8 char boundary `<= offset` relative to this slice.
    #[inline]
    #[must_use]
    pub fn floor_char_boundary(self, offset: usize) -> usize {
        let abs = self.start + offset.min(self.len());
        self.storage
            .floor_char_boundary(self.doc_len, abs)
            .saturating_sub(self.start)
    }

    /// Fallible sub-slice matching [`str::get`], accepting any [`RangeBounds<usize>`].
    /// Returns `None` if out of bounds, inverted, or off a UTF-8 boundary.
    #[must_use]
    pub fn get(self, range: impl RangeBounds<usize>) -> Option<Self> {
        let len = self.len();
        let rel_start = match range.start_bound() {
            Bound::Included(&n) => n,
            Bound::Excluded(&n) => n.checked_add(1)?,
            Bound::Unbounded => 0,
        };
        let rel_end = match range.end_bound() {
            Bound::Included(&n) => n.checked_add(1)?,
            Bound::Excluded(&n) => n,
            Bound::Unbounded => len,
        };
        if rel_start > rel_end || rel_end > len {
            return None;
        }
        let abs_start = self.start + rel_start;
        let abs_end = self.start + rel_end;
        if !self.storage.is_char_boundary(self.doc_len, abs_start)
            || !self.storage.is_char_boundary(self.doc_len, abs_end)
        {
            return None;
        }
        Some(Self {
            storage: self.storage,
            doc_len: self.doc_len,
            start: abs_start,
            end: abs_end,
        })
    }

    /// Sub-slice panicking on invalid bounds or UTF-8 boundaries, matching `&s[range]`.
    #[track_caller]
    #[must_use]
    pub fn slice(self, range: impl RangeBounds<usize>) -> Self {
        self.get(range)
            .expect("TextSlice::slice range out of bounds or not on UTF-8 boundary")
    }

    /// Trim leading Unicode whitespace in zero allocations.
    #[must_use]
    pub fn trim_start(self) -> Self {
        let mut advance = 0usize;
        for ch in self.chars() {
            if ch.is_whitespace() {
                advance += ch.len_utf8();
            } else {
                break;
            }
        }
        Self {
            start: self.start + advance,
            ..self
        }
    }

    /// Trim trailing Unicode whitespace in zero allocations (uses reverse chunk iteration).
    #[must_use]
    pub fn trim_end(self) -> Self {
        let mut shrink = 0usize;
        for ch in self.chars().rev() {
            if ch.is_whitespace() {
                shrink += ch.len_utf8();
            } else {
                break;
            }
        }
        Self {
            end: self.end - shrink,
            ..self
        }
    }

    /// Trim leading and trailing Unicode whitespace in zero allocations.
    #[must_use]
    pub fn trim(self) -> Self {
        self.trim_start().trim_end()
    }

    /// Number of lines covered by this slice (`>= 1`).
    #[inline]
    #[must_use]
    pub fn line_count(self) -> usize {
        if self.start == 0 && self.end == self.doc_len {
            return self.storage.line_count(self.doc_len);
        }
        let first = self.storage.byte_to_line(self.doc_len, self.start);
        let last = self.storage.byte_to_line(self.doc_len, self.end);
        let mut count = last.saturating_sub(first) + 1;
        if count > 1
            && self.end < self.doc_len
            && self
                .storage
                .line_range(self.doc_len, last)
                .is_some_and(|raw| raw.start == self.end)
        {
            count -= 1;
        }
        count
    }

    /// 0-based line index (relative to this slice) containing byte offset `byte`.
    #[inline]
    #[must_use]
    pub fn byte_to_line(self, byte: usize) -> usize {
        let base = if self.start == 0 {
            0
        } else {
            self.storage.byte_to_line(self.doc_len, self.start)
        };
        let abs = self.start + byte.min(self.len());
        self.storage
            .byte_to_line(self.doc_len, abs)
            .saturating_sub(base)
    }

    /// Byte range (relative to this slice) of 0-based `line_index`, including trailing `\n` if any.
    #[must_use]
    pub fn line_range(self, line_index: usize) -> Option<Range<usize>> {
        let base = if self.start == 0 {
            0
        } else {
            self.storage.byte_to_line(self.doc_len, self.start)
        };
        let abs_line = base.checked_add(line_index)?;
        let raw = self.storage.line_range(self.doc_len, abs_line)?;
        if raw.start > self.end
            || (raw.start == self.end && line_index > 0 && self.end < self.doc_len)
        {
            return None;
        }
        let clamped_start = raw.start.max(self.start);
        let clamped_end = raw.end.min(self.end);
        Some((clamped_start - self.start)..(clamped_end - self.start))
    }

    /// 0-based line sub-slice, including trailing `\n` if present.
    #[inline]
    #[must_use]
    pub fn line(self, line_index: usize) -> Option<Self> {
        let rel = self.line_range(line_index)?;
        Some(Self {
            storage: self.storage,
            doc_len: self.doc_len,
            start: self.start + rel.start,
            end: self.start + rel.end,
        })
    }

    /// Returns `true` if `offset` lies on an extended grapheme boundary within this slice.
    #[must_use]
    pub fn is_grapheme_boundary(self, offset: usize) -> bool {
        if offset == 0 || offset == self.len() {
            return true;
        }
        if offset > self.len() {
            return false;
        }
        if let Some(s) = self.as_str() {
            return textflow::unicode::is_grapheme_boundary(s, offset);
        }
        self.storage
            .is_grapheme_boundary(self.doc_len, self.start + offset)
    }

    /// Nearest extended grapheme boundary `<= offset` within this slice.
    #[must_use]
    pub fn floor_grapheme_boundary(self, offset: usize) -> usize {
        if offset >= self.len() {
            return self.len();
        }
        if let Some(s) = self.as_str() {
            return textflow::unicode::floor_grapheme_boundary(s, offset);
        }
        self.storage
            .floor_grapheme_boundary(self.doc_len, self.start + offset)
            .clamp(self.start, self.end)
            - self.start
    }

    /// Extended grapheme boundary strictly preceding `offset`, or `None` at `0`.
    #[must_use]
    pub fn prev_grapheme_boundary(self, offset: usize) -> Option<usize> {
        if offset == 0 || self.is_empty() {
            return None;
        }
        if let Some(s) = self.as_str() {
            return textflow::unicode::prev_grapheme_boundary(s, offset);
        }
        let target = self.start + offset.min(self.len());
        let prev = self.storage.prev_grapheme_boundary(self.doc_len, target)?;
        Some(prev.max(self.start) - self.start)
    }

    /// Extended grapheme boundary strictly following `offset`, or `None` at `>= len`.
    #[must_use]
    pub fn next_grapheme_boundary(self, offset: usize) -> Option<usize> {
        if offset >= self.len() {
            return None;
        }
        if let Some(s) = self.as_str() {
            return textflow::unicode::next_grapheme_boundary(s, offset);
        }
        let next = self
            .storage
            .next_grapheme_boundary(self.doc_len, self.start + offset)?;
        Some(next.min(self.end) - self.start)
    }

    /// Zero-allocation bidirectional iterator over contiguous `&str` chunks.
    #[inline]
    #[must_use]
    pub fn chunks(self) -> TextChunks<'a> {
        TextChunks {
            storage: self.storage,
            doc_len: self.doc_len,
            pos: self.start,
            end: self.end,
        }
    }

    /// Zero-allocation bidirectional iterator over UTF-8 bytes.
    #[inline]
    #[must_use]
    pub fn bytes(self) -> TextBytes<'a> {
        TextBytes {
            chunks: self.chunks(),
            front: &[],
            back: &[],
        }
    }

    /// Zero-allocation bidirectional iterator over Unicode scalar values (`char`).
    #[inline]
    #[must_use]
    pub fn chars(self) -> TextChars<'a> {
        TextChars {
            chunks: self.chunks(),
            front: "".chars(),
            back: "".chars(),
        }
    }

    /// Zero-allocation bidirectional, exact-size iterator over lines with `O(1)` [`Iterator::nth`].
    #[inline]
    #[must_use]
    pub fn lines(self) -> TextLines<'a> {
        let count = self.line_count();
        TextLines {
            slice: self,
            front: 0,
            back: count,
        }
    }
}

impl PartialEq<str> for TextSlice<'_> {
    fn eq(&self, other: &str) -> bool {
        if self.len() != other.len() {
            return false;
        }
        if let Some(s) = self.as_str() {
            return s == other;
        }
        let mut remaining = other.as_bytes();
        for chunk in self.chunks() {
            let bytes = chunk.as_bytes();
            if !remaining.starts_with(bytes) {
                return false;
            }
            remaining = &remaining[bytes.len()..];
        }
        remaining.is_empty()
    }
}

impl PartialEq<&str> for TextSlice<'_> {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}

impl PartialEq<TextSlice<'_>> for &str {
    #[inline]
    fn eq(&self, other: &TextSlice<'_>) -> bool {
        *other == **self
    }
}

impl PartialEq<TextSlice<'_>> for str {
    #[inline]
    fn eq(&self, other: &TextSlice<'_>) -> bool {
        *other == *self
    }
}

impl PartialEq<String> for TextSlice<'_> {
    #[inline]
    fn eq(&self, other: &String) -> bool {
        *self == other.as_str()
    }
}

impl PartialEq for TextSlice<'_> {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        if let (Some(a), Some(b)) = (self.as_str(), other.as_str()) {
            return a == b;
        }
        let mut left = self.chunks();
        let mut right = other.chunks();
        let mut a: &[u8] = &[];
        let mut b: &[u8] = &[];
        loop {
            if a.is_empty() {
                match left.next() {
                    Some(c) => a = c.as_bytes(),
                    None => return b.is_empty() && right.next().is_none(),
                }
            }
            if b.is_empty() {
                match right.next() {
                    Some(c) => b = c.as_bytes(),
                    None => return false,
                }
            }
            let n = a.len().min(b.len());
            if a[..n] != b[..n] {
                return false;
            }
            a = &a[n..];
            b = &b[n..];
        }
    }
}

impl Eq for TextSlice<'_> {}

impl From<TextSlice<'_>> for String {
    fn from(slice: TextSlice<'_>) -> Self {
        let mut out = String::with_capacity(slice.len());
        for chunk in slice.chunks() {
            out.push_str(chunk);
        }
        out
    }
}

impl fmt::Display for TextSlice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl fmt::Debug for TextSlice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        for chunk in self.chunks() {
            for ch in chunk.chars() {
                for escaped in ch.escape_debug() {
                    fmt::Write::write_char(f, escaped)?;
                }
            }
        }
        f.write_str("\"")
    }
}

/// Zero-allocation bidirectional iterator over contiguous `&str` chunks of a [`TextSlice`].
pub struct TextChunks<'a> {
    storage: &'a Storage,
    doc_len: usize,
    pos: usize,
    end: usize,
}

impl<'a> Iterator for TextChunks<'a> {
    type Item = &'a str;

    #[inline]
    fn next(&mut self) -> Option<&'a str> {
        if self.pos >= self.end {
            return None;
        }
        let chunk = self.storage.chunk_at(self.doc_len, self.pos);
        if chunk.is_empty() {
            self.pos = self.end;
            return None;
        }
        let take = chunk.len().min(self.end - self.pos);
        self.pos += take;
        Some(&chunk[..take])
    }
}

impl<'a> DoubleEndedIterator for TextChunks<'a> {
    #[inline]
    fn next_back(&mut self) -> Option<&'a str> {
        if self.pos >= self.end {
            return None;
        }
        let chunk = self.storage.chunk_before(self.doc_len, self.end);
        if chunk.is_empty() {
            self.end = self.pos;
            return None;
        }
        let take = chunk.len().min(self.end - self.pos);
        let skip = chunk.len() - take;
        self.end -= take;
        Some(&chunk[skip..])
    }
}

impl FusedIterator for TextChunks<'_> {}

/// Zero-allocation bidirectional iterator over UTF-8 bytes of a [`TextSlice`].
pub struct TextBytes<'a> {
    chunks: TextChunks<'a>,
    front: &'a [u8],
    back: &'a [u8],
}

impl Iterator for TextBytes<'_> {
    type Item = u8;

    #[inline]
    fn next(&mut self) -> Option<u8> {
        if let Some((&first, rest)) = self.front.split_first() {
            self.front = rest;
            return Some(first);
        }
        if let Some(chunk) = self.chunks.next() {
            let (&first, rest) = chunk.as_bytes().split_first()?;
            self.front = rest;
            return Some(first);
        }
        let (&first, rest) = self.back.split_first()?;
        self.back = rest;
        Some(first)
    }
}

impl DoubleEndedIterator for TextBytes<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<u8> {
        if let Some((&last, rest)) = self.back.split_last() {
            self.back = rest;
            return Some(last);
        }
        if let Some(chunk) = self.chunks.next_back() {
            let (&last, rest) = chunk.as_bytes().split_last()?;
            self.back = rest;
            return Some(last);
        }
        let (&last, rest) = self.front.split_last()?;
        self.front = rest;
        Some(last)
    }
}

impl FusedIterator for TextBytes<'_> {}

/// Zero-allocation bidirectional iterator over `char`s of a [`TextSlice`].
pub struct TextChars<'a> {
    chunks: TextChunks<'a>,
    front: core::str::Chars<'a>,
    back: core::str::Chars<'a>,
}

impl Iterator for TextChars<'_> {
    type Item = char;

    #[inline]
    fn next(&mut self) -> Option<char> {
        if let Some(ch) = self.front.next() {
            return Some(ch);
        }
        if let Some(chunk) = self.chunks.next() {
            self.front = chunk.chars();
            return self.front.next();
        }
        self.back.next()
    }
}

impl DoubleEndedIterator for TextChars<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<char> {
        if let Some(ch) = self.back.next_back() {
            return Some(ch);
        }
        if let Some(chunk) = self.chunks.next_back() {
            self.back = chunk.chars();
            return self.back.next_back();
        }
        self.front.next_back()
    }
}

impl FusedIterator for TextChars<'_> {}

/// Zero-allocation bidirectional, exact-size iterator over lines of a [`TextSlice`]
/// with `O(1)` [`Iterator::nth`] skipping.
pub struct TextLines<'a> {
    slice: TextSlice<'a>,
    front: usize,
    back: usize,
}

impl<'a> Iterator for TextLines<'a> {
    type Item = TextSlice<'a>;

    #[inline]
    fn next(&mut self) -> Option<TextSlice<'a>> {
        if self.front >= self.back {
            return None;
        }
        let idx = self.front;
        self.front += 1;
        self.slice.line(idx)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.back.saturating_sub(self.front);
        (rem, Some(rem))
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<TextSlice<'a>> {
        let rem = self.back.saturating_sub(self.front);
        if n >= rem {
            self.front = self.back;
            return None;
        }
        self.front += n;
        self.next()
    }
}

impl<'a> DoubleEndedIterator for TextLines<'a> {
    #[inline]
    fn next_back(&mut self) -> Option<TextSlice<'a>> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        self.slice.line(self.back)
    }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<TextSlice<'a>> {
        let rem = self.back.saturating_sub(self.front);
        if n >= rem {
            self.back = self.front;
            return None;
        }
        self.back -= n;
        self.next_back()
    }
}

impl ExactSizeIterator for TextLines<'_> {}
impl FusedIterator for TextLines<'_> {}
