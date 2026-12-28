use super::style::{ACCENT, HINT, LIGHT};
use crate::core::model::ModelHandle;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered};
use crate::gallery::play::lumen::{BeamStatus, GridPoint, LumenModel, MirrorOrientation};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::ComputedRect;

use crate::types::Transform;

/// The board's own size; the view scales it to its box.
pub(super) const BOARD_WIDTH: i32 = 378;
pub(super) const BOARD_HEIGHT: i32 = 272;
/// Distance between cell centres.
const PITCH: i32 = 52;
/// Centre of the top-left cell.
const ORIGIN: (i32, i32) = (33, 32);

#[crate::component]
pub(super) struct LumenBoard {
    pub(super) model: model!(LumenModel),
}

pub(super) fn cell_center(point: GridPoint) -> Point {
    Point::new(
        ORIGIN.0 + i32::from(point.x) * PITCH,
        ORIGIN.1 + i32::from(point.y) * PITCH,
    )
}

/// A square of `half` pixels each way around `center`.
fn square(center: Point, half: i32) -> Rect {
    Rect::new(
        center.x - Fixed::from_int(half),
        center.y - Fixed::from_int(half),
        half * 2,
        half * 2,
    )
}

fn between(from: Point, to: Point, fraction: Fixed) -> Point {
    Point {
        x: from.x + (to.x - from.x) * fraction,
        y: from.y + (to.y - from.y) * fraction,
    }
}

/// Opacity that fades out as `progress` runs from 0 to 1.
fn fading(progress: Fixed, full: i32) -> u8 {
    (Fixed::from_int(full) * (Fixed::ONE - progress))
        .to_int()
        .clamp(0, 255) as u8
}

/// How far the beam front has run past `cell`, in segments; `None` while it
/// has not reached it.
fn past(points: &[GridPoint], cell: GridPoint, front: Fixed) -> Option<Fixed> {
    let reached = Fixed::from_int(points.iter().position(|point| *point == cell)? as i32);
    (front >= reached).then_some(front - reached)
}

/// The angle of a mirror line in degrees; `/` points up to the right.
fn mirror_angle(orientation: MirrorOrientation) -> Fixed {
    match orientation {
        MirrorOrientation::Slash => Fixed::from_int(-45),
        MirrorOrientation::Backslash => Fixed::from_int(45),
    }
}

const PULSES: [u16; 3] = [0, 21845, 43690];
const RED: Color = Color::rgb(239, 0, 58);

/// A glint has a head and a tapered wake. The wake fits inside one tile,
/// so only the last bend can be between them. It never cuts a corner or
/// reappears at the receiver when the next pulse leaves the source.
#[derive(Clone, Copy)]
pub(super) struct Pulse {
    pub(super) tip: Point,
    pub(super) tail: Point,
    pub(super) bend: Option<Point>,
    axis: (i8, i8),
}

pub(super) fn pulse(points: &[GridPoint], front: Fixed) -> Option<Pulse> {
    let segments = points.len().checked_sub(1).filter(|&n| n != 0)?;
    let i = (front.to_int() as usize).min(segments - 1);
    let head = points[i + 1];
    let base = points[i];
    let axis = (head.x - base.x, head.y - base.y);
    let progress = front - Fixed::from_int(i as i32);
    let here = cell_center(base);
    let tip = between(here, cell_center(head), progress);
    let length = Fixed::from_ratio(16, PITCH);
    let (tail, bend) = if progress >= length {
        (between(here, cell_center(head), progress - length), None)
    } else if i == 0 {
        (here, None)
    } else {
        let last = points[i - 1];
        let corner = (base.x - last.x, base.y - last.y) != axis;
        (
            between(here, cell_center(last), length - progress),
            corner.then_some(here),
        )
    };
    Some(Pulse {
        tip,
        tail,
        bend,
        axis,
    })
}

impl Pulse {
    fn bounds(self) -> Rect {
        let mut bounds = square(self.tip, 9).union(&square(self.tail, 4));
        if let Some(at) = self.bend {
            bounds = bounds.union(&square(at, 12));
        }
        bounds
    }

