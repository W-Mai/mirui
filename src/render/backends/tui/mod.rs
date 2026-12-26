//! Cell-grid TUI renderer backend (`TuiRendererFactory` + `TuiRenderer`).
//!
//! Translates standard `mirui` [`DrawCommand`] streams into terminal cells on any
//! [`TuiSurfaceAccess`] surface (`MemoryTuiSurface` or `CrosstermSurface`), with
//! auto-installed [`TerminalFontProvider`] via [`RendererFactory::default_fonts`].

mod blit;
mod border;
mod canvas_impl;
mod graphics;
pub mod image_proto;
mod label;
mod rect;

use alloc::vec::Vec;

use crate::render::PreparedDraw;
use crate::render::command::DrawCommand;
use crate::render::factory::{
    ActiveFlush, FramePaintContext, FullFrameFactory, PresentError, PresentTimings,
    RendererFactory, present_full_frame, snapshot_full_frame,
};
use crate::render::font::FontManager;
use crate::render::font::terminal::TerminalFontProvider;
use crate::render::path::{Path, PathCmd};
use crate::render::renderer::{
    DrawRequest, RenderError, RenderFeature, RenderRoute, Renderer, constrain_physical_clip,
};
use crate::surface::tui::cell_grid::CellClip;
use crate::surface::tui::{CellMetrics, TuiFallback, TuiOptions, TuiSurfaceAccess};
use crate::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Viewport};

use self::graphics::{
    TuiGraphicsScratch, draw_vector_command, flush_hires_batch, logical_rect_to_cells,
};

/// Retained renderer factory for any TUI surface (`MemoryTuiSurface`, `CrosstermSurface`).
///
/// Retains subcell graphics scratch (`<= 64 KB`) and clip stack across frames for
/// 0 steady-state allocations, and supplies a matching [`TerminalFontProvider`] via
/// [`RendererFactory::default_fonts`].
pub struct TuiRendererFactory {
    options: TuiOptions,
    scratch: TuiGraphicsScratch,
    clip_stack: Vec<CellClip>,
}

impl TuiRendererFactory {
    /// Construct a TUI renderer factory matching the surface's [`TuiOptions`].
    #[must_use]
    pub fn new(options: TuiOptions) -> Self {
        Self {
            options,
            scratch: TuiGraphicsScratch::new(),
            clip_stack: Vec::with_capacity(8),
        }
    }

    #[inline]
    pub const fn options(&self) -> TuiOptions {
        self.options
    }
}

impl Default for TuiRendererFactory {
    fn default() -> Self {
        Self::new(TuiOptions::new())
    }
}

impl<B: TuiSurfaceAccess> FullFrameFactory<B> for TuiRendererFactory {
    type Renderer<'a>
        = TuiRenderer<'a, B>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, _transform: &Viewport) -> Self::Renderer<'a> {
        self.options = backend.tui_options();
        self.clip_stack.clear();
        TuiRenderer {
            backend,
            options: self.options,
            scratch: &mut self.scratch,
            clip_stack: &mut self.clip_stack,
        }
    }
}

impl<B: TuiSurfaceAccess> RendererFactory<B> for TuiRendererFactory {
    fn supports_projective(&self) -> Option<bool> {
        Some(false)
    }

    fn default_fonts(&self) -> Option<FontManager> {
        Some(TerminalFontProvider::default_font_manager(
            self.options.metrics,
            self.options.ambiguous_width,
        ))
    }

    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &crate::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut FramePaintContext<'_>,
        readback: impl FnOnce(&mut dyn Renderer, &Viewport) -> Result<R, RenderError>,
    ) -> Result<(PresentTimings, Result<R, RenderError>), PresentError> {
        snapshot_full_frame(self, flush, viewport, plan, area, clock_ns, paint, readback)
    }
}

/// Frame-scoped cell-grid renderer borrowing a [`TuiSurfaceAccess`] surface and retained scratch.
pub struct TuiRenderer<'a, B: TuiSurfaceAccess> {
    pub(super) backend: &'a mut B,
    pub(super) options: TuiOptions,
    scratch: &'a mut TuiGraphicsScratch,
    pub(super) clip_stack: &'a mut Vec<CellClip>,
}

