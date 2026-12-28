use super::scope::{self, Scope};
use super::state::{OrbitModalSurface, OrbitSurface};
use super::style::{
    ANGLE_BOX, BACKGROUND, COAST, CYAN, DEEP, DV_BOX, FOOTER_TOP, LINE, ORANGE, PAGE_TOP, PANEL,
    RED, SPACE, VIOLET,
};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, PanelArt, Tiles, centered};
use crate::gallery::play::orbit::{
    CRASH_RADIUS, MAX_TELEMETRY, MISSION_COUNT, OrbitCue, OrbitGoal, OrbitModal, OrbitModel,
    OrbitPage, OrbitStatus, START_RADIUS, TrackPoint,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::render::command::DrawCommand;
use crate::types::Transform;
use crate::ui::view::PaintCtx;

/// The space window of the map page, between the header and the footer.
const MAP: Rect = Rect {
    x: Fixed::ZERO,
    y: Fixed::from_int(PAGE_TOP),
    w: Fixed::from_int(480),
    h: Fixed::from_int(FOOTER_TOP - PAGE_TOP),
};
/// Keep a stable scale throughout a planned orbit. Turning the dial only
/// changes the dashed line. A committed burn can change the field of view.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Chart(Fixed);

fn map_center() -> Point {
    Point::new(157, 157)
}

impl Chart {
    pub(super) fn fit(model: &OrbitModel) -> Self {
        let craft = TrackPoint::from_point(model.body().position);
        Self::with_path(craft, model.coast_path())
    }

    pub(super) fn with_path(craft: TrackPoint, path: &[TrackPoint]) -> Self {
        let (wide, high) = path
            .iter()
            .fold((craft.x.abs(), craft.y.abs()), |(w, h), p| {
                (w.max(p.x.abs()), h.max(p.y.abs()))
            });
        // Leave a nose length and braking plume on all four sides.
        Self(
            Fixed::from_ratio(9, 10)
                .min(Fixed::from_ratio(120 * 4, i32::from(wide).max(1)))
                .min(Fixed::from_ratio(92 * 4, i32::from(high).max(1))),
        )
    }

    fn length(self, units: i64) -> Fixed {
        Fixed::from_int(units as i32) * self.0
    }

    pub(super) fn point(self, p: TrackPoint) -> Point {
        let center = map_center();
        let scale = self.0 / 4;
        Point::new(
            center.x + Fixed::from_int(i32::from(p.x)) * scale,
            center.y + Fixed::from_int(i32::from(p.y)) * scale,
        )
    }

    fn beacon(self, x: i16, y: i16) -> Point {
        self.point(TrackPoint { x: x * 4, y: y * 4 })
    }
}

pub(super) struct Shuttle(pub(super) Tiles);

fn faded(color: Color, alpha: i32) -> Color {
    Color {
        a: alpha.clamp(0, 255) as u8,
        ..color
    }
}

/// How a goal is drawn: done, the one to reach now, or still ahead.
#[derive(Clone, Copy, Eq, PartialEq)]
enum GoalState {
    Done,
    Current,
    Ahead,
}

fn goal_states(model: &OrbitModel) -> impl Iterator<Item = (OrbitGoal, GoalState)> + '_ {
    let mission = model.mission();
    (0..mission.goal_count()).filter_map(move |index| {
        let state = match index.cmp(&model.completed()) {
            core::cmp::Ordering::Less => GoalState::Done,
            core::cmp::Ordering::Equal => GoalState::Current,
            core::cmp::Ordering::Greater => GoalState::Ahead,
        };
        Some((mission.goal(index)?, state))
    })
}

fn paint_shell(painter: &mut PlayPainter<'_, '_>, scenery: &Backdrop, map: bool) {
    scenery.draw(painter, Rect::new(0, 0, 480, 320));
    if !map {
        painter.fill(MAP, faded(SPACE, 170), Fixed::ZERO);
    }
    painter.fill(
        Rect::new(0, 0, 480, PAGE_TOP),
        faded(SPACE, 131),
        Fixed::ZERO,
    );
    painter.fill(
        Rect::new(0, FOOTER_TOP, 480, 320 - FOOTER_TOP),
        faded(SPACE, 168),
        Fixed::ZERO,
    );
    for (left, width) in [DV_BOX, ANGLE_BOX] {
        painter.fill(
            Rect::new(left, FOOTER_TOP + 4, width, 28),
            DEEP,
            Fixed::ZERO,
        );
    }
}

