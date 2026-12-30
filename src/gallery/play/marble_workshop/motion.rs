//! Positions are in board pixels. Velocity is per 120 Hz simulation step.
//! The guide and live ball share the same field, walls and narrow phase.
use super::{BASE, Floor, Kind, Marble, Part, RISE, Theme, Vec2, Workshop, f, point};
use crate::types::Fixed;

pub(crate) const BALL: i32 = 5;
const GRAVITY: Fixed = Fixed::from_bits(7);
const SPEED: Fixed = Fixed::from_bits(960);
// The final timeout only matters if the ball gets caught in a moving gate.
pub(super) const MAX_FLIGHT: u16 = 720;
pub(super) const SETTLE: u16 = 265;

#[derive(Clone, Copy, Debug)]
pub(super) struct Ride {
    pub(super) start: Vec2,
    pub(super) end: Vec2,
    pub(super) left: u8,
    pub(super) total: u8,
    pub(super) bend: i8,
}

// Centreline of the inlaid side tracks, from the socket to the lip.
// The tangent at the lip is (78, -132) on the left and mirrored on the right.
pub(crate) fn bend_at(mouth: Vec2, side: i32, t: Fixed) -> Vec2 {
    mouth - Vec2::new((t * 18 + t * (Fixed::ONE - t) * 96) * side, t * t * 66)
}

