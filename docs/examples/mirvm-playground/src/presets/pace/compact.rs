use mirui::prelude::*;

use crate::session::Pace;
use crate::tune::{done, goal_slider};

#[compose]
pub(crate) fn edit_goal(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            frame: Dimension::FULL,
            enter: SNAPPY.slide_px(0, 10).fade(),
            gap: 4,
            padding: @(width, height) { Padding::all(((width.min(height).to_int() - 64) / 7).clamp(2, 42)) }
        ) {
            Row (
                grow: 1,
                width: Dimension::FULL,
                justify: JustifyContent::Center,
                align: AlignItems::Center
            ) {
                Text (
                    "{} min",
                    id: "minutes",
                    font_size: @height { if height < 88 { 11_u16 } else { 20_u16 } },
                    ${ p.goal() }
                )
            }
            goal_slider (p, true)
            done (p, true)
        }
    }
}

#[preview(name = "Goal", size = (128, 128))]
pub fn goal_preview(p: model!(Pace)) -> Entity {
    ui! {
        Column (frame: Dimension::FULL, container: true, bg_color: ColorToken::Surface) {
            edit_goal (p)
        }
    }
}
