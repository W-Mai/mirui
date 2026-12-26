//! Subcell graphics fallbacks (`HalfBlock` `▀` 1×2 TrueColor, `Braille` `⠀`–`⣿` 2×4,
//! `Placeholder`, `Off`) and high-resolution batched rasterization for `Kitty` / `Sixel`
//! inline terminal graphics using retained scratch buffers (0 steady-state allocations).

use alloc::vec::Vec;

use crate::render::backends::sw::{AlphaMode, SwRasterizer, SwScratch};
use crate::render::command::DrawCommand;
use crate::render::paint::Paint;
use crate::render::path::{Path, PathCmd, inward_border_ring_commands};
use crate::render::renderer::{DrawRequest, RenderError, Renderer};
use crate::render::text_style::GlyphStyle;
use crate::render::texture::{ColorFormat, Texture};
use crate::surface::tui::cell_grid::{CellClip, DoubleCellGrid, InlineImageProtocol, blend_over};
use crate::surface::tui::{CellMetrics, TuiFallback, TuiGraphics};
use crate::types::{Color, Fixed, Point, Rect, Transform};

/// Hard cap on retained subcell RGBA scratch buffer (`64 KB` = 16,384 pixels).
pub(crate) const SUBCELL_SCRATCH_CAP_BYTES: usize = 64 * 1024;
const SUBCELL_MAX_PIXELS: usize = SUBCELL_SCRATCH_CAP_BYTES / 4;

/// Maximum pixels per batched high-resolution Kitty canvas image (`576 KB` on `std`, `64 KB` on `no_std`).
#[cfg(feature = "std")]
const KITTY_CANVAS_MAX_PIXELS: usize = 147_456;
#[cfg(not(feature = "std"))]
const KITTY_CANVAS_MAX_PIXELS: usize = SUBCELL_MAX_PIXELS;

/// Maximum pixels per batched high-resolution Sixel canvas image (`128 KB` on `std`, `64 KB` on `no_std`).
#[cfg(feature = "std")]
const SIXEL_CANVAS_MAX_PIXELS: usize = 32_768;
#[cfg(not(feature = "std"))]
const SIXEL_CANVAS_MAX_PIXELS: usize = SUBCELL_MAX_PIXELS;

const KITTY_MAX_PX_PER_COL: usize = 8;
const SIXEL_MAX_PX_PER_COL: usize = 4;

#[derive(Clone, Copy, Debug)]
struct ActiveHiResBatch {
    cell_rect: CellClip,
    dirty_cells: CellClip,
    protocol: InlineImageProtocol,
    px_col: usize,
    px_row: usize,
    buf_w: usize,
    buf_h: usize,
    origin_x: Fixed,
    origin_y: Fixed,
    scale_x: Fixed,
    scale_y: Fixed,
}

#[derive(Clone, Copy, Debug)]
struct PendingPolyline {
    last_end: Point,
    transform: Transform,
    color: Color,
    width: Fixed,
    opa: u8,
    segments: u32,
}

/// Retained scratch workspace owned by [`super::TuiRendererFactory`] (0 steady-state allocs).
pub(crate) struct TuiGraphicsScratch {
    rgba: Vec<u8>,
    hires_rgba: Vec<u8>,
    active_hires: Option<ActiveHiResBatch>,
    pending_polyline: Option<PendingPolyline>,
    polyline_path: Path,
    sw_scratch: SwScratch,
    primitive_path: Path,
    scaled_dash: Vec<Fixed>,
}

