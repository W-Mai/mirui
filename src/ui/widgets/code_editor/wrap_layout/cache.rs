//! Bounded visible-line [`LineCache`] with retained scratch buffers (0 steady-state allocs).

use alloc::string::String;
use alloc::vec::Vec;

use textflow::bidi::Direction;
use textflow::shaping::{ShapeRequest, ShapedGlyph, TextRange};
use textflow::unicode::Script;

use crate::render::font::Font;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::Fixed;
use crate::types::fixed::{from_textflow, to_textflow};
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::{TextEditDelta, TextSlice};

use super::super::syntax::{HighlightSpan, LexState, SyntaxHighlighter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineStop {
    pub(crate) byte_offset: u32,
    pub(crate) x: Fixed,
}

/// One visual row produced by shaping (and optionally soft-wrapping) a logical line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisualSubLine {
    pub(crate) byte_start: u32,
    pub(crate) byte_end: u32,
    pub(crate) width: Fixed,
    pub(crate) glyph_start: u32,
    pub(crate) glyph_end: u32,
    pub(crate) stop_start: u32,
    pub(crate) stop_end: u32,
}

/// Retained cache slot for one visible logical line — all internal `Vec`/`String` capacities are
/// cleared and reused across frames so steady-state typing and scrolling allocate 0 bytes.
#[derive(Clone, Debug, Default)]
pub(crate) struct CachedLine {
    pub(crate) valid: bool,
    pub(crate) line_index: usize,
    pub(crate) lex_state_in: LexState,
    pub(crate) lex_state_out: LexState,
    pub(crate) font_key: u64,
    pub(crate) tab_size: TabSize,
    pub(crate) wrap_width_bits: i32,
    pub(crate) syntax_gen: u64,
    pub(crate) last_used_frame: u64,
    pub(crate) text: String,
    pub(crate) spans: Vec<HighlightSpan>,
    pub(crate) glyphs: Vec<PositionedGlyph>,
    pub(crate) glyph_clusters: Vec<(u32, u32)>,
    pub(crate) stops: Vec<LineStop>,
    pub(crate) visual_lines: Vec<VisualSubLine>,
    pub(crate) max_width: Fixed,
}

impl CachedLine {
    /// Pre-allocate retained slot buffers sized to the target platform: full desktop width on
    /// `std` and compact SRAM-friendly capacity on `no_std` MCUs (preserving 0 steady-state heap
    /// allocations during scrolling and typing on both targets).
    fn with_capacity() -> Self {
        #[cfg(feature = "std")]
        let (text_cap, span_cap, glyph_cap, stop_cap, vline_cap) = (128, 24, 128, 144, 8);
        #[cfg(not(feature = "std"))]
        let (text_cap, span_cap, glyph_cap, stop_cap, vline_cap) = (40, 12, 32, 40, 4);
        Self {
            text: String::with_capacity(text_cap),
            spans: Vec::with_capacity(span_cap),
            glyphs: Vec::with_capacity(glyph_cap),
            glyph_clusters: Vec::with_capacity(glyph_cap),
            stops: Vec::with_capacity(stop_cap),
            visual_lines: Vec::with_capacity(vline_cap),
            ..Self::default()
        }
    }
    /// Locate `(sub_row, x)` for UTF-8 byte offset `rel_byte` within this logical line.
    pub(crate) fn position_for_byte(&self, rel_byte: usize) -> (usize, Fixed) {
        let target = rel_byte as u32;
        for (sub_idx, sub) in self.visual_lines.iter().enumerate() {
            let is_last = sub_idx + 1 == self.visual_lines.len();
            if target < sub.byte_end || (is_last && target <= sub.byte_end) {
                let stops = &self.stops[sub.stop_start as usize..sub.stop_end as usize];
                let mut best_x = Fixed::ZERO;
                for st in stops {
                    if st.byte_offset <= target {
                        best_x = st.x;
                    } else {
                        break;
                    }
                }
                return (sub_idx, best_x);
            }
        }
        self.visual_lines.last().map_or((0, Fixed::ZERO), |last| {
            (self.visual_lines.len() - 1, last.width)
        })
    }

