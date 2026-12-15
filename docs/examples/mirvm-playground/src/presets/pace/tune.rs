use mirui::prelude::*;

use crate::controls::{CARD, CITRON, FOG, NIGHT, PAGE, SKY, TRACK, WATCH_FACE, WHITE, heading};
use crate::session::{Pace, Page};

#[compose]
pub(crate) fn settings(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            justify: JustifyContent::SpaceBetween
        ) {
            heading (p, "Tune", Page::Run)
            Column (
                width: Dimension::FULL,
                padding: 16,
                gap: 10,
                bg_color: CARD,
                border_radius: 20
            ) {
                Text ("TIME GOAL", font_size: 12, text_color: FOG)
                Row (
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (
                        id: "less",
                        frame: 40,
                        border_radius: 20,
                        bg_color: TRACK,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) {
                        Icon (ICON_MINUS, frame: 18, color: WHITE)
                    } on Tap { p.set_goal(p.goal() - 5); }
                    Text ("{} min", text_color: WHITE, font_size: 29, ${ p.goal() })
                    Row (
                        id: "more",
                        frame: 40,
                        border_radius: 20,
                        bg_color: TRACK,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) {
                        Icon (ICON_PLUS, frame: 18, color: WHITE)
                    } on Tap { p.set_goal(p.goal() + 5); }
                }
                Slider (
                    id: "duration",
                    width: Dimension::FULL,
                    height: 26,
                    min: 20,
                    max: 60,
                    value: ${ Fixed::from_int(p.goal()) },
                    track_color: TRACK,
                    fill_color: CITRON,
                    thumb_color: WHITE
                ) on ValueChanged { p.set_goal(event.new.to_int()); }
                Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                    Text ("20 MIN", font_size: 10, text_color: FOG)
                    Text ("60 MIN", font_size: 10, text_color: FOG)
                }
            }
            Row (
                width: Dimension::FULL,
                height: 78,
                padding: (16, 0),
                border_radius: 20,
                bg_color: CARD,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Column (gap: 4) {
                    Text ("Recovery pace", font_size: 16, text_color: WHITE)
                    Text (
                        "{}",
                        font_size: 12,
                        text_color: SKY,
                        ${ if p.easy() { "8:20 /km" } else { "5:33 /km" } }
                    )
                }
                Switch (
                    id: "recovery",
                    frame: (48, 28),
                    on_color: SKY,
                    off_color: TRACK,
                    thumb_color: WHITE,
                    on: ${ p.easy() }
                ) on Toggled { p.recovery(event.now); }
            }
            Row (
                id: "done",
                height: 48,
                width: Dimension::FULL,
                bg_color: CITRON,
                gap: 6,
                align: AlignItems::Center,
                justify: JustifyContent::Center,
                border_radius: 24
            ) {
                Icon (ICON_CHECK, frame: 18, color: NIGHT)
                Text ("Done", font_size: 17, text_color: NIGHT)
            } on Tap { p.show(Page::Run); }
        }
    }
}

#[preview(name = "Tune", size = (348, 436), theme = "dark")]
pub fn tune_preview(p: model!(Pace)) -> Entity {
    ui! {
        Column (style: WATCH_FACE) {
            Column (style: PAGE) {
                settings (p)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_buttons_and_slider_share_the_same_limits() {
        let mut run = Pace::new();
        run.set_goal(15);
        assert_eq!(run.goal, 20);
        run.set_goal(65);
        assert_eq!(run.goal, 60);
    }
}
