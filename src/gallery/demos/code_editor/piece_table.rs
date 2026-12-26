//! Zero-copy piece table implementing [`TextBufferBackend`] over a static or shared base corpus.
//!
//! Keeps the read-only 100,000-line base text and its `u32` line-start table untouched in static
//! storage (or Flash `.rodata` on `no_std` MCUs) while live edits append only small delta pieces.

use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use crate::ui::widgets::text_document::{TextBufferBackend, TextChange, TextEditError};

#[cfg(not(feature = "std"))]
use super::corpus::Corpus;

/// Backing read-only base text and 0-based `u32` line-start table.
#[derive(Clone)]
pub(super) enum BaseSource {
    Static {
        source: &'static str,
        line_starts: &'static [u32],
    },
    #[cfg(not(feature = "std"))]
    Shared(Rc<Corpus>),
}

impl BaseSource {
    #[inline]
    pub(super) fn source(&self) -> &str {
        match self {
            Self::Static { source, .. } => source,
            #[cfg(not(feature = "std"))]
            Self::Shared(corpus) => &corpus.source,
        }
    }

    #[inline]
    pub(super) fn line_starts(&self) -> &[u32] {
        match self {
            Self::Static { line_starts, .. } => line_starts,
            #[cfg(not(feature = "std"))]
            Self::Shared(corpus) => &corpus.line_starts,
        }
    }

    #[inline]
    pub(super) fn line_count(&self) -> usize {
        self.line_starts().len().max(1)
    }

    #[inline]
    pub(super) fn line_start(&self, line: usize) -> usize {
        self.line_starts()[line] as usize
    }

