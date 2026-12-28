//! An installed cable leaves both sockets horizontally. Each elbow is a
//! quarter circle, shortened independently when the sockets are close.
use super::style::{SIGNAL_OFF, SIGNAL_ON};
use crate::gallery::play::circuit::{GATE_HALF_HEIGHT, GATE_HALF_WIDTH, SignalSource};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::{Color, Fixed, Point, Rect};

/// At most four bends, with four chords per bend, and the two plugs.
pub(super) struct Lead {
    path: [Point; 22],
    len: usize,
}

// Prefer the usual lane. If a case stands in the way, try either side
// of that case. Only the six installed modules can introduce new lanes.
fn channel(
    from: Point,
    to: Point,
    preferred: Fixed,
    cases: &[Option<(i16, i16)>],
) -> Option<Fixed> {
    let (x0, y0) = (from.x.to_int(), from.y.to_int());
    let (x1, y1) = (to.x.to_int(), to.y.to_int());
    let w = i32::from(GATE_HALF_WIDTH);
    let h = i32::from(GATE_HALF_HEIGHT) + 5;
    let obstacles = cases
        .iter()
        .flatten()
        .map(|&(x, y)| (i32::from(x), i32::from(y)))
        .filter(|&(x, y)| x > x0 - w && x < x1 + w && y0.min(y1) - h <= y && y <= y0.max(y1) + h);
    let clear = |mid: i32| {
        !obstacles.clone().any(|(x, y)| {
            (mid - x).abs() < w + 6
                || (mid > x && (y0 - y).abs() < h)
                || (mid < x && (y1 - y).abs() < h)
        })
    };
    if clear(preferred.to_int()) {
        return Some(preferred);
    }
    obstacles
        .clone()
        .flat_map(|(x, _)| [x + w + 10, x - w - 10])
        .filter(|&mid| x0 + 8 <= mid && mid <= x1 - 8 && clear(mid))
        .min_by_key(|mid| (preferred.to_int() - mid).abs())
        .map(Fixed::from_int)
}

impl Lead {
    pub(super) fn join(
        from: Point,
        to: Point,
        source: SignalSource,
        cases: &[Option<(i16, i16)>],
    ) -> Self {
        let mut lead = Self {
            path: [from; 22],
            len: 1,
        };
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        if dx >= Fixed::from_int(4) {
            // In the narrow gap between inputs and their first gates,
            // keep upward and downward runs off each other's jacks.
            let lane = match source {
                SignalSource::Input(_)
                    if dx <= Fixed::from_int(28) && dy.abs() > Fixed::from_int(42) =>
                {
                    -dy.to_bits().signum()
                }
                SignalSource::Input(i) => i32::from(i) - 1,
                SignalSource::Gate(id) => i32::from(id % 3) - 1,
                SignalSource::None => 0,
            };
            let offset = (dx / 2 - Fixed::from_int(8)).clamp(Fixed::ZERO, Fixed::from_int(8));
            let mid = (from.x + to.x) / 2 + offset * lane;
            if let Some(mid) = channel(from, to, mid, cases) {
                if !dy.is_zero() {
                    lead.via(&[from, Point::new(mid, from.y), Point::new(mid, to.y), to]);
                }
                lead.push(to);
                return lead;
            }
        }
        // Return wires and obstructed spans need a second pair of bends.
        let left = to.x - Fixed::from_int(11);
        let right = from.x + Fixed::from_int(11);
        let clearance = Fixed::from_int(34);
        let row = if dy.abs() >= clearance * 2 {
            (from.y + to.y) / 2
        } else if from.y + to.y < Fixed::from_int(324) {
            from.y.max(to.y) + clearance
        } else {
            from.y.min(to.y) - clearance
        };
        let row = if cases.is_empty() {
            row
        } else {
            let modules = cases
                .iter()
                .flatten()
                .map(|&(x, y)| (i32::from(x), i32::from(y)))
                .filter(|&(x, _)| {
                    (left.min(right).to_int() - 36..=left.max(right).to_int() + 36).contains(&x)
                });
            let y0 = from.y.to_int();
            let y1 = to.y.to_int();
            let candidate = row.to_int();
            core::iter::once(candidate)
                .chain(modules.clone().flat_map(|(_, y)| [y - 32, y + 32]))
                .filter(|&y| {
                    (39..=286).contains(&y) && !modules.clone().any(|(_, cy)| (cy - y).abs() < 25)
                })
                .min_by_key(|&y| ((y - y0).abs() + (y - y1).abs(), (y - candidate).abs()))
                .map_or(row, Fixed::from_int)
        };
        lead.via(&[
            from,
            Point::new(right, from.y),
            Point::new(right, row),
            Point::new(left, row),
            Point::new(left, to.y),
            to,
        ]);
        lead.push(to);
        lead
    }

