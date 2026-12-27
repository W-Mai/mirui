//! Authentic `CellGrid` -> `RGBA8888` rasterizer for TUI Gallery preview thumbnails.
//!
//! Renders any TUI demo on a real [`MemoryTuiSurface`] (`100×30` cells) and rasterizes every cell
//! at crisp `6×12` pixel pitch (`600×360` RGBA8888) with exact pixel-connected box-drawing,
//! HalfBlock/Braille subcell graphics, and the bundled `12px` 1-bit pixel monospace font.

use mirui::ecs::MonoClock;
use mirui::gallery::demos::code_editor::mono_pixel_font;
use mirui::prelude::*;
use mirui::render::font::{Font, GlyphKind};
use mirui::surface::{CellGrid, MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder};

pub const TUI_PREVIEW_COLS: u16 = 100;
pub const TUI_PREVIEW_ROWS: u16 = 30;
const CELL_W: usize = 6;
const CELL_H: usize = 12;
pub const TUI_PREVIEW_PX: (u16, u16) = (
    TUI_PREVIEW_COLS * CELL_W as u16,
    TUI_PREVIEW_ROWS * CELL_H as u16,
);

/// Render a registered TUI demo on `MemoryTuiSurface` and rasterize its committed `CellGrid`.
pub fn capture_tui_preview(slug: &str, dark: bool) -> (Vec<u8>, bool) {
    let surface = MemoryTuiSurface::builder(TUI_PREVIEW_COLS, TUI_PREVIEW_ROWS)
        .color(TuiColor::TrueColor)
        .graphics(TuiGraphics::HalfBlock)
        .build();
    let mut app = gallery::demo_app(slug, surface);
    app.add_resource(MonoClock::manual(0));

    let root = gallery::setup_demo(slug, &mut app).expect("registered TUI demo");
    app.set_root(root);

    let follows_host = gallery::appearance_theme_id(app.theme().id().as_str(), false).is_some();
    if let Some(id) = gallery::appearance_theme_id(app.theme().id().as_str(), dark) {
        app.set_theme(id).expect("appearance family is registered");
    }

    app.prepare_text_layout()
        .expect("prepare TUI preview text layout");
    for step in 0..16 {
        if step > 0 {
            app.advance_clock_ns(16_000_000);
        }
        app.try_step().expect("step TUI preview");
    }
    app.render().expect("render TUI preview");

    let font = mono_pixel_font();
    let rgba = rasterize_cell_grid(app.backend.grid(), &font);
    (rgba, follows_host)
}

fn rasterize_cell_grid(grid: CellGrid<'_>, font: &Font) -> Vec<u8> {
    let cols = usize::from(grid.cols());
    let rows = usize::from(grid.rows());
    let width = cols * CELL_W;
    let height = rows * CELL_H;
    let mut buf = vec![0u8; width * height * 4];
    let metrics = font.metrics(CELL_H as u16);
    let baseline = metrics
        .ascender
        .round()
        .to_int()
        .clamp(8, CELL_H as i32 - 2);

    for row in 0..rows {
        for col in 0..cols {
            let Some(cell) = grid.get(col as u16, row as u16) else {
                continue;
            };
            if cell.width() == 0 || cell.symbol().is_empty() {
                continue;
            }
            let span = usize::from(cell.width().max(1)).min(cols - col);
            let x0 = col * CELL_W;
            let y0 = row * CELL_H;
            let cell_px_w = span * CELL_W;
            let style = cell.style();
            let bg = cell.bg();
            let mut fg = cell.fg();
            if style.is_dim() {
                fg = blend_color(bg, fg, 150);
            }

            fill_rect(&mut buf, width, x0, y0, cell_px_w, CELL_H, bg);

            let sym = cell.symbol();
            if let Some(ch) = sym.chars().next()
                && !draw_geometric_glyph(&mut buf, width, x0, y0, ch, fg, bg)
            {
                let cell_box = CellBox {
                    x0,
                    y0,
                    max_w: cell_px_w,
                    baseline,
                };
                draw_font_glyph(&mut buf, width, cell_box, ch, fg, font);
                if style.is_bold() && ch.is_ascii_graphic() {
                    let bold_box = CellBox {
                        x0: x0 + 1,
                        y0,
                        max_w: cell_px_w.saturating_sub(1),
                        baseline,
                    };
                    draw_font_glyph(&mut buf, width, bold_box, ch, fg, font);
                }
            }

            if let Some(underline) = style.underline_spec() {
                let ucol = underline.color.unwrap_or(fg);
                fill_rect(&mut buf, width, x0, y0 + CELL_H - 1, cell_px_w, 1, ucol);
            }
            if style.is_strikethrough() {
                fill_rect(&mut buf, width, x0, y0 + CELL_H / 2, cell_px_w, 1, fg);
            }
        }
    }

    // Ensure alpha channel is fully opaque across the terminal canvas.
    for px in buf.chunks_exact_mut(4) {
        px[3] = 255;
    }
    buf
}