    /// Number of `\n` bytes strictly in `source[0..pos]` via `O(log N)` binary search.
    #[inline]
    fn newlines_before(&self, pos: usize) -> usize {
        let starts = self.line_starts();
        let mut lo = 0usize;
        let mut hi = starts.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if (starts[mid] as usize) <= pos {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo.saturating_sub(1)
    }
}

#[inline]
fn count_newlines(bytes: &[u8]) -> usize {
    let mut count = 0usize;
    for &byte in bytes {
        if byte == b'\n' {
            count += 1;
        }
    }
    count
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PieceSrc {
    Base,
    Added,
}

#[derive(Clone, Copy, Debug)]
struct Piece {
    src: PieceSrc,
    start: usize,
    len: usize,
    newlines: usize,
}

/// Zero-copy piece-table [`TextBufferBackend`] for 100,000-line editing with minimal edit RAM.
#[derive(Clone)]
pub struct PieceTableBackend {
    base: BaseSource,
    pieces: Vec<Piece>,
    add_buf: String,
    total_bytes: usize,
    total_newlines: usize,
}

impl PieceTableBackend {
    /// Construct a piece table over a static or Flash-resident source and its `u32` line starts.
    ///
    /// `line_starts` must list the byte offset of every line (`line_starts[0] == 0`), matching the
    /// `\n` delimiters in `source`.
    #[must_use]
    pub fn from_static(source: &'static str, line_starts: &'static [u32]) -> Self {
        debug_assert!(
            if source.is_empty() {
                line_starts.is_empty() || line_starts == [0]
            } else {
                !line_starts.is_empty()
                    && line_starts[0] == 0
                    && (*line_starts.last().unwrap_or(&0) as usize) <= source.len()
            },
            "PieceTableBackend::from_static requires a valid 0-based line_starts table matching source"
        );
        Self::from_base(BaseSource::Static {
            source,
            line_starts,
        })
    }

    /// Construct a piece table over the default 100,000-line Rust corpus.
    #[must_use]
    pub fn default_corpus() -> Self {
        Self::from_base(default_base_source())
    }

    pub(super) fn from_base(base: BaseSource) -> Self {
        let total_bytes = base.source().len();
        let total_newlines = base.line_count().saturating_sub(1);
        let pieces = if total_bytes > 0 {
            vec![Piece {
                src: PieceSrc::Base,
                start: 0,
                len: total_bytes,
                newlines: total_newlines,
            }]
        } else {
            Vec::new()
        };
        Self {
            base,
            pieces,
            add_buf: String::new(),
            total_bytes,
            total_newlines,
        }
    }

    /// Reset all edits back to the original read-only base in `O(1)` time without cloning the base.
    pub fn reset(&mut self) {
        let total_bytes = self.base.source().len();
        let total_newlines = self.base.line_count().saturating_sub(1);
        self.pieces.clear();
        if total_bytes > 0 {
            self.pieces.push(Piece {
                src: PieceSrc::Base,
                start: 0,
                len: total_bytes,
                newlines: total_newlines,
            });
        }
        self.add_buf.clear();
        self.total_bytes = total_bytes;
        self.total_newlines = total_newlines;
    }

    #[inline]
    fn piece_str(&self, piece: Piece) -> &str {
        match piece.src {
            PieceSrc::Base => &self.base.source()[piece.start..piece.start + piece.len],
            PieceSrc::Added => &self.add_buf[piece.start..piece.start + piece.len],
        }
    }

    #[inline]
    fn newlines_in(&self, src: PieceSrc, start: usize, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        match src {
            PieceSrc::Base => {
                self.base.newlines_before(start + len) - self.base.newlines_before(start)
            }
            PieceSrc::Added => count_newlines(&self.add_buf.as_bytes()[start..start + len]),
        }
    }

    /// Byte offset relative to `piece.start` immediately after the `k`-th (0-based) `\n` in `piece`.
    fn after_kth_newline(&self, piece: Piece, k: usize) -> usize {
        match piece.src {
            PieceSrc::Base => {
                let base_nl = self.base.newlines_before(piece.start);
                let next_line_abs = self.base.line_start(base_nl + k + 1);
                next_line_abs - piece.start
            }
            PieceSrc::Added => {
                let bytes = &self.add_buf.as_bytes()[piece.start..piece.start + piece.len];
                let mut seen = 0usize;
                for (index, &byte) in bytes.iter().enumerate() {
                    if byte == b'\n' {
                        if seen == k {
                            return index + 1;
                        }
                        seen += 1;
                    }
                }
                piece.len
            }
        }
    }

    fn line_start_byte(&self, line: usize) -> usize {
        if line == 0 {
            return 0;
        }
        let target_nl = line - 1;
        let mut nl_acc = 0usize;
        let mut byte_acc = 0usize;
        for &piece in &self.pieces {
            if nl_acc + piece.newlines > target_nl {
                let rel = self.after_kth_newline(piece, target_nl - nl_acc);
                return byte_acc + rel;
            }
            nl_acc += piece.newlines;
            byte_acc += piece.len;
        }
        self.total_bytes
    }

    fn push_piece(out: &mut Vec<Piece>, piece: Piece) {
        if piece.len == 0 {
            return;
        }
        if let Some(last) = out.last_mut()
            && last.src == piece.src
            && last.start + last.len == piece.start
        {
            last.len += piece.len;
            last.newlines += piece.newlines;
            return;
        }
        out.push(piece);
    }
}

pub(super) fn default_base_source() -> BaseSource {
    #[cfg(feature = "std")]
    {
        let corpus = super::corpus::shared_corpus();
        BaseSource::Static {
            source: corpus.source.as_str(),
            line_starts: corpus.line_starts.as_slice(),
        }
    }
    #[cfg(not(feature = "std"))]
    {
        BaseSource::Shared(Rc::new(super::corpus::generate_corpus()))
    }
}

impl TextBufferBackend for PieceTableBackend {
    fn len(&self) -> usize {
        self.total_bytes
    }

    fn capacity(&self) -> Option<usize> {
        None
    }

    fn set_capacity(&mut self, _capacity: usize) -> Result<(), TextEditError> {
        Ok(())
    }

    fn is_char_boundary(&self, byte: usize) -> bool {
        if byte == 0 || byte == self.total_bytes {
            return true;
        }
        if byte > self.total_bytes {
            return false;
        }
        let mut acc = 0usize;
        for &piece in &self.pieces {
            if byte < acc + piece.len {
                let rel = byte - acc;
                return self.piece_str(piece).is_char_boundary(rel);
            }
            acc += piece.len;
            if byte == acc {
                return true;
            }
        }
        false
    }

    fn line_count(&self) -> usize {
        self.total_newlines + 1
    }

    fn byte_to_line(&self, byte: usize) -> usize {
        let clamped = byte.min(self.total_bytes);
        let mut byte_acc = 0usize;
        let mut nl_acc = 0usize;
        for &piece in &self.pieces {
            if clamped < byte_acc + piece.len {
                let rel = clamped - byte_acc;
                return nl_acc + self.newlines_in(piece.src, piece.start, rel);
            }
            byte_acc += piece.len;
            nl_acc += piece.newlines;
        }
        nl_acc
    }

    fn line_range(&self, line: usize) -> Option<Range<usize>> {
        let total = self.line_count();
        if line >= total {
            return None;
        }
        let start = self.line_start_byte(line);
        let end = if line + 1 < total {
            self.line_start_byte(line + 1)
        } else {
            self.total_bytes
        };
        Some(start..end)
    }

    fn chunk_at(&self, byte: usize) -> &str {
        if byte >= self.total_bytes {
            return "";
        }
        let mut acc = 0usize;
        for &piece in &self.pieces {
            if byte < acc + piece.len {
                let rel = byte - acc;
                return &self.piece_str(piece)[rel..];
            }
            acc += piece.len;
        }
        ""
    }

    fn chunk_before(&self, byte: usize) -> &str {
        if byte == 0 || self.total_bytes == 0 {
            return "";
        }
        let clamped = byte.min(self.total_bytes);
        let mut acc = 0usize;
        for &piece in &self.pieces {
            let end = acc + piece.len;
            if clamped <= end {
                let rel = clamped - acc;
                return &self.piece_str(piece)[..rel];
            }
            acc = end;
        }
        ""
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
    ) -> Result<Option<TextChange>, TextEditError> {
        if range.start > range.end {
            return Err(TextEditError::InvalidRange {
                start: range.start,
                end: range.end,
            });
        }
        if range.start > self.total_bytes || !self.is_char_boundary(range.start) {
            return Err(TextEditError::InvalidBoundary {
                offset: range.start,
            });
        }
        if range.end > self.total_bytes || !self.is_char_boundary(range.end) {
            return Err(TextEditError::InvalidBoundary { offset: range.end });
        }
        if range.is_empty() && text.is_empty() {
            return Ok(None);
        }

        // Fast O(1) reset path when replacing the full document back to its own base slice.
        let base_src = self.base.source();
        if range.start == 0
            && range.end == self.total_bytes
            && core::ptr::eq(text.as_ptr(), base_src.as_ptr())
            && text.len() == base_src.len()
        {
            let old_lines = self.line_count();
            let old_end = self.total_bytes;
            let new_len = base_src.len();
            let new_line_count = self.base.line_count();
            self.reset();
            return Ok(Some(TextChange {
                old_start: 0,
                old_end,
                new_len,
                old_line_start: 0,
                old_line_end: old_lines,
                new_line_count,
            }));
        }

        let old_line_start = self.byte_to_line(range.start);
        let old_line_end = self.byte_to_line(range.end) + 1;
        let new_nl = count_newlines(text.as_bytes());
        let new_line_count = new_nl + 1;

        let mut next = Vec::with_capacity(self.pieces.len() + 2);
        let mut inserted = false;
        let mut acc = 0usize;

        let add_piece = if !text.is_empty() {
            let start = self.add_buf.len();
            self.add_buf.push_str(text);
            Some(Piece {
                src: PieceSrc::Added,
                start,
                len: text.len(),
                newlines: new_nl,
            })
        } else {
            None
        };

        for &piece in &self.pieces {
            let p_start = acc;
            let p_end = acc + piece.len;
            acc = p_end;

            if p_end <= range.start {
                Self::push_piece(&mut next, piece);
                continue;
            }
            if p_start >= range.end {
                if !inserted {
                    if let Some(added) = add_piece {
                        Self::push_piece(&mut next, added);
                    }
                    inserted = true;
                }
                Self::push_piece(&mut next, piece);
                continue;
            }

            if range.start > p_start {
                let left_len = range.start - p_start;
                let left_nl = self.newlines_in(piece.src, piece.start, left_len);
                Self::push_piece(
                    &mut next,
                    Piece {
                        src: piece.src,
                        start: piece.start,
                        len: left_len,
                        newlines: left_nl,
                    },
                );
            }

            if !inserted {
                if let Some(added) = add_piece {
                    Self::push_piece(&mut next, added);
                }
                inserted = true;
            }

            if range.end < p_end {
                let skip = range.end - p_start;
                let right_len = piece.len - skip;
                let right_nl = self.newlines_in(piece.src, piece.start + skip, right_len);
                Self::push_piece(
                    &mut next,
                    Piece {
                        src: piece.src,
                        start: piece.start + skip,
                        len: right_len,
                        newlines: right_nl,
                    },
                );
            }
        }

        if !inserted && let Some(added) = add_piece {
            Self::push_piece(&mut next, added);
        }

        let mut total_bytes = 0usize;
        let mut total_newlines = 0usize;
        for &piece in &next {
            total_bytes += piece.len;
            total_newlines += piece.newlines;
        }
        self.pieces = next;
        self.total_bytes = total_bytes;
        self.total_newlines = total_newlines;

        Ok(Some(TextChange {
            old_start: range.start,
            old_end: range.end,
            new_len: text.len(),
            old_line_start,
            old_line_end,
            new_line_count,
        }))
    }

    fn clone_box(&self) -> Box<dyn TextBufferBackend> {
        Box::new(self.clone())
    }
}
