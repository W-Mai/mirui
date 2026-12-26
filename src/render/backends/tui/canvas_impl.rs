//! [`Canvas`] trait implementation for [`TuiRenderer`].

use crate::render::canvas::{Canvas, Paint};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::font::Font;
use crate::render::glyph_run::PosedGlyphs;
use crate::render::path::Path;
use crate::render::raster::{FillRule, LineCap, LineJoin};
use crate::render::renderer::{DrawRequest, RenderError, Renderer};
use crate::render::text_style::GlyphStyle;
use crate::render::texture::Texture;
use crate::surface::tui::TuiSurfaceAccess;
use crate::surface::tui::cell_grid::CellClip;
use crate::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform};

use super::TuiRenderer;
use super::graphics::logical_rect_to_cells;
use super::label;

impl<B: TuiSurfaceAccess> Canvas for TuiRenderer<'_, B> {
    fn fill_path(&mut self, path: &Path, clip: &Rect, paint: &Paint, opa: u8, fill_rule: FillRule) {
        let cmd = DrawCommand::FillPath {
            path,
            transform: Transform::IDENTITY,
            paint,
            opa,
            fill_rule,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }

    fn stroke_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        line_cap: LineCap,
        line_join: LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        let cmd = DrawCommand::StrokePath {
            path,
            transform: Transform::IDENTITY,
            paint,
            width,
            opa,
            line_cap,
            line_join,
            miter_limit,
            dash,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }

    fn blit(
        &mut self,
        texture: &Texture,
        src_rect: &Rect,
        pos: Point,
        size: Point,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: CompositeMode,
    ) {
        let cmd = DrawCommand::Blit {
            pos,
            size,
            transform: Transform::IDENTITY,
            quad: None,
            texture,
            src_rect: Some(*src_rect),
            opa,
            radius,
            composite,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }

    fn clear(&mut self, area: &PhysicalRect, color: &Color) {
        self.flush_hires_batch();
        let metrics = self.options.metrics;
        let grid = self.backend.cell_grid_target().0;
        let rect = Rect::new(
            i32::from(area.x()),
            i32::from(area.y()),
            i32::from(area.width()),
            i32::from(area.height()),
        );
        let cells = logical_rect_to_cells(rect, metrics, grid.cols(), grid.rows());
        grid.clear_rect(cells, *color);
    }

    fn draw_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.flush_hires_batch();
        let cell_clip = self.active_clip(*clip, None);
        let options = self.options;
        let grid = self.backend.cell_grid_target().0;
        label::draw_glyph_run_styled(
            grid,
            options,
            *pos,
            Transform::IDENTITY,
            glyphs,
            font,
            cell_clip,
            *color,
            GlyphStyle::PLAIN,
            opa,
        );
    }

    fn draw_posed_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: PosedGlyphs<'_>,
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.flush_hires_batch();
        let cell_clip = self.active_clip(*clip, None);
        let options = self.options;
        let grid = self.backend.cell_grid_target().0;
        label::draw_posed_glyph_run_styled(
            grid,
            options,
            *pos,
            Transform::IDENTITY,
            glyphs,
            font,
            cell_clip,
            *color,
            GlyphStyle::PLAIN,
            opa,
        );
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        Renderer::flush(self)
    }

    fn push_clip(&mut self, path: &Path, transform: &Transform, _fill_rule: FillRule) {
        self.flush_hires_batch();
        let (cols, rows) = self.backend_cols_rows();
        let bounds = super::path_bounds(path, *transform);
        let next = logical_rect_to_cells(bounds, self.options.metrics, cols, rows);
        let combined = self
            .clip_stack
            .last()
            .copied()
            .unwrap_or_else(|| CellClip::full(cols, rows))
            .intersect(next);
        self.clip_stack.push(combined);
    }

    fn pop_clip(&mut self) {
        self.flush_hires_batch();
        self.clip_stack.pop();
    }

    fn fill_rect(&mut self, area: &Rect, clip: &Rect, color: &Color, radius: Fixed, opa: u8) {
        let cmd = DrawCommand::Fill {
            area: *area,
            transform: Transform::IDENTITY,
            quad: None,
            color: *color,
            radius,
            opa,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }

    fn stroke_rect(
        &mut self,
        area: &Rect,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        radius: Fixed,
        opa: u8,
    ) {
        let cmd = DrawCommand::Border {
            area: *area,
            transform: Transform::IDENTITY,
            quad: None,
            color: *color,
            width,
            radius,
            opa,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }

    fn draw_line(
        &mut self,
        p1: Point,
        p2: Point,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        let cmd = DrawCommand::Line {
            p1,
            p2,
            transform: Transform::IDENTITY,
            color: *color,
            width,
            opa,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }

    fn draw_arc(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        clip: &Rect,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        let cmd = DrawCommand::Arc {
            center,
            transform: Transform::IDENTITY,
            radius,
            start_angle,
            end_angle,
            color: *color,
            width,
            opa,
        };
        let _ = self.draw_request(&DrawRequest::new(&cmd, *clip));
    }
}
