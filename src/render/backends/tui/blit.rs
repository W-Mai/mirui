//! Texture blit dispatch with gated Kitty / Sixel inline image passthrough and subcell fallback.

use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::renderer::{RenderError, RenderFeature};
use crate::render::texture::{ColorFormat, Texture};
use crate::surface::tui::cell_grid::{CellClip, DoubleCellGrid, InlineImageProtocol};
use crate::surface::tui::{TuiFallback, TuiGraphics, TuiOptions};
use crate::types::{Fixed, Point, Rect, Transform};

use super::graphics::{
    TuiGraphicsScratch, draw_vector_command, flush_hires_batch, logical_rect_to_cells,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_blit(
    grid: &mut DoubleCellGrid,
    scratch: &mut TuiGraphicsScratch,
    command: &DrawCommand<'_>,
    options: TuiOptions,
    physical_cell_aspect: Fixed,
    pos: Point,
    size: Point,
    transform: Transform,
    quad: Option<[Point; 4]>,
    texture: &Texture<'_>,
    src_rect: Option<Rect>,
    opa: u8,
    radius: Fixed,
    composite: CompositeMode,
    canvas_clip: CellClip,
    clip: CellClip,
) -> Result<(), RenderError> {
    if opa == 0 || size.x <= Fixed::ZERO || size.y <= Fixed::ZERO {
        return Ok(());
    }
    let bounds = super::transform_rect(
        Rect {
            x: pos.x,
            y: pos.y,
            w: size.x,
            h: size.y,
        },
        transform,
    );

    let proto = match options.graphics {
        TuiGraphics::Kitty => Some(InlineImageProtocol::Kitty),
        TuiGraphics::Sixel => Some(InlineImageProtocol::Sixel),
        _ => None,
    };

    if let Some(protocol) = proto {
        let fast_path_eligible = options.fallback != TuiFallback::Strict
            && src_rect.is_none()
            && opa == 255
            && radius == Fixed::ZERO
            && composite == CompositeMode::SourceOver
            && quad.is_none()
            && transform.m01 == Fixed::ZERO
            && transform.m10 == Fixed::ZERO
            && transform.m00 > Fixed::ZERO
            && transform.m11 > Fixed::ZERO;
        if fast_path_eligible {
            if let Ok(view) = texture.read_pixels() {
                let expected_stride = usize::from(texture.width) * 4;
                if view.direct_format() == Some(ColorFormat::RGBA8888)
                    && view.stride() == expected_stride
                {
                    let unclipped =
                        logical_rect_to_cells(bounds, options.metrics, grid.cols(), grid.rows());
                    let clipped = unclipped.intersect(clip);
                    if !clipped.is_empty() && clipped == unclipped {
                        flush_hires_batch(grid, scratch);
                        let cols = clipped.x1 - clipped.x0;
                        let rows = clipped.y1 - clipped.y0;
                        if grid.push_inline_image(
                            protocol,
                            clipped.x0,
                            clipped.y0,
                            cols,
                            rows,
                            texture.width,
                            texture.height,
                            view.bytes(),
                        ) {
                            return Ok(());
                        }
                    }
                }
            }
        }
    }

    draw_vector_command(
        grid,
        scratch,
        command,
        bounds,
        canvas_clip,
        clip,
        options.metrics,
        physical_cell_aspect,
        options.graphics,
        options.fallback,
        RenderFeature::BlitOpacity,
    )
}
