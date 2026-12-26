//! UTF-8 document data with pluggable storage backends, zero-allocation bidirectional
//! [`TextSlice`] iterators, and an inline incremental [`TextEditDelta`] ring.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::iter::FusedIterator;
use core::ops::Range;

use crate::core::history::{HistoryLimits, HistorySummary, UndoHistory};

pub mod history;
pub mod indexed;
pub(crate) mod slice;
pub(crate) mod storage;

pub use history::{TextEditEntry, TextEditKind, TextEditPatch};
pub use indexed::IndexedTextBuffer;
pub use slice::{TextBytes, TextChars, TextChunks, TextLines, TextSlice};
use storage::Storage;

pub(crate) const INLINE_CAPACITY: usize = 32;
pub(crate) const DELTA_RING_CAPACITY: usize = 16;

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextEditError {
    InvalidBoundary { offset: usize },
    InvalidRange { start: usize, end: usize },
    ControlCharacter,
    Capacity { required: usize, capacity: usize },
    CapacityLimit { capacity: usize, maximum: usize },
    ReserveFailed { capacity: usize },
    RevisionExhausted,
}

/// How an offset sitting directly on a pure insertion point resolves across an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditAffinity {
    /// Stay before the inserted text (e.g. end of a preceding highlight span).
    Before,
    /// Move past the inserted text (e.g. a caret or start of following text).
    After,
}

/// Raw byte and line change returned by a [`TextBufferBackend`] when an edit mutates content.
///
/// Backends do not track document revisions; [`TextDocument`] stamps `revision` when
/// publishing [`TextEditDelta`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub old_start: usize,
    pub old_end: usize,
    pub new_len: usize,
    pub old_line_start: usize,
    pub old_line_end: usize,
    pub new_line_count: usize,
}

/// Compact `Copy` incremental edit record stored in [`TextDocument`]'s inline 16-slot ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextEditDelta {
    old_start: u32,
    old_end: u32,
    new_len: u32,
    old_line_start: u32,
    old_line_end: u32,
    new_line_count: u32,
    revision: u64,
}

impl TextEditDelta {
    const EMPTY: Self = Self {
        old_start: 0,
        old_end: 0,
        new_len: 0,
        old_line_start: 0,
        old_line_end: 0,
        new_line_count: 0,
        revision: 0,
    };

    fn from_change(change: TextChange, revision: u64) -> Self {
        Self {
            old_start: u32::try_from(change.old_start).unwrap_or(u32::MAX),
            old_end: u32::try_from(change.old_end).unwrap_or(u32::MAX),
            new_len: u32::try_from(change.new_len).unwrap_or(u32::MAX),
            old_line_start: u32::try_from(change.old_line_start).unwrap_or(u32::MAX),
            old_line_end: u32::try_from(change.old_line_end).unwrap_or(u32::MAX),
            new_line_count: u32::try_from(change.new_line_count).unwrap_or(u32::MAX),
            revision,
        }
    }

    /// Revision produced by this edit.
    #[inline]
    #[must_use]
    pub const fn revision(self) -> u64 {
        self.revision
    }

    /// Pre-edit UTF-8 byte range replaced.
    #[inline]
    #[must_use]
    pub const fn old_bytes(self) -> Range<usize> {
        (self.old_start as usize)..(self.old_end as usize)
    }

    /// Post-edit UTF-8 byte range occupied by the replacement text.
    #[inline]
    #[must_use]
    pub const fn new_bytes(self) -> Range<usize> {
        let start = self.old_start as usize;
        start..(start + self.new_len as usize)
    }

    /// Pre-edit 0-based line range affected (half-open).
    #[inline]
    #[must_use]
    pub const fn old_lines(self) -> Range<usize> {
        (self.old_line_start as usize)..(self.old_line_end as usize)
    }

    /// Post-edit 0-based line range spanned by the replacement (half-open).
    #[inline]
    #[must_use]
    pub const fn new_lines(self) -> Range<usize> {
        let start = self.old_line_start as usize;
        start..(start + self.new_line_count as usize)
    }

