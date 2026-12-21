use super::runtime::UI;
use super::style::{ACCENT, PANEL_ALT};
use crate::prelude::*;
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::render::font::scalar::ScalarField;
use crate::ui::Theme;

#[crate::component]
pub(super) struct RasterContour {
    pub(super) font: FontToken,
    #[property]
    pub(super) character: char,
    #[property]
    pub(super) ppem: u16,
}

impl Default for RasterContour {
    fn default() -> Self {
        Self {
            font: UI,
            character: 'S',
            ppem: 56,
        }
    }
}

fn contour_color(theme: &Theme, value: Fixed) -> Color {
    // One hue from the panel to the accent, so coverage reads as a single ramp.
    let surface = theme.resolve(PANEL_ALT);
    let primary = theme.resolve(ACCENT);
    match crate::types::fixed::to_textflow(value).clamp(0, 256) {
        0..=63 => surface,
        64..=111 => surface.blend_with(primary, Fixed::from_ratio(1, 4)),
        112..=144 => surface.blend_with(primary, Fixed::from_ratio(1, 2)),
        145..=207 => surface.blend_with(primary, Fixed::from_ratio(3, 4)),
        _ => primary,
    }
}

#[crate::view(component = RasterContour, name = "RasterContour", priority = 61)]
fn raster_contour_render(
    spec: component!(),
    manager: res!(FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let font = manager.resolve(spec.font.cache_key());
    let Some(raster) = font
        .map_char(spec.character)
        .and_then(|glyph| font.raster(glyph, spec.ppem))
    else {
        return;
    };
    let Some(region) = raster.region else {
        return;
    };
    let bits = match raster.representation.kind() {
        mirx::font::FontRepresentationKind::Coverage { bits }
        | mirx::font::FontRepresentationKind::SignedDistance { bits, .. } => bits,
        _ => return,
    };
    let Some(field) = ScalarField::new(
        raster.surface.samples(),
        raster.surface.stride(),
        region,
        bits,
    ) else {
        return;
    };
    let rect = paint.rect();
    let width = i32::try_from(field.width()).unwrap_or(i32::MAX).max(1);
    let height = i32::try_from(field.height()).unwrap_or(i32::MAX).max(1);
    let cell = (rect.w.to_int() / width)
        .min(rect.h.to_int() / height)
        .max(1);
    let grid_width = Fixed::from_int(width * cell);
    let grid_height = Fixed::from_int(height * cell);
    let origin = Point {
        x: rect.x + (rect.w - grid_width) / Fixed::from_int(2),
        y: rect.y + (rect.h - grid_height) / Fixed::from_int(2),
    };
    let extent = Fixed::from_int((cell - 1).max(1));
    for y in 0..height {
        for x in 0..width {
            paint.draw(&DrawCommand::Fill {
                area: Rect {
                    x: origin.x + Fixed::from_int(x * cell),
                    y: origin.y + Fixed::from_int(y * cell),
                    w: extent,
                    h: extent,
                },
                transform: paint.transform(),
                quad: None,
                color: contour_color(&theme, field.sample(x, y)),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
    }
}

pub use raster_contour_render::view as raster_contour_view;

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/typography_lab/contour/paint_contract_tests.rs"]
mod paint_contract_tests;
