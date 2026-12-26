//! Symbolic monospace terminal font provider powered directly by `textflow::unicode`.
//!
//! Maps every Unicode extended grapheme cluster to a `GlyphId` without any raster
//! atlas or external Unicode dependencies:
//! - `GlyphId(0)` is reserved as `.notdef`.
//! - `GlyphId(1..=127)` direct-maps single-byte ASCII without touching the intern table.
//! - `GlyphId(128..=65534)` interns multi-byte / non-ASCII grapheme clusters in a
//!   bounded `RefCell` pool with epoch GC recycling that advances [`FontProvider::revision`].

use alloc::{rc::Rc, string::String, vec::Vec};
use core::cell::{Cell, RefCell};
use core::hash::{Hash, Hasher};

use hashbrown::HashTable;
use rustc_hash::FxHasher;
use textflow::bidi::Direction;
use textflow::shaping::{FontId, GlyphId, ShapeError, ShapeRequest, ShapedGlyph, TextRange};
use textflow::unicode::{AmbiguousWidth, CellWidth, graphemes};

use crate::core::cache::MaxSize;
use crate::render::font::{Font, FontManager, FontMetrics, FontProvider, RasterGlyph};
use crate::surface::tui::CellMetrics;
use crate::types::{Fixed, Rect, fixed::to_textflow};

const ASCII_MAX_ID: u16 = 127;
const INTERN_BASE_ID: u16 = 128;
const INTERN_MAX_SLOTS: usize = 60_000;
const INTERN_GC_HIGH_WATER: usize = 48_000;
const INTERN_ARENA_BYTE_CAP: usize = 256 * 1024;
const INTERN_GC_RETAIN_EPOCHS: u32 = 2;

/// Static 128-byte ASCII table so `with_glyph_text` for `GlyphId(1..=127)` borrows `&'static str`
/// with zero allocation and zero table lookup.
const ASCII_TABLE: &str = "\x00\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\
\x10\x11\x12\x13\x14\x15\x16\x17\x18\x19\x1a\x1b\x1c\x1d\x1e\x1f\
\x20!\"#$%&'()*+,-./0123456789:;<=>?\
@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\
`abcdefghijklmnopqrstuvwxyz{|}~\x7f";

const _: () = assert!(ASCII_TABLE.len() == 128 && ASCII_TABLE.as_bytes()[b'A' as usize] == b'A');

#[derive(Clone, Copy, Debug)]
struct InternSlot {
    start: u32,
    len: u16,
    cols: u8,
    last_epoch: u32,
}

#[derive(Default)]
struct InternPool {
    arena: String,
    slots: Vec<InternSlot>,
    scratch_arena: String,
    scratch_slots: Vec<InternSlot>,
    index: HashTable<u16>,
    epoch: u32,
    needs_gc: bool,
}

impl InternPool {
    fn hash_str(text: &str) -> u64 {
        let mut h = FxHasher::default();
        text.hash(&mut h);
        h.finish()
    }

    fn slot_str(&self, slot_idx: u16) -> Option<&str> {
        let slot = self.slots.get(usize::from(slot_idx))?;
        let start = slot.start as usize;
        let end = start + usize::from(slot.len);
        self.arena.get(start..end)
    }

    fn intern(&mut self, text: &str, cols: u8) -> GlyphId {
        let hash = Self::hash_str(text);
        if let Some(&slot_idx) = self.index.find(hash, |&idx| {
            self.slot_str(idx).is_some_and(|existing| existing == text)
        }) {
            self.slots[usize::from(slot_idx)].last_epoch = self.epoch;
            return GlyphId::new(INTERN_BASE_ID + slot_idx);
        }

        // Never compact mid-frame (renumbering slots would invalidate already-shaped GlyphIds
        // in the current frame); instead signal frame-boundary GC and return `.notdef`.
        if self.slots.len() >= INTERN_MAX_SLOTS
            || self.arena.len().saturating_add(text.len()) > INTERN_ARENA_BYTE_CAP
        {
            self.needs_gc = true;
            return GlyphId::new(0);
        }

        let start = u32::try_from(self.arena.len()).unwrap_or(u32::MAX);
        let len = u16::try_from(text.len()).unwrap_or(u16::MAX);
        if start == u32::MAX || len == u16::MAX {
            self.needs_gc = true;
            return GlyphId::new(0);
        }
        let slot_idx = self.slots.len() as u16;
        self.arena.push_str(text);
        self.slots.push(InternSlot {
            start,
            len,
            cols,
            last_epoch: self.epoch,
        });
        let arena = &self.arena;
        let slots = &self.slots;
        self.index.insert_unique(hash, slot_idx, |&idx| {
            let s = &slots[usize::from(idx)];
            let st = s.start as usize;
            let en = st + usize::from(s.len);
            Self::hash_str(&arena[st..en])
        });
        GlyphId::new(INTERN_BASE_ID + slot_idx)
    }