    /// Map a pre-edit byte offset across this edit with explicit insertion affinity.
    #[inline]
    #[must_use]
    pub const fn map_offset(self, offset: usize, affinity: EditAffinity) -> usize {
        let start = self.old_start as usize;
        let end = self.old_end as usize;
        let new_len = self.new_len as usize;
        if offset < start {
            offset
        } else if start == end && offset == start {
            match affinity {
                EditAffinity::Before => start,
                EditAffinity::After => start + new_len,
            }
        } else if offset >= end {
            offset - (end - start) + new_len
        } else {
            match affinity {
                EditAffinity::Before => start,
                EditAffinity::After => start + new_len,
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct DeltaRing {
    slots: [TextEditDelta; DELTA_RING_CAPACITY],
    head: u8,
    count: u8,
}

impl Default for DeltaRing {
    fn default() -> Self {
        Self {
            slots: [TextEditDelta::EMPTY; DELTA_RING_CAPACITY],
            head: 0,
            count: 0,
        }
    }
}

impl DeltaRing {
    fn push(&mut self, delta: TextEditDelta) {
        self.slots[usize::from(self.head)] = delta;
        self.head = (self.head + 1) % (DELTA_RING_CAPACITY as u8);
        if usize::from(self.count) < DELTA_RING_CAPACITY {
            self.count += 1;
        }
    }

    fn since(&self, current_rev: u64, prev_rev: u64) -> Option<TextEditDeltas> {
        if prev_rev > current_rev {
            return None;
        }
        let needed = current_rev - prev_rev;
        if needed == 0 {
            return Some(TextEditDeltas::empty());
        }
        if needed > u64::from(self.count) {
            return None;
        }
        let len = needed as usize;
        let mut out = [TextEditDelta::EMPTY; DELTA_RING_CAPACITY];
        let start = (usize::from(self.head) + DELTA_RING_CAPACITY - len) % DELTA_RING_CAPACITY;
        for (i, slot) in out.iter_mut().enumerate().take(len) {
            *slot = self.slots[(start + i) % DELTA_RING_CAPACITY];
        }
        Some(TextEditDeltas {
            slots: out,
            front: 0,
            back: len as u8,
        })
    }
}

/// Zero-allocation stack-owned iterator over [`TextEditDelta`]s returned by
/// [`TextDocument::edits_since`].
#[derive(Clone, Debug)]
pub struct TextEditDeltas {
    slots: [TextEditDelta; DELTA_RING_CAPACITY],
    front: u8,
    back: u8,
}

impl TextEditDeltas {
    #[inline]
    const fn empty() -> Self {
        Self {
            slots: [TextEditDelta::EMPTY; DELTA_RING_CAPACITY],
            front: 0,
            back: 0,
        }
    }
}

impl Iterator for TextEditDeltas {
    type Item = TextEditDelta;

    #[inline]
    fn next(&mut self) -> Option<TextEditDelta> {
        if self.front >= self.back {
            return None;
        }
        let item = self.slots[usize::from(self.front)];
        self.front += 1;
        Some(item)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = usize::from(self.back.saturating_sub(self.front));
        (rem, Some(rem))
    }
}

impl DoubleEndedIterator for TextEditDeltas {
    #[inline]
    fn next_back(&mut self) -> Option<TextEditDelta> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        Some(self.slots[usize::from(self.back)])
    }
}

impl ExactSizeIterator for TextEditDeltas {}
impl FusedIterator for TextEditDeltas {}

/// Pluggable UTF-8 storage backend for [`TextDocument`].
///
/// Pull-based [`Self::chunk_at`] and [`Self::chunk_before`] keep this trait object-safe
/// and minimal while enabling bidirectional, zero-allocation Rust iterators on [`TextSlice`].
pub trait TextBufferBackend: 'static {
    fn len(&self) -> usize;

    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Maximum byte limit (`None` for unbounded Rope / PieceTable / GapBuffer backends).
    fn capacity(&self) -> Option<usize>;

    /// Update the byte limit if supported by this backend.
    fn set_capacity(&mut self, capacity: usize) -> Result<(), TextEditError>;

    /// Returns `true` if `byte` lies on a UTF-8 char boundary (including `0` and `len()`).
    fn is_char_boundary(&self, byte: usize) -> bool;

    /// Total line count (`>= 1`, equal to newline count + 1).
    fn line_count(&self) -> usize;

    /// 0-based line index containing UTF-8 offset `byte`.
    fn byte_to_line(&self, byte: usize) -> usize;

    /// Byte range of 0-based `line` (including trailing `\n` if present).
    fn line_range(&self, line: usize) -> Option<Range<usize>>;

    /// Contiguous UTF-8 chunk starting at validated char boundary `byte`, or `""` at `len()`.
    fn chunk_at(&self, byte: usize) -> &str;

    /// Contiguous UTF-8 chunk ending at validated char boundary `byte`, or `""` at `0`.
    fn chunk_before(&self, byte: usize) -> &str;

    /// Atomically replace UTF-8 byte `range` with `text`.
    /// Returns `Ok(None)` when the replacement leaves content unchanged.
    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
    ) -> Result<Option<TextChange>, TextEditError>;

    fn clone_box(&self) -> Box<dyn TextBufferBackend>;

    /// Default 3-byte UTF-8 boundary floor.
    fn floor_char_boundary(&self, byte: usize) -> usize {
        let mut b = byte.min(self.len());
        while b > 0 && !self.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    /// Default 3-byte UTF-8 boundary ceil.
    fn ceil_char_boundary(&self, byte: usize) -> usize {
        let len = self.len();
        let mut b = byte.min(len);
        while b < len && !self.is_char_boundary(b) {
            b += 1;
        }
        b
    }

    /// Default `O(1)` contiguous check built on [`Self::chunk_at`].
    fn slice_contiguous(&self, range: Range<usize>) -> Option<&str> {
        if range.start > range.end || range.end > self.len() {
            return None;
        }
        if range.is_empty() {
            return Some("");
        }
        if !self.is_char_boundary(range.start) || !self.is_char_boundary(range.end) {
            return None;
        }
        let chunk = self.chunk_at(range.start);
        (chunk.len() >= range.len()).then(|| &chunk[..range.len()])
    }

    /// Default stack-windowed cross-chunk grapheme boundary check (0 heap allocs).
    fn is_grapheme_boundary(&self, byte: usize) -> bool {
        if byte == 0 || byte == self.len() {
            return true;
        }
        if byte > self.len() || !self.is_char_boundary(byte) {
            return false;
        }
        let mut buf = [0u8; 256];
        let (win, rel) = fill_grapheme_window(self, byte, &mut buf);
        textflow::unicode::is_grapheme_boundary(win, rel)
    }

    /// Default stack-windowed cross-chunk grapheme floor (0 heap allocs).
    fn floor_grapheme_boundary(&self, byte: usize) -> usize {
        if byte >= self.len() {
            return self.len();
        }
        if byte == 0 {
            return 0;
        }
        let target = self.floor_char_boundary(byte);
        let mut buf = [0u8; 256];
        let (win, rel) = fill_grapheme_window(self, target, &mut buf);
        let win_start = target - rel;
        win_start + textflow::unicode::floor_grapheme_boundary(win, rel)
    }

    /// Default stack-windowed cross-chunk previous grapheme boundary (0 heap allocs).
    fn prev_grapheme_boundary(&self, byte: usize) -> Option<usize> {
        if byte == 0 || self.is_empty() {
            return None;
        }
        let target = if byte > self.len() {
            self.len()
        } else {
            self.floor_char_boundary(byte)
        };
        if target == 0 {
            return Some(0);
        }
        let mut buf = [0u8; 256];
        let (win, rel) = fill_grapheme_window(self, target, &mut buf);
        let win_start = target - rel;
        textflow::unicode::prev_grapheme_boundary(win, rel).map(|p| win_start + p)
    }

    /// Default stack-windowed cross-chunk next grapheme boundary (0 heap allocs).
    fn next_grapheme_boundary(&self, byte: usize) -> Option<usize> {
        if byte >= self.len() {
            return None;
        }
        let target = self.floor_char_boundary(byte);
        let mut buf = [0u8; 256];
        let (win, rel) = fill_grapheme_window(self, target, &mut buf);
        let win_start = target - rel;
        textflow::unicode::next_grapheme_boundary(win, rel).map(|n| win_start + n)
    }
}

/// Fill a 256-byte stack UTF-8 window centered around `pivot` (`pivot` is a char boundary),
/// extending backwards to preserve Regional Indicator parity when `pivot` sits inside a flag run.
fn fill_grapheme_window<'b, B: TextBufferBackend + ?Sized>(
    backend: &B,
    pivot: usize,
    buf: &'b mut [u8; 256],
) -> (&'b str, usize) {
    const MAX_BACK: usize = 128;
    const MAX_FWD: usize = 128;
    let doc_len = backend.len();

    // Determine window start up to MAX_BACK bytes before `pivot`.
    let mut win_start = backend.ceil_char_boundary(pivot.saturating_sub(MAX_BACK));
    if win_start > pivot {
        win_start = pivot;
    }

    // Check Regional Indicator parity immediately preceding `win_start` when the byte at
    // `win_start` is itself a Regional Indicator (U+1F1E6..=U+1F1FF, 4 UTF-8 bytes).
    if win_start > 0 {
        let first_at_win = backend.chunk_at(win_start).chars().next();
        if first_at_win.is_some_and(|c| matches!(c as u32, 0x1F1E6..=0x1F1FF)) {
            let mut ri_before = 0usize;
            let mut probe = win_start;
            while probe > 0 {
                let prev_chunk = backend.chunk_before(probe);
                if prev_chunk.is_empty() {
                    break;
                }
                let mut stopped = false;
                for ch in prev_chunk.chars().rev() {
                    if matches!(ch as u32, 0x1F1E6..=0x1F1FF) {
                        ri_before += 1;
                        probe -= ch.len_utf8();
                    } else {
                        stopped = true;
                        break;
                    }
                }
                if stopped {
                    break;
                }
            }
            // If an odd number of RIs preceded `win_start`, step back 1 more RI (4 bytes)
            // if space allows, or advance `win_start` by 4 bytes so parity matches doc start.
            if ri_before % 2 == 1 {
                if win_start >= 4 && (pivot - (win_start - 4)) <= MAX_BACK + 4 {
                    win_start -= 4;
                } else if win_start + 4 <= pivot {
                    win_start += 4;
                }
            }
        }
    }

    let win_end = backend.floor_char_boundary((pivot + MAX_FWD).min(doc_len));
    let mut written = 0usize;
    let mut cursor = win_start;
    while cursor < win_end && written < buf.len() {
        let chunk = backend.chunk_at(cursor);
        if chunk.is_empty() {
            break;
        }
        let max_copy = (win_end - cursor).min(buf.len() - written);
        let take = if chunk.len() <= max_copy {
            chunk.len()
        } else {
            let mut t = max_copy;
            while t > 0 && !chunk.is_char_boundary(t) {
                t -= 1;
            }
            t
        };
        if take == 0 {
            break;
        }
        buf[written..written + take].copy_from_slice(&chunk.as_bytes()[..take]);
        written += take;
        cursor += take;
    }

    let s = core::str::from_utf8(&buf[..written]).expect("window boundaries are valid UTF-8");
    let rel = (pivot - win_start).min(s.len());
    (s, rel)
}

/// UTF-8 document with pluggable storage, observable revisions, and an inline 16-slot
/// incremental edit log.
///
/// Register with `app.add_model(document).finish()`, or declare an owned field with
/// `model!(owned TextDocument)`. Default [`Self::new`] uses a 32-byte inline stack buffer
/// (zero heap allocation, zero vtable); large or rope-backed editors supply a custom
/// [`TextBufferBackend`] via [`Self::with_backend`].
#[crate::model(export)]
#[derive(Clone)]
pub struct TextDocument {
    #[export(skip)]
    buffer: Storage,
    #[export(skip)]
    len: u32,
    #[export(skip)]
    capacity: u32,
    #[export(skip)]
    revision: u64,
    #[export(skip)]
    deltas: DeltaRing,
    #[export(skip)]
    history: Option<Box<UndoHistory<TextEditEntry>>>,
}

impl TextDocument {
    /// Construct a document backed by a custom [`TextBufferBackend`] without changing the concrete
    /// `TextDocument` type.
    #[must_use]
    pub fn with_backend(backend: impl TextBufferBackend) -> Self {
        let len = u32::try_from(backend.len()).unwrap_or(u32::MAX);
        Self {
            buffer: Storage::Custom(Box::new(backend)),
            len,
            capacity: 0,
            revision: 0,
            deltas: DeltaRing::default(),
            history: None,
        }
    }

