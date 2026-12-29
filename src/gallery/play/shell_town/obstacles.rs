//! The sprite rises above its footprint. Scale the contact plane vertically
//! before testing a circle, so a mast or foliage never blocks passage.
use super::coast::Reef;
use super::coast::Sector;
use super::sea::{pos, unit, within};
use super::{Arena, ReefKind, Vec2};
use crate::types::Fixed;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Barrier {
    Island,
    Shoal,
    Boulder(usize),
    Vein(Sector),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Footprint {
    pub at: Vec2,
    pub kind: Barrier,
    radius: i32,
}

const PAD: i32 = 47;
const SQUASH: i32 = 5;
const STRETCH: i32 = 8;

fn flat(v: Vec2) -> Vec2 {
    Vec2::new(v.x, v.y * STRETCH / SQUASH)
}

fn ground(v: Vec2) -> Vec2 {
    Vec2::new(v.x, v.y * SQUASH / STRETCH)
}

impl Reef {
    pub(super) fn footprint(self) -> Footprint {
        let (kind, radius, up) = match self.kind {
            ReefKind::Island(_) => (Barrier::Island, self.side * 41 / 100, self.side / 10),
            ReefKind::Shoal => (Barrier::Shoal, 14, 1),
            ReefKind::Cracked => (Barrier::Vein(self.sector), 15, 1),
        };
        Footprint {
            at: self.base - pos(0, up),
            kind,
            radius,
        }
    }
}

impl Footprint {
    pub(super) fn contains(self, p: Vec2, extra: i32) -> bool {
        within(flat(p - self.at), self.radius + extra)
    }

    /// Closest point on a short segment in the contact plane. Avoid checking
    /// just the two ends of a tow or a shot grazing the edge of a rock.
    fn crosses(self, a: Vec2, b: Vec2, extra: i32) -> bool {
        let d = flat(b - a);
        let to = flat(self.at - a);
        let length2 = d.dot(d);
        let t = if length2.is_zero() {
            Fixed::ZERO
        } else {
            to.dot(d).clamp(Fixed::ZERO, length2) / length2
        };
        within(to - d * t, self.radius + extra)
    }

    /// Project onto the rim and spend the remaining motion along its tangent.
    /// Close to a head-on hit either way is valid. Keep moving along one side
    /// without increasing the speed or pushing an idle shell around the rim.
    pub(super) fn slide(self, from: Vec2, desired: Vec2, extra: i32, steer: bool) -> Vec2 {
        let d = flat(from - self.at);
        let out = if within(d, 0) { pos(0, 1) } else { unit(d) };
        let velocity = desired - from;
        let tangent = unit(ground(Vec2::new(-out.y, out.x)));
        // Use the sign in the contact plane. At a diagonal a screen-space
        // projection alone can change sign mid-turn and get stuck.
        let along = Vec2::new(-out.y, out.x).dot(flat(velocity));
        let r = Fixed::from_int(self.radius + extra) + Fixed::from_ratio(1, 4);
        let contact = self.at + ground(out * r);
        let to_edge = contact - from;
        let speed = (velocity.dot(velocity) - to_edge.dot(to_edge))
            .max(Fixed::ZERO)
            .sqrt();
        let arc = if steer {
            let amount = along.abs().max(speed * 3 / 4).min(speed);
            if along < 0 { -amount } else { amount }
        } else {
            along.clamp(-speed, speed)
        };
        contact + tangent * arc
    }

    pub(super) fn cracked(self) -> bool {
        matches!(self.kind, Barrier::Boulder(_) | Barrier::Vein(_))
    }
}

impl Arena {
    /// A moving origin keeps the neighbourhood bounded. Fixed rocks near
    /// launch and features further afield share the same collision rules.
    fn obstacles(&self, a: Vec2, b: Vec2) -> impl Iterator<Item = Footprint> + '_ {
        let (x, y) = (a.x.to_int(), a.y.to_int());
        let (u, v) = (b.x.to_int(), b.y.to_int());
        let near = self
            .coast
            .sites(
                x.min(u) - PAD,
                y.min(v) - PAD,
                x.max(u) + PAD,
                y.max(v) + PAD,
                false,
            )
            .map(|r| r.footprint());
        let rocks = self.rocks.iter().enumerate().filter_map(move |(i, p)| {
            let p = (*p)?;
            let d = p - a;
            if d.x.abs() > (b.x - a.x).abs() + Fixed::from_int(PAD)
                || d.y.abs() > (b.y - a.y).abs() + Fixed::from_int(PAD)
            {
                return None;
            }
            Some(Footprint {
                at: p - pos(0, 1),
                kind: Barrier::Boulder(i),
                radius: 15,
            })
        });
        rocks.chain(near)
    }

    pub(super) fn obstruction(&self, p: Vec2, extra: i32) -> Option<Footprint> {
        self.obstacles(p, p).find(|o| o.contains(p, extra))
    }

    pub(crate) fn clear_path(&self, a: Vec2, b: Vec2) -> bool {
        !self.obstacles(a, b).any(|o| o.crosses(a, b, 2))
    }

    // At eight pixels per tick even the widest crossing takes at most
    // eight steps. Reserve the entire jump before leaving the near edge.
    pub(super) fn crossing(&self, shelf: Footprint, at: Vec2, radius: i32) -> Option<u8> {
        let mut exit = at;
        for ticks in 1..=8 {
            exit += self.player.velocity;
            if !shelf.contains(exit, radius) {
                // Only the selected shelf is below this arc. Boats, tow
                // lines and ordinary shots all use the solid footprint.
                let start = self.player.pos;
                let blocked = self
                    .obstacles(start, exit)
                    .any(|o| o != shelf && o.crosses(start, exit, radius));
                return (!blocked).then_some(ticks);
            }
        }
        None
    }

    pub(super) fn shatter(&mut self, object: Footprint) {
        match object.kind {
            Barrier::Boulder(i) => self.rocks[i] = None,
            Barrier::Vein(sector) => self.coast.claim(sector),
            _ => return,
        }
        self.burst(super::Effect::Shatter, object.at);
    }
}
