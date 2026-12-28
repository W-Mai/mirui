use super::art::{self, Artwork};
use super::painter::BoardPainter;
use super::style::{ACTIVE, CONTROL, TEXT, color};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::marble::{
    Field, MarbleModel, NOTE_TIME, ORIGIN_Y, Page, RIPPLE_TIME, Vec2,
};
use crate::input::event::press::{PressCancelled, Pressed, Released};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::types::{Fixed64, Transform};
use crate::ui::ComputedRect;

pub(super) fn compass_x(field: Field) -> i32 {
    field.width / 2
}

#[crate::component]
pub(super) struct MarbleBoard {
    pub(super) model: model!(MarbleModel),
}

fn point(value: Vec2, y_offset: i32) -> Point {
    Point {
        x: value.x.to_fixed(),
        y: value.y.to_fixed() - Fixed::from_int(y_offset),
    }
}

/// Each strip replays this view. Skip whole off-strip objects before preparing
/// colours or issuing any draw commands, including the outer pulse and shadow.
#[derive(Clone, Copy)]
pub(super) struct Rows(Option<(Fixed, Fixed)>);

impl Rows {
    fn overlaps(self, top: Fixed, bottom: Fixed) -> bool {
        self.0.is_none_or(|(a, b)| bottom >= a && top <= b)
    }

    pub(super) fn contains(self, top: i32, bottom: i32) -> bool {
        self.overlaps(Fixed::from_int(top), Fixed::from_int(bottom))
    }
}

fn rim(p: &mut BoardPainter<'_, '_>, center: Point, radius: Fixed, ink: Color) {
    let size = radius + radius;
    p.border(
        Rect::new(center.x - radius, center.y - radius, size, size),
        ink,
        Fixed::ONE,
        radius,
    );
}

/// Short, moving strokes only. Overlapping round marks keep the trail and the
/// gravity needle continuous without diagonal line or path support.
fn stroke(p: &mut BoardPainter<'_, '_>, a: Point, b: Point, ink: Color, width: Fixed) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let count = dx.abs().max(dy.abs()).ceil().to_int().clamp(1, 16);
    let step_x = dx / Fixed::from_int(count);
    let step_y = dy / Fixed::from_int(count);
    let radius = width / Fixed::from_int(2);
    let mut at = a;
    for _ in 0..count {
        p.circle(at, radius, ink);
        at.x += step_x;
        at.y += step_y;
    }
}

// Contact and release use a damped response sampled in time, independent of
// the frame rate. Positive values compress along the impact normal.
fn compression(pulse: Fixed, held: bool) -> Fixed {
    if held {
        return Fixed::ONE;
    }
    const RESPONSE: [i32; 11] = [0, 0, -6, 0, 15, 10, -36, -14, 60, 100, 86];
    let position = pulse * 10;
    let i = position.to_int().clamp(0, 9) as usize;
    let t = position - Fixed::from_int(i as i32);
    let ease = t * t * (Fixed::from_int(3) - t * 2);
    (Fixed::from_int(RESPONSE[i]) + ease * (RESPONSE[i + 1] - RESPONSE[i])) / 100
}