    /// Construct an empty, unbounded line-indexed document backed by [`IndexedTextBuffer`].
    #[must_use]
    pub fn indexed() -> Self {
        Self::with_backend(IndexedTextBuffer::new())
    }

    /// Construct a line-indexed document initialized with `text`, suitable for multi-line source
    /// files and log buffers.
    #[must_use]
    pub fn indexed_from(text: &str) -> Self {
        Self::with_backend(IndexedTextBuffer::from_text(text))
    }

    fn extract_range_string(&self, range: &Range<usize>) -> Result<String, TextEditError> {
        if range.start > range.end {
            return Err(TextEditError::InvalidRange {
                start: range.start,
                end: range.end,
            });
        }
        let cur_len = self.len();
        if range.start > cur_len || !self.buffer.is_char_boundary(cur_len, range.start) {
            return Err(TextEditError::InvalidBoundary {
                offset: range.start,
            });
        }
        if range.end > cur_len || !self.buffer.is_char_boundary(cur_len, range.end) {
            return Err(TextEditError::InvalidBoundary { offset: range.end });
        }
        if range.is_empty() {
            return Ok(String::new());
        }
        let slice = TextSlice::new(&self.buffer, cur_len, range.start, range.end);
        let mut out = String::with_capacity(range.len());
        for chunk in slice.chunks() {
            out.push_str(chunk);
        }
        Ok(out)
    }

