//! A small, centered projection of the current plan, or the flown trail.
//! Both are borrowed directly from the simulation.
use super::render::{Shuttle, heading};
use super::style::{CYAN, LINE, ORANGE, SPACE, VIOLET};
use crate::gallery::play::art::{Tiles, centered};
use crate::gallery::play::orbit::{MAX_NODES, OrbitModel, TrackPoint};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::types::Fixed64;

pub(super) const PINS: [Color; MAX_NODES] = [ORANGE, CYAN, VIOLET];

pub(super) struct Scope {
    center: Point,
    radius: i32,
    extent: i32,
}

impl Scope {
    pub(super) fn fit(center: Point, radius: i32, path: impl Iterator<Item = TrackPoint>) -> Self {
        let extent = path.fold(320, |bound, pt| {
            bound.max(i32::from(pt.x).abs()).max(i32::from(pt.y).abs())
        });
        Self {
            center,
            radius,
            extent,
        }
    }
    pub(super) fn project(&self, point: TrackPoint) -> Point {
        Point::new(
            self.center.x + Fixed::from_ratio(i32::from(point.x) * self.radius, self.extent),
            self.center.y + Fixed::from_ratio(i32::from(point.y) * self.radius, self.extent),
        )
    }
    pub(super) fn trace(
        &self,
        p: &mut PlayPainter<'_, '_>,
        path: impl Iterator<Item = TrackPoint>,
        ink: Color,
    ) {
        let mut previous: Option<Point> = None;
        for point in path.map(|pt| self.project(pt)) {
            if let Some(prev) = previous {
                if (point.x - prev.x).abs() + (point.y - prev.y).abs() < Fixed::ONE {
                    continue;
                }
                p.line(prev, point, ink, Fixed::from_ratio(3, 2));
            }
            previous = Some(point);
        }
    }
}

/// Times on the ruler refer to the next thirty seconds of flight.
pub(super) fn marker(seconds: Fixed64) -> Fixed {
    Fixed::from_int(10) + seconds.to_fixed().clamp(Fixed::ZERO, Fixed::from_int(30)) * 9
}

pub(super) fn plan(
    p: &mut PlayPainter<'_, '_>,
    model: &OrbitModel,
    tiles: &Tiles,
    shuttle: &Shuttle,
) {
    let ink = Color::rgb(166, 165, 209);
    p.line(Point::new(10, 228), Point::new(280, 228), ink, Fixed::ONE);
    for t in 0..=30 {
        let x = 10 + t * 9;
        let h = if t % 5 == 0 { 5 } else { 2 };
        p.line(
            Point::new(x, 228 - h),
            Point::new(x, 228 + h),
            ink,
            Fixed::ONE,
        );
    }
    let draft = marker(Fixed64::from_int(i64::from(model.delay_seconds)));
    p.line(
        Point::new(draft, 215),
        Point::new(draft, 237),
        CYAN,
        Fixed::from_int(2),
    );

    let center = Point::new(398, 232);
    let start = TrackPoint::from_point(model.body().position);
    let route = core::iter::once(start).chain(model.coast().iter().copied());
    let lens = Scope::fit(center, 34, route.clone());
    lens.trace(p, route, LINE);
    tiles.draw(p, 0, centered(center, 16, 16));
    for (i, &ink) in PINS.iter().enumerate() {
        if let Some(node) = model.queue(i) {
            let mark = Point::new(marker(node.at - model.time), 228);
            p.circle(mark, Fixed::from_int(6), SPACE);
            p.circle(mark, Fixed::from_int(4), ink);
            if let Some(pt) = model.node_mark(i) {
                let position = lens.project(pt);
                p.circle(position, Fixed::from_int(5), SPACE);
                p.circle(position, Fixed::from_int(3), ink);
            }
        }
    }
    let velocity = model.body().velocity;
    let nose = heading(velocity.x.to_fixed(), velocity.y.to_fixed());
    shuttle
        .0
        .draw(p, nose, centered(lens.project(start), 17, 17));
}