fn paint_goal(
    chart: Chart,
    painter: &mut PlayPainter<'_, '_>,
    goal: OrbitGoal,
    state: GoalState,
    tiles: &Tiles,
) {
    let center = map_center();
    let full = Fixed::from_int(360);
    match goal {
        OrbitGoal::Band { min, max } => {
            let inner = chart.length(i64::from(min));
            let outer = chart.length(i64::from(max));
            let (fill, edge) = match state {
                GoalState::Current => (70, 210),
                GoalState::Done => (24, 0),
                GoalState::Ahead => (0, 90),
            };
            if fill > 0 {
                painter.arc(
                    center,
                    (inner + outer) / 2,
                    Fixed::ZERO,
                    full,
                    faded(ORANGE, fill),
                    outer - inner,
                );
            }
            if edge > 0 {
                for radius in [inner, outer] {
                    painter.arc(
                        center,
                        radius,
                        Fixed::ZERO,
                        full,
                        faded(ORANGE, edge),
                        Fixed::ONE,
                    );
                }
            }
        }
        OrbitGoal::Beacon { x, y, range, .. } => {
            let point = chart.beacon(x, y);
            let (alpha, width) = match state {
                GoalState::Current => (255, Fixed::from_int(2)),
                GoalState::Done => (70, Fixed::ONE),
                GoalState::Ahead => (110, Fixed::ONE),
            };
            let color = faded(VIOLET, alpha);
            painter.arc(
                point,
                chart.length(i64::from(range)),
                Fixed::ZERO,
                full,
                color,
                width,
            );
            tiles.overlay(painter, 1, centered(point, 19, 17), alpha as u8);
        }
    }
}

fn paint_gauge(p: &mut PlayPainter<'_, '_>, y: i32, value: i32, full: i32, color: Color) {
    let at = Point::new(392, y);
    let start = Fixed::from_int(187);
    let sweep = Fixed::from_int(166);
    let radius = Fixed::from_int(48);
    p.arc(
        at,
        radius,
        start,
        start + sweep,
        faded(LINE, 83),
        Fixed::from_int(6),
    );
    let end = start + sweep * value.clamp(0, full) / full.max(1);
    if end > start {
        p.arc(at, radius, start, end, color, Fixed::from_int(6));
    }
    let hand = Point {
        x: at.x + Fixed::cos_deg(end) * radius,
        y: at.y + Fixed::sin_deg(end) * radius,
    };
    p.circle(hand, Fixed::from_int(3), BACKGROUND);
}

fn paint_map(chart: Chart, painter: &mut PlayPainter<'_, '_>, model: &OrbitModel, tiles: &Tiles) {
    for (x, y, side) in [
        (43, 102, 9),
        (33, 219, 5),
        (129, 60, 6),
        (273, 243, 7),
        (307, 138, 6),
        (76, 176, 4),
        (327, 62, 3),
        (139, 260, 6),
    ] {
        tiles.draw(painter, 2, Rect::new(x, y, side, side));
    }
    let center = map_center();
    for (radius, color) in [
        (CRASH_RADIUS, faded(ORANGE, 179)),
        (START_RADIUS, faded(LINE, 93)),
    ] {
        painter.arc(
            center,
            chart.length(radius),
            Fixed::ZERO,
            Fixed::from_int(360),
            color,
            Fixed::ONE,
        );
    }
    for (goal, state) in goal_states(model) {
        paint_goal(chart, painter, goal, state, tiles);
    }
    let disc = (chart.length(CRASH_RADIUS) * 2).to_int().max(1);
    for glow in [7, 4, 1] {
        painter.circle(center, Fixed::from_int(disc / 2 + glow), faded(ORANGE, 25));
    }
    tiles.draw(painter, 0, centered(center, disc, disc));
}

