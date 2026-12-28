use super::field::Field;
use super::model::MarbleModel;
use super::types::{
    Ball, Contact, MAX_BALLS, MAX_PADS, MAX_PARTICLES, MAX_RINGS, Particle, Ring, TRAIL_LEN, Vec2,
    WORLD_LEFT, WORLD_TOP,
};
use crate::tr;
use crate::types::Fixed64;

pub(super) const STEP: Fixed64 = Fixed64::from_ratio(1, 120);

/// The four fixed rails, as end points `(ax, ay, bx, by)`.
pub(crate) const RAILS: [(i16, i16, i16, i16); 4] = [
    (127, 169, 157, 139),
    (323, 139, 353, 169),
    (141, 225, 171, 255),
    (309, 255, 339, 225),
];

impl MarbleModel {
    pub(super) fn random(&mut self) -> u32 {
        let mut value = self.rng;
        value ^= value << 13;
        value ^= value >> 17;
        value ^= value << 5;
        self.rng = value;
        value
    }

    pub(crate) fn spawn_at(&mut self, pos: Vec2, velocity: Vec2) -> bool {
        let Some(slot) = self.balls.iter().position(Option::is_none) else {
            self.notify(tr!(en: "MAXIMUM 8 MARBLES", zh: "最多 8 颗弹珠"));
            return false;
        };
        self.balls[slot] = Some(Ball {
            contact: None,
            pos,
            velocity,
            trail: [Vec2::default(); TRAIL_LEN],
            trail_len: 0,
            trail_clock: Fixed64::ZERO,
            cooldown: [Fixed64::from_int(-99); MAX_PADS],
        });
        true
    }

    pub(crate) fn pulse(&mut self, slot: usize, count: bool) {
        self.pulse_with_gain(slot, count, 165, (0, -100));
    }

    pub(super) fn strike_at(&mut self, slot: usize, offset: Vec2) {
        let distance = offset.length();
        let contact = if distance > Fixed64::from_int(4) {
            (
                ((offset.x / distance) * 100).to_int() as i8,
                ((offset.y / distance) * 100).to_int() as i8,
            )
        } else {
            (0, -100)
        };
        self.pulse_with_gain(slot, false, 190, contact);
    }

    fn pulse_with_gain(&mut self, slot: usize, count: bool, gain: u8, contact: (i8, i8)) {
        let Some(mut pad) = self.pads[slot] else {
            return;
        };
        if count {
            if self.sim_time - pad.last_hit <= Fixed64::from_ratio(105, 1_000) {
                return;
            }
            pad.last_hit = self.sim_time;
        }
        self.impacts[slot] = (contact.0, contact.1, gain);
        pad.pulse = Fixed64::ONE;
        self.pads[slot] = Some(pad);
        if count {
            self.hits = self.hits.saturating_add(1);
            self.emit_pad_sound(slot, gain, false);
        }
        if !self.feedback {
            return;
        }
        let radius = pad.radius * self.field.unit;
        self.rings[self.ring_cursor] = Some(Ring {
            pos: pad.pos,
            radius,
            age: Fixed64::ZERO,
            color: pad.color,
        });
        self.ring_cursor = (self.ring_cursor + 1) % MAX_RINGS;
        // A short spray of two notes and two sprinkles. Aim toward free
        // space so the whole arc stays visible near either side wall.
        let side = if pad.pos.x.to_int() > i64::from(self.field.width) / 2 {
            -1
        } else {
            1
        };
        let up = if pad.pos.y.to_int() - WORLD_TOP < radius.to_int() + 28 {
            1
        } else {
            -1
        };
        for (kind, (x, y)) in [(32, 84), (78, 50), (0, 98), (96, 20)]
            .into_iter()
            .enumerate()
        {
            let dx = Fixed64::from_ratio(x * side, 100);
            let dy = Fixed64::from_ratio(y * up, 100);
            let speed = Fixed64::from_int(52 + i64::from(gain / 6) + i64::from(self.random() % 24));
            self.particles[self.particle_cursor] = Some(Particle {
                pos: Vec2::fixed(pad.pos.x + dx * radius, pad.pos.y + dy * radius),
                velocity: Vec2::fixed(dx * speed, dy * speed - Fixed64::from_int(32)),
                age: Fixed64::ZERO,
                kind: kind as u8,
                color: pad.color,
            });
            self.particle_cursor = (self.particle_cursor + 1) % MAX_PARTICLES;
        }
    }

