//! Zero-allocation steady-state ANSI diff encoder for [`DoubleCellGrid`].
//!
//! Features:
//! - 0-byte idle fast path (skips DEC 2026 envelope and flush when nothing changed).
//! - Row-by-row diffing with incremental cursor positioning.
//! - SGR delta tracking including Bold/Dim mutual-reset (`CSI 22 m` re-emit rule),
//!   styled underlines (`CSI 4:1..5 m`), underline RGB colour (`CSI 58:2::r:g:b m`),
//!   and OSC 8 hyperlinks.
//! - Colour quantization across `TrueColor`, `Ansi256`, `Ansi16`, and `Monochrome` (`NO_COLOR`).
//! - Column-Drift Firewall: re-anchors cursor position with explicit `CSI row;col H`
//!   after any `WidthStability::TerminalDependent` cluster.
//! - Hardware cursor placement & DECSCUSR shape emission.

use alloc::vec::Vec;

use crate::render::backends::tui::image_proto::{
    KITTY_DELETE_ALL, encode_kitty_rgba, encode_sixel_rgba_with_scratch,
};
use crate::render::text_style::{GlyphStyle, GlyphUnderline, UnderlineStyle};
use crate::types::Color;
use crate::ui::text_input::CursorShape;
use crate::ui::theme::ANSI16_PALETTE;

use super::ResolvedTuiColor;
use super::cell_grid::{DoubleCellGrid, InlineImageProtocol, InternalCell};

