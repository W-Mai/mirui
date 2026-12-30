use super::{Run, Theme, Vec2, f, point};
use crate::types::Fixed;

pub(crate) const RISE: i32 = 214;
pub(crate) const LIMIT: i32 = 195;
pub(crate) const BASE: i32 = 239;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Peg,
    Target(u8),
    Boss,
    Kicker,
    Warp,
    Ramp,
    Coil,
    Pad,
    Magnet,
    Panel,
    Thread,
    Lantern,
    Roll,
    Hoop,
    Chute,
    Gate,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    pub(crate) kind: Kind,
    pub(crate) x: i16,
    pub(crate) y: i16,
    pub(crate) r: u8,
    // Half extent along the long axis of a capsule.
    pub(crate) dx: i8,
    pub(crate) dy: i8,
    pub(crate) hp: u8,
    pub(crate) shield: bool,
    pub(crate) flip: bool,
    pub(crate) flash: u8,
}

impl Part {
    fn at(kind: Kind, x: i16, y: i16, r: u8) -> Self {
        Self {
            kind,
            x,
            y,
            r,
            dx: 0,
            dy: 0,
            hp: 1,
            shield: false,
            flip: false,
            flash: 0,
        }
    }

    pub(crate) fn objective(self) -> bool {
        matches!(self.kind, Kind::Target(_) | Kind::Boss)
    }

    pub(crate) fn axis(self) -> Vec2 {
        point(self.dx.into(), self.dy.into())
    }

    pub(crate) fn position(self) -> Vec2 {
        point(self.x.into(), self.y.into())
    }
}

pub(super) const PARTS: usize = 32; // Also the width of a charged-pin visitation mask.

#[derive(Debug)]
pub(crate) struct Floor {
    items: [Part; PARTS],
    len: u8,
    pub(crate) drop: Fixed,
    pub(crate) step: u8,
    // Extra headroom belongs to the summit. Lower floors use it to show
    // the next set of targets before the camera starts following the ball.
    pub(crate) loft: Fixed,
    spread: Fixed,
    // Distance from the frontmost record target to the danger line.
    // Zero on tables whose parts move independently.
    record_travel: u8,
}

impl Floor {
    fn empty() -> Self {
        Self {
            items: [Part::at(Kind::Peg, 0, 0, 0); PARTS],
            len: 0,
            drop: Fixed::ZERO,
            step: 14,
            loft: Fixed::ZERO,
            spread: Fixed::ONE,
            record_travel: 0,
        }
    }

    pub(crate) fn parts(&self) -> &[Part] {
        &self.items[..self.len as usize]
    }

    pub(super) fn parts_mut(&mut self) -> &mut [Part] {
        &mut self.items[..self.len as usize]
    }

    pub(crate) fn targets(&self) -> usize {
        self.parts()
            .iter()
            .filter(|p| p.hp > 0 && p.objective())
            .count()
    }

    pub(crate) fn crossed(&self, extra: u8) -> bool {
        self.parts().iter().any(|p| {
            p.hp > 0
                && p.objective()
                && f(i32::from(p.y) + i32::from(p.r) + i32::from(extra)) + self.drop >= f(LIMIT)
        })
    }

    fn add(&mut self, part: Part) {
        self.items[self.len as usize] = part;
        self.len += 1;
    }

    fn orb(&mut self, kind: Kind, x: i16, y: i16, r: u8) {
        self.add(Part::at(kind, x, y, r));
    }

    fn bar(&mut self, kind: Kind, x: i16, y: i16, dx: i8, dy: i8, r: u8) {
        self.add(Part {
            dx,
            dy,
            ..Part::at(kind, x, y, r)
        });
    }

    fn stud(&mut self, x: i16, y: i16) {
        self.orb(Kind::Peg, x, y, 4);
    }

    pub(crate) fn others(&self, i: usize) -> bool {
        self.parts()
            .iter()
            .enumerate()
            .any(|(j, p)| i != j && p.objective() && p.hp > 0)
    }