impl Default for TuiGraphicsScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl TuiGraphicsScratch {
    pub(crate) fn new() -> Self {
        Self {
            rgba: Vec::new(),
            hires_rgba: Vec::new(),
            active_hires: None,
            pending_polyline: None,
            polyline_path: Path::new(),
            sw_scratch: SwScratch::new(),
            primitive_path: Path::new(),
            scaled_dash: Vec::new(),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn capacity_bytes(&self) -> usize {
        self.rgba.capacity()
    }
}

/// Exact integer square root (`floor(sqrt(n))`), `no_std`-compatible.
#[inline]
fn isqrt_u64(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    let mut x = 1u64 << ((64 - n.leading_zeros()).div_ceil(2));
    loop {
        let next = (x + n / x) >> 1;
        if next >= x {
            return x;
        }
        x = next;
    }
}

/// Exact 128-bit integer square root (`floor(sqrt(n))`), `no_std`-compatible.
#[inline]
fn isqrt_u128(n: u128) -> u64 {
    if n < 2 {
        return n as u64;
    }
    let mut x = 1u128 << ((128 - n.leading_zeros()).div_ceil(2));
    loop {
        let next = (x + n / x) >> 1;
        if next >= x {
            return x as u64;
        }
        x = next;
    }
}

/// Geometric mean of `tf`'s linear column norms (`sqrt(‖col0‖ · ‖col1‖)`) in Q24.8 raw units.
#[inline]
fn transform_scale_raw(tf: &Transform) -> u64 {
    let m00 = u64::from(tf.m00.to_bits().unsigned_abs());
    let m10 = u64::from(tf.m10.to_bits().unsigned_abs());
    let m01 = u64::from(tf.m01.to_bits().unsigned_abs());
    let m11 = u64::from(tf.m11.to_bits().unsigned_abs());
    let sx_raw = isqrt_u64(
        m00.saturating_mul(m00)
            .saturating_add(m10.saturating_mul(m10)),
    );
    let sy_raw = isqrt_u64(
        m01.saturating_mul(m01)
            .saturating_add(m11.saturating_mul(m11)),
    );
    isqrt_u64(sx_raw.saturating_mul(sy_raw))
}

#[inline]
fn subcell_stroke_width_with_scale(width: Fixed, scale_raw: u64) -> Fixed {
    if width <= Fixed::ZERO || scale_raw == 0 {
        return Fixed::ZERO;
    }
    let scaled_raw = ((i64::from(width.to_bits()) * scale_raw as i64) + 128) >> 8;
    // Preserve positive-width hairlines at >= 0.75 subpixels so thin strokes stay visible in
    // Braille (`alpha >= 64` threshold) and HalfBlock without inflating thick strokes.
    Fixed::from_bits(scaled_raw.clamp(192, i64::from(i32::MAX)) as i32)
}

/// Convert a local-space stroke `width` into subcell-buffer pixels using the geometric mean of
/// `tf`'s linear column norms (`sqrt(‖col0‖ · ‖col1‖)`), computed in 64-bit Q24.8 raw units so
/// small viewBox scales (e.g. `0.05..0.2`) never underflow.
#[inline]
fn subcell_stroke_width(width: Fixed, tf: &Transform) -> Fixed {
    if width <= Fixed::ZERO {
        return Fixed::ZERO;
    }
    subcell_stroke_width_with_scale(width, transform_scale_raw(tf))
}

/// Choose the highest exact integer `(px_per_col, px_per_row)` pixel density that preserves
/// `physical_cell_aspect` (`cell_w_px / cell_h_px`) while staying within `max_pixels`.
fn choose_hires_cell_pixels(
    cell_w: usize,
    cell_h: usize,
    physical_cell_aspect: Fixed,
    max_px_per_col: usize,
    max_pixels: usize,
) -> Option<(usize, usize)> {
    if cell_w == 0 || cell_h == 0 {
        return None;
    }
    let aspect_bits = i64::from(physical_cell_aspect.to_bits()).max(16);
    for px_col in (1..=max_px_per_col).rev() {
        let px_row =
            (((px_col as i64 * 256) + (aspect_bits / 2)) / aspect_bits).clamp(1, 64) as usize;
        let buf_w = cell_w.saturating_mul(px_col);
        let buf_h = cell_h.saturating_mul(px_row);
        if buf_w <= usize::from(u16::MAX)
            && buf_h <= usize::from(u16::MAX)
            && buf_w.saturating_mul(buf_h) <= max_pixels
        {
            return Some((px_col, px_row));
        }
    }
    None
}

/// Union two non-empty `CellClip` rectangles (treating an empty `a` as identity).
#[inline]
fn union_cells(a: CellClip, b: CellClip) -> CellClip {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    CellClip {
        x0: a.x0.min(b.x0),
        y0: a.y0.min(b.y0),
        x1: a.x1.max(b.x1),
        y1: a.y1.max(b.y1),
    }
}

/// Rasterize any coalesced polyline currently buffered in `scratch.polyline_path` into the
/// active high-resolution batch. Connected multi-segment polylines stroke with round caps and
/// round joins (eliminating V-notches at bends); isolated single segments keep crisp butt caps.
fn flush_pending_polyline(scratch: &mut TuiGraphicsScratch) -> Result<(), RenderError> {
    let Some(pl) = scratch.pending_polyline.take() else {
        return Ok(());
    };
    let Some(batch) = scratch.active_hires else {
        scratch.polyline_path.cmds.to_mut().clear();
        return Ok(());
    };
    let needed_bytes = batch.buf_w * batch.buf_h * 4;
    let paint = Paint::Color(pl.color);
    let (line_cap, line_join) = if pl.segments > 1 {
        (
            crate::render::raster::LineCap::Round,
            crate::render::raster::LineJoin::Round,
        )
    } else {
        (
            crate::render::raster::LineCap::Butt,
            crate::render::raster::LineJoin::Miter,
        )
    };
    let cmd = DrawCommand::StrokePath {
        path: &scratch.polyline_path,
        transform: pl.transform,
        paint: &paint,
        width: pl.width,
        opa: pl.opa,
        line_cap,
        line_join,
        miter_limit: Fixed::from_int(4),
        dash: &[],
    };
    let res = rasterize_command_into_rgba(
        &mut scratch.hires_rgba[..needed_bytes],
        batch.buf_w as u16,
        batch.buf_h as u16,
        batch.origin_x,
        batch.origin_y,
        batch.scale_x,
        batch.scale_y,
        &mut scratch.sw_scratch,
        &mut scratch.primitive_path,
        &mut scratch.scaled_dash,
        &cmd,
    );
    scratch.polyline_path.cmds.to_mut().clear();
    res
}

/// Flush any open high-resolution `Kitty` / `Sixel` vector canvas batch into `grid`'s inline
/// image queue (cropping in-place strictly to touched cells, with zero extra heap allocations
/// and automatic `HalfBlock` fallback if the frame inline-image budget is exceeded).
pub(crate) fn flush_hires_batch(grid: &mut DoubleCellGrid, scratch: &mut TuiGraphicsScratch) {
    let _ = flush_pending_polyline(scratch);
    let Some(batch) = scratch.active_hires.take() else {
        return;
    };
    let dirty = batch.dirty_cells.intersect(batch.cell_rect);
    if dirty.is_empty() {
        return;
    }
    let dirty_cols = dirty.x1 - dirty.x0;
    let dirty_rows = dirty.y1 - dirty.y0;
    let crop_w = usize::from(dirty_cols) * batch.px_col;
    let crop_h = usize::from(dirty_rows) * batch.px_row;
    let crop_bytes = crop_w * crop_h * 4;
    if crop_bytes == 0 || scratch.hires_rgba.len() < batch.buf_w * batch.buf_h * 4 {
        return;
    }
    if dirty != batch.cell_rect {
        let dx0 = usize::from(dirty.x0 - batch.cell_rect.x0) * batch.px_col;
        let dy0 = usize::from(dirty.y0 - batch.cell_rect.y0) * batch.px_row;
        let row_bytes = crop_w * 4;
        for r in 0..crop_h {
            let src = ((dy0 + r) * batch.buf_w + dx0) * 4;
            let dst = r * row_bytes;
            if dst != src {
                scratch.hires_rgba.copy_within(src..src + row_bytes, dst);
            }
        }
    }
    let rgba = &scratch.hires_rgba[..crop_bytes];
    if !grid.push_inline_image(
        batch.protocol,
        dirty.x0,
        dirty.y0,
        dirty_cols,
        dirty_rows,
        crop_w as u16,
        crop_h as u16,
        rgba,
    ) {
        let skip_matching_bg = batch.protocol == InlineImageProtocol::Sixel;
        downsample_half_block(
            grid,
            dirty,
            batch.cell_rect,
            rgba,
            crop_w,
            crop_h,
            skip_matching_bg,
        );
    }
}

/// Draw a vector/canvas graphics command: batches into a high-resolution square-pixel RGBA canvas
/// for `TuiGraphics::Kitty` / `TuiGraphics::Sixel` (flushed atomically on clip/command change or
/// frame end), and falls back to subcell rasterization for `HalfBlock`, `Braille`, `Placeholder`,
/// and `Off`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_vector_command(
    grid: &mut DoubleCellGrid,
    scratch: &mut TuiGraphicsScratch,
    command: &DrawCommand<'_>,
    logical_bounds: Rect,
    canvas_clip: CellClip,
    clip: CellClip,
    metrics: CellMetrics,
    physical_cell_aspect: Fixed,
    graphics: TuiGraphics,
    fallback: TuiFallback,
    feature: crate::render::renderer::RenderFeature,
) -> Result<(), RenderError> {
    if fallback == TuiFallback::Strict {
        return Err(RenderError::Unsupported(feature));
    }
    let proto = match graphics {
        TuiGraphics::Kitty => Some((
            InlineImageProtocol::Kitty,
            KITTY_MAX_PX_PER_COL,
            KITTY_CANVAS_MAX_PIXELS,
        )),
        TuiGraphics::Sixel => Some((
            InlineImageProtocol::Sixel,
            SIXEL_MAX_PX_PER_COL,
            SIXEL_CANVAS_MAX_PIXELS,
        )),
        _ => None,
    };

    if let Some((protocol, max_px_col, max_pixels)) = proto {
        let grid_clip = clip.intersect(CellClip::full(grid.cols(), grid.rows()));
        let cmd_cells = logical_rect_to_cells(logical_bounds, metrics, grid.cols(), grid.rows())
            .intersect(grid_clip);
        if cmd_cells.is_empty() {
            return Ok(());
        }

        // Reuse the open batch if it shares the exact clip rect & protocol; otherwise flush first.
        let need_open = match scratch.active_hires {
            Some(active) if active.cell_rect == grid_clip && active.protocol == protocol => false,
            Some(_) => {
                flush_hires_batch(grid, scratch);
                true
            }
            None => true,
        };

        if need_open {
            let cell_w = usize::from(grid_clip.x1 - grid_clip.x0);
            let cell_h = usize::from(grid_clip.y1 - grid_clip.y0);
            // Compute pixel density against the widget's logical canvas clip (before
            // `physical_clip` narrowing) so partial redraws keep a uniform DPI across the
            // entire canvas without over-sizing from off-canvas unclipped path bounds.
            let full_canvas = canvas_clip.intersect(CellClip::full(grid.cols(), grid.rows()));
            let density_w = cell_w.max(usize::from(full_canvas.x1 - full_canvas.x0));
            let density_h = cell_h.max(usize::from(full_canvas.y1 - full_canvas.y0));
            if let Some((px_col, px_row)) = choose_hires_cell_pixels(
                density_w,
                density_h,
                physical_cell_aspect,
                max_px_col,
                max_pixels,
            ) {
                let buf_w = cell_w * px_col;
                let buf_h = cell_h * px_row;
                let needed_bytes = buf_w * buf_h * 4;
                if scratch.hires_rgba.len() < needed_bytes {
                    scratch.hires_rgba.resize(needed_bytes, 0);
                }
                let rgba = &mut scratch.hires_rgba[..needed_bytes];
                match protocol {
                    InlineImageProtocol::Kitty => {
                        // Keep empty pixels transparent (`[0, 0, 0, 0]`) so Kitty alpha-blends
                        // straight-alpha strokes directly over the terminal's native cell
                        // background with zero edge seams or color-profile mismatch.
                        rgba.fill(0);
                    }
                    InlineImageProtocol::Sixel => {
                        // Sixel only supports 1-bit transparency (`a < 128`), so pre-seed from
                        // the cell background so anti-aliased edges blend smoothly.
                        let stride = buf_w * 4;
                        for dy in 0..cell_h {
                            let row = grid_clip.y0 + dy as u16;
                            let first_line_off = dy * px_row * stride;
                            for dx in 0..cell_w {
                                let col = grid_clip.x0 + dx as u16;
                                let bg = grid
                                    .cell_back(col, row)
                                    .map_or(Color::rgb(0, 0, 0), |c| c.bg);
                                let px = [bg.r, bg.g, bg.b, 255];
                                let cell_off = first_line_off + dx * px_col * 4;
                                for p in 0..px_col {
                                    rgba[cell_off + p * 4..cell_off + p * 4 + 4]
                                        .copy_from_slice(&px);
                                }
                            }
                            for r in 1..px_row {
                                let dst = (dy * px_row + r) * stride;
                                rgba.copy_within(first_line_off..first_line_off + stride, dst);
                            }
                        }
                    }
                }
                let cw_px = Fixed::from_int(i32::from(metrics.cell_width_px()));
                let ch_px = Fixed::from_int(i32::from(metrics.cell_height_px()));
                let origin_x = Fixed::from_int(i32::from(grid_clip.x0)) * cw_px;
                let origin_y = Fixed::from_int(i32::from(grid_clip.y0)) * ch_px;
                let span_logical_w = (Fixed::from_int(cell_w as i32) * cw_px).max(Fixed::ONE);
                let span_logical_h = (Fixed::from_int(cell_h as i32) * ch_px).max(Fixed::ONE);
                let scale_x = Fixed::from_int(buf_w as i32) / span_logical_w;
                let scale_y = Fixed::from_int(buf_h as i32) / span_logical_h;
                scratch.active_hires = Some(ActiveHiResBatch {
                    cell_rect: grid_clip,
                    dirty_cells: cmd_cells,
                    protocol,
                    px_col,
                    px_row,
                    buf_w,
                    buf_h,
                    origin_x,
                    origin_y,
                    scale_x,
                    scale_y,
                });
            }
        }

        if let Some(batch) = scratch.active_hires.as_mut() {
            batch.dirty_cells = union_cells(batch.dirty_cells, cmd_cells);
            let batch_copy = *batch;

            // Coalesce consecutive connected `DrawCommand::Line` segments into a single smooth
            // polyline (`LineCap::Round` + `LineJoin::Round`) so plotted curves have zero notches.
            if let DrawCommand::Line {
                p1,
                p2,
                transform,
                color,
                width,
                opa,
            } = *command
            {
                if p1 == p2 {
                    return Ok(());
                }
                let can_extend = matches!(
                    scratch.pending_polyline,
                    Some(pl)
                        if pl.last_end == p1
                            && pl.transform == transform
                            && pl.color == color
                            && pl.width == width
                            && pl.opa == opa
                );
                if can_extend {
                    if let Some(pl) = scratch.pending_polyline.as_mut() {
                        scratch
                            .polyline_path
                            .cmds
                            .to_mut()
                            .push(PathCmd::LineTo(p2));
                        pl.last_end = p2;
                        pl.segments = pl.segments.saturating_add(1);
                    }
                    return Ok(());
                }
                flush_pending_polyline(scratch)?;
                let cmds = scratch.polyline_path.cmds.to_mut();
                cmds.clear();
                cmds.push(PathCmd::MoveTo(p1));
                cmds.push(PathCmd::LineTo(p2));
                scratch.pending_polyline = Some(PendingPolyline {
                    last_end: p2,
                    transform,
                    color,
                    width,
                    opa,
                    segments: 1,
                });
                return Ok(());
            }

            flush_pending_polyline(scratch)?;
            let needed_bytes = batch_copy.buf_w * batch_copy.buf_h * 4;
            return rasterize_command_into_rgba(
                &mut scratch.hires_rgba[..needed_bytes],
                batch_copy.buf_w as u16,
                batch_copy.buf_h as u16,
                batch_copy.origin_x,
                batch_copy.origin_y,
                batch_copy.scale_x,
                batch_copy.scale_y,
                &mut scratch.sw_scratch,
                &mut scratch.primitive_path,
                &mut scratch.scaled_dash,
                command,
            );
        }
    }

    flush_hires_batch(grid, scratch);
    draw_graphics_command(
        grid,
        scratch,
        command,
        logical_bounds,
        clip,
        metrics,
        graphics,
        fallback,
        feature,
    )
}

#[allow(clippy::too_many_arguments)]
fn rasterize_command_into_rgba(
    rgba: &mut [u8],
    buf_w: u16,
    buf_h: u16,
    origin_x: Fixed,
    origin_y: Fixed,
    scale_x: Fixed,
    scale_y: Fixed,
    sw_scratch: &mut SwScratch,
    primitive_path: &mut Path,
    scaled_dash: &mut Vec<Fixed>,
    command: &DrawCommand<'_>,
) -> Result<(), RenderError> {
    let target = Texture::new(rgba, buf_w, buf_h, ColorFormat::RGBA8888)?;
    let full_clip = Rect::new(0, 0, i32::from(buf_w), i32::from(buf_h));

    let mut sw = SwRasterizer::AFFINE
        .with_scratch(target, sw_scratch)
        .with_alpha_mode(AlphaMode::Blend);
    let to_local = Transform::translate(-origin_x, -origin_y);
    let to_sub = Transform::scale(scale_x, scale_y);
    let sub_xform = to_sub.compose(&to_local);
    let mapped_tf = |orig: Transform| sub_xform.compose(&orig);
    let mapped_quad = |quad: Option<[crate::types::Point; 4]>| {
        quad.map(|q| {
            [
                sub_xform.apply_point(q[0]),
                sub_xform.apply_point(q[1]),
                sub_xform.apply_point(q[2]),
                sub_xform.apply_point(q[3]),
            ]
        })
    };
    let solid_paint;
    let mapped_cmd = match *command {
        DrawCommand::Fill {
            area,
            transform,
            quad,
            color,
            radius,
            opa,
        } => {
            let tf = mapped_tf(transform);
            let mq = mapped_quad(quad);
            // Axis-aligned unrounded rects map directly without `SwRasterizer`'s `tf.inverse()`,
            // avoiding Q24.8 determinant underflow on small viewBox scales (e.g. HalfBlock bars).
            let quad_is_axis_aligned = mq.is_none_or(|q| {
                q[0].y == q[1].y && q[1].x == q[2].x && q[2].y == q[3].y && q[3].x == q[0].x
            });
            if radius == Fixed::ZERO
                && quad_is_axis_aligned
                && tf.m01 == Fixed::ZERO
                && tf.m10 == Fixed::ZERO
            {
                let mapped_area = if let Some(q) = mq {
                    let min_x = q[0].x.min(q[1].x).min(q[2].x).min(q[3].x);
                    let min_y = q[0].y.min(q[1].y).min(q[2].y).min(q[3].y);
                    let max_x = q[0].x.max(q[1].x).max(q[2].x).max(q[3].x);
                    let max_y = q[0].y.max(q[1].y).max(q[2].y).max(q[3].y);
                    Rect {
                        x: min_x,
                        y: min_y,
                        w: max_x - min_x,
                        h: max_y - min_y,
                    }
                } else {
                    tf.apply_rect_bbox(area)
                };
                DrawCommand::Fill {
                    area: mapped_area,
                    transform: Transform::IDENTITY,
                    quad: None,
                    color,
                    radius: Fixed::ZERO,
                    opa,
                }
            } else {
                DrawCommand::Fill {
                    area,
                    transform: tf,
                    quad: mq,
                    color,
                    radius,
                    opa,
                }
            }
        }
        DrawCommand::Border {
            area,
            transform,
            quad,
            color,
            width,
            radius,
            opa,
        } => {
            let tf = mapped_tf(transform);
            if width <= Fixed::ZERO || opa == 0 || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO {
                DrawCommand::Fill {
                    area: Rect::ZERO,
                    transform: Transform::IDENTITY,
                    quad: None,
                    color,
                    radius: Fixed::ZERO,
                    opa: 0,
                }
            } else {
                let scale_raw = transform_scale_raw(&tf);
                let sub_w = subcell_stroke_width_with_scale(width, scale_raw);
                let eff_scale = scale_raw.max(1);
                let min_local_w = Fixed::from_bits(
                    ((i64::from(sub_w.to_bits()) << 8) / eff_scale as i64)
                        .clamp(0, i64::from(i32::MAX)) as i32,
                );
                let eff_w = width.max(min_local_w);
                if eff_w * Fixed::from_int(2) >= area.w.min(area.h) {
                    DrawCommand::Fill {
                        area,
                        transform: tf,
                        quad: mapped_quad(quad),
                        color,
                        radius,
                        opa,
                    }
                } else if let Some(ring) = inward_border_ring_commands(area, eff_w, radius) {
                    let cmds = primitive_path.cmds.to_mut();
                    cmds.clear();
                    cmds.extend_from_slice(ring.commands());
                    solid_paint = Paint::Color(color);
                    DrawCommand::FillPath {
                        path: primitive_path,
                        transform: tf,
                        paint: &solid_paint,
                        opa,
                        fill_rule: crate::render::raster::FillRule::EvenOdd,
                    }
                } else {
                    DrawCommand::Fill {
                        area: Rect::ZERO,
                        transform: Transform::IDENTITY,
                        quad: None,
                        color,
                        radius: Fixed::ZERO,
                        opa: 0,
                    }
                }
            }
        }
        DrawCommand::Line {
            p1,
            p2,
            transform,
            color,
            width,
            opa,
        } => {
            let tf = mapped_tf(transform);
            DrawCommand::Line {
                p1,
                p2,
                transform: tf,
                color,
                width: subcell_stroke_width(width, &tf),
                opa,
            }
        }
        DrawCommand::Arc {
            center,
            transform,
            radius,
            start_angle,
            end_angle,
            color,
            width,
            opa,
        } => {
            let tf = mapped_tf(transform);
            primitive_path.set_arc(center, radius, start_angle, end_angle);
            solid_paint = Paint::Color(color);
            DrawCommand::StrokePath {
                path: primitive_path,
                transform: tf,
                paint: &solid_paint,
                width: subcell_stroke_width(width, &tf),
                opa,
                line_cap: crate::render::raster::LineCap::Butt,
                line_join: crate::render::raster::LineJoin::Miter,
                miter_limit: Fixed::from_int(4),
                dash: &[],
            }
        }
        DrawCommand::Blit {
            pos,
            size,
            transform,
            quad,
            texture,
            src_rect,
            opa,
            radius,
            composite,
        } => {
            let tf = mapped_tf(transform);
            let mq = mapped_quad(quad);
            if mq.is_none()
                && tf.m01 == Fixed::ZERO
                && tf.m10 == Fixed::ZERO
                && tf.m00 > Fixed::ZERO
                && tf.m11 > Fixed::ZERO
            {
                let mapped_rect = tf.apply_rect_bbox(Rect {
                    x: pos.x,
                    y: pos.y,
                    w: size.x,
                    h: size.y,
                });
                let scale_raw = transform_scale_raw(&tf);
                let scaled_radius = if radius > Fixed::ZERO && scale_raw > 0 {
                    let raw = ((i64::from(radius.to_bits()) * scale_raw as i64) + 128) >> 8;
                    Fixed::from_bits(raw.clamp(0, i64::from(i32::MAX)) as i32)
                } else {
                    Fixed::ZERO
                };
                DrawCommand::Blit {
                    pos: Point::new(mapped_rect.x, mapped_rect.y),
                    size: Point::new(mapped_rect.w, mapped_rect.h),
                    transform: Transform::IDENTITY,
                    quad: None,
                    texture,
                    src_rect,
                    opa,
                    radius: scaled_radius,
                    composite,
                }
            } else {
                // Fold non-axis-aligned / flipped transforms into `quad` so `SwRenderer` routes
                // through `dispatch_blit_quad` (supporting `radius > 0`, all `CompositeMode`s,
                // negative scales, rotation/shear, and `Fixed64` homography without Q24.8
                // determinant underflow or `draw_transformed` `unimplemented!()` panics).
                let folded_quad = mq.unwrap_or_else(|| {
                    tf.apply_rect(Rect {
                        x: pos.x,
                        y: pos.y,
                        w: size.x,
                        h: size.y,
                    })
                });
                DrawCommand::Blit {
                    pos,
                    size,
                    transform: Transform::IDENTITY,
                    quad: Some(folded_quad),
                    texture,
                    src_rect,
                    opa,
                    radius,
                    composite,
                }
            }
        }
        DrawCommand::FillPath {
            path,
            transform,
            paint,
            opa,
            fill_rule,
        } => DrawCommand::FillPath {
            path,
            transform: mapped_tf(transform),
            paint,
            opa,
            fill_rule,
        },
        DrawCommand::StrokePath {
            path,
            transform,
            paint,
            width,
            opa,
            line_cap,
            line_join,
            miter_limit,
            dash,
        } => {
            let tf = mapped_tf(transform);
            let scale_raw = transform_scale_raw(&tf);
            let mapped_dash: &[Fixed] = if dash.is_empty() || scale_raw == 0 {
                &[]
            } else {
                scaled_dash.clear();
                scaled_dash.reserve(dash.len());
                let mut min_scaled = i64::MAX;
                let mut min_orig = i64::MAX;
                for &seg in dash {
                    if seg > Fixed::ZERO {
                        let sb = i64::from(seg.to_bits());
                        min_orig = min_orig.min(sb);
                        let raw = ((sb * scale_raw as i64) + 128) >> 8;
                        min_scaled = min_scaled.min(raw);
                    }
                }
                if min_orig == i64::MAX {
                    &[]
                } else if min_scaled >= 192 {
                    for &seg in dash {
                        let raw = if seg > Fixed::ZERO {
                            ((i64::from(seg.to_bits()) * scale_raw as i64) + 128) >> 8
                        } else {
                            0
                        };
                        scaled_dash
                            .push(Fixed::from_bits(raw.clamp(0, i64::from(i32::MAX)) as i32));
                    }
                    scaled_dash.as_slice()
                } else {
                    // Uniformly lift positive entries so the shortest segment reaches 0.75
                    // subpixels without distorting dash:gap duty ratios.
                    for &seg in dash {
                        let raw = if seg > Fixed::ZERO {
                            let sb = i64::from(seg.to_bits());
                            (sb.saturating_mul(192).saturating_add(min_orig / 2)) / min_orig
                        } else {
                            0
                        };
                        scaled_dash
                            .push(Fixed::from_bits(raw.clamp(0, i64::from(i32::MAX)) as i32));
                    }
                    scaled_dash.as_slice()
                }
            };
            DrawCommand::StrokePath {
                path,
                transform: tf,
                paint,
                width: subcell_stroke_width_with_scale(width, scale_raw),
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash: mapped_dash,
            }
        }
        other => other,
    };
    let req = DrawRequest::new(&mapped_cmd, full_clip);
    // Best-effort rasterization: ignore unsupported sub-details quietly.
    let _ = sw.draw_request(&req);
    Ok(())
}

/// Draw a vector/raster command (`Blit`, `Line`, `Arc`, `FillPath`, `StrokePath`)
/// into `grid` using the configured subcell [`TuiGraphics`] & [`TuiFallback`] policy.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_graphics_command(
    grid: &mut DoubleCellGrid,
    scratch: &mut TuiGraphicsScratch,
    command: &DrawCommand<'_>,
    logical_bounds: Rect,
    clip: CellClip,
    metrics: CellMetrics,
    graphics: TuiGraphics,
    fallback: TuiFallback,
    feature: crate::render::renderer::RenderFeature,
) -> Result<(), RenderError> {
    if fallback == TuiFallback::Strict {
        return Err(RenderError::Unsupported(feature));
    }
    if graphics == TuiGraphics::Off {
        return Ok(());
    }

    let cell_rect =
        logical_rect_to_cells(logical_bounds, metrics, grid.cols(), grid.rows()).intersect(clip);
    if cell_rect.is_empty() {
        return Ok(());
    }

    if graphics == TuiGraphics::Placeholder {
        draw_placeholder(grid, cell_rect, clip);
        return Ok(());
    }

    let (sub_x, sub_y): (usize, usize) = match graphics {
        TuiGraphics::HalfBlock | TuiGraphics::Kitty | TuiGraphics::Sixel => (1, 2),
        TuiGraphics::Braille => (2, 4),
        TuiGraphics::Placeholder | TuiGraphics::Off => unreachable!(),
    };

    let cell_w = usize::from(cell_rect.x1 - cell_rect.x0);
    let cell_h = usize::from(cell_rect.y1 - cell_rect.y0);
    let ideal_w = cell_w.saturating_mul(sub_x);
    let ideal_h = cell_h.saturating_mul(sub_y);
    if ideal_w == 0 || ideal_h == 0 {
        return Ok(());
    }

    // Clamp subpixel dimensions to stay strictly within `SUBCELL_SCRATCH_CAP_BYTES` (64 KB).
    let (buf_w, buf_h) = fit_within_pixel_budget(ideal_w, ideal_h, SUBCELL_MAX_PIXELS);
    let needed_bytes = buf_w * buf_h * 4;
    if scratch.rgba.len() < needed_bytes {
        scratch.rgba.resize(needed_bytes, 0);
    }
    scratch.rgba[..needed_bytes].fill(0);

    // Compute logical origin of `cell_rect` and scale from logical coords to subcell pixels.
    let cw_px = Fixed::from_int(i32::from(metrics.cell_width_px()));
    let ch_px = Fixed::from_int(i32::from(metrics.cell_height_px()));
    let origin_x = Fixed::from_int(i32::from(cell_rect.x0)) * cw_px;
    let origin_y = Fixed::from_int(i32::from(cell_rect.y0)) * ch_px;
    let span_logical_w = (Fixed::from_int(cell_w as i32) * cw_px).max(Fixed::ONE);
    let span_logical_h = (Fixed::from_int(cell_h as i32) * ch_px).max(Fixed::ONE);
    let scale_x = Fixed::from_int(buf_w as i32) / span_logical_w;
    let scale_y = Fixed::from_int(buf_h as i32) / span_logical_h;

    rasterize_command_into_rgba(
        &mut scratch.rgba[..needed_bytes],
        buf_w as u16,
        buf_h as u16,
        origin_x,
        origin_y,
        scale_x,
        scale_y,
        &mut scratch.sw_scratch,
        &mut scratch.primitive_path,
        &mut scratch.scaled_dash,
        command,
    )?;

    // Downsample the scratch RGBA buffer onto the terminal cell grid.
    let rgba = &scratch.rgba[..needed_bytes];
    match graphics {
        TuiGraphics::HalfBlock | TuiGraphics::Kitty | TuiGraphics::Sixel => {
            downsample_half_block(grid, cell_rect, clip, rgba, buf_w, buf_h, false);
        }
        TuiGraphics::Braille => {
            downsample_braille(grid, cell_rect, clip, rgba, buf_w, buf_h);
        }
        TuiGraphics::Placeholder | TuiGraphics::Off => {}
    }
    Ok(())
}

