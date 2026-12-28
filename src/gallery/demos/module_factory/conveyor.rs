//! The sprite, moving tread and carried item all use the same ports.
//! Orient a cell with its exit on the right, then rotate it as a unit.
use super::render::{cell_rect, chevron, direction};
use super::style::{CELL, PANEL};
use crate::gallery::play::art::Tiles;
use crate::gallery::play::factory::{FactoryModel, GRID_WIDTH, ModuleKind};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::types::Transform;

const HALF: i32 = CELL / 2;
const BELOW: u8 = 1;
const BEHIND: u8 = 2;
const ABOVE: u8 = 4;

pub(super) fn hub(index: usize) -> Point {
    let bounds = cell_rect(index);
    Point::new(bounds.x.to_int() + HALF, bounds.y.to_int() + HALF)
}

/// Inlet ports, clockwise from the exit. The middle of a bend is on
/// the circular track, even for an item stopped behind another item.
struct Belt {
    pivot: Transform,
    exits_to: u8,
    ports: u8,
}

impl Belt {
    fn at(model: &FactoryModel, index: usize) -> Option<Self> {
        let cell = model.cell(index)?;
        if cell.kind != ModuleKind::Belt {
            return None;
        }
        let at = hub(index);
        Some(Self {
            pivot: Transform::translate(at.x, at.y).compose(&direction(cell.direction)),
            exits_to: cell.direction,
            ports: model.belt_inlets(index),
        })
    }

    fn position(&self, entry: u8, t: Fixed) -> Point {
        let r = Fixed::from_int(HALF);
        let side = if entry == BELOW { 1 } else { -1 };
        let local = match self.ports {
            BELOW | ABOVE => {
                let a = t * 90;
                Point::new(
                    (Fixed::ONE - Fixed::cos_deg(a)) * HALF,
                    (Fixed::ONE - Fixed::sin_deg(a)) * (side * HALF),
                )
            }
            0 | BEHIND => Point::new(t * CELL - r, 0),
            // Merge at the same spot regardless of which input won this
            // tick. A blocked item can resume without a remembered tangent.
            _ if t >= Fixed::HALF => Point::new(r / 3 + (t - Fixed::HALF) * 24, 0),
            _ if entry == BEHIND => Point::new(t * 48 - r, 0),
            _ => {
                let u = t * 2;
                let v = Fixed::ONE - u;
                Point::new(u * u * u * 6, v * v * (Fixed::ONE + u) * (side * HALF))
            }
        };
        self.pivot.apply_point(local)
    }

    fn main_inlet(&self) -> u8 {
        match self.ports {
            BELOW => BELOW,
            ABOVE => ABOVE,
            _ => BEHIND,
        }
    }

    fn paint(&self, painter: &mut PlayPainter<'_, '_>, tracks: &Tiles, phase: i32) {
        let mut local = painter.transformed(self.pivot);
        tracks.draw(&mut local, self.ports, Rect::new(-HALF, -HALF, CELL, CELL));
        let offset = phase % 12;
        if self.ports.count_ones() > 1 {
            // Each incoming arrow stops at the mixer, leaving one outgoing arrow.
            for port in [BELOW, BEHIND, ABOVE] {
                if self.ports & port == 0 {
                    continue;
                }
                let tilt = match port {
                    BELOW => 3,
                    ABOVE => 1,
                    _ => 0,
                };
                chevron(&mut local.transformed(direction(tilt)), -13 + offset, PANEL);
            }
            chevron(&mut local, 6 + offset, PANEL);
        } else {
            let side = match self.ports {
                BELOW => 1,
                ABOVE => -1,
                _ => 0,
            };
            for step in [0, 12, 24] {
                let t = Fixed::from_ratio((step + offset + 5) % CELL, CELL);
                let pt = self.position(self.main_inlet(), t);
                let turn =
                    Fixed::from_int(i32::from(self.exits_to) * 90) - (Fixed::ONE - t) * (90 * side);
                let axis = Transform::translate(pt.x, pt.y).compose(&Transform::rotate_deg(turn));
                chevron(&mut painter.transformed(axis), 2, PANEL);
            }
        }
    }
}

pub(super) fn paint(
    painter: &mut PlayPainter<'_, '_>,
    tracks: &Tiles,
    model: &FactoryModel,
    index: usize,
    phase: i32,
) {
    if let Some(belt) = Belt::at(model, index) {
        belt.paint(painter, tracks, phase)
    }
}

/// One simulation tick spans the outgoing half of the first cell and
/// the incoming half of the second. Both meet at their shared edge.
pub(super) fn contact(model: &FactoryModel, from: usize, to: usize, progress: Fixed) -> Point {
    let start = hub(from);
    let end = hub(to);
    if from == to || progress < Fixed::HALF {
        if let Some(belt) = Belt::at(model, from) {
            let t = if from == to {
                Fixed::HALF
            } else {
                progress + Fixed::HALF
            };
            return belt.position(belt.main_inlet(), t);
        }
    } else if let Some(belt) = Belt::at(model, to) {
        let back = if from > to {
            u8::from(from - to == GRID_WIDTH)
        } else {
            2 + u8::from(to - from == GRID_WIDTH)
        };
        let port = (back + 4 - belt.exits_to) % 4;
        return if port == 0 {
            // Opposing belts can trade a load back and forth, even when
            // the receiving cell also has a normal side feed.
            belt.position(belt.main_inlet(), Fixed::ONE - (progress - Fixed::HALF))
        } else {
            belt.position(1 << (port - 1), progress - Fixed::HALF)
        };
    }
    Point::new(
        start.x + (end.x - start.x) * progress,
        start.y + (end.y - start.y) * progress,
    )
}