    fn replace_raw(&mut self, range: Range<usize>, text: &str) -> Result<bool, TextEditError> {
        let is_custom = matches!(self.buffer, Storage::Custom(_));
        if !is_custom {
            let cur_len = self.len as usize;
            self.buffer
                .flat_replacement_len(cur_len, self.capacity as usize, &range, text)?;
            if &self.buffer.flat_bytes(cur_len).unwrap()[range.clone()] == text.as_bytes() {
                return Ok(false);
            }
        } else if self.revision == u64::MAX && range.start <= range.end && range.end <= self.len() {
            let cur_len = self.len();
            if self.buffer.is_char_boundary(cur_len, range.start)
                && self.buffer.is_char_boundary(cur_len, range.end)
                && TextSlice::new(&self.buffer, cur_len, range.start, range.end) == text
            {
                return Ok(false);
            }
        }
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or(TextEditError::RevisionExhausted)?;
        let change = self
            .buffer
            .replace(&mut self.len, self.capacity as usize, range, text)?;
        if let Some(change) = change {
            self.revision = next_revision;
            self.deltas
                .push(TextEditDelta::from_change(change, next_revision));
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn undo_impl(
        &mut self,
        mut restored_selections: Option<&mut Vec<(usize, usize)>>,
    ) -> Result<(), TextEditError> {
        if let Some(out) = restored_selections.as_deref_mut() {
            out.clear();
        }
        let Some(mut history) = self.history.take() else {
            return Ok(());
        };
        let mut restored = restored_selections;
        let result = history.undo_with(|entry| {
            let saved_rev = self.revision;
            let saved_deltas = self.deltas;
            for (applied, patch) in entry.patches.iter().rev().enumerate() {
                let range = patch.start..(patch.start + patch.inserted.len());
                if let Err(err) = self.replace_raw(range, &patch.deleted) {
                    // Roll back every patch already undone in reverse order directly via the
                    // buffer so capacity/revision errors never leave the document half-undone.
                    for rb in entry.patches.iter().rev().take(applied).rev() {
                        let rb_range = rb.start..(rb.start + rb.deleted.len());
                        let _ = self.buffer.replace(
                            &mut self.len,
                            self.capacity as usize,
                            rb_range,
                            &rb.inserted,
                        );
                    }
                    self.revision = saved_rev;
                    self.deltas = saved_deltas;
                    return Err(err);
                }
            }
            if let Some(out) = restored.as_deref_mut() {
                out.clear();
                out.extend_from_slice(&entry.before_selections);
            }
            Ok(())
        });
        self.history = Some(history);
        result.map(|_| ())
    }

    fn redo_impl(
        &mut self,
        mut restored_selections: Option<&mut Vec<(usize, usize)>>,
    ) -> Result<(), TextEditError> {
        if let Some(out) = restored_selections.as_deref_mut() {
            out.clear();
        }
        let Some(mut history) = self.history.take() else {
            return Ok(());
        };
        let mut restored = restored_selections;
        let result = history.redo_with(|entry| {
            let saved_rev = self.revision;
            let saved_deltas = self.deltas;
            for (applied, patch) in entry.patches.iter().enumerate() {
                let range = patch.start..(patch.start + patch.deleted.len());
                if let Err(err) = self.replace_raw(range, &patch.inserted) {
                    for rb in entry.patches[..applied].iter().rev() {
                        let rb_range = rb.start..(rb.start + rb.inserted.len());
                        let _ = self.buffer.replace(
                            &mut self.len,
                            self.capacity as usize,
                            rb_range,
                            &rb.deleted,
                        );
                    }
                    self.revision = saved_rev;
                    self.deltas = saved_deltas;
                    return Err(err);
                }
            }
            if let Some(out) = restored.as_deref_mut() {
                out.clear();
                out.extend_from_slice(&entry.after_selections);
            }
            Ok(())
        });
        self.history = Some(history);
        result.map(|_| ())
    }
}

#[crate::model]
impl TextDocument {
    pub fn new() -> Self {
        Self {
            buffer: Storage::Inline([0; INLINE_CAPACITY]),
            len: 0,
            capacity: INLINE_CAPACITY as u32,
            revision: 0,
            deltas: DeltaRing::default(),
            history: None,
        }
    }

    /// Read text through a zero-copy [`TextSlice`] view while its document borrow is alive.
    #[native(skip)]
    pub fn read<R>(&self, read: impl for<'a> FnOnce(TextSlice<'a>) -> R) -> R {
        let len = self.len();
        read(TextSlice::new(&self.buffer, len, 0, len))
    }

    /// Borrow the full text as `&str` without heap allocation for contiguous backends
    /// or chunked documents up to 256 bytes, returning `Err(TextEditError::ReserveFailed)`
    /// if a larger chunked backend cannot reserve temporary scratch memory.
    #[native(skip)]
    pub fn try_read_str<R>(&self, read: impl FnOnce(&str) -> R) -> Result<R, TextEditError> {
        let len = self.len();
        let slice = TextSlice::new(&self.buffer, len, 0, len);
        if let Some(s) = slice.as_str() {
            return Ok(read(s));
        }
        if len <= 256 {
            let mut stack = [0u8; 256];
            if let Some(s) = copy_chunks_to_stack(slice, &mut stack) {
                return Ok(read(s));
            }
        }
        let mut scratch = alloc::string::String::new();
        scratch
            .try_reserve_exact(len)
            .map_err(|_| TextEditError::ReserveFailed { capacity: len })?;
        for chunk in slice.chunks() {
            scratch.push_str(chunk);
        }
        Ok(read(scratch.as_str()))
    }

    /// Borrow the full text as `&str` without copying for contiguous backends (and without
    /// heap allocation for chunked backends up to 256 bytes).
    ///
    /// Only materializes a temporary `String` when a custom chunked backend exceeds 256 bytes
    /// across multiple chunks; use [`Self::try_read_str`] for fallible allocation on `no_std`.
    pub fn read_str<R>(&self, read: impl FnOnce(&str) -> R) -> R {
        let len = self.len();
        let slice = TextSlice::new(&self.buffer, len, 0, len);
        if let Some(s) = slice.as_str() {
            return read(s);
        }
        if len <= 256 {
            let mut stack = [0u8; 256];
            if let Some(s) = copy_chunks_to_stack(slice, &mut stack) {
                return read(s);
            }
        }
        let mut scratch = alloc::string::String::with_capacity(len);
        for chunk in slice.chunks() {
            scratch.push_str(chunk);
        }
        read(scratch.as_str())
    }

    pub fn len(&self) -> usize {
        self.buffer.len(self.len as usize)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[observe]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Configured byte limit, or `None` when backed by an unbounded [`TextBufferBackend`].
    #[observe]
    pub fn capacity(&self) -> Option<usize> {
        self.buffer.capacity(self.capacity as usize)
    }

    /// Return chronological incremental edits applied after `prev_revision`, or `None` if
    /// more than 16 edits have occurred since `prev_revision` (or `prev_revision > revision()`),
    /// signaling the consumer to perform a full resync.
    #[native(skip)]
    pub fn edits_since(&self, prev_revision: u64) -> Option<TextEditDeltas> {
        self.deltas.since(self.revision, prev_revision)
    }

    /// Prepare a byte limit without changing content. Failure preserves the previous limit and storage.
    pub fn set_capacity(&mut self, capacity: usize) -> Result<(), TextEditError> {
        let len = self.len();
        if capacity < len {
            return Err(TextEditError::Capacity {
                required: len,
                capacity,
            });
        }
        self.buffer.prepare(capacity)?;
        if !matches!(self.buffer, Storage::Custom(_)) {
            self.capacity = capacity as u32;
        }
        Ok(())
    }

    /// Enable undo/redo transaction history on this document with the given retention `limits`.
    /// If already enabled, updates the limits without discarding existing entries.
    #[native(skip)]
    pub fn enable_history(&mut self, limits: HistoryLimits) {
        match &mut self.history {
            Some(history) => history.set_limits(limits),
            None => self.history = Some(Box::new(UndoHistory::new(limits))),
        }
    }

    /// Disable and drop undo/redo history, freeing its memory.
    #[native(skip)]
    pub fn disable_history(&mut self) {
        self.history = None;
    }

    /// `true` when undo/redo history is enabled on this document.
    #[native(skip)]
    pub fn has_history(&self) -> bool {
        self.history.is_some()
    }

    /// Observable snapshot of undo/redo availability and clean save-point status.
    #[observe]
    #[native(skip)]
    pub fn history_summary(&self) -> HistorySummary {
        self.history
            .as_deref()
            .map_or(HistorySummary::default(), UndoHistory::summary)
    }

    /// Mark the current document state as clean (saved) and seal coalescing at this boundary.
    #[native(skip)]
    pub fn mark_saved(&mut self) {
        if let Some(history) = &mut self.history {
            history.mark_saved();
        }
    }

    /// `true` when history is enabled and currently at the saved point (or when history is off).
    #[native(skip)]
    pub fn is_clean(&self) -> bool {
        self.history.as_deref().is_none_or(UndoHistory::is_clean)
    }

    /// Seal the top undo entry so the next edit starts a fresh undo transaction.
    #[native(skip)]
    pub fn seal_history(&mut self) {
        if let Some(history) = &mut self.history {
            history.seal();
        }
    }

    /// Apply a single replacement with explicit edit classification, cursor/selection metadata,
    /// and optional timestamp for typing-burst coalescing.
    #[native(skip)]
    #[allow(clippy::too_many_arguments)]
    pub fn replace_with_history(
        &mut self,
        range: Range<usize>,
        text: &str,
        kind: TextEditKind,
        before_selections: Vec<(usize, usize)>,
        after_selections: Vec<(usize, usize)>,
        timestamp_ms: Option<u64>,
    ) -> Result<(), TextEditError> {
        let deleted = if self.history.is_some() {
            // Validate bounds, no-op equality, and capacity before allocating `deleted`.
            if range.start > range.end {
                return Err(TextEditError::InvalidRange {
                    start: range.start,
                    end: range.end,
                });
            }
            let cur_len = self.len();
            if range.start > cur_len || !self.buffer.is_char_boundary(cur_len, range.start) {
                return Err(TextEditError::InvalidBoundary {
                    offset: range.start,
                });
            }
            if range.end > cur_len || !self.buffer.is_char_boundary(cur_len, range.end) {
                return Err(TextEditError::InvalidBoundary { offset: range.end });
            }
            if TextSlice::new(&self.buffer, cur_len, range.start, range.end) == text {
                return Ok(());
            }
            if !matches!(self.buffer, Storage::Custom(_)) {
                self.buffer
                    .flat_replacement_len(cur_len, self.capacity as usize, &range, text)?;
            }
            self.extract_range_string(&range)?
        } else {
            String::new()
        };
        let changed = self.replace_raw(range.clone(), text)?;
        if !changed {
            return Ok(());
        }
        if let Some(history) = &mut self.history {
            let entry = TextEditEntry::single(
                TextEditPatch {
                    start: range.start,
                    deleted,
                    inserted: String::from(text),
                },
                kind,
                before_selections,
                after_selections,
            );
            let bytes = entry.memory_bytes();
            history.push_with_merge(entry, bytes, timestamp_ms, |prev, next| {
                let outcome = prev.try_merge(next);
                let updated = prev.memory_bytes();
                (outcome, updated)
            });
        }
        Ok(())
    }

    /// Atomically apply an ordered sequence of replacements (e.g. reverse-ordered multi-cursor
    /// edits or replace-all) as a single undo/redo transaction.
    #[native(skip)]
    pub fn apply_batch(
        &mut self,
        edits: &[(Range<usize>, &str)],
        before_selections: Vec<(usize, usize)>,
        after_selections: Vec<(usize, usize)>,
        timestamp_ms: Option<u64>,
    ) -> Result<(), TextEditError> {
        if edits.is_empty() {
            return Ok(());
        }
        let saved_rev = self.revision;
        let saved_deltas = self.deltas;
        let mut applied: Vec<TextEditPatch> = Vec::with_capacity(edits.len());

        for (range, text) in edits {
            let deleted = match self.extract_range_string(range) {
                Ok(s) => s,
                Err(err) => {
                    for patch in applied.iter().rev() {
                        let undo_range = patch.start..(patch.start + patch.inserted.len());
                        let _ = self.buffer.replace(
                            &mut self.len,
                            self.capacity as usize,
                            undo_range,
                            &patch.deleted,
                        );
                    }
                    self.revision = saved_rev;
                    self.deltas = saved_deltas;
                    return Err(err);
                }
            };
            match self.replace_raw(range.clone(), text) {
                Ok(true) => {
                    applied.push(TextEditPatch {
                        start: range.start,
                        deleted,
                        inserted: String::from(*text),
                    });
                }
                Ok(false) => {}
                Err(err) => {
                    for patch in applied.iter().rev() {
                        let undo_range = patch.start..(patch.start + patch.inserted.len());
                        let _ = self.buffer.replace(
                            &mut self.len,
                            self.capacity as usize,
                            undo_range,
                            &patch.deleted,
                        );
                    }
                    self.revision = saved_rev;
                    self.deltas = saved_deltas;
                    return Err(err);
                }
            }
        }

        if let Some(history) = &mut self.history
            && !applied.is_empty()
        {
            let entry = TextEditEntry::batch(applied, before_selections, after_selections);
            let bytes = entry.memory_bytes();
            history.push(entry, bytes, timestamp_ms);
            history.seal();
        }
        Ok(())
    }

    /// Undo the top history transaction (ergonomic zero-arg form for toolbar buttons / shortcuts).
    #[native(skip)]
    pub fn undo(&mut self) -> Result<(), TextEditError> {
        self.undo_impl(None)
    }

    /// Undo the top history transaction, writing its recorded `before_selections` into the
    /// caller-provided `restored_selections` buffer (reusing its capacity).
    #[native(skip)]
    pub fn undo_into(
        &mut self,
        restored_selections: &mut Vec<(usize, usize)>,
    ) -> Result<(), TextEditError> {
        self.undo_impl(Some(restored_selections))
    }

    /// Redo the next history transaction (ergonomic zero-arg form for toolbar buttons / shortcuts).
    #[native(skip)]
    pub fn redo(&mut self) -> Result<(), TextEditError> {
        self.redo_impl(None)
    }

    /// Redo the next history transaction, writing its recorded `after_selections` into the
    /// caller-provided `restored_selections` buffer (reusing its capacity).
    #[native(skip)]
    pub fn redo_into(
        &mut self,
        restored_selections: &mut Vec<(usize, usize)>,
    ) -> Result<(), TextEditError> {
        self.redo_impl(Some(restored_selections))
    }

    #[native(
        no_panic = "replacement validation rejects ranges outside the text or off UTF-8 boundaries before mutation"
    )]
    /// Atomically replace a UTF-8 byte range. An unchanged replacement does not advance the revision.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), TextEditError> {
        self.replace_with_history(
            range,
            text,
            TextEditKind::Other,
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    pub fn set_text(&mut self, text: &str) -> Result<(), TextEditError> {
        let len = self.len();
        self.replace(0..len, text)
    }
}

impl Default for TextDocument {
    fn default() -> Self {
        Self::new()
    }
}

fn copy_chunks_to_stack<'a>(slice: TextSlice<'_>, stack: &'a mut [u8; 256]) -> Option<&'a str> {
    let mut written = 0usize;
    for chunk in slice.chunks() {
        let bytes = chunk.as_bytes();
        let dst = stack.get_mut(written..written.checked_add(bytes.len())?)?;
        dst.copy_from_slice(bytes);
        written += bytes.len();
    }
    core::str::from_utf8(stack.get(..written)?).ok()
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/text_document/tests.rs"]
mod tests;