    pub(super) fn physics_step(&mut self) {
        self.sim_time += STEP;
        let mut target = self.target;
        if self.keys & 1 != 0 {
            target.x = -Fixed64::ONE;
        }
        if self.keys & 2 != 0 {
            target.x = Fixed64::ONE;
        }
        if self.keys & 4 != 0 {
            target.y = -Fixed64::from_ratio(14, 10);
        }
        if self.keys & 8 != 0 {
            target.y = Fixed64::ONE;
        }
        let response = (STEP * Fixed64::from_int(14)).min(Fixed64::ONE);
        self.tilt.x += (target.x - self.tilt.x) * response;
        self.tilt.y += (target.y - self.tilt.y) * response;
        let gx = self.tilt.x * Fixed64::from_int(190);
        let gy = self.gravity * Fixed64::from_int(150) + self.tilt.y * Fixed64::from_int(200);
        let drag = Fixed64::ONE - Fixed64::from_ratio(18, 1_000) * STEP;
        let mut contacts = [(0_i8, 0_i8); MAX_PADS];
        let radius = self.field.ball_radius();
        let mut collision_gain = [0_u8; MAX_PADS];
        for ball in self.balls.iter_mut().flatten() {
            ball.velocity.x = (ball.velocity.x + gx * STEP) * drag;
            ball.velocity.y = (ball.velocity.y + gy * STEP) * drag;
            let speed = ball.velocity.length();
            if speed > Fixed64::from_int(240) {
                let scale = Fixed64::from_int(240) / speed;
                ball.velocity.x = ball.velocity.x * scale;
                ball.velocity.y = ball.velocity.y * scale;
            }
            ball.pos.x += ball.velocity.x * STEP;
            ball.pos.y += ball.velocity.y * STEP;
            Self::collide_walls(ball, self.gravity, self.field);
            for i in 0..RAILS.len() {
                Self::collide_rail(
                    ball,
                    self.field.rail(i),
                    radius + self.field.unit * Fixed64::from_ratio(7, 2),
                );
            }
            let previous = ball.contact.take();
            for (slot, pad) in self.pads.iter().enumerate() {
                let Some(pad) = pad else { continue };
                let mut dx = ball.pos.x - pad.pos.x;
                let mut dy = ball.pos.y - pad.pos.y;
                let minimum = pad.radius * self.field.unit + radius;
                let Some(mut distance) = Vec2::fixed(dx, dy).length_below(minimum) else {
                    continue;
                };
                if distance < Fixed64::from_ratio(1, 10_000) {
                    dx = Fixed64::ONE;
                    dy = Fixed64::ZERO;
                    distance = Fixed64::ONE;
                }
                let nx = dx / distance;
                let ny = dy / distance;
                let normal_speed = ball.velocity.x * nx + ball.velocity.y * ny;
                let returning = previous.filter(|hit| usize::from(hit.slot) == slot);
                if returning.is_none()
                    && normal_speed.is_negative()
                    && self.sim_time - ball.cooldown[slot] > Fixed64::from_ratio(13, 100)
                {
                    ball.cooldown[slot] = self.sim_time;
                    let impact = normal_speed.abs().to_int();
                    let gain = (110 + impact * 3 / 5).clamp(120, 255) as u8;
                    if gain > collision_gain[slot] {
                        collision_gain[slot] = gain;
                        contacts[slot] = ((nx * 100).to_int() as i8, (ny * 100).to_int() as i8);
                    }
                }
                // Integrate a short normal spring at the simulation rate. It
                // only changes the normal component, so a glancing strike
                // can slide away. Resolve deep overlaps immediately (e.g.
                // when the player moves a pad onto a stationary marble).
                let depth = minimum - distance;
                let rebound = returning.map_or_else(
                    || {
                        if normal_speed.is_negative() {
                            -pad.bounce * normal_speed + Fixed64::from_int(21)
                        } else {
                            normal_speed
                        }
                    },
                    |hit| hit.exit_speed,
                );
                let accelerated = normal_speed + depth * 18;
                let compress = (returning.is_some() || normal_speed.is_negative())
                    && depth < radius * Fixed64::from_ratio(4, 5)
                    && accelerated * STEP < depth;
                let impulse = if compress {
                    ball.contact = Some(Contact {
                        slot: slot as u8,
                        exit_speed: rebound,
                    });
                    accelerated - normal_speed
                } else {
                    ball.pos = Vec2::fixed(
                        pad.pos.x + nx * (minimum + Fixed64::from_ratio(8, 100)),
                        pad.pos.y + ny * (minimum + Fixed64::from_ratio(8, 100)),
                    );
                    rebound - normal_speed
                };
                ball.velocity.x += impulse * nx;
                ball.velocity.y += impulse * ny;
            }
            ball.trail_clock += STEP;
            if ball.trail_clock >= Fixed64::from_ratio(1, 20) {
                ball.trail_clock -= Fixed64::from_ratio(1, 20);
                if self.trails {
                    if ball.trail_len == TRAIL_LEN {
                        ball.trail.copy_within(1..TRAIL_LEN, 0);
                        ball.trail_len -= 1;
                    }
                    ball.trail[ball.trail_len] = ball.pos;
                    ball.trail_len += 1;
                } else {
                    ball.trail_len = 0;
                }
            }
        }
        self.collide_balls();
        for ball in self.balls.iter_mut().flatten() {
            ball.pos = self.field.bounded(ball.pos, Fixed64::ZERO);
        }
        for (slot, gain) in collision_gain.into_iter().enumerate() {
            if gain != 0 {
                self.pulse_with_gain(slot, true, gain, contacts[slot]);
            }
        }
    }