    /// Hit-test horizontal coordinate `local_x` inside `sub_row`, returning UTF-8 byte offset
    /// relative to logical line start.
    ///
    /// On non-last soft-wrapped sub-rows, excludes the trailing `sub.byte_end` stop (which maps
    /// onto `sub_row + 1` in [`Self::position_for_byte`]) so `ArrowUp` from a continuation row
    /// never bounces back onto `sub_row + 1`.
    pub(crate) fn byte_for_x(&self, sub_row: usize, local_x: Fixed) -> usize {
        if self.visual_lines.is_empty() {
            return 0;
        }
        let clamped_sub = sub_row.min(self.visual_lines.len() - 1);
        let is_last = clamped_sub + 1 >= self.visual_lines.len();
        let sub = self.visual_lines[clamped_sub];
        let all_stops = &self.stops[sub.stop_start as usize..sub.stop_end as usize];
        let stops = if !is_last && all_stops.len() >= 2 {
            // Keep all stops strictly before the wrap boundary (`sub.byte_end`).
            let cut = all_stops
                .iter()
                .rposition(|s| s.byte_offset < sub.byte_end)
                .map_or(1, |idx| idx + 1);
            &all_stops[..cut]
        } else {
            all_stops
        };
        if stops.is_empty() {
            return sub.byte_start as usize;
        }
        if local_x <= stops[0].x {
            return stops[0].byte_offset as usize;
        }
        for pair in stops.windows(2) {
            let mid = (pair[0].x + pair[1].x) / Fixed::from_int(2);
            if local_x < mid {
                return pair[0].byte_offset as usize;
            }
        }
        stops
            .last()
            .map_or(sub.byte_start as usize, |s| s.byte_offset as usize)
    }

    /// Compute the x-span `(x0, x1)` of byte range `sel_start..sel_end` clipped to `sub_row`.
    pub(crate) fn selection_span_in_subrow(
        &self,
        sub_row: usize,
        sel_start: usize,
        sel_end: usize,
    ) -> Option<(Fixed, Fixed)> {
        let sub = self.visual_lines.get(sub_row)?;
        let s0 = sel_start.max(sub.byte_start as usize);
        let s1 = sel_end.min(sub.byte_end as usize);
        if s0 >= s1 {
            return None;
        }
        let stops = &self.stops[sub.stop_start as usize..sub.stop_end as usize];
        let x_of = |byte: usize| -> Fixed {
            let b = byte as u32;
            let mut acc = Fixed::ZERO;
            for st in stops {
                if st.byte_offset <= b {
                    acc = st.x;
                } else {
                    break;
                }
            }
            acc
        };
        Some((x_of(s0), x_of(s1)))
    }
}

/// Atomic shaped cluster (1+ glyphs sharing one byte range, or one synthetic tab stop) so
/// soft-wrap never splits multi-glyph clusters and computes tabs from each sub-row's pen x.
#[derive(Clone, Copy, Debug)]
struct ClusterUnit {
    byte_start: u32,
    byte_end: u32,
    glyph_start: u32,
    glyph_end: u32,
    advance: Fixed,
    breakable: bool,
    is_tab: bool,
}

/// Transient shaping scratch shared across all [`CachedLine`] slots so only 1 copy exists per editor.
#[derive(Clone, Debug, Default)]
struct ShapeScratch {
    shaped: Vec<ShapedGlyph>,
    raw_glyphs: Vec<PositionedGlyph>,
    raw_glyph_advances: Vec<Fixed>,
    units: Vec<ClusterUnit>,
}

/// Compute the bounded visible-line cache slot count for the active target.
///
/// Desktop (`std`) keeps generous scroll-back headroom (`8..=256`); `no_std` MCUs bound the pool
/// to `4..=32` slots so 128×128 panels stay lean (~11 slots) while 240×320/320×240 panels still
/// fit every visible row without frame-to-frame LRU thrashing.
#[inline]
pub(crate) const fn line_cache_slot_cap(desired_slots: usize) -> usize {
    #[cfg(feature = "std")]
    let (min_slots, max_slots) = (8, 256);
    #[cfg(not(feature = "std"))]
    let (min_slots, max_slots) = (4, 32);

    if desired_slots < min_slots {
        min_slots
    } else if desired_slots > max_slots {
        max_slots
    } else {
        desired_slots
    }
}

