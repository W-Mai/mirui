use super::geometry::{SURFACE, cell_center, cell_rect, panel};
use super::state::{TwinSurface, TwinTrack};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered, inset};
use crate::gallery::play::expeditions::{BoardFrame, BoardMotion, Direction4, TwinCell};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::twin::{TwinModel, mapped};
use crate::prelude::*;
use crate::render::texture::IndexedPalette;
use crate::ui::ComputedRect;

pub(super) struct Lanterns(pub(super) Tiles);

impl Lanterns {
    fn draw(&self, p: &mut PlayPainter<'_, '_>, station: usize, beacon: Beacon, bounds: Rect) {
        let tile = beacon.facing.code() * 16 + beacon.key;
        if station == 0 {
            self.0.draw(p, tile, bounds);
        } else {
            const BERRY: &[u8; 1024] = include_bytes!("../assets/play/lantern.rgba");
            self.0.recolored(
                p,
                tile,
                bounds,
                IndexedPalette::from_rgba_bytes(BERRY).unwrap(),
                255,
            );
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Beacon {
    pub(super) foot: Point,
    pub(super) height: Fixed,
    pub(super) arrival: Fixed,
    pub(super) flash: Fixed,
    pub(super) facing: Direction4,
    pub(super) key: u8,
}

impl Beacon {
    fn settled(foot: Point) -> Self {
        Self {
            foot,
            height: Fixed::ZERO,
            arrival: Fixed::ONE,
            flash: Fixed::ZERO,
            facing: Direction4::Down,
            key: 0,
        }
    }
}

/// The reply from the far bank trails the first lantern by 30 ms.
/// A light held back by a wall never plays a landing flash.
pub(super) fn flight(from: Point, to: Point, t: Fixed, station: usize) -> Beacon {
    if from == to || t == Fixed::ONE {
        return Beacon::settled(to);
    }
    let lag = if station == 0 {
        Fixed::ZERO
    } else {
        Fixed::from_ratio(1, 8)
    };
    let phase = (t - lag).max(Fixed::ZERO);
    let glide = (phase * 2).min(Fixed::ONE);
    let settle = ((phase - Fixed::HALF) * 8 / 3).clamp(Fixed::ZERO, Fixed::ONE);
    let hop = glide * (Fixed::ONE - glide) * 4;
    let travel = glide * glide * (Fixed::from_int(3) - glide * 2);
    let movement = BoardMotion {
        travel,
        bump: Fixed::ZERO,
    };
    Beacon {
        foot: movement.along(from, to),
        height: hop * 6,
        arrival: settle,
        flash: settle * (Fixed::ONE - settle) * 4,
        facing: Direction4::Down,
        key: if phase == Fixed::ZERO || settle == Fixed::ONE {
            0
        } else if glide < Fixed::ONE {
            1 + (glide * 8).to_int() as u8
        } else {
            9 + (settle * 5).to_int() as u8
        },
    }
}

pub(super) fn travel(track: TwinTrack, motion: BoardMotion, station: usize, mode: u8) -> Beacon {
    let from = track.launch[station];
    let to = cell_center(station, track.board.cells[station]);
    let mut pose = flight(from, to, motion.travel, station);
    let bump = if station == 0 {
        track.board.bump
    } else {
        mapped(track.board.bump, mode)
    };
    pose.facing = track.facing[station];
    // A blocked partner braces without firing the landing effect.
    let held = track.from[station] == track.board.cells[station] && track.from != track.board.cells;
    if held {
        pose.flash = Fixed::ZERO;
        if motion.travel < Fixed::HALF {
            pose.key = 14;
        }
    }
    if motion.bump.abs() > Fixed::HALF {
        pose.key = if motion.bump.abs() > Fixed::from_int(2) {
            14
        } else {
            15
        };
    }
    pose.foot = motion.bumped(pose.foot, bump);
    pose
}

fn moving_bounds(track: TwinTrack, motion: BoardMotion) -> [Rect; 2] {
    let mode = crate::gallery::play::expeditions::twin_level(track.board.shot.level)
        .map_or(0, |level| level.mode());
    core::array::from_fn(|station| {
        let point = travel(track, motion, station, mode);
        centered(point.foot, 46, 62)
    })
}

fn paint_board(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    lanterns: &Lanterns,
    model: &TwinModel,
    station: usize,
    beacon: Beacon,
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

    let foot = beacon.foot;
    let docked = foot == cell_center(station, goal);
    let scale = if docked { beacon.arrival } else { Fixed::ZERO };
    let side = 40 - (scale * 15).round().to_int();
    let mut lamp = centered(foot, side, side);
    lamp.y -= Fixed::from_int(2) + beacon.height;
    let mut shade = centered(foot, 16 - beacon.height.to_int(), 4);
    shade.y += if docked {
        Fixed::from_int(6)
    } else {
        Fixed::from_int(10)
    };
    painter.fill(shade, Color::rgba(9, 25, 38, 80), Fixed::from_int(2));
    if beacon.flash.is_positive() {
        let spread = 10 + (beacon.arrival * 9).to_int();
        let intensity = (beacon.flash * 230).to_int().clamp(0, 255) as u8;
        let spark = if station == 0 {
            Color::rgba(186, 251, 255, intensity)
        } else {
            Color::rgba(255, 238, 158, intensity)
        };
        painter.circle(
            foot,
            Fixed::from_int(spread - 1),
            Color {
                a: intensity / 3,
                ..spark
            },
        );
        for (dx, dy) in [(-4, 1), (-3, -3), (2, -3), (4, 1), (2, 3)] {
            let pos = Point::new(
                foot.x + Fixed::from_ratio(dx * spread, 4),
                foot.y + Fixed::from_ratio(dy * spread, 4),
            );
            painter.fill(centered(pos, 2, 4), spark, Fixed::ONE);
            painter.fill(centered(pos, 4, 2), spark, Fixed::ONE);
        }
    }
    lanterns.draw(painter, station, beacon, lamp);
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
    lanterns: res!(Lanterns),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let shown = frame.shown;
    let (width, height) = SURFACE;
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), width, height);
    let mut painter = PlayPainter::new(paint, transform);
    backdrop.draw(&mut painter, Rect::new(0, 0, width, height));
    for station in 0..2 {
        let cell = game.position(station);
        let beacon = match shown {
            Some((track, motion)) if track.board.cells[station] == cell => {
                travel(track, motion, station, game.level().mode())
            }
            _ => Beacon::settled(cell_center(station, cell)),
        };
        paint_board(&mut painter, &tiles, &lanterns, game, station, beacon);
    }
}
