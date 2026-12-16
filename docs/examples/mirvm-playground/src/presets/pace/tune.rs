use mirui::prelude::*;

use crate::controls::heading;
use crate::page;
use crate::session::{Pace, Page};

#[compose]
pub(crate) fn goal_slider(p: model!(Pace), compact: bool) -> Entity {
    ui! {
        Slider (
            id: if compact { "goal" } else { "duration" },
            width: Dimension::FULL,
            height: if compact { 14 } else { 26 },
            min: 20,
            max: 60,
            value: ${ Fixed::from_int(p.goal()) },
            track_color: ColorToken::Outline,
            fill_color: ColorToken::Success,
            thumb_color: ColorToken::OnSurface
        ) on ValueChanged { p.set_goal(event.new.to_int()); }
    }
}

#[compose]
pub(crate) fn done(p: model!(Pace), compact: bool) -> Entity {
    let height = if compact { 27 } else { 48 };
    ui! {
        Row (
            id: if compact { "save" } else { "done" },
            height: height,
            width: Dimension::FULL,
            bg_color: ColorToken::Primary,
            gap: 6,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            border_radius: height / 2
        ) {
            Icon (ICON_CHECK, frame: if compact { 14 } else { 18 }, color: ColorToken::OnPrimary)
            Text (
                "Done",
                font_size: if compact { 12 } else { 17 },
                text_color: ColorToken::OnPrimary
            )
        } on Tap { p.show(Page::Run); }
    }
}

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
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 20
            ) {
                Text ("TIME GOAL", font_size: 12, text_color: ColorToken::OnSurfaceVariant)
                Row (
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (
                        id: "less",
                        frame: 40,
                        border_radius: 20,
                        bg_color: ColorToken::Outline,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) {
                        Icon (ICON_MINUS, frame: 18)
                    } on Tap { p.set_goal(p.goal() - 5); }
                    Text (
                        "{} min",
                        font_size: 29,
                        ${ p.goal() }
                    )
                    Row (
                        id: "more",
                        frame: 40,
                        border_radius: 20,
                        bg_color: ColorToken::Outline,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) {
                        Icon (ICON_PLUS, frame: 18)
                    } on Tap { p.set_goal(p.goal() + 5); }
                }
                goal_slider (p, false)
                Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                    Text ("20 MIN", font_size: 10, text_color: ColorToken::OnSurfaceVariant)
                    Text ("60 MIN", font_size: 10, text_color: ColorToken::OnSurfaceVariant)
                }
            }
            Row (
                width: Dimension::FULL,
                height: 78,
                padding: (16, 0),
                border_radius: 20,
                bg_color: ColorToken::SurfaceVariant,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Column (gap: 4) {
                    Text ("Recovery pace", font_size: 16)
                    Text (
                        "{}",
                        font_size: 12,
                        text_color: ColorToken::Primary,
                        ${ if p.easy() { "8:20 /km" } else { "5:33 /km" } }
                    )
                }
                Switch (
                    id: "recovery",
                    frame: (48, 28),
                    on_color: ColorToken::Primary,
                    off_color: ColorToken::Outline,
                    thumb_color: ColorToken::OnSurface,
                    on: ${ p.easy() }
                ) on Toggled { p.recovery(event.now); }
            }
            done (p, false)
        }
    }
}

#[preview(name = "Tune", size = (348, 436))]
pub fn tune_preview(p: model!(Pace)) -> Entity {
    ui! {
        page (p, Page::Tune)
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