pub(super) fn paint_play_board(
    painter: &mut BoardPainter<'_, '_>,
    model: &MarbleModel,
    art: &Artwork,
) {
    let field = model.field;
    let rows = Rows(painter.visible_rows());
    if model.page == Page::Edit {
        art::grid(painter, rows, field);
    }
    art.rails(painter, rows, field);
    for ring in model.rings.iter().flatten() {
        let center = point(ring.pos, ORIGIN_Y);
        let radius = ring.radius.to_fixed();
        if rows.overlaps(center.y - radius, center.y + radius) {
            let t = (ring.age / RIPPLE_TIME).to_fixed();
            let fade = (Fixed::ONE - t * t).max(Fixed::ZERO);
            painter.overlay(
                &art.controls,
                Rect::new(0, 92, 72, 72),
                art::square(center, radius),
                (fade * 255).to_int() as u8,
            );
        }
    }
    for (slot, pad) in model.pads.iter().enumerate() {
        let Some(pad) = pad else { continue };
        let r = (pad.radius * field.unit).to_fixed();
        let c = point(pad.pos, ORIGIN_Y);
        if !rows.overlaps(c.y - r * 2, c.y + r * 2) {
            continue;
        }
        let held = model.held_pad() == Some(slot);
        let press = if model.feedback || held {
            compression(pad.pulse.to_fixed(), held)
        } else {
            Fixed::ZERO
        };
        let (nx, ny, gain) = model.impacts[slot];
        let x = Fixed::from_ratio(i32::from(nx), 100);
        let y = Fixed::from_ratio(i32::from(ny), 100);
        let intensity = if held {
            Fixed::ONE
        } else {
            Fixed::from_ratio(i32::from(gain), 255)
        };
        let depth = r * press * intensity / if held { 6 } else { 12 };
        let rx = r + depth * (Fixed::ONE - x.abs() * 3) / 2;
        let ry = r + depth * (Fixed::ONE - y.abs() * 3) / 2;
        let mid = Point {
            x: c.x - depth * x / 2,
            y: c.y - depth * y / 2,
        };
        let shadow = Point {
            x: c.x,
            y: c.y + r / 4,
        };
        art.shadow(painter, shadow, r * 3 / 2, 212);
        let area = Rect::new(mid.x - rx, mid.y - ry, rx * 2, ry * 2);
        art.pad(painter, area, pad.color);
        // A shaded indentation just inside the contact point. Keeping it
        // inside the compressed silhouette avoids needing a per-frame mask.
        if press > Fixed::ZERO {
            let at = Point {
                x: mid.x + rx * x * 7 / 10,
                y: mid.y + ry * y * 7 / 10,
            };
            let dent = art::square(at, rx.min(ry) * 3 / 10);
            painter.overlay(
                &art.controls,
                Rect::new(160, 116, 32, 32),
                dent,
                (press * intensity * 255).to_int() as u8,
            );
        }
        if model.page == Page::Edit {
            let selected = slot == model.selected;
            if selected {
                rim(painter, c, r + Fixed::from_int(4), ACTIVE);
                rim(painter, c, r + Fixed::from_int(3), CONTROL);
            }
            let label = Point { x: c.x, y: c.y + r };
            painter.circle(
                label,
                Fixed::from_int(9),
                if selected { ACTIVE } else { TEXT },
            );
            art::letter(painter, label, pad.letter);
        }
    }
    let br = field.ball_radius().to_fixed();
    for ball in model.balls.iter().flatten() {
        if model.trails {
            let trail = &ball.trail[..ball.trail_len];
            for (i, from) in trail.iter().enumerate() {
                let a = point(*from, ORIGIN_Y);
                let b = point(trail.get(i + 1).copied().unwrap_or(ball.pos), ORIGIN_Y);
                if rows.overlaps(a.y.min(b.y) - br, a.y.max(b.y) + br) {
                    let size = br * Fixed::from_ratio(3 + i as i32 * 2, 9);
                    stroke(
                        painter,
                        a,
                        b,
                        Color::rgba(255, 255, 255, 8 + i as u8 * 6),
                        size,
                    );
                }
            }
        }
        let c = point(ball.pos, ORIGIN_Y);
        if rows.overlaps(c.y - br * 2, c.y + br * 3) {
            art.marble(painter, c, br);
        }
    }
    for particle in model.particles.iter().flatten() {
        let c = point(particle.pos, ORIGIN_Y);
        if !rows.overlaps(c.y - Fixed::from_int(10), c.y + Fixed::from_int(10)) {
            continue;
        }
        let age = particle.age.to_fixed();
        let t = (age * 10)
            .min(Fixed::ONE)
            .min(((NOTE_TIME.to_fixed() - age) * 8).max(Fixed::ZERO));
        let src = match particle.kind {
            0 => Rect::new(72, 92, 24, 24),
            1 => Rect::new(96, 92, 24, 24),
            2 => Rect::new(120, 92, 12, 12),
            _ => Rect::new(132, 92, 12, 12),
        };
        let r =
            field.unit.to_fixed() * (if particle.kind < 2 { 4 } else { 2 }) * (Fixed::HALF + t / 2);
        painter.overlay(
            &art.controls,
            src,
            art::square(c, r),
            (t * 255).to_int() as u8,
        );
    }
    if rows.contains(0, 40) && (model.tilt != Vec2::default() || model.target != Vec2::default()) {
        paint_gravity_direction(painter, model);
    }
}

fn paint_gravity_direction(painter: &mut BoardPainter<'_, '_>, model: &MarbleModel) {
    let theme = model.theme();
    let center = Point::new(compass_x(model.field), 18);
    painter.circle(center, Fixed::from_int(15), Color::rgba(255, 255, 255, 220));
    let target = Vec2 {
        x: model.target.x * Fixed64::from_int(190),
        y: model.gravity * Fixed64::from_int(150) + model.target.y * Fixed64::from_int(200),
    };
    let actual = Vec2 {
        x: model.tilt.x * Fixed64::from_int(190),
        y: model.gravity * Fixed64::from_int(150) + model.tilt.y * Fixed64::from_int(200),
    };
    paint_gravity_arrow(
        painter,
        center,
        target,
        Fixed::from_int(12),
        color(theme.accent).scale_alpha(110),
        Fixed::ONE,
        false,
    );
    paint_gravity_arrow(
        painter,
        center,
        actual,
        Fixed::from_int(9),
        color(theme.accent),
        Fixed::from_ratio(3, 2),
        true,
    );
    painter.circle(center, Fixed::from_int(2), color(theme.accent));
}

