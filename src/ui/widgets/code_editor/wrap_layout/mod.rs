//! First-class soft-wrap layout ([`CodeWrap`], [`VisualRowMap`]) and bounded visible-line [`LineCache`].

pub(crate) mod cache;

pub(crate) use cache::{CachedLine, LineCache};

use alloc::string::String;
use alloc::vec::Vec;
use core::num::NonZeroU16;

use crate::types::Fixed;
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::{TextEditDelta, TextSlice};

use super::diagnostics::strip_line_ending;

/// Soft-wrap mode for [`super::CodeEditor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CodeWrap {
    /// No soft wrapping; long lines scroll horizontally (`ScrollOffset.x`).
    #[default]
    None,
    /// Soft-wrap lines at the code viewport width (horizontal scrollbar auto-hides).
    Viewport,
    /// Soft-wrap lines at an explicit column width (in space-widths, e.g. 80 or 100).
    Column(NonZeroU16),
}

impl CodeWrap {
    /// Construct [`CodeWrap::Column`] (`0` falls back to [`CodeWrap::None`]).
    #[inline]
    #[must_use]
    pub const fn column(cols: u16) -> Self {
        match NonZeroU16::new(cols) {
            Some(n) => Self::Column(n),
            None => Self::None,
        }
    }

    /// Resolve effective wrap width in logical units (`None` when [`CodeWrap::None`]).
    #[inline]
    #[must_use]
    pub fn resolve_width(self, code_viewport_w: Fixed, space_advance: Fixed) -> Option<Fixed> {
        match self {
            Self::None => None,
            Self::Viewport => {
                let w = code_viewport_w.max(space_advance.max(Fixed::ONE));
                Some(w)
            }
            Self::Column(cols) => {
                let step = space_advance.max(Fixed::ONE);
                Some(super::safe_mul_fixed(usize::from(cols.get()), step).max(step))
            }
        }
    }
}

const BLOCK_SIZE: usize = 64;
/// Maximum offscreen lines measured synchronously on wrap-width change before falling back to
/// fast byte-length estimation + incremental convergence on scroll/paint.
const SYNC_WRAP_BUDGET: usize = 2_048;

/// Chunked prefix-sum map between 0-based logical lines and wrapped visual rows.
///
/// - Under [`CodeWrap::None`]: allocates **0 bytes**; every query is O(1).
/// - Under [`CodeWrap::Viewport`] / [`CodeWrap::Column`]: stores `u16` visual row count per line
///   plus 64-line block sums (`u32`), enabling O(1) single-line updates and fast bidirectional
///   mapping even on 100,000-line files.
#[derive(Clone, Debug, Default)]
pub(crate) struct VisualRowMap {
    wrapping: bool,
    line_count: usize,
    total_rows: usize,
    line_rows: Vec<u16>,
    block_sums: Vec<u32>,
    last_wrap_width_bits: i32,
    last_space_adv_bits: i32,
    last_tab_size: TabSize,
    measure_scratch: String,
}

impl VisualRowMap {
    #[inline]
    #[allow(dead_code)]
    pub(crate) const fn is_wrapping(&self) -> bool {
        self.wrapping
    }

    #[inline]
    pub(crate) const fn total_rows(&self) -> usize {
        if self.wrapping {
            self.total_rows
        } else {
            self.line_count
        }
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) const fn line_count(&self) -> usize {
        self.line_count
    }

    #[inline]
    pub(crate) fn line_rows(&self, line: usize) -> usize {
        if !self.wrapping {
            return 1;
        }
        self.line_rows.get(line).copied().map_or(1, usize::from)
    }

    /// Map 0-based logical `line` to its starting 0-based visual row.
    pub(crate) fn line_to_visual_row(&self, line: usize) -> usize {
        if !self.wrapping || line == 0 {
            return line.min(self.line_count);
        }
        let clamped = line.min(self.line_rows.len());
        let full_blocks = clamped / BLOCK_SIZE;
        let mut sum = 0usize;
        for &b in &self.block_sums[..full_blocks] {
            sum += b as usize;
        }
        let rem_start = full_blocks * BLOCK_SIZE;
        for &r in &self.line_rows[rem_start..clamped] {
            sum += usize::from(r);
        }
        sum
    }

    /// Map 0-based visual row `vrow` to `(logical_line, sub_row)`.
    pub(crate) fn visual_row_to_line(&self, vrow: usize) -> (usize, usize) {
        if self.line_count == 0 {
            return (0, 0);
        }
        if !self.wrapping {
            return (vrow.min(self.line_count - 1), 0);
        }
        if vrow >= self.total_rows {
            let last = self.line_rows.len().saturating_sub(1);
            let rows = self.line_rows.get(last).copied().unwrap_or(1).max(1) as usize;
            return (last, rows - 1);
        }
        let mut rem = vrow;
        let mut block = 0usize;
        while block < self.block_sums.len() {
            let bs = self.block_sums[block] as usize;
            if rem < bs {
                break;
            }
            rem -= bs;
            block += 1;
        }
        let base = block * BLOCK_SIZE;
        if base >= self.line_rows.len() {
            let last = self.line_rows.len().saturating_sub(1);
            let rows = self.line_rows.get(last).copied().unwrap_or(1).max(1) as usize;
            return (last, rows - 1);
        }
        let end = (base + BLOCK_SIZE).min(self.line_rows.len());
        for (offset, &rows) in self.line_rows[base..end].iter().enumerate() {
            let r = usize::from(rows.max(1));
            if rem < r {
                return (base + offset, rem);
            }
            rem -= r;
        }
        let last = self.line_rows.len().saturating_sub(1);
        (last, 0)
    }