fn paint_readouts(p: &mut PlayPainter<'_, '_>, model: &OrbitModel, tiles: &Tiles) {
    p.fill(
        Rect::new(308, 34, 168, 215),
        faded(SPACE, 190),
        Fixed::from_int(11),
    );
    paint_gauge(
        p,
        127,
        model.fuel().to_fixed().to_int(),
        model.mission().fuel.into(),
        Color::rgb(146, 235, 185),
    );
    paint_gauge(p, 188, model.heat().to_fixed().to_int(), 100, ORANGE);
    tiles.draw(p, 8, Rect::new(358, 103, 15, 15));
    tiles.draw(p, 9, Rect::new(358, 164, 15, 15));
    p.line(
        Point::new(323, 192),
        Point::new(461, 192),
        faded(BACKGROUND, 147),
        Fixed::ONE,
    );
}

/// Draws `points` as one line, starting from `from`, inside `clip`.
fn polyline(
    paint: &mut PaintCtx<'_>,
    transform: Transform,
    clip: Rect,
    from: Option<Point>,
    points: impl Iterator<Item = Point>,
    color: Color,
    dashed: bool,
) {
    let mut previous = from;
    let mut dotted = false;
    for point in points {
        if let Some(from) = previous
            && !(dashed && dotted)
        {
            paint.draw_clipped(
                &DrawCommand::Line {
                    p1: from,
                    p2: point,
                    transform,
                    color,
                    width: if dashed {
                        Fixed::from_ratio(3, 2)
                    } else {
                        Fixed::ONE
                    },
                    opa: 255,
                },
                clip,
            );
        }
        dotted = !dotted;
        previous = Some(point);
    }
}

/// The past trail, the planned coast and the burn preview, cut to the
/// map window.
fn paint_tracks(chart: Chart, paint: &mut PaintCtx<'_>, transform: Transform, model: &OrbitModel) {
    let Some(clip) = transform
        .apply_rect_bbox(Rect::new(0, PAGE_TOP, 305, FOOTER_TOP - PAGE_TOP))
        .intersect(&paint.clip())
    else {
        return;
    };
    let craft = Some(chart.point(TrackPoint::from_point(model.body().position)));
    let trail = (0..model.trail_len())
        .filter_map(|index| model.trail(index))
        .map(|pt| chart.point(pt));
    polyline(paint, transform, clip, None, trail, ORANGE, false);
    let coast = model.coast().iter().map(|&pt| chart.point(pt));
    polyline(paint, transform, clip, craft, coast, COAST, false);
    if model.preview() {
        let aim = model.aim().iter().map(|&pt| chart.point(pt));
        polyline(paint, transform, clip, craft, aim, CYAN, true);
    }
}

/// The first slice-stack view faces up. The 48 camera headings advance
/// clockwise in screen coordinates, including across the zero angle.
pub(super) fn heading(dx: Fixed, dy: Fixed) -> u8 {
    if dx == Fixed::ZERO && dy == Fixed::ZERO {
        return 0;
    }
    let turns = Fixed::atan2(dx, -dy) * 24 / Fixed::PI;
    ((turns + Fixed::from_ratio(97, 2)).to_int() % 48) as u8
}

/// Follow the recorded thrust, which may point across or opposite the
/// trajectory. The next aim on the dial can already be somewhere else.
fn exhaust(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    craft: Point,
    velocity: Point,
    [dx, dy]: [Fixed; 2],
    t: Fixed,
) -> u8 {
    let pulse = Fixed::sin_deg(t * 180).max(Fixed::ZERO);
    let alpha = ((Fixed::ONE - t) * 255).to_int();
    let point = |along: Fixed, side: Fixed| {
        Point::new(
            craft.x + along * dx - side * dy,
            craft.y + along * dy + side * dx,
        )
    };
    let length = Fixed::from_int(19) + pulse * 10;
    let fold = (pulse * 4).round().to_int() as u8;
    if velocity.x * dx + velocity.y * dy > Fixed::HALF {
        // The two braking nozzles are mounted alongside the folded wings.
        for sign in [-1, 1] {
            let offset = (Fixed::from_int(8) - pulse * 2) * sign;
            let aft = Fixed::from_int(5);
            let port = Point::new(
                craft.x - velocity.x * aft - velocity.y * offset,
                craft.y - velocity.y * aft + velocity.x * offset,
            );
            let at = |r: Fixed| Point::new(port.x + dx * r, port.y + dy * r);
            let reach = length - Fixed::from_int(3);
            p.line(port, at(reach), faded(ORANGE, alpha), Fixed::from_int(3));
            p.line(
                port,
                at(reach - Fixed::from_int(2)),
                faded(PANEL, alpha),
                Fixed::from_ratio(3, 2),
            );
            tiles.overlay(p, 2, centered(at(reach), 12, 12), alpha as u8);
        }
        return fold;
    }
    let root = point(Fixed::from_int(5), Fixed::ZERO);
    let tip = point(length, Fixed::ZERO);
    p.line(root, tip, faded(ORANGE, alpha), Fixed::from_int(4));
    p.line(
        root,
        point(length - Fixed::from_int(3), Fixed::ZERO),
        faded(PANEL, alpha),
        Fixed::from_int(2),
    );
    tiles.overlay(p, 2, centered(tip, 16, 16), alpha as u8);
    for (s, delay) in [(-1, 0), (1, 1)] {
        let stray = (t * 2 + Fixed::from_ratio(delay, 2)).fract();
        let at = point(
            Fixed::from_int(13) + stray * 20,
            (Fixed::from_int(2) + stray * 6) * s,
        );
        p.circle(
            at,
            Fixed::from_ratio(5, 4),
            faded(ORANGE, ((Fixed::ONE - stray) * alpha).to_int()),
        );
    }
    fold
}

