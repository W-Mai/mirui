use mirui::anim::ease;
use mirui::prelude::*;
use mirui::ui::widgets::{PageDirection, PageTransition, TransformOrigin};

use crate::session::{Pace, Page};

pub(crate) const WATCH_FACE: StylePreset = style! {
    width: Dimension::FULL,
    height: Dimension::FULL,
    bg_color: ColorToken::Surface,
    border_radius: 30,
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
    let radius = if mini { 15 } else { 24 };
    let pause_radius = if mini { 9 } else { 14 };
    ui! {
        Row (id: if mini { "play" } else { "start" }, grow: 1, height: Dimension::FULL) {
            Row (
                id: "action",
                container: true,
                width: Dimension::FULL,
                height: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::Center,
                gap: if mini { 0 } else { 6 },
                border_radius: ${ if p.moving() { pause_radius } else { radius } },
                bg_color: ${ if p.moving() { ColorToken::Error } else { ColorToken::Primary } },
                origin: TransformOrigin::CENTER,
                scale: ${ if held.get() { 0.88 } else { 1.0 } },
                animate: (scale = SNAPPY, border_radius = SNAPPY, bg_color = INTERACTIVE)
            ) {
                Icon (
                    path: ${ if p.moving() { ICON_PAUSE } else { ICON_PLAY } },
                    frame: if mini { 20 } else { 24 },
                    color: ColorToken::OnPrimary
                )
                if !mini {
                    Text (
                        "{}",
                        visible: @width { width >= 108 },
                        font_size: 17,
                        text_color: ColorToken::OnPrimary,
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
                bg_color: ColorToken::SurfaceVariant,
                justify: JustifyContent::Center,
                align: AlignItems::Center
            ) {
                Icon (ICON_CHEVRON_LEFT, frame: 19)
            } on Tap { p.show(parent); }
            Text (title, font_size: 21)
            Spacer ()
            Icon (
                ICON_CIRCLE,
                frame: 7,
                color: ${ if p.moving() { ColorToken::Success } else { ColorToken::OnSurfaceVariant } }
            )
            Text (
                "{:02}:{:02}",
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant,
                ${ p.seconds() / 60 },
                ${ p.seconds() % 60 }
            )
        }
    }
}

#[preview(name = "Run control", size = (228, 72))]
pub fn control_preview(p: model!(Pace)) -> Entity {
    ui! {
        Row (style: WATCH_FACE, padding: 12, align: AlignItems::Center) {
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
