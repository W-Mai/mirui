use super::art::*;
use crate::gallery::play::marble_workshop::{Floor, Kind, Part, Phase, Theme, Workshop, bend_at};
use crate::gallery::play::plane::Vec2;
use crate::prelude::*;

impl Frame<'_, '_, '_> {
    pub(super) fn floor(&mut self, floor: &Floor, base: Vec2, game: &Workshop) {
        if self.theme == Theme::Vinyl {
            let vinyl = self.screen(rect(
                base + xy(128, 100) + Vec2::new(Fixed::ZERO, floor.record_shift()),
                202,
                202,
            ));
            self.art.vinyl.draw(&mut self.p, vinyl);
            self.still(
                7,
                base + xy(228, 78) + Vec2::new(swing(self.t, 1) * 3, floor.record_shift()),
                27,
                82,
            );
        }
        for &p in floor.parts().iter().filter(|p| p.kind == Kind::Bend) {
            let at = base + floor.center(p, self.tick);
            self.bend(
                p,
                at,
                game.phase != Phase::Flying || game.shot.track_open(p),
            );
        }
        let mut link = None;
        for &p in floor.parts() {
            if p.hp == 0 {
                continue;
            }
            let c = base + floor.center(p, self.tick);
            match p.kind {
                Kind::Coil | Kind::Lantern => {
                    if let Some(prev) = link {
                        let mid = (c + prev) * Fixed::HALF
                            + xy(0, if p.kind == Kind::Coil { 6 } else { 4 });
                        let color = if p.kind == Kind::Coil {
                            Color::rgb(250, 125, 55)
                        } else {
                            Color::rgba(131, 52, 21, 180)
                        };
                        self.line(prev, mid, color, Fixed::ONE);
                        self.line(mid, c, color, Fixed::ONE);
                    }
                    link = Some(c);
                }
                Kind::Hoop => {
                    let left = p.x < 128;
                    let anchor = Vec2::new(
                        if left {
                            self.area.x
                        } else {
                            self.area.x + self.area.w
                        },
                        c.y - f(28),
                    );
                    let d = c - anchor;
                    let bend = swing(self.tick, 1) * 12;
                    let mut prev = anchor;
                    for n in 1..=8 {
                        let k = Fixed::from_ratio(n, 8);
                        let joint = anchor
                            + d * k
                            + Vec2::new(Fixed::ZERO, bend * k * (Fixed::ONE - k) * 4);
                        self.line(prev, joint, ICE.scale_alpha(184), Fixed::ONE);
                        let wing = xy(if left { 3 } else { -3 }, (9 - n) * 2);
                        self.line(prev, prev + wing, ICE.scale_alpha(110), Fixed::ONE);
                        self.line(
                            prev,
                            prev - Vec2::new(-wing.x, wing.y),
                            ICE.scale_alpha(110),
                            Fixed::ONE,
                        );
                        prev = joint;
                    }
                }
                _ => {}
            }
        }
        for &p in floor
            .parts()
            .iter()
            .filter(|p| !p.objective() && p.hp > 0 && p.kind != Kind::Bend)
        {
            let c = base + floor.center(p, self.tick);
            if self.visible(rect(c, 112, 112)) {
                self.fixture(c, p, p.kind == Kind::Gate && floor.targets() == 1);
            }
        }
        for &p in floor.parts().iter().filter(|p| p.objective()) {
            let c = base + floor.center(p, self.tick);
            if !self.visible(rect(c, 90, 84)) {
                continue;
            }
            if p.hp > 0 {
                self.target(c, p, floor.targets());
            } else if self.theme == Theme::Flats {
                self.bead(c, f(14), GOLD.scale_alpha(56));
                if p.kind == Kind::Boss {
                    self.still(6, c, 48, 42);
                } else {
                    self.still(2, c, 18, 24);
                }
            } else if self.theme == Theme::Vinyl {
                self.still(2, c, 20, 20);
            }
        }
    }

    fn target(&mut self, v: Vec2, p: Part, remaining: usize) {
        use Theme::*;
        let boss = p.kind == Kind::Boss;
        let mut id = if let Kind::Target(n) = p.kind { n } else { 3 };
        let clock = self.t.wrapping_add(p.x as u32);
        let bob = swing(clock, 2);
        let mut at = v + Vec2::new(Fixed::ZERO, bob * 2);
        let bump = if p.flash > 0 {
            1 + i32::from(p.flash) / 5
        } else {
            0
        };
        let (width, height) = match self.theme {
            Vinyl => {
                at = v;
                if boss {
                    if remaining > 1 {
                        id = 4;
                    }
                    (34, 34)
                } else {
                    (21 + bump, 21 + bump)
                }
            }
            Windows if !boss && p.shield => {
                self.still(5, v, 46, 38);
                self.still(id, v + xy(0, 5), 21 + bump, 19);
                self.still(7, v + xy(14, -12), 14, 14);
                return;
            }
            Flats => {
                id = if boss { 4 } else { 1 };
                if boss { (47, 39) } else { (18, 25) }
            }
            Pocket if boss => {
                let hand = at + Vec2::new(swing(clock, 3) * 3 - f(9), f(19));
                self.still(id, at, 50, 53);
                self.pose(if bob.is_negative() { 24 } else { 25 }, hand, 39, 38);
                self.health(v, p.hp);
                return;
            }
            Forge | Ink if !boss && id == 1 => (35, 18 + (bob * 4).to_int()),
            Hotpot if boss => (64, 41),
            Hotpot if id == 2 => (37, 23),
            Deep if !boss => (38, 19),
            Theatre if boss => (58, 51),
            _ if boss => (51, 48),
            Theatre | Pond | Ink => (32, 28),
            Pocket => (32, 25),
            _ => (28, 28),
        };
        let breath = if self.theme == Vinyl {
            0
        } else {
            bob.round().to_int()
        };
        self.still(id, at, width + bump + breath, height - bump - breath);
        if self.theme == Vinyl && !boss {
            self.ring(v, 11, GOLD.scale_alpha(197));
        }
        if p.shield {
            if boss && self.theme == Theatre {
                self.still(11, at + xy(0, 18), 26, 15);
            } else {
                self.still(4, at + xy(0, 10), 26, 20);
            }
        }
        if boss && self.theme != Vinyl {
            self.health(v, p.hp);
        } else if p.hp > 1 {
            for x in [-3, 3] {
                self.bead(v + xy(x, -16), f(3), INK);
                self.bead(v + xy(x, -16), Fixed::from_bits(435), WHITE);
            }
        }
    }

    fn health(&mut self, v: Vec2, hp: u8) {
        for n in 0..i32::from(hp) {
            let pip = v + xy(7 * n - ((i32::from(hp) - 1) * 7) / 2, -27);
            self.bead(pip, f(3), INK);
            self.bead(pip, f(2), GOLD);
        }
    }

    fn bend(&mut self, p: Part, mouth: Vec2, open: bool) {
        let side = p.side();
        let box_at = rect(mouth - xy(16 * side, 32), 60, 92);
        if !self.visible(box_at) {
            return;
        }
        let src = Rect::new(
            if side > 0 { 0 } else { 60 },
            self.theme as i32 * 92,
            60,
            92,
        );
        let dst = self.screen(box_at);
        self.art.bends.region(&mut self.p, src, dst);
        let stamp = match self.theme {
            Theme::Candy | Theme::Pond => 7,
            Theme::Forge | Theme::Pocket | Theme::Flats => 11,
            Theme::Magnet => 0,
            Theme::Windows | Theme::Hotpot => 4,
            Theme::Ink | Theme::Theatre => 7,
            Theme::Deep => 6,
            Theme::Vinyl => 2,
        };
        let target = self.screen(rect(mouth, 18, 18));
        self.sheet
            .overlay(&mut self.p, stamp, target, if open { 255 } else { 66 });
        if open {
            let u = Fixed::from_ratio((self.t % 144) as i32, 144);
            for i in 0..3 {
                let t = u - Fixed::from_ratio(i, 17);
                if t > Fixed::from_bits(32) {
                    let at = bend_at(mouth, side, t);
                    self.bead(
                        at,
                        Fixed::from_bits(540 - i * 104),
                        WHITE.scale_alpha((240 - i * 62) as u8),
                    );
                }
            }
        }
    }

    fn fixture(&mut self, c: Vec2, p: Part, open: bool) {
        use Kind::*;
        let pulse = i32::from(p.flash) / 4;
        let tilt = self.theme as u8 * 4 + u8::from(p.dy < 0);
        let size = i32::from(p.r) * 2 + 2;
        let length = i32::from(p.dx) * 2 + size;
        match p.kind {
            Peg => {
                let (id, side) = match self.theme {
                    Theme::Hotpot if p.r > 5 => (6, 26),
                    Theme::Windows if p.r > 5 => (6, 21),
                    Theme::Windows if p.r > 4 => (4, 15),
                    Theme::Deep => (0, 8),
                    Theme::Theatre => (0, 13),
                    _ => (0, size),
                };
                self.still(id, c, side + pulse, side + pulse);
            }
            Kicker => {
                if self.theme == Theme::Theatre {
                    self.pose(tilt, c, 48 + pulse, 48 - pulse);
                } else if self.theme == Theme::Candy {
                    let stretch = swing(self.t, 2).round().to_int();
                    self.still(7, c, 26 + pulse + stretch, 26 - pulse - stretch);
                } else {
                    self.ramp(c, p, true);
                }
            }
            Warp => {
                let twist = f((self.t % 180) as i32) * 2;
                let n = match self.theme {
                    Theme::Candy
                    | Theme::Theatre
                    | Theme::Pond
                    | Theme::Magnet
                    | Theme::Ink
                    | Theme::Forge => 6,
                    _ => 0,
                };
                if n == 0 {
                    self.bead(c, f(12), INK);
                    self.ring(c, 12, ICE);
                    for j in 0..3 {
                        let at = c + Vec2::heading(twist + f(j * 120)) * f(8);
                        self.bead(at, f(2), ICE);
                    }
                } else {
                    self.still(n, c, size + 5 + pulse, size + 5 + pulse);
                    for j in 0..3 {
                        let at = c + Vec2::heading(twist + f(j * 120)) * f(size / 3);
                        self.bead(at, Fixed::ONE, WHITE);
                    }
                }
            }
            Ramp if self.theme == Theme::Magnet && p.r >= 6 => self.pose(tilt, c, 48, 48),
            Ramp if self.theme == Theme::Forge && p.dy == 0 => self.still(7, c, length, size),
            Ramp if self.theme == Theme::Forge => self.pose(tilt, c, 46, 30),
            Ramp => self.ramp(c, p, false),
            Coil => self.still(5, c, 26 + pulse, 26 + pulse),
            Pad => {
                let id = if p.flip { 11 } else { 5 };
                if p.dy == 0 {
                    self.still(id, c, length + 4 + pulse, size - pulse + 2);
                } else {
                    self.pose(tilt + u8::from(p.flip) * 2, c, 48 + pulse, 48 - pulse);
                }
            }
            Magnet => self.pose(if p.x < 128 { 14 } else { 15 }, c, 48, 48),
            Panel => self.pose(tilt + u8::from(p.dy.abs() <= 4) * 2, c, 48, 48),
            Thread => {
                let left = c - p.axis();
                let right = c + p.axis();
                let mid = c + xy(0, pulse - 1);
                for v in [left, right] {
                    self.line(v, mid, GOLD, f(2));
                    self.line(v, mid, WHITE, Fixed::HALF);
                    self.still(5, v + xy(0, 4), 7, 19);
                }
            }
            Lantern => {
                let angle = swing(self.t.wrapping_add(p.x as u32), 2) * 8;
                if angle.abs() > f(4) {
                    self.pose(30 + u8::from(angle.is_negative()), c, 44, 44);
                } else {
                    self.still(5, c, 21, 28);
                }
            }
            Roll => self.pose(tilt, c, 48, 48),
            Hoop => self.still(5, c, size + 3 + pulse, size + 3 + pulse),
            Chute => self.pose(tilt, c, 48, 48),
            Gate => {
                // The chrome caps follow the same two rotating arcs as
                // the collision test, including the rounded ends.
                let angle = f((self.tick % 720) as i32) / 2;
                for side in [0, 180] {
                    if open {
                        let dir = Vec2::heading(angle + f(side + 90));
                        let v = c + dir * f(36);
                        // Inward chevrons rotate with the gap. Keep the
                        // aiming line clear along its centre.
                        let arm = Vec2::new(-dir.y, dir.x) * f(4);
                        self.line(v + arm, v - dir * f(4), ICE, f(2));
                        self.line(v - arm, v - dir * f(4), ICE, f(2));
                    }
                    for step in [-36, 0, 36] {
                        let turn = angle + f(side + step);
                        let center = c + Vec2::heading(turn) * f(35);
                        let slot = ((turn / 10).round().to_int() - 9).rem_euclid(36);
                        self.pose(44 + slot as u8, center, 31, 31);
                    }
                }
            }
            Rebound if p.r >= 8 => {
                let k = size + 6 + pulse;
                self.still(0, c, k, k);
                self.ring(c, i32::from(p.r) + 3, WHITE.scale_alpha(180));
                let mid = c + xy(0, -2);
                for d in [-4, 4] {
                    self.line(mid, mid + xy(d, 4), INK, f(3));
                    self.line(mid - xy(0, 1), mid + xy(d, 3), WHITE, f(2));
                }
            }
            Rebound => self.still(0, c, size + pulse, size + pulse),
            Boost => {
                let id = match self.theme {
                    Theme::Candy | Theme::Ink | Theme::Pond | Theme::Hotpot => 7,
                    Theme::Forge | Theme::Deep | Theme::Magnet => 11,
                    Theme::Windows => 4,
                    Theme::Pocket | Theme::Flats => 6,
                    Theme::Theatre => 0,
                    Theme::Vinyl => 1,
                };
                let s = size + 2;
                self.still(id, c, s, s);
                // A glint distinguishes a breakaway from a fixed star.
                let at = c - xy(5, 6);
                let t = ((self.t / 8 + p.x as u32) % 21) as i32;
                let reach = (4 - (t - 4).abs()).max(0);
                self.bead(at, Fixed::ONE, WHITE);
                if reach > 0 {
                    let h = xy(reach, 0);
                    let v = xy(0, reach + 1);
                    self.line(at - h, at + h, WHITE, Fixed::ONE);
                    self.line(at - v, at + v, WHITE, Fixed::ONE);
                }
            }
            Bend | Target(_) | Boss => {}
        }
    }

    fn ramp(&mut self, c: Vec2, p: Part, lift: bool) {
        let slot = self.theme as u8 * 4 + u8::from(p.dy < 0) + 2 * u8::from(lift);
        let at = self.screen(rect(c, 40, 40));
        self.art.plates.draw(&mut self.p, slot, at);
        if lift {
            let dy = (self.t / 9) % 4;
            self.bead(c - xy(0, 6 + dy as i32), Fixed::ONE, ICE);
        }
    }
}
