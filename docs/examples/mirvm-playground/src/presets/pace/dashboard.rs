use mirui::ecs::DeltaTimeMs;
use mirui::prelude::*;
use mirui::types::Transform;
use mirui::ui::widgets::{Canvas, TransformOrigin, WidgetTransform};
use mirui::ui::{ComputedRect, Hidden};

use crate::controls::run_control;
use crate::session::{Pace, Page};
use crate::{Face, page};

// A square this size fits the metrics between the clock and controls.
// Shorter screens need enough width to place both rows side by side.
const METRICS_EDGE: i32 = 96;

// Grow the waveform with the dial, leaving room for navigation and controls.
const TRACE_HEIGHT: i32 = 42;

fn pulse(offset: i32, easy: bool) -> i32 {
    let base = if easy { 107 } else { 136 };
    base + (offset * 7 % 19) / 2
}

fn completed_ticks(seconds: i32, goal_minutes: i32) -> i32 {
    (seconds * 36 / (goal_minutes * 60)).min(36)
}

#[component]
struct Dial {
    compact: bool,
    cx: Fixed,
    cy: Fixed,
    elapsed: i32,
    ticks: i32,
    head: i32,
    easy: bool,
}

#[component]
struct Rhythm {
    phase: i32,
    painted: i32,
    height: Fixed,
}

#[component]
struct Heart;

#[system(order = Animation, export)]
pub(crate) fn sweep(
    p: model!(Pace),
    dt: res!(DeltaTimeMs),
    rows: query!(mut Canvas, ComputedRect, mut Dial),
) {
    for (mut c, rect, mut dial) in rows {
        let cx = rect.0.w / 2;
        let cy = rect.0.h / 2;
        let radius = cx.min(cy);
        if radius <= Fixed::ZERO {
            continue;
        }
        dial.elapsed = (dial.elapsed + dt.0 as i32).min(580);
        let left = Fixed::from_ratio(580 - dial.elapsed, 580);
        let easy = p.easy();
        let done = completed_ticks(p.seconds(), p.goal());
        // The finish marker always shows actual progress, even in a still preview.
        let head = ((Fixed::ONE - left * left) * done).to_int();
        if dial.ticks == done
            && dial.head == head
            && dial.easy == easy
            && dial.cx == cx
            && dial.cy == cy
        {
            continue;
        }
        dial.cx = cx;
        dial.cy = cy;
        dial.ticks = done;
        dial.head = head;
        dial.easy = easy;
        // Scale the 216 px artwork uniformly and keep thin marks legible.
        let scale = radius / 108;
        let rim = scale * 104;
        let stroke = Fixed::ONE + scale * 3;
        c.clear();
        let accent = if easy {
            ColorToken::Primary
        } else {
            ColorToken::Success
        };
        // Leave an opening for the actions along the bottom of the watch.
        let step = if !dial.compact {
            8
        } else if radius < 60 {
            5
        } else {
            7
        };
        let start = if dial.compact { 270 - 18 * step } else { 130 };
        for i in 0..36 {
            let angle: Fixed = (start + i * step).into();
            let x = Fixed::cos_deg(angle);
            let y = Fixed::sin_deg(angle);
            let sweeping = i == head && head > 0 && head < done;
            let inner = if sweeping {
                85
            } else if i % 3 == 0 {
                91
            } else {
                96
            };
            let ink = if sweeping {
                ColorToken::OnSurface
            } else if i < done {
                accent
            } else {
                ColorToken::Outline
            };
            let r = scale * inner;
            c.line(
                cx + x * r,
                cy + y * r,
                cx + x * rim,
                cy + y * rim,
                stroke,
                ink,
            );
        }
        let angle: Fixed = (start + done * step).into();
        let marker = rim - stroke;
        c.fill_circle(
            cx + Fixed::cos_deg(angle) * marker,
            cy + Fixed::sin_deg(angle) * marker,
            stroke + scale,
            ColorToken::OnSurface,
        );
    }
}