    pub(super) fn fit(&mut self, half: Fixed, loft: Fixed) {
        self.spread = (Fixed::ONE + (half - f(128)) / 150).min(f(2));
        self.loft = loft;
    }

    pub(crate) fn record_shift(&self) -> Fixed {
        if self.loft.is_zero() || self.record_travel == 0 {
            return self.drop;
        }
        // The disc, needle, gate and targets stay together. Use up the
        // extra portrait space before the front edge reaches the line.
        let travel = f(self.record_travel.into());
        self.drop - (self.loft * 3 / 4) * (travel - self.drop).max(Fixed::ZERO) / travel
    }

    pub(crate) fn center(&self, p: Part, tick: u32) -> Vec2 {
        let mut v = p.position();
        if self.record_travel != 0 && !matches!(p.kind, Kind::Kicker | Kind::Warp) {
            v.y += self.record_shift();
            return v;
        }
        v.x = f(128) + (v.x - f(128)) * self.spread;
        let mut foot = v.y;
        if p.objective() {
            v.y += self.drop;
            foot = v.y + f(p.r.into());
        }
        v.y -= self.loft * (f(LIMIT) - foot).max(Fixed::ZERO) / 165;
        if p.kind == Kind::Hoop {
            v.y += Fixed::sin_deg(f((tick % 360) as i32)) * 11;
            v.x += Fixed::cos_deg(f((tick % 360) as i32)) * 6;
        }
        v
    }

    pub(crate) fn gate_vector(tick: u32) -> Vec2 {
        Vec2::heading(f((tick % 720) as i32) / 2)
    }

