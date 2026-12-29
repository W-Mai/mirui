//! Shell Town. An expedition is made of short low and high tides. The port
//! ledger survives a wreck and the next coast is drawn only on departure.
mod attacks;
mod beacon;
mod fishing;
mod market;
mod orders;
mod pier;
mod pursuit;
mod skills;
pub(crate) use orders::{FREIGHT, Job, Order};
mod coast;
mod combat;
mod companion;
pub(crate) use companion::{Companion, TRAIN_COST};
mod control;
mod depth;
mod escort;
mod motion;
mod obstacles;
mod outfitter;
mod progress;
mod rig;
pub(crate) use outfitter::{Bounty, Outfit, Tip};
pub(crate) use rig::{
    CHASE_REWARD, Fitting, Pair, Rig, SAIL_PRICE, TOOLS, TRIGGERS, Tool, Trigger,
};
#[cfg(any(test, feature = "persistence"))]
mod save;
mod sea;
mod voyage;

use super::change::ChangeSet;
use super::clock::BoundedClock;
use super::plane::Vec2;
use crate::prelude::model;
use crate::types::Fixed;
pub(crate) use beacon::Beacon;
pub(crate) use coast::{Coast, REACH, ReefKind, TILE};
use control::Steering;
pub(crate) use depth::{DEEP, RIPPLE, RISE, SWELL};
pub(crate) use fishing::{Cast, Fishing};
pub(crate) use market::{Market, PEARL, Phase};
pub(crate) use pier::{Board, Game, Ledger, Meter, Pier, Receipt};
pub(crate) use progress::{Build, GEAR, Gear, Home, Hull, Port, REST_COST, Trip};
#[cfg(feature = "persistence")]
pub(crate) use save::{Checkpoint, SAVE_LEN};
pub(crate) use sea::*;

pub(crate) const GUIDE_PAGES: u8 = 10;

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
    Atlas,
    Found,
    Fleet,
    Pier,
    Pastime,
    Album,
    Prize,
    Refit,
    Hold,
    Loadout,
    Passage,
    Sails,
    Patterns,
}