#[derive(Clone, Copy)]
struct CellBox {
    x0: usize,
    y0: usize,
    max_w: usize,
    baseline: i32,
}

fn draw_font_glyph(
    buf: &mut [u8],
    stride_px: usize,
    cell: CellBox,
    ch: char,
    fg: Color,
    font: &Font,
) {
    let CellBox {
        x0,
        y0,
        max_w,
        baseline,
    } = cell;
    if ch == ' ' {
        return;
    }
    let Some(glyph) = font.glyph(ch, CELL_H as u16) else {
        return;
    };
    let GlyphKind::Raster {
        samples,
        stride,
        region,
        representation,
        bearing_x,
        bearing_y,
    } = glyph.kind
    else {
        return;
    };
    if region.width() == 0 || region.height() == 0 {
        return;
    }
    let mirx::font::FontRepresentationKind::Coverage { bits } = representation.kind() else {
        return;
    };
    if !matches!(bits, 1 | 2 | 4 | 8) {
        return;
    }
    let max_val = ((1u16 << bits) - 1) as u8;
    let alpha_scale = 255 / max_val;
    let gx0 = x0 as i32 + bearing_x.round().to_int();
    let gy0 = y0 as i32 + baseline - bearing_y.round().to_int();

    for ry in 0..region.height() {
        let py = gy0 + ry as i32;
        if py < y0 as i32 || py >= (y0 + CELL_H) as i32 {
            continue;
        }
        let row_base = (region.y() + ry) as usize * stride as usize;
        for rx in 0..region.width() {
            let px = gx0 + rx as i32;
            if px < x0 as i32 || px >= (x0 + max_w) as i32 {
                continue;
            }
            let bit = (region.x() + rx) * u32::from(bits);
            let byte_idx = row_base + (bit >> 3) as usize;
            let Some(&byte) = samples.get(byte_idx) else {
                continue;
            };
            let shift = 8 - bits - (bit & 7) as u8;
            let alpha = ((byte >> shift) & max_val) * alpha_scale;
            if alpha > 0 {
                blend_pixel(buf, stride_px, px as usize, py as usize, fg, alpha);
            }
        }
    }
}

