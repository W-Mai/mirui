use mirui::anim::ease;
use mirui::prelude::*;
use mirui::ui::widgets::{PageDirection, PageTransition, TransformOrigin};

use crate::session::{Pace, Page};

pub(crate) const NIGHT: Color = Color::rgb(12, 16, 22);
pub(crate) const CARD: Color = Color::rgb(27, 33, 43);
pub(crate) const TRACK: Color = Color::rgb(48, 56, 66);
pub(crate) const WHITE: Color = Color::rgb(247, 249, 251);
pub(crate) const FOG: Color = Color::rgb(159, 172, 189);
pub(crate) const CITRON: Color = Color::rgb(211, 253, 79);
pub(crate) const SKY: Color = Color::rgb(93, 213, 255);
pub(crate) const CORAL: Color = Color::rgb(255, 117, 98);

pub(crate) const WATCH_FACE: StylePreset = style! {
    width: Dimension::FULL,
    height: Dimension::FULL,
    padding: (4, 12),
    bg_color: ThemedColor::Raw(NIGHT),
    border_radius: 30,
};

pub(crate) const PAGE: StylePreset = style! {
    width: Dimension::FULL,
    height: Dimension::FULL,
    padding: (12, 4),
};

pub(crate) fn slide(back: bool, duration_ms: u16) -> PageTransition {
    let direction = if back {
        PageDirection::Backward
    } else {
        PageDirection::Forward
    };
    PageTransition::slide(Transition::tween(duration_ms, &ease::IN_OUT_CUBIC))
        .with_direction(direction)
}

fn action_label(moving: bool, seconds: i32, goal_minutes: i32) -> &'static str {
    if moving {
        "Pause"
    } else if seconds >= goal_minutes * 60 {
        "New run"
    } else {
        "Resume"
    }
}

#[compose]
pub(crate) fn run_control(p: model!(Pace), mini: bool) -> Entity {
    let held = Signal::new(false);
    let press = held.clone();
    let release = held.clone();
    let cancel = held.clone();
    let height = if mini { 30 } else { 48 };
    let pause_radius = if mini { 9 } else { 14 };
    ui! {
        Row (id: if mini { "play" } else { "start" }, grow: 1, height: height) {
            Row (
                id: "action",
                width: Dimension::FULL,
                height: height,
                align: AlignItems::Center,
                justify: JustifyContent::Center,
                gap: if mini { 0 } else { 6 },
                border_radius: ${ if p.moving() { pause_radius } else { height / 2 } },
                bg_color: ${ if p.moving() { CORAL } else { CITRON } },
                origin: TransformOrigin::CENTRE,
                scale: ${ if held.get() { 0.88 } else { 1.0 } },
                animate: (scale = SNAPPY, border_radius = SNAPPY, bg_color = INTERACTIVE)
            ) {
                Icon (
                    path: ${ if p.moving() { ICON_PAUSE } else { ICON_PLAY } },
                    frame: if mini { 20 } else { 24 },
                    color: NIGHT
                )
                if !mini {
                    Text (
                        "{}",
                        font_size: 17,
                        text_color: NIGHT,
                        $action_label(p.moving(), p.seconds(), p.goal())
                    )
                }
            }
        }
            on Pressed { press.set(true); }
            on Released { release.set(false); }
            on PressCancelled { cancel.set(false); }
            on Tap { p.toggle(); }
    }
}

#[compose]
pub(crate) fn heading(p: model!(Pace), title: &'static str, parent: Page) -> Entity {
    ui! {
        Row (width: Dimension::FULL, height: 40, gap: 10, align: AlignItems::Center) {
            Row (
                frame: 38,
                border_radius: 19,
                bg_color: CARD,
                justify: JustifyContent::Center,
                align: AlignItems::Center
            ) {
                Icon (ICON_CHEVRON_LEFT, frame: 19, color: WHITE)
            } on Tap { p.show(parent); }
            Text (title, font_size: 21, text_color: WHITE)
            Spacer ()
            Icon (ICON_CIRCLE, frame: 7, color: ${ if p.moving() { CITRON } else { FOG } })
            Text (
                "{:02}:{:02}",
                font_size: 13,
                text_color: FOG,
                ${ p.seconds() / 60 },
                ${ p.seconds() % 60 }
            )
        }
    }
}

#[preview(name = "Run control", size = (228, 72), theme = "dark")]
pub fn control_preview(p: model!(Pace)) -> Entity {
    ui! {
        Row (style: WATCH_FACE, padding: 12) {
            run_control (p, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_action_changes_at_the_finish_line() {
        assert_eq!(action_label(true, 1199, 20), "Pause");
        assert_eq!(action_label(false, 1199, 20), "Resume");
        assert_eq!(action_label(false, 1200, 20), "New run");
    }
}
