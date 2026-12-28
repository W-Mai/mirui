use crate::core::i18n::Phrase;
use crate::tr;
use crate::types::Fixed64;

pub(crate) const MAX_BALLS: usize = 8;
pub(crate) const MAX_PADS: usize = 6;
pub(crate) const MAX_PARTICLES: usize = 24;
pub(crate) const MAX_RINGS: usize = 8;
pub(crate) const TRAIL_LEN: usize = 6;
pub(crate) const RIPPLE_TIME: Fixed64 = Fixed64::from_ratio(21, 100);
pub(crate) const NOTE_TIME: Fixed64 = Fixed64::from_ratio(30, 100);

/// The walls the marbles bounce off, in board units. The board view starts
/// at y = 52, so the floor sits just above its bottom edge.
pub(crate) const WORLD_LEFT: i64 = 19;
pub(crate) const WORLD_RIGHT: i64 = 461;
pub(crate) const WORLD_TOP: i64 = 60;
pub(crate) const WORLD_BOTTOM: i64 = 308;

pub(crate) const PALETTE: [u32; 6] = [0x3263ee, 0xfa96c5, 0xf3425c, 0xb082ef, 0x62aff7, 0xff9776];
pub(crate) const PAD_PITCHES: [u8; 10] = [60, 62, 64, 67, 69, 72, 74, 76, 79, 81];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Vec2 {
    pub(crate) x: Fixed64,
    pub(crate) y: Fixed64,
}

impl Vec2 {
    pub(crate) const fn new(x: i64, y: i64) -> Self {
        Self {
            x: Fixed64::from_int(x),
            y: Fixed64::from_int(y),
        }
    }

    pub(super) const fn fixed(x: Fixed64, y: Fixed64) -> Self {
        Self { x, y }
    }

    pub(super) fn length(self) -> Fixed64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    #[inline]
    pub(super) fn length_below(self, threshold: Fixed64) -> Option<Fixed64> {
        let squared = self.x * self.x + self.y * self.y;
        // Keep the rounded boundary for the exact sqrt comparison.
        if squared > threshold * threshold {
            return None;
        }
        let distance = squared.sqrt();
        (distance < threshold).then_some(distance)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Page {
    Play,
    Edit,
    Scenes,
    Settings,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Theme {
    pub(crate) name: Phrase,
    pub(crate) subtitle: Phrase,
    pub(crate) accent: u32,
    pub(crate) gravity: Fixed64,
}

pub(crate) const THEMES: [Theme; 3] = [
    Theme {
        name: tr!(en: "DAYDREAM", zh: "午后"),
        subtitle: tr!(en: "NORMAL GRAVITY", zh: "标准重力"),
        accent: 0x284aea,
        gravity: Fixed64::from_ratio(80, 100),
    },
    Theme {
        name: tr!(en: "AFTER HOURS", zh: "入夜"),
        subtitle: tr!(en: "LOW GRAVITY", zh: "低重力"),
        accent: 0x7643c8,
        gravity: Fixed64::from_ratio(45, 100),
    },
    Theme {
        name: tr!(en: "ZERO GRAVITY", zh: "失重"),
        subtitle: tr!(en: "NEARLY WEIGHTLESS", zh: "几近失重"),
        accent: 0x1569c6,
        gravity: Fixed64::from_ratio(8, 100),
    },
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pad {
    pub(crate) id: u32,
    pub(crate) letter: u8,
    pub(crate) pos: Vec2,
    pub(crate) radius: Fixed64,
    pub(crate) color: u32,
    pub(crate) bounce: Fixed64,
    pub(crate) pulse: Fixed64,
    pub(crate) pitch: u8,
    pub(crate) timbre: PadTimbre,
    pub(super) last_hit: Fixed64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum PadTimbre {
    Mallet,
    Synth,
    Bass,
    Drum,
}

impl PadTimbre {
    pub(crate) const fn label(self) -> Phrase {
        match self {
            Self::Mallet => tr!(en: "MALLET", zh: "明亮"),
            Self::Synth => tr!(en: "SYNTH", zh: "合成"),
            Self::Bass => tr!(en: "BASS", zh: "低音"),
            Self::Drum => tr!(en: "DRUM", zh: "鼓点"),
        }
    }

    pub(super) const fn next(self) -> Self {
        match self {
            Self::Mallet => Self::Synth,
            Self::Synth => Self::Bass,
            Self::Bass => Self::Drum,
            Self::Drum => Self::Mallet,
        }
    }
}

// Retain the intended rebound speed while the surface compresses. Only
// one contact owns a marble. A second collider can dislodge it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Contact {
    pub(super) slot: u8,
    pub(super) exit_speed: Fixed64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ball {
    pub(super) contact: Option<Contact>,
    pub(crate) pos: Vec2,
    pub(crate) velocity: Vec2,
    pub(crate) trail: [Vec2; TRAIL_LEN],
    pub(crate) trail_len: usize,
    pub(super) trail_clock: Fixed64,
    pub(super) cooldown: [Fixed64; MAX_PADS],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ring {
    pub(crate) pos: Vec2,
    pub(crate) radius: Fixed64,
    pub(crate) age: Fixed64,
    pub(crate) color: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Particle {
    pub(crate) pos: Vec2,
    pub(crate) velocity: Vec2,
    pub(crate) kind: u8,
    pub(crate) age: Fixed64,
    pub(crate) color: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MarbleSound {
    Pad {
        slot: u8,
        pitch: u8,
        timbre: PadTimbre,
        gain: u8,
        delay_ms: u16,
    },
}