    fn paint(self, p: &mut PlayPainter<'_, '_>) {
        if !p.visible(self.bounds()) {
            return;
        }
        let (dx, dy) = (i32::from(self.axis.0), i32::from(self.axis.1));
        let edge = self.bend.unwrap_or(self.tail);
        for (width, alpha) in [(5, 121), (3, 238)] {
            if let Some(at) = self.bend {
                p.line(
                    self.tail,
                    at,
                    Color::rgba(255, 211, 123, alpha),
                    Fixed::from_int(width),
                );
            }
            p.line(
                edge,
                self.tip,
                Color::rgba(255, 245, 204, alpha),
                Fixed::from_int(width),
            );
        }
        if let Some(joint) = self.bend {
            let fade = ((joint.x - self.tail.x).abs() + (joint.y - self.tail.y).abs()) / 16;
            let alpha = (fade * 245).to_int().clamp(0, 245) as u8;
            p.circle(
                joint,
                Fixed::from_int(8),
                Color::rgba(193, 245, 255, alpha / 2),
            );
            for side in [-1, 1] {
                let reach = Fixed::from_int(side) * (Fixed::from_int(6) + fade * 4);
                let tangent_x = dx + (joint.x - self.tail.x).round().to_int().signum();
                let tangent_y = dy + (joint.y - self.tail.y).round().to_int().signum();
                let offset = Point::new(joint.x + reach * tangent_x, joint.y + reach * tangent_y);
                p.line(joint, offset, Color::rgba(221, 255, 255, alpha), Fixed::ONE);
            }
        }
        p.circle(
            self.tip,
            Fixed::from_int(6),
            Color::rgba(255, 243, 219, 138),
        );
        p.circle(self.tip, Fixed::from_int(3), LIGHT);
        let wing = |sign: i32| {
            Point::new(
                self.tip.x - Fixed::from_int(dx * 4 + dy * sign * 5),
                self.tip.y - Fixed::from_int(dy * 4 - dx * sign * 5),
            )
        };
        for sign in [-1, 1] {
            p.line(self.tip, wing(sign), LIGHT, Fixed::from_ratio(3, 2));
        }
    }
}

fn pulses(model: &LumenModel) -> [Option<Pulse>; 3] {
    let points = model.trace().points();
    let length = points.len().saturating_sub(1) as i32;
    PULSES.map(|offset| {
        let phase = model.scan_phase().wrapping_add(offset);
        pulse(points, Fixed::from_ratio(i32::from(phase) * length, 65_536))
    })
}

// Only the three wave fronts move along an established beam. Invalidate
// their old and new footprints, including their glow, even across a wrap.
#[derive(Default)]
#[component]
pub(super) struct BeamDamage {
    revision: Option<u64>,
    steady: Option<[Option<Rect>; 3]>,
}

#[system(order=PreRender)]
pub(super) fn beam_damage(
    boards: query!(Entity, LumenBoard, ComputedRect, mut BeamDamage),
    commands: commands!(),
) {
    for (entity, board, rect, mut tracker) in boards {
        let revision = board.model.visual_revision();
        if tracker.revision == Some(revision) {
            continue;
        }
        tracker.revision = Some(revision);
        let area = Rect::new(0, 0, rect.0.w, rect.0.h);
        let fit = fit_logical_canvas(area, Transform::IDENTITY, BOARD_WIDTH, BOARD_HEIGHT);
        let now = ModelHandle::read(&board.model, |model| {
            (!model.motion().optics_moving())
                .then(|| pulses(model).map(|item| item.map(Pulse::bounds)))
        });
        if let (Some(old), Some(new)) = (tracker.steady, now) {
            for (before, after) in old.into_iter().zip(new) {
                if let Some(bounds) = before {
                    commands.invalidate_local_rect(entity, fit.apply_rect_bbox(bounds));
                }
                if before != after
                    && let Some(bounds) = after
                {
                    commands.invalidate_local_rect(entity, fit.apply_rect_bbox(bounds));
                }
            }
        } else {
            commands.invalidate_local_rect(entity, area);
        }
        tracker.steady = now;
    }
}

// Axis-aligned strips, from broad bloom to the incandescent core.
// Merge cells along a straight run so adjacent glows never darken a seam.
fn shine(p: &mut PlayPainter<'_, '_>, a: Point, b: Point) {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let dx = (a.x - b.x).abs();
    let dy = (a.y - b.y).abs();
    let area = Rect::new(x, y, dx, dy);
    if !p.visible(area.inflate(Fixed::from_int(11))) {
        return;
    }
    for (radius, c) in [
        (10, Color::rgba(255, 32, 108, 16)),
        (8, Color::rgba(255, 15, 80, 24)),
        (6, Color::rgba(255, 8, 74, 49)),
        (4, Color::rgba(255, 0, 65, 96)),
        (3, RED),
        (2, Color::rgb(255, 98, 113)),
        (1, LIGHT),
    ] {
        let r = Fixed::from_int(radius);
        p.fill(area.inflate(r), c, r);
    }
}