    /// Update one logical line's exact wrapped row count in O(1) (0 heap allocations).
    pub(crate) fn set_line_rows(&mut self, line: usize, rows: usize) -> bool {
        if !self.wrapping || line >= self.line_rows.len() {
            return false;
        }
        let clamped = rows.clamp(1, u16::MAX as usize) as u16;
        let prev = self.line_rows[line];
        if prev == clamped {
            return false;
        }
        self.line_rows[line] = clamped;
        let blk = line / BLOCK_SIZE;
        if let Some(bs) = self.block_sums.get_mut(blk) {
            *bs = bs
                .saturating_sub(u32::from(prev))
                .saturating_add(u32::from(clamped));
        }
        self.total_rows = self
            .total_rows
            .saturating_sub(usize::from(prev))
            .saturating_add(usize::from(clamped));
        true
    }

    /// Reconcile map configuration (`wrap_width`, `space_advance`, `tab_size`, `line_count`).
    /// Returns `true` when wrap geometry changed and callers should re-anchor vertical scroll.
    pub(crate) fn sync_config(
        &mut self,
        doc: TextSlice<'_>,
        wrap_width: Option<Fixed>,
        space_advance: Fixed,
        tab_size: TabSize,
    ) -> bool {
        let line_count = doc.line_count().max(1);
        let Some(max_w) = wrap_width else {
            let changed = self.wrapping;
            self.wrapping = false;
            self.line_count = line_count;
            self.total_rows = line_count;
            // Release wrap storage when switching back to `CodeWrap::None`.
            self.line_rows.clear();
            self.block_sums.clear();
            self.last_wrap_width_bits = 0;
            return changed;
        };

        let w_bits = max_w.to_bits();
        let s_bits = space_advance.to_bits();
        let needs_rebuild = !self.wrapping
            || self.line_rows.len() != line_count
            || self.last_wrap_width_bits != w_bits
            || self.last_space_adv_bits != s_bits
            || self.last_tab_size != tab_size;
        if !needs_rebuild {
            self.line_count = line_count;
            return false;
        }

        self.wrapping = true;
        self.line_count = line_count;
        self.last_wrap_width_bits = w_bits;
        self.last_space_adv_bits = s_bits;
        self.last_tab_size = tab_size;

        let cols = ((max_w / space_advance.max(Fixed::ONE)).floor().to_int()).max(1) as usize;
        let tab_cols = match tab_size {
            TabSize::None => 1usize,
            TabSize::Spaces(n) => usize::from(n.get()),
            TabSize::Px(px) => {
                (px / space_advance.max(Fixed::ONE)).floor().to_int().max(1) as usize
            }
        };

        self.line_rows.clear();
        self.line_rows.reserve(line_count);
        let exact_limit = line_count.min(SYNC_WRAP_BUDGET);
        let scratch = &mut self.measure_scratch;
        for l in 0..line_count {
            let rows = if l < exact_limit {
                estimate_line_wrap_rows_exact(doc, l, cols, tab_cols, scratch)
            } else if let Some(range) = doc.line_range(l) {
                // Fast O(log N) byte estimate for huge offscreen tails; exact height writes back
                // the instant a line enters the visible `LineCache` window.
                let approx_chars = range.len().saturating_sub(1);
                approx_chars.div_ceil(cols).max(1)
            } else {
                1
            };
            self.line_rows.push(rows.clamp(1, u16::MAX as usize) as u16);
        }
        self.rebuild_block_sums();
        true
    }

    /// Apply only the structural line-splice portion of one [`TextEditDelta`] (without resizing
    /// to final `line_count` or reading the final document mid-batch). Returns `true` when line
    /// counts changed and [`Self::finish_deltas`] must rebuild block sums.
    pub(crate) fn apply_delta_structural(&mut self, delta: TextEditDelta) -> bool {
        if !self.wrapping {
            return false;
        }
        let old_lines = delta.old_lines();
        let new_lines = delta.new_lines();
        let start = old_lines.start.min(self.line_rows.len());
        let end = old_lines.end.min(self.line_rows.len());
        if old_lines.len() == new_lines.len() && end - start == new_lines.len() {
            return false;
        }
        self.line_rows
            .splice(start..end, core::iter::repeat_n(1u16, new_lines.len()));
        true
    }

