//! Boats travel on the water beside the crab and wait offshore when it
//! crosses a sandbar. Their gun and their sprite share the same position.
use super::sea::{pos, unit, within};
use super::{Hull, Town, Vec2};
use crate::types::Fixed;

impl Town {
    pub(crate) fn pet(&self) -> Vec2 {
        let p = self.sea.player.pos;
        let a = Fixed::from_int((self.frame_time() % 181 * 360 / 181) as i32);
        let step = Vec2::new(Fixed::sin_deg(a) * 34, Fixed::cos_deg(a) * 18);
        if !self.roaming() {
            return p + step;
        }
        // Draw the orbit in on the near side without jumping through the
        // player or firing from inside an island on the opposite side.
        for part in (1..=5).rev() {
            let at = p + step * Fixed::from_ratio(part, 5);
            if self.sea.obstruction(at, 7).is_none() && self.sea.clear_path(p, at) {
                return at;
            }
        }
        p
    }
    fn boat_lane(&self, p: Vec2, index: usize) -> bool {
        if self.sea.escorts[1 - index].is_some_and(|at| within(at - p, 28)) {
            return false;
        }
        if !self.roaming() {
            return true;
        }
        self.sea.depth(p) >= 8 && self.sea.obstruction(p, 12).is_none()
    }

    fn escort_step(&self, i: usize) -> Option<Vec2> {
        let sign = if i == 0 { 1 } else { -1 };
        let sway = Fixed::sin_deg(Fixed::from_int(i32::from(self.sea.elapsed) * 2));
        let p = self.sea.player.pos;
        let goal = self.sea.size.edge(
            p + pos(-49 * sign, 24) + Vec2::new(sway * 8, sway * 9),
            64,
            17,
        );
        let Some(at) = self.sea.escorts[i] else {
            // A dry inlet need not have a landing. Check again after a
            // few strides rather than scanning the entire beach every tick.
            if self.sea.elapsed > 1 && self.sea.elapsed % 18 != 0 {
                return None;
            }
            for shift in [
                pos(0, 0),
                pos(0, -44),
                pos(-16 * sign, 22),
                pos(84 * sign, 12),
            ] {
                let q = self.sea.size.edge(goal + shift, 64, 17);
                if self.boat_lane(q, i) && !within(q - p, 30) {
                    return Some(q);
                }
            }
            return None;
        };
        if self.sea.size.distant(at, 22) {
            return None;
        }
        // Give way instead of freezing under the shell on a tight reversal.
        let away = at - p;
        if within(away, 30) {
            let v = if within(away, 1) {
                pos(-3 * sign, 0)
            } else {
                unit(away) * Fixed::from_int(3)
            };
            let turn = Vec2::new(-v.y, v.x);
            for step in [v, turn, -turn] {
                if self.boat_lane(at + step, i) {
                    return Some(at + step);
                }
            }
        }
        let delta = goal - at;
        if within(delta, 2) && self.boat_lane(at, i) {
            return Some(at);
        }
        let steering = unit(delta);
        let fore = steering * Fixed::from_ratio(11, 4);
        let side = Vec2::new(-steering.y, steering.x) * Fixed::from_int(sign * 2);
        let toward = fore * Fixed::HALF;
        for step in [fore, toward + side, toward - side, side, -side] {
            let next = at + step;
            if self.boat_lane(next, i) && !within(next - p, 26) && within(next - goal, 130) {
                return Some(next);
            }
        }
        Some(at)
    }

    pub(super) fn sail_escorts(&mut self) {
        if self.home.towns() == 0 {
            return;
        }
        for i in 0..if self.home.hull() == Hull::Fleet {
            2
        } else {
            1
        } {
            self.sea.escorts[i] = self.escort_step(i);
        }
    }
}