/// Compute the `additional` argument for `Vec::reserve` so `capacity >= target` even when
/// `len < capacity < target`.
#[inline]
pub(crate) const fn warm_reserve_additional(len: usize, cap: usize, target: usize) -> usize {
    if cap < target {
        target.saturating_sub(len)
    } else {
        0
    }
}

impl ShapeScratch {
    fn ensure_warm(&mut self) {
        #[cfg(feature = "std")]
        const SHAPED_CAP: usize = 256;
        #[cfg(feature = "std")]
        const GLYPH_CAP: usize = 128;
        #[cfg(not(feature = "std"))]
        const SHAPED_CAP: usize = 64;
        #[cfg(not(feature = "std"))]
        const GLYPH_CAP: usize = 32;

        let shaped_add =
            warm_reserve_additional(self.shaped.len(), self.shaped.capacity(), SHAPED_CAP);
        if shaped_add > 0 {
            self.shaped.reserve(shaped_add);
        }
        let glyphs_add =
            warm_reserve_additional(self.raw_glyphs.len(), self.raw_glyphs.capacity(), GLYPH_CAP);
        if glyphs_add > 0 {
            self.raw_glyphs.reserve(glyphs_add);
        }
        let adv_add = warm_reserve_additional(
            self.raw_glyph_advances.len(),
            self.raw_glyph_advances.capacity(),
            GLYPH_CAP,
        );
        if adv_add > 0 {
            self.raw_glyph_advances.reserve(adv_add);
        }
        let units_add = warm_reserve_additional(self.units.len(), self.units.capacity(), GLYPH_CAP);
        if units_add > 0 {
            self.units.reserve(units_add);
        }
    }
}

/// Bounded retained pool of shaped visible lines (`0` steady-state heap allocations).
#[derive(Clone, Debug, Default)]
pub(crate) struct LineCache {
    slots: Vec<CachedLine>,
    scratch: ShapeScratch,
    frame_counter: u64,
}

impl LineCache {
    pub(crate) fn begin_frame(&mut self, desired_slots: usize) {
        self.frame_counter = self.frame_counter.saturating_add(1);
        let cap = line_cache_slot_cap(desired_slots);
        if self.slots.len() < cap {
            self.slots.resize_with(cap, CachedLine::with_capacity);
        }
        self.scratch.ensure_warm();
    }

    pub(crate) fn invalidate_all(&mut self) {
        for slot in &mut self.slots {
            slot.valid = false;
        }
    }

    pub(crate) fn invalidate_from_line(&mut self, from_line: usize) {
        for slot in &mut self.slots {
            if slot.valid && slot.line_index >= from_line {
                slot.valid = false;
            }
        }
    }

    /// Shift unaffected cached lines and invalidate only lines touched by `delta`.
    pub(crate) fn apply_delta(&mut self, delta: TextEditDelta) {
        let old_lines = delta.old_lines();
        let new_lines = delta.new_lines();
        let old_span = old_lines.len();
        let new_span = new_lines.len();
        for slot in &mut self.slots {
            if !slot.valid {
                continue;
            }
            if slot.line_index >= old_lines.end {
                slot.line_index = slot
                    .line_index
                    .saturating_sub(old_span)
                    .saturating_add(new_span);
            } else if slot.line_index >= old_lines.start {
                slot.valid = false;
            }
        }
    }

    /// Look up an already-valid cached line for read-only inspection (e.g. hit-testing).
    pub(crate) fn find_valid(&self, line_index: usize) -> Option<&CachedLine> {
        self.slots
            .iter()
            .find(|s| s.valid && s.line_index == line_index)
    }

    /// Maximum rendered line width across all currently valid slots (used after deleting lines).
    pub(crate) fn max_valid_width(&self) -> Fixed {
        self.slots
            .iter()
            .filter(|s| s.valid)
            .map(|s| s.max_width)
            .fold(Fixed::ZERO, Fixed::max)
    }

