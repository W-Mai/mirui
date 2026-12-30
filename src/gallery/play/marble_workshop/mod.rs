//! Marble Workshop. A single ball always completes its flight, including
//! the return track. A release can never enqueue a shot for a later turn.
mod board;
mod impact;
mod motion;
mod run;
#[cfg(feature = "persistence")]
mod save;
mod turn;

use super::{change::ChangeSet, clock::BoundedClock, plane::Vec2};
use crate::prelude::{Fixed, model};
pub(crate) use board::{BASE, Floor, Kind, LIMIT, Part, RISE};
pub(crate) use impact::{Effect, Impact};
pub(crate) use motion::{Shot, bend_at, offset, track};
pub(crate) use run::{Choice, Marble, Run, Theme};
#[cfg(feature = "persistence")]
pub(crate) use save::{Checkpoint, SAVE_LEN};

fn f(x: i32) -> Fixed {
    Fixed::from_int(x)
}
fn point(x: i32, y: i32) -> Vec2 {
    Vec2::new(f(x), f(y))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Ready,
    Flying,
    Return { start: Fixed, time: u8, total: u8 },
    Load(u8),
    March(u8),
    Climb(u8),
    Won(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Play,
    Pause,
    Guide,
    Order,
    Reset,
    Choose,
    Next,
    Reward,
    Replace(Marble),
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    Launch,
    Hit,
    Crack,
    Break,
    Spring,
    Arc,
    Catch,
    Ready,
    Clear,
    Fall,
    Press,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Back,
    Confirm,
    Move(i8),
    Select(u8),
    Pause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Menu {
    pub(crate) page: Page,
    pub(crate) focus: u8,
    pub(crate) first: Option<u8>,
    pub(crate) run: Run,
    pub(crate) spent: u8,
    pub(crate) locked: bool,
    pub(crate) started: bool,
    pub(crate) jade: bool,
}

impl Menu {
    pub(crate) fn fresh(self) -> bool {
        self.run.stage == 1 && !self.started
    }

    pub(crate) fn fittings(self) -> [u8; 3] {
        [self.run.spring, self.run.bank, self.run.brake]
    }

    pub(crate) fn can_swap(self) -> bool {
        self.run.capacity() > self.spent + u8::from(self.locked) + 1
    }
    pub(crate) fn count(self) -> u8 {
        match self.page {
            Page::Play | Page::Guide | Page::Lost => 1,
            Page::Pause => 5,
            Page::Order => self.run.capacity() + 1,
            Page::Reset => 2,
            Page::Choose => 13,
            Page::Next => 12,
            Page::Reward => 3,
            Page::Replace(_) => self.run.capacity() + 1,
        }
    }

    pub(crate) fn enabled(self, slot: u8) -> bool {
        if slot >= self.count() {
            return false;
        }
        match self.page {
            Page::Next => self.run.visited & Theme::ALL[slot as usize].bit() == 0,
            Page::Replace(m) if slot < self.run.capacity() => self.run.rack[slot as usize] != m,
            Page::Order if slot < self.run.capacity() => {
                self.can_swap() && slot >= self.spent + u8::from(self.locked)
            }
            _ => true,
        }
    }
}

#[model(change=ChangeSet,watch(visual=ChangeSet::VISUAL),persistence(key="marble_workshop/run"))]
#[derive(Debug)]
pub(crate) struct Workshop {
    #[observe]
    pub(crate) viewport: (u16, u16),
    #[observe]
    pub(crate) page: Page,
    pub(crate) run: Run,
    pub(crate) level: u8,
    pub(crate) rooms: [Floor; 3],
    pub(crate) phase: Phase,
    pub(crate) angle: Fixed,
    pub(crate) half: Fixed,
    pub(crate) height: Fixed,
    pub(crate) camera: Fixed,
    pub(crate) aiming: bool,
    pub(crate) spent: u8,
    pub(crate) tick: u32,
    pub(crate) shot: Shot,
    pub(crate) trail: [Vec2; 8],
    pub(crate) effects: [Option<Impact>; 12],
    pub(crate) impact_id: u32,
    pub(crate) reduced: bool,
    focus: u8,
    first: Option<u8>,
    hidden: bool,
    resumed: bool,
    started: bool,
    steering: i8,
    held: u16,
    clock: BoundedClock,
    sounds: [Option<Cue>; 4],
    #[cfg(feature = "persistence")]
    pub(crate) revision: u32,
    #[cfg(feature = "persistence")]
    pub(crate) checkpoint: Checkpoint,
}

impl Workshop {
    pub(crate) fn new(viewport: (u16, u16)) -> Self {
        let run = Run::new(Theme::Theatre, 0x756e_8a31, 0, false);
        let mut game = Self {
            viewport,
            page: Page::Play,
            run,
            level: 0,
            rooms: core::array::from_fn(|i| Floor::build(&run, i as u8)),
            phase: Phase::Ready,
            angle: f(14),
            half: f(128),
            height: f(256),
            camera: Fixed::ZERO,
            aiming: false,
            spent: 0,
            tick: 0,
            shot: Shot::ready(point(128, BASE), f(14)),
            trail: [Vec2::default(); 8],
            effects: [None; 12],
            impact_id: 0,
            reduced: false,
            focus: 0,
            first: None,
            hidden: false,
            resumed: false,
            started: false,
            steering: 0,
            held: 0,
            clock: BoundedClock::new(120, 100, 12),
            sounds: [None; 4],
            #[cfg(feature = "persistence")]
            revision: 0,
            #[cfg(feature = "persistence")]
            checkpoint: Checkpoint::default(),
        };
        game.reflow();
        game.save();
        game
    }

    // Keep the art on a steady animation cadence even on fast displays.
    // The rotating gate and current still use the simulation clock.
    pub(crate) fn ambient(&self) -> u32 {
        if self.reduced { 0 } else { self.tick / 8 * 8 }
    }

    pub(crate) fn live_board(&self) -> bool {
        matches!(self.run.theme, Theme::Deep | Theme::Vinyl)
    }

    fn reflow(&mut self) {
        let (w, h) = self.viewport;
        let size = i32::from(w.min(h)).max(1);
        self.half = Fixed::from_ratio(i32::from(w) * 128, size).clamp(f(128), f(360));
        self.height = Fixed::from_ratio(i32::from(h) * 256, size).clamp(f(256), f(684));
        for (i, room) in self.rooms.iter_mut().enumerate() {
            let summit = i + 1 == self.run.floors() as usize;
            room.fit(
                self.half,
                if summit {
                    self.height - f(256)
                } else {
                    Fixed::ZERO
                },
            );
        }
    }

    pub(crate) fn current(&self) -> Marble {
        self.run.rack[usize::from(self.spent.min(self.run.capacity() - 1))]
    }

    fn cue(&mut self, cue: Cue) {
        if self.run.muted || self.sounds.contains(&Some(cue)) {
            return;
        }
        if let Some(slot) = self.sounds.iter_mut().find(|item| item.is_none()) {
            *slot = Some(cue);
        }
    }

    fn save(&mut self) {
        #[cfg(feature = "persistence")]
        {
            self.checkpoint = Checkpoint::capture(self);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn cancel(&mut self) {
        self.aiming = false;
        self.steering = 0;
        self.held = 0;
    }

    fn open(&mut self, page: Page) {
        self.cancel();
        self.page = page;
        self.first = None;
        self.focus = 0;
        while self.focus + 1 < self.menu().count() && !self.menu().enabled(self.focus) {
            self.focus += 1;
        }
        self.clock.reset();
    }

    fn start_stage(&mut self) {
        self.open(Page::Play);
        self.effects.fill(None);
        self.tick = 0;
        self.level = 0;
        self.phase = Phase::Ready;
        self.angle = f(14);
        self.spent = 0;
        self.started = false;
        self.camera = Fixed::ZERO;
        for (i, room) in self.rooms.iter_mut().enumerate() {
            *room = Floor::build(&self.run, i as u8);
        }
        self.reflow();
        self.save();
    }

    fn upgrade(&mut self, choice: Choice, slot: usize) {
        self.run.advance(choice, slot);
        if self.run.starts_chapter() {
            self.open(Page::Next);
            self.save();
        } else {
            self.start_stage();
        }
    }

    fn select(&mut self, n: u8) {
        if !self.menu().enabled(n) {
            return;
        }
        let i = n as usize;
        match self.page {
            Page::Play => self.fire(),
            Page::Pause => match n {
                0 => self.open(Page::Play),
                1 => self.open(Page::Order),
                2 => self.open(Page::Guide),
                3 => {
                    self.run.muted = !self.run.muted;
                    #[cfg(feature = "persistence")]
                    {
                        self.checkpoint.sound(self.run.muted);
                        self.revision = self.revision.wrapping_add(1);
                    }
                }
                _ if !self.menu().fresh() => self.open(Page::Reset),
                _ => self.open(Page::Choose),
            },
            Page::Guide => self.open(Page::Pause),
            Page::Order => {
                self.focus = n;
                if n == self.run.capacity() {
                    self.open(Page::Pause);
                } else if let Some(first) = self.first.take() {
                    self.run.rack.swap(first.into(), i);
                    #[cfg(feature = "persistence")]
                    {
                        self.checkpoint.order(self.run.rack);
                        self.revision = self.revision.wrapping_add(1);
                    }
                } else {
                    self.first = Some(n);
                }
            }
            Page::Reset => self.open(if n == 0 { Page::Pause } else { Page::Choose }),
            Page::Lost => self.open(Page::Choose),
            Page::Choose if n == 12 => self.abort_pick(),
            Page::Choose | Page::Next => {
                let theme = Theme::ALL[i];
                if self.page == Page::Choose {
                    self.run = Run::new(
                        theme,
                        self.run.next_seed() ^ self.tick,
                        self.run.best,
                        self.run.muted,
                    );
                } else {
                    self.run.theme = theme;
                    self.run.visited |= theme.bit();
                }
                self.start_stage();
            }
            Page::Reward => {
                let offer = self.run.offers()[i];
                if let Choice::Load(m) = offer {
                    let count = self.run.capacity() as usize;
                    if let Some(slot) = self.run.rack[..count]
                        .iter()
                        .position(|r| *r == Marble::Plain)
                    {
                        self.upgrade(offer, slot);
                    } else if self.run.adds_slot() {
                        self.upgrade(offer, count);
                    } else {
                        self.open(Page::Replace(m));
                    }
                } else {
                    self.upgrade(offer, 0);
                }
            }
            Page::Replace(m) => {
                if n == self.run.capacity() {
                    self.open(Page::Reward);
                } else {
                    self.upgrade(Choice::Load(m), i);
                }
            }
        }
    }

    fn abort_pick(&mut self) {
        self.open(if self.rooms[self.level as usize].crossed(0) {
            Page::Lost
        } else {
            Page::Pause
        });
    }

    fn choose(&mut self, command: Command) {
        if self.hidden {
            return;
        }
        if self.page != Page::Play {
            self.cue(Cue::Press);
        }
        match command {
            Command::Back | Command::Pause => match self.page {
                Page::Play => self.open(Page::Pause),
                Page::Pause => self.open(Page::Play),
                Page::Choose => self.abort_pick(),
                Page::Guide | Page::Order | Page::Reset => self.open(Page::Pause),
                Page::Replace(_) => self.open(Page::Reward),
                _ => {}
            },
            Command::Move(step) => {
                let count = self.menu().count() as i16;
                if matches!(self.page, Page::Choose | Page::Next) && step.unsigned_abs() == 4 {
                    for delta in 1..=3 {
                        let target = i16::from(self.focus) + i16::from(step) * delta;
                        let next = if self.page == Page::Choose && target >= 12 {
                            12
                        } else {
                            target.rem_euclid(12) as u8
                        };
                        if self.menu().enabled(next) {
                            self.focus = next;
                            return;
                        }
                    }
                    return;
                }
                let mut index = i16::from(self.focus);
                for _ in 0..count {
                    index = (index + i16::from(step)).rem_euclid(count);
                    if self.menu().enabled(index as u8) {
                        self.focus = index as u8;
                        break;
                    }
                }
            }
            Command::Confirm => self.select(self.focus),
            Command::Select(n) => self.select(n),
        }
    }
}

#[model]
impl Workshop {
    pub(crate) fn sample<T>(&self, inspect: fn(&Self) -> T) -> T {
        inspect(self)
    }

    #[observe]
    pub(crate) fn menu(&self) -> Menu {
        Menu {
            page: self.page,
            focus: self.focus,
            first: self.first,
            run: self.run,
            spent: self.spent,
            locked: self.phase != Phase::Ready,
            started: self.started,
            jade: matches!(self.page, Page::Pause | Page::Guide)
                && self.run.theme == Theme::Theatre
                && self.rooms[self.level as usize]
                    .parts()
                    .iter()
                    .any(|p| p.kind == Kind::Boss && p.hp > 0 && p.shield),
        }
    }

    pub(crate) fn resize(&mut self, size: (u16, u16)) -> ChangeSet {
        if size == self.viewport || size.0 == 0 || size.1 == 0 {
            return ChangeSet::NONE;
        }
        self.cancel();
        let old_width = self.half;
        let old_height = self.height;
        self.viewport = size;
        if self
            .shot
            .leaving
            .is_some_and(|(room, i)| i >= self.rooms[room].fixed_parts().len())
        {
            self.shot.leaving = None;
        }
        self.reflow();
        let home = offset(self.level as usize).y;
        let ceiling = offset(self.run.floors() as usize - 1).y;
        let y = ceiling + f(BASE);
        self.shot.pos.x = f(128) + (self.shot.pos.x - f(128)) * self.half / old_width;
        if self.phase == Phase::Flying {
            if self.shot.pos.y < y {
                self.shot.pos.y = y + (self.shot.pos.y - y) * self.height / old_height;
                let loft = self.height - f(256);
                self.shot.vel.y =
                    self.shot.vel.y * ((f(RISE) + loft) / (old_height - f(256 - RISE))).sqrt();
            }
            if let Some(ride) = &mut self.shot.ride {
                let (floor, index) = self.shot.leaving.expect("riding a fixture");
                let room = &self.rooms[floor];
                let p = room.parts()[index];
                let sign = if (p.kind == Kind::Chute) == (p.dy > 0) {
                    1
                } else {
                    -1
                };
                let origin = offset(floor) + room.center(p, self.tick);
                let end = if p.kind == Kind::Bend {
                    bend_at(origin, p.side(), Fixed::ONE)
                } else {
                    origin + p.axis() * f(sign)
                };
                // Keep the passenger attached to the same point on the
                // slide, even when its entire floor moves on rotation.
                ride.start += end - ride.end;
                ride.end = end;
                self.shot.pos = ride.position();
            }
            let spare = self.height - f(256);
            self.camera = (self.shot.pos.y - f(68) + spare).clamp(ceiling, home);
        }
        if let Phase::Return { ref mut start, .. } = self.phase {
            *start = f(128) + (*start - f(128)) * self.half / old_width;
            self.shot.pos.y = home + track(self.shot.pos.x, self.half);
        }
        self.trail.fill(self.shot.pos);
        self.effects.fill(None);
        ChangeSet::LAYOUT | ChangeSet::VISUAL
    }

    pub(crate) fn act(&mut self, command: Command) -> ChangeSet {
        self.choose(command);
        ChangeSet::VISUAL | ChangeSet::LAYOUT | ChangeSet::MODEL
    }

    pub(crate) fn steer(&mut self, sign: i8, down: bool) -> ChangeSet {
        if !down && sign != self.steering {
            return ChangeSet::NONE;
        }
        self.steering = if down && self.page == Page::Play {
            sign
        } else {
            0
        };
        self.held = 0;
        if self.steering != 0 {
            self.angle = (self.angle + f(sign.into())).clamp(-f(80), f(80));
        }
        ChangeSet::VISUAL
    }

    pub(crate) fn aim(&mut self, point: Vec2) -> ChangeSet {
        if self.page != Page::Play || self.hidden {
            return ChangeSet::NONE;
        }
        let dx = (point.x - Fixed::HALF) * self.half * 2;
        let dy = (Fixed::ONE - point.y) * self.height - f(256 - BASE);
        if dx.abs() + dy.abs() > f(3) {
            self.angle = (Fixed::atan2(dx, dy.max(f(4))) * 180 / Fixed::PI).clamp(-f(80), f(80));
        }
        self.aiming = true;
        ChangeSet::VISUAL
    }

    pub(crate) fn release(&mut self, cancelled: bool) -> ChangeSet {
        if !self.aiming {
            return ChangeSet::NONE;
        }
        self.aiming = false;
        if !cancelled {
            self.fire();
        }
        ChangeSet::VISUAL
    }

    pub(crate) fn blur(&mut self) -> ChangeSet {
        self.cancel();
        if self.started && self.page == Page::Play {
            self.open(Page::Pause);
        }
        ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    pub(crate) fn visibility(&mut self, visible: bool) -> ChangeSet {
        self.hidden = !visible;
        self.resumed = visible;
        if !visible {
            return self.blur();
        }
        ChangeSet::VISUAL
    }

    #[effects]
    pub(crate) fn drain(&mut self) -> [Option<Cue>; 4] {
        core::mem::take(&mut self.sounds)
    }

    pub(crate) fn advance_ms(&mut self, ms: u16, reduced: bool) -> ChangeSet {
        if self.hidden || core::mem::take(&mut self.resumed) || self.page != Page::Play {
            return ChangeSet::NONE;
        }
        let steps = self.clock.steps(ms, true);
        let old = self.ambient();
        let policy_changed = self.reduced != reduced;
        self.reduced = reduced;
        let still = self.phase == Phase::Ready
            && self.steering == 0
            && self.effects.iter().all(Option::is_none);
        if still {
            self.tick = self.tick.wrapping_add(u32::from(steps));
            if !policy_changed && !self.live_board() && old == self.ambient() {
                return ChangeSet::NONE;
            }
        } else {
            for _ in 0..steps {
                self.advance();
                if self.page != Page::Play {
                    return ChangeSet::LAYOUT | ChangeSet::VISUAL;
                }
            }
        }
        ChangeSet::VISUAL
    }
}
#[cfg(test)]
#[path = "../../../../tests/unit/gallery/play/marble_workshop/mod.rs"]
mod tests;