impl<B: TuiSurfaceAccess> TuiRenderer<'_, B> {
    #[inline]
    pub(super) fn active_clip(
        &self,
        logical_clip: Rect,
        physical_clip: Option<PhysicalRect>,
    ) -> CellClip {
        let grid = self.backend_cols_rows();
        let effective = constrain_physical_clip(logical_clip, physical_clip);
        let mut cell_clip = logical_rect_to_cells(effective, self.options.metrics, grid.0, grid.1);
        if let Some(&top) = self.clip_stack.last() {
            cell_clip = cell_clip.intersect(top);
        }
        cell_clip
    }

    #[inline]
    pub(super) fn backend_cols_rows(&self) -> (u16, u16) {
        let info = self.backend.display_info();
        let cw = self.options.metrics.cell_width_px().max(1);
        let ch = self.options.metrics.cell_height_px().max(1);
        ((info.width / cw).max(1), (info.height / ch).max(1))
    }

    #[inline]
    pub(super) fn physical_cell_aspect(&self) -> Fixed {
        let logical_aspect = self.backend.display_info().effective_pixel_aspect();
        let cw = i64::from(self.options.metrics.cell_width_px());
        let ch = i64::from(self.options.metrics.cell_height_px());
        if cw == ch {
            return logical_aspect;
        }
        let bits = (i64::from(logical_aspect.to_bits()) * cw) / ch;
        Fixed::from_bits(bits.clamp(1, i64::from(i32::MAX)) as i32)
    }

    #[inline]
    pub(super) fn flush_hires_batch(&mut self) {
        let grid = self.backend.cell_grid_target().0;
        flush_hires_batch(grid, self.scratch);
    }
}

impl<B: TuiSurfaceAccess> Drop for TuiRenderer<'_, B> {
    fn drop(&mut self) {
        self.flush_hires_batch();
    }
}

#[inline]
pub(super) fn transform_rect(rect: Rect, tf: Transform) -> Rect {
    if tf.is_identity() {
        return rect;
    }
    tf.apply_rect_bbox(rect)
}

/// Compute cell-space half-stroke padding `(pad_x, pad_y)` accounting for `transform`'s
/// axis scale so scaled view-boxes (e.g. `Canvas::view_box`) never over-inflate scratch bounds.
fn stroke_pad(width: Fixed, transform: Transform, metrics: CellMetrics) -> (Fixed, Fixed) {
    let sx = transform.m00.abs() + transform.m01.abs();
    let sy = transform.m10.abs() + transform.m11.abs();
    let cw = Fixed::from_int(i32::from(metrics.cell_width_px()));
    let ch = Fixed::from_int(i32::from(metrics.cell_height_px()));
    let pad_x = (width * sx) / 2 + cw;
    let pad_y = (width * sy) / 2 + ch;
    (pad_x, pad_y)
}

pub(super) fn path_bounds(path: &Path, tf: Transform) -> Rect {
    let mut min_x = Fixed::MAX;
    let mut min_y = Fixed::MAX;
    let mut max_x = Fixed::MIN;
    let mut max_y = Fixed::MIN;
    let mut any = false;
    let mut visit = |p: Point| {
        let tp = if tf.is_identity() {
            p
        } else {
            tf.apply_point(p)
        };
        min_x = min_x.min(tp.x);
        min_y = min_y.min(tp.y);
        max_x = max_x.max(tp.x);
        max_y = max_y.max(tp.y);
        any = true;
    };
    for cmd in path.commands() {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => visit(p),
            PathCmd::QuadTo { ctrl, end } => {
                visit(ctrl);
                visit(end);
            }
            PathCmd::CubicTo { ctrl1, ctrl2, end } => {
                visit(ctrl1);
                visit(ctrl2);
                visit(end);
            }
            PathCmd::Close => {}
        }
    }
    if !any {
        return Rect::ZERO;
    }
    Rect {
        x: min_x,
        y: min_y,
        w: (max_x - min_x).max(Fixed::ONE),
        h: (max_y - min_y).max(Fixed::ONE),
    }
}

