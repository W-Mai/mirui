use mirui::ecs::DeltaTimeMs;
use mirui::prelude::*;
use mirui::types::Transform;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::{Canvas, TransformOrigin, WidgetTransform};

use crate::controls::{CARD, CITRON, CORAL, FOG, PAGE, SKY, TRACK, WATCH_FACE, WHITE, run_control};
use crate::session::{Pace, Page};

fn pulse(offset: i32, easy: bool) -> i32 {
    let base = if easy { 107 } else { 136 };
    base + (offset * 7 % 19) / 2
}

fn completed_ticks(seconds: i32, goal_minutes: i32) -> i32 {
    (seconds * 36 / (goal_minutes * 60)).min(36)
}

#[component]
struct Dial {
    elapsed: i32,
    ticks: i32,
    head: i32,
    easy: bool,
}

#[component]
struct Rhythm {
    phase: i32,
    painted: i32,
}

#[component]
struct Heart;

#[system(order = Animation, export)]
pub(crate) fn sweep(
    p: model!(Pace),
    dt: res!(DeltaTimeMs),
    rows: query!(mut Canvas, ComputedRect, mut Dial),
) {
    for (c, rect, dial) in rows {
        if rect.0.w == Fixed::ZERO {
            continue;
        }
        dial.elapsed = (dial.elapsed + dt.0 as i32).min(580);
        let left = Fixed::from_ratio(580 - dial.elapsed, 580);
        let done = completed_ticks(p.seconds(), p.goal());
        // The finish marker always shows actual progress, even in a still preview.
        let head = ((Fixed::ONE - left * left) * done).to_int();
        if dial.ticks == done && dial.head == head && dial.easy == p.easy() {
            continue;
        }
        dial.ticks = done;
        dial.head = head;
        dial.easy = p.easy();
        let cx = rect.0.w / 2;
        let cy = rect.0.h / 2;
        c.clear();
        let accent = if p.easy() { SKY } else { CITRON };
        for i in 0..36 {
            let angle: Fixed = (130 + i * 8).into();
            let x = Fixed::cos_deg(angle);
            let y = Fixed::sin_deg(angle);
            let r = if i % 3 == 0 { 91 } else { 96 };
            let ink = if i < done { accent } else { TRACK };
            c.line(cx + x * r, cy + y * r, cx + x * 104, cy + y * 104, 4, ink);
        }
        if head > 0 && head < done {
            let angle: Fixed = (130 + head * 8).into();
            let x = Fixed::cos_deg(angle);
            let y = Fixed::sin_deg(angle);
            c.line(
                cx + x * 85,
                cy + y * 85,
                cx + x * 104,
                cy + y * 104,
                4,
                WHITE,
            );
        }
        let angle: Fixed = (130 + done * 8).into();
        c.fill_circle(
            cx + Fixed::cos_deg(angle) * 100,
            cy + Fixed::sin_deg(angle) * 100,
            5,
            WHITE,
        );
    }
}

#[system(order = Animation, export)]
pub(crate) fn heartbeat(
    p: model!(Pace),
    dt: res!(DeltaTimeMs),
    traces: query!(mut Canvas, mut Rhythm),
    hearts: query!(mut WidgetTransform; with Heart;),
) {
    let mut scale = Fixed::ZERO;
    for (c, rhythm) in traces {
        // Integrate beats so a BPM change doesn't jump the trace.
        let moving = p.moving();
        if moving {
            let bpm = pulse(p.seconds(), p.easy());
            rhythm.phase = (rhythm.phase + (dt.0 as i32) * bpm) % 120000;
        }
        let phase = rhythm.phase / 4000;
        let stamp = if moving { phase } else { -1 };
        if rhythm.painted == stamp {
            continue;
        }
        rhythm.painted = stamp;
        let beat = Fixed::cos_deg(Fixed::from_int(phase * 24));
        scale = if moving {
            Fixed::ONE + (beat + Fixed::ONE) / 8
        } else {
            Fixed::ONE
        };
        c.clear();
        let y = Fixed::from_int(23);
        for i in 0..21 {
            let x = Fixed::from_int(i * 5 + 5);
            let wave = Fixed::sin_deg(Fixed::from_int(i * 19 - phase * 12));
            let ripple = Fixed::cos_deg(Fixed::from_int(i * 43 + phase * 24 + 145));
            let h = Fixed::from_int(8) + wave * 4 + ripple * 2;
            let ink = if h > Fixed::from_int(12) { WHITE } else { SKY };
            c.line(x, y - h, x, y + h, 2, ink);
        }
    }
    if scale > Fixed::ZERO {
        for heart in hearts {
            heart.0 = Transform::scale(scale, scale);
        }
    }
}

