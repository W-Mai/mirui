//! Filled rectangle and box-border dispatch for the TUI renderer backend.

use crate::render::OverlayKind;
use crate::render::command::DrawCommand;
use crate::render::renderer::{RenderError, RenderFeature};
use crate::surface::tui::cell_grid::{CellClip, DoubleCellGrid};
use crate::surface::tui::{CellMetrics, TuiFallback, TuiGraphics, TuiOptions};
use crate::types::{Color, Fixed, Point, Rect, Transform, TransformClass};

use super::border;
use super::graphics::{
    TuiGraphicsScratch, draw_graphics_command, draw_vector_command, flush_hires_batch,
    logical_rect_to_cells,
};

#[inline]
pub(super) fn ui_rect_to_cells(rect: Rect, metrics: CellMetrics, cols: u16, rows: u16) -> CellClip {
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO || cols == 0 || rows == 0 {
        return CellClip {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0,
        };
    }
    if matches!(metrics, CellMetrics::Native) {
        let x0 = rect.x.round().to_int().clamp(0, i32::from(cols)) as u16;
        let y0 = rect.y.round().to_int().clamp(0, i32::from(rows)) as u16;
        let x1 = (rect.x + rect.w)
            .round()
            .to_int()
            .clamp(i32::from(x0), i32::from(cols)) as u16;
        let y1 = (rect.y + rect.h)
            .round()
            .to_int()
            .clamp(i32::from(y0), i32::from(rows)) as u16;
        CellClip { x0, y0, x1, y1 }
    } else {
        logical_rect_to_cells(rect, metrics, cols, rows)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_fill(
    grid: &mut DoubleCellGrid,
    scratch: &mut TuiGraphicsScratch,
    command: &DrawCommand<'_>,
    options: TuiOptions,
    physical_cell_aspect: Fixed,
    area: Rect,
    transform: Transform,
    quad: Option<[Point; 4]>,
    color: Color,
    radius: Fixed,
    opa: u8,
    canvas_clip: CellClip,
    clip: CellClip,
) -> Result<(), RenderError> {
    if quad.is_some() && options.fallback == TuiFallback::Strict {
        return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
    }
    if opa == 0 || color.a == 0 || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO {
        return Ok(());
    }
    let mapped = super::transform_rect(area, transform);
    let is_scaled_vector = !matches!(
        transform.classify(),
        TransformClass::Identity | TransformClass::Translate
    );
    let rect = if is_scaled_vector {
        logical_rect_to_cells(mapped, options.metrics, grid.cols(), grid.rows())
    } else {
        ui_rect_to_cells(mapped, options.metrics, grid.cols(), grid.rows())
    }
    .intersect(clip);
    let is_circle_fill = area.w > Fixed::ZERO
        && area.w == area.h
        && radius >= area.w / 2
        && rect.x1.saturating_sub(rect.x0) >= 2
        && rect.y1.saturating_sub(rect.y0) >= 2;
    // Never route rounded UI fills through monochrome Braille (dots turn solid cards into '⣿').
    let rounded_subcell = radius > Fixed::ZERO
        && rect.x1.saturating_sub(rect.x0) >= 2
        && rect.y1.saturating_sub(rect.y0) >= 2
        && matches!(
            options.graphics,
            TuiGraphics::HalfBlock | TuiGraphics::Kitty | TuiGraphics::Sixel
        );
    let vector_subcell = (is_scaled_vector || quad.is_some() || is_circle_fill)
        && matches!(
            options.graphics,
            TuiGraphics::HalfBlock | TuiGraphics::Braille | TuiGraphics::Kitty | TuiGraphics::Sixel
        );
    if vector_subcell {
        let sub_graphics = if is_circle_fill
            && !is_scaled_vector
            && quad.is_none()
            && options.graphics == TuiGraphics::Braille
        {
            TuiGraphics::HalfBlock
        } else {
            options.graphics
        };
        draw_vector_command(
            grid,
            scratch,
            command,
            mapped,
            canvas_clip,
            clip,
            options.metrics,
            physical_cell_aspect,
            sub_graphics,
            options.fallback,
            if quad.is_some() {
                RenderFeature::AffineGeometry
            } else {
                RenderFeature::FillRule
            },
        )?;
    } else if rounded_subcell {
        // Keep unscaled rounded UI cards on HalfBlock so child labels stay lightweight cell text.
        flush_hires_batch(grid, scratch);
        draw_graphics_command(
            grid,
            scratch,
            command,
            mapped,
            clip,
            options.metrics,
            TuiGraphics::HalfBlock,
            options.fallback,
            RenderFeature::FillRule,
        )?;
    } else {
        flush_hires_batch(grid, scratch);
        grid.fill_rect(rect, color, opa);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_border(
    grid: &mut DoubleCellGrid,
    scratch: &mut TuiGraphicsScratch,
    command: &DrawCommand<'_>,
    options: TuiOptions,
    physical_cell_aspect: Fixed,
    overlay: OverlayKind,
    area: Rect,
    transform: Transform,
    quad: Option<[Point; 4]>,
    color: Color,
    width: Fixed,
    radius: Fixed,
    opa: u8,
    canvas_clip: CellClip,
    clip: CellClip,
) -> Result<(), RenderError> {
    if quad.is_some() && options.fallback == TuiFallback::Strict {
        return Err(RenderError::Unsupported(RenderFeature::AffineGeometry));
    }
    if width <= Fixed::ZERO
        || opa == 0
        || color.a == 0
        || area.w <= Fixed::ZERO
        || area.h <= Fixed::ZERO
    {
        return Ok(());
    }
    let mapped = super::transform_rect(area, transform);
    let is_scaled_vector_border = !matches!(
        transform.classify(),
        TransformClass::Identity | TransformClass::Translate
    );
    let rect = if is_scaled_vector_border {
        logical_rect_to_cells(mapped, options.metrics, grid.cols(), grid.rows())
    } else {
        ui_rect_to_cells(mapped, options.metrics, grid.cols(), grid.rows())
    };
    let is_circle_stroke = area.w > Fixed::ZERO
        && area.w == area.h
        && radius >= area.w / 2
        && rect.x1.saturating_sub(rect.x0) >= 2
        && rect.y1.saturating_sub(rect.y0) >= 2;
    let use_subcell_border = !matches!(overlay, OverlayKind::FocusAccent)
        && matches!(
            options.graphics,
            TuiGraphics::HalfBlock | TuiGraphics::Braille | TuiGraphics::Kitty | TuiGraphics::Sixel
        )
        && (is_circle_stroke || is_scaled_vector_border || quad.is_some());
    if use_subcell_border {
        draw_vector_command(
            grid,
            scratch,
            command,
            mapped,
            canvas_clip,
            clip,
            options.metrics,
            physical_cell_aspect,
            options.graphics,
            options.fallback,
            if quad.is_some() {
                RenderFeature::AffineGeometry
            } else {
                RenderFeature::PathStroke
            },
        )?;
    } else if matches!(overlay, OverlayKind::FocusAccent) {
        flush_hires_batch(grid, scratch);
        grid.accent_focus_rect(rect, clip, color, opa);
    } else {
        flush_hires_batch(grid, scratch);
        border::draw_box_border(
            grid,
            rect,
            clip,
            color,
            opa,
            width,
            radius,
            options.merge_borders && !overlay.is_overlay(),
        );
    }
    Ok(())
}