fn draw_geometric_glyph(
    buf: &mut [u8],
    stride_px: usize,
    x0: usize,
    y0: usize,
    ch: char,
    fg: Color,
    bg: Color,
) -> bool {
    // 1. Block & HalfBlock elements.
    match ch {
        '▀' => {
            fill_rect(buf, stride_px, x0, y0, CELL_W, CELL_H / 2, fg);
            return true;
        }
        '▄' => {
            fill_rect(buf, stride_px, x0, y0 + CELL_H / 2, CELL_W, CELL_H / 2, fg);
            return true;
        }
        '█' => {
            fill_rect(buf, stride_px, x0, y0, CELL_W, CELL_H, fg);
            return true;
        }
        '▌' => {
            fill_rect(buf, stride_px, x0, y0, CELL_W / 2, CELL_H, fg);
            return true;
        }
        '▐' => {
            fill_rect(buf, stride_px, x0 + CELL_W / 2, y0, CELL_W / 2, CELL_H, fg);
            return true;
        }
        '░' => {
            fill_rect(
                buf,
                stride_px,
                x0,
                y0,
                CELL_W,
                CELL_H,
                blend_color(bg, fg, 64),
            );
            return true;
        }
        '▒' => {
            fill_rect(
                buf,
                stride_px,
                x0,
                y0,
                CELL_W,
                CELL_H,
                blend_color(bg, fg, 128),
            );
            return true;
        }
        '▓' => {
            fill_rect(
                buf,
                stride_px,
                x0,
                y0,
                CELL_W,
                CELL_H,
                blend_color(bg, fg, 192),
            );
            return true;
        }
        '▁'..='▇' => {
            let level = (ch as u32 - '▁' as u32 + 1) as usize;
            let h = ((level * CELL_H) + 4) / 8;
            fill_rect(buf, stride_px, x0, y0 + CELL_H - h, CELL_W, h, fg);
            return true;
        }
        '▔' => {
            fill_rect(buf, stride_px, x0, y0, CELL_W, 2, fg);
            return true;
        }
        _ => {}
    }

    // 2. Unicode Braille (2×4 crisp dots).
    if ('\u{2800}'..='\u{28FF}').contains(&ch) {
        let bits = (ch as u32 - 0x2800) as u8;
        const DOTS: [(u8, usize, usize); 8] = [
            (0x01, 1, 1),
            (0x02, 1, 4),
            (0x04, 1, 7),
            (0x40, 1, 10),
            (0x08, 4, 1),
            (0x10, 4, 4),
            (0x20, 4, 7),
            (0x80, 4, 10),
        ];
        for (mask, dx, dy) in DOTS {
            if (bits & mask) != 0 {
                fill_rect(buf, stride_px, x0 + dx, y0 + dy, 2, 2, fg);
            }
        }
        return true;
    }

    // 3. Box-drawing arms (N, E, S, W) touching exact cell edges.
    if let Some((n, e, s, w, heavy)) = box_drawing_arms(ch) {
        let cx = x0 + 2;
        let cy = y0 + 5;
        let thick = if heavy { 2 } else { 1 };
        if n {
            fill_rect(buf, stride_px, cx, y0, thick, 6 + usize::from(heavy), fg);
        }
        if s {
            fill_rect(buf, stride_px, cx, cy, thick, CELL_H - 5, fg);
        }
        if w {
            fill_rect(buf, stride_px, x0, cy, 3 + usize::from(heavy), thick, fg);
        }
        if e {
            fill_rect(buf, stride_px, cx, cy, CELL_W - 2, thick, fg);
        }
        return true;
    }

    // 4. Common crisp TUI indicator glyphs.
    match ch {
        '●' | '•' => {
            fill_rect(buf, stride_px, x0 + 1, y0 + 4, 4, 4, fg);
            return true;
        }
        '◆' => {
            put_pixel(buf, stride_px, x0 + 2, y0 + 3, fg);
            put_pixel(buf, stride_px, x0 + 3, y0 + 3, fg);
            fill_rect(buf, stride_px, x0 + 1, y0 + 4, 4, 3, fg);
            put_pixel(buf, stride_px, x0 + 2, y0 + 7, fg);
            put_pixel(buf, stride_px, x0 + 3, y0 + 7, fg);
            return true;
        }
        '○' => {
            fill_rect(buf, stride_px, x0 + 1, y0 + 4, 4, 1, fg);
            fill_rect(buf, stride_px, x0 + 1, y0 + 7, 4, 1, fg);
            fill_rect(buf, stride_px, x0 + 1, y0 + 5, 1, 2, fg);
            fill_rect(buf, stride_px, x0 + 4, y0 + 5, 1, 2, fg);
            return true;
        }
        '▸' | '▶' | '›' => {
            fill_rect(buf, stride_px, x0 + 1, y0 + 3, 1, 6, fg);
            fill_rect(buf, stride_px, x0 + 2, y0 + 4, 1, 4, fg);
            fill_rect(buf, stride_px, x0 + 3, y0 + 5, 1, 2, fg);
            return true;
        }
        '▾' | '▼' => {
            fill_rect(buf, stride_px, x0 + 1, y0 + 4, 5, 1, fg);
            fill_rect(buf, stride_px, x0 + 2, y0 + 5, 3, 1, fg);
            fill_rect(buf, stride_px, x0 + 3, y0 + 6, 1, 1, fg);
            return true;
        }
        '▴' | '▲' => {
            fill_rect(buf, stride_px, x0 + 3, y0 + 4, 1, 1, fg);
            fill_rect(buf, stride_px, x0 + 2, y0 + 5, 3, 1, fg);
            fill_rect(buf, stride_px, x0 + 1, y0 + 6, 5, 1, fg);
            return true;
        }
        '✓' => {
            put_pixel(buf, stride_px, x0 + 1, y0 + 6, fg);
            put_pixel(buf, stride_px, x0 + 2, y0 + 7, fg);
            put_pixel(buf, stride_px, x0 + 3, y0 + 6, fg);
            put_pixel(buf, stride_px, x0 + 4, y0 + 5, fg);
            put_pixel(buf, stride_px, x0 + 5, y0 + 4, fg);
            return true;
        }
        '↑' => {
            fill_rect(buf, stride_px, x0 + 2, y0 + 2, 1, 8, fg);
            put_pixel(buf, stride_px, x0 + 1, y0 + 3, fg);
            put_pixel(buf, stride_px, x0 + 3, y0 + 3, fg);
            return true;
        }
        '↓' => {
            fill_rect(buf, stride_px, x0 + 2, y0 + 2, 1, 8, fg);
            put_pixel(buf, stride_px, x0 + 1, y0 + 8, fg);
            put_pixel(buf, stride_px, x0 + 3, y0 + 8, fg);
            return true;
        }
        _ => {}
    }

    false
}

