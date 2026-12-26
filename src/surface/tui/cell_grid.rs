//! Double-buffered terminal cell grid with 20-byte `Copy` internal cells,
//! swapped grapheme cluster arenas, Lead/Continuation tear healing, and
//! reusable OSC 8 hyperlink storage.

use alloc::string::String;
use alloc::vec::Vec;
use hashbrown::HashMap;
use rustc_hash::FxBuildHasher;
use textflow::unicode::WidthStability;

use crate::render::text_style::GlyphStyle;
use crate::types::Color;

use super::Cell;

/// Compact 4-byte UTF-8 / handle symbol encoding stored inside [`InternalCell`].
///
/// Uses invalid UTF-8 leading bytes as discriminants so every 1..=4 byte cluster
/// (ASCII, box-drawing `─│┌┐`, HalfBlock `▀▄█`, Braille `⠀`..`⣿`, wide CJK ideographs,
/// single-codepoint emoji `🚀`, and short combining clusters like `é`) lives
/// **100% inline** with zero heap/arena cost:
/// - `sym[0] == 0x00`: blank space (`" "`)
/// - `sym[0] == 0xFF`: trailing continuation cell of a 2-column wide grapheme (`""`)
/// - `sym[0] == 0xFE`: 24-bit index (`sym[1..4]`) into `ClusterArena::spans` for
///   >4-byte multi-codepoint grapheme clusters (`👍🏽`, `👨‍👩‍👧‍👦`, `🇨🇳`, `1️⃣`)
/// - Otherwise (`0x01..=0xF4`): inline UTF-8 bytes (1..=4 bytes, zero-padded)
const SYM_BLANK: [u8; 4] = [0, 0, 0, 0];
const SYM_ARENA_TAG: u8 = 0xFE;
const SYM_CONTINUATION: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
const MAX_ARENA_SPANS: usize = 0x00FF_FFFF;
const ARENA_DEDUP_SCAN_LIMIT: usize = 64;

const META_WIDTH_MASK: u8 = 0b0000_0011;
const META_TERMINAL_DEPENDENT: u8 = 0b0000_0100;
const META_HAS_HYPERLINK: u8 = 0b0000_1000;

/// Compact 20-byte `Copy` cell backing both `front` and `back` terminal buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InternalCell {
    pub(crate) sym: [u8; 4],
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) style: GlyphStyle,
    pub(crate) meta: u8,
}

const _: () = assert!(core::mem::size_of::<InternalCell>() == 20);

impl InternalCell {
    #[inline]
    pub(crate) const fn blank(bg: Color) -> Self {
        Self {
            sym: SYM_BLANK,
            fg: Color::rgb(255, 255, 255),
            bg,
            style: GlyphStyle::PLAIN,
            meta: 1,
        }
    }

    #[inline]
    pub(crate) const fn is_blank(self) -> bool {
        self.sym[0] == 0
    }

    #[inline]
    pub(crate) const fn is_continuation(self) -> bool {
        self.sym[0] == 0xFF
    }

    #[inline]
    pub(crate) const fn width(self) -> u8 {
        self.meta & META_WIDTH_MASK
    }

    #[inline]
    pub(crate) const fn is_terminal_dependent(self) -> bool {
        (self.meta & META_TERMINAL_DEPENDENT) != 0
    }

    #[inline]
    pub(crate) const fn has_hyperlink(self) -> bool {
        (self.meta & META_HAS_HYPERLINK) != 0
    }

