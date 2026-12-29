//! Fishing uses the same one-button input on the touchscreen and D-pad.
//! A cast does not time out while the player is still choosing a spot.
use super::Cue;
use super::pier::Stream;

pub(crate) const SPECIES: usize = 9;
const LENGTH: [u8; SPECIES] = [12, 32, 18, 37, 16, 48, 24, 56, 135];
pub(crate) const LINE: u16 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cast {
    Ready,
    Waiting,
    Bite,
    Reeling,
    Landed,
    Missed,
    Snapped,
    Escaped,
}

#[derive(Debug)]
pub(crate) struct Fishing {
    pub(crate) stage: Cast,
    pub(crate) fish: u8,
    pub(crate) size: u8,
    pub(crate) spot: u8,
    pub(crate) ticks: u16,
    pub(crate) delay: u8,
    stressed: bool,
    pub(crate) held: bool,
    pub(crate) progress: u16,
    pub(crate) tension: u16,
    pub(crate) gentle: bool,
    rng: Stream,
    caught: u16,
}

impl Fishing {
    pub(super) fn new(seed: u32, spot: u8, caught: u16, gentle: bool) -> Self {
        let mut game = Self {
            stage: Cast::Ready,
            fish: 0,
            size: 0,
            spot,
            ticks: 0,
            delay: 0,
            stressed: false,
            progress: 0,
            tension: 0,
            held: false,
            gentle,
            rng: Stream(seed),
            caught,
        };
        game.location(spot);
        game
    }

    pub(super) fn location(&mut self, spot: u8) {
        if self.stage != Cast::Ready || spot > 2 {
            return;
        }
        self.spot = spot;
        let base = spot * 3;
        let mut fish = base + self.rng.pick(3);
        // Before a page of the album is full, prefer an unseen visitor.
        for _ in 0..2 {
            if self.caught & (1 << fish) == 0 {
                break;
            }
            fish = base + (fish - base + 1) % 3;
        }
        self.fish = fish;
        let typical = LENGTH[usize::from(fish)];
        self.size = typical - typical / 4 + self.rng.pick(typical / 2 + 1);
    }

    pub(super) fn press(&mut self, held: bool) -> Option<Cue> {
        if !held {
            self.held = false;
            return None;
        }
        if self.held {
            return None;
        }
        self.held = true;
        match self.stage {
            Cast::Ready => {
                self.stage = Cast::Waiting;
                self.delay = 58 + self.rng.pick(66);
                self.ticks = u16::from(self.delay);
                Some(Cue::Splash)
            }
            Cast::Bite => {
                self.stage = Cast::Reeling;
                self.ticks = 0;
                self.progress = 95;
                Some(Cue::Brace)
            }
            Cast::Reeling => Some(Cue::Turn),
            _ => None,
        }
    }

    pub(crate) fn struggle(&self) -> u16 {
        // A small tug signals a longer burst. The period varies by species.
        self.ticks % (132 - 4 * u16::from(self.fish))
    }

    pub(crate) fn dart(&self) -> bool {
        self.stage == Cast::Reeling && (61..=88).contains(&self.struggle())
    }

    pub(crate) fn warning(&self) -> bool {
        self.stage == Cast::Reeling && (46..=60).contains(&self.struggle())
    }

    pub(crate) fn tight(&self) -> bool {
        self.stage == Cast::Reeling && self.stressed
    }

    pub(crate) fn finished(&self) -> bool {
        !matches!(
            self.stage,
            Cast::Ready | Cast::Waiting | Cast::Bite | Cast::Reeling
        )
    }

    pub(super) fn tick(&mut self) -> Option<Cue> {
        match self.stage {
            Cast::Ready => {}
            Cast::Waiting => {
                self.ticks -= 1;
                if self.ticks == 0 {
                    self.stage = Cast::Bite;
                    self.ticks = if self.gentle { 140 } else { 83 };
                    return Some(Cue::Bite);
                }
            }
            Cast::Bite => {
                self.ticks -= 1;
                if self.ticks == 0 {
                    self.stage = Cast::Missed;
                }
            }
            Cast::Reeling => {
                self.ticks += 1;
                let burst = self.dart();
                let pull = if self.held {
                    self.progress = (self.progress + if burst { 2 } else { 8 }).min(LINE);
                    if self.gentle {
                        if burst { 22 } else { 6 }
                    } else if burst {
                        36
                    } else {
                        9 + u16::from(self.fish) / 3
                    }
                } else {
                    self.progress = self.progress.saturating_sub(if burst { 3 } else { 1 });
                    self.tension = self.tension.saturating_sub(if burst { 19 } else { 26 });
                    0
                };
                self.tension = (self.tension + pull).min(LINE);
                // Keep the release cue stable while the spool cools down.
                if self.tension >= 680 {
                    self.stressed = true;
                }
                if self.tension <= 255 {
                    self.stressed = false;
                }
                let result = if self.tension >= LINE {
                    Cast::Snapped
                } else if self.progress >= LINE {
                    Cast::Landed
                } else if self.progress == 0 || self.ticks >= if self.gentle { 1000 } else { 700 } {
                    Cast::Escaped
                } else {
                    if self.struggle() == 46 {
                        return Some(Cue::Bite);
                    }
                    return None;
                };
                self.stage = result;
                self.ticks = 0;
                self.held = false;
                return Some(if result == Cast::Landed {
                    Cue::Splash
                } else {
                    Cue::Knock
                });
            }
            _ => self.ticks = self.ticks.saturating_add(1),
        }
        None
    }
}
