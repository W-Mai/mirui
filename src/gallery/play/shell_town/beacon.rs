//! A beam enters from the left. A mirror has exactly two faces, so one
//! tap and one turn always undo each other. The far skiff needs every lamp.
use super::Cue;
use super::pier::Stream;

pub(crate) const N: u8 = 4;
const CELLS: usize = (N * N) as usize;
const HIT: u8 = 8;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Beam {
    pub(crate) path: [u8; 2 * CELLS],
    pub(crate) len: u8,
    pub(crate) lit: u16,
    pub(crate) shore: Option<u8>,
}

// The outside ray cannot enter a closed loop: mirrors are reversible.
// Each tile has two disjoint passages, either of which it can visit once.
// Crossings need both slots even though they light a lamp just once.
fn cast(start: u8, glass: u16, backslash: u16) -> Beam {
    let mut beam = Beam::default();
    let (mut x, mut y) = (0i8, start as i8);
    let (mut dx, mut dy) = (1i8, 0i8);
    while (0..N as i8).contains(&x)
        && (0..N as i8).contains(&y)
        && usize::from(beam.len) < beam.path.len()
    {
        let i = x as u8 + N * y as u8;
        let bit = 1 << i;
        beam.path[usize::from(beam.len)] = i;
        beam.lit |= bit;
        beam.len += 1;
        if glass & bit != 0 {
            (dx, dy) = if backslash & bit != 0 {
                (dy, dx)
            } else {
                (-dy, -dx)
            };
        }
        x += dx;
        y += dy;
    }
    if x == N as i8 {
        beam.shore = Some(y as u8);
    }
    beam
}

#[derive(Debug)]
pub(crate) struct Beacon {
    pub(crate) start: u8,
    pub(crate) end: u8,
    pub(crate) glass: u16,
    pub(crate) faces: u16,
    pub(crate) lamps: u16,
    pub(crate) beam: Beam,
    pub(crate) turns: u16,
    pub(crate) par: u8,
    pub(crate) spinning: Option<u8>,
    pub(crate) ticks: u8,
    pub(crate) flash: u8,
    pub(crate) suggested: u8,
    pub(crate) solved: bool,
    solution: u16,
}

// The monotone route always exits on the right. It has several changes
// of depth, and decoys can safely be placed off its path.
fn zigzag(r: &mut Stream, minimum: u32) -> (u8, u16, u16) {
    let start = r.pick(N);
    let mut y = start;
    let mut mirrors = 0u16;
    let mut faces = 0;
    let mut columns = minimum as u8 / 2;
    for x in 0..N {
        if columns == 0 {
            break;
        }
        if r.pick(N - x) >= columns {
            continue;
        }
        let next = match y {
            0 => 2 + r.pick(2),
            1 => 3,
            2 => 0,
            _ => r.pick(2),
        };
        let entry = 1 << (y * N + x);
        let exit = 1 << (next * N + x);
        mirrors |= entry | exit;
        if y < next {
            faces |= entry | exit;
        }
        y = next;
        columns -= 1;
    }
    let detours = r.word() & !cast(start, mirrors, faces).lit;
    (start, mirrors | detours, faces | (r.word() & detours))
}

impl Beacon {
    pub(super) fn new(seed: u32, wins: u16) -> Self {
        let mut r = Stream(seed);
        let minimum = if wins >= 4 { 6 } else { 4 };
        let (mut start, mut glass, mut solution) = zigzag(&mut r, minimum);
        // Also admit paths which double back. Bound the search on a small CPU.
        for _ in 0..24 {
            let entrance = r.pick(N);
            let mirrors = r.word();
            let faces = r.word() & mirrors;
            let ray = cast(entrance, mirrors, faces);
            if ray.shore.is_some()
                && ray.len >= 6
                && ray.lit.count_ones() == u32::from(ray.len)
                && (ray.lit & mirrors).count_ones() >= minimum
                && (ray.lit & !mirrors).count_ones() >= if wins >= 2 { 3 } else { 2 }
            {
                (start, glass, solution) = (entrance, mirrors, faces);
                break;
            }
        }
        let path = cast(start, glass, solution);
        let end = path.shore.unwrap_or(1);
        let mut lamps = path.lit & !glass;
        let required = if wins >= 2 { 3 } else { 2 };
        while lamps.count_ones() > required {
            let mut options = lamps;
            for _ in 0..r.pick(options.count_ones() as u8) {
                options &= options - 1;
            }
            lamps &= !(1 << options.trailing_zeros());
        }
        let mut wrong = path.lit & glass;
        let mut flips = 0;
        let budget = (2 + wins.min(4)) as u8;
        let mut hint = start * N;
        for &cell in path.path[..usize::from(path.len)].iter().rev() {
            let bit = 1 << cell;
            if wrong & bit == 0 {
                continue;
            }
            if flips >= budget || (flips >= 1 && wrong.count_ones() > 2 && r.pick(4) == 0) {
                wrong &= !bit;
            } else {
                flips += 1;
                hint = cell;
            }
        }
        let mut faces = solution ^ wrong;
        let mut beam = cast(start, glass, faces);
        // Alternating faces on a complete loop can open an equally valid
        // shorter route. Start one turn off in that case.
        if beam.shore == Some(end) && beam.lit & lamps == lamps {
            faces = solution ^ (1 << hint);
            beam = cast(start, glass, faces);
            flips = 1;
        }
        Beacon {
            start,
            end,
            glass,
            faces,
            lamps,
            beam,
            solution,
            turns: 0,
            par: flips,
            spinning: None,
            ticks: 0,
            flash: 0,
            suggested: hint,
            solved: false,
        }
    }

    pub(super) fn turn(&mut self, i: u8) -> Option<Cue> {
        if i >= N * N || self.solved || self.glass & (1 << i) == 0 {
            return None;
        }
        let before = self.beam.lit & self.lamps;
        self.faces ^= 1 << i;
        self.turns = self.turns.saturating_add(1);
        self.spinning = Some(i);
        self.ticks = HIT;
        self.beam = cast(self.start, self.glass, self.faces);
        self.solved = self.beam.shore == Some(self.end) && self.beam.lit & self.lamps == self.lamps;
        if self.solved {
            self.flash = 35;
            return Some(Cue::Star);
        }
        // Find the first divergence on the intended route. An unlit
        // mirror can't be the first divergence.
        let wrong = (self.solution ^ self.faces) & self.glass;
        let path = cast(self.start, self.glass, self.solution);
        for &cell in &path.path[..usize::from(path.len)] {
            if wrong & (1 << cell) != 0 {
                self.suggested = cell;
                break;
            }
        }
        Some(if (self.lamps & self.beam.lit & !before) != 0 {
            Cue::Chain
        } else {
            Cue::Turn
        })
    }

    pub(super) fn tick(&mut self) {
        self.ticks = self.ticks.saturating_sub(1);
        if self.ticks == 0 {
            self.spinning = None;
        }
        self.flash = self.flash.saturating_sub(1);
    }
}
