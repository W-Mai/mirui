//! Five colours in the fishmonger's tray. One bit per socket also makes a
//! cross count its centre once, including when a line clears a second line.
use super::Cue;
use super::pier::Stream;

pub(crate) const SIDE: u8 = 5;
const LEN: usize = (SIDE * SIDE) as usize;
const COLOURS: u8 = 5;
/// A sweep earns a pearl. Swap it with a neighbour to sell that colour.
pub(crate) const PEARL: u8 = COLOURS;
const SLIDE: u8 = 7;
const POP: u8 = 13;
const FALL: u8 = 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Phase {
    Waiting,
    Swap,
    Bounce,
    Burst,
    Drop,
    Deal,
    Done,
}

#[derive(Debug)]
pub(crate) struct Market {
    pub(crate) tiles: [u8; LEN],
    pub(crate) phase: Phase,
    pub(crate) picked: Option<u8>,
    pub(crate) pair: [u8; 2],
    pub(crate) clear: u32,
    pub(crate) sweep: u32,
    pub(crate) offsets: [u8; LEN],
    pub(crate) chain: u8,
    pub(crate) best_chain: u8,
    pub(crate) ticks: u8,
    pub(crate) left: u8,
    pub(crate) score: u16,
    pub(crate) goal: u16,
    pub(crate) suggestion: [u8; 2],
    rng: Stream,
}

pub(super) fn adjacent(a: u8, b: u8) -> bool {
    let step = a.abs_diff(b);
    step == SIDE || (step == 1 && a / SIDE == b / SIDE)
}

#[derive(Default)]
struct Matches {
    clear: u32,
    sweep: u32,
}

fn matches(tiles: &[u8; LEN]) -> Matches {
    let mut hit = Matches::default();
    for stride in [1, SIDE] {
        for line in 0..SIDE {
            let offset = if stride == 1 { line * SIDE } else { line };
            let at = |pos| offset + stride * pos;
            let mut start = 0;
            while start <= SIDE - 3 {
                let mut end = start + 1;
                while end < SIDE && tiles[at(start) as usize] == tiles[at(end) as usize] {
                    end += 1;
                }
                if end - start >= 3 {
                    for i in start..end {
                        hit.clear |= 1 << at(i);
                    }
                    if end - start >= 4 {
                        for i in 0..SIDE {
                            hit.sweep |= 1 << at(i);
                        }
                    }
                    if end - start == SIDE {
                        let colour = tiles[at(start) as usize];
                        for (i, &other) in tiles.iter().enumerate() {
                            if other == colour {
                                hit.sweep |= 1 << i;
                            }
                        }
                    }
                }
                start = end;
            }
        }
    }
    hit.clear |= hit.sweep;
    hit
}

impl Market {
    pub(crate) fn stars(&self) -> u8 {
        if self.score < self.goal {
            0
        } else {
            1 + u8::from(self.score >= self.goal + 8) + u8::from(self.score >= self.goal + 16)
        }
    }

    // Use exactly the move the player will make, including colour clears.
    fn exchange(&mut self, i: usize, j: usize) -> Matches {
        self.tiles.swap(i, j);
        if self.tiles[i] != PEARL && self.tiles[j] != PEARL {
            return matches(&self.tiles);
        }
        let colour = self.tiles[i].min(self.tiles[j]);
        let mut clear = 0;
        for (k, &tile) in self.tiles.iter().enumerate() {
            if tile == PEARL || tile == colour {
                clear |= 1 << k;
            }
        }
        Matches { clear, sweep: 0 }
    }

    pub(super) fn new(seed: u32, wins: u16) -> Self {
        let mut game = Self {
            tiles: [0; LEN],
            clear: 0,
            sweep: 0,
            offsets: [0; LEN],
            phase: Phase::Waiting,
            pair: [0; 2],
            ticks: 0,
            chain: 0,
            best_chain: 0,
            score: 0,
            goal: 24 + 3 * wins.min(6),
            left: 8,
            picked: None,
            suggestion: [0; 2],
            rng: Stream(seed),
        };
        game.deal();
        game
    }

    // No rejection loop on the input path. Each spot has at most two
    // forbidden colours. A planted elbow in the top left guarantees a move.
    fn deal(&mut self) {
        for i in 0..LEN {
            let mut colour = self.rng.pick(COLOURS);
            let stride = SIDE as usize;
            let completes = |c, step| self.tiles[i - step] == c && self.tiles[i - step * 2] == c;
            for _ in 0..2 {
                if (i % stride >= 2 && completes(colour, 1))
                    || (i >= 2 * stride && completes(colour, stride))
                {
                    colour = (colour + 1) % COLOURS;
                }
            }
            self.tiles[i] = colour;
        }
        if !self.solve() {
            let c = self.rng.pick(COLOURS);
            for (i, tile) in self.tiles.iter_mut().enumerate() {
                *tile = (c + i as u8 % SIDE + i as u8 / SIDE) % COLOURS;
            }
            self.tiles[2] = c;
            self.tiles[6] = c;
            self.suggestion = [1, 6];
        }
    }