    fn push(&mut self, pt: Point) {
        if self.path[self.len - 1] != pt {
            self.path[self.len] = pt;
            self.len += 1;
        }
    }

    fn via(&mut self, corners: &[Point]) {
        // Distances from a square corner along the incoming and outgoing
        // tangents. The last and first samples land exactly on the straights.
        const QUARTER: [(i32, i32); 5] = [(256, 0), (158, 19), (75, 75), (19, 158), (0, 256)];
        for bend in corners.windows(3) {
            let mid = bend[1];
            let leg = |at: Point| Point::new(at.x - mid.x, at.y - mid.y);
            let a = leg(bend[0]);
            let b = leg(bend[2]);
            let limit = |d: Point| (d.x.abs() + d.y.abs()) / 2;
            let r = limit(a).min(limit(b)).min(Fixed::from_int(12));
            let along = |v: Fixed| v.clamp(-r, r);
            for (u, v) in QUARTER {
                self.push(Point::new(
                    mid.x + (along(a.x) * u + along(b.x) * v) / 256,
                    mid.y + (along(a.y) * u + along(b.y) * v) / 256,
                ));
            }
        }
    }
    pub(super) fn points(&self) -> &[Point] {
        &self.path[..self.len]
    }
}

pub(super) fn length(a: Point, b: Point) -> Fixed {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    if dx.is_zero() || dy.is_zero() {
        dx.abs() + dy.abs()
    } else {
        (dx * dx + dy * dy).sqrt()
    }
}

/// Arc length controls the wave's speed around the two turns. Settled
/// cables never need to measure their path.
pub(super) fn front(path: &[Point], share: Fixed) -> Option<(usize, Point)> {
    let total = path
        .windows(2)
        .fold(Fixed::ZERO, |s, ab| s + length(ab[0], ab[1]));
    let mut remaining = total * share.clamp(Fixed::ZERO, Fixed::ONE);
    for (i, ab) in path.windows(2).enumerate() {
        let (a, b) = (ab[0], ab[1]);
        let len = length(a, b);
        if !len.is_zero() && remaining <= len {
            let along = |x: Fixed, y: Fixed| x + (y - x) * remaining / len;
            return Some((i, Point::new(along(a.x, b.x), along(a.y, b.y))));
        }
        remaining -= len;
    }
    None
}

/// Paint each finish along the whole lead before the next one. This keeps
/// the edge of one chord from cutting a dark seam across its neighbour.
pub(super) fn jacket(
    p: &mut PlayPainter<'_, '_>,
    points: impl Iterator<Item = Point> + Clone,
    powered: bool,
) {
    let (edge, core, shine) = if powered {
        (
            Color::rgb(0, 142, 194),
            SIGNAL_ON,
            Color::rgb(195, 255, 255),
        )
    } else {
        (
            SIGNAL_OFF,
            Color::rgb(23, 61, 127),
            Color::rgb(98, 150, 209),
        )
    };
    let mut coat = |shift: i32, drop: i32, width: i32, ink: Color| {
        let mut walk = points
            .clone()
            .map(|pt| Point::new(pt.x + Fixed::from_int(shift), pt.y + Fixed::from_int(drop)));
        let Some(mut prev) = walk.next() else {
            return;
        };
        for next in walk {
            if prev == next {
                continue;
            }
            let bounds = Rect::new(
                prev.x.min(next.x),
                prev.y.min(next.y),
                (prev.x - next.x).abs(),
                (prev.y - next.y).abs(),
            );
            if p.visible(bounds.inflate(Fixed::from_int(7))) {
                p.line(prev, next, ink, Fixed::from_int(width));
                if width > 1 && ink.a == 255 {
                    p.circle(next, Fixed::from_ratio(width, 2), ink);
                }
            }
            prev = next;
        }
    };
    coat(0, 3, 7, Color::rgba(5, 34, 74, 55));
    if powered {
        coat(0, 0, 12, Color::rgba(38, 255, 243, 62));
    } else {
        // A slim pale rim distinguishes crossings between two dark cables.
        coat(0, 0, 10, Color::rgba(204, 237, 255, 156));
    }
    coat(0, 0, 7, edge);
    coat(0, 0, 5, core);
    coat(-1, -1, 1, shine);
}