    fn collect(&mut self, revision: &Cell<u64>) {
        // Retain only recently-touched clusters; if still too full, reset completely.
        // Reuses retained scratch storage so GC stays steady-state allocation-free.
        let cutoff = self.epoch.saturating_sub(INTERN_GC_RETAIN_EPOCHS);
        self.scratch_arena.clear();
        self.scratch_slots.clear();
        for slot in &self.slots {
            if slot.last_epoch >= cutoff {
                let start = slot.start as usize;
                let end = start + usize::from(slot.len);
                if let Some(text) = self.arena.get(start..end) {
                    let new_start = self.scratch_arena.len() as u32;
                    self.scratch_arena.push_str(text);
                    self.scratch_slots.push(InternSlot {
                        start: new_start,
                        len: slot.len,
                        cols: slot.cols,
                        last_epoch: slot.last_epoch,
                    });
                }
            }
        }
        if self.scratch_slots.len() >= (INTERN_MAX_SLOTS * 9) / 10
            || self.scratch_arena.len() >= (INTERN_ARENA_BYTE_CAP * 9) / 10
        {
            self.scratch_arena.clear();
            self.scratch_slots.clear();
        }
        core::mem::swap(&mut self.arena, &mut self.scratch_arena);
        core::mem::swap(&mut self.slots, &mut self.scratch_slots);
        self.scratch_arena.clear();
        self.scratch_slots.clear();
        self.needs_gc = false;
        self.index.clear();
        let arena = &self.arena;
        let slots = &self.slots;
        for (i, slot) in slots.iter().enumerate() {
            let st = slot.start as usize;
            let en = st + usize::from(slot.len);
            let h = Self::hash_str(&arena[st..en]);
            self.index.insert_unique(h, i as u16, |&idx| {
                let s = &slots[usize::from(idx)];
                let a = s.start as usize;
                let b = a + usize::from(s.len);
                Self::hash_str(&arena[a..b])
            });
        }
        revision.set(revision.get().wrapping_add(1));
    }

    fn advance_epoch_and_collect(&mut self, revision: &Cell<u64>) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.needs_gc
            || self.slots.len() >= INTERN_GC_HIGH_WATER
            || self.arena.len() >= INTERN_ARENA_BYTE_CAP
        {
            self.collect(revision);
        }
    }

    fn memory_bytes(&self) -> usize {
        self.arena.capacity()
            + self.scratch_arena.capacity()
            + (self.slots.capacity() + self.scratch_slots.capacity())
                * core::mem::size_of::<InternSlot>()
            + self.index.capacity() * core::mem::size_of::<u16>()
    }
}

/// Symbolic terminal cell font provider backed by `textflow::unicode` grapheme and
/// cell-width tables.
pub struct TerminalFontProvider {
    face_id: FontId,
    cell_w: u16,
    cell_h: u16,
    ambiguous: AmbiguousWidth,
    revision: Cell<u64>,
    pool: RefCell<InternPool>,
}

impl TerminalFontProvider {
    /// Create a symbolic terminal font provider for the given cell coordinate scale and
    /// East Asian Ambiguous width policy.
    #[must_use]
    pub fn new(metrics: CellMetrics, ambiguous: AmbiguousWidth) -> Self {
        Self {
            face_id: FontId::new(0x5455_4901), // "TUI\x01"
            cell_w: metrics.cell_width_px(),
            cell_h: metrics.cell_height_px(),
            ambiguous,
            revision: Cell::new(1),
            pool: RefCell::new(InternPool::default()),
        }
    }

    /// Logical width of one terminal column.
    #[inline]
    pub const fn cell_width(&self) -> u16 {
        self.cell_w
    }

    /// Logical height of one terminal row.
    #[inline]
    pub const fn cell_height(&self) -> u16 {
        self.cell_h
    }

    /// Active East Asian Ambiguous width policy.
    #[inline]
    pub const fn ambiguous_width(&self) -> AmbiguousWidth {
        self.ambiguous
    }

    /// Advance the internal GC epoch and collect stale clusters at a frame boundary.
    pub fn tick_epoch(&self) {
        self.pool
            .borrow_mut()
            .advance_epoch_and_collect(&self.revision);
    }

    /// Number of currently interned non-ASCII / multi-codepoint clusters.
    pub fn interned_count(&self) -> usize {
        self.pool.borrow().slots.len()
    }

    /// Construct a default [`FontManager`] using this terminal font as its fallback face.
    #[must_use]
    pub fn default_font_manager(metrics: CellMetrics, ambiguous: AmbiguousWidth) -> FontManager {
        let provider = Rc::new(Self::new(metrics, ambiguous));
        let font = Font::from_provider("Terminal", metrics.cell_height_px(), provider);
        FontManager::new(MaxSize::Count(4), font)
    }

    #[inline]
    fn cols_for_cluster(&self, cluster: &str) -> u8 {
        if cluster == "\t" {
            // Baseline 1-cell advance; ParagraphLayout's TabStops expands to the tab stop.
            return 1;
        }
        CellWidth::of_with(cluster, self.ambiguous).cols()
    }

