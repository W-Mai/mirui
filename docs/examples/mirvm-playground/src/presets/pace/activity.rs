use mirui::ecs::DeltaTimeMs;
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::Canvas;

use crate::controls::{CARD, CITRON, FOG, NIGHT, PAGE, SKY, TRACK, WATCH_FACE, WHITE, heading};
use crate::session::{Pace, Page, km, minutes};

#[component]
struct Profile {
    index: i32,
    elapsed: i32,
    width: Fixed,
}

#[system(order = Animation, export)]
pub(crate) fn reveal(dt: res!(DeltaTimeMs), rows: query!(mut Canvas, ComputedRect, mut Profile)) {
    for (c, rect, chart) in rows {
        if rect.0.w == Fixed::ZERO {
            continue;
        }
        let before = chart.elapsed / 20;
        chart.elapsed = (chart.elapsed + dt.0 as i32).min(700);
        if chart.elapsed / 20 == before && rect.0.w == chart.width {
            continue;
        }
        chart.width = rect.0.w;
        c.clear();
        let step = rect.0.w / 30;
        let cy = rect.0.h / 2;
        for i in 0..30 {
            let a: Fixed = ((i * 18 + chart.index * 30) % 360).into();
            let b: Fixed = ((i * 53 + 100) % 360).into();
            let peak = cy + Fixed::sin_deg(a) * 19 + Fixed::cos_deg(b) * 12;
            let remaining = (410 + i * 10 - chart.elapsed).clamp(0, 300);
            let left = Fixed::from_ratio(remaining, 300);
            let h = peak * (Fixed::ONE - left * left);
            let ink = if peak > cy { CITRON } else { SKY };
            c.fill_rounded_rect(step * i, rect.0.h - h, step - Fixed::from_int(3), h, 2, ink);
        }
    }
}

fn course(i: i32) -> &'static str {
    match i % 4 {
        0 => "Riverside",
        1 => "Hill repeats",
        2 => "West loop",
        _ => "Park trail",
    }
}

#[compose]
fn record(p: model!(Pace), i: i32) -> Entity {
    let tint = if i % 2 == 0 { CITRON } else { SKY };
    let distance = km(i);
    ui! {
        Row (
            width: Dimension::FULL,
            id: format!("session-{}", i),
            height: 64,
            shrink: 0,
            padding: (12, 0),
            gap: 10,
            align: AlignItems::Center,
            border_radius: 17,
            bg_color: CARD
        ) {
            Row (
                frame: 36,
                bg_color: TRACK,
                border_radius: 18,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                Icon (
                    path!("M1 19 L10 4 L15 12 L18 8 L24 19 H20 L18 15 L15 19 L10 10 L5 19 Z"),
                    frame: 21,
                    color: tint
                )
            }
            Column (gap: 3) {
                Text (course(i), font_size: 15, text_color: WHITE)
                Text (
                    "DEC {}   /   {} min",
                    font_size: 11,
                    text_color: FOG,
                    ${ 14 - i },
                    ${ minutes(i) }
                )
            }
            Spacer ()
            Text (
                "{}.{:02} km",
                font_size: 14,
                text_color: tint,
                ${ distance / 100 },
                ${ distance % 100 }
            )
            Icon (ICON_CHEVRON_RIGHT, frame: 13, color: FOG)
        } on Tap { p.show(Page::Session(i)); }
    }
}

#[compose]
pub(crate) fn activity(p: model!(Pace)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, gap: 14) {
            heading (p, "Activity", Page::Run)
            Scroll (id: "sessions", width: Dimension::FULL, grow: 1, gap: 8, bg_color: NIGHT) [
                ScrollConfig {
                    elastic: true,
                    ..Default::default()
                },
            ] {
                walk 0..6 with i {
                    record (p, i)
                }
            }
        }
    }
}

#[compose]
pub(crate) fn detail(p: model!(Pace), index: i32) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            justify: JustifyContent::SpaceBetween
        ) {
            heading (p, "Session", Page::Activity)
            Column (gap: 4) {
                Text (
                    "DEC {}     /     {}",
                    font_size: 14,
                    text_color: SKY,
                    ${ 14 - index },
                    ${ course(index) }
                )
                Row (align: AlignItems::Center, gap: 9) {
                    Text (
                        "{}.{:02}",
                        font_size: 46,
                        text_color: WHITE,
                        ${ km(index) / 100 },
                        ${ km(index) % 100 }
                    )
                    Text ("km", font_size: 18, text_color: FOG)
                }
            }
            Column (
                width: Dimension::FULL,
                padding: 14,
                gap: 8,
                border_radius: 20,
                bg_color: CARD
            ) {
                Row (
                    width: Dimension::FULL,
                    justify: JustifyContent::SpaceBetween,
                    align: AlignItems::Center
                ) {
                    Text ("PACE", font_size: 12, text_color: FOG)
                    Text ("{}:00 /km", font_size: 15, text_color: WHITE, ${ 5 + index % 3 })
                }
                Canvas (id: "chart", width: Dimension::FULL, height: 74) [
                    Profile {
                        index,
                        elapsed: 0,
                        width: Fixed::ZERO,
                    },
                ]
            }
            Row (
                id: "use",
                height: 48,
                width: Dimension::FULL,
                bg_color: CITRON,
                border_radius: 24,
                align: AlignItems::Center,
                justify: JustifyContent::Center,
                gap: 8
            ) {
                Text ("Set {} min goal", font_size: 16, text_color: NIGHT, ${ minutes(index) })
                Icon (ICON_ARROW_RIGHT, frame: 17, color: NIGHT)
            } on Tap { p.use_goal(index); }
        }
    }
}

#[preview(name = "Activity", size = (348, 436), theme = "dark")]
pub fn history_preview(p: model!(Pace)) -> Entity {
    ui! {
        Column (style: WATCH_FACE) {
            Column (style: PAGE) {
                activity (p)
            }
        }
    }
}

#[preview(name = "Session", size = (348, 436), theme = "dark")]
pub fn detail_preview(p: model!(Pace)) -> Entity {
    ui! {
        Column (style: WATCH_FACE) {
            Column (style: PAGE) {
                detail (p, 1)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_a_session_reuses_its_duration() {
        let mut run = Pace::new();
        run.show(Page::Activity);
        run.show(Page::Session(1));
        run.use_goal(1);
        assert_eq!(run.goal, 41);
        assert_eq!(run.page, Page::Run);
        assert!(run.back);
    }
}