impl<B: TuiSurfaceAccess> Renderer for TuiRenderer<'_, B> {
    type TargetState = ();

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        if !request.projective.is_identity() {
            return Err(RenderError::Unsupported(RenderFeature::ProjectiveGeometry));
        }
        if self.options.fallback == TuiFallback::Strict {
            match request.command {
                DrawCommand::Fill { quad: Some(_), .. }
                | DrawCommand::Border { quad: Some(_), .. }
                | DrawCommand::Blit { quad: Some(_), .. } => {
                    return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
                }
                DrawCommand::ApplyBlur { .. } => {
                    return Err(RenderError::Unsupported(RenderFeature::Blur));
                }
                DrawCommand::FillPath { .. } => {
                    return Err(RenderError::Unsupported(RenderFeature::FillRule));
                }
                DrawCommand::StrokePath { .. }
                | DrawCommand::Line { .. }
                | DrawCommand::Arc { .. } => {
                    return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                }
                DrawCommand::Blit { .. } => {
                    return Err(RenderError::Unsupported(RenderFeature::BlitOpacity));
                }
                DrawCommand::PushClip { .. } => {
                    return Err(RenderError::Unsupported(RenderFeature::PathClip));
                }
                _ => {}
            }
        }
        Ok(RenderRoute::Native)
    }

    fn submit(&mut self, draw: &PreparedDraw<'_>) -> Result<(), RenderError> {
        let req = draw.request();
        let canvas_clip = self.active_clip(req.clip, None);
        let clip = self.active_clip(req.clip, req.physical_clip);
        let options = self.options;
        let cell_aspect = self.physical_cell_aspect();

        match *req.command {
            DrawCommand::Fill {
                area,
                transform,
                quad,
                color,
                radius,
                opa,
            } => {
                let grid = self.backend.cell_grid_target().0;
                rect::draw_fill(
                    grid,
                    self.scratch,
                    req.command,
                    options,
                    cell_aspect,
                    area,
                    transform,
                    quad,
                    color,
                    radius,
                    opa,
                    canvas_clip,
                    clip,
                )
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
                let grid = self.backend.cell_grid_target().0;
                rect::draw_border(
                    grid,
                    self.scratch,
                    req.command,
                    options,
                    cell_aspect,
                    req.overlay,
                    area,
                    transform,
                    quad,
                    color,
                    width,
                    radius,
                    opa,
                    canvas_clip,
                    clip,
                )
            }
            DrawCommand::GlyphRun {
                pos,
                transform,
                glyphs,
                font,
                color,
                style,
                opa,
            } => {
                self.flush_hires_batch();
                let grid = self.backend.cell_grid_target().0;
                label::draw_glyph_run_styled(
                    grid, options, pos, transform, glyphs, font, clip, color, style, opa,
                );
                Ok(())
            }
            DrawCommand::PosedGlyphRun {
                pos,
                transform,
                glyphs,
                font,
                color,
                style,
                opa,
            } => {
                self.flush_hires_batch();
                let grid = self.backend.cell_grid_target().0;
                label::draw_posed_glyph_run_styled(
                    grid, options, pos, transform, glyphs, font, clip, color, style, opa,
                );
                Ok(())
            }
            DrawCommand::Line {
                p1,
                p2,
                transform,
                color,
                width,
                opa,
            } => {
                if options.fallback == TuiFallback::Strict {
                    return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                }
                if opa == 0 || color.a == 0 || width <= Fixed::ZERO {
                    return Ok(());
                }
                let a = if transform.is_identity() {
                    p1
                } else {
                    transform.apply_point(p1)
                };
                let b = if transform.is_identity() {
                    p2
                } else {
                    transform.apply_point(p2)
                };
                let (pad_x, pad_y) = stroke_pad(width, transform, options.metrics);
                let bounds = Rect {
                    x: a.x.min(b.x) - pad_x,
                    y: a.y.min(b.y) - pad_y,
                    w: (a.x.max(b.x) - a.x.min(b.x)) + pad_x * 2,
                    h: (a.y.max(b.y) - a.y.min(b.y)) + pad_y * 2,
                };
                let grid = self.backend.cell_grid_target().0;
                draw_vector_command(
                    grid,
                    self.scratch,
                    req.command,
                    bounds,
                    canvas_clip,
                    clip,
                    options.metrics,
                    cell_aspect,
                    options.graphics,
                    options.fallback,
                    RenderFeature::PathStroke,
                )
            }
            DrawCommand::Arc {
                center,
                transform,
                radius,
                color,
                width,
                opa,
                ..
            } => {
                if options.fallback == TuiFallback::Strict {
                    return Err(RenderError::Unsupported(RenderFeature::PathStroke));
                }
                if opa == 0 || color.a == 0 || width <= Fixed::ZERO || radius <= Fixed::ZERO {
                    return Ok(());
                }
                let r = radius + width / 2;
                let raw = Rect {
                    x: center.x - r,
                    y: center.y - r,
                    w: r * 2,
                    h: r * 2,
                };
                let mapped = transform_rect(raw, transform);
                let cw = Fixed::from_int(i32::from(options.metrics.cell_width_px()));
                let ch = Fixed::from_int(i32::from(options.metrics.cell_height_px()));
                let bounds = Rect {
                    x: mapped.x - cw,
                    y: mapped.y - ch,
                    w: mapped.w + cw * 2,
                    h: mapped.h + ch * 2,
                };
                let grid = self.backend.cell_grid_target().0;
                draw_vector_command(
                    grid,
                    self.scratch,
                    req.command,
                    bounds,
                    canvas_clip,
                    clip,
                    options.metrics,
                    cell_aspect,
                    options.graphics,
                    options.fallback,
                    RenderFeature::PathStroke,
                )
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
                let grid = self.backend.cell_grid_target().0;
                blit::draw_blit(
                    grid,
                    self.scratch,
                    req.command,
                    options,
                    cell_aspect,
                    pos,
                    size,
                    transform,
                    quad,
                    texture,
                    src_rect,
                    opa,
                    radius,
                    composite,
                    canvas_clip,
                    clip,
                )
            }
            DrawCommand::FillPath {
                path, transform, ..
            } => {
                let bounds = path_bounds(path, transform);
                let grid = self.backend.cell_grid_target().0;
                draw_vector_command(
                    grid,
                    self.scratch,
                    req.command,
                    bounds,
                    canvas_clip,
                    clip,
                    options.metrics,
                    cell_aspect,
                    options.graphics,
                    options.fallback,
                    RenderFeature::FillRule,
                )
            }
            DrawCommand::StrokePath {
                path,
                transform,
                width,
                ..
            } => {
                let raw = path_bounds(path, transform);
                let (pad_x, pad_y) = stroke_pad(width, transform, options.metrics);
                let bounds = Rect {
                    x: raw.x - pad_x,
                    y: raw.y - pad_y,
                    w: raw.w + pad_x * 2,
                    h: raw.h + pad_y * 2,
                };
                let grid = self.backend.cell_grid_target().0;
                draw_vector_command(
                    grid,
                    self.scratch,
                    req.command,
                    bounds,
                    canvas_clip,
                    clip,
                    options.metrics,
                    cell_aspect,
                    options.graphics,
                    options.fallback,
                    RenderFeature::PathStroke,
                )
            }
            DrawCommand::PushClip {
                path, transform, ..
            } => {
                self.flush_hires_batch();
                let (cols, rows) = self.backend_cols_rows();
                let bounds = path_bounds(path, transform);
                let next = logical_rect_to_cells(bounds, options.metrics, cols, rows);
                let combined = self
                    .clip_stack
                    .last()
                    .copied()
                    .unwrap_or_else(|| CellClip::full(cols, rows))
                    .intersect(next);
                self.clip_stack.push(combined);
                Ok(())
            }
            DrawCommand::PopClip => {
                self.flush_hires_batch();
                self.clip_stack.pop();
                Ok(())
            }
            DrawCommand::ApplyBlur { alpha, region } => {
                if options.fallback == TuiFallback::Strict {
                    return Err(RenderError::Unsupported(RenderFeature::Blur));
                }
                self.flush_hires_batch();
                if alpha > Fixed::ZERO {
                    let grid = self.backend.cell_grid_target().0;
                    let rect =
                        logical_rect_to_cells(region, options.metrics, grid.cols(), grid.rows())
                            .intersect(clip);
                    // Subtle frosted dim tint approximating backdrop blur in BestEffort mode.
                    let tint_opa = ((alpha.clamp(Fixed::ZERO, Fixed::ONE) * Fixed::from_int(48))
                        .to_int() as u8)
                        .max(12);
                    grid.fill_rect(rect, Color::rgba(0, 0, 0, tint_opa), 255);
                }
                Ok(())
            }
        }
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        self.flush_hires_batch();
        Ok(())
    }
}