fn paint_craft(
    chart: Chart,
    painter: &mut PlayPainter<'_, '_>,
    model: &OrbitModel,
    sprite: &Shuttle,
    tiles: &Tiles,
) {
    for (index, &ink) in scope::PINS.iter().enumerate() {
        if let Some(mark) = model.node_mark(index) {
            painter.arc(
                chart.point(mark),
                Fixed::from_int(4),
                Fixed::ZERO,
                Fixed::from_int(360),
                ink,
                Fixed::from_ratio(3, 2),
            );
        }
    }
    let body = model.body();
    let craft = chart.point(TrackPoint::from_point(body.position));
    let speed = body.speed().max(crate::types::Fixed64::ONE);
    let ux = (body.velocity.x / speed).to_fixed();
    let uy = (body.velocity.y / speed).to_fixed();
    let mut fold = 0;
    if !model.status().terminal() {
        let angle = Fixed::from_int(i32::from(model.angle_degrees()));
        let (cosine, sine) = (Fixed::cos_deg(angle), Fixed::sin_deg(angle));
        let dx = ux * cosine - uy * sine;
        let dy = ux * sine + uy * cosine;
        let length = Fixed::from_int(15) + Fixed::from_int(i32::from(model.dv_tenths())) / 4;
        let tip = Point {
            x: craft.x + dx * length,
            y: craft.y + dy * length,
        };
        painter.line(craft, tip, CYAN, Fixed::from_ratio(3, 2));
        for wing in [-3, 3] {
            painter.line(
                tip,
                Point {
                    x: tip.x - dx * 5 - dy * wing,
                    y: tip.y - dy * 5 + dx * wing,
                },
                CYAN,
                Fixed::from_ratio(3, 2),
            );
        }
        if let Some((axis, t)) = model.exhaust() {
            fold = exhaust(painter, tiles, craft, Point::new(ux, uy), axis, t);
        }
    }
    let shadow = Point {
        x: craft.x + Fixed::from_int(2),
        y: craft.y + Fixed::from_int(2),
    };
    painter.circle(shadow, Fixed::from_int(10), faded(SPACE, 116));
    sprite.0.draw(
        painter,
        heading(ux, uy) + 48 * fold,
        centered(craft, 34, 34),
    );
}

/// A ring that grows from `from` by `grow` pixels as a flash plays and fades.
fn flash_ring(
    painter: &mut PlayPainter<'_, '_>,
    center: Point,
    played: Fixed,
    (from, grow): (i32, i32),
    color: Color,
) {
    let alpha = ((Fixed::ONE - played) * 255).to_int();
    painter.arc(
        center,
        Fixed::from_int(from) + played * grow,
        Fixed::ZERO,
        Fixed::from_int(360),
        faded(color, alpha),
        Fixed::from_int(2),
    );
}

