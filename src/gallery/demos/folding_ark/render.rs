use super::geometry::{PITCH, SURFACE, cell_center, cell_rect, hull_rect};
use super::state::{FoldSurface, FoldTrack, MapTarget};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered, inset};
use crate::gallery::play::expeditions::{BoardFrame, BoardMotion, Direction4, FoldCell};
use crate::gallery::play::fold::{FoldModel, HullPose};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::ComputedRect;

/// Six quarter turns from a 97-layer paper hull. The narrow and broad
/// strips are packed separately, excluding their transparent margins.
pub(super) struct PaperHull(pub(super) Backdrop);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hull {
    pub(super) center: Point,
    shadow: Rect,
    press: i32,
    pub(super) source: Rect,
}

fn center(area: Rect) -> Point {
    Point::new(area.x + area.w / 2, area.y + area.h / 2)
}

fn broad(row: i32, angle: i32) -> Rect {
    Rect::new(60 * angle, 40 * row, 60, 40)
}
fn narrow(row: i32, angle: i32) -> Rect {
    let index = row * 13 + angle;
    Rect::new((index % 20) * 40, 120 + (index / 20) * 60, 40, 60)
}

fn face(from: Rect, to: Rect, t: Fixed) -> Rect {
    let slot = (t * 12).round().to_int().clamp(0, 12);
    let a = center(from);
    let b = center(to);
    if from.w == to.w && from.h == to.h {
        return if from.w > from.h {
            broad(2, if a.y < b.y { slot } else { 12 - slot })
        } else {
            narrow(2, if a.x < b.x { slot } else { 12 - slot })
        };
    }
    // Returning upright retraces the very same arc and artwork.
    let (first, last, slot) = if from.w == from.h {
        (a, b, slot)
    } else {
        (b, a, 12 - slot)
    };
    if first.x != last.x {
        broad(i32::from(last.x < first.x), slot)
    } else {
        narrow(i32::from(last.y > first.y), slot)
    }
}

fn resting(area: Rect, pose: HullPose) -> Hull {
    let mut at = center(area);
    at.y -= Fixed::from_ratio(
        if pose == HullPose::Upright {
            PITCH
        } else {
            PITCH / 2
        } * 3,
        20,
    );
    Hull {
        center: at,
        shadow: area,
        press: 0,
        source: match pose {
            HullPose::Upright => broad(0, 0),
            HullPose::Horizontal => broad(0, 12),
            HullPose::Vertical => narrow(0, 12),
        },
    }
}

/// Follow the bottom hinge. The two lever arms are half the starting
/// footprint and half the starting height, in board coordinates.
pub(super) fn rolling(from: Rect, to: Rect, t: Fixed) -> Hull {
    let theta = t * 90;
    let sin = Fixed::sin_deg(theta);
    let cos = Fixed::cos_deg(theta);
    let first = center(from);
    let last = center(to);
    let dx = last.x - first.x;
    let dy = last.y - first.y;
    let wide = if !dx.is_zero() {
        from.w > from.h
    } else {
        from.h > from.w
    };
    let radius = Fixed::from_int(if wide { PITCH } else { PITCH / 2 });
    let height = Fixed::from_int(if from.w == from.h { PITCH } else { PITCH / 2 });
    let distance = radius * (Fixed::ONE - cos) + height * sin;
    let rise = radius * sin + height * cos;
    let axis = |d: Fixed| {
        if d.is_zero() {
            Fixed::ZERO
        } else if d.is_positive() {
            distance
        } else {
            -distance
        }
    };
    let at = Point::new(first.x + axis(dx), first.y + axis(dy));
    let span = (radius * cos + height * sin) * 2 - Fixed::from_int(3);
    let (w, h) = if dx.is_zero() {
        (from.w, span)
    } else {
        (span, from.h)
    };
    Hull {
        center: Point::new(at.x, at.y - rise * 3 / 20),
        press: 0,
        shadow: Rect::new(at.x - w / 2, at.y - h / 2, w, h),
        source: face(from, to, t),
    }
}

fn pose(area: Rect) -> HullPose {
    if area.w == area.h {
        HullPose::Upright
    } else if area.w > area.h {
        HullPose::Horizontal
    } else {
        HullPose::Vertical
    }
}