#[system(order = Animation, export)]
pub(crate) fn heartbeat(
    p: model!(Pace),
    dt: res!(DeltaTimeMs),
    traces: query!(mut Canvas, ComputedRect, mut Rhythm; without Hidden;),
    hearts: query!(mut WidgetTransform; with Heart;),
) {
    let mut scale = Fixed::ZERO;
    for (mut c, rect, mut rhythm) in traces {
        let height = rect.0.h;
        if height <= Fixed::ZERO {
            if rhythm.height > Fixed::ZERO {
                c.clear();
                rhythm.height = Fixed::ZERO;
            }
            continue;
        }
        // Integrate beats so a BPM change doesn't jump the trace.
        let moving = p.moving();
        if moving {
            let bpm = pulse(p.seconds(), p.easy());
            rhythm.phase = (rhythm.phase + (dt.0 as i32) * bpm) % 120000;
        }
        let phase = rhythm.phase / 4000;
        let stamp = if moving { phase } else { -1 };
        if rhythm.painted == stamp && rhythm.height == height {
            continue;
        }
        rhythm.painted = stamp;
        rhythm.height = height;
        c.clear();
        let beat = Fixed::cos_deg(Fixed::from_int(phase * 24));
        scale = if moving {
            Fixed::ONE + (beat + Fixed::ONE) / 8
        } else {
            Fixed::ONE
        };
        let y = height / 2;
        let gain = height / TRACE_HEIGHT;
        for i in 0..21 {
            let x = Fixed::from_int(i * 5 + 5);
            let wave = Fixed::sin_deg(Fixed::from_int(i * 19 - phase * 12));
            let ripple = Fixed::cos_deg(Fixed::from_int(i * 43 + phase * 24 + 145));
            let h = Fixed::from_int(8) + wave * 4 + ripple * 2;
            let ink = if h > Fixed::from_int(12) {
                ColorToken::OnSurface
            } else {
                ColorToken::Primary
            };
            let half = h * gain;
            c.line(x, y - half, x, y + half, 2, ink);
        }
    }
    if scale > Fixed::ZERO {
        for mut heart in hearts {
            heart.0 = Transform::scale(scale, scale);
        }
    }
}

#[compose]
pub(crate) fn dial(p: model!(Pace), face: Face) -> Entity {
    let compact = face != Face::Watch;
    let arrival = if face == Face::Compact && p.back() {
        SNAPPY.slide_px(0, -10).fade()
    } else {
        Presence::new(SNAPPY)
    };
    ui! {
        Stack (frame: if compact { Dimension::FULL } else { Dimension::px(216) }, enter: arrival) {
            Canvas (id: "dial", frame: Dimension::FULL) [
                Dial {
                    compact,
                    cx: Fixed::ZERO,
                    cy: Fixed::ZERO,
                    elapsed: 0,
                    ticks: -1,
                    head: 0,
                    easy: false,
                },
            ]
            Column (
                frame: Dimension::FULL,
                justify: JustifyContent::Center,
                align: AlignItems::Center,
                font_size: @(width, height) { (width.min(height).to_int() / 17).clamp(9, 12) as u16 }
            ) {
                if face == Face::Compact {
                    // Keep the navigation target inside the top arc of the dial.
                    View (height: 14)
                    Row (
                        id: "history",
                        height: @parent.height { (parent.height / 9).clamp(11.into(), 18.into()) },
                        align: AlignItems::Center,
                        gap: 2
                    ) {
                        Text ("Activity", text_color: ColorToken::Primary)
                        Icon (ICON_CHEVRON_RIGHT, frame: 10, color: ColorToken::Primary)
                    } on Tap { p.show(Page::Activity); }
                }
                Text (
                    "{}",
                    visible: @(parent.width, parent.height) { parent.width.min(parent.height) >= 128 },
                    text_color: ${ if p.easy() { ColorToken::Primary } else { ColorToken::Success } },
                    ${ if p.easy() { "RECOVERY" } else { "OUTDOOR RUN" } }
                )
                Text (
                    "{:02}:{:02}",
                    id: "elapsed",
                    font_size: @(parent.width, parent.height) {
                        let edge = parent.width.min(parent.height).to_int();
                        (edge * 2 / 9).min((edge + 40) / 6).clamp(12, 76) as u16
                    },
                    capacity: 12,
                    ${ p.seconds() / 60 },
                    ${ p.seconds() % 60 }
                )
                Canvas (
                    id: "trace",
                    width: 110,
                    height: @(parent.width, parent.height) {
                        ((parent.width.min(parent.height) - Fixed::from_int(128)) / 5)
                            .clamp(Fixed::ZERO, TRACE_HEIGHT.into())
                    }
                ) [
                    Rhythm {
                        phase: 0,
                        painted: -2,
                        height: Fixed::ZERO,
                    },
                ]
                if compact {
                    View (
                        direction: @parent.height { if parent.height < METRICS_EDGE { FlexDirection::Row } else { FlexDirection::Column } },
                        align: AlignItems::Center,
                        gap: 5
                    ) {
                        Row (
                            visible: @(id(dial).width, id(dial).height) {
                                if dial.height < METRICS_EDGE {
                                    dial.width >= 160
                                } else {
                                    dial.width >= METRICS_EDGE
                                }
                            },
                            height: @(id(dial).width, id(dial).height) { (dial.width.min(dial.height) / 8).min(40.into()) },
                            gap: 5,
                            align: AlignItems::Center,
                            font_size: @(id(dial).width, id(dial).height) { (dial.width.min(dial.height).to_int() / 11).clamp(9, 18) as u16 }
                        ) {
                            Text (
                                "{}.{:02} km",
                                text_color: ColorToken::Primary,
                                ${ p.meters() / 1000 },
                                ${ p.meters() / 10 % 100 }
                            )
                            Icon (ICON_HEART, frame: 13, color: ColorToken::Error)
                            Text (
                                "{}",
                                ${ pulse(p.seconds(), p.easy()) }
                            )
                        }
                        Row (
                            width: @(id(dial).width, id(dial).height) {
                                let span = if dial.height < METRICS_EDGE {
                                    dial.width / 2
                                } else {
                                    dial.width.min(dial.height) / 2 + Fixed::from_int(20)
                                };
                                span.clamp(60.into(), 184.into())
                            },
                            height: @id(dial).height { (dial.height / 5).clamp(20.into(), 30.into()) },
                            gap: 4
                        ) {
                            run_control (p, true)
                            Row (
                                id: "tune",
                                width: ${ if p.moving() { Dimension::percent(54) } else { Dimension::percent(40) } },
                                animate: (width = SNAPPY),
                                height: Dimension::FULL,
                                border_radius: 15,
                                align: AlignItems::Center,
                                justify: JustifyContent::Center,
                                bg_color: ColorToken::Outline
                            ) {
                                Text (
                                    "{}m",
                                    ${ p.goal() }
                                )
                            } on Tap { p.show(Page::Tune); }
                        }
                    }
                } else {
                    Text (
                        "{} MIN GOAL",
                        font_size: 10,
                        text_color: ColorToken::OnSurfaceVariant,
                        ${ p.goal() }
                    )
                }
            }
        }
    }
}

