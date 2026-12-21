use crate::render::command::DrawCommand;
use crate::types::Fixed;

use super::Style;

#[crate::view(component = Style, name = "Style", priority = 50, invalidation = Layout)]
fn style_render(theme: res!(crate::ui::Theme), paint: paint!()) {
    let style = paint.style();
    let bg_color = style.bg_color;
    let border_color = style.border_color;
    let border_width = style.border_width;
    let border_radius = style.border_radius;
    if !paint.background_handled() {
        if let Some(color) = bg_color {
            paint.draw(&DrawCommand::Fill {
                area: paint.rect(),
                transform: paint.transform(),
                quad: paint.quad(),
                color: color.resolve_in(&theme, paint.state()),
                radius: border_radius,
                opa: 255,
            });
            paint.set_background_handled(true);
        }
    }

    if let Some(border_color) = border_color {
        if border_width > Fixed::ZERO {
            paint.draw(&DrawCommand::Border {
                area: paint.rect(),
                transform: paint.transform(),
                quad: paint.quad(),
                color: border_color.resolve_in(&theme, paint.state()),
                width: border_width,
                radius: border_radius,
                opa: 255,
            });
        }
    }
}

pub fn view() -> super::view::View {
    style_render::view().with_measurement(style_measurement)
}

fn style_measurement(
    world: &crate::ecs::World,
    entity: crate::ecs::Entity,
    rect: crate::types::Rect,
    _output_scale: Fixed,
    _source: &dyn Fn(crate::ecs::Entity) -> Option<super::view::SourceGeometry>,
) -> Option<super::view::PaintMeasurement> {
    use super::dirty::PaintCoverage;
    let style = world.get::<Style>(entity)?;
    let coverage = if style.bg_color.is_some() {
        PaintCoverage::solid(rect)
    } else if style.border_color.is_some() && style.border_width > Fixed::ZERO {
        let inset = style
            .border_width
            .max(style.border_radius + style.border_width / 2);
        PaintCoverage::frame(rect, rect.inflate(-inset))
    } else {
        PaintCoverage::EMPTY
    };
    Some(super::view::PaintMeasurement {
        coverage,
        workspace: None,
    })
}

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/ui/style_view.rs"]
mod tests;