    fn collide_walls(ball: &mut Ball, gravity: Fixed64, field: Field) {
        let restitution = Fixed64::from_ratio(96, 100);
        if ball.pos.x < Fixed64::from_int(WORLD_LEFT) {
            ball.pos.x = Fixed64::from_int(WORLD_LEFT);
            ball.velocity.x = ball.velocity.x.abs() * restitution;
        }
        if ball.pos.x > Fixed64::from_int(field.right()) {
            ball.pos.x = Fixed64::from_int(field.right());
            ball.velocity.x = -ball.velocity.x.abs() * restitution;
        }
        if ball.pos.y < Fixed64::from_int(WORLD_TOP) {
            ball.pos.y = Fixed64::from_int(WORLD_TOP);
            ball.velocity.y = ball.velocity.y.abs() * restitution;
        }
        if ball.pos.y > Fixed64::from_int(field.bottom()) {
            ball.pos.y = Fixed64::from_int(field.bottom());
            let boost = Fixed64::from_int(115) + gravity * Fixed64::from_int(26);
            ball.velocity.y = -(ball.velocity.y.abs() * restitution).max(boost);
            ball.velocity.x += (Fixed64::from_int(i64::from(field.width)) / 2 - ball.pos.x)
                * Fixed64::from_ratio(17, 100);
        }
    }

    fn collide_rail(ball: &mut Ball, rail: (i64, i64, i64, i64), minimum: Fixed64) {
        let (ax, ay, bx, by) = rail;
        let a = Vec2::new(ax, ay);
        let delta = Vec2::new(bx - ax, by - ay);
        let denominator = delta.x * delta.x + delta.y * delta.y;
        let t = ((ball.pos.x - a.x) * delta.x + (ball.pos.y - a.y) * delta.y) / denominator;
        let t = t.clamp(Fixed64::ZERO, Fixed64::ONE);
        let closest = Vec2::fixed(a.x + delta.x * t, a.y + delta.y * t);
        let mut normal = Vec2::fixed(ball.pos.x - closest.x, ball.pos.y - closest.y);
        let Some(mut distance) = normal.length_below(minimum) else {
            return;
        };
        if distance < Fixed64::from_ratio(1, 10_000) {
            normal = Vec2::fixed(-delta.y, delta.x);
            distance = normal.length();
        }
        normal.x = normal.x / distance;
        normal.y = normal.y / distance;
        ball.pos = Vec2::fixed(
            closest.x + normal.x * (minimum + Fixed64::from_ratio(5, 100)),
            closest.y + normal.y * (minimum + Fixed64::from_ratio(5, 100)),
        );
        let speed = ball.velocity.x * normal.x + ball.velocity.y * normal.y;
        if speed.is_negative() {
            let impulse = Fixed64::from_ratio(19, 10) * speed;
            ball.velocity.x -= impulse * normal.x;
            ball.velocity.y -= impulse * normal.y;
        }
    }

    fn collide_balls(&mut self) {
        let diameter = self.field.ball_radius() * 2;
        for left_slot in 0..MAX_BALLS {
            for right_slot in (left_slot + 1)..MAX_BALLS {
                let (left, right) = self.balls.split_at_mut(right_slot);
                let (Some(a), Some(b)) = (&mut left[left_slot], &mut right[0]) else {
                    continue;
                };
                let mut delta = Vec2::fixed(b.pos.x - a.pos.x, b.pos.y - a.pos.y);
                let Some(mut distance) = delta.length_below(diameter) else {
                    continue;
                };
                if distance < Fixed64::from_ratio(1, 10_000) {
                    delta = Vec2::fixed(Fixed64::ONE, Fixed64::ZERO);
                    distance = Fixed64::ONE;
                }
                let normal = Vec2::fixed(delta.x / distance, delta.y / distance);
                let overlap = (diameter - distance) / Fixed64::from_int(2);
                a.pos.x -= normal.x * overlap;
                a.pos.y -= normal.y * overlap;
                b.pos.x += normal.x * overlap;
                b.pos.y += normal.y * overlap;
                let relative = (b.velocity.x - a.velocity.x) * normal.x
                    + (b.velocity.y - a.velocity.y) * normal.y;
                if relative.is_negative() {
                    a.velocity.x += relative * normal.x;
                    a.velocity.y += relative * normal.y;
                    b.velocity.x -= relative * normal.x;
                    b.velocity.y -= relative * normal.y;
                }
            }
        }
    }
}
