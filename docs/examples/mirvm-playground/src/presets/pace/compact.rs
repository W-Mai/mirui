use mirui::prelude::*;

use crate::session::Pace;
use crate::tune::{done, goal_slider};

// Leave room for the curved edge of a round display.
pub(crate) fn panel_inset(width: Fixed, height: Fixed) -> Padding {
    let inset = ((width.min(height).to_int() - 104) / 4).clamp(2, 40);
    Padding::hv(inset, if width > height { inset / 2 } else { inset })
}

#[compose]
pub(crate) fn edit_goal(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            id: "pace_goal",
            frame: Dimension::FULL,
            enter: SNAPPY.slide_px(0, 10).fade(),
            align: AlignItems::Center,
            row_gap: @height { (height / 18).clamp(3.into(), 16.into()) },
            padding: @(width, height) { panel_inset(width, height) }
        ) {
            Text (
                "TIME GOAL",
                visible: @parent.height { parent.height >= 142 },
                text_color: ColorToken::OnSurfaceVariant,
                font_size: 11
            )
            Row (
                grow: 1,
                width: Dimension::FULL,
                justify: JustifyContent::Center,
                align: AlignItems::Center
            ) {
                Text (
                    "{} min",
                    id: "minutes",
                    font_size: @(id(pace_goal).width, id(pace_goal).height) {
                        (pace_goal.width.min(pace_goal.height).to_int() / 6).clamp(11, 38) as u16
                    },
                    ${ p.goal() }
                )
            }
            goal_slider (p, true)
            Row (
                visible: @parent.height { parent.height >= 190 },
                width: Dimension::FULL,
                justify: JustifyContent::SpaceBetween,
                font_size: 10,
                text_color: ColorToken::OnSurfaceVariant
            ) {
                Text ("20 MIN")
                Text ("60 MIN")
            }
            done (p, true)
        }
    }
}

#[preview(name = "Goal", size = (128, 128))]
pub fn goal_preview(p: model!(Pace)) -> Entity {
    ui! {
        Column (frame: Dimension::FULL, bg_color: ColorToken::Surface) {
            edit_goal (p)
        }
    }
}
