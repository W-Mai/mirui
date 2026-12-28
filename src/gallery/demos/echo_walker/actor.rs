//! A single articulated stride sheet for the walker and all three tapes.
//! The pose is part of the damage key: a turn can happen on the same tile.
use super::render::{MapBox, between, cell_center};
use crate::gallery::play::art::{Tiles, centered};
use crate::gallery::play::echo::{BOARD_WIDTH, Direction, EchoModel};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::{Color, Fixed, Point};
use crate::render::texture::IndexedPalette;

pub(super) struct Costumes(Tiles);

impl Costumes {
    pub(super) fn new() -> Self {
        Self(Tiles::open(
            include_bytes!("../assets/play/stride.mirx"),
            44,
        ))
    }

    pub(super) fn draw(
        &self,
        p: &mut PlayPainter<'_, '_>,
        actor: Actor,
        size: i32,
        echo: Option<usize>,
        opacity: u8,
    ) {
        let side = if echo.is_some() { size } else { size * 7 / 6 };
        let bounds = centered(actor.center, side, side);
        if let Some(id) = echo {
            // Keep a single index plane in ROM. Only the 256-color ramps
            // change between the cyan, violet and rose recordings.
            const COLORS: &[u8; 3072] = include_bytes!("../assets/play/echoes.rgba");
            let palette =
                IndexedPalette::from_rgba_bytes(&COLORS[id * 1024..(id + 1) * 1024]).unwrap();
            self.0.recolored(p, actor.tile, bounds, palette, opacity);
        } else {
            let span = match actor.tile % POSES {
                1 | 17 => size * 3 / 5,
                4 | 5 | 9..=11 | 15 => size / 3,
                _ => size / 2,
            };
            p.fill(
                centered(
                    Point::new(
                        actor.center.x,
                        actor.center.y + Fixed::from_ratio(size * 2, 5),
                    ),
                    span,
                    size / 7,
                ),
                Color::rgba(10, 15, 43, 155),
                Fixed::from_int(4),
            );
            self.0.draw(p, actor.tile, bounds);
        }
    }
}

const POSES: u8 = 20;

// The front row faces the viewer, followed by right, back and left.
fn facing(d: Direction) -> u8 {
    match d {
        Direction::Down | Direction::Wait => 0,
        Direction::Right => 1,
        Direction::Up => 2,
        Direction::Left => 3,
    }
}

fn direction(from: u8, to: u8) -> Direction {
    let width = BOARD_WIDTH as u8;
    if from / width < to / width {
        Direction::Down
    } else if from / width > to / width {
        Direction::Up
    } else if from < to {
        Direction::Right
    } else if from > to {
        Direction::Left
    } else {
        Direction::Wait
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Actor {
    pub(super) center: Point,
    pub(super) tile: u8,
}

pub(super) fn distance(time: Fixed) -> Fixed {
    // Turn in place, pass the support foot twice, then let the scarf settle.
    ((time * 18 - Fixed::from_int(2)) / 14).clamp(Fixed::ZERO, Fixed::ONE)
}

impl Actor {
    fn at(map: MapBox, cell: u8, heading: Direction, key: u8) -> Self {
        Self {
            center: cell_center(cell, map),
            tile: facing(heading) * POSES + key,
        }
    }

    fn walk(map: MapBox, from: u8, to: u8, old: Direction, time: Fixed) -> Self {
        let d = direction(from, to);
        let beat = (time * 18).to_int() as u8;
        if d == Direction::Wait {
            return Self::at(
                map,
                to,
                old,
                match beat {
                    2..=5 => 19,
                    6..=10 => 1,
                    11..=14 => 18,
                    _ => 0,
                },
            );
        }
        let a = facing(old);
        let b = facing(d);
        let tile = match beat {
            0..=1 if a != b => (if (a + 1) % 4 == b { a } else { b }) * POSES + 3,
            0..=2 => b * POSES + 1,
            3..=17 => b * POSES + (beat + 1),
            _ => b * POSES,
        };
        Self {
            center: between(cell_center(from, map), cell_center(to, map), distance(time)),
            tile,
        }
    }
}

pub(super) fn walker_at(model: &EchoModel, map: MapBox) -> Actor {
    if let Some((progress, len, _)) = model.rewinding() {
        let elapsed = progress * i32::from(len);
        let beat = len.saturating_sub(elapsed.to_int() as u8);
        let from = model.motion_cell(beat);
        let to = model.motion_cell(beat.saturating_sub(1));
        return Actor::walk(map, from, to, direction(from, to), elapsed.fract());
    }
    let step = model.slide();
    let (bump, lean) = model.nudge();
    let mut actor = if step.from == step.to {
        let facing = if bump != Direction::Wait {
            bump
        } else {
            model.facing(0, model.tick())
        };
        Actor::at(map, model.position(), facing, 0)
    } else {
        Actor::walk(
            map,
            model.motion_cell(step.from),
            model.motion_cell(step.to),
            model.facing(0, step.from),
            step.phase,
        )
    };
    if bump != Direction::Wait {
        if lean > Fixed::from_ratio(1, 4) {
            actor.tile = facing(bump) * POSES + 2;
        }
        let (dx, dy) = bump.delta();
        let reach = lean * Fixed::from_ratio(map.size, 6);
        actor.center.x += reach * i32::from(dx);
        actor.center.y += reach * i32::from(dy);
    }
    actor
}

fn ghost_step(model: &EchoModel, map: MapBox, ghost: usize, from: u8, to: u8, t: Fixed) -> Actor {
    let end = model.ghost_position(ghost, to);
    let len = model.ghost_route_len(ghost);
    if t == Fixed::ONE || from == to || from.min(to) >= len {
        return Actor::at(map, end, model.facing(ghost + 1, to), 0);
    }
    Actor::walk(
        map,
        model.ghost_position(ghost, from),
        end,
        model.facing(ghost + 1, from),
        t,
    )
}

pub(super) fn echo_at(model: &EchoModel, map: MapBox, ghost: usize) -> Actor {
    let step = model.slide();
    ghost_step(model, map, ghost, step.from, step.to, step.phase)
}

pub(super) fn replay_at(model: &EchoModel, map: MapBox) -> Option<Actor> {
    let ghost = usize::from(model.peek_ghost()?);
    let beat = model.replay_beat()?;
    let from = beat.to_int() as u8;
    Some(ghost_step(model, map, ghost, from, from + 1, beat.fract()))
}
