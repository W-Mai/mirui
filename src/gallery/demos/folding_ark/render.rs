use super::geometry::{SURFACE, cell_center, cell_rect, hull_rect};
use super::state::{FoldSurface, FoldTrack};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered, inset};
use crate::gallery::play::expeditions::{BoardFrame, BoardMotion, FoldCell};
use crate::gallery::play::fold::{FoldModel, HullPose};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::ComputedRect;

/// Where the hull is drawn this frame: rolling over from the cells the
/// track recorded, pushed toward a refused roll. Also whether it is at
/// rest, which is when its upright or lying mark shows.
fn hull_area(model: &FoldModel, shown: Option<(FoldTrack, BoardMotion)>) -> (Rect, bool) {
    let (cells, len) = model.occupied();
    let rest = hull_rect(cells, len);
    let Some((track, motion)) = shown else {
        return (rest, true);
    };
    // The director has not seen this roll yet: draw it landed.
    if (track.board.cells, track.board.len) != (cells, len) {
        return (rest, true);
    }
    (
        travel(track, motion, rest),
        motion.travel == Fixed::ONE && motion.bump == Fixed::ZERO,
    )
}

fn travel(track: FoldTrack, motion: BoardMotion, rest: Rect) -> Rect {
    let from = hull_rect(track.from.0, track.from.1);
    let corner = motion.along(Point::new(from.x, from.y), Point::new(rest.x, rest.y));
    let size = motion.along(Point::new(from.w, from.h), Point::new(rest.w, rest.h));
    let corner = motion.bumped(corner, track.board.bump);
    Rect::new(corner.x, corner.y, size.x, size.y)
}

fn moving_bounds(track: FoldTrack, motion: BoardMotion) -> [Rect; 1] {
    let rest = hull_rect(track.board.cells, track.board.len);
    [inset(travel(track, motion, rest), -7)]
}

fn paint_hull(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    model: &FoldModel,
    area: Rect,
    at_rest: bool,
) {
    let mut shadow = inset(area, -1);
    shadow.y += Fixed::from_int(3);
    painter.fill(shadow, Color::rgba(5, 13, 38, 96), Fixed::from_int(5));
    let mut hull = inset(area, -1);
    hull.y -= Fixed::from_int(2);
    if at_rest && model.pose() == HullPose::Upright {
        hull.y -= Fixed::from_int(3);
        hull.h += Fixed::from_int(3);
        tiles.draw(painter, 7, hull);
        return;
    }
    if at_rest {
        let mut half = hull;
        if hull.w > hull.h {
            half.w = hull.w / 2;
            tiles.draw(painter, 6, half);
            half.x += half.w;
        } else {
            half.h = hull.h / 2;
            tiles.draw(painter, 6, half);
            half.y += half.h;
        }
        tiles.draw(painter, 6, half);
    } else {
        tiles.draw(painter, 6, hull);
    }
    let anchor = Point::new(hull.x + hull.w / 2, hull.y + hull.h / 2 - Fixed::ONE);
    tiles.draw(painter, 8, centered(anchor, 20, 22));
}

fn paint_map(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    model: &FoldModel,
    hull: (Rect, bool),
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
    paint_hull(painter, tiles, model, hull.0, hull.1);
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
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let shown = frame.shown;
    let (width, height) = SURFACE;
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), width, height);
    let mut painter = PlayPainter::new(paint, transform);
    backdrop.draw(&mut painter, Rect::new(0, 0, width, height));
    paint_map(&mut painter, &tiles, game, hull_area(game, shown));
}