fn laser(p: &mut PlayPainter<'_, '_>, points: &[GridPoint], front: Fixed, drawing: bool) {
    let Some(first) = points.first() else {
        return;
    };
    let mut from = cell_center(*first);
    let mut end = from;
    for (index, pair) in points.windows(2).enumerate() {
        let start = Fixed::from_int(index as i32);
        if front <= start {
            break;
        }
        let to = between(
            cell_center(pair[0]),
            cell_center(pair[1]),
            (front - start).min(Fixed::ONE),
        );
        if from.x != to.x && from.y != to.y {
            shine(p, from, end);
            from = end;
        }
        end = to;
    }
    if from != end {
        shine(p, from, end);
    }
    if drawing && let Some(head) = pulse(points, front) {
        head.paint(p);
    }
}

fn spark(p: &mut PlayPainter<'_, '_>, at: Point) {
    if !p.visible(square(at, 7)) {
        return;
    }
    p.fill(
        square(at, 6),
        Color::rgba(255, 224, 228, 72),
        Fixed::from_int(6),
    );
    p.fill(square(at, 3), LIGHT, Fixed::from_int(3));
    p.fill(centered(at, 1, 11), LIGHT, Fixed::ZERO);
}

fn draw_mirror(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    at: Point,
    angle: Fixed,
    selected: bool,
    hinted: bool,
) {
    if !p.visible(square(at, 30)) {
        return;
    }
    if selected || hinted {
        p.border(
            square(at, 24),
            if hinted { HINT } else { ACCENT },
            Fixed::from_int(2),
            Fixed::from_int(6),
        );
    }
    let pivot = Transform::translate(at.x, at.y);
    let turn = Transform::rotate_deg(angle);
    let shadow = Transform::translate(at.x + Fixed::from_int(3), at.y + Fixed::from_int(5));
    p.transformed(shadow.compose(&turn)).fill(
        Rect::new(-21, -3, 44, 8),
        Color::rgba(19, 44, 108, 55),
        Fixed::from_int(4),
    );
    tiles.draw(
        &mut p.transformed(pivot.compose(&turn)),
        2,
        Rect::new(-23, -4, 46, 8),
    );
}

fn prism(p: &mut PlayPainter<'_, '_>, tiles: &Tiles, at: Point, light: Option<Fixed>) {
    let pulse = light.map_or(0, |t| fading(t, 200));
    if light.is_some() {
        p.fill(
            square(at, 19),
            Color::rgba(255, 47, 121, 53),
            Fixed::from_int(19),
        );
        p.border(square(at, 17), RED, Fixed::from_int(2), Fixed::from_int(17));
    }
    tiles.draw(p, 10, square(at, 13 + i32::from(pulse) / 40));
    if light.is_some() {
        spark(p, at);
    }
}

fn receiver(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    at: Point,
    status: Option<BeamStatus>,
    glow: Option<Fixed>,
) {
    if let Some(t) = glow {
        let r = Fixed::from_int(16) + t * 18;
        p.border(
            centered(at, r.to_int() * 2, r.to_int() * 2),
            Color::rgba(255, 20, 93, fading(t, 210)),
            Fixed::from_int(2),
            r,
        );
    }
    let powered = status == Some(BeamStatus::Lit);
    if powered {
        p.fill(
            square(at, 21),
            Color::rgba(255, 15, 65, 48),
            Fixed::from_int(21),
        );
    } else if status == Some(BeamStatus::LampsDark) {
        p.border(
            square(at, 19),
            HINT,
            Fixed::from_int(3),
            Fixed::from_int(19),
        );
    }
    tiles.draw(p, if powered { 4 } else { 5 }, square(at, 16));
    if powered {
        spark(p, at);
    }
}

#[crate::view(component=LumenBoard,name="LumenBoard",priority=60)]
pub(super) fn board_render(
    model: model!(
        component.model,
        watch(level_index, moves, hint, note, solved, levels_open)
    ),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let fit = fit_logical_canvas(paint.rect(), paint.transform(), BOARD_WIDTH, BOARD_HEIGHT);
    let mut p = PlayPainter::new(paint, fit);
    draw_optics(&mut p, &tiles, model);
}