    /// Retrieve or shape+highlight `line_index` into a retained slot (0 steady-state allocs).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_shape(
        &mut self,
        doc: TextSlice<'_>,
        line_index: usize,
        lex_state_in: LexState,
        highlighter: &dyn SyntaxHighlighter,
        syntax_gen: u64,
        font: &Font,
        font_key: u64,
        space_advance: Fixed,
        tab_size: TabSize,
        wrap_width: Option<Fixed>,
    ) -> &CachedLine {
        let wrap_bits = wrap_width.map_or(0, Fixed::to_bits);
        let frame = self.frame_counter;
        if let Some(pos) = self.slots.iter().position(|s| {
            s.valid
                && s.line_index == line_index
                && s.lex_state_in == lex_state_in
                && s.font_key == font_key
                && s.tab_size == tab_size
                && s.wrap_width_bits == wrap_bits
                && s.syntax_gen == syntax_gen
        }) {
            self.slots[pos].last_used_frame = frame;
            return &self.slots[pos];
        }

        // Choose the stale valid slot for `line_index` first (maintaining <=1 valid slot per
        // logical line across resize/font/style changes), then any invalid slot, then LRU.
        if self.slots.is_empty() {
            #[cfg(feature = "std")]
            let initial = 16;
            #[cfg(not(feature = "std"))]
            let initial = 8;
            self.slots.resize_with(initial, CachedLine::with_capacity);
            self.scratch.ensure_warm();
        }
        let slot_idx = self
            .slots
            .iter()
            .position(|s| s.valid && s.line_index == line_index)
            .or_else(|| self.slots.iter().position(|s| !s.valid))
            .unwrap_or_else(|| {
                self.slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.last_used_frame)
                    .map_or(0, |(idx, _)| idx)
            });

        let slot = &mut self.slots[slot_idx];
        slot.text.clear();
        if let Some(range) = doc.line_range(line_index) {
            let slice = doc.slice(range);
            for chunk in slice.chunks() {
                slot.text.push_str(chunk);
            }
            if slot.text.ends_with('\n') {
                slot.text.pop();
                if slot.text.ends_with('\r') {
                    slot.text.pop();
                }
            }
        }

        slot.spans.clear();
        let lex_out =
            highlighter.highlight_line(line_index, &slot.text, lex_state_in, &mut slot.spans);

        shape_line_into(
            slot,
            &mut self.scratch,
            font,
            space_advance,
            tab_size,
            wrap_width,
        );

        slot.valid = true;
        slot.line_index = line_index;
        slot.lex_state_in = lex_state_in;
        slot.lex_state_out = lex_out;
        slot.font_key = font_key;
        slot.tab_size = tab_size;
        slot.wrap_width_bits = wrap_bits;
        slot.syntax_gen = syntax_gen;
        slot.last_used_frame = frame;
        &self.slots[slot_idx]
    }
}