/// A refused move loads the same edge as a legal turn but never
/// crosses it. Construct the next footprint without indexing off the map.
pub(super) fn brace(area: Rect, dir: Direction4, bump: Fixed) -> Hull {
    let (dx, dy) = dir.delta();
    let (dx, dy) = (i32::from(dx), i32::from(dy));
    let stride = if dx == 0 { area.h } else { area.w };
    let upright = area.w == area.h;
    let width = if upright || stride > Fixed::from_int(PITCH) {
        PITCH * 3 / 2
    } else {
        PITCH
    };
    let offset = if upright {
        PITCH
    } else if width == PITCH {
        0
    } else {
        -PITCH
    };
    let at = center(area);
    let to = centered(
        Point::new(
            at.x + Fixed::from_int(width * dx),
            at.y + Fixed::from_int(width * dy),
        ),
        area.w.to_int() + dx.abs() * offset,
        area.h.to_int() + dy.abs() * offset,
    );
    rolling(area, to, bump.min(Fixed::from_int(4)) / 24)
}

fn tracked(track: FoldTrack, motion: BoardMotion) -> Hull {
    let ((start, a), (finish, b), phase) = track.path.segment(motion.travel);
    let from = hull_rect(start, a);
    let to = hull_rect(finish, b);
    if from != to {
        return rolling(from, to, phase);
    }
    if motion.bump > Fixed::ZERO {
        return brace(to, track.board.bump, motion.bump);
    }
    let mut piece = resting(to, pose(to));
    if let Some((_, _, beat)) = track.path.contact(motion.travel) {
        piece.press = (Fixed::sin_deg(beat * 360) * (Fixed::ONE - beat) * 4)
            .round()
            .to_int();
    }
    piece
}

fn corners(p: &mut PlayPainter<'_, '_>, track: FoldTrack, motion: BoardMotion) {
    let Some(((a, n), (b, m), t)) = track.path.contact(motion.travel) else {
        return;
    };
    let last = hull_rect(b, m);
    let start = center(hull_rect(a, n));
    let end = center(last);
    let dx = (end.x - start.x).to_int().signum();
    let dy = (end.y - start.y).to_int().signum();
    let ripple = Fixed::sin_deg(t * 180);
    let outward = t * 9;
    for side in [-1, 1] {
        let u = (last.w / 2) * (dx + side * dy);
        let v = (last.h / 2) * (dy + side * dx);
        let at = Point::new(
            end.x + u + outward * dx,
            end.y + v + outward * dy - ripple * 4,
        );
        let alpha = ((Fixed::ONE - t) * 240).to_int() as u8;
        p.line(
            at,
            Point::new(
                at.x + Fixed::from_int(side * dy * 4),
                at.y + Fixed::from_int(side * dx * 4) - ripple * 3,
            ),
            Color::rgba(255, 255, 248, alpha),
            Fixed::from_int(2),
        );
        p.fill(
            centered(
                Point::new(at.x + Fixed::from_int(side * 4), at.y - ripple * 5),
                3,
                2,
            ),
            Color::rgba(250, 108, 75, alpha),
            Fixed::ONE,
        );
    }
}

impl Hull {
    fn artwork(self) -> Rect {
        let (w, h) = if self.source.w > self.source.h {
            (78, 52)
        } else {
            (52, 78)
        };
        let at = Point::new(
            self.center.x,
            self.center.y + Fixed::from_int(self.press) / 2,
        );
        centered(at, w + self.press, h - self.press)
    }

    fn shade(self) -> Rect {
        let mut rect = inset(self.shadow, -1);
        rect.y += Fixed::from_int(3);
        rect
    }
}

fn moving_bounds(track: FoldTrack, motion: BoardMotion) -> [Rect; 1] {
    let hull = tracked(track, motion);
    // The raised corner can reach above the shadow while tipping.
    let paper = inset(hull.artwork().union(&hull.shade()), -1);
    if track.path.contact(motion.travel).is_some() {
        [paper.union(&hull.shadow.inflate(Fixed::from_int(19)))]
    } else {
        [paper]
    }
}

fn paint_hull(painter: &mut PlayPainter<'_, '_>, art: &PaperHull, hull: Hull) {
    let shade = hull.shade();
    painter.fill(shade, Color::rgba(37, 12, 31, 85), Fixed::from_int(4));
    painter.fill(
        inset(shade, 2),
        Color::rgba(64, 16, 20, 70),
        Fixed::from_int(3),
    );
    art.0.region(painter, hull.source, hull.artwork());
}