#[inline]
fn sample_rgba(rgba: &[u8], w: usize, h: usize, x: usize, y: usize) -> Color {
    let sx = x.min(w.saturating_sub(1));
    let sy = y.min(h.saturating_sub(1));
    let off = (sy * w + sx) * 4;
    Color::rgba(rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3])
}

#[inline]
fn color_l1_dist(a: Color, b: Color) -> u16 {
    u16::from(a.r.abs_diff(b.r)) + u16::from(a.g.abs_diff(b.g)) + u16::from(a.b.abs_diff(b.b))
}

#[inline]
fn sample_box_rgba(
    rgba: &[u8],
    w: usize,
    h: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> Color {
    let sx0 = x0.min(w.saturating_sub(1));
    let sx1 = x1.max(sx0 + 1).min(w);
    let sy0 = y0.min(h.saturating_sub(1));
    let sy1 = y1.max(sy0 + 1).min(h);
    if sx1 - sx0 == 1 && sy1 - sy0 == 1 {
        return sample_rgba(rgba, w, h, sx0, sy0);
    }
    let count_usize = (sx1 - sx0) * (sy1 - sy0);
    if count_usize <= 65_535 {
        let mut sum_a: u32 = 0;
        let mut sum_r: u32 = 0;
        let mut sum_g: u32 = 0;
        let mut sum_b: u32 = 0;
        let count = count_usize as u32;
        for sy in sy0..sy1 {
            let row_off = sy * w * 4;
            for sx in sx0..sx1 {
                let off = row_off + sx * 4;
                let a = u32::from(rgba[off + 3]);
                sum_a += a;
                sum_r += u32::from(rgba[off]) * a;
                sum_g += u32::from(rgba[off + 1]) * a;
                sum_b += u32::from(rgba[off + 2]) * a;
            }
        }
        if sum_a == 0 {
            return Color::rgba(0, 0, 0, 0);
        }
        let a = ((sum_a + count / 2) / count).min(255) as u8;
        let r = ((sum_r + sum_a / 2) / sum_a).min(255) as u8;
        let g = ((sum_g + sum_a / 2) / sum_a).min(255) as u8;
        let b = ((sum_b + sum_a / 2) / sum_a).min(255) as u8;
        return Color::rgba(r, g, b, a);
    }
    let mut sum_a: u64 = 0;
    let mut sum_r: u64 = 0;
    let mut sum_g: u64 = 0;
    let mut sum_b: u64 = 0;
    let count = count_usize as u64;
    for sy in sy0..sy1 {
        let row_off = sy * w * 4;
        for sx in sx0..sx1 {
            let off = row_off + sx * 4;
            let a = u64::from(rgba[off + 3]);
            sum_a += a;
            sum_r += u64::from(rgba[off]) * a;
            sum_g += u64::from(rgba[off + 1]) * a;
            sum_b += u64::from(rgba[off + 2]) * a;
        }
    }
    if sum_a == 0 {
        return Color::rgba(0, 0, 0, 0);
    }
    let a = ((sum_a + count / 2) / count).min(255) as u8;
    let r = ((sum_r + sum_a / 2) / sum_a).min(255) as u8;
    let g = ((sum_g + sum_a / 2) / sum_a).min(255) as u8;
    let b = ((sum_b + sum_a / 2) / sum_a).min(255) as u8;
    Color::rgba(r, g, b, a)
}

fn downsample_half_block(
    grid: &mut DoubleCellGrid,
    rect: CellClip,
    clip: CellClip,
    rgba: &[u8],
    buf_w: usize,
    buf_h: usize,
    skip_matching_bg: bool,
) {
    let cell_w = usize::from(rect.x1 - rect.x0);
    let cell_h = usize::from(rect.y1 - rect.y0);
    let area_sample = buf_w > cell_w || buf_h > cell_h * 2;
    let has_inline_images = !skip_matching_bg && !grid.back_images.is_empty();
    for dy in 0..cell_h {
        let row = rect.y0 + dy as u16;
        let sy_top0 = (dy * 2) * buf_h / (cell_h * 2);
        let sy_top1 = (dy * 2 + 1) * buf_h / (cell_h * 2);
        let sy_bot0 = sy_top1;
        let sy_bot1 = (dy * 2 + 2) * buf_h / (cell_h * 2);
        let mut opaque_run_start: Option<u16> = None;
        for dx in 0..cell_w {
            let col = rect.x0 + dx as u16;
            let sx0 = dx * buf_w / cell_w;
            let sx1 = (dx + 1) * buf_w / cell_w;
            let (top, bot) = if area_sample {
                (
                    sample_box_rgba(rgba, buf_w, buf_h, sx0, sx1, sy_top0, sy_top1),
                    sample_box_rgba(rgba, buf_w, buf_h, sx0, sx1, sy_bot0, sy_bot1),
                )
            } else {
                (
                    sample_rgba(rgba, buf_w, buf_h, sx0, sy_top0),
                    sample_rgba(rgba, buf_w, buf_h, sx0, sy_bot0),
                )
            };
            if top.a == 0 && bot.a == 0 {
                if let Some(x0) = opaque_run_start.take() {
                    grid.punch_inline_images(CellClip {
                        x0,
                        y0: row,
                        x1: col,
                        y1: row.saturating_add(1),
                    });
                }
                continue;
            }
            let (existing_top, existing_bot, existing_bg) = match grid.cell_back(col, row) {
                Some(c) if grid.symbol_back(col, row) == Some("▀") => (c.fg, c.bg, c.bg),
                Some(c) if grid.symbol_back(col, row) == Some("▄") => (c.bg, c.fg, c.bg),
                Some(c) => (c.bg, c.bg, c.bg),
                None => (
                    Color::rgb(0, 0, 0),
                    Color::rgb(0, 0, 0),
                    Color::rgb(0, 0, 0),
                ),
            };
            let (top_c, bot_c) = if skip_matching_bg {
                let bg_opaque = Color::rgba(existing_bg.r, existing_bg.g, existing_bg.b, 255);
                let top_touched = top.a > 0 && top != bg_opaque;
                let bot_touched = bot.a > 0 && bot != bg_opaque;
                if !top_touched && !bot_touched {
                    continue;
                }
                (
                    if top_touched {
                        blend_over(existing_top, top, 255)
                    } else {
                        existing_top
                    },
                    if bot_touched {
                        blend_over(existing_bot, bot, 255)
                    } else {
                        existing_bot
                    },
                )
            } else {
                (
                    blend_over(existing_top, top, 255),
                    blend_over(existing_bot, bot, 255),
                )
            };
            // Batch contiguous opaque horizontal runs so punching underlying Kitty/Sixel
            // inline images runs once per span rather than per cell.
            if has_inline_images && top.a == 255 && bot.a == 255 {
                if opaque_run_start.is_none() {
                    opaque_run_start = Some(col);
                }
            } else if let Some(x0) = opaque_run_start.take() {
                grid.punch_inline_images(CellClip {
                    x0,
                    y0: row,
                    x1: col,
                    y1: row.saturating_add(1),
                });
            }
            if top_c == bot_c {
                grid.write_symbol(col, row, clip, ' ', top_c, Some(top_c), GlyphStyle::PLAIN);
            } else if color_l1_dist(top_c, existing_bg) < color_l1_dist(bot_c, existing_bg) {
                // Keep the ambient/closer-to-background half in `bg` and paint the brighter lower
                // half via `▄` in `fg`, preventing bright `bg` bleed-through above font-rendered
                // `▀` glyphs on terminals such as macOS Terminal.app.
                grid.write_symbol(col, row, clip, '▄', bot_c, Some(top_c), GlyphStyle::PLAIN);
            } else {
                // Upper half-block `▀`: foreground = top subpixel, background = bottom subpixel.
                grid.write_symbol(col, row, clip, '▀', top_c, Some(bot_c), GlyphStyle::PLAIN);
            }
        }
        if let Some(x0) = opaque_run_start.take() {
            grid.punch_inline_images(CellClip {
                x0,
                y0: row,
                x1: rect.x1,
                y1: row.saturating_add(1),
            });
        }
    }
}

/// Braille dot bit mapping for `(sub_col: 0..2, sub_row: 0..4)`:
/// col 0: rows 0,1,2,3 -> bits 0,1,2,6 (`0x01, 0x02, 0x04, 0x40`)
/// col 1: rows 0,1,2,3 -> bits 3,4,5,7 (`0x08, 0x10, 0x20, 0x80`)
const BRAILLE_BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

fn downsample_braille(
    grid: &mut DoubleCellGrid,
    rect: CellClip,
    clip: CellClip,
    rgba: &[u8],
    buf_w: usize,
    buf_h: usize,
) {
    let cell_w = usize::from(rect.x1 - rect.x0);
    let cell_h = usize::from(rect.y1 - rect.y0);
    for dy in 0..cell_h {
        let row = rect.y0 + dy as u16;
        for dx in 0..cell_w {
            let col = rect.x0 + dx as u16;
            let mut mask = 0u8;
            let mut sum_r = 0u32;
            let mut sum_g = 0u32;
            let mut sum_b = 0u32;
            let mut count = 0u32;
            for (ry, bits_row) in BRAILLE_BITS.iter().enumerate() {
                let sy = (dy * 4 + ry) * buf_h / (cell_h * 4);
                for (rx, &bit) in bits_row.iter().enumerate() {
                    let sx = (dx * 2 + rx) * buf_w / (cell_w * 2);
                    let px = sample_rgba(rgba, buf_w, buf_h, sx, sy);
                    if px.a >= 64 {
                        mask |= bit;
                        sum_r += u32::from(px.r);
                        sum_g += u32::from(px.g);
                        sum_b += u32::from(px.b);
                        count += 1;
                    }
                }
            }
            if mask == 0 {
                continue;
            }
            let new_r = sum_r / count;
            let new_g = sum_g / count;
            let new_b = sum_b / count;
            let existing = grid.cell_back(col, row).and_then(|c| {
                let sym = grid.symbol_back(col, row)?;
                let mut chars = sym.chars();
                let ch = chars.next()?;
                if chars.next().is_none() && ('\u{2800}'..='\u{28FF}').contains(&ch) {
                    Some(((ch as u32 - 0x2800) as u8, c.fg))
                } else {
                    None
                }
            });
            let (final_mask, fg) = if let Some((existing_mask, existing_fg)) = existing {
                let kept_dots = (existing_mask & !mask).count_ones();
                let new_dots = mask.count_ones();
                let total = kept_dots + new_dots;
                let blended = if total > 0 && kept_dots > 0 {
                    Color::rgb(
                        ((u32::from(existing_fg.r) * kept_dots + new_r * new_dots) / total) as u8,
                        ((u32::from(existing_fg.g) * kept_dots + new_g * new_dots) / total) as u8,
                        ((u32::from(existing_fg.b) * kept_dots + new_b * new_dots) / total) as u8,
                    )
                } else {
                    Color::rgb(new_r as u8, new_g as u8, new_b as u8)
                };
                (existing_mask | mask, blended)
            } else {
                (mask, Color::rgb(new_r as u8, new_g as u8, new_b as u8))
            };
            let ch = char::from_u32(0x2800 + u32::from(final_mask)).unwrap_or('⣿');
            grid.write_symbol(col, row, clip, ch, fg, None, GlyphStyle::PLAIN);
        }
    }
}

fn draw_placeholder(grid: &mut DoubleCellGrid, rect: CellClip, clip: CellClip) {
    let fg = Color::rgb(160, 160, 160);
    super::border::draw_box_border(grid, rect, clip, fg, 255, Fixed::ONE, Fixed::ZERO, false);
    let inner_w = rect.x1.saturating_sub(rect.x0).saturating_sub(2);
    let inner_h = rect.y1.saturating_sub(rect.y0).saturating_sub(2);
    if inner_w >= 3 && inner_h >= 1 {
        let label = "IMG";
        let start_col = rect.x0 + 1 + (inner_w - 3) / 2;
        let mid_row = rect.y0 + 1 + inner_h / 2;
        for (i, ch) in label.chars().enumerate() {
            grid.write_symbol(
                start_col + i as u16,
                mid_row,
                clip,
                ch,
                fg,
                None,
                GlyphStyle::DIM,
            );
        }
    }
}

fn fit_within_pixel_budget(w: usize, h: usize, max_pixels: usize) -> (usize, usize) {
    let max_dim = usize::from(u16::MAX).min(max_pixels.max(1));
    let w64 = (w as u64).max(1);
    let h64 = (h as u64).max(1);
    let max_p = (max_pixels as u64).max(1);
    if w64 <= max_dim as u64 && h64 <= max_dim as u64 && w64.saturating_mul(h64) <= max_p {
        return (w64 as usize, h64 as usize);
    }
    let nw_cap = (max_dim as u64).min(w64);
    let nh_cap = (max_dim as u64).min(h64);
    let mut nw = (isqrt_u128((u128::from(max_p) * u128::from(w64)) / u128::from(h64))
        .clamp(1, nw_cap) as usize)
        .min(max_pixels.max(1));
    let mut nh = (isqrt_u128((u128::from(max_p) * u128::from(h64)) / u128::from(w64))
        .clamp(1, nh_cap) as usize)
        .min(max_pixels.max(1));
    if nw.saturating_mul(nh) > max_pixels {
        if nw >= nh {
            nw = (max_pixels / nh.max(1)).max(1);
        } else {
            nh = (max_pixels / nw.max(1)).max(1);
        }
    }
    (nw.min(max_dim), nh.min(max_dim))
}

pub(crate) fn logical_rect_to_cells(
    rect: Rect,
    metrics: CellMetrics,
    cols: u16,
    rows: u16,
) -> CellClip {
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO || cols == 0 || rows == 0 {
        return CellClip {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0,
        };
    }
    let cw = Fixed::from_int(i32::from(metrics.cell_width_px()));
    let ch = Fixed::from_int(i32::from(metrics.cell_height_px()));
    let x0 = (rect.x / cw).floor().to_int().clamp(0, i32::from(cols)) as u16;
    let y0 = (rect.y / ch).floor().to_int().clamp(0, i32::from(rows)) as u16;
    let x1 = ((rect.x + rect.w) / cw)
        .ceil()
        .to_int()
        .clamp(i32::from(x0), i32::from(cols)) as u16;
    let y1 = ((rect.y + rect.h) / ch)
        .ceil()
        .to_int()
        .clamp(i32::from(y0), i32::from(rows)) as u16;
    CellClip { x0, y0, x1, y1 }
}