/// Shape `slot.text` with pen-aware `tab_size` and optional soft-wrapping (`wrap_width`),
/// writing glyphs, cluster byte ranges, caret stops, and visual sub-lines into `slot`'s retained
/// buffers (0 steady-state heap allocations once warm).
fn shape_line_into(
    slot: &mut CachedLine,
    scratch: &mut ShapeScratch,
    font: &Font,
    space_advance: Fixed,
    tab_size: TabSize,
    wrap_width: Option<Fixed>,
) {
    slot.glyphs.clear();
    slot.glyph_clusters.clear();
    slot.stops.clear();
    slot.visual_lines.clear();
    scratch.raw_glyphs.clear();
    scratch.raw_glyph_advances.clear();
    scratch.units.clear();
    slot.max_width = Fixed::ZERO;

    let text = slot.text.as_str();
    let tab_stops = tab_size.resolve(space_advance.max(Fixed::ONE));
    let space_adv = space_advance.max(Fixed::ONE);

    if text.is_empty() {
        slot.stops.push(LineStop {
            byte_offset: 0,
            x: Fixed::ZERO,
        });
        slot.visual_lines.push(VisualSubLine {
            byte_start: 0,
            byte_end: 0,
            width: Fixed::ZERO,
            glyph_start: 0,
            glyph_end: 0,
            stop_start: 0,
            stop_end: 1,
        });
        return;
    }

    // Pass 1: shape into atomic cluster units, keeping `\t` dynamic for per-sub-row tab stops.
    let mut seg_start = 0usize;
    let bytes = text.as_bytes();
    while seg_start < text.len() {
        if bytes[seg_start] == b'\t' {
            let g_idx = scratch.raw_glyphs.len() as u32;
            scratch.units.push(ClusterUnit {
                byte_start: seg_start as u32,
                byte_end: (seg_start + 1) as u32,
                glyph_start: g_idx,
                glyph_end: g_idx,
                advance: Fixed::ZERO,
                breakable: true,
                is_tab: true,
            });
            seg_start += 1;
            continue;
        }

        let seg_end = bytes[seg_start..]
            .iter()
            .position(|&b| b == b'\t')
            .map_or(text.len(), |rel| seg_start + rel);
        let seg = &text[seg_start..seg_end];

        // Reserve shape_scratch cleanly without re-allocating on steady-state lines.
        let need = seg.chars().count().max(1);
        if scratch.shaped.len() < need {
            scratch.shaped.resize(
                need,
                ShapedGlyph::new(GlyphId::new(0), TextRange::new(0, 0)),
            );
        }
        let req = ShapeRequest::new(seg, 0..seg.len(), Direction::LeftToRight, Script::Common);
        let shape_res = match font.shape_into(font.size, &req, &mut scratch.shaped[..]) {
            Err(textflow::shaping::ShapeError::InsufficientCapacity { required }) => {
                if scratch.shaped.len() < required {
                    scratch.shaped.resize(
                        required,
                        ShapedGlyph::new(GlyphId::new(0), TextRange::new(0, 0)),
                    );
                }
                font.shape_into(font.size, &req, &mut scratch.shaped[..])
            }
            other => other,
        };
        if let Ok(count) = shape_res
            && count > 0
        {
            let mut gi = 0usize;
            while gi < count {
                let first = &scratch.shaped[gi];
                let c_start = seg_start + first.cluster.start as usize;
                let c_end = (seg_start + first.cluster.end as usize)
                    .min(seg_end)
                    .max(c_start);
                let g_start = scratch.raw_glyphs.len() as u32;
                let mut unit_adv = Fixed::ZERO;
                let mut gj = gi;
                while gj < count {
                    let g = &scratch.shaped[gj];
                    let gs = seg_start + g.cluster.start as usize;
                    let ge = (seg_start + g.cluster.end as usize).min(seg_end).max(gs);
                    if gs != c_start || ge != c_end {
                        break;
                    }
                    let adv = from_textflow(g.advance.x).max(Fixed::ZERO);
                    scratch.raw_glyphs.push(
                        PositionedGlyph::new(g.glyph_id(), FlowPoint { x: 0, y: 0 })
                            .with_offset(g.offset)
                            .with_advance(g.advance),
                    );
                    scratch.raw_glyph_advances.push(adv);
                    unit_adv += adv;
                    gj += 1;
                }
                let g_end = scratch.raw_glyphs.len() as u32;
                let is_ws = text
                    .get(c_start..c_end)
                    .is_some_and(|s| s.bytes().all(|b| b.is_ascii_whitespace()));
                scratch.units.push(ClusterUnit {
                    byte_start: c_start as u32,
                    byte_end: c_end as u32,
                    glyph_start: g_start,
                    glyph_end: g_end,
                    advance: unit_adv,
                    breakable: is_ws,
                    is_tab: false,
                });
                gi = gj;
            }
        } else {
            // Grapheme-safe fallback if shaping rejects a complex cluster or produces 0 glyphs.
            let mut local = 0usize;
            for g in textflow::unicode::graphemes(seg) {
                let s = g.text;
                let c_start = seg_start + local;
                let c_end = c_start + s.len();
                let ch = s.chars().next().unwrap_or(' ');
                let id = font.map_char(ch).unwrap_or(GlyphId::new(0));
                let adv = font
                    .glyph_advance(id, font.size)
                    .unwrap_or(space_adv)
                    .max(Fixed::ZERO);
                let is_ws = s.bytes().all(|b| b.is_ascii_whitespace());
                let g_start = scratch.raw_glyphs.len() as u32;
                scratch
                    .raw_glyphs
                    .push(PositionedGlyph::new(id, FlowPoint { x: 0, y: 0 }));
                scratch.raw_glyph_advances.push(adv);
                let g_end = scratch.raw_glyphs.len() as u32;
                scratch.units.push(ClusterUnit {
                    byte_start: c_start as u32,
                    byte_end: c_end as u32,
                    glyph_start: g_start,
                    glyph_end: g_end,
                    advance: adv,
                    breakable: is_ws,
                    is_tab: false,
                });
                local += s.len();
            }
        }
        seg_start = seg_end;
    }

    let unit_advance = |u: &ClusterUnit, cur_x: Fixed| -> Fixed {
        if u.is_tab {
            match tab_stops {
                textflow::TabStops::None => space_adv,
                textflow::TabStops::Uniform(step) => {
                    let cur_tf = to_textflow(cur_x).max(0) as usize;
                    let delta_tf = textflow::TabStops::Uniform(step)
                        .advance_from(cur_tf)
                        .unwrap_or(step.get());
                    from_textflow(delta_tf as i32).max(Fixed::ONE)
                }
            }
        } else {
            u.advance
        }
    };

    // Pass 2: partition atomic cluster units into 1+ VisualSubLines (word-preferred soft wrap).
    let total_units = scratch.units.len();
    let mut row_start = 0usize;
    while row_start < total_units {
        let mut row_end = row_start;
        let mut row_w = Fixed::ZERO;
        let mut last_break: Option<usize> = None;

        while row_end < total_units {
            let u = &scratch.units[row_end];
            let adv = unit_advance(u, row_w);
            if let Some(max_w) = wrap_width
                && row_end > row_start
                && row_w + adv > max_w
            {
                if let Some(brk) = last_break
                    && brk > row_start
                {
                    row_end = brk;
                }
                break;
            }
            row_w += adv;
            row_end += 1;
            if u.breakable {
                last_break = Some(row_end);
            }
        }
        if row_end == row_start {
            row_end = (row_start + 1).min(total_units);
        }

        let g_start = slot.glyphs.len() as u32;
        let s_start = slot.stops.len() as u32;
        let byte_start = scratch.units[row_start].byte_start;
        let byte_end = scratch.units[row_end - 1].byte_end;
        let mut x = Fixed::ZERO;
        slot.stops.push(LineStop {
            byte_offset: byte_start,
            x,
        });
        for idx in row_start..row_end {
            let u = scratch.units[idx];
            let adv = unit_advance(&u, x);
            if !u.is_tab {
                let mut inner_x = x;
                for g_i in u.glyph_start as usize..u.glyph_end as usize {
                    let mut glyph = scratch.raw_glyphs[g_i];
                    glyph.origin = FlowPoint {
                        x: to_textflow(inner_x),
                        y: 0,
                    };
                    slot.glyphs.push(glyph);
                    slot.glyph_clusters.push((u.byte_start, u.byte_end));
                    inner_x += scratch.raw_glyph_advances[g_i];
                }
            }
            x += adv;
            slot.stops.push(LineStop {
                byte_offset: u.byte_end,
                x,
            });
        }
        let g_end = slot.glyphs.len() as u32;
        let s_end = slot.stops.len() as u32;
        if x > slot.max_width {
            slot.max_width = x;
        }
        slot.visual_lines.push(VisualSubLine {
            byte_start,
            byte_end,
            width: x,
            glyph_start: g_start,
            glyph_end: g_end,
            stop_start: s_start,
            stop_end: s_end,
        });
        row_start = row_end;
    }

    // Guarantee at least one VisualSubLine even if shaping produced no units for non-empty text.
    if slot.visual_lines.is_empty() {
        slot.stops.push(LineStop {
            byte_offset: 0,
            x: Fixed::ZERO,
        });
        slot.stops.push(LineStop {
            byte_offset: text.len() as u32,
            x: Fixed::ZERO,
        });
        slot.visual_lines.push(VisualSubLine {
            byte_start: 0,
            byte_end: text.len() as u32,
            width: Fixed::ZERO,
            glyph_start: 0,
            glyph_end: 0,
            stop_start: 0,
            stop_end: 2,
        });
    }
}
