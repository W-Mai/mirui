//! Optional visits to the fish market, the jetty and the lighthouse.
//! One active board, one record book. A visit never advances the tide.
use super::beacon::Beacon;
use super::fishing::{Cast, Fishing, SPECIES};
use super::market::{Market, Phase};
use super::progress::next_seed;
use super::{Command, Cue, Page, Town};

#[derive(Debug)]
pub(super) struct Stream(pub u32);

impl Stream {
    pub(super) fn word(&mut self) -> u16 {
        self.0 = next_seed(self.0);
        (self.0 >> 16) as u16
    }
    pub(super) fn pick(&mut self, count: u8) -> u8 {
        ((u32::from(self.word()) * u32::from(count)) >> 16) as u8
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Game {
    #[default]
    Market,
    Fishing,
    Beacon,
}

impl Game {
    pub(crate) const ALL: [Self; 3] = [Self::Market, Self::Fishing, Self::Beacon];

    pub(crate) fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Ledger {
    pub(crate) wins: [u16; 3],
    pub(crate) stamps: u32,
    pub(crate) stars: [u8; 3],
    pub(crate) fish: [u8; SPECIES],
    pub(crate) buddy: Option<super::Companion>,
    pub(crate) trained: u16,
    pub(crate) best: u16,
    pub(crate) ready: u8,
    pub(crate) active: u8,
    pub(crate) seed: u32,
}

impl Ledger {
    pub(crate) fn caught(self) -> u16 {
        self.fish
            .iter()
            .enumerate()
            .fold(0, |bits, (i, &cm)| bits | ((cm != 0) as u16) << i)
    }

    pub(crate) fn loaded(self, kind: Game) -> bool {
        self.active & kind.bit() != 0
    }

    pub(super) fn embark(&mut self) {
        // A resumed voyage may already carry today's supply while the
        // same item earned from pause is packed for the following tide.
        let load = self.ready & !self.active;
        self.active |= load;
        self.ready &= !load;
    }
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub(crate) struct Receipt {
    pub(crate) game: Game,
    pub(crate) stars: u8,
    pub(crate) total: u16,
    pub(crate) fish: u8,
    pub(crate) personal_best: bool,
    pub(crate) loaded: bool,
    pub(crate) chain: u8,
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub(crate) enum Meter {
    #[default]
    None,
    Order(u16, u16, u8, bool),
    Rod(Cast, bool, bool, bool),
    Lights(u8, u8, u16),
    Arriving,
}

#[derive(Debug, Default)]
pub(crate) enum Board {
    #[default]
    Closed,
    Shells(Market),
    Rod(Fishing),
    Lights(Beacon),
}

#[derive(Debug)]
pub(crate) struct Pier {
    pub(crate) board: Board,
    pub(crate) receipt: Receipt,
    pub(crate) chosen: Game,
    pub(crate) cursor: u8,
    pub(crate) keys: bool,
    pub(crate) idle: u16,
    pub(crate) hint: u8,
    pub(crate) time: u32,
    pub(crate) arena: Page,
    pub(crate) spot: u8,
    pub(crate) grabbed: bool,
    helped: bool,
}

impl Default for Pier {
    fn default() -> Self {
        Self {
            board: Board::Closed,
            receipt: Receipt::default(),
            chosen: Game::Market,
            cursor: 0,
            keys: false,
            idle: 0,
            hint: 0,
            time: 0,
            arena: Page::Haven,
            spot: 0,
            grabbed: false,
            helped: false,
        }
    }
}

impl Page {
    pub(crate) fn at_pier(self) -> bool {
        matches!(self, Self::Pier | Self::Pastime | Self::Album | Self::Prize)
    }
}

impl Pier {
    pub(super) fn moving(&self) -> bool {
        match &self.board {
            Board::Shells(b) => b.phase != Phase::Waiting,
            Board::Lights(b) => b.ticks > 0 || b.solved,
            Board::Rod(f) => f.stage != Cast::Ready,
            Board::Closed => false,
        }
    }

    // Avoid redrawing a settled tray between gestures. Animated backgrounds
    // advance more slowly than the physics, like the expedition's idle pose.
    pub(super) fn frame_time(&self) -> u32 {
        if self.moving() {
            return self.time;
        }
        if let Board::Shells(b) = &self.board
            && b.picked.is_none()
            && !self.hinting()
        {
            return 0;
        }
        self.time / 4 * 4
    }
    pub(super) fn meter(&self) -> Meter {
        match &self.board {
            Board::Shells(board) => Meter::Order(
                board.score,
                board.goal,
                board.left,
                board
                    .picked
                    .is_some_and(|i| board.tiles[usize::from(i)] == super::PEARL),
            ),
            Board::Rod(rod) => Meter::Rod(
                rod.stage,
                rod.held,
                rod.dart() || rod.warning(),
                rod.tight(),
            ),
            Board::Lights(beam) if beam.solved => Meter::Arriving,
            Board::Lights(beam) => Meter::Lights(
                (beam.lamps & beam.beam.lit).count_ones() as u8,
                beam.lamps.count_ones() as u8,
                beam.turns,
            ),
            Board::Closed => Meter::None,
        }
    }

    pub(crate) fn hinting(&self) -> bool {
        self.hint > 0 || (self.idle >= 160 && (self.idle - 160) % 205 < 74)
    }

    pub(super) fn cancel(&mut self) {
        self.grabbed = false;
        if let Board::Rod(rod) = &mut self.board {
            rod.press(false);
        }
    }
}

impl Town {
    pub(super) fn visit(&mut self) {
        self.pier.arena = self.page;
        self.pier.spot = (self.trip.route as u8) % 3;
        self.return_to_quay();
    }

    fn return_to_quay(&mut self) {
        self.pier.board = Board::Closed;
        self.show(Page::Pier);
        self.selection = self.pier.chosen as u8;
    }

    fn play(&mut self) {
        let kind = self.pier.chosen;
        self.ledger.seed = next_seed(self.ledger.seed);
        let seed = self.ledger.seed ^ self.home.seed.rotate_left(7);
        let wins = self.ledger.wins[kind as usize];
        self.pier.board = match kind {
            Game::Market => Board::Shells(Market::new(seed, wins)),
            Game::Fishing => Board::Rod(Fishing::new(
                seed,
                self.pier.spot,
                self.ledger.caught(),
                self.home.assist,
            )),
            Game::Beacon => Board::Lights(Beacon::new(seed, wins)),
        };
        self.pier.time = 0;
        self.pier.idle = 0;
        self.pier.cursor = match &self.pier.board {
            Board::Lights(b) => b.suggested,
            _ => 12,
        };
        self.pier.keys = false;
        self.pier.hint = 0;
        self.pier.grabbed = false;
        self.pier.helped = false;
        self.sound(Cue::Rig);
        self.show(Page::Pastime);
    }

    pub(super) fn pier_command(&mut self, cmd: Command) {
        use Command::*;
        match (self.page, cmd) {
            (Page::Pier, Back) => self.show(self.pier.arena),
            (Page::Pier, Select(i)) if i < 3 => {
                self.selection = i;
                self.pier.chosen = Game::ALL[i as usize];
                self.changed = 12;
                self.sound(Cue::Pick);
            }
            (Page::Pier, Confirm) | (Page::Prize, Confirm) => self.play(),
            (Page::Pier | Page::Prize, Journal) => {
                self.show(Page::Album);
                self.selection = if self.pier.chosen == Game::Fishing
                    && self.pier.receipt.game == Game::Fishing
                {
                    self.pier.receipt.fish
                } else {
                    self.ledger.caught().trailing_zeros().min(8) as u8
                };
                if self.ledger.caught() == 0 {
                    self.selection = 0;
                }
            }
            (Page::Pastime, Back) if self.finish_early() => self.step_pier(),
            (Page::Album, Partner | Confirm) => self.choose_companion(),
            (Page::Album | Page::Pastime | Page::Prize, Back) => self.return_to_quay(),
            (Page::Album, Select(i)) if i < 9 => {
                self.selection = i;
                self.changed = 10;
                self.sound(Cue::Pick);
            }
            (Page::Pastime, Select(i)) => {
                let cue = match &mut self.pier.board {
                    Board::Shells(b) => b.choose(i),
                    Board::Lights(b) => b.turn(i),
                    Board::Rod(r) if r.stage == Cast::Ready && i < 3 => {
                        self.pier.spot = i;
                        r.location(i);
                        Some(Cue::Pick)
                    }
                    _ => None,
                };
                if let Some(cue) = cue {
                    self.pier.idle = 0;
                    self.pier.hint = 0;
                    self.sound(cue);
                }
            }
            (Page::Pastime, Hint) => {
                if let Board::Rod(rod) = &self.pier.board {
                    if rod.stage == Cast::Ready {
                        self.pier_command(Select((rod.spot + 1) % 3));
                    }
                } else {
                    self.pier.hint = 122;
                    self.pier.idle = 0;
                    self.pier.helped = true;
                    if let Board::Shells(b) = &mut self.pier.board {
                        b.picked = None;
                    }
                    self.sound(Cue::Pick);
                }
            }
            (Page::Pastime, Confirm) => self.pier_command(Select(self.pier.cursor)),
            _ => return,
        }
        self.focus = None;
    }

    pub(super) fn pier_key(&mut self, bit: u8) {
        let n = match (&self.pier.board, self.page) {
            (_, Page::Album) => 3,
            (Board::Shells(_), _) => super::market::SIDE,
            (Board::Lights(_), _) => super::beacon::N,
            (Board::Rod(_), _) => {
                let left = matches!(bit, 1 | 4);
                self.pier_command(Command::Select(
                    (self.pier.spot + if left { 2 } else { 1 }) % 3,
                ));
                return;
            }
            _ => return,
        };
        let album = self.page == Page::Album;
        let from = if album {
            self.selection
        } else {
            self.pier.cursor
        };
        let (x, y) = (from % n, from / n);
        let index = match bit {
            1 => y * n + (x + n - 1) % n,
            2 => y * n + (x + 1) % n,
            4 => (y + n - 1) % n * n + x,
            _ => (y + 1) % n * n + x,
        };
        if album {
            self.pier_command(Command::Select(index));
        } else {
            self.pier.keys = true;
            self.pier.cursor = index;
        }
    }

    // Back after victory banks the result, even during the final flourish.
    fn finish_early(&mut self) -> bool {
        match &mut self.pier.board {
            Board::Shells(b) if b.stars() > 0 => {
                b.phase = Phase::Done;
                b.ticks = 0;
            }
            Board::Lights(b) if b.solved => b.flash = 0,
            Board::Rod(f) if f.stage == Cast::Landed => f.ticks = 30,
            _ => return false,
        }
        true
    }

    pub(super) fn step_pier(&mut self) {
        self.pier.time = self.pier.time.wrapping_add(1);
        if self.page != Page::Pastime {
            return;
        }
        if self.pier.moving() {
            self.pier.idle = 0;
        } else {
            self.pier.idle = self.pier.idle.checked_add(1).unwrap_or(160);
        }
        self.pier.hint = self.pier.hint.saturating_sub(1);
        let mut result = Receipt {
            game: self.pier.chosen,
            ..Receipt::default()
        };
        let (done, sound) = match &mut self.pier.board {
            Board::Shells(b) => {
                let cue = b.tick();
                result.total = b.score;
                result.chain = b.best_chain;
                result.stars = b.stars();
                result.personal_best = result.stars != 0 && b.score > self.ledger.best;
                (b.phase == Phase::Done, cue)
            }
            Board::Rod(rod) => {
                let cue = rod.tick();
                result.fish = rod.fish;
                if rod.stage == Cast::Landed {
                    result.total = rod.size.into();
                    result.stars = rod.fish % 3 + 1;
                    result.personal_best = rod.size > self.ledger.fish[rod.fish as usize];
                }
                (rod.finished() && rod.ticks >= 30, cue)
            }
            Board::Lights(b) => {
                b.tick();
                result.total = b.turns;
                result.stars = 1
                    + u8::from(b.turns <= u16::from(b.par) + 2)
                    + u8::from(b.turns <= u16::from(b.par) && !self.pier.helped);
                (b.solved && b.flash == 0, None)
            }
            _ => return,
        };
        if let Some(cue) = sound {
            self.sound(cue);
        }
        if done {
            self.settle_game(result);
        }
    }

    fn settle_game(&mut self, mut receipt: Receipt) {
        let ledger = &mut self.ledger;
        let game = receipt.game;
        let i = game as usize;
        if game == Game::Market && receipt.stars > 0 {
            ledger.best = ledger.best.max(receipt.total);
        }
        if receipt.stars > 0 {
            ledger.wins[i] = ledger.wins[i].saturating_add(1);
            ledger.stars[i] = ledger.stars[i].max(receipt.stars);
            if game == Game::Fishing {
                let best = &mut ledger.fish[receipt.fish as usize];
                *best = (*best).max(receipt.total as u8);
            }
            receipt.loaded = ledger.ready & game.bit() == 0;
            ledger.ready |= game.bit();
            self.sound(Cue::Star);
        } else {
            self.sound(Cue::Knock);
        }
        self.pier.receipt = receipt;
        self.pier.board = Board::Closed;
        self.show(Page::Prize);
        self.save_visit();
    }

    pub(super) fn save_visit(&mut self) {
        // Banking a record from pause must not also bank a live cargo,
        // replenish hearts, or move the checkpoint to the harbour.
        #[cfg(any(feature = "persistence", test))]
        {
            self.checkpoint.ledger.save_visit(&self.ledger);
            #[cfg(feature = "persistence")]
            {
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }
}

#[cfg(any(feature = "persistence", test))]
impl Ledger {
    fn save_visit(&mut self, live: &Self) {
        let active = self.active;
        *self = *live;
        self.active = active;
    }
}