/// The flash of the last burn, arrival, sample or crash.
fn paint_cue(chart: Chart, painter: &mut PlayPainter<'_, '_>, model: &OrbitModel) {
    let Some((cue, at, played)) = model.cue_flash() else {
        return;
    };
    let alpha = ((Fixed::ONE - played) * 255).to_int();
    let craft = chart.point(at);
    match cue {
        OrbitCue::Burn => {
            painter.disc(
                craft,
                Fixed::from_int(4) + played * 4,
                faded(ORANGE, alpha * 3 / 4),
            );
            flash_ring(painter, craft, played, (6, 18), ORANGE);
        }
        OrbitCue::Sample => {
            flash_ring(painter, craft, played, (6, 22), VIOLET);
            flash_ring(painter, craft, played, (3, 10), BACKGROUND);
        }
        OrbitCue::Crash => {
            painter.disc(craft, Fixed::from_int(6) + played * 10, faded(RED, alpha));
            flash_ring(painter, craft, played, (8, 24), RED);
        }
        OrbitCue::Arrive => {
            flash_ring(painter, craft, played, (6, 16), CYAN);
            match model.mission().goal(model.completed()) {
                Some(OrbitGoal::Band { min, max }) => {
                    for (radius, sign) in [(min, -1), (max, 1)] {
                        let radius = chart.length(i64::from(radius)) + played * 6 * sign;
                        painter.arc(
                            map_center(),
                            radius,
                            Fixed::ZERO,
                            Fixed::from_int(360),
                            faded(ORANGE, alpha),
                            Fixed::from_int(2),
                        );
                    }
                }
                Some(OrbitGoal::Beacon { x, y, range, .. }) => {
                    let reach = chart.length(i64::from(range)).to_int();
                    flash_ring(painter, chart.beacon(x, y), played, (reach, 12), VIOLET);
                }
                None => {}
            }
        }
    }
}

fn paint_plan(
    painter: &mut PlayPainter<'_, '_>,
    model: &OrbitModel,
    tiles: &Tiles,
    shuttle: &Shuttle,
) {
    painter.fill(
        Rect::new(316, 34, 161, 246),
        faded(SPACE, 218),
        Fixed::from_int(8),
    );
    painter.border(
        Rect::new(316, 34, 161, 246),
        faded(LINE, 72),
        Fixed::ONE,
        Fixed::from_int(8),
    );
    for (index, &ink) in scope::PINS.iter().enumerate() {
        let y = 54 + index as i32 * 44;
        let filled = model.queue(index).is_some();
        let rect = Rect::new(8, y, 299, 38);
        painter.fill(
            rect,
            if filled {
                faded(DEEP, 235)
            } else {
                faded(SPACE, 175)
            },
            Fixed::from_int(7),
        );
        painter.border(
            rect,
            if filled { ink } else { faded(LINE, 85) },
            Fixed::ONE,
            Fixed::from_int(7),
        );
        let center = Point::new(24, y + 19);
        if filled {
            painter.circle(center, Fixed::from_int(4), ink);
        } else {
            painter.arc(
                center,
                Fixed::from_int(4),
                Fixed::ZERO,
                Fixed::from_int(360),
                faded(LINE, 146),
                Fixed::ONE,
            );
        }
    }
    scope::plan(painter, model, tiles, shuttle);
    // Fuel now, with the part the planned nodes will burn in orange.
    let full = i32::from(model.mission().fuel).max(1);
    let width = |fuel: crate::types::Fixed64| 146 * fuel.to_fixed().to_int().clamp(0, full) / full;
    let now = width(model.fuel());
    let planned = crate::types::Fixed64::from_ratio(model.planned_fuel().into(), 10);
    let after = width(model.fuel() - planned);
    painter.fill(Rect::new(326, 146, 146, 4), DEEP, Fixed::ZERO);
    painter.fill(Rect::new(326, 146, after, 4), CYAN, Fixed::ZERO);
    painter.fill(
        Rect::new(326 + after, 146, now - after, 4),
        ORANGE,
        Fixed::ZERO,
    );
}