    // Prefer a four or a crossing. This only runs after the last fall.
    fn solve(&mut self) -> bool {
        let mut best = 0;
        for i in 0..LEN {
            for j in [i + 1, i + SIDE as usize] {
                if j >= LEN || !adjacent(i as u8, j as u8) || self.tiles[i] == self.tiles[j] {
                    continue;
                }
                let points = self.exchange(i, j).clear.count_ones();
                self.tiles.swap(i, j);
                if points > best {
                    self.suggestion = [i as u8, j as u8];
                    best = points;
                }
            }
        }
        best > 0
    }

    pub(super) fn choose(&mut self, index: u8) -> Option<Cue> {
        if self.phase != Phase::Waiting || index as usize >= LEN {
            return None;
        }
        if let Some(a) = self.picked.take() {
            if a == index {
                return Some(Cue::Pick);
            }
            if adjacent(a, index) {
                self.pair = [a, index];
                self.phase = Phase::Swap;
                self.ticks = SLIDE;
                self.chain = 0;
                return Some(Cue::Slide);
            }
        }
        self.picked = Some(index);
        Some(Cue::Pick)
    }

    pub(crate) fn duration(&self) -> u8 {
        match self.phase {
            Phase::Swap | Phase::Bounce => SLIDE,
            Phase::Burst => POP,
            Phase::Drop | Phase::Deal => FALL,
            _ => 1,
        }
    }

    fn burst(&mut self, hit: Matches) -> Cue {
        self.clear = hit.clear;
        self.sweep = hit.sweep;
        self.chain += 1;
        self.best_chain = self.best_chain.max(self.chain);
        self.phase = Phase::Burst;
        self.ticks = POP;
        self.score += hit.clear.count_ones() as u16;
        if self.chain >= 2 || hit.sweep != 0 {
            Cue::Chain
        } else {
            Cue::Pop
        }
    }

    fn fall(&mut self) {
        self.offsets.fill(0);
        // A single pearl can wait in the tray. It falls with the new stock
        // and never occupies the destination of an existing piece.
        let earn = self.sweep != 0 && !self.tiles.contains(&PEARL);
        for x in 0..SIDE {
            let mut gap = 0;
            for y in (0..SIDE).rev() {
                let i = (x + y * SIDE) as usize;
                if self.clear & (1 << i) != 0 {
                    gap += 1;
                } else if gap != 0 {
                    let target = i + (gap * SIDE) as usize;
                    self.tiles[target] = self.tiles[i];
                    self.offsets[target] = gap;
                }
            }
            for y in 0..gap {
                let dest = (x + y * SIDE) as usize;
                self.tiles[dest] = self.rng.pick(COLOURS);
                self.offsets[dest] = gap;
            }
        }
        if earn {
            let column = self.sweep.trailing_zeros() as usize % SIDE as usize;
            self.tiles[column] = PEARL;
        }
        self.phase = Phase::Drop;
        self.ticks = FALL;
    }

    pub(super) fn tick(&mut self) -> Option<Cue> {
        if self.ticks == 0 {
            return None;
        }
        self.ticks -= 1;
        if self.ticks != 0 {
            return None;
        }
        match self.phase {
            Phase::Swap => {
                let [a, b] = self.pair.map(usize::from);
                let hit = self.exchange(a, b);
                if hit.clear != 0 {
                    self.left -= 1;
                    return Some(self.burst(hit));
                }
                self.phase = Phase::Bounce;
                self.ticks = SLIDE;
                return Some(Cue::Knock);
            }
            Phase::Bounce => {
                let [a, b] = self.pair.map(usize::from);
                self.tiles.swap(a, b);
                self.phase = Phase::Waiting;
            }
            Phase::Burst => self.fall(),
            Phase::Drop => {
                let hit = matches(&self.tiles);
                if hit.clear != 0 && self.chain < 12 {
                    return Some(self.burst(hit));
                }
                if self.left == 0 {
                    self.phase = Phase::Done;
                } else if hit.clear != 0 || !self.solve() {
                    self.deal();
                    self.phase = Phase::Deal;
                    self.ticks = FALL;
                    return Some(Cue::Slide);
                } else {
                    self.phase = Phase::Waiting;
                }
            }
            Phase::Deal => self.phase = Phase::Waiting,
            _ => {}
        }
        None
    }
}