impl Ride {
    pub(super) fn position(self) -> Vec2 {
        if self.bend != 0 {
            let frame = i32::from(self.total - self.left);
            let side = i32::from(self.bend);
            let mouth = self.end + point(18 * side, 66);
            return if frame < 4 {
                self.start + (mouth - self.start) * Fixed::from_ratio(frame, 4)
            } else {
                bend_at(
                    mouth,
                    side,
                    Fixed::from_ratio(frame - 4, i32::from(self.total) - 4),
                )
            };
        }
        let u = Fixed::ONE - Fixed::from_ratio(i32::from(self.left), i32::from(self.total));
        self.start + (self.end - self.start) * u + Vec2::new(Fixed::ZERO, u * (Fixed::ONE - u) * 16)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Shot {
    pub(crate) pos: Vec2,
    pub(crate) vel: Vec2,
    pub(crate) age: u16,
    pub(crate) spin: Fixed,
    pub(super) pierced: bool,
    pub(super) fire: bool,
    pub(super) voltage: bool,
    pub(super) bank: u8,
    pub(super) spring: bool,
    pub(super) ride: Option<Ride>,
    pub(super) leaving: Option<(usize, usize)>,
    pub(super) drift: i8,
    pub(super) boosts: u8,
    pub(super) bends: u8,
    pub(super) cleared: bool,
}

impl Shot {
    pub(crate) fn track_mask(&self) -> u8 {
        if self.age >= SETTLE || self.cleared {
            3
        } else {
            self.bends
        }
    }

    pub(crate) fn track_open(&self, p: Part) -> bool {
        self.track_mask() & p.track_bit() == 0
    }

    // The guide can run through the curve as well. A glancing shot and a
    // straight shot have different tangents when they leave the lip.
    pub(super) fn enter_bend(&mut self, p: Part, center: Vec2, hit: Contact) {
        let side = p.side();
        let skew = (hit.normal.x * self.vel.y - hit.normal.y * self.vel.x).clamp(-f(3), f(3));
        self.bends |= p.track_bit();
        self.leaving = Some((hit.floor, hit.index));
        self.ride = Some(Ride {
            start: self.pos,
            end: bend_at(center, side, Fixed::ONE),
            total: 30,
            left: 30,
            bend: side as i8,
        });
        self.vel = Vec2::new(f(side * 2) + skew / 3, -Fixed::from_bits(865));
    }

    pub(super) fn ready(origin: Vec2, angle: Fixed) -> Self {
        let axis = Vec2::heading(angle - f(90));
        Self {
            pos: origin + axis * f(24),
            vel: axis * SPEED,
            age: 0,
            spin: Fixed::ZERO,
            pierced: false,
            fire: false,
            voltage: false,
            bank: 0,
            spring: false,
            ride: None,
            leaving: None,
            drift: 0,
            boosts: 0,
            bends: 0,
            cleared: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    pub(super) floor: usize,
    pub(super) index: usize,
    pub(super) normal: Vec2,
    pub(super) depth: Fixed,
    pub(super) along: Fixed,
    pub(super) close: bool,
}

pub(crate) fn offset(level: usize) -> Vec2 {
    point(0, -(level as i32) * RISE)
}

pub(crate) fn track(x: Fixed, half: Fixed) -> Fixed {
    let u = (x - f(128)) / half;
    let q = u * u;
    f(240) - q * q * 16
}

fn test_ball(d: Vec2, radius: Fixed) -> Option<(Vec2, Fixed)> {
    if d.x.abs() >= radius || d.y.abs() >= radius {
        return None;
    }
    let r2 = d.dot(d);
    if r2 >= radius * radius {
        return None;
    }
    let dist = r2.sqrt();
    let normal = if dist < Fixed::from_bits(16) {
        point(0, 1)
    } else {
        d / dist
    };
    Some((normal, radius - dist))
}

fn contact(p: Part, mut d: Vec2, theme: Theme, tick: u32) -> Option<(Vec2, Fixed, Fixed, bool)> {
    let mut radius = f(i32::from(p.r) + BALL);
    let mut along = Fixed::ZERO;
    if p.kind == Kind::Gate {
        // Two opposing stainless arcs. Both ends are rounded. The small
        // gap near a tip is still playable at every animation speed.
        let length = d.length();
        let ring = f(p.r.into());
        let reach = f(BALL + 3);
        if (length - ring).abs() >= reach {
            return None;
        }
        let axis = Floor::gate_vector(tick);
        let tangent = Vec2::new(-axis.y, axis.x);
        let a = d.dot(axis);
        let b = d.dot(tangent);
        let closest = if a.abs() * 4 >= b.abs() * 3 {
            (d / length) * ring
        } else {
            axis * f(if a.is_negative() { -22 } else { 22 })
                + tangent * f(if b.is_negative() { -29 } else { 29 })
        };
        d = d - closest;
        radius = reach;
    } else if p.dx != 0 {
        (d, along) = p.closest(d);
    } else if theme == Theme::Theatre && p.kind == Kind::Boss && p.shield {
        if let Some((n, z)) = test_ball(d - point(0, 18), f(15)) {
            return Some((n, z, along, true));
        }
    } else if theme == Theme::Windows && p.shield {
        if let Some((n, z)) = test_ball(d - point(14, -12), f(13)) {
            return Some((n, z, along, true));
        }
        let nearest = Vec2::new(d.x.clamp(-f(17), f(17)), d.y.clamp(-f(13), f(13)));
        d = d - nearest;
        radius = f(BALL + 2);
    } else if p.kind == Kind::Warp || p.kind == Kind::Hoop {
        radius -= f(6);
    }
    test_ball(d, radius).map(|(n, z)| (n, z, along, false))
}

impl Workshop {
    pub(crate) fn origin(&self) -> Vec2 {
        point(128, BASE) + offset(self.level as usize)
    }

    pub(super) fn launch(&self) -> Shot {
        let mut shot = Shot::ready(self.origin(), self.angle);
        let room = &self.rooms[self.level as usize];
        // Above a 3:2 aspect ratio the launch ramps are farther
        // sideways. Scale the available range just as on tall summits.
        let reach = room.loft.max(self.half - f(192));
        if reach > Fixed::ZERO {
            shot.vel = shot.vel * (Fixed::ONE + reach / RISE).sqrt();
        }
        shot
    }
    pub(crate) fn muzzle(&self) -> Vec2 {
        self.launch().pos
    }

    fn gravity(&self, shot: &mut Shot, tick: u32) {
        shot.vel.y = (shot.vel.y + GRAVITY).min(f(5));
        let magnetic = self.run.theme == Theme::Magnet;
        if (!magnetic && self.run.theme != Theme::Deep) || shot.age > SETTLE {
            return;
        }
        for level in self.level as usize..self.run.floors() as usize {
            let floor = &self.rooms[level];
            for &p in floor.parts() {
                if p.hp == 0 || !matches!(p.kind, Kind::Magnet | Kind::Hoop) {
                    continue;
                }
                let d = floor.center(p, tick) + offset(level) - shot.pos;
                if d.x.abs() > f(84) || d.y.abs() > f(84) {
                    continue;
                }
                let dist = d.length();
                if dist.is_zero() || dist >= f(84) {
                    continue;
                }
                let force = if !magnetic {
                    26
                } else if self.current() == Marble::Iron {
                    44
                } else {
                    14
                };
                let accel = Fixed::from_bits(force) * (f(84) - dist) / 84;
                shot.vel += (d / dist) * accel;
            }
        }
    }

    pub(super) fn advance_shot(&self, shot: &mut Shot, tick: u32) -> bool {
        shot.age += 1;
        if let Some(mut rail) = shot.ride {
            rail.left -= 1;
            let pos = rail.position();
            shot.spin += (pos.x - shot.pos.x) * 11;
            shot.pos = pos;
            shot.ride = (rail.left != 0).then_some(rail);
            return false;
        }
        self.gravity(shot, tick);
        if shot.age > SETTLE {
            // After the energetic part of a shot the bed tips toward a
            // side lane. Reverse the tilt only if it sits in a deep pocket.
            if shot.drift == 0 {
                shot.drift = if shot.pos.x < f(128) { -1 } else { 1 };
            }
            if (shot.age - SETTLE) % 105 == 0 {
                shot.drift = -shot.drift;
            }
            let slope = f(i32::from(shot.drift));
            let gap = self.half - (shot.pos.x - f(128)).abs();
            if gap > f(10) {
                shot.vel.x = (shot.vel.x + slope * Fixed::from_bits(17)).clamp(-f(4), f(4));
            } else {
                shot.vel.x = shot.vel.x * Fixed::from_bits(206);
            }
            shot.vel.y = (shot.vel.y + Fixed::from_bits(10)).min(f(6));
        }
        shot.pos += shot.vel;
        shot.spin += shot.vel.x * 11;
        let side = self.half - f(BALL);
        let mut hit = false;
        if shot.pos.x < f(128) - side || shot.pos.x > f(128) + side {
            shot.pos.x = shot.pos.x.clamp(f(128) - side, f(128) + side);
            let gain = if shot.age > SETTLE {
                Fixed::from_bits(45)
            } else if shot.bank < self.run.bank {
                shot.bank += 1;
                Fixed::from_bits(285)
            } else {
                Fixed::from_bits(234)
            };
            shot.vel.x = (-shot.vel.x * gain).clamp(-f(5), f(5));
            hit = true;
        }
        let top = f(17) - f(i32::from(self.run.floors() - 1) * RISE) - (self.height - f(256));
        if shot.pos.y < top {
            shot.pos.y = top;
            shot.vel.y = shot.vel.y.abs() * Fixed::from_bits(224);
            hit = true;
        }
        hit
    }

    pub(super) fn collision(&self, shot: &Shot, tick: u32) -> Option<Contact> {
        if shot.ride.is_some() {
            return None;
        }
        for level in self.level as usize..self.run.floors() as usize {
            let local = shot.pos - offset(level);
            let floor = &self.rooms[level];
            if local.y < f(-4) - floor.loft || local.y > f(212) {
                continue;
            }
            for (index, &p) in floor.parts().iter().enumerate() {
                if p.hp == 0
                    || shot.leaving == Some((level, index))
                    || (p.kind == Kind::Bend && !shot.track_open(p))
                {
                    continue;
                }
                let d = local - floor.center(p, tick);
                if d.x.abs() > f(56) || d.y.abs() > f(56) {
                    continue;
                }
                if let Some((normal, depth, along, close)) = contact(p, d, self.run.theme, tick) {
                    return Some(Contact {
                        floor: level,
                        index,
                        normal,
                        depth,
                        along,
                        close,
                    });
                }
            }
        }
        None
    }

    pub(super) fn clear_exit(&self, shot: &mut Shot) {
        if let Some((level, n)) = shot.leaving {
            let room = &self.rooms[level];
            let p = room.parts()[n];
            let d = shot.pos - offset(level) - room.center(p, self.tick);
            if shot.ride.is_none() && contact(p, d, self.run.theme, self.tick).is_none() {
                shot.leaving = None;
            }
        }
    }

    pub(crate) fn guide(&self, mut dot: impl FnMut(Vec2, bool)) {
        let mut shot = self.launch();
        let bonus = (self.rooms[self.level as usize].loft.to_int() / 6) as u32;
        let limit = if self.aiming {
            78 + bonus
        } else {
            39 + bonus / 2
        };
        for i in 1..=limit {
            let tick = self.tick.wrapping_add(i);
            let bank = self.advance_shot(&mut shot, tick);
            let mut contact = false;
            if let Some(hit) = self.collision(&shot, tick) {
                let room = &self.rooms[hit.floor];
                let p = room.parts()[hit.index];
                if self.aiming && p.kind == Kind::Bend && shot.vel.dot(hit.normal) < Fixed::ZERO {
                    shot.enter_bend(p, room.center(p, tick) + offset(hit.floor), hit);
                } else {
                    contact = true;
                }
            }
            if i % 2 == 0 || bank || contact {
                dot(shot.pos, contact);
            }
            if contact || shot.pos.y >= self.origin().y {
                break;
            }
        }
    }
}