    pub(super) fn build(run: &Run, level: u8) -> Self {
        use Kind::*;
        use Theme::*;
        if level >= run.floors() {
            return Self::empty();
        }
        let mut board = Self::empty();
        let high = run.stage >= 5;
        let late = run.stage >= 9;
        let summit = level + 1 == run.floors();
        let crown = summit && run.chapter_finale();
        let seed = run.seed.rotate_left(7 * u32::from(level));
        let pattern = ((seed >> 12) % 3) as i16;
        let offset = if run.stage == 1 { 0 } else { (pattern - 1) * 9 };
        let t = run.theme;
        // A larger rack buys more attempts per advance. In the later
        // formations the front line has only two or three turns to live.
        board.step = match run.stage {
            1 | 2 => 14,
            3 | 4 => 19,
            5 | 6 => 23,
            7 | 8 => 27,
            _ => 32 + ((run.stage - 9) / 2).min(15) as u8,
        };
        if t == Vinyl {
            board.step = if late {
                18
            } else if high {
                14
            } else {
                11
            };
        }
        let count = if late && (level != 0 || run.stage >= 10) {
            4
        } else if high {
            3
        } else {
            2
        };
        let targets = match t {
            Vinyl => [(68, 76), (188, 76), (128, 43), (128, 148)],
            Pocket => [(62, 118), (202, 60), (50, 48), (196, 120)],
            Flats => [(58, 77), (194, 55), (92, 113), (186, 115)],
            Windows => [(55, 55), (201, 64), (52, 126), (194, 130)],
            Ink => [(55, 54), (196, 70), (81, 109), (172, 119)],
            Hotpot => [(60, 51), (196, 51), (63, 114), (193, 114)],
            Deep => [(56, 54), (206, 63), (72, 115), (190, 120)],
            _ => [(73, 52), (183, 56), (84, 112), (172, 117)],
        };
        for (n, &(x, y)) in targets[..count].iter().enumerate() {
            let mut xx = x;
            let mut yy = y;
            if t != Vinyl {
                xx += offset;
                yy += if n == 0 { offset / 2 } else { 0 };
                // On return visits, stagger the two columns independently.
                if run.stage > 9 {
                    let shift = ((seed >> (n * 4 + 3)) % 3) as i16 - 1;
                    yy += shift * 6;
                    xx -= shift * 3;
                }
            }
            let shield =
                run.stage >= 3 && t != Vinyl && (n == 0 || (high && n == 1) || (late && n >= 2));
            let tough = t != Vinyl
                && t != Flats
                && t != Windows
                && (late || (high && (n == 2 || n == (seed as usize & 1))));
            let r = match t {
                Vinyl | Flats => 9,
                Windows => 12,
                _ => 13,
            };
            let sprite = if t == Vinyl { 1 } else { 1 + n as u8 % 2 };
            board.add(Part {
                hp: if tough { 2 } else { 1 },
                shield: shield || t == Windows,
                ..Part::at(Target(sprite), xx, yy, r)
            });
        }
        if crown || t == Vinyl {
            let y = if t == Vinyl { 99 } else { 44 };
            let hp = if t == Vinyl {
                1
            } else if run.stage < 6 {
                2
            } else {
                3
            };
            board.add(Part {
                hp,
                shield: t == Theatre,
                ..Part::at(Boss, 128, y, if t == Vinyl { 15 } else { 21 })
            });
        }
        if t == Vinyl {
            let front = board
                .parts()
                .iter()
                .map(|p| i32::from(p.y) + i32::from(p.r))
                .max()
                .unwrap_or(0);
            board.record_travel = (LIMIT - front) as u8;
        }
        match t {
            Candy => {
                board.bar(Pad, 38, 100, 14, 0, 6);
                board.bar(Pad, 208, 97, 12, -6, 6);
                board.orb(Kicker, 126, 96, 12);
                board.orb(Warp, 27, 46, 14);
                board.orb(Warp, 229, 54, 14);
                if high {
                    board.bar(Pad, 131, 139, 13, 0, 5);
                }
            }
            Forge => {
                for x in [46, 210] {
                    board.orb(Coil, x, 92, 11);
                }
                board.bar(Ramp, 124, 107, 12, 0, 6);
                if high {
                    board.orb(Coil, 128, 148, 11);
                }
            }
            Pond => {
                board.bar(Pad, 33, 91, 11, -6, 5);
                board.bar(Pad, 220, 90, 11, 7, 5);
                if high {
                    board.bar(Pad, 130, 116, 11, 6, 5);
                    board.orb(Warp, 29, 145, 13);
                    board.orb(Warp, 225, 51, 13);
                }
            }
            Theme::Magnet => {
                board.orb(Kind::Magnet, 37, 104, 13);
                board.bar(Ramp, 211, 96, 9, -10, 6);
                if high {
                    board.orb(Kind::Magnet, 211, 144, 13);
                }
            }
            Windows => {
                board.orb(Peg, 128, 116, 10);
                if high {
                    board.orb(Peg, 31, 93, 8);
                    board.orb(Peg, 227, 90, 8);
                }
            }
            Ink => {
                board.bar(Panel, 54, 79, 20, -6, 4);
                board.bar(Panel, 196, 94, 21, 4, 4);
                if high {
                    board.bar(Panel, 127, 139, 18, -4, 4);
                }
            }
            Pocket => {
                board.bar(Thread, 127, 89, 40, -8, 2);
                if high {
                    board.bar(Thread, 60, 151, 29, -6, 2);
                    board.bar(Thread, 202, 151, 26, 8, 2);
                }
            }
            Theatre => {
                for (x, y) in [(55, 82), (30, 42), (128, 42), (224, 46), (201, 82)] {
                    if x != 128 || !crown {
                        board.orb(Lantern, x, y, 10);
                    }
                }
                board.bar(Kicker, 35, 138, 9, 3, 6);
                if high {
                    board.bar(Kicker, 217, 142, 9, -4, 6);
                }
            }
            Hotpot => {
                board.bar(Roll, 111, 95, 12, -9, 7);
                if high {
                    board.bar(Roll, 203, 154, 11, 7, 7);
                }
                for x in [26, 230] {
                    board.orb(Peg, x, 92, 11);
                }
            }
            Deep => {
                board.orb(Hoop, 104, 92, 14);
                if high {
                    board.orb(Hoop, 193, 153, 12);
                }
            }
            Flats => {
                board.bar(Chute, 161, 89, 21, 6, 3);
                if high {
                    board.bar(Chute, 71, 148, 22, -7, 3);
                }
            }
            Vinyl => {
                board.orb(Gate, 128, 99, 36);
                let stagger = if run.stage < 3 { 0 } else { (pattern - 1) * 7 };
                for (x, y) in [
                    (89, 49),
                    (163, 47),
                    (85, 147),
                    (168, 145),
                    (55, 111),
                    (199, 111),
                ] {
                    board.stud(x, y + stagger);
                }
            }
        }
        if t != Vinyl {
            // Keep the centre lane open on multi-storey boards. Different
            // pin patterns give a familiar mechanism new bank shots.
            let pins: &[(i16, i16)] = match pattern {
                0 => &[
                    (24, 74),
                    (47, 121),
                    (86, 151),
                    (103, 78),
                    (150, 85),
                    (169, 145),
                    (223, 128),
                    (230, 69),
                    (128, 132),
                ],
                1 => &[
                    (23, 68),
                    (49, 114),
                    (75, 142),
                    (112, 72),
                    (143, 78),
                    (179, 146),
                    (209, 117),
                    (232, 74),
                    (150, 127),
                ],
                _ => &[
                    (19, 85),
                    (49, 108),
                    (86, 158),
                    (100, 85),
                    (159, 81),
                    (173, 155),
                    (216, 120),
                    (237, 78),
                    (119, 126),
                ],
            };
            for &(x, y) in pins.iter().chain(
                &[
                    (68, 92),
                    (114, 151),
                    (147, 156),
                    (187, 88),
                    (19, 132),
                    (237, 134),
                ][..if high { 6 } else { 0 }],
            ) {
                if board.free(x, y, 11) {
                    board.stud(x, y);
                }
            }
        }
        if !summit {
            // Both entrances are physical. The fan is a long shot, the
            // paired holes trade a steep angle for a predictable exit.
            if t != Candy && t != Pond && board.free(229, 168, 13) && board.free(24, 50, 13) {
                board.orb(Warp, 229, 168, 11);
                board.orb(Warp, 24, 50, 11);
            }
            // The centre of a record is a timing challenge. A bumper
            // directly under its spindle would hide both moving gaps.
            let x = if t == Vinyl { 60 } else { 126 };
            if board.free(x, 174, 11) {
                board.bar(Kicker, x, 174, 9, -2, 4);
            }
        } else if run.stage >= 3 && t != Vinyl {
            board.bar(
                Ramp,
                if seed & 4 == 0 { 62 } else { 191 },
                177,
                14,
                if seed & 4 == 0 { 5 } else { -5 },
                3,
            );
        }
        if late && t != Vinyl {
            for s in [-1, 1] {
                let x = 128 + s * 62;
                let y = if (s < 0) == (seed & 8 == 0) { 154 } else { 161 };
                if board.free(x, y, 15) {
                    board.bar(Ramp, x, y, 14, (s * 5) as i8, 3);
                }
            }
        }
        if run.stage > 9 && t != Vinyl {
            let x = if seed & 2 == 0 { 91 } else { 165 };
            let y = if level == 0 { 54 } else { 66 };
            if board.free(x, y, 15) {
                board.bar(Ramp, x, y, 14, if x < 128 { 5 } else { -5 }, 3);
            }
        }
        if run.stage > 1 && seed & 1 != 0 {
            for p in board.parts_mut() {
                p.x = 256 - p.x;
                p.dy = -p.dy;
                p.flip = true;
            }
        }
        board
    }

    fn free(&self, x: i16, y: i16, gap: i32) -> bool {
        self.parts().iter().all(|p| {
            let a = p.axis();
            let d = point(x.into(), y.into()) - p.position();
            let margin = f(gap + i32::from(p.r));
            let normal = if a == Vec2::default() {
                d
            } else {
                d - a * (d.dot(a) / a.dot(a)).clamp(-Fixed::ONE, Fixed::ONE)
            };
            normal.dot(normal) > margin * margin
        })
    }
}
