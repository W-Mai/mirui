//! The parts that travel with a shell, and the offers waiting on each coast.
//! A trigger and a tool share one side. Each fits a different socket.
use super::progress::next_seed;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Trigger {
    Ratchet,
    Wheel,
    Rudder,
    Hook,
    Guard,
    Bell,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Tool {
    Fan,
    Coil,
    Oil,
    Raft,
    Barbs,
    Whistle,
}

pub(crate) const TRIGGERS: [Trigger; 6] = [
    Trigger::Ratchet,
    Trigger::Wheel,
    Trigger::Rudder,
    Trigger::Hook,
    Trigger::Guard,
    Trigger::Bell,
];
pub(crate) const TOOLS: [Tool; 6] = [
    Tool::Fan,
    Tool::Coil,
    Tool::Oil,
    Tool::Raft,
    Tool::Barbs,
    Tool::Whistle,
];
pub(crate) const SAIL_PRICE: u16 = 16;
pub(crate) const CHASE_REWARD: u16 = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Fitting {
    Trigger(Trigger),
    Tool(Tool),
}

impl Fitting {
    pub(crate) fn index(self) -> u8 {
        match self {
            Self::Trigger(t) => t as u8,
            Self::Tool(t) => 6 + t as u8,
        }
    }
    fn mask(self) -> u16 {
        1 << self.index()
    }
    fn at(i: u8) -> Self {
        if i < 6 {
            Self::Trigger(TRIGGERS[i as usize])
        } else {
            Self::Tool(TOOLS[i as usize - 6])
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Pair {
    pub(crate) trigger: Option<Trigger>,
    pub(crate) tool: Option<Tool>,
}

impl Pair {
    pub(crate) fn pattern(self) -> Option<u8> {
        Some(self.trigger? as u8 * 6 + self.tool? as u8)
    }
    pub(crate) fn from_pattern(id: u8) -> Self {
        Self {
            trigger: Some(TRIGGERS[usize::from(id / 6)]),
            tool: Some(TOOLS[usize::from(id % 6)]),
        }
    }
    pub(crate) fn matched(self) -> bool {
        matches!((self.trigger,self.tool),(Some(t),Some(v)) if t as u8==v as u8)
    }
    pub(crate) fn with(self, part: Fitting) -> Self {
        match part {
            Fitting::Trigger(t) => Self {
                trigger: Some(t),
                ..self
            },
            Fitting::Tool(t) => Self {
                tool: Some(t),
                ..self
            },
        }
    }
    pub(crate) fn replaced(self, part: Fitting) -> Option<Fitting> {
        match part {
            Fitting::Trigger(_) => self.trigger.map(Fitting::Trigger),
            Fitting::Tool(_) => self.tool.map(Fitting::Tool),
        }
    }
    fn rank(self, part: Fitting) -> (u8, bool) {
        let occupied = self.replaced(part).is_some();
        let after = self.with(part);
        (
            if occupied {
                0
            } else if after.pattern().is_some() {
                2
            } else {
                1
            },
            after.matched(),
        )
    }
}

/// Saved between tides. Boat patterns use one bit per combination. IDs for
/// displayed and paid sails are one-based, reserving zero for a bare sail.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Rig {
    pub(crate) sides: [Pair; 2],
    pub(crate) flags: [u8; 5],
    pub(crate) displayed: u8,
    pub(crate) booked: u8,
    pub(crate) pursuit: bool,
}

impl Rig {
    pub(crate) fn owns(&self, id: u8) -> bool {
        id < 36 && self.flags[(id / 8) as usize] & (1 << (id % 8)) != 0
    }
    pub(crate) fn count(&self) -> u8 {
        self.flags.iter().map(|b| b.count_ones() as u8).sum()
    }
    pub(super) fn collect(&mut self, patterns: [Option<u8>; 2]) {
        let display = patterns
            .into_iter()
            .flatten()
            .find(|&id| !self.owns(id))
            .or(patterns[0])
            .or(patterns[1]);
        for id in patterns.into_iter().flatten() {
            self.flags[(id / 8) as usize] |= 1 << (id % 8);
        }
        if let Some(id) = display {
            self.displayed = id + 1;
        }
    }
    pub(super) fn unload(&mut self) {
        self.sides = Default::default();
        self.booked = 0;
        self.pursuit = false;
    }
    pub(crate) fn filled(&self) -> bool {
        self.sides != [Pair::default(); 2]
    }
    pub(crate) fn can_swap(&self) -> bool {
        self.sides.iter().any(|side| side.tool.is_some())
    }
    pub(super) fn swap(&mut self) {
        let [left, right] = &mut self.sides;
        core::mem::swap(&mut left.tool, &mut right.tool);
    }
    fn used(&self) -> u16 {
        let mut used = 0;
        for side in self.sides {
            if let Some(t) = side.trigger {
                used |= Fitting::Trigger(t).mask();
            }
            if let Some(t) = side.tool {
                used |= Fitting::Tool(t).mask();
            }
        }
        used
    }
    // Prefer finishing an empty socket before offering to change a full pair.
    fn mate(&self, used: u16) -> u16 {
        for full in [false, true] {
            for side in self.sides {
                if side.pattern().is_some() != full {
                    continue;
                }
                for index in [
                    side.trigger.map(|t| t as u8 + 6),
                    side.tool.map(|t| t as u8),
                ]
                .into_iter()
                .flatten()
                {
                    if used & (1 << index) == 0 {
                        return 1 << index;
                    }
                }
            }
        }
        0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Offers {
    pub(crate) parts: [Fitting; 6],
    pub(crate) bundles: u8,
    pub(crate) more: bool,
    pub(crate) right: bool,
    pub(crate) keep: bool,
    pub(super) manual: bool,
    pub(super) paused: bool,
}

impl Offers {
    pub(crate) fn draw(seed: u32, rig: &Rig) -> Self {
        let used = rig.used();
        let mut roll = Draw::new(seed, 0xA163_41DF);
        let triggers = (used & 63).count_ones();
        let tools = (used >> 6).count_ones();
        let two = triggers < tools || (triggers == tools && roll.pick(2) == 0);
        let forced = if rig.booked > 0 {
            1 << ((rig.booked - 1) / 6)
        } else {
            0
        };
        let first = roll.trio(used, forced, Some(two));
        let used = used | first;
        let second = Draw::new(seed, 0x5718_390B).trio(used, rig.mate(used), None);
        let mut layout = Draw::new(seed, 0xD812_C631);
        let [a, b, c] = layout.order(first);
        let [d, e, f] = layout.order(second);
        Self {
            parts: [a, b, c, d, e, f],
            bundles: 0,
            more: false,
            right: false,
            keep: false,
            manual: false,
            paused: false,
        }
    }
    pub(crate) fn item(&self, slot: u8) -> Fitting {
        self.parts[usize::from(slot) + if self.more { 3 } else { 0 }]
    }
    pub(crate) fn price(&self) -> u8 {
        if self.more { 3 } else { u8::from(self.keep) }
    }
    pub(super) fn preview(&mut self, sides: [Pair; 2], slot: u8) {
        self.keep = false;
        if !self.manual {
            let part = self.item(slot);
            self.right = sides[1].rank(part) > sides[0].rank(part);
        }
    }
}

// Draw one valid triple by rank. Iterating 12 choose 3 twice is bounded,
// happens only on departure and never needs a list of possible hands.
struct Draw(u32);
impl Draw {
    fn new(seed: u32, tag: u32) -> Self {
        Self(next_seed(seed ^ tag).rotate_left(13))
    }
    fn pick(&mut self, n: u32) -> u32 {
        let threshold = n.wrapping_neg() % n;
        loop {
            self.0 = next_seed(self.0);
            let x = self.0;
            let sample = (x ^ (x >> 16)).wrapping_mul(0x9E37_79B9);
            let product = u64::from(sample) * u64::from(n);
            if product as u32 >= threshold {
                return (product >> 32) as u32;
            }
        }
    }
    fn trio(&mut self, used: u16, must: u16, two: Option<bool>) -> u16 {
        let hands = || {
            (0..10)
                .flat_map(|a| {
                    (a + 1..11).flat_map(move |b| {
                        (b + 1..12).map(move |c| (1u16 << a) | (1 << b) | (1 << c))
                    })
                })
                .filter(|&m| {
                    m & used == 0
                        && m & must == must
                        && match (m & 63).count_ones() {
                            1 => two != Some(true),
                            2 => two != Some(false),
                            _ => false,
                        }
                })
        };
        let rank = self.pick(hands().count() as u32);
        hands()
            .nth(rank as usize)
            .expect("both sockets have at least four available parts")
    }
    fn order(&mut self, mut mask: u16) -> [Fitting; 3] {
        let mut parts = core::array::from_fn(|_| {
            let i = mask.trailing_zeros() as u8;
            mask &= mask - 1;
            Fitting::at(i)
        });
        parts.swap(2, self.pick(3) as usize);
        parts.swap(1, self.pick(2) as usize);
        parts
    }
}