    #[inline]
    pub(crate) const fn arena_index(self) -> Option<usize> {
        if self.sym[0] == SYM_ARENA_TAG {
            Some(u32::from_le_bytes([self.sym[1], self.sym[2], self.sym[3], 0]) as usize)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClusterSpan {
    start: u32,
    len: u16,
}

/// Retained arena for >4-byte multi-codepoint grapheme clusters (`👨‍👩‍👧‍👦`, `👍🏽`, `🇨🇳`, `1️⃣`).
/// Deduplicates small active sets and compacts automatically on `DoubleCellGrid::commit`
/// so partial redraws (`render_dirty()`) remain strictly memory-bounded.
#[derive(Default, Debug)]
pub(crate) struct ClusterArena {
    bytes: String,
    spans: Vec<ClusterSpan>,
}

impl ClusterArena {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
        self.spans.clear();
    }

    #[inline]
    const fn encode_handle(idx: usize) -> [u8; 4] {
        let le = (idx as u32).to_le_bytes();
        [SYM_ARENA_TAG, le[0], le[1], le[2]]
    }

    pub(crate) fn push(&mut self, cluster: &str) -> [u8; 4] {
        if self.spans.len() <= ARENA_DEDUP_SCAN_LIMIT {
            for (i, span) in self.spans.iter().enumerate() {
                let start = span.start as usize;
                let end = start + usize::from(span.len);
                if self.bytes.get(start..end) == Some(cluster) {
                    return Self::encode_handle(i);
                }
            }
        }
        if self.spans.len() >= MAX_ARENA_SPANS {
            return SYM_BLANK;
        }
        let Ok(start) = u32::try_from(self.bytes.len()) else {
            return SYM_BLANK;
        };
        let mut clamped_len =
            usize::from(u16::try_from(cluster.len()).unwrap_or(u16::MAX)).min(cluster.len());
        while clamped_len > 0 && !cluster.is_char_boundary(clamped_len) {
            clamped_len -= 1;
        }
        let idx = self.spans.len();
        self.bytes.push_str(&cluster[..clamped_len]);
        self.spans.push(ClusterSpan {
            start,
            len: clamped_len as u16,
        });
        Self::encode_handle(idx)
    }

    #[inline]
    pub(crate) fn get(&self, idx: usize) -> Option<&str> {
        let span = self.spans.get(idx)?;
        let start = span.start as usize;
        let end = start + usize::from(span.len);
        self.bytes.get(start..end)
    }
}

/// Reusable OSC 8 hyperlink storage; zero per-cell memory overhead when unused.
#[derive(Default, Debug)]
pub(crate) struct HyperlinkTable {
    urls: Vec<String>,
    /// Cell flat index -> 1-based index into `urls`.
    cell_links: HashMap<usize, u16, FxBuildHasher>,
}

impl HyperlinkTable {
    pub(crate) fn clear(&mut self) {
        self.urls.clear();
        self.cell_links.clear();
    }

    pub(crate) fn set(&mut self, cell_idx: usize, url: &str) {
        let id = if let Some(pos) = self.urls.iter().position(|u| u == url) {
            (pos + 1) as u16
        } else {
            let next = self.urls.len() + 1;
            if next > usize::from(u16::MAX) {
                return;
            }
            self.urls.push(String::from(url));
            next as u16
        };
        self.cell_links.insert(cell_idx, id);
    }

    #[inline]
    pub(crate) fn remove(&mut self, cell_idx: usize) {
        if !self.cell_links.is_empty() {
            self.cell_links.remove(&cell_idx);
        }
    }

    #[inline]
    pub(crate) fn get(&self, cell_idx: usize) -> Option<&str> {
        let id = *self.cell_links.get(&cell_idx)?;
        self.urls.get(usize::from(id - 1)).map(String::as_str)
    }
}

#[derive(Default, Debug)]
pub(crate) struct GridPlane {
    pub(crate) cells: Vec<InternalCell>,
    pub(crate) arena: ClusterArena,
    pub(crate) links: HyperlinkTable,
}

impl GridPlane {
    fn resize_blank(&mut self, len: usize, bg: Color) {
        self.cells.clear();
        self.cells.resize(len, InternalCell::blank(bg));
        self.arena.clear();
        self.links.clear();
    }

    #[inline]
    pub(crate) fn cell_symbol_at(&self, idx: usize) -> &str {
        let sym = &self.cells[idx].sym;
        match sym[0] {
            0x00 => " ",
            0xFF => "",
            SYM_ARENA_TAG => {
                let arena_idx = u32::from_le_bytes([sym[1], sym[2], sym[3], 0]) as usize;
                self.arena.get(arena_idx).unwrap_or(" ")
            }
            _ => {
                let len = if sym[3] != 0 {
                    4
                } else if sym[2] != 0 {
                    3
                } else if sym[1] != 0 {
                    2
                } else {
                    1
                };
                core::str::from_utf8(&sym[..len]).unwrap_or(" ")
            }
        }
    }
}

/// Integer rectangular clip boundary in cell coordinates `[x0, x1) × [y0, y1)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellClip {
    pub(crate) x0: u16,
    pub(crate) y0: u16,
    pub(crate) x1: u16,
    pub(crate) y1: u16,
}

impl CellClip {
    pub(crate) const fn full(cols: u16, rows: u16) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: cols,
            y1: rows,
        }
    }

    pub(crate) fn intersect(self, other: Self) -> Self {
        let x0 = self.x0.max(other.x0);
        let y0 = self.y0.max(other.y0);
        let x1 = self.x1.min(other.x1).max(x0);
        let y1 = self.y1.min(other.y1).max(y0);
        Self { x0, y0, x1, y1 }
    }

    #[inline]
    pub(crate) const fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    #[inline]
    pub(crate) const fn contains(self, col: u16, row: u16) -> bool {
        col >= self.x0 && col < self.x1 && row >= self.y0 && row < self.y1
    }
}

/// Straight-alpha composite `src` over `dst` (`dst` assumed opaque or straight-alpha).
#[inline]
pub(crate) fn blend_over(dst: Color, src: Color, opa: u8) -> Color {
    let a = ((u16::from(src.a) * u16::from(opa) + 127) / 255) as u8;
    if a == 255 {
        return Color::rgba(src.r, src.g, src.b, 255);
    }
    if a == 0 {
        return dst;
    }
    let inv = 255 - u16::from(a);
    let alpha = u16::from(a);
    let r = ((u16::from(src.r) * alpha + u16::from(dst.r) * inv + 127) / 255) as u8;
    let g = ((u16::from(src.g) * alpha + u16::from(dst.g) * inv + 127) / 255) as u8;
    let b = ((u16::from(src.b) * alpha + u16::from(dst.b) * inv + 127) / 255) as u8;
    Color::rgba(r, g, b, 255)
}

/// Hard cap on retained inline terminal image bytes (Kitty / Sixel) per frame.
/// Desktop `std` hosts allow `4 MB` (fitting multiple Retina-crisp `Canvas` charts + images);
/// `no_std` targets stay strictly bounded at `256 KB`.
#[cfg(feature = "std")]
pub(crate) const INLINE_IMAGE_CAP_BYTES: usize = 4 * 1024 * 1024;
#[cfg(not(feature = "std"))]
pub(crate) const INLINE_IMAGE_CAP_BYTES: usize = 256 * 1024;

/// Inline terminal image protocol for a queued RGBA placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineImageProtocol {
    Kitty,
    Sixel,
}

/// One queued inline image placement stored in grid-relative cell coordinates so
/// `AnsiDiffEncoder` can apply inline `row_origin` and handle Kitty cleanup atomically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingImage {
    pub(crate) col: u16,
    pub(crate) row: u16,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) protocol: InlineImageProtocol,
    pub(crate) rgba_start: usize,
    pub(crate) rgba_len: usize,
    pub(crate) visible_pixels: u32,
}

impl PendingImage {
    #[inline]
    pub(crate) const fn cell_rect(self) -> CellClip {
        CellClip {
            x0: self.col,
            y0: self.row,
            x1: self.col.saturating_add(self.cols),
            y1: self.row.saturating_add(self.rows),
        }
    }
}