/// Hardware terminal cursor request synced from [`crate::ui::text_input::TextInputState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HardwareCursor {
    pub(crate) col: u16,
    pub(crate) row: u16,
    pub(crate) shape: CursorShape,
    pub(crate) blinking: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuantizedColor {
    Default,
    Rgb(u8, u8, u8),
    Indexed(u8),
    Ansi16(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ActiveSgr {
    fg: Option<QuantizedColor>,
    bg: Option<QuantizedColor>,
    bold: bool,
    dim: bool,
    italic: bool,
    strikethrough: bool,
    reverse: bool,
    underline: Option<UnderlineStyle>,
    underline_color: Option<QuantizedColor>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct EncoderState {
    last_cursor: Option<HardwareCursor>,
    last_cursor_valid: bool,
    active_kitty_images: bool,
    active_sixel_images: bool,
    last_color_mode: Option<ResolvedTuiColor>,
    last_base_bg: Option<Color>,
    last_transparent_bg: bool,
}

/// Reusable ANSI diff buffer retaining heap capacity across frames (0 steady-state allocs).
pub(crate) struct AnsiDiffEncoder {
    out: Vec<u8>,
    sixel_band_scratch: Vec<u8>,
    state: EncoderState,
    prev_state: EncoderState,
}

impl Default for AnsiDiffEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl AnsiDiffEncoder {
    pub(crate) fn new() -> Self {
        Self {
            out: Vec::with_capacity(16 * 1024),
            sixel_band_scratch: Vec::new(),
            state: EncoderState::default(),
            prev_state: EncoderState::default(),
        }
    }

    pub(crate) fn invalidate_cursor(&mut self) {
        self.state.last_cursor_valid = false;
    }

    /// Restore tracked cursor/image state when flushing the encoded slice fails.
    pub(crate) fn rollback_last_encode(&mut self) {
        self.state = self.prev_state;
    }

    #[inline]
    pub(crate) fn last_bytes(&self) -> &[u8] {
        &self.out
    }

    /// Encode a cursor-only update (`DECSCUSR` + `MoveTo` + `CSI ?25 h/l`) without touching cells.
    /// Returns `&[]` when cursor state already matches the last committed terminal state.
    pub(crate) fn encode_cursor_only(
        &mut self,
        row_origin: u16,
        cursor: Option<HardwareCursor>,
    ) -> &[u8] {
        self.out.clear();
        self.prev_state = self.state;
        if self.state.last_cursor_valid && self.state.last_cursor == cursor {
            return &self.out;
        }
        self.out.extend_from_slice(b"\x1b[?2026h");
        emit_hardware_cursor(&mut self.out, row_origin, cursor);
        self.out.extend_from_slice(b"\x1b[?2026l");
        self.state.last_cursor = cursor;
        self.state.last_cursor_valid = true;
        &self.out
    }

    /// Encode the diff from `grid.front` -> `grid.back` into the retained byte buffer.
    ///
    /// - `transparent_bg`: when `true` (and not `Monochrome`), cells whose background RGB matches
    ///   `grid.base_bg()` emit `SGR 49` (terminal default background) instead of an explicit colour.
    /// - `row_origin`: 0-based terminal row offset (`0` for fullscreen, inline start row for inline).
    /// - Returns an empty slice (`&[]`) when zero cells, images, and cursor state changed.
    pub(crate) fn encode(
        &mut self,
        grid: &DoubleCellGrid,
        color_mode: ResolvedTuiColor,
        transparent_bg: bool,
        row_origin: u16,
        cursor: Option<HardwareCursor>,
    ) -> &[u8] {
        self.out.clear();
        self.prev_state = self.state;
        let cols = grid.cols();
        let rows = grid.rows();
        let base_bg = grid.base_bg();
        let base_bg_lum = luminance(base_bg);
        let uses_base_bg = color_mode == ResolvedTuiColor::Monochrome || transparent_bg;
        let mode_or_bg_changed = self.state.last_color_mode != Some(color_mode)
            || self.state.last_transparent_bg != transparent_bg
            || (uses_base_bg && self.state.last_base_bg != Some(base_bg));
        let full = grid.force_full_redraw
            || mode_or_bg_changed
            || (self.state.active_sixel_images && !grid.front_images.has_sixel());
        let cursor_changed = !self.state.last_cursor_valid || self.state.last_cursor != cursor;
        let images_changed = !grid.images_unchanged();
        let emit_images = !grid.back_images.is_empty() && (full || images_changed);
        let clear_kitty = (self.state.active_kitty_images || grid.front_images.has_kitty())
            && (full || images_changed);
        // Sixel has no protocol-level delete command: erasing removed, shrunk, or punched
        // Sixel regions requires rewriting the terminal cells that held the previous Sixel.
        let clear_sixel = (self.state.active_sixel_images || grid.front_images.has_sixel())
            && (full || images_changed);

        // Fast-path idle scan: zero bytes emitted when no cells, images, or cursor changed.
        let mut any_cell_changed = full || (clear_sixel && grid.front_images.has_sixel());
        if !any_cell_changed {
            let total = usize::from(cols) * usize::from(rows);
            for idx in 0..total {
                if !grid.cells_equal(idx) {
                    any_cell_changed = true;
                    break;
                }
            }
        }
        if !any_cell_changed && !cursor_changed && !emit_images && !clear_kitty {
            return &self.out;
        }

        // DEC 2026 synchronized output start.
        self.out.extend_from_slice(b"\x1b[?2026h");
        // Hide cursor during bulk repaint or inline image placement so it never flickers.
        if any_cell_changed || emit_images || clear_kitty {
            self.out.extend_from_slice(b"\x1b[?25l");
        }
        if clear_kitty {
            self.out.extend_from_slice(KITTY_DELETE_ALL);
        }

        let mut sgr = ActiveSgr::default();
        let mut active_link: Option<&str> = None;
        let mut pen_col: Option<u16> = None;
        let mut pen_row: Option<u16> = None;

        let mut reemit_sixel = false;
        if any_cell_changed {
            // Reset SGR once at frame start when doing a full redraw so terminal state is deterministic.
            if full {
                self.out.extend_from_slice(b"\x1b[0m");
            }
            for row in 0..rows {
                let mut col: u16 = 0;
                while col < cols {
                    let idx = grid.idx(col, row);
                    let cell = grid.back.cells[idx];
                    if cell.is_continuation() {
                        col += 1;
                        continue;
                    }
                    let width = cell.width().max(1);
                    let changed = full
                        || !grid.cells_equal(idx)
                        || (width == 2 && col + 1 < cols && !grid.cells_equal(idx + 1))
                        || (clear_sixel && grid.front_images.sixel_covers_span(col, row, width));
                    if !changed {
                        col += u16::from(width);
                        continue;
                    }
                    if !emit_images
                        && !reemit_sixel
                        && grid.back_images.has_sixel()
                        && grid.back_images.sixel_covers_span(col, row, width)
                    {
                        // Rewriting a cell under an unchanged Sixel wipes those terminal pixels;
                        // re-emit Sixel placements after the cell pass without duplicating Kitty.
                        reemit_sixel = true;
                    }

                    // Position cursor only when not already at `(col, row)`.
                    if pen_row != Some(row) || pen_col != Some(col) {
                        write_move_to(&mut self.out, row_origin.saturating_add(row), col);
                        pen_row = Some(row);
                    }

                    // Emit OSC 8 hyperlink transition if needed.
                    let next_link = if cell.has_hyperlink() {
                        grid.back.links.get(idx)
                    } else {
                        None
                    };
                    if next_link != active_link {
                        write_osc8(&mut self.out, next_link.unwrap_or(""));
                        active_link = next_link;
                    }

                    // Emit minimal SGR delta.
                    emit_sgr_delta(
                        &mut self.out,
                        &mut sgr,
                        cell,
                        color_mode,
                        base_bg,
                        base_bg_lum,
                        transparent_bg,
                    );

                    // Emit cluster UTF-8 bytes.
                    let sym = grid.back.cell_symbol_at(idx);
                    self.out.extend_from_slice(sym.as_bytes());

                    // Column-Drift Firewall: after any terminal-dependent width cluster,
                    // invalidate `pen_col` so the very next cell emits an explicit MoveTo!
                    if cell.is_terminal_dependent() {
                        pen_col = None;
                    } else {
                        pen_col = Some(col.saturating_add(u16::from(width)));
                    }
                    col += u16::from(width);
                }
            }

            // Close any open hyperlink and reset SGR cleanly before cursor restoration.
            if active_link.is_some() {
                write_osc8(&mut self.out, "");
            }
            if sgr != ActiveSgr::default() {
                self.out.extend_from_slice(b"\x1b[0m");
            }
        }

        // Inline terminal image protocols (Kitty Graphics / Sixel) encoded with inline `row_origin`.
        if emit_images || reemit_sixel {
            for img in &grid.back_images.items {
                if !emit_images && img.protocol != InlineImageProtocol::Sixel {
                    continue;
                }
                let target_row = row_origin.saturating_add(img.row);
                let rgba = grid.back_images.bytes_for(img);
                match img.protocol {
                    InlineImageProtocol::Kitty => encode_kitty_rgba(
                        &mut self.out,
                        img.col,
                        target_row,
                        img.cols,
                        img.rows,
                        img.width,
                        img.height,
                        rgba,
                    ),
                    InlineImageProtocol::Sixel => encode_sixel_rgba_with_scratch(
                        &mut self.out,
                        img.col,
                        target_row,
                        img.width,
                        img.height,
                        rgba,
                        &mut self.sixel_band_scratch,
                    ),
                }
            }
        }

        // Hardware cursor shape (DECSCUSR) & visibility/position.
        emit_hardware_cursor(&mut self.out, row_origin, cursor);
        self.state.last_cursor = cursor;
        self.state.last_cursor_valid = true;
        self.state.active_kitty_images = grid.back_images.has_kitty();
        self.state.active_sixel_images = grid.back_images.has_sixel();
        self.state.last_color_mode = Some(color_mode);
        self.state.last_base_bg = Some(base_bg);
        self.state.last_transparent_bg = transparent_bg;

        // DEC 2026 synchronized output end.
        self.out.extend_from_slice(b"\x1b[?2026l");
        &self.out
    }
}

fn emit_hardware_cursor(out: &mut Vec<u8>, row_origin: u16, cursor: Option<HardwareCursor>) {
    match cursor {
        Some(c) if c.shape != CursorShape::Hidden => {
            let ps = decscusr_code(c.shape, c.blinking);
            write_csi_u8_space_q(out, ps);
            write_move_to(out, row_origin.saturating_add(c.row), c.col);
            out.extend_from_slice(b"\x1b[?25h");
        }
        _ => {
            out.extend_from_slice(b"\x1b[?25l");
        }
    }
}

#[inline]
fn decscusr_code(shape: CursorShape, blinking: bool) -> u8 {
    match (shape, blinking) {
        (CursorShape::Block, true) => 1,
        (CursorShape::Block, false) => 2,
        (CursorShape::Underline, true) => 3,
        (CursorShape::Underline, false) => 4,
        (CursorShape::Bar, true) => 5,
        (CursorShape::Bar, false) => 6,
        (CursorShape::Hidden, _) => 2,
    }
}

/// Zero-alloc decimal integer writer into `Vec<u8>`.
#[inline]
fn push_u16(out: &mut Vec<u8>, mut value: u16) {
    let mut digits = [0u8; 5];
    let mut len = 0usize;
    loop {
        digits[len] = b'0' + (value % 10) as u8;
        len += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while len > 0 {
        len -= 1;
        out.push(digits[len]);
    }
}

#[inline]
fn write_move_to(out: &mut Vec<u8>, row0: u16, col0: u16) {
    out.extend_from_slice(b"\x1b[");
    push_u16(out, row0.saturating_add(1));
    out.push(b';');
    push_u16(out, col0.saturating_add(1));
    out.push(b'H');
}

#[inline]
fn write_csi_u8_space_q(out: &mut Vec<u8>, ps: u8) {
    out.extend_from_slice(b"\x1b[");
    push_u16(out, u16::from(ps));
    out.extend_from_slice(b" q");
}

#[inline]
fn write_osc8(out: &mut Vec<u8>, url: &str) {
    out.extend_from_slice(b"\x1b]8;;");
    for &b in url.as_bytes() {
        if b >= 0x20 && b != 0x7F {
            out.push(b);
        }
    }
    out.extend_from_slice(b"\x1b\\");
}

#[inline]
fn quantize(color: Color, mode: ResolvedTuiColor) -> QuantizedColor {
    match mode {
        ResolvedTuiColor::TrueColor => QuantizedColor::Rgb(color.r, color.g, color.b),
        ResolvedTuiColor::Ansi256 => {
            QuantizedColor::Indexed(rgb_to_ansi256(color.r, color.g, color.b))
        }
        ResolvedTuiColor::Ansi16 => {
            QuantizedColor::Ansi16(rgb_to_ansi16(color.r, color.g, color.b))
        }
        ResolvedTuiColor::Monochrome => QuantizedColor::Default,
    }
}

#[inline]
fn luminance(c: Color) -> u16 {
    (u16::from(c.r) * 54 + u16::from(c.g) * 183 + u16::from(c.b) * 19) >> 8
}

fn emit_sgr_delta(
    out: &mut Vec<u8>,
    active: &mut ActiveSgr,
    cell: InternalCell,
    mode: ResolvedTuiColor,
    base_bg: Color,
    base_bg_lum: u16,
    transparent_bg: bool,
) {
    let style: GlyphStyle = cell.style;
    let next_bold = style.is_bold();
    let mut next_dim = style.is_dim();
    let next_italic = style.is_italic();
    let next_strike = style.is_strikethrough();
    let next_ul = style.underline_spec();
    let next_ul_style = next_ul.map(|u| u.style);
    let next_ul_color = next_ul
        .and_then(|u: GlyphUnderline| u.color)
        .map(|c| quantize(c, mode))
        .filter(|&q| q != QuantizedColor::Default);

    let (next_fg, next_bg, next_reverse) = if mode == ResolvedTuiColor::Monochrome {
        let bg_lum = luminance(cell.bg);
        let fg_lum = luminance(cell.fg);
        // Emphasize fills whose luminance strongly contrasts with the frame's base surface
        // (symmetrical across both dark and light themes) via SGR 7 reverse video, and dim
        // low-contrast secondary text via SGR 2 without ever emitting colour codes.
        let rev = bg_lum.abs_diff(base_bg_lum) >= 64;
        if !rev && !cell.is_blank() && fg_lum.abs_diff(bg_lum) < 160 {
            next_dim = true;
        }
        (QuantizedColor::Default, QuantizedColor::Default, rev)
    } else {
        let next_bg = if transparent_bg
            && cell.bg.r == base_bg.r
            && cell.bg.g == base_bg.g
            && cell.bg.b == base_bg.b
        {
            QuantizedColor::Default
        } else {
            quantize(cell.bg, mode)
        };
        (quantize(cell.fg, mode), next_bg, false)
    };

    let mut opened = false;
    let mut sep = |buf: &mut Vec<u8>| {
        if !opened {
            buf.extend_from_slice(b"\x1b[");
            opened = true;
        } else {
            buf.push(b';');
        }
    };

    // Bold / Dim mutual-reset rule: clearing either emits `22`, which resets BOTH
    // on terminals, so the surviving attribute (`1` or `2`) must be re-emitted immediately.
    let bold_off = active.bold && !next_bold;
    let dim_off = active.dim && !next_dim;
    if bold_off || dim_off {
        sep(out);
        out.extend_from_slice(b"22");
        if next_bold {
            sep(out);
            out.push(b'1');
        }
        if next_dim {
            sep(out);
            out.push(b'2');
        }
    } else {
        if !active.bold && next_bold {
            sep(out);
            out.push(b'1');
        }
        if !active.dim && next_dim {
            sep(out);
            out.push(b'2');
        }
    }
    active.bold = next_bold;
    active.dim = next_dim;

    if active.italic != next_italic {
        sep(out);
        out.extend_from_slice(if next_italic { b"3" } else { b"23" });
        active.italic = next_italic;
    }

    if active.strikethrough != next_strike {
        sep(out);
        out.extend_from_slice(if next_strike { b"9" } else { b"29" });
        active.strikethrough = next_strike;
    }

    if active.reverse != next_reverse {
        sep(out);
        out.extend_from_slice(if next_reverse { b"7" } else { b"27" });
        active.reverse = next_reverse;
    }

    if active.underline != next_ul_style {
        sep(out);
        match next_ul_style {
            None => out.extend_from_slice(b"24"),
            Some(UnderlineStyle::Single) => out.extend_from_slice(b"4"),
            Some(UnderlineStyle::Double) => out.extend_from_slice(b"4:2"),
            Some(UnderlineStyle::Curly) => out.extend_from_slice(b"4:3"),
            Some(UnderlineStyle::Dotted) => out.extend_from_slice(b"4:4"),
            Some(UnderlineStyle::Dashed) => out.extend_from_slice(b"4:5"),
        }
        active.underline = next_ul_style;
    }

    if active.underline_color != next_ul_color {
        match next_ul_color {
            None => {
                sep(out);
                out.extend_from_slice(b"59");
            }
            Some(QuantizedColor::Rgb(r, g, b)) => {
                sep(out);
                out.extend_from_slice(b"58:2::");
                push_u16(out, u16::from(r));
                out.push(b':');
                push_u16(out, u16::from(g));
                out.push(b':');
                push_u16(out, u16::from(b));
            }
            Some(QuantizedColor::Indexed(idx)) => {
                sep(out);
                out.extend_from_slice(b"58:5:");
                push_u16(out, u16::from(idx));
            }
            Some(QuantizedColor::Ansi16(idx)) => {
                sep(out);
                out.extend_from_slice(b"58:5:");
                push_u16(out, u16::from(idx));
            }
            Some(QuantizedColor::Default) => {}
        }
        active.underline_color = next_ul_color;
    }

    if active.fg != Some(next_fg) {
        emit_color_sgr(out, &mut sep, next_fg, true);
        active.fg = Some(next_fg);
    }

    if active.bg != Some(next_bg) {
        emit_color_sgr(out, &mut sep, next_bg, false);
        active.bg = Some(next_bg);
    }

    if opened {
        out.push(b'm');
    }
}

fn emit_color_sgr(
    out: &mut Vec<u8>,
    sep: &mut impl FnMut(&mut Vec<u8>),
    color: QuantizedColor,
    is_fg: bool,
) {
    match color {
        QuantizedColor::Default => {
            sep(out);
            out.extend_from_slice(if is_fg { b"39" } else { b"49" });
        }
        QuantizedColor::Rgb(r, g, b) => {
            sep(out);
            out.extend_from_slice(if is_fg { b"38;2;" } else { b"48;2;" });
            push_u16(out, u16::from(r));
            out.push(b';');
            push_u16(out, u16::from(g));
            out.push(b';');
            push_u16(out, u16::from(b));
        }
        QuantizedColor::Indexed(idx) => {
            sep(out);
            out.extend_from_slice(if is_fg { b"38;5;" } else { b"48;5;" });
            push_u16(out, u16::from(idx));
        }
        QuantizedColor::Ansi16(idx) => {
            sep(out);
            let code = match (is_fg, idx < 8) {
                (true, true) => 30 + idx,
                (true, false) => 90 + (idx - 8),
                (false, true) => 40 + idx,
                (false, false) => 100 + (idx - 8),
            };
            push_u16(out, u16::from(code));
        }
    }
}

/// Convert 24-bit RGB to nearest xterm 256-colour index (`16..=255`).
pub(crate) fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

    let nearest_cube = |v: u8| -> u8 {
        let mut best = 0u8;
        let mut best_d = u16::MAX;
        for (i, &lvl) in CUBE_LEVELS.iter().enumerate() {
            let d = v.abs_diff(lvl) as u16;
            if d < best_d {
                best_d = d;
                best = i as u8;
            }
        }
        best
    };

    let cr = nearest_cube(r);
    let cg = nearest_cube(g);
    let cb = nearest_cube(b);
    let cube_idx = 16 + 36 * cr + 6 * cg + cb;
    let cube_dist = color_dist_sq(
        r,
        g,
        b,
        CUBE_LEVELS[usize::from(cr)],
        CUBE_LEVELS[usize::from(cg)],
        CUBE_LEVELS[usize::from(cb)],
    );

    // Grayscale ramp: 232..=255 corresponds to 8, 18, ..., 238.
    let avg = ((u16::from(r) + u16::from(g) + u16::from(b)) / 3) as u8;
    let gray_step = if avg < 8 {
        0u8
    } else if avg > 238 {
        23u8
    } else {
        ((u16::from(avg) - 8 + 5) / 10).min(23) as u8
    };
    let gray_val = 8 + gray_step * 10;
    let gray_dist = color_dist_sq(r, g, b, gray_val, gray_val, gray_val);

    if gray_dist < cube_dist {
        232 + gray_step
    } else {
        cube_idx
    }
}

/// Convert 24-bit RGB to nearest standard 16-colour ANSI index (`0..=15`) using the single
/// canonical [`ANSI16_PALETTE`] shared with [`crate::ui::Theme::ansi16`].
pub(crate) fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> u8 {
    let mut best = 0u8;
    let mut best_d = u32::MAX;
    for (i, &(pr, pg, pb)) in ANSI16_PALETTE.iter().enumerate() {
        let d = color_dist_sq(r, g, b, pr, pg, pb);
        if d < best_d {
            best_d = d;
            best = i as u8;
        }
    }
    best
}

#[inline]
fn color_dist_sq(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> u32 {
    let dr = i32::from(r1) - i32::from(r2);
    let dg = i32::from(g1) - i32::from(g2);
    let db = i32::from(b1) - i32::from(b2);
    (dr * dr + dg * dg + db * db) as u32
}

#[cfg(test)]
#[path = "../../../tests/unit/surface/tui/ansi_diff.rs"]
mod tests;
