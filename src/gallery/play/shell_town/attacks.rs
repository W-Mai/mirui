//! Tool trajectories use sea coordinates, like shots and loose timber.
//! The painter samples these same paths, even with spray turned off.
use super::sea::{unit, within};
use super::{Fixed, Move, Pair, Tool, Town, Vec2};

#[derive(Debug, Default)]
pub(crate) struct Volley {
    pub(crate) origin: Vec2,
    pub(crate) points: [Vec2; 4],
    pub(crate) count: u8,
    pub(crate) life: u8,
    pub(crate) age: u8,
    pub(crate) gone: u8,
    pub(super) hit: u8,
    pub(super) follow: bool,
    remaining: u8,
}

impl Volley {
    fn new(origin: Vec2, life: u8, remaining: u8) -> Self {
        Self {
            origin,
            life,
            remaining,
            ..Default::default()
        }
    }
    pub(super) fn transform(&mut self, map: &mut impl FnMut(&mut Vec2)) {
        if self.life == 0 {
            return;
        }
        map(&mut self.origin);
        for p in &mut self.points {
            map(p);
        }
    }

    pub(super) fn add_flame(&mut self, at: Vec2) {
        if self.count < 3 && !self.targets().any(|p| within(at - p, 6)) {
            self.points[usize::from(self.count)] = at;
            self.count += 1;
        }
    }

    pub(crate) fn targets(&self) -> impl Iterator<Item = Vec2> + use<'_> {
        self.points[..usize::from(self.count)].iter().copied()
    }

    pub(crate) fn raft(&self, i: u8) -> Vec2 {
        let angle = Fixed::from_ratio(360 * i32::from(self.age), i32::from(self.life - 1))
            + Fixed::from_int(180 * i32::from(i));
        self.origin + Vec2::new(Fixed::cos_deg(angle) * 25, Fixed::sin_deg(angle) * 25)
    }

    pub(crate) fn school(&self, i: usize, age: u8) -> Vec2 {
        let f = Fixed::from_ratio(i32::from(age), i32::from(self.life - 1));
        let a = self.points[i];
        a + (self.points[i + 2] - a) * f
    }

    pub(super) fn tick(&mut self, g: &mut Town, pair: Pair) {
        if self.life == 0 {
            return;
        }
        self.age += 1;
        if self.age >= self.life {
            self.life = 0;
            return;
        }
        self.touch(g, pair);
    }

    fn pulse(&self, g: &mut Town, linked: bool) {
        let mut seen = 0;
        for _ in 0..if linked { 2 } else { 3 } {
            let Some((i, _)) =
                g.tool_target(self.origin, if linked { 32 } else { 38 }, seen, false)
            else {
                break;
            };
            seen |= 1 << i;
            g.strike(i, 1);
        }
    }

    fn orbit(&mut self, g: &mut Town, linked: bool) {
        let old = self.origin;
        self.origin = g.sea.player.pos;
        for i in 0..self.count {
            if self.gone & (1 << i) != 0 {
                continue;
            }
            let at = self.raft(i);
            let last = if self.age == 0 {
                at
            } else {
                self.points[usize::from(i)]
            };
            self.points[usize::from(i)] = at;
            if !g.open_path(self.origin, at)
                || !g.open_path(last, at)
                || !g.open_path(old, self.origin)
            {
                self.gone |= 1 << i;
                continue;
            }
            if let Some(j) = g.swept(last, at, self.hit, 15) {
                self.hit |= 1 << j;
                self.gone |= 1 << i;
                g.strike(j, if linked { 1 } else { 2 });
                if linked {
                    g.push_away(j, self.origin);
                }
            }
        }
    }

    fn school_hit(&mut self, g: &mut Town, linked: bool) {
        for i in 0..usize::from(self.count) {
            if self.remaining == 0 || self.gone & (1 << i) != 0 {
                continue;
            }
            let a = self.school(i, self.age.saturating_sub(1));
            let b = self.school(i, self.age);
            if !g.open_path(a, b) {
                self.gone |= 1 << i;
                continue;
            }
            while self.remaining > 0 {
                let Some(j) = g.swept(a, b, self.hit, 13) else {
                    break;
                };
                self.hit |= 1 << j;
                g.strike(j, 1);
                if linked {
                    if self.remaining == 2
                        && let Some(foe) = &mut g.sea.foes[j]
                    {
                        foe.mode = Move::Stun;
                        foe.time = 12;
                    }
                    self.gone |= 1 << i;
                }
                self.remaining -= 1;
                if linked {
                    break;
                }
            }
        }
    }

    pub(super) fn touch(&mut self, g: &mut Town, pair: Pair) {
        let linked = pair.matched();
        match pair.tool {
            Some(Tool::Oil) if self.remaining != 0 => {
                for k in 0..usize::from(self.count) {
                    while self.remaining > 0 {
                        let Some((j, _)) = g.tool_target(
                            self.points[k],
                            if linked { 11 } else { 17 },
                            self.hit,
                            false,
                        ) else {
                            break;
                        };
                        self.hit |= 1 << j;
                        self.remaining -= 1;
                        g.strike(j, 1);
                    }
                }
            }
            Some(Tool::Raft) => self.orbit(g, linked),
            Some(Tool::Barbs) if self.age == 0 || (linked && self.age == 25) => {
                self.pulse(g, linked)
            }
            Some(Tool::Whistle) => self.school_hit(g, linked),
            _ => {}
        }
    }
}