#[compose]
pub(crate) fn dashboard(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            id: "run",
            frame: Dimension::FULL,
            justify: JustifyContent::SpaceBetween,
            align: AlignItems::Center
        ) {
            Row (width: Dimension::FULL, height: 34, align: AlignItems::Center, gap: 8) {
                Icon (
                    path!("M1 19 L10 4 H16 L7 19 Z M10 19 L19 4 H24 L15 19 Z"),
                    frame: 23,
                    color: ColorToken::Success
                )
                Text ("PACE", font_size: 17)
                Spacer ()
                Row (
                    id: "history",
                    height: 34,
                    padding: (10, 0),
                    gap: 4,
                    align: AlignItems::Center,
                    border_radius: 17,
                    bg_color: ColorToken::SurfaceVariant
                ) {
                    Text ("Activity", font_size: 13)
                    Icon (ICON_CHEVRON_RIGHT, frame: 15, color: ColorToken::OnSurfaceVariant)
                } on Tap { p.show(Page::Activity); }
            }
            dial (p, Face::Watch)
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
                        ${ p.meters() / 1000 },
                        ${ p.meters() / 10 % 100 }
                    )
                    Text (
                        "DISTANCE · KM",
                        font_size: 10,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                View (width: 1, height: 29, bg_color: ColorToken::Outline)
                Column (width: 114, align: AlignItems::Center) {
                    Row (align: AlignItems::Center, gap: 6) {
                        Icon (ICON_HEART, id: "heart", frame: 17, color: ColorToken::Error) [
                            Heart,
                            WidgetTransform(Transform::IDENTITY),
                            TransformOrigin::CENTER,
                        ]
                        Text (
                            "{}",
                            font_size: 23,
                            ${ pulse(p.seconds(), p.easy()) }
                        )
                    }
                    Text ("HEART · BPM", font_size: 10, text_color: ColorToken::OnSurfaceVariant)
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
                    bg_color: ColorToken::SurfaceVariant,
                    gap: 6
                ) {
                    Icon (
                        path!(
                            "M2 6 H6 V3 H10 V6 H22 V9 H10 V12 H6 V9 H2 Z M2 15 H14 V12 H18 V15 H22 V18 H18 V21 H14 V18 H2 Z"
                        ),
                        frame: 16
                    )
                    Text ("Tune", font_size: 14)
                } on Tap { p.show(Page::Tune); }
            }
        }
    }
}

#[preview(name = "Run", size = (348, 436))]
pub fn dashboard_preview(p: model!(Pace)) -> Entity {
    ui! {
        page (p, Page::Run)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/presets/pace/dashboard.rs"]
mod tests;