fn box_drawing_arms(ch: char) -> Option<(bool, bool, bool, bool, bool)> {
    Some(match ch {
        '─' | '╌' | '┄' => (false, true, false, true, false),
        '━' | '═' => (false, true, false, true, true),
        '│' | '╎' | '┆' => (true, false, true, false, false),
        '┃' | '║' => (true, false, true, false, true),
        '┌' | '╭' => (false, true, true, false, false),
        '┏' | '╔' => (false, true, true, false, true),
        '┐' | '╮' => (false, false, true, true, false),
        '┓' | '╗' => (false, false, true, true, true),
        '└' | '╰' => (true, true, false, false, false),
        '┗' | '╚' => (true, true, false, false, true),
        '┘' | '╯' => (true, false, false, true, false),
        '┛' | '╝' => (true, false, false, true, true),
        '├' => (true, true, true, false, false),
        '┣' | '╠' => (true, true, true, false, true),
        '┤' => (true, false, true, true, false),
        '┫' | '╣' => (true, false, true, true, true),
        '┬' => (false, true, true, true, false),
        '┳' | '╦' => (false, true, true, true, true),
        '┴' => (true, true, false, true, false),
        '┻' | '╩' => (true, true, false, true, true),
        '┼' => (true, true, true, true, false),
        '╋' | '╬' => (true, true, true, true, true),
        _ => return None,
    })
}

fn fill_rect(
    buf: &mut [u8],
    stride_px: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    color: Color,
) {
    for y in y0..y0 + h {
        let row = y * stride_px;
        for x in x0..x0 + w {
            let idx = (row + x) * 4;
            if idx + 3 < buf.len() {
                buf[idx] = color.r;
                buf[idx + 1] = color.g;
                buf[idx + 2] = color.b;
                buf[idx + 3] = 255;
            }
        }
    }
}

#[inline]
fn put_pixel(buf: &mut [u8], stride_px: usize, x: usize, y: usize, color: Color) {
    let idx = (y * stride_px + x) * 4;
    if idx + 3 < buf.len() {
        buf[idx] = color.r;
        buf[idx + 1] = color.g;
        buf[idx + 2] = color.b;
        buf[idx + 3] = 255;
    }
}

#[inline]
fn blend_pixel(buf: &mut [u8], stride_px: usize, x: usize, y: usize, fg: Color, alpha: u8) {
    let idx = (y * stride_px + x) * 4;
    if idx + 3 >= buf.len() {
        return;
    }
    if alpha == 255 {
        buf[idx] = fg.r;
        buf[idx + 1] = fg.g;
        buf[idx + 2] = fg.b;
        buf[idx + 3] = 255;
        return;
    }
    let a = u16::from(alpha);
    let inv = 255 - a;
    buf[idx] = ((u16::from(fg.r) * a + u16::from(buf[idx]) * inv) / 255) as u8;
    buf[idx + 1] = ((u16::from(fg.g) * a + u16::from(buf[idx + 1]) * inv) / 255) as u8;
    buf[idx + 2] = ((u16::from(fg.b) * a + u16::from(buf[idx + 2]) * inv) / 255) as u8;
    buf[idx + 3] = 255;
}

#[inline]
fn blend_color(bg: Color, fg: Color, alpha: u8) -> Color {
    let a = u16::from(alpha);
    let inv = 255 - a;
    Color::rgb(
        ((u16::from(fg.r) * a + u16::from(bg.r) * inv) / 255) as u8,
        ((u16::from(fg.g) * a + u16::from(bg.g) * inv) / 255) as u8,
        ((u16::from(fg.b) * a + u16::from(bg.b) * inv) / 255) as u8,
    )
}