fn paint_gravity_arrow(
    painter: &mut BoardPainter<'_, '_>,
    center: Point,
    vector: Vec2,
    length: Fixed,
    color: Color,
    width: Fixed,
    arrowhead: bool,
) {
    let magnitude = (vector.x * vector.x + vector.y * vector.y).sqrt();
    if magnitude <= Fixed64::from_ratio(1, 1_000) {
        return;
    }
    let dx = (vector.x / magnitude).to_fixed();
    let dy = (vector.y / magnitude).to_fixed();
    let end = Point {
        x: center.x + dx * length,
        y: center.y + dy * length,
    };
    stroke(painter, center, end, color, width);
    if arrowhead {
        let back = Fixed::from_int(3);
        let side = Fixed::from_int(2);
        let base = Point {
            x: end.x - dx * back,
            y: end.y - dy * back,
        };
        stroke(
            painter,
            end,
            Point {
                x: base.x - dy * side,
                y: base.y + dx * side,
            },
            color,
            width,
        );
        stroke(
            painter,
            end,
            Point {
                x: base.x + dy * side,
                y: base.y - dx * side,
            },
            color,
            width,
        );
    } else {
        painter.circle(end, Fixed::from_ratio(3, 2), color);
    }
}

#[crate::view(component = MarbleBoard, name = "MarbleBoard", priority = 60)]
pub(super) fn board_render(
    model: model!(component.model, watch(viewport, page, scene, gravity)),
    art: res!(Artwork),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(
        paint.rect(),
        paint.transform(),
        model.field.width,
        model.field.height,
    );
    let mut painter = BoardPainter::new(paint, transform);
    paint_play_board(&mut painter, model, &art);
}

pub(super) fn event_point(field: Field, rect: Rect, x: Fixed, y: Fixed) -> Option<Vec2> {
    let fit = fit_logical_canvas(rect, Transform::IDENTITY, field.width, field.height);
    if fit.m00 <= Fixed::ZERO {
        return None;
    }
    let local_x = (x - fit.tx) / fit.m00;
    let local_y = (y - fit.ty) / fit.m11 + Fixed::from_int(ORIGIN_Y);
    Some(Vec2 {
        x: Fixed64::from_fixed(local_x),
        y: Fixed64::from_fixed(local_y),
    })
}

pub(super) fn board_tap(board: &MarbleBoard, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(point) = event_point(board.model.field(), rect, x, y) else {
        return false;
    };
    board.model.tap_board(point);
    true
}

pub(super) fn board_drag_start(board: &MarbleBoard, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(point) = event_point(board.model.field(), rect, x, y) else {
        return false;
    };
    board.model.begin_board_drag(point);
    true
}

pub(super) fn board_drag_move(board: &MarbleBoard, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(point) = event_point(board.model.field(), rect, x, y) else {
        return false;
    };
    board.model.move_board_drag(point);
    true
}

pub(super) fn board_drag_end(board: &MarbleBoard, cancelled: bool) -> bool {
    board.model.end_board_drag(cancelled);
    true
}

#[compose]
pub(super) fn marble_play_page(model: model!(MarbleModel)) -> Entity {
    ui! {
        View (
            id: "marble_play_board",
            frame: Dimension::FULL
        ) [
            MarbleBoard {
                model: model.clone(),
            },
            super::motion::BoardDamage::default(),
            TouchAction::None,
        ]
            on Pressed(|event: event!(Pressed), entity: entity!(), rows: query!(MarbleBoard, ComputedRect)| {
                if let Some((board, rect)) = rows.get(entity)
                    && let Some(point) = event_point(
                        board.model.field(),
                        rect.0,
                        event.x,
                        event.y,
                    )
                {
                    board.model.press_board(point);
                }
            })
            on Released(|_event: event!(Released), entity: entity!(), rows: query!(MarbleBoard)| {
                if let Some(board) = rows.get(entity) {
                    board.model.end_board_drag(false);
                }
            })
            on PressCancelled(|_event: event!(PressCancelled), entity: entity!(), rows: query!(MarbleBoard)| {
                if let Some(board) = rows.get(entity) {
                    board.model.end_board_drag(true);
                }
            })
            on Tap(|event: event!(Tap), rows: query!(MarbleBoard, ComputedRect)| {
                let Some((board, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                board_tap(board, rect, event.x, event.y)
            })
            on DragStart(|event: event!(DragStart), rows: query!(MarbleBoard, ComputedRect)| {
                let Some((board, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                board_drag_start(board, rect, event.x, event.y)
            })
            on DragMove(|event: event!(DragMove), rows: query!(MarbleBoard, ComputedRect)| {
                let Some((board, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                board_drag_move(board, rect, event.x, event.y)
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(MarbleBoard)| {
                let Some(board) = rows.get(event.target) else {
                    return false;
                };
                board_drag_end(board, false)
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(MarbleBoard)| {
                let Some(board) = rows.get(event.target) else {
                    return false;
                };
                board_drag_end(board, true)
            })
    }
}