fn draw_optics(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles, model: &LumenModel) {
    let level = model.level();
    let motion = model.motion();
    let trace = model.trace();
    let points = trace.points();
    let front = motion.front();
    let complete = motion.beam_complete();
    let all = Rect::new(0, 0, BOARD_WIDTH, BOARD_HEIGHT);
    painter.fill(all, Color::rgba(150, 188, 237, 187), Fixed::from_int(10));
    painter.border(all, LIGHT, Fixed::from_int(2), Fixed::from_int(10));
    for y in 0..5 {
        for x in 0..7 {
            tiles.draw(painter, 0, square(cell_center(GridPoint { x, y }), 26));
        }
    }
    laser(painter, points, front, !complete);
    if complete {
        for head in pulses(model).into_iter().flatten() {
            head.paint(painter);
        }
    }
    for wall in level.walls {
        tiles.draw(painter, 1, square(cell_center(*wall), 26));
    }
    for (index, lamp) in level.lamps.iter().enumerate() {
        let lit = trace.lit_lamps & (1 << index) != 0;
        let light = if lit {
            past(points, *lamp, front)
        } else {
            None
        };
        prism(painter, tiles, cell_center(*lamp), light);
    }
    for (index, mirror) in level.mirrors.iter().enumerate() {
        let resting = mirror_angle(model.orientations()[index]);
        let angle = motion.turn_of(index).map_or(resting, |turn| {
            resting - Fixed::from_int(90) + Fixed::from_int(90) * turn
        });
        draw_mirror(
            painter,
            tiles,
            cell_center(mirror.position),
            angle,
            model.selected() == Some(index),
            model.hint() == Some(index),
        );
    }
    for (index, mirror) in level.fixed.iter().enumerate() {
        let center = cell_center(mirror.position);
        let shaken = Point {
            x: center.x + motion.shake_of(index),
            y: center.y,
        };
        painter.fill(
            square(shaken, 21),
            Color::rgb(147, 174, 207),
            Fixed::from_int(6),
        );
        draw_mirror(
            painter,
            tiles,
            shaken,
            mirror_angle(mirror.orientation),
            false,
            false,
        );
        // The fixed mirror is visibly bolted through its center.
        painter.circle(shaken, Fixed::from_int(5), Color::rgb(5, 37, 97));
        painter.line(
            Point::new(shaken.x - Fixed::from_int(3), shaken.y),
            Point::new(shaken.x + Fixed::from_int(3), shaken.y),
            LIGHT,
            Fixed::from_int(2),
        );
    }
    receiver(
        painter,
        tiles,
        cell_center(level.target),
        complete.then(|| model.beam_status()),
        motion.glow(),
    );

    let source = Point::new(12, ORIGIN.1 + i32::from(level.source_row) * PITCH);
    tiles.draw(painter, 6, square(source, 12));
}

#[component]
pub(super) struct Glass;

#[view(component=Glass,name="LumenGlass",priority=60)]
pub(super) fn glass_render(ice: res!(Backdrop), paint: paint!()) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut p = PlayPainter::new(paint, transform);
    ice.draw(&mut p, Rect::new(0, 0, 480, 320));
}

/// The cell under a tap, in board columns and rows.
fn tapped_cell(rect: Rect, x: Fixed, y: Fixed) -> Option<(i8, i8)> {
    if rect.w.is_zero() || rect.h.is_zero() {
        return None;
    }
    let local_x = ((x - rect.x) * Fixed::from_int(BOARD_WIDTH) / rect.w).to_int();
    let local_y = ((y - rect.y) * Fixed::from_int(BOARD_HEIGHT) / rect.h).to_int();
    let column = (local_x - (ORIGIN.0 - PITCH / 2)).div_euclid(PITCH);
    let row = (local_y - (ORIGIN.1 - PITCH / 2)).div_euclid(PITCH);
    ((0..7).contains(&column) && (0..5).contains(&row)).then_some((column as i8, row as i8))
}

pub(super) fn board_tap(board: &LumenBoard, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some((column, row)) = tapped_cell(rect, x, y) else {
        return false;
    };
    board.model.rotate_cell(column, row);
    true
}