impl Page {
    pub(crate) fn postcard(self) -> bool {
        matches!(
            self,
            Self::Guide | Self::Retreat | Self::Landfall | Self::Wreck | Self::Prize
        )
    }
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
    Motion,
    Book,
    Fleet,
    Forge,
    Tide,
    Pier,
    Journal,
    Partner,
    Train,
    Order,
    Atlas,
    Hint,
    Side,
    Keep,
    More,
    Skip,
    Loadout,
    SwapTools,
    Sails,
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
    Slide,
    Turn,
    Pop,
    Chain,
    Bite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hud {
    pub(crate) timber: u16,
    pub(crate) seconds: u16,
    pub(crate) hearts: u8,
    pub(crate) maximum: u8,
    pub(crate) bundles: u8,
    pub(crate) bounty: Bounty,
    pub(crate) high: bool,
    pub(crate) notice: Notice,
    pub(crate) amount: u16,
    pub(crate) wave: u8,
    pub(crate) skip: bool,
    pub(crate) ripple: bool,
    pub(crate) locks: u8,
    pub(crate) docked: bool,
    pub(crate) order: Order,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Menu {
    pub(crate) page: Page,
    pub(crate) collected: u16,
    pub(crate) sailing_with: Option<Companion>,
    pub(crate) docked: bool,
    pub(crate) selection: u8,
    pub(crate) home: Home,
    pub(crate) trip: Trip,
    pub(crate) landed: u16,
    pub(crate) from_port: bool,
    pub(crate) ledger: Ledger,
    pub(crate) receipt: Receipt,
    pub(crate) order: Order,
    pub(crate) game: Game,
    pub(crate) spot: u8,
    pub(crate) outfit: Outfit,
    pub(crate) can_fight: bool,
    pub(crate) timed_out: bool,
    pub(crate) high: bool,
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
    pub(crate) outfit: Outfit,
    pub(crate) pier: Pier,
    pub(crate) order: Order,
    pub(crate) ledger: Ledger,
    time: u32,
    card_ms: u16,
    pub(crate) changed: u8,
    guide_from: Page,
    pub(crate) awake: bool,
    pub(crate) wrecked: u16,
    pub(crate) from_port: bool,
    pub(crate) notice: Notice,
    amount: u16,
    notice_ticks: u16,
    ready_step: u16,
    clock: BoundedClock,
    pier_clock: BoundedClock,
    hidden: bool,
    resuming: bool,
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
            outfit: Outfit::new(trip.seed, Rig::default()),
            sea: Arena::new(Sea::new(viewport), &home, &trip),
            time: 0,
            card_ms: 0,
            pier: Pier::default(),
            order: Order::default(),
            ledger: Ledger::default(),
            changed: 0,
            guide_from: Page::Sea,
            awake: false,
            wrecked: 0,
            from_port: false,
            notice: Notice::Steering,
            amount: 0,
            notice_ticks: 0,
            ready_step: 0,
            clock: BoundedClock::new(HZ, 160, 8),
            pier_clock: BoundedClock::new(HZ, 160, 8),
            hidden: false,
            resuming: false,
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
    pub(crate) fn postcard_time(&self) -> u32 {
        let t = u32::from(self.card_ms);
        if self.home.reduce_motion {
            // The two stills show the source and the point of impact.
            return if t % 2_400 < 1_200 { 0 } else { 52 };
        }
        if matches!(
            self.page,
            Page::Guide | Page::Refit | Page::Loadout | Page::Patterns
        ) || t < 880
        {
            t / 40 * 2
        } else {
            t / 100 * 5
        }
    }

    pub(crate) fn frame_time(&self) -> u32 {
        if self.page.at_pier() {
            return self.pier.frame_time();
        }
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
        self.card_ms = 0;
        self.focus = None;
        self.changed = 12;
        self.steering = Steering::default();
        self.sea.player.distance = Fixed::ZERO;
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
        let ready = self.can_call_tide();
        let since_ready = self.sea.elapsed.saturating_sub(self.ready_step);
        Hud {
            timber: if !matches!(
                self.page,
                Page::Sea | Page::Refit | Page::Hold | Page::Loadout | Page::Passage
            ) || self.home.built == 0
            {
                self.home.timber.saturating_add(self.trip.catch)
            } else {
                self.trip.catch
            },
            bundles: self.outfit.offers.bundles,
            bounty: if ready && self.sea.elapsed <= 750 {
                Bounty::Open
            } else {
                self.outfit.bounty
            },
            seconds: self.sea.seconds(),
            hearts: self.trip.hearts,
            maximum: self.home.max_hearts(),
            high: self.sea.high,
            notice: self.notice,
            amount: self.amount,
            wave: self.trip.round(),
            skip: ready,
            // Observe both edges even if the seconds label stays the same.
            ripple: ready && !self.home.reduce_motion && matches!(since_ready, 0..=19 | 42..=61),
            locks: self.sea.boss.locks,
            docked: !self.awake,
            order: self.order,
        }
    }

    #[observe]
    pub(crate) fn menu(&self) -> Menu {
        Menu {
            page: self.page,
            collected: if self.page == Page::Haven && self.notice == Notice::Cargo {
                self.amount
            } else {
                0
            },
            sailing_with: self.sailing_with(),
            docked: self.page == Page::Sea && !self.awake,
            selection: self.selection,
            home: self.home,
            trip: self.trip,
            landed: self.wrecked,
            from_port: self.from_port,
            ledger: self.ledger,
            receipt: self.pier.receipt,
            order: self.order,
            game: self.pier.chosen,
            spot: self.pier.spot,
            outfit: self.outfit,
            can_fight: self.tide_ready(),
            timed_out: !self.sea.high && self.sea.elapsed >= PERIOD,
            high: self.sea.high,
        }
    }

    #[observe]
    pub(crate) fn meter(&self) -> Meter {
        self.pier.meter()
    }

    pub(crate) fn reel(&mut self, held: bool) -> ChangeSet {
        if self.page != Page::Pastime {
            return ChangeSet::NONE;
        }
        let Board::Rod(fish) = &mut self.pier.board else {
            return ChangeSet::NONE;
        };
        if let Some(cue) = fish.press(held) {
            self.sound(cue);
        }
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn point_at(&mut self, slot: u8) -> ChangeSet {
        if !matches!(self.page, Page::Album | Page::Pastime) {
            return ChangeSet::NONE;
        }
        self.pier.keys = false;
        self.pier_command(Command::Select(slot));
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn swap(&mut self, a: u8, b: u8) -> ChangeSet {
        if self.page != Page::Pastime || self.pier.grabbed {
            return ChangeSet::NONE;
        }
        if let Board::Shells(tray) = &mut self.pier.board
            && tray.phase == Phase::Waiting
            && a < 25
            && b < 25
            && market::adjacent(a, b)
        {
            self.pier.grabbed = true;
            tray.picked = Some(a);
            self.pier.keys = false;
            self.pier_command(Command::Select(b));
            return ChangeSet::VISUAL;
        }
        ChangeSet::NONE
    }

    pub(crate) fn blur(&mut self) -> ChangeSet {
        // A window can lose the release event. Clear both the direction
        // latch and the fishing spool without staging a defensive block.
        self.steering = Steering::default();
        self.sea.player.distance = Fixed::ZERO;
        self.pier.cancel();
        ChangeSet::VISUAL
    }

    pub(crate) fn visibility(&mut self, visible: bool) -> ChangeSet {
        if visible {
            self.resuming |= self.hidden;
            self.hidden = false;
            ChangeSet::VISUAL
        } else {
            self.hidden = true;
            self.blur()
        }
    }

    pub(crate) fn end_drag(&mut self) -> ChangeSet {
        self.pier.cancel();
        ChangeSet::VISUAL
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
        self.blur();
        self.viewport = size;
        let new_size = Sea::new(size);
        // Before departure the two starter bundles must stay in the same
        // positions as a fresh launch at this size, even behind a menu.
        if !self.awake {
            self.sea = Arena::new(new_size, &self.home, &self.trip);
        } else {
            self.sea.reflow(new_size, self.roaming());
        }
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
        // Ignore the first wall-clock delta after restoring a hidden app.
        if self.hidden || core::mem::take(&mut self.resuming) || self.page == Page::Pause {
            return ChangeSet::NONE;
        }
        // The little stage has its own clock. Reading a lesson cannot even
        // consume a fractional tick from a paused block or boss wind-up.
        if self.page.postcard() || self.page.outfitting() {
            let old = self.postcard_time();
            let next = u32::from(self.card_ms) + u32::from(dt);
            self.card_ms = if matches!(
                self.page,
                Page::Guide | Page::Refit | Page::Patterns | Page::Loadout
            ) {
                (next % 9_600) as u16
            } else {
                next.min(4_000) as u16
            };
            return if self.postcard_time() != old {
                ChangeSet::VISUAL
            } else {
                ChangeSet::NONE
            };
        }
        let steps = if self.page.at_pier() {
            self.pier_clock.steps(dt, true)
        } else {
            self.clock.steps(dt, true)
        };
        if steps == 0 {
            return ChangeSet::NONE;
        }
        let before = self.page;
        let animating = self.changed > 0;
        let old_notice = self.notice;
        let previous_frame = self.frame_time();
        if self.page.at_pier() {
            let moving = self.pier.moving();
            for _ in 0..steps {
                self.changed = self.changed.saturating_sub(1);
                self.step_pier();
                if self.page != before {
                    return ChangeSet::LAYOUT | ChangeSet::VISUAL | ChangeSet::PERSISTENCE;
                }
            }
            return if moving || animating || previous_frame != self.frame_time() {
                ChangeSet::VISUAL
            } else {
                ChangeSet::NONE
            };
        }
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
                if self.page != before {
                    break;
                }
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