fn paint_map(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    model: &FoldModel,
    hull: &PaperHull,
    shown: Option<(FoldTrack, BoardMotion)>,
) {
    let level = model.level();
    for cell in 0..70_u8 {
        let rect = cell_rect(cell);
        let tile = match level.cell(cell) {
            FoldCell::Void => continue,
            FoldCell::Bridge if !model.bridge_on() => {
                tiles.overlay(painter, 11, rect, 60);
                painter.border(
                    rect,
                    Color::rgb(117, 176, 224),
                    Fixed::ONE,
                    Fixed::from_int(2),
                );
                continue;
            }
            _ if level.goal() == cell => 4,
            FoldCell::Solid => match (cell / 20 + cell % 10 / 2) % 5 {
                1 => 1,
                3 => 2,
                _ => 0,
            },
            FoldCell::Fragile => 3,
            FoldCell::Bridge => 11,
            FoldCell::Switch => 5,
        };
        let mut face = inset(rect, -1);
        face.w += Fixed::ONE;
        face.h += Fixed::ONE;
        if cell >= 60 || level.cell(cell + 10) == FoldCell::Void {
            // Show the thickness of the island only along an exposed edge.
            let mut side = face;
            side.y += Fixed::from_int(5);
            painter.fill(side, Color::rgb(151, 113, 72), Fixed::from_int(3));
        }
        tiles.draw(painter, tile, face);
        for seal in 0..usize::from(level.seal_count()) {
            if level.seal(seal) == Some(cell) && model.seal_bits() & (1 << seal) == 0 {
                tiles.draw(painter, 9, centered(cell_center(cell), 24, 24));
            }
        }
    }
    let (cells, len) = model.occupied();
    let piece = match shown {
        Some((track, motion)) if (track.board.cells, track.board.len) == (cells, len) => {
            tracked(track, motion)
        }
        _ => resting(hull_rect(cells, len), model.pose()),
    };
    paint_hull(painter, hull, piece);
    if let Some((track, motion)) = shown
        && (track.board.cells, track.board.len) == (cells, len)
    {
        corners(painter, track, motion);
    }
}

/// The hint occupies the tap layer. It never covers the board with a second
/// playfield or asks the full surface to redraw on a repeated request.
#[crate::view(component=MapTarget, name="FoldLanding", priority=61)]
pub(super) fn landing_render(game: model!(component.game, watch(hinted_landing)), paint: paint!()) {
    let Some((cells, count, dir)) = game.hinted_landing() else {
        return;
    };
    let (x, y, w, h) = super::geometry::panel_box();
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), w, h);
    let mut p = PlayPainter::new(paint, transform);
    let mut area = inset(hull_rect(cells, count), 2);
    area.x -= Fixed::from_int(x);
    area.y -= Fixed::from_int(y);
    let ink = Color::rgb(29, 70, 133);
    let white = Color::rgb(255, 254, 247);
    p.fill(area, Color::rgba(22, 86, 166, 105), Fixed::from_int(2));
    // Match the dashes across both panels of a horizontal or vertical roll.
    for side in 0..2 {
        let edge_x = area.x + area.w * side;
        let edge_y = area.y + area.h * side;
        for i in (0..area.w.to_int()).step_by(8) {
            let x = area.x + Fixed::from_int(i);
            p.fill(Rect::new(x, edge_y - Fixed::ONE, 4, 2), white, Fixed::ZERO);
        }
        for i in (0..area.h.to_int()).step_by(8) {
            let y = area.y + Fixed::from_int(i);
            p.fill(Rect::new(edge_x - Fixed::ONE, y, 2, 4), white, Fixed::ZERO);
        }
    }
    let (dx, dy) = dir.delta();
    let (dx, dy) = (i32::from(dx), i32::from(dy));
    let c = center(area);
    let point = |d: i32, n: i32| {
        Point::new(
            c.x + Fixed::from_int(d * dx - n * dy),
            c.y + Fixed::from_int(d * dy + n * dx),
        )
    };
    // Keep the underlying seal or switch recognisable at either end.
    for (width, color) in [(5, ink), (2, white)] {
        let tip = point(7, 0);
        p.line(point(-7, 0), tip, color, Fixed::from_int(width));
        for side in [-5, 5] {
            p.line(point(2, side), tip, color, Fixed::from_int(width));
        }
    }
}

#[system(order = PreRender)]
pub(super) fn sample_motion(
    boards: query!(Entity, ComputedRect, FoldTrack, BoardMotion),
    frame: res!(mut BoardFrame<FoldTrack>),
    commands: commands!(),
) {
    for (node, rect, track, motion) in boards {
        frame.update(
            (*track, *motion),
            moving_bounds,
            rect.0,
            node,
            &mut commands,
        );
    }
}

#[crate::view(component = FoldSurface, name = "FoldSurface", priority = 60)]
pub(super) fn surface_render(
    game: model!(component.game, watch(visual_revision)),
    frame: res!(BoardFrame<FoldTrack>),
    backdrop: res!(Backdrop),
    tiles: res!(Tiles),
    hull: res!(PaperHull),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let shown = frame.shown;
    let (width, height) = SURFACE;
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), width, height);
    let mut painter = PlayPainter::new(paint, transform);
    backdrop.draw(&mut painter, Rect::new(0, 0, width, height));
    paint_map(&mut painter, &tiles, game, &hull, shown);
}
