//! Inspecting a part, changing sides or looking through the sail album
//! never spends cargo. Only launching a fight or a new trip can do so.
use super::progress::next_seed;
use super::rig::Offers;
use super::{Command, Cue, PERIOD, Page, Pair, Rig, Route, SAIL_PRICE, Town, Trip};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Bounty {
    #[default]
    None,
    Open,
    Blocked,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Tip {
    #[default]
    None,
    More,
    Keep,
    Locked,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Outfit {
    pub(crate) rig: Rig,
    pub(crate) offers: Offers,
    pub(crate) active: [Pair; 2],
    pub(crate) tip: Tip,
    pub(crate) bounty: Bounty,
    pub(crate) reward: u8,
    pub(crate) new_sails: u8,
    pub(crate) group: u8,
    pub(crate) chosen: u8,
    pub(crate) chart_slot: u8,
    pub(crate) album_from: Page,
    first_slot: u8,
}

impl Outfit {
    pub(super) fn new(seed: u32, rig: Rig) -> Self {
        Self {
            rig,
            offers: Offers::draw(seed, &rig),
            active: rig.sides,
            tip: Tip::None,
            bounty: Bounty::None,
            reward: 0,
            new_sails: 0,
            group: 0,
            chosen: 0,
            chart_slot: 0,
            album_from: Page::Haven,
            first_slot: 0,
        }
    }
    pub(crate) fn preview(self, slot: u8) -> Pair {
        self.rig.sides[self.offers.right as usize].with(self.offers.item(slot))
    }
    pub(crate) fn pattern(self, slot: u8) -> u8 {
        self.group * 6 + slot
    }
    pub(crate) fn next_sea(mut trip: Trip) -> Trip {
        trip.seed = next_seed(trip.seed);
        trip.route = trip.route.next(trip.seed);
        trip.leg = 0;
        trip
    }
}

impl Page {
    pub(crate) fn outfitting(self) -> bool {
        matches!(
            self,
            Self::Refit | Self::Hold | Self::Loadout | Self::Passage | Self::Sails | Self::Patterns
        )
    }
}

impl Town {
    // The pickup, its value and its remaining display time belong to the
    // sea, including when we temporarily inspect a part from pause.
    pub(super) fn overlay(&mut self, page: Page) {
        let message = (self.notice, self.amount, self.notice_ticks);
        self.show(page);
        (self.notice, self.amount, self.notice_ticks) = message;
    }

    pub(super) fn open_offers(&mut self) {
        self.outfit.tip = Tip::None;
        self.outfit.offers.paused = self.page == Page::Pause;
        self.outfit.offers.more = false;
        self.outfit.offers.manual = false;
        self.outfit.offers.preview(self.outfit.rig.sides, 0);
        self.overlay(Page::Refit);
        self.sound(Cue::Slide);
    }

    fn select_part(&mut self, slot: u8) {
        self.selection = slot;
        self.outfit.offers.preview(self.outfit.rig.sides, slot);
        self.card_ms = 0;
    }

    fn battle(&mut self, equip: bool) {
        let offers = self.outfit.offers;
        if self.sea.high || self.home.built == 0 || self.selection >= 3 || !self.tide_ready() {
            return;
        }
        let mut sides = self.outfit.rig.sides;
        if equip {
            let price = offers.price();
            if price > offers.bundles || u16::from(price) > self.trip.catch {
                self.outfit.tip = Tip::Keep;
                self.sound(Cue::Knock);
                return;
            }
            let part = offers.item(self.selection);
            if sides.iter().any(|p| p.replaced(part) == Some(part)) {
                return;
            }
            sides[offers.right as usize] = self.outfit.preview(self.selection);
            if price > 0 {
                self.trip.catch -= u16::from(price);
                self.outfit.rig.sides = sides;
            }
            self.sound(Cue::Rig);
        }
        self.outfit.active = sides;
        self.outfit.offers.bundles = 0;
        if self.sea.elapsed <= 750 {
            self.outfit.bounty = Bounty::Open;
        }
        self.show(Page::Sea);
        self.rise(offers.bundles > 0);
    }

    fn refit(&mut self, action: Command) {
        use Command::*;
        let o = self.outfit.offers;
        self.outfit.tip = Tip::None;
        match action {
            Select(i) if i < 3 => self.select_part(i),
            More if !o.more && o.bundles >= 2 => {
                self.outfit.first_slot = self.selection;
                self.outfit.offers.more = true;
                self.select_part(0);
            }
            More if !o.more => self.outfit.tip = Tip::More,
            Side => {
                self.outfit.offers.right = !o.right;
                self.outfit.offers.manual = true;
                self.outfit.offers.keep = false;
                self.card_ms = 0;
            }
            Keep if !o.more && o.bundles > 0 => self.outfit.offers.keep = !o.keep,
            Keep if !o.more => self.outfit.tip = Tip::Keep,
            Back if o.more => {
                self.outfit.offers.more = false;
                self.select_part(self.outfit.first_slot);
            }
            Back if self.sea.elapsed >= PERIOD => {
                self.focus = Some(Skip);
                return;
            }
            Back => self.overlay(if o.paused { Page::Pause } else { Page::Sea }),
            Skip | Confirm => {
                self.battle(action == Confirm);
                return;
            }
            _ => return,
        }
        self.sound(if matches!(self.outfit.tip, Tip::Keep | Tip::More) {
            Cue::Knock
        } else {
            Cue::Pick
        });
    }

    pub(super) fn open_sails(&mut self) {
        self.outfit.album_from = self.page;
        self.outfit.chart_slot = self.selection;
        let id = if self.outfit.chosen != 0 {
            self.outfit.chosen
        } else {
            self.outfit.rig.displayed
        };
        self.show(Page::Sails);
        self.selection = id.saturating_sub(1) / 6;
        self.outfit.tip = Tip::None;
    }
    fn leave_album(&mut self) {
        self.show(self.outfit.album_from);
        self.selection = self.outfit.chart_slot;
    }

    pub(super) fn gear_command(&mut self, action: Command) {
        use Command::*;
        match (self.page, action) {
            (Page::Refit, _) => self.refit(action),
            (Page::Hold, Confirm | Back) => self.overlay(Page::Sea),
            (Page::Hold, Tide) if self.tide_ready() => self.open_offers(),
            (Page::Loadout, Confirm | Back) => self.show(Page::Landfall),
            (Page::Loadout, SwapTools) if self.outfit.rig.can_swap() => {
                self.outfit.rig.swap();
                self.outfit.active = self.outfit.rig.sides;
                self.sound(Cue::Slide);
                self.card_ms = 0;
                self.mark();
            }
            (Page::Passage, Back) => self.show(Page::Landfall),
            (Page::Passage, Select(i)) if i < 2 => self.selection = i,
            (Page::Passage, Confirm) => {
                self.outfit.rig.pursuit = self.selection == 1;
                self.deeper();
            }
            (Page::Passage, Other) => self.dock(true),
            (Page::Sails, Back) => self.leave_album(),
            (Page::Sails, Select(i)) if i < 6 => self.selection = i,
            (Page::Sails, Confirm) => {
                self.outfit.group = self.selection;
                self.show(Page::Patterns);
                let rig = self.outfit.rig;
                let current = if self.outfit.chosen != 0 {
                    self.outfit.chosen
                } else {
                    rig.displayed
                };
                self.selection = (0..6)
                    .find(|&i| self.outfit.pattern(i) + 1 == current)
                    .or_else(|| (0..6).find(|&i| rig.owns(self.outfit.pattern(i))))
                    .unwrap_or(0);
            }
            (Page::Patterns, Select(i)) if i < 6 => {
                self.outfit.tip = Tip::None;
                self.selection = i;
                self.card_ms = 0;
            }
            (Page::Patterns, Back) => {
                self.outfit.tip = Tip::None;
                self.show(Page::Sails);
                self.selection = self.outfit.group;
            }
            (Page::Patterns, Confirm) => {
                let id = self.outfit.pattern(self.selection);
                if !self.outfit.rig.owns(id) || self.home.timber < SAIL_PRICE {
                    self.outfit.tip = Tip::Locked;
                    self.sound(Cue::Knock);
                    return;
                }
                self.outfit.chosen = id + 1;
                self.leave_album();
                if self.page == Page::Haven {
                    self.show(Page::Chart);
                }
            }
            (Page::Sails | Page::Patterns, Other) => {
                self.outfit.chosen = 0;
                self.leave_album();
            }
            _ => return,
        }
        if matches!(action, Select(_)) {
            self.sound(Cue::Pick);
        }
    }

    pub(super) fn launch(&mut self, route: Route) {
        let id = self.outfit.chosen;
        if id != 0 {
            if !self.outfit.rig.owns(id - 1)
                || self.home.towns() == 0
                || self.home.timber < SAIL_PRICE
            {
                self.sound(Cue::Knock);
                return;
            }
            self.home.timber -= SAIL_PRICE;
            self.outfit.rig.booked = id;
        }
        self.trip = Trip::sail(&self.home, route);
        self.depart();
    }
}