    #[inline]
    fn glyph_cols(&self, glyph: GlyphId) -> Option<u8> {
        let id = glyph.value();
        if id == 0 {
            return Some(1);
        }
        if id <= ASCII_MAX_ID {
            let b = id as u8;
            if b == b'\t' || (0x20..=0x7e).contains(&b) {
                return Some(1);
            }
            return Some(0);
        }
        let slot_idx = usize::from(id - INTERN_BASE_ID);
        self.pool.borrow().slots.get(slot_idx).map(|s| s.cols)
    }

    fn intern_cluster(&self, cluster: &str) -> (GlyphId, u8) {
        let bytes = cluster.as_bytes();
        if bytes.len() == 1 && bytes[0] > 0 && bytes[0] <= ASCII_MAX_ID as u8 {
            let b = bytes[0];
            let cols = if b == b'\t' || (0x20..=0x7e).contains(&b) {
                1
            } else {
                0
            };
            return (GlyphId::new(u16::from(b)), cols);
        }
        let cols = self.cols_for_cluster(cluster);
        let id = self.pool.borrow_mut().intern(cluster, cols);
        let effective_cols = if id.value() == 0 { 1 } else { cols };
        (id, effective_cols)
    }
}

impl FontProvider for TerminalFontProvider {
    fn face_id(&self) -> FontId {
        self.face_id
    }

    fn revision(&self) -> u64 {
        self.revision.get()
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        let code = ch as u32;
        if code > 0 && code <= u32::from(ASCII_MAX_ID) {
            return Some(GlyphId::new(code as u16));
        }
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let (id, _) = self.intern_cluster(s);
        Some(id)
    }

    fn glyph_advance(&self, glyph: GlyphId, _ppem: u16) -> Option<Fixed> {
        let cols = self.glyph_cols(glyph)?;
        Some(Fixed::from_int(i32::from(cols) * i32::from(self.cell_w)))
    }

    fn raster(
        &self,
        _glyph: GlyphId,
        _layout_ppem: u16,
        _output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        None
    }

    fn metrics(&self, _ppem: u16) -> FontMetrics {
        FontMetrics {
            ascender: Fixed::from_int(i32::from(self.cell_h)),
            descender: Fixed::ZERO,
            line_height: Fixed::from_int(i32::from(self.cell_h)),
        }
    }

    fn snap_ppem(&self, _ppem: u16) -> u16 {
        self.cell_h
    }

    fn supports_complex_shaping(&self) -> bool {
        false
    }

    fn has_kerning(&self) -> bool {
        false
    }

    fn memory_bytes(&self) -> usize {
        self.pool.borrow().memory_bytes()
    }

    fn covers(&self, cluster: &str) -> bool {
        !cluster.is_empty()
    }

    fn with_glyph_text(&self, glyph: GlyphId, visit: &mut dyn FnMut(&str)) -> bool {
        let id = glyph.value();
        if id == 0 {
            visit("\u{FFFD}");
            return true;
        }
        if id <= ASCII_MAX_ID {
            let idx = usize::from(id);
            visit(&ASCII_TABLE[idx..idx + 1]);
            return true;
        }
        let slot_idx = id - INTERN_BASE_ID;
        let pool = self.pool.borrow();
        let Some(text) = pool.slot_str(slot_idx) else {
            return false;
        };
        visit(text);
        true
    }

    fn glyph_ink_bounds(&self, glyph: GlyphId, _ppem: u16) -> Option<Rect> {
        let cols = self.glyph_cols(glyph)?;
        if cols == 0 {
            return None;
        }
        Some(Rect::new(
            0,
            0,
            i32::from(cols) * i32::from(self.cell_w),
            i32::from(self.cell_h),
        ))
    }

    fn on_frame_start(&self) {
        self.tick_epoch();
    }

    fn custom_shape_into(
        &self,
        _ppem: u16,
        request: &ShapeRequest<'_>,
        output: &mut [ShapedGlyph],
    ) -> Option<Result<usize, ShapeError>> {
        if request.range.start > request.range.end
            || request.range.end > request.text.len()
            || !request.text.is_char_boundary(request.range.start)
            || !request.text.is_char_boundary(request.range.end)
        {
            return Some(Err(ShapeError::InvalidTextRange));
        }
        if request.text.len() > u32::MAX as usize {
            return Some(Err(ShapeError::TextTooLong));
        }
        let slice = &request.text[request.range.clone()];
        let mut count = 0usize;
        let mut iter = graphemes(slice);
        while let Some(cluster) = iter.next() {
            if count >= output.len() {
                let remaining = 1 + iter.count();
                return Some(Err(ShapeError::InsufficientCapacity {
                    required: count + remaining,
                }));
            }
            let (glyph_id, cols) = self.intern_cluster(cluster.text);
            let start = request.range.start + cluster.range.start;
            let end = request.range.start + cluster.range.end;
            let mut shaped = ShapedGlyph::new(glyph_id, TextRange::new(start as u32, end as u32));
            shaped.advance.x =
                to_textflow(Fixed::from_int(i32::from(cols) * i32::from(self.cell_w)));
            output[count] = shaped;
            count += 1;
        }
        if request.direction == Direction::RightToLeft {
            output[..count].reverse();
        }
        Some(Ok(count))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/render/font/terminal.rs"]
mod tests;