    /// Finalize one or more [`Self::apply_delta_structural`] updates against the final `doc`,
    /// re-measuring only the dirty line range and rebuilding block sums at most once.
    pub(crate) fn finish_deltas(
        &mut self,
        doc: TextSlice<'_>,
        wrap_width: Option<Fixed>,
        space_advance: Fixed,
        tab_size: TabSize,
        dirty_lines: Option<core::ops::Range<usize>>,
        mut structural: bool,
    ) {
        self.line_count = doc.line_count().max(1);
        if !self.wrapping {
            self.total_rows = self.line_count;
            return;
        }
        let Some(max_w) = wrap_width else {
            self.wrapping = false;
            self.line_rows.clear();
            self.block_sums.clear();
            self.total_rows = self.line_count;
            return;
        };
        if self.line_rows.len() != self.line_count {
            self.line_rows.resize(self.line_count, 1);
            structural = true;
        }
        let cols = ((max_w / space_advance.max(Fixed::ONE)).floor().to_int()).max(1) as usize;
        let tab_cols = match tab_size {
            TabSize::None => 1usize,
            TabSize::Spaces(n) => usize::from(n.get()),
            TabSize::Px(px) => {
                (px / space_advance.max(Fixed::ONE)).floor().to_int().max(1) as usize
            }
        };

        if let Some(dirty) = dirty_lines {
            let start = dirty.start.min(self.line_rows.len());
            let end = dirty.end.min(self.line_rows.len());
            if !structural {
                // Fast O(1) path: line count unchanged, update affected lines + block sums in place!
                for l in start..end {
                    let rows = if l - start < SYNC_WRAP_BUDGET {
                        estimate_line_wrap_rows_exact(
                            doc,
                            l,
                            cols,
                            tab_cols,
                            &mut self.measure_scratch,
                        )
                    } else if let Some(range) = doc.line_range(l) {
                        range.len().saturating_sub(1).div_ceil(cols).max(1)
                    } else {
                        1
                    };
                    self.set_line_rows(l, rows);
                }
                return;
            }
            for l in start..end {
                let rows = if l - start < SYNC_WRAP_BUDGET {
                    estimate_line_wrap_rows_exact(doc, l, cols, tab_cols, &mut self.measure_scratch)
                } else if let Some(range) = doc.line_range(l) {
                    range.len().saturating_sub(1).div_ceil(cols).max(1)
                } else {
                    1
                };
                self.line_rows[l] = rows.clamp(1, u16::MAX as usize) as u16;
            }
        }
        if structural {
            self.rebuild_block_sums();
        }
    }

    /// Incrementally update `VisualRowMap` for one [`TextEditDelta`] without rescanning the file.
    #[allow(dead_code)]
    pub(crate) fn apply_delta(
        &mut self,
        doc: TextSlice<'_>,
        delta: TextEditDelta,
        wrap_width: Option<Fixed>,
        space_advance: Fixed,
        tab_size: TabSize,
    ) {
        let structural = self.apply_delta_structural(delta);
        self.finish_deltas(
            doc,
            wrap_width,
            space_advance,
            tab_size,
            Some(delta.new_lines()),
            structural,
        );
    }

    fn rebuild_block_sums(&mut self) {
        self.block_sums.clear();
        let mut total = 0usize;
        for chunk in self.line_rows.chunks(BLOCK_SIZE) {
            let mut sum = 0u32;
            for &r in chunk {
                sum = sum.saturating_add(u32::from(r.max(1)));
            }
            self.block_sums.push(sum);
            total = total.saturating_add(sum as usize);
        }
        self.total_rows = total.max(1);
    }
}

/// Fast grapheme display-width soft-wrap row counter (zero heap allocs reusing `scratch`).
fn estimate_line_wrap_rows_exact(
    doc: TextSlice<'_>,
    line: usize,
    max_cols: usize,
    tab_cols: usize,
    scratch: &mut String,
) -> usize {
    let Some(range) = doc.line_range(line) else {
        return 1;
    };
    let slice = doc.slice(range);
    let text: &str = if let Some(s) = slice.as_str() {
        strip_line_ending(s)
    } else {
        scratch.clear();
        for chunk in slice.chunks() {
            scratch.push_str(chunk);
        }
        strip_line_ending(scratch)
    };
    if text.is_empty() || max_cols == 0 {
        return 1;
    }
    let mut rows = 1usize;
    let mut col = 0usize;
    let mut last_break_after_cols: Option<usize> = None;
    for g in textflow::unicode::graphemes(text) {
        let s = g.text;
        let adv = if s == "\t" {
            let next_stop = ((col / tab_cols) + 1) * tab_cols;
            (next_stop - col).max(1)
        } else {
            usize::from(textflow::unicode::CellWidth::of(s).cols()).max(1)
        };
        if col > 0 && col + adv > max_cols {
            rows += 1;
            if let Some(after) = last_break_after_cols {
                col = after + adv;
            } else {
                col = adv;
            }
            last_break_after_cols = None;
        } else {
            col += adv;
            if s.bytes().all(|b| b.is_ascii_whitespace()) {
                last_break_after_cols = Some(0);
            } else if let Some(after) = last_break_after_cols.as_mut() {
                *after += adv;
            }
        }
    }
    rows
}
