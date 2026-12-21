extern crate alloc;

use crate::prelude::*;
use crate::render::command::CompositeMode;
use crate::ui::widgets::ParagraphStyle;

const MODES: &[(&str, CompositeMode)] = &[
    ("source-over", CompositeMode::SourceOver),
    ("add", CompositeMode::Add),
    ("screen", CompositeMode::Screen),
    ("multiply", CompositeMode::Multiply),
    ("darken", CompositeMode::Darken),
    ("lighten", CompositeMode::Lighten),
    ("difference", CompositeMode::Difference),
];

const CARD_W: i32 = 88;
const CARD_H: i32 = 110;
const CELL_W: i32 = 76;
const CELL_H: i32 = 76;
const FG: i32 = 52;

#[compose]
pub fn build_widgets() {
    ui! {
        Column (
            bg_color: ColorToken::Surface,
            padding: 12,
            align: AlignItems::Center
        ) {
            Text (
                "Composite modes",
                frame: (Dimension::FULL, 30),
                font_size: 20,
                text_color: ColorToken::OnSurface
            )
            Text (
                "Each tile blends the same image over red, green, blue, and black bands.",
                frame: (Dimension::FULL, 34),
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant
            )
            Row (
                id: "composite_grid",
                width: Dimension::FULL,
                max_width: 760,
                justify: JustifyContent::Center,
                align: AlignItems::FlexStart,
                wrap: FlexWrap::Wrap,
                grow: 1,
                row_gap: 8,
                column_gap: 8
            ) {
                walk MODES.iter() with cell {
                    Column (
                        frame: (CARD_W, CARD_H),
                        padding: 6,
                        align: AlignItems::Center,
                        gap: 4,
                        bg_color: ColorToken::SurfaceVariant,
                        border_radius: 14
                    ) {
                        View (
                            frame: (CELL_W, CELL_H),
                            border_radius: 10,
                            direction: FlexDirection::Row,
                            clip_children: true
                        ) {
                            View (
                                bg_color: Color::rgb(220, 40, 40),
                                frame: (CELL_W / 4, CELL_H)
                            )
                            View (
                                bg_color: Color::rgb(40, 200, 80),
                                frame: (CELL_W / 4, CELL_H)
                            )
                            View (
                                bg_color: Color::rgb(60, 110, 230),
                                frame: (CELL_W / 4, CELL_H)
                            )
                            View (
                                bg_color: Color::rgb(20, 20, 20),
                                frame: (CELL_W / 4, CELL_H)
                            )
                            Image (
                                left: (CELL_W - FG) / 2,
                                top: (CELL_H - FG) / 2,
                                frame: FG,
                                src: "thumbs_up",
                                composite: cell.1
                            )
                        }
                        Text (
                            cell.0,
                            frame: (Dimension::FULL, 18),
                            font_size: 11,
                            text_color: ColorToken::OnSurface,
                            paragraph: ParagraphStyle::label()
                        )
                    }
                }
            }
        }
    };
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: crate::surface::Surface,
    F: crate::app::RendererFactory<B>,
{
    use crate::app::plugins::ImageResourcesPlugin;
    crate::gallery::showcase_theme::install_sample(app);
    app.add_plugin(ImageResourcesPlugin::default());
    app.compose(parent, build_widgets());
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(720, 360);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/composite.rs"]
mod tests;
