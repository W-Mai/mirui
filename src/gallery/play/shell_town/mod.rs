//! Shell Town. An expedition is made of short low and high tides. The port
//! ledger survives a wreck and the next coast is drawn only on departure.
mod coast;
mod combat;
mod control;
mod depth;
mod escort;
mod motion;
mod obstacles;
mod progress;
#[cfg(any(test, feature = "persistence"))]
mod save;
mod sea;
mod voyage;

use super::change::ChangeSet;
use super::clock::BoundedClock;
use super::plane::Vec2;
use crate::prelude::model;
use crate::types::Fixed;
pub(crate) use coast::{Coast, REACH, ReefKind, TILE};
use control::Steering;
pub(crate) use depth::{DEEP, RIPPLE, RISE, SWELL};
pub(crate) use progress::{Build, GEAR, Gear, Home, Hull, Port, REST_COST, Trip};
#[cfg(feature = "persistence")]
pub(crate) use save::{Checkpoint, SAVE_LEN};
pub(crate) use sea::*;

pub(crate) const GUIDE_PAGES: u8 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Page {
    Sea,
    Forge,
    Pause,
    Guide,
    Retreat,
    Landfall,
    Wreck,
    Haven,
    Chart,
    Found,
    Fleet,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Notice {
    #[default]
    None,
    Steering,
    Island,
    Shoal,
    Cracked,
    Equip,
    High,
    Parry,
    Swipe,
    Reflect,
    NewLamp,
    NewMallet,
    Pet,
    Rescue,
    Vitality,
    Split,
    Cargo,
    Refit,
    Heal,
    Squall,
    Locks,
    Last,
    Moonlit,
    Safe,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Command {
    #[default]
    Confirm,
    Back,
    Other,
    Next,
    Claim,
    Upgrade,
    Rest,
    Aid,
    Sound,
    Book,
    Fleet,
    Forge,
    Tide,
    Select(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Cue {
    Pick,
    Rig,
    Brace,
    Wave,
    Knock,
    Star,
    Splash,
    Sail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hud {
    pub(crate) timber: u16,
    pub(crate) seconds: u16,
    pub(crate) hearts: u8,
    pub(crate) maximum: u8,
    pub(crate) high: bool,
    pub(crate) notice: Notice,
    pub(crate) amount: u16,
    pub(crate) wave: u8,
    pub(crate) skip: bool,
    pub(crate) locks: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Menu {
    pub(crate) page: Page,
    pub(crate) selection: u8,
    pub(crate) home: Home,
    pub(crate) trip: Trip,
    pub(crate) landed: u16,
    pub(crate) from_port: bool,
}

#[model(
    change=ChangeSet,
    watch(visual=ChangeSet::VISUAL),
    persistence(key="shell_town/crossing")
)]
#[derive(Debug)]
pub(crate) struct Town {
    #[observe]
    pub(crate) viewport: (u16, u16),
    #[observe]
    pub(crate) page: Page,
    #[observe]
    pub(crate) selection: u8,
    #[observe]
    pub(crate) focus: Option<Command>,
    pub(crate) home: Home,
    pub(crate) trip: Trip,
    pub(crate) sea: Arena,
    time: u32,
    pub(crate) changed: u8,
    pub(crate) awake: bool,
    pub(crate) wrecked: u16,
    pub(crate) from_port: bool,
    pub(crate) notice: Notice,
    amount: u16,
    notice_ticks: u16,
    clock: BoundedClock,
    steering: Steering,
    sounds: [Option<Cue>; 4],
    #[cfg(feature = "persistence")]
    pub(crate) revision: u32,
    #[cfg(any(feature = "persistence", test))]
    checkpoint: save::Checkpoint,
}

impl Town {
    pub(crate) fn new(viewport: (u16, u16)) -> Self {
        let home = Home::default();
        let trip = Trip::sail(&home, Route::Shoal);
        Self {
            viewport,
            page: Page::Sea,
            selection: 0,
            focus: None,
            home,
            trip,
            sea: Arena::new(Sea::new(viewport), &home, &trip),
            time: 0,
            changed: 0,
            awake: false,
            wrecked: 0,
            from_port: false,
            notice: Notice::Steering,
            amount: 0,
            notice_ticks: 0,
            clock: BoundedClock::new(HZ, 160, 8),
            steering: Steering::default(),
            sounds: [None; 4],
            #[cfg(feature = "persistence")]
            revision: 0,
            #[cfg(any(feature = "persistence", test))]
            checkpoint: save::Checkpoint::new(home, trip),
        }
    }

    // The frame sampled for drawing also drives damage. A forced redraw
    // between two idle updates must reproduce exactly the visible pose.
    pub(crate) fn frame_time(&self) -> u32 {
        if self.page == Page::Sea && self.awake {
            self.time
        } else {
            self.time / 4 * 4
        }
    }

    fn inform(&mut self, notice: Notice, ticks: u16) {
        self.notice = notice;
        self.notice_ticks = ticks;
        self.amount = 0;
    }

    fn sound(&mut self, cue: Cue) {
        if self.home.quiet || self.sounds.contains(&Some(cue)) {
            return;
        }
        if let Some(slot) = self.sounds.iter_mut().find(|s| s.is_none()) {
            *slot = Some(cue);
        }
    }

    fn show(&mut self, page: Page) {
        self.selection = 0;
        self.page = page;
        self.focus = None;
        self.changed = 12;
        self.steering = Steering::default();
        if page == Page::Sea && !self.awake {
            self.inform(Notice::Steering, 0);
        } else {
            self.inform(Notice::None, 0);
        }
    }

    fn mark(&mut self) {
        #[cfg(any(feature = "persistence", test))]
        {
            self.checkpoint = save::Checkpoint::capture(self);
            #[cfg(feature = "persistence")]
            {
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }
}

#[model]
impl Town {
    #[observe]
    pub(crate) fn hud(&self) -> Hud {
        Hud {
            timber: self.home.timber.saturating_add(self.trip.catch),
            seconds: self.sea.seconds(),
            hearts: self.trip.hearts,
            maximum: self.home.max_hearts(),
            high: self.sea.high,
            notice: self.notice,
            amount: self.amount,
            wave: self.trip.round(),
            skip: self.can_call_tide(),
            locks: self.sea.boss.locks,
        }
    }

    #[observe]
    pub(crate) fn menu(&self) -> Menu {
        Menu {
            page: self.page,
            selection: self.selection,
            home: self.home,
            trip: self.trip,
            landed: self.wrecked,
            from_port: self.from_port,
        }
    }

    pub(crate) fn pad(&self) -> Option<(Vec2, Vec2)> {
        self.steering.pad.map(|a| (a, self.steering.direction))
    }

    pub(crate) fn sample<T>(&self, inspect: fn(&Self) -> T) -> T {
        inspect(self)
    }

    pub(crate) fn resize(&mut self, size: (u16, u16)) -> ChangeSet {
        if size == self.viewport || size.0 == 0 || size.1 == 0 {
            return ChangeSet::NONE;
        }
        self.viewport = size;
        let new_size = Sea::new(size);
        if !self.awake && self.page == Page::Sea {
            self.sea = Arena::new(new_size, &self.home, &self.trip);
        } else {
            self.sea.reflow(new_size, self.roaming());
        }
        self.steering = Steering::default();
        self.sea.player.distance = Fixed::ZERO;
        ChangeSet::LAYOUT | ChangeSet::VISUAL
    }

    pub(crate) fn act(&mut self, command: Command) -> ChangeSet {
        self.choose(command);
        ChangeSet::MODEL | ChangeSet::LAYOUT | ChangeSet::VISUAL
    }

    pub(crate) fn direction(&mut self, bit: u8, pressed: bool) -> ChangeSet {
        self.key(bit, pressed);
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn tap(&mut self, point: Vec2) -> ChangeSet {
        self.travel_to(point);
        ChangeSet::VISUAL
    }

    pub(crate) fn touch(&mut self, origin: Vec2, now: Vec2) -> ChangeSet {
        if self.page != Page::Sea {
            return ChangeSet::NONE;
        }
        self.steer(origin, now);
        ChangeSet::VISUAL
    }

    pub(crate) fn release(&mut self, cancel: bool) -> ChangeSet {
        if self.page != Page::Sea || self.steering.pad.is_none() {
            return ChangeSet::NONE;
        }
        self.lift(cancel);
        ChangeSet::VISUAL
    }

    #[effects]
    pub(crate) fn drain(&mut self) -> [Option<Cue>; 4] {
        core::mem::take(&mut self.sounds)
    }

    pub(crate) fn advance_ms(&mut self, dt: u16) -> ChangeSet {
        if matches!(
            self.page,
            Page::Pause | Page::Guide | Page::Retreat | Page::Landfall | Page::Wreck
        ) {
            return ChangeSet::NONE;
        }
        let steps = self.clock.steps(dt, true);
        if steps == 0 {
            return ChangeSet::NONE;
        }
        let before = self.page;
        let animating = self.changed > 0;
        let old_notice = self.notice;
        let previous_frame = self.frame_time();
        for _ in 0..steps {
            self.time = self.time.wrapping_add(1);
            self.changed = self.changed.saturating_sub(1);
            if self.notice_ticks > 0 {
                self.notice_ticks -= 1;
                if self.notice_ticks == 0 {
                    self.notice = Notice::None;
                }
            }
            if self.page == Page::Sea && self.awake {
                self.advance_sea();
            }
        }
        if before != self.page {
            ChangeSet::LAYOUT | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
        } else if animating || old_notice != self.notice || self.frame_time() != previous_frame {
            ChangeSet::VISUAL
        } else {
            ChangeSet::NONE
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/play/shell_town/mod.rs"]
mod tests;