impl Town {
    fn open_path(&self, a: Vec2, b: Vec2) -> bool {
        !self.roaming() || self.sea.clear_path(a, b)
    }
    fn conducts(&self, a: Vec2, b: Vec2) -> bool {
        if !self.roaming() || self.sea.front().is_none() {
            return true;
        }
        let d = b - a;
        let n = d.x.abs().max(d.y.abs()).to_int().max(1);
        (0..=n).all(|j| self.sea.depth(a + d * Fixed::from_ratio(j, n)) >= 5)
    }
    fn candidates(&self, mask: u8) -> impl Iterator<Item = (usize, Vec2)> + '_ {
        self.sea.foes.iter().enumerate().filter_map(move |(i, s)| {
            let foe = s.as_ref()?;
            (mask & (1 << i) == 0
                && Some(i) != self.sea.player.thrown
                && foe.hp > 0
                && foe.mode != Move::Thrown)
                .then_some((i, foe.pos))
        })
    }
    // Iteration is in slot order, so equal distances have a stable winner.
    fn tool_target(&self, at: Vec2, radius: i32, mask: u8, wet: bool) -> Option<(usize, Vec2)> {
        self.candidates(mask)
            .filter(|&(_, p)| {
                within(at - p, radius) && self.open_path(at, p) && (!wet || self.conducts(at, p))
            })
            .min_by_key(|&(_, p)| (at - p).dot(at - p))
    }
    fn swept(&self, a: Vec2, b: Vec2, mask: u8, radius: i32) -> Option<usize> {
        let d = b - a;
        let sq = d.dot(d);
        self.candidates(mask)
            .filter(|&(_, q)| {
                if !within(q - a, radius + 16) {
                    return false;
                }
                let f = if sq.is_zero() {
                    Fixed::ZERO
                } else {
                    ((q - a).dot(d) / sq).clamp(Fixed::ZERO, Fixed::ONE)
                };
                let p = a + d * f;
                within(p - q, radius) && self.open_path(p, q)
            })
            .min_by_key(|&(_, q)| (q - a).dot(q - a))
            .map(|(i, _)| i)
    }
    fn push_away(&mut self, i: usize, origin: Vec2) {
        let Some(enemy) = self.sea.foes[i] else {
            return;
        };
        let d = unit(enemy.pos - origin);
        let mut p = enemy.pos;
        for _ in 0..4 {
            let q = p + d * Fixed::from_int(3);
            if self.roaming() {
                if self.sea.obstruction(q, 10).is_some() {
                    break;
                }
                p = q;
            } else {
                p = self.sea.size.edge(q, 42, 13);
            }
        }
        if let Some(foe) = &mut self.sea.foes[i] {
            foe.pos = p;
        }
    }

    fn pins(&mut self, at: Vec2, pair: Pair) -> Option<Volley> {
        let mut volley = Volley::new(at, 12, 0);
        let range = if pair.tool.is_none() { 96 } else { 112 };
        let n = if pair.tool.is_none() {
            1
        } else if pair.matched() {
            3
        } else {
            2
        };
        let mut seen = 0;
        let mut first = None;
        for _ in 0..n {
            let Some((i, p)) =
                self.tool_target(at, range, seen, false)
                    .or(if n == 2 { first } else { None })
            else {
                break;
            };
            first = Some((i, p));
            seen |= 1 << i;
            volley.points[usize::from(volley.count)] = p;
            volley.count += 1;
            self.strike(i, 1);
        }
        (seen != 0).then_some(volley)
    }

    fn current(&mut self, at: Vec2, linked: bool) -> Option<Volley> {
        let mut volley = Volley::new(at, 14, 0);
        let mut seen = 0;
        let mut from = at;
        for j in 0..if linked { 4 } else { 2 } {
            let Some((i, p)) = self.tool_target(from, if j == 0 { 96 } else { 44 }, seen, linked)
            else {
                break;
            };
            seen |= 1 << i;
            volley.points[j] = p;
            volley.count += 1;
            self.strike(i, 1);
            from = p;
        }
        (seen != 0).then_some(volley)
    }

    fn call_fish(&self, at: Vec2, linked: bool) -> Option<Volley> {
        let (slot, q) = self.tool_target(at, if linked { 96 } else { 120 }, 0, false)?;
        let mut path = Volley::new(at, 25, 2);
        path.count = 1;
        path.points[0] = at;
        path.points[2] = q;
        if !linked {
            path.points[2] = at + unit(q - at) * Fixed::from_int(120);
        } else if let Some((_, other)) = self.tool_target(at, 96, 1 << slot, false) {
            // Set the two starts parallel to the line between the targets,
            // in reverse order. Their paths cross even when both enemies
            // are on the same side of the shell. Try narrower gaps by reefs.
            path.count = 2;
            path.points[1] = at;
            path.points[3] = other;
            let axis = unit(other - q);
            for radius in [18, 9, 4] {
                let offset = axis * Fixed::from_int(radius);
                let (a, b) = (at + offset, at - offset);
                if self.open_path(a, at)
                    && self.open_path(b, at)
                    && self.open_path(a, q)
                    && self.open_path(b, other)
                {
                    path.points[0] = a;
                    path.points[1] = b;
                    break;
                }
            }
        }
        Some(path)
    }

    pub(super) fn attack(
        &mut self,
        pair: Pair,
        origin: Vec2,
        trail: &[Vec2],
        reflected: bool,
    ) -> Option<Volley> {
        let at = self.sea.player.pos;
        let linked = pair.matched();
        let mut volley = match pair.tool {
            None | Some(Tool::Fan) => return self.pins(at, pair),
            Some(Tool::Coil) => return self.current(at, linked),
            Some(Tool::Whistle) => return self.call_fish(at, linked),
            Some(Tool::Oil) => {
                if !linked && self.sea.player.skim > 0 {
                    return None;
                }
                let base = if linked { origin } else { at };
                let mut fire = Volley::new(
                    base,
                    if linked { 45 } else { 60 },
                    if linked { 3 } else { 2 },
                );
                fire.add_flame(base);
                if linked {
                    for &p in trail {
                        if reflected && !self.open_path(base, p) {
                            break;
                        }
                        fire.add_flame(p);
                    }
                    fire.follow = !reflected && self.sea.player.dash > 0;
                }
                fire
            }
            Some(Tool::Raft) => Volley::new(at, if linked { 55 } else { 70 }, 0),
            Some(Tool::Barbs) => Volley::new(
                if linked { origin } else { at },
                if linked { 41 } else { 17 },
                0,
            ),
        };
        if pair.tool == Some(Tool::Raft) {
            volley.count = if linked { 2 } else { 1 };
        }
        Some(volley)
    }
}
