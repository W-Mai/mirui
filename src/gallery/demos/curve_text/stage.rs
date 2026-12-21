use super::geometry::CurvePaths;
use super::state::CurveModel;
use super::style::{BORDER, LANE_COLORS, PANEL};
use crate::prelude::*;
use crate::render::command::{DrawCommand, LineCap, LineJoin, Paint};
use crate::render::path::PathStore;
use crate::types::Transform;
use crate::ui::Theme;
use crate::ui::view::PaintCtx;

#[crate::component]
pub(super) struct CurveStage {
    pub(super) model: model!(CurveModel),
}

fn fill(paint: &mut PaintCtx<'_>, area: Rect, color: Color, radius: Fixed, opacity: u8) {
    paint.draw(&DrawCommand::Fill {
        area,
        transform: paint.transform(),
        quad: None,
        color,
        radius,
        opa: opacity,
    });
}

#[crate::view(
    component = CurveStage,
    name = "CurveStageBackdrop",
    priority = 60,
    invalidation = Visual
)]
pub(super) fn curve_stage_background_render(
    // The lane strokes on this stage follow the animated paths, so the whole
    // stage repaints on every phase step even though the grid itself is static.
    _model: model!(component.model, watch(phase)),
    paint: paint!(),
    theme: res!(Theme),
) {
    let panel = theme.resolve(PANEL);
    let border = theme.resolve(BORDER);
    paint.set_background_handled(true);
    let rect = paint.rect();
    fill(paint, rect, panel, Fixed::from_int(18), 255);
    for index in 0..12 {
        let x = rect.x + rect.w * Fixed::from_ratio(index, 11);
        fill(
            paint,
            Rect::new(x, rect.y, Fixed::ONE, rect.h),
            border,
            Fixed::ZERO,
            if index % 3 == 0 { 48 } else { 22 },
        );
    }
    for index in 1..4 {
        let y = rect.y + rect.h * Fixed::from_ratio(index, 4);
        fill(
            paint,
            Rect::new(rect.x, y, rect.w, Fixed::ONE),
            border,
            Fixed::ZERO,
            28,
        );
    }
}

#[crate::view(component = CurveStage, name = "CurvePaths", priority = 61)]
fn curve_paths_render(
    paths: res!(CurvePaths),
    store: res!(PathStore),
    theme: res!(Theme),
    paint: paint!(),
) {
    let lane_colors = LANE_COLORS.map(|token| theme.resolve(token));
    let rect = paint.rect();
    let transform = paint
        .transform()
        .compose(&Transform::translate(rect.x, rect.y));
    for (index, id) in paths.ids.into_iter().enumerate() {
        let Ok(path) = store.get(id) else {
            continue;
        };
        let stroke_paint = Paint::Color(lane_colors[index].into());
        paint.draw(&DrawCommand::StrokePath {
            path,
            transform,
            paint: &stroke_paint,
            width: Fixed::from_int(5),
            opa: 16,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: Fixed::from_int(4),
            dash: &[],
        });
        paint.draw(&DrawCommand::StrokePath {
            path,
            transform,
            paint: &stroke_paint,
            width: Fixed::ONE,
            opa: 150,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: Fixed::from_int(4),
            dash: &[],
        });
    }
}

pub(super) use curve_paths_render::view as curve_paths_view;

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/curve_text/stage/paint_contract_tests.rs"]
mod paint_contract_tests;