fn paint_chart(
    painter: &mut PlayPainter<'_, '_>,
    model: &OrbitModel,
    rect: Rect,
    radius: bool,
    color: Color,
    max: i32,
) {
    painter.fill(rect, faded(SPACE, 198), Fixed::from_int(7));
    painter.border(rect, faded(LINE, 108), Fixed::ONE, Fixed::from_int(7));
    let rect = rect.inset_uniform(Fixed::from_int(6));
    for stripe in 1..6 {
        let x = rect.x + rect.w * stripe / 6;
        painter.line(
            Point::new(x, rect.y),
            Point::new(x, rect.y + rect.h),
            faded(LINE, 38),
            Fixed::ONE,
        );
    }
    for i in 1..4 {
        let y = rect.y + rect.h * i / 4;
        painter.line(
            Point::new(rect.x, y),
            Point::new(rect.x + rect.w, y),
            faded(LINE, 33),
            Fixed::ONE,
        );
    }
    let level = |tenths: i32| {
        rect.y + rect.h - rect.h * Fixed::from_int(tenths.clamp(0, max * 10)) / (max * 10)
    };
    let rule = |painter: &mut PlayPainter<'_, '_>, tenths: i32, color: Color| {
        let line = Rect {
            x: rect.x,
            y: level(tenths),
            w: rect.w,
            h: Fixed::ONE,
        };
        painter.fill(line, color, Fixed::ZERO);
    };
    for (goal, state) in goal_states(model) {
        let alpha = if state == GoalState::Current { 60 } else { 22 };
        match goal {
            OrbitGoal::Band { min, max } if radius => {
                let (top, bottom) = (level(i32::from(max) * 10), level(i32::from(min) * 10));
                painter.fill(
                    Rect {
                        x: rect.x,
                        y: top,
                        w: rect.w,
                        h: bottom - top,
                    },
                    faded(ORANGE, alpha),
                    Fixed::ZERO,
                );
            }
            OrbitGoal::Beacon { x, y, .. } if radius => {
                let distance = crate::types::Fixed64::from_int(
                    i64::from(x) * i64::from(x) + i64::from(y) * i64::from(y),
                )
                .sqrt();
                let tenths = (distance * 10).to_int() as i32;
                rule(painter, tenths, faded(VIOLET, alpha * 3));
            }
            OrbitGoal::Beacon { max_speed, .. } => {
                let tenths = i32::from(max_speed) * 10;
                rule(painter, tenths, faded(VIOLET, alpha * 3));
            }
            OrbitGoal::Band { .. } => {}
        }
    }

    let len = model.telemetry_len();
    let mut previous = None;
    for index in 0..len {
        let Some(sample) = model.telemetry(index) else {
            continue;
        };
        let tenths = if radius {
            sample.radius_tenths
        } else {
            sample.speed_tenths
        };
        let point = Point {
            x: rect.x + rect.w * Fixed::from_int(index as i32) / (MAX_TELEMETRY as i32 - 1),
            y: level(i32::from(tenths)),
        };
        if let Some(from) = previous {
            painter.line(from, point, color, Fixed::from_ratio(3, 2));
        }
        previous = Some(point);
    }
    if let Some(at) = previous {
        painter.disc(at, Fixed::from_int(3), color);
    }
}

fn paint_record(painter: &mut PlayPainter<'_, '_>, model: &OrbitModel, tiles: &Tiles) {
    paint_chart(
        painter,
        model,
        Rect::new(10, 52, 320, 96),
        true,
        ORANGE,
        160,
    );
    paint_chart(
        painter,
        model,
        Rect::new(10, 172, 320, 104),
        false,
        CYAN,
        60,
    );
    let diary = Rect::new(340, 34, 134, 244);
    painter.fill(diary, faded(SPACE, 211), Fixed::from_int(7));
    painter.border(diary, faded(LINE, 108), Fixed::ONE, Fixed::from_int(7));
    for y in [55, 248] {
        painter.line(
            Point::new(348, y),
            Point::new(465, y),
            faded(LINE, 90),
            Fixed::ONE,
        );
    }
    if model.trail_len() > 1 {
        let route = (0..model.trail_len()).filter_map(|i| model.trail(i));
        let lens = Scope::fit(Point::new(407, 206), 33, route.clone());
        lens.trace(painter, route, ORANGE);
        tiles.draw(painter, 0, Rect::new(399, 198, 16, 16));
        painter.circle(
            lens.project(TrackPoint::from_point(model.body().position)),
            Fixed::from_int(3),
            CYAN,
        );
    } else {
        tiles.draw(painter, 1, Rect::new(384, 185, 46, 40));
    }
}

