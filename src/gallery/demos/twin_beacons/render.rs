use super::geometry::{SURFACE, cell_center, cell_rect, panel};
use super::state::{TwinSurface, TwinTrack};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered, inset};
use crate::gallery::play::expeditions::{BoardFrame, BoardMotion, TwinCell};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::twin::{TwinModel, mapped};
use crate::prelude::*;
use crate::ui::ComputedRect;

/// Where `station`'s beacon is drawn this frame: on its way from the cell
/// the track recorded, pushed toward a refused move.
fn beacon_point(
    model: &TwinModel,
    station: usize,
    shown: Option<(TwinTrack, BoardMotion)>,
) -> Point {
    let cell = model.position(station);
    let rest = cell_center(station, cell);
    let Some((track, motion)) = shown else {
        return rest;
    };
    // The director has not seen this move yet: draw it landed.
    if track.board.cells[station] != cell {
        return rest;
    }
    travel(track, motion, station, model.level().mode())
}

fn travel(track: TwinTrack, motion: BoardMotion, station: usize, mode: u8) -> Point {
    let rest = cell_center(station, track.board.cells[station]);
    let point = motion.along(cell_center(station, track.from[station]), rest);
    let bump = if station == 0 {
        track.board.bump
    } else {
        mapped(track.board.bump, mode)
    };
    motion.bumped(point, bump)
}

fn moving_bounds(track: TwinTrack, motion: BoardMotion) -> [Rect; 2] {
    let mode = crate::gallery::play::expeditions::twin_level(track.board.shot.level)
        .map_or(0, |level| level.mode());
    core::array::from_fn(|station| {
        let point = travel(track, motion, station, mode);
        centered(point, 28, 42)
    })
}

fn paint_board(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    model: &TwinModel,
    station: usize,
    beacon: Point,
) {
    let level = model.level();
    let area = panel(station);
    let shade = Color::rgba(5, 24, 38, 155);
    let mut shadow = area;
    shadow.y += Fixed::from_int(4);
    painter.fill(shadow, shade, Fixed::from_int(6));
    painter.fill(area, Color::rgb(67, 92, 78), Fixed::from_int(5));
    painter.border(
        area,
        Color::rgb(130, 156, 95),
        Fixed::ONE,
        Fixed::from_int(5),
    );

    let goal = level.goal(station);
    let key = !model.has_key() && station == 0;
    for cell in 0..36_u8 {
        let rect = cell_rect(station, cell);
        let (tile, raised) = match level.cell(station, cell) {
            TwinCell::Wall => (if cell % 3 == 1 { 7 } else { 6 }, true),
            TwinCell::Door if !model.has_key() => (9, true),
            _ if cell == goal => (2 + station as u8, false),
            _ if cell % 7 == 3 => (5, false),
            _ => (4, false),
        };
        // Only solid obstacles cast a lip. Flush flagstones remain walkable.
        let mut top = rect;
        if raised {
            top.y -= Fixed::from_int(2);
            top.h += Fixed::from_int(2);
        }
        tiles.draw(painter, tile, top);
        if key && level.key() == Some(cell) {
            tiles.draw(painter, 8, inset(rect, 3));
        }
    }

    let docked = model.position(station) == goal && beacon == cell_center(station, goal);
    let (width, height) = if docked { (13, 20) } else { (22, 33) };
    let mut lamp = centered(beacon, width, height);
    lamp.y -= Fixed::from_int(2);
    tiles.draw(painter, station as u8, lamp);
}

#[system(order = PreRender)]
pub(super) fn sample_motion(
    boards: query!(Entity, ComputedRect, TwinTrack, BoardMotion),
    frame: res!(mut BoardFrame<TwinTrack>),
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

#[crate::view(component = TwinSurface, name = "TwinSurface", priority = 60)]
pub(super) fn surface_render(
    game: model!(component.game, watch(visual_revision)),
    frame: res!(BoardFrame<TwinTrack>),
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
    for station in 0..2 {
        let beacon = beacon_point(game, station, shown);
        paint_board(&mut painter, &tiles, game, station, beacon);
    }
}