#[compose]
pub(crate) fn dashboard(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            id: "run",
            width: Dimension::FULL,
            height: Dimension::FULL,
            justify: JustifyContent::SpaceBetween,
            align: AlignItems::Center
        ) {
            Row (width: Dimension::FULL, height: 34, align: AlignItems::Center, gap: 8) {
                Icon (
                    path!("M1 19 L10 4 H16 L7 19 Z M10 19 L19 4 H24 L15 19 Z"),
                    frame: 23,
                    color: CITRON
                )
                Text ("PACE", font_size: 17, text_color: WHITE)
                Spacer ()
                Row (
                    id: "history",
                    height: 34,
                    padding: (10, 0),
                    gap: 4,
                    align: AlignItems::Center,
                    border_radius: 17,
                    bg_color: CARD
                ) {
                    Text ("Activity", font_size: 13, text_color: WHITE)
                    Icon (ICON_CHEVRON_RIGHT, frame: 15, color: FOG)
                } on Tap { p.show(Page::Activity); }
            }
            Stack (frame: 216) {
                Canvas (id: "dial", frame: 216) [
                    Dial {
                        elapsed: 0,
                        ticks: -1,
                        head: 0,
                        easy: false,
                    },
                ]
                Column (frame: 216, justify: JustifyContent::Center, align: AlignItems::Center) {
                    Text (
                        "{}",
                        font_size: 12,
                        text_color: ${ if p.easy() { SKY } else { CITRON } },
                        ${ if p.easy() { "RECOVERY" } else { "OUTDOOR RUN" } }
                    )
                    Text (
                        "{:02}:{:02}",
                        id: "elapsed",
                        font_size: 52,
                        text_color: WHITE,
                        capacity: 12,
                        ${ p.seconds() / 60 },
                        ${ p.seconds() % 60 }
                    )
                    Canvas (id: "trace", frame: (110, 42)) [
                        Rhythm { phase: 0, painted: -2 },
                    ]
                    Text ("{} MIN GOAL", font_size: 10, text_color: FOG, ${ p.goal() })
                }
            }
            Row (
                width: Dimension::FULL,
                height: 44,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceEvenly
            ) {
                Column (width: 114, align: AlignItems::Center) {
                    Text (
                        "{}.{:02}",
                        font_size: 23,
                        text_color: WHITE,
                        ${ p.meters() / 1000 },
                        ${ p.meters() / 10 % 100 }
                    )
                    Text ("DISTANCE · KM", font_size: 10, text_color: FOG)
                }
                View (width: 1, height: 29, bg_color: TRACK)
                Column (width: 114, align: AlignItems::Center) {
                    Row (align: AlignItems::Center, gap: 6) {
                        Icon (ICON_HEART, id: "heart", frame: 17, color: CORAL) [
                            Heart,
                            WidgetTransform(Transform::IDENTITY),
                            TransformOrigin::CENTRE,
                        ]
                        Text (
                            "{}",
                            font_size: 23,
                            text_color: WHITE,
                            ${ pulse(p.seconds(), p.easy()) }
                        )
                    }
                    Text ("HEART · BPM", font_size: 10, text_color: FOG)
                }
            }
            Row (width: Dimension::FULL, height: 48, gap: 10) {
                run_control (p, false)
                Row (
                    id: "settings",
                    width: ${ if p.moving() { 136 } else { 88 } },
                    animate: (width = SNAPPY),
                    height: 48,
                    border_radius: 24,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center,
                    bg_color: CARD,
                    gap: 6
                ) {
                    Icon (
                        path!(
                            "M2 6 H6 V3 H10 V6 H22 V9 H10 V12 H6 V9 H2 Z M2 15 H14 V12 H18 V15 H22 V18 H18 V21 H14 V18 H2 Z"
                        ),
                        frame: 16,
                        color: WHITE
                    )
                    Text ("Tune", font_size: 14, text_color: WHITE)
                } on Tap { p.show(Page::Tune); }
            }
        }
    }
}

#[preview(name = "Run", size = (348, 436), theme = "dark")]
pub fn dashboard_preview(p: model!(Pace)) -> Entity {
    ui! {
        Column (style: WATCH_FACE) {
            Column (style: PAGE) {
                dashboard (p)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortening_a_goal_never_overfills_the_dial() {
        assert_eq!(completed_ticks(0, 20), 0);
        assert_eq!(completed_ticks(600, 20), 18);
        assert_eq!(completed_ticks(1500, 20), 36);
    }
}
