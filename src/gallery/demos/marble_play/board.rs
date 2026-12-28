use super::art;
use super::painter::BoardPainter;
use super::style::{color, mix};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::marble::{Field, MarbleModel, ORIGIN_Y, Page, Theme, Vec2};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::types::{Fixed64, Transform};
use crate::ui::ComputedRect;

pub(super) fn floor_y(field: Field) -> i32 {
    field.bottom() as i32 + 2 - ORIGIN_Y
}
pub(super) fn beat_x(field: Field) -> i32 {
    field.width / 2 - 70
}
pub(super) fn compass_x(field: Field) -> i32 {
    field.width - 45
}

pub(super) fn selection_width(id: u32) -> u8 {
    (4 + id.min(12)) as u8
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

pub(super) fn paint_play_board(
    painter: &mut BoardPainter<'_, '_>,
    model: &MarbleModel,
    theme: Theme,
) {
    let field = model.field;
    let rows = Rows(painter.visible_rows());
    painter.fill(
        Rect::new(0, 0, field.width, field.height),
        color(theme.bg),
        Fixed::ZERO,
    );
    art::grid(painter, rows, field, model.page == Page::Edit);
    if rows.contains(7, 13) {
        for slot in 0..model.ball_count() {
            painter.circle(
                Point::new(18 + slot as i32 * 7, 10),
                Fixed::from_int(2),
                super::style::TEXT,
            );
        }
        paint_transport(painter, model, theme);
    }
    if rows.contains(2, 34) {
        paint_gravity_direction(painter, model, theme);
    }
    art::rails(painter, rows, field);
    let floor = floor_y(field);
    if rows.contains(floor, floor + 2) {
        painter.fill(
            Rect::new(30, floor, field.width - 60, 2),
            mix(
                theme.bg,
                theme.accent,
                Fixed::from_ratio(35, 100) + model.flash.to_fixed() * Fixed::from_ratio(5, 10),
            ),
            Fixed::ONE,
        );
    }
    for ring in model.rings.iter().flatten() {
        let center = point(ring.pos, ORIGIN_Y);
        let radius = ring.radius.to_fixed();
        if rows.overlaps(center.y - radius, center.y + radius) {
            let intensity = (Fixed64::from_int(234) - ring.age * Fixed64::from_int(420))
                .to_int()
                .clamp(0, 255) as u8;
            rim(
                painter,
                center,
                radius,
                color(ring.color).scale_alpha(intensity),
            );
        }
    }
    for (slot, pad) in model.pads.iter().enumerate() {
        let Some(pad) = pad else { continue };
        let pulse = if model.feedback {
            Fixed64::ONE + pad.pulse * Fixed64::from_ratio(75, 1_000)
        } else {
            Fixed64::ONE
        };
        let radius = (pad.radius * pulse).to_fixed();
        let center = point(pad.pos, ORIGIN_Y);
        let reach = radius + Fixed::from_int(6);
        if !rows.overlaps(center.y - reach, center.y + reach) {
            continue;
        }
        let face = color(pad.color);
        art::pad(painter, center, radius, pad.color);
        if slot == model.selected {
            let light = face.blend_with(Color::rgb(255, 255, 255), Fixed::from_ratio(65, 100));
            let id_width = i32::from(selection_width(pad.id));
            painter.fill(
                Rect::new(
                    center.x - Fixed::from_int(id_width / 2),
                    center.y - Fixed::ONE,
                    id_width,
                    2,
                ),
                Color::rgb(255, 255, 255),
                Fixed::ONE,
            );
            let offset = radius + Fixed::from_int(4);
            for side in [-1, 1] {
                let x = center.x + offset * side;
                painter.fill(
                    Rect::new(x - Fixed::ONE, center.y - Fixed::from_int(4), 2, 8),
                    light,
                    Fixed::ONE,
                );
                let tip = x - Fixed::ONE * side;
                for y in [center.y - Fixed::from_int(7), center.y + Fixed::from_int(4)] {
                    painter.fill(Rect::new(tip - Fixed::ONE, y, 2, 3), light, Fixed::ONE);
                }
            }
        }
    }
    for ball in model.balls.iter().flatten() {
        if model.trails {
            for (index, from) in ball.trail[..ball.trail_len].iter().enumerate() {
                let next = ball.trail[..ball.trail_len]
                    .get(index + 1)
                    .copied()
                    .unwrap_or(ball.pos);
                let a = point(*from, ORIGIN_Y);
                let b = point(next, ORIGIN_Y);
                let extent = Fixed::from_int(2);
                if rows.overlaps(a.y.min(b.y) - extent, a.y.max(b.y) + extent) {
                    stroke(
                        painter,
                        a,
                        b,
                        color(ball.color).scale_alpha((26 + index * 20) as u8),
                        Fixed::from_ratio(6 + index as i32, 4),
                    );
                }
            }
        }
        let center = point(ball.pos, ORIGIN_Y);
        let radius = Fixed::from_int(8);
        if !rows.overlaps(center.y - radius, center.y + radius) {
            continue;
        }
        art::marble(painter, center, ball.color);
    }
    for particle in model.particles.iter().flatten() {
        let center = point(particle.pos, ORIGIN_Y);
        if rows.overlaps(center.y - Fixed::ONE, center.y + Fixed::ONE) {
            painter.circle(center, Fixed::ONE, color(particle.color).scale_alpha(220));
        }
    }
}

fn paint_transport(painter: &mut BoardPainter<'_, '_>, model: &MarbleModel, theme: Theme) {
    let active = model.transport_beat();
    for beat in 0..16 {
        let emphasized = beat % 4 == 0;
        let color = if beat == active {
            if model.recording {
                super::style::ALERT
            } else {
                color(theme.accent)
            }
        } else if model.looping {
            color(theme.accent).scale_alpha(if emphasized { 90 } else { 55 })
        } else {
            mix(
                theme.bg,
                theme.accent,
                Fixed::from_ratio(if emphasized { 30 } else { 16 }, 100),
            )
        };
        painter.circle(
            Point::new(beat_x(model.field) + beat as i32 * 7, 10),
            if beat == active {
                Fixed::from_ratio(3, 2)
            } else {
                Fixed::from_ratio(3, 4)
            },
            color,
        );
    }
}

fn paint_gravity_direction(painter: &mut BoardPainter<'_, '_>, model: &MarbleModel, theme: Theme) {
    let center = Point::new(compass_x(model.field), 18);
    painter.circle(
        center,
        Fixed::from_int(15),
        mix(theme.bg, theme.panel, Fixed::from_ratio(55, 100)),
    );
    rim(
        painter,
        center,
        Fixed::from_int(15),
        mix(theme.bg, theme.accent, Fixed::from_ratio(55, 100)),
    );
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
    model: model!(
        component.model,
        watch(
            viewport, page, scene, gravity, recording, looping, ball_count
        )
    ),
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
    paint_play_board(&mut painter, model, model.theme());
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