#[crate::view(component = OrbitSurface, name = "OrbitSurface", priority = 60)]
pub(super) fn surface_render(
    sky: res!(Backdrop),
    tiles: res!(Tiles),
    shuttle: res!(Shuttle),
    model: model!(
        component.model,
        watch(
            page,
            modal,
            status,
            preview,
            dv_tenths,
            angle_degrees,
            course_revision
        )
    ),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    paint_shell(&mut painter, &sky, model.page() == OrbitPage::Map);
    match model.page() {
        OrbitPage::Map => {
            let chart = Chart::fit(model);
            paint_map(chart, &mut painter, model, &tiles);
            paint_tracks(chart, paint, transform, model);
            let mut painter = PlayPainter::new(paint, transform);
            paint_cue(chart, &mut painter, model);
            paint_craft(chart, &mut painter, model, &shuttle, &tiles);
            paint_readouts(&mut painter, model, &tiles);
        }
        OrbitPage::Plan => paint_plan(&mut painter, model, &tiles, &shuttle),
        OrbitPage::Record => paint_record(&mut painter, model, &tiles),
    }
}

/// The flight log uses the actual trail. Leave a ship's half-width of
/// margin past the most distant point, even when the orbit was lost.
fn paint_log(
    p: &mut PlayPainter<'_, '_>,
    model: &OrbitModel,
    sky: &Backdrop,
    tiles: &Tiles,
    shuttle: &Shuttle,
) {
    let window = Rect::new(285, 102, 140, 110);
    sky.region(p, Rect::new(208, 117, 140, 103), window);
    let body = model.body();
    let end = TrackPoint::from_point(body.position);
    let route = (0..model.trail_len())
        .filter_map(|i| model.trail(i))
        .chain(core::iter::once(end));
    let center = Point::new(355, 157);
    let lens = Scope::fit(center, 38, route.clone());
    lens.trace(p, route, CYAN);
    tiles.draw(p, 0, centered(center, 21, 21));
    let craft = lens.project(end);
    if let Some((_, _, played)) = model.cue_flash() {
        flash_ring(p, craft, played, (3, 10), VIOLET);
    }
    let nose = heading(body.velocity.x.to_fixed(), body.velocity.y.to_fixed());
    shuttle.0.draw(p, nose, centered(craft, 20, 20));
    p.border(
        window,
        faded(BACKGROUND, 192),
        Fixed::ONE,
        Fixed::from_int(3),
    );
    if model.status() == OrbitStatus::Won {
        for index in 0..MISSION_COUNT {
            let point = Point::new(67 + index as i32 * 27, 193);
            if model.cleared & (1 << index) != 0 {
                tiles.draw(p, 2, centered(point, 24, 24));
            } else {
                p.circle(point, Fixed::from_int(3), LINE);
            }
        }
    }
}

#[crate::view(
    component = OrbitModalSurface,
    name = "OrbitModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    model: model!(component.model, watch(modal, visual_revision)),
    sky: res!(Backdrop),
    panel: res!(PanelArt),
    tiles: res!(Tiles),
    shuttle: res!(Shuttle),
    paint: paint!(),
) {
    if model.modal() == OrbitModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(12, 20, 30, 220),
        Fixed::ZERO,
    );
    panel.draw_at(paint, Rect::new(23, 38, 434, 244), transform);
    let mut p = PlayPainter::new(paint, transform);
    p.line(
        Point::new(51, 87),
        Point::new(429, 87),
        faded(BACKGROUND, 137),
        Fixed::ONE,
    );
    match model.modal() {
        OrbitModal::Result => paint_log(&mut p, model, &sky, &tiles, &shuttle),
        OrbitModal::Brief => {
            super::keys::stamp(&mut p, &tiles, model.mission, Point::new(377, 151), false)
        }
        OrbitModal::Confirm(next) => {
            super::keys::stamp(&mut p, &tiles, model.mission, Point::new(131, 168), false);
            p.line(
                Point::new(201, 168),
                Point::new(273, 168),
                ORANGE,
                Fixed::ONE,
            );
            tiles.draw(&mut p, 2, Rect::new(230, 158, 20, 20));
            super::keys::stamp(&mut p, &tiles, next, Point::new(349, 168), false);
        }
        OrbitModal::None | OrbitModal::Missions => {}
    }
}