/// Retained queue of inline image placements with bounded RGBA byte storage (0 steady-state allocs).
#[derive(Default, Debug)]
pub(crate) struct InlineImageQueue {
    pub(crate) items: Vec<PendingImage>,
    pub(crate) rgba: Vec<u8>,
    generation: u64,
}

impl InlineImageQueue {
    pub(crate) fn clear(&mut self) {
        if !self.items.is_empty() || !self.rgba.is_empty() {
            self.items.clear();
            self.rgba.clear();
            self.generation = self.generation.wrapping_add(1);
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn has_kitty(&self) -> bool {
        self.items
            .iter()
            .any(|img| img.protocol == InlineImageProtocol::Kitty)
    }

    pub(crate) fn has_sixel(&self) -> bool {
        self.items
            .iter()
            .any(|img| img.protocol == InlineImageProtocol::Sixel)
    }

    pub(crate) fn sixel_covers_span(&self, col: u16, row: u16, width: u8) -> bool {
        let span_end = col.saturating_add(u16::from(width.max(1)));
        self.items.iter().any(|img| {
            img.protocol == InlineImageProtocol::Sixel && {
                let r = img.cell_rect();
                row >= r.y0 && row < r.y1 && col < r.x1 && span_end > r.x0
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push(
        &mut self,
        protocol: InlineImageProtocol,
        col: u16,
        row: u16,
        cols: u16,
        rows: u16,
        width: u16,
        height: u16,
        rgba: &[u8],
    ) -> bool {
        let Some(expected) = usize::from(width)
            .checked_mul(usize::from(height))
            .and_then(|n| n.checked_mul(4))
        else {
            return false;
        };
        if expected == 0
            || cols == 0
            || rows == 0
            || rgba.len() < expected
            || self.rgba.len().saturating_add(expected) > INLINE_IMAGE_CAP_BYTES
        {
            return false;
        }
        let rgba_start = self.rgba.len();
        let slice = &rgba[..expected];
        let visible_pixels = slice
            .chunks_exact(4)
            .filter(|px| px[3] != 0)
            .count()
            .min(u32::MAX as usize) as u32;
        self.rgba.extend_from_slice(slice);
        self.items.push(PendingImage {
            col,
            row,
            cols,
            rows,
            width,
            height,
            protocol,
            rgba_start,
            rgba_len: expected,
            visible_pixels,
        });
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub(crate) fn compact(&mut self) {
        let mut write = 0usize;
        for img in &mut self.items {
            if img.rgba_start != write {
                self.rgba
                    .copy_within(img.rgba_start..img.rgba_start + img.rgba_len, write);
                img.rgba_start = write;
            }
            write += img.rgba_len;
        }
        self.rgba.truncate(write);
    }

    /// Punch an opaque cell region out of active inline images (preserving Z-order when a modal,
    /// popover, or card renders on top of a Kitty/Sixel canvas). Images fully covered by `rect`
    /// or reduced to 100% transparent pixels are dropped and compacted; partially overlapped
    /// images have their covered pixels cleared to transparent `[0, 0, 0, 0]` in place with
    /// zero allocations.
    pub(crate) fn punch_rect(&mut self, rect: CellClip) {
        self.punch_rect_filtered(rect, None);
    }

    /// Punch a cell region out of active Sixel images only (used when text or borders paint
    /// over a Sixel canvas, since Sixel lacks Kitty's `z=-1` below-text plane).
    pub(crate) fn punch_sixel_rect(&mut self, rect: CellClip) {
        self.punch_rect_filtered(rect, Some(InlineImageProtocol::Sixel));
    }

    fn punch_rect_filtered(
        &mut self,
        rect: CellClip,
        protocol_filter: Option<InlineImageProtocol>,
    ) {
        if self.items.is_empty() || rect.is_empty() {
            return;
        }
        let mut removed = false;
        let mut modified = false;
        let rgba = &mut self.rgba;
        self.items.retain_mut(|img| {
            if protocol_filter.is_some_and(|proto| img.protocol != proto) {
                return true;
            }
            let img_rect = img.cell_rect();
            let overlap = img_rect.intersect(rect);
            if overlap.is_empty() {
                return true;
            }
            if overlap == img_rect {
                removed = true;
                modified = true;
                return false;
            }
            let cols = usize::from(img.cols).max(1);
            let rows = usize::from(img.rows).max(1);
            let w = usize::from(img.width);
            let h = usize::from(img.height);
            let px0 = (usize::from(overlap.x0 - img.col) * w) / cols;
            let px1 = (usize::from(overlap.x1 - img.col) * w)
                .div_ceil(cols)
                .min(w);
            let py0 = (usize::from(overlap.y0 - img.row) * h) / rows;
            let py1 = (usize::from(overlap.y1 - img.row) * h)
                .div_ceil(rows)
                .min(h);
            let mut cleared: u32 = 0;
            let mut cell_modified = false;
            for y in py0..py1 {
                let row_off = img.rgba_start + (y * w + px0) * 4;
                let span = px1.saturating_sub(px0) * 4;
                for px in rgba[row_off..row_off + span].chunks_exact_mut(4) {
                    if px != [0, 0, 0, 0] {
                        if px[3] != 0 {
                            cleared = cleared.saturating_add(1);
                        }
                        px.fill(0);
                        cell_modified = true;
                    }
                }
            }
            if cell_modified {
                modified = true;
            }
            img.visible_pixels = img.visible_pixels.saturating_sub(cleared);
            // Evict images in O(1) once all visible pixels have been punched transparent
            // across successive partial redraws so they never leak capacity or waste encoding.
            if img.visible_pixels == 0 {
                removed = true;
                modified = true;
                return false;
            }
            true
        });
        if self.items.is_empty() {
            self.rgba.clear();
        } else if removed {
            self.compact();
        }
        if modified {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Composite a semi-transparent tint (`color × opa`) over inline-image pixels covered by
    /// `rect` (e.g. a dimmed modal backdrop drawn over a Kitty/Sixel canvas).
    pub(crate) fn tint_rect(&mut self, rect: CellClip, color: Color, opa: u8) {
        if self.items.is_empty() || rect.is_empty() {
            return;
        }
        let eff_a = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
        if eff_a == 0 {
            return;
        }
        let mut modified = false;
        let rgba = &mut self.rgba;
        for img in &self.items {
            let img_rect = img.cell_rect();
            let overlap = img_rect.intersect(rect);
            if overlap.is_empty() {
                continue;
            }
            modified = true;
            let cols = usize::from(img.cols).max(1);
            let rows = usize::from(img.rows).max(1);
            let w = usize::from(img.width);
            let h = usize::from(img.height);
            let px0 = (usize::from(overlap.x0 - img.col) * w) / cols;
            let px1 = (usize::from(overlap.x1 - img.col) * w)
                .div_ceil(cols)
                .min(w);
            let py0 = (usize::from(overlap.y0 - img.row) * h) / rows;
            let py1 = (usize::from(overlap.y1 - img.row) * h)
                .div_ceil(rows)
                .min(h);
            for y in py0..py1 {
                let row_base = img.rgba_start + (y * w + px0) * 4;
                for x in 0..px1.saturating_sub(px0) {
                    let off = row_base + x * 4;
                    if rgba[off + 3] == 0 {
                        continue;
                    }
                    let dst = Color::rgba(rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]);
                    let blended = blend_over(dst, color, opa);
                    rgba[off] = blended.r;
                    rgba[off + 1] = blended.g;
                    rgba[off + 2] = blended.b;
                }
            }
        }
        if modified {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    #[inline]
    pub(crate) fn bytes_for(&self, img: &PendingImage) -> &[u8] {
        &self.rgba[img.rgba_start..img.rgba_start + img.rgba_len]
    }

    pub(crate) fn copy_from(&mut self, other: &Self) {
        self.items.clear();
        self.rgba.clear();
        for img in &other.items {
            let start = self.rgba.len();
            self.rgba.extend_from_slice(other.bytes_for(img));
            let mut copied = *img;
            copied.rgba_start = start;
            self.items.push(copied);
        }
        self.generation = other.generation;
    }

    pub(crate) fn content_eq(&self, other: &Self) -> bool {
        if self.items.len() != other.items.len() {
            return false;
        }
        for (a, b) in self.items.iter().zip(other.items.iter()) {
            if a.col != b.col
                || a.row != b.row
                || a.cols != b.cols
                || a.rows != b.rows
                || a.width != b.width
                || a.height != b.height
                || a.protocol != b.protocol
                || a.rgba_len != b.rgba_len
            {
                return false;
            }
            if self.bytes_for(a) != other.bytes_for(b) {
                return false;
            }
        }
        true
    }
}

/// Double-buffered terminal grid (`front` = last presented frame, `back` = frame in progress).
#[derive(Debug)]
pub(crate) struct DoubleCellGrid {
    cols: u16,
    rows: u16,
    pub(crate) front: GridPlane,
    pub(crate) back: GridPlane,
    /// When `true`, the next diff emits every cell regardless of `front` equality
    /// (set on initial creation, resize, or resume from suspend).
    pub(crate) force_full_redraw: bool,
    /// Committed inline terminal images (Kitty / Sixel) from the previous frame.
    pub(crate) front_images: InlineImageQueue,
    /// Active inline terminal images (Kitty / Sixel) for the current back frame.
    pub(crate) back_images: InlineImageQueue,
    /// Generation of `back_images` last copied into `front_images` (or `None` after invalidation).
    synced_images_generation: Option<u64>,
    /// Last full-grid clear colour (typically `Theme::surface`), used as the O(1) reference
    /// background for `TuiColor::Monochrome` relative luminance and `transparent_bg` (`SGR 49`).
    frame_base_bg: Option<Color>,
}

impl DoubleCellGrid {
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        let len = usize::from(cols) * usize::from(rows);
        let mut front = GridPlane::default();
        let mut back = GridPlane::default();
        front.resize_blank(len, Color::rgb(0, 0, 0));
        back.resize_blank(len, Color::rgb(0, 0, 0));
        Self {
            cols,
            rows,
            front,
            back,
            force_full_redraw: true,
            front_images: InlineImageQueue::default(),
            back_images: InlineImageQueue::default(),
            synced_images_generation: Some(0),
            frame_base_bg: None,
        }
    }

    #[inline]
    pub(crate) const fn cols(&self) -> u16 {
        self.cols
    }

    #[inline]
    pub(crate) const fn rows(&self) -> u16 {
        self.rows
    }

    #[inline]
    pub(crate) const fn idx(&self, col: u16, row: u16) -> usize {
        (row as usize) * (self.cols as usize) + (col as usize)
    }

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) {
        if self.cols == cols && self.rows == rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        let len = usize::from(cols) * usize::from(rows);
        self.front.resize_blank(len, Color::rgb(0, 0, 0));
        self.back.resize_blank(len, Color::rgb(0, 0, 0));
        self.front_images.clear();
        self.back_images.clear();
        self.synced_images_generation = Some(self.back_images.generation);
        self.frame_base_bg = None;
        self.force_full_redraw = true;
    }

    /// Reference surface background for this frame in O(1) with zero heap allocations.
    ///
    /// Returns the last full-grid clear colour when available (persisted cleanly across partial
    /// redraws), or falls back to the modal RGB across a fixed 3×3 sample of `back`.
    pub(crate) fn base_bg(&self) -> Color {
        if let Some(bg) = self.frame_base_bg {
            return bg;
        }
        if self.cols == 0 || self.rows == 0 || self.back.cells.is_empty() {
            return Color::rgb(0, 0, 0);
        }
        let sample_cols = [0u16, self.cols / 2, self.cols - 1];
        let sample_rows = [0u16, self.rows / 2, self.rows - 1];
        // Stack-allocated frequency table for at most 9 sampled cells: `(rgb, count, blank_count)`.
        let mut counts = [(Color::rgb(0, 0, 0), 0u8, 0u8); 9];
        let mut unique = 0usize;
        for (ri, &row) in sample_rows.iter().enumerate() {
            if sample_rows[..ri].contains(&row) {
                continue;
            }
            for (ci, &col) in sample_cols.iter().enumerate() {
                if sample_cols[..ci].contains(&col) {
                    continue;
                }
                let cell = self.back.cells[self.idx(col, row)];
                let bg = Color::rgb(cell.bg.r, cell.bg.g, cell.bg.b);
                let is_blank = u8::from(cell.is_blank());
                let mut found = false;
                for entry in &mut counts[..unique] {
                    if entry.0 == bg {
                        entry.1 += 1;
                        entry.2 += is_blank;
                        found = true;
                        break;
                    }
                }
                if !found && unique < counts.len() {
                    counts[unique] = (bg, 1, is_blank);
                    unique += 1;
                }
            }
        }
        let mut best = Color::rgb(0, 0, 0);
        let mut best_score = (0u8, 0u8);
        for &(bg, count, blanks) in &counts[..unique] {
            let score = (count, blanks);
            if score > best_score {
                best_score = score;
                best = bg;
            }
        }
        best
    }

    pub(crate) fn invalidate_front(&mut self) {
        self.synced_images_generation = None;
        self.force_full_redraw = true;
    }

    #[inline]
    pub(crate) fn images_unchanged(&self) -> bool {
        self.synced_images_generation == Some(self.back_images.generation)
            || self.front_images.content_eq(&self.back_images)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_inline_image(
        &mut self,
        protocol: InlineImageProtocol,
        col: u16,
        row: u16,
        cols: u16,
        rows: u16,
        width: u16,
        height: u16,
        rgba: &[u8],
    ) -> bool {
        let rect = CellClip {
            x0: col,
            y0: row,
            x1: col.saturating_add(cols),
            y1: row.saturating_add(rows),
        };
        self.back_images.punch_rect(rect);
        self.back_images
            .push(protocol, col, row, cols, rows, width, height, rgba)
    }

    /// Commit `back` as the new `front` (preserving `back` visually for partial redraws!).
    ///
    /// Because `mirui`'s persistent dirty-region pipeline may only repaint damaged regions on
    /// the next frame, `back` MUST retain the committed frame's contents after commit, while
    /// `front` becomes an identical snapshot of what was just emitted to the terminal.
    ///
    /// Periodically compacts `back.arena` and `back.links` using `front`'s scratch storage
    /// (zero extra steady-state heap allocations) so partial redraws never leak memory.
    pub(crate) fn commit(&mut self) {
        self.compact_back_arena_if_needed();
        self.compact_back_links_if_needed();

        if self.front.cells.len() == self.back.cells.len() {
            self.front.cells.copy_from_slice(&self.back.cells);
        } else {
            self.front.cells.clear();
            self.front.cells.extend_from_slice(&self.back.cells);
        }
        self.front.arena.bytes.clear();
        self.front.arena.bytes.push_str(&self.back.arena.bytes);
        self.front.arena.spans.clear();
        self.front
            .arena
            .spans
            .extend_from_slice(&self.back.arena.spans);
        if self.front.links.urls != self.back.links.urls {
            self.front.links.urls.clear();
            self.front
                .links
                .urls
                .extend(self.back.links.urls.iter().cloned());
        }
        self.front.links.cell_links.clear();
        self.front
            .links
            .cell_links
            .extend(self.back.links.cell_links.iter().map(|(&k, &v)| (k, v)));
        if self.synced_images_generation != Some(self.back_images.generation) {
            self.front_images.copy_from(&self.back_images);
            self.synced_images_generation = Some(self.back_images.generation);
        }
        self.force_full_redraw = false;
    }

    fn compact_back_arena_if_needed(&mut self) {
        if self.back.arena.is_empty() {
            return;
        }
        let span_limit = self.back.cells.len().max(ARENA_DEDUP_SCAN_LIMIT);
        let byte_limit = self.back.cells.len().saturating_mul(16).max(2048);
        if self.back.arena.spans.len() <= span_limit && self.back.arena.bytes.len() <= byte_limit {
            return;
        }
        // Reuse `front.arena` as compaction target (it is overwritten immediately after in `commit`).
        self.front.arena.clear();
        for cell in &mut self.back.cells {
            if let Some(old_idx) = cell.arena_index() {
                if let Some(cluster) = self.back.arena.get(old_idx) {
                    cell.sym = self.front.arena.push(cluster);
                } else {
                    cell.sym = SYM_BLANK;
                }
            }
        }
        core::mem::swap(&mut self.back.arena, &mut self.front.arena);
    }

    fn compact_back_links_if_needed(&mut self) {
        if self.back.links.cell_links.is_empty() {
            self.back.links.urls.clear();
            return;
        }
        let url_limit = self.back.links.cell_links.len().saturating_mul(2).max(32);
        if self.back.links.urls.len() <= url_limit {
            return;
        }
        self.front.links.clear();
        for (&cell_idx, &old_id) in &self.back.links.cell_links {
            if let Some(url) = self
                .back
                .links
                .urls
                .get(usize::from(old_id.saturating_sub(1)))
            {
                self.front.links.set(cell_idx, url);
            }
        }
        core::mem::swap(&mut self.back.links, &mut self.front.links);
    }

    /// Clear `back` cells inside `clip` to blank with solid `bg`, healing any wide glyphs torn
    /// at the left/right edges of `clip`.
    pub(crate) fn clear_rect(&mut self, rect: CellClip, bg: Color) {
        let clipped = rect.intersect(CellClip::full(self.cols, self.rows));
        if clipped.is_empty() {
            return;
        }
        // Fast path: full-screen clear resets arenas cleanly so arena memory stays bounded!
        if clipped.x0 == 0 && clipped.y0 == 0 && clipped.x1 == self.cols && clipped.y1 == self.rows
        {
            self.back.arena.clear();
            self.back.links.clear();
            self.back.cells.fill(InternalCell::blank(bg));
            self.back_images.clear();
            self.frame_base_bg = Some(Color::rgb(bg.r, bg.g, bg.b));
            return;
        }
        self.back_images.punch_rect(clipped);
        let blank = InternalCell::blank(bg);
        for row in clipped.y0..clipped.y1 {
            // Heal left boundary if `clipped.x0` hits a Continuation cell.
            if clipped.x0 > 0 {
                let left_idx = self.idx(clipped.x0, row);
                if self.back.cells[left_idx].is_continuation() {
                    let prev_idx = left_idx - 1;
                    let prev_cell = self.back.cells[prev_idx];
                    self.back.cells[prev_idx] = InternalCell::blank(prev_cell.bg);
                    if prev_cell.has_hyperlink() {
                        self.back.links.remove(prev_idx);
                    }
                }
            }
            // Heal right boundary if `clipped.x1 - 1` hits a Wide Lead whose continuation is outside.
            if clipped.x1 < self.cols {
                let last_idx = self.idx(clipped.x1 - 1, row);
                if self.back.cells[last_idx].width() == 2 {
                    let next_idx = last_idx + 1;
                    let next_cell = self.back.cells[next_idx];
                    self.back.cells[next_idx] = InternalCell::blank(next_cell.bg);
                    if next_cell.has_hyperlink() {
                        self.back.links.remove(next_idx);
                    }
                }
            }
            let row_start = self.idx(clipped.x0, row);
            let row_end = self.idx(clipped.x1 - 1, row) + 1;
            for idx in row_start..row_end {
                if self.back.cells[idx].has_hyperlink() {
                    self.back.links.remove(idx);
                }
                self.back.cells[idx] = blank;
            }
        }
    }

    /// Fill `rect` with straight-alpha `color × opa` over existing cell backgrounds.
    /// When fully opaque (`a * opa == 255 * 255`), clears symbols inside `rect` (opaque panel).
    /// When semi-transparent (`0 < alpha < 255`), tints existing cells' `bg` and `fg` smoothly.
    pub(crate) fn fill_rect(&mut self, rect: CellClip, color: Color, opa: u8) {
        let clipped = rect.intersect(CellClip::full(self.cols, self.rows));
        if clipped.is_empty() {
            return;
        }
        let eff_a = ((u16::from(color.a) * u16::from(opa) + 127) / 255) as u8;
        if eff_a == 0 {
            return;
        }
        if eff_a == 255 {
            self.clear_rect(clipped, Color::rgba(color.r, color.g, color.b, 255));
            return;
        }
        self.back_images.tint_rect(clipped, color, opa);
        for row in clipped.y0..clipped.y1 {
            let mut x0 = clipped.x0;
            let mut x1 = clipped.x1;
            if x0 > 0 && self.back.cells[self.idx(x0, row)].is_continuation() {
                x0 -= 1;
            }
            if x1 < self.cols && self.back.cells[self.idx(x1 - 1, row)].width() == 2 {
                x1 += 1;
            }
            let start = self.idx(x0, row);
            let end = self.idx(x1 - 1, row) + 1;
            for cell in &mut self.back.cells[start..end] {
                cell.bg = blend_over(cell.bg, color, opa);
                if !cell.is_blank() && !cell.is_continuation() {
                    cell.fg = blend_over(cell.fg, color, opa);
                }
            }
        }
    }

    /// Highlight a 1-row border/focus rect without overwriting cell text symbols.
    ///
    /// Adds a subtle background tint and colored single underline so 1-row buttons,
    /// inputs, and switches stay readable while clearly showing focus or borders.
    pub(crate) fn accent_row_border(
        &mut self,
        rect: CellClip,
        clip: CellClip,
        color: Color,
        opa: u8,
    ) {
        self.accent_row_strip(rect, clip, color, opa, 80, true);
    }

    /// Render a non-destructive focus accent over a borderless entity's `rect`.
    ///
    /// Preserves every glyph, header label, sliding indicator, active-row highlight,
    /// and scrollbar cell across all heights while staying strictly inside the 1-cell
    /// perimeter covered by `PaintCoverage::frame`:
    /// - `height == 1`: subtle tint + focus underline on the row (buttons, 1-line inputs).
    /// - `height == 2`: subtle tint + focus underline on the top row (`y0`), keeping row
    ///   `y0 + 1` (e.g. `TabBar` sliding indicator) crisp and unwashed.
    /// - `height >= 3`: gentle focus tint on the top row (`y0`) and a crisp focus underline
    ///   along the bottom edge (`y1 - 1`, without background tint so the last row of a
    ///   `Table`/`LazyList` never mimics row selection).
    pub(crate) fn accent_focus_rect(
        &mut self,
        rect: CellClip,
        clip: CellClip,
        color: Color,
        opa: u8,
    ) {
        if rect.is_empty() || opa == 0 || color.a == 0 {
            return;
        }
        let h = rect.y1 - rect.y0;
        if h == 1 {
            self.accent_row_border(rect, clip, color, opa);
            return;
        }
        let top_row = CellClip {
            x0: rect.x0,
            y0: rect.y0,
            x1: rect.x1,
            y1: rect.y0 + 1,
        };
        if h == 2 {
            self.accent_row_strip(top_row, clip, color, opa, 64, true);
            return;
        }
        let bot_row = CellClip {
            x0: rect.x0,
            y0: rect.y1 - 1,
            x1: rect.x1,
            y1: rect.y1,
        };
        self.accent_row_strip(top_row, clip, color, opa, 56, false);
        self.accent_row_strip(bot_row, clip, color, opa, 0, true);
    }

    fn accent_row_strip(
        &mut self,
        rect: CellClip,
        clip: CellClip,
        color: Color,
        opa: u8,
        tint_weight: u16,
        underline: bool,
    ) {
        use crate::render::text_style::{GlyphUnderline, UnderlineStyle};

        let clipped = rect
            .intersect(clip)
            .intersect(CellClip::full(self.cols, self.rows));
        if clipped.is_empty() || opa == 0 || color.a == 0 {
            return;
        }
        let tint_opa = if tint_weight > 0 {
            ((u16::from(opa) * tint_weight) / 255).max(1) as u8
        } else {
            0
        };
        let ul = GlyphUnderline {
            style: UnderlineStyle::Single,
            color: Some(color),
        };
        for row in clipped.y0..clipped.y1 {
            let mut x0 = clipped.x0;
            let mut x1 = clipped.x1;
            if x0 > 0 && self.back.cells[self.idx(x0, row)].is_continuation() {
                x0 -= 1;
            }
            if x1 < self.cols && self.back.cells[self.idx(x1 - 1, row)].width() == 2 {
                x1 += 1;
            }
            let start = self.idx(x0, row);
            let end = self.idx(x1 - 1, row) + 1;
            let mut row_underlined = false;
            for cell in &mut self.back.cells[start..end] {
                if tint_opa > 0 {
                    cell.bg = blend_over(cell.bg, color, tint_opa);
                }
                if underline && cell.style.underline_spec().is_none() {
                    cell.style = cell.style.with_underline(ul);
                    row_underlined = true;
                }
            }
            if row_underlined && self.back_images.has_sixel() {
                self.back_images.punch_sixel_rect(CellClip {
                    x0,
                    y0: row,
                    x1,
                    y1: row.saturating_add(1),
                });
            }
        }
    }

    /// Heal wide-glyph pair around `(col, row)` before overwriting `(col, row)`.
    #[inline]
    fn heal_cell(&mut self, col: u16, row: u16) {
        let idx = self.idx(col, row);
        let existing = self.back.cells[idx];
        if existing.width() == 2 && col + 1 < self.cols {
            let next_idx = idx + 1;
            let next_cell = self.back.cells[next_idx];
            self.back.cells[next_idx] = InternalCell::blank(next_cell.bg);
            if next_cell.has_hyperlink() {
                self.back.links.remove(next_idx);
            }
        } else if existing.is_continuation() && col > 0 {
            let prev_idx = idx - 1;
            let prev_cell = self.back.cells[prev_idx];
            self.back.cells[prev_idx] = InternalCell::blank(prev_cell.bg);
            if prev_cell.has_hyperlink() {
                self.back.links.remove(prev_idx);
            }
        }
    }

    /// Write a grapheme cluster (`width` 1 or 2) at `(col, row)` inside `clip`.
    ///
    /// - Wide clusters (`width == 2`) are rejected if `col + 1` falls outside `clip` or grid bounds.
    /// - Existing wide Lead/Continuation neighbours are healed to Blank (preserving their `bg`).
    /// - Foreground `fg` is straight-alpha blended over the cell's existing `bg`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_cluster(
        &mut self,
        col: u16,
        row: u16,
        clip: CellClip,
        cluster: &str,
        width: u8,
        stability: WidthStability,
        fg: Color,
        fg_opa: u8,
        bg_override: Option<Color>,
        style: GlyphStyle,
        hyperlink: Option<&str>,
    ) {
        if width == 0 || !clip.contains(col, row) || col >= self.cols || row >= self.rows {
            return;
        }
        if width == 2 {
            if col + 1 >= self.cols || !clip.contains(col + 1, row) {
                return;
            }
            self.heal_cell(col, row);
            self.heal_cell(col + 1, row);
        } else {
            self.heal_cell(col, row);
        }

        let idx = self.idx(col, row);
        let existing_cell = self.back.cells[idx];
        let bg = bg_override.unwrap_or(existing_cell.bg);
        let blended_fg = blend_over(bg, fg, fg_opa);
        let effective_style = if existing_cell.is_blank() && style.underline_spec().is_none() {
            if let Some(ul) = existing_cell.style.underline_spec() {
                style.with_underline(ul)
            } else {
                style
            }
        } else {
            style
        };

        let (sym, effective_width) = match cluster.as_bytes() {
            [] | b" " => (SYM_BLANK, 1),
            &[b0] if b0 != 0 => ([b0, 0, 0, 0], width),
            &[b0, b1] if b0 != 0 && b1 != 0 => ([b0, b1, 0, 0], width),
            &[b0, b1, b2] if b0 != 0 && b1 != 0 && b2 != 0 => ([b0, b1, b2, 0], width),
            &[b0, b1, b2, b3] if b0 != 0 && b1 != 0 && b2 != 0 && b3 != 0 => {
                ([b0, b1, b2, b3], width)
            }
            _ => {
                let reused = existing_cell
                    .arena_index()
                    .filter(|&old_idx| self.back.arena.get(old_idx) == Some(cluster));
                if reused.is_some() {
                    (existing_cell.sym, width)
                } else {
                    let pushed = self.back.arena.push(cluster);
                    if pushed == SYM_BLANK {
                        (SYM_BLANK, 1)
                    } else {
                        (pushed, width)
                    }
                }
            }
        };

        let mut meta = effective_width & META_WIDTH_MASK;
        if stability == WidthStability::TerminalDependent && effective_width == width {
            meta |= META_TERMINAL_DEPENDENT;
        }
        if let Some(url) = hyperlink {
            meta |= META_HAS_HYPERLINK;
            self.back.links.set(idx, url);
        } else if existing_cell.has_hyperlink() {
            self.back.links.remove(idx);
        }

        self.back.cells[idx] = InternalCell {
            sym,
            fg: blended_fg,
            bg,
            style: effective_style,
            meta,
        };

        if effective_width == 2 {
            let next_idx = idx + 1;
            let next_bg = bg_override.unwrap_or(self.back.cells[next_idx].bg);
            let mut next_meta = 0u8;
            if let Some(url) = hyperlink {
                next_meta |= META_HAS_HYPERLINK;
                self.back.links.set(next_idx, url);
            } else if self.back.cells[next_idx].has_hyperlink() {
                self.back.links.remove(next_idx);
            }
            self.back.cells[next_idx] = InternalCell {
                sym: SYM_CONTINUATION,
                fg: blended_fg,
                bg: next_bg,
                style: effective_style,
                meta: next_meta,
            };
        }

        if sym != SYM_BLANK && self.back_images.has_sixel() {
            self.back_images.punch_sixel_rect(CellClip {
                x0: col,
                y0: row,
                x1: col.saturating_add(u16::from(effective_width)),
                y1: row.saturating_add(1),
            });
        }
    }

    #[inline]
    pub(crate) fn punch_inline_images(&mut self, rect: CellClip) {
        self.back_images.punch_rect(rect);
    }

    /// Write a single narrow symbol (`width == 1`, `Stable`) directly (e.g. box-drawing,
    /// HalfBlock `▀`, Braille `⠀`–`⣿`), preserving cell `bg` when `bg_override` is `None`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_symbol(
        &mut self,
        col: u16,
        row: u16,
        clip: CellClip,
        ch: char,
        fg: Color,
        bg_override: Option<Color>,
        style: GlyphStyle,
    ) {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        self.write_cluster(
            col,
            row,
            clip,
            s,
            1,
            WidthStability::Stable,
            fg,
            255,
            bg_override,
            style,
            None,
        );
    }

    #[inline]
    pub(crate) fn cell_back(&self, col: u16, row: u16) -> Option<InternalCell> {
        if col < self.cols && row < self.rows {
            Some(self.back.cells[self.idx(col, row)])
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn symbol_back(&self, col: u16, row: u16) -> Option<&str> {
        if col < self.cols && row < self.rows {
            Some(self.back.cell_symbol_at(self.idx(col, row)))
        } else {
            None
        }
    }

    pub(crate) fn cells_equal(&self, idx: usize) -> bool {
        let a = self.front.cells[idx];
        let b = self.back.cells[idx];
        if a.fg != b.fg || a.bg != b.bg || a.style != b.style || a.meta != b.meta {
            return false;
        }
        if a.has_hyperlink() && self.front.links.get(idx) != self.back.links.get(idx) {
            return false;
        }
        if a.sym == b.sym && a.arena_index().is_none() {
            return true;
        }
        self.front.cell_symbol_at(idx) == self.back.cell_symbol_at(idx)
    }

    pub(crate) fn inspect_cell(&self, col: u16, row: u16, use_front: bool) -> Option<Cell<'_>> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        let idx = self.idx(col, row);
        let plane = if use_front { &self.front } else { &self.back };
        let raw = plane.cells[idx];
        let sym = plane.cell_symbol_at(idx);
        let link = raw.has_hyperlink().then(|| plane.links.get(idx)).flatten();
        Some(Cell::new(sym, raw.fg, raw.bg, raw.style, raw.width(), link))
    }

    pub(crate) fn row_text(&self, row: u16, use_front: bool) -> String {
        if row >= self.rows {
            return String::new();
        }
        let plane = if use_front { &self.front } else { &self.back };
        let mut out = String::with_capacity(usize::from(self.cols));
        for col in 0..self.cols {
            let idx = self.idx(col, row);
            if plane.cells[idx].is_continuation() {
                continue;
            }
            out.push_str(plane.cell_symbol_at(idx));
        }
        while out.ends_with(' ') {
            out.pop();
        }
        out
    }

    pub(crate) fn to_plain_text(&self, use_front: bool) -> String {
        let mut out = String::new();
        for row in 0..self.rows {
            if row > 0 {
                out.push('\n');
            }
            out.push_str(&self.row_text(row, use_front));
        }
        out
    }

    /// Verify Lead/Continuation pairing and arena invariants across `back`.
    #[cfg(any(test, kani))]
    pub(crate) fn verify_invariants(&self) -> Result<(), &'static str> {
        let plane = &self.back;
        if plane.cells.len() != usize::from(self.cols) * usize::from(self.rows) {
            return Err("cell count does not match cols * rows");
        }
        for row in 0..self.rows {
            for col in 0..self.cols {
                let cell = plane.cells[self.idx(col, row)];
                if cell.width() == 2 {
                    if col + 1 >= self.cols {
                        return Err("wide lead at rightmost column");
                    }
                    let next = plane.cells[self.idx(col + 1, row)];
                    if !next.is_continuation() {
                        return Err("wide lead not followed by continuation");
                    }
                }
                if cell.is_continuation() {
                    if col == 0 {
                        return Err("continuation at column 0");
                    }
                    let prev = plane.cells[self.idx(col - 1, row)];
                    if prev.width() != 2 {
                        return Err("continuation not preceded by wide lead");
                    }
                }
                if let Some(arena_idx) = cell.arena_index() {
                    if plane.arena.get(arena_idx).is_none() {
                        return Err("dangling cluster arena index");
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/surface/tui/cell_grid.rs"]
mod tests;

#[cfg(all(kani, feature = "tui"))]
#[path = "../../../proofs/kani/surface/tui_grid.rs"]
mod kani_proofs;
