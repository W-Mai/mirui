use super::progress::next_seed;
use super::sea::{PERIOD, Prize, Weather};
use super::{Arena, Command, Cue, GEAR, Notice, Page, Port, Route, Sea, Town, Trip};

impl Town {
    pub(crate) fn can_call_tide(&self) -> bool {
        self.page == Page::Sea
            && !self.sea.high
            && self.home.built != 0
            && (self.sea.caught >= 3 || self.sea.elapsed >= 500)
    }

    pub(super) fn choose(&mut self, action: Command) {
        use Command::*;
        if self.page.at_pier() {
            self.pier_command(action);
            return;
        }
        self.focus = None;
        match (self.page, action) {
            (Page::Pause | Page::Haven, Pier) => self.visit(),
            (Page::Sea, Order) if !self.awake => self.cycle_order(),
            (Page::Sea, Pier) if !self.awake => self.visit(),
            (Page::Sea, Back | Confirm) => self.show(Page::Pause),
            (Page::Sea, Tide) if self.can_call_tide() => self.rise(),
            (Page::Sea, Forge) if self.home.built == 0 && !self.sea.high => self.workshop(false),
            (Page::Sea, Forge) if self.notice == Notice::None => self.inform(Notice::Refit, 70),
            (Page::Pause, Confirm | Back) => self.show(Page::Sea),
            (Page::Pause, Other) => self.show(Page::Retreat),
            (Page::Pause, Sound) => {
                self.home.quiet = !self.home.quiet;
                self.update_settings();
                self.sound(Cue::Pick);
            }
            (Page::Pause, Aid) => {
                self.home.assist = !self.home.assist;
                self.update_settings();
            }
            (Page::Haven | Page::Pause | Page::Sea, Book)
                if self.page != Page::Sea || !self.awake =>
            {
                self.guide_from = self.page;
                self.from_port = self.page == Page::Haven;
                self.show(Page::Guide);
            }
            (Page::Guide, Next | Confirm) if self.selection + 1 < super::GUIDE_PAGES => {
                self.card_ms = 0;
                self.selection += 1
            }
            (Page::Guide, Next | Back | Confirm) => self.show(self.guide_from),
            (Page::Retreat, Back) => self.show(Page::Pause),
            (Page::Retreat, Confirm) => self.dock(false),
            (Page::Wreck, Back | Confirm) => self.show(Page::Haven),
            (Page::Landfall, Back | Other) => self.dock(true),
            (Page::Landfall, Confirm) => self.deeper(),
            (Page::Landfall, Train) => self.train(),
            (Page::Landfall, Rest) => {
                if self.home.rest(&mut self.trip) {
                    self.sound(Cue::Pick);
                    self.mark();
                }
            }
            (Page::Found, Select(i)) if i < 3 => self.selection = i,
            (Page::Found, Confirm) => {
                let site = Port::ALL[self.selection as usize];
                self.home.found(site);
                self.sound(Cue::Star);
                self.show(Page::Landfall);
                self.mark();
            }
            // A second tap on the receipt must not start the next trip.
            (Page::Haven, Claim) if self.notice == Notice::Cargo => {}
            (Page::Haven, Claim) => {
                let claimed = self.home.collect();
                if claimed != 0 {
                    self.inform(Notice::Cargo, super::HZ);
                    self.amount = claimed;
                    self.sound(Cue::Pick);
                    self.mark();
                } else {
                    self.trip = Trip::sail(&self.home, Route::Shoal);
                    self.depart();
                }
            }
            (Page::Haven, Fleet) if self.home.towns() > 0 => {
                self.show(Page::Fleet);
                self.selection = self.home.partner as u8;
            }
            (Page::Fleet, Select(i)) if i < 3 => self.selection = i,
            (Page::Fleet, Upgrade) => {
                if self.home.improve(Port::ALL[self.selection as usize]) {
                    self.changed = 12;
                    self.sound(Cue::Star);
                    self.mark();
                }
            }
            (Page::Fleet, Confirm) if self.home.ports[self.selection as usize] > 0 => {
                self.home.partner = Port::ALL[self.selection as usize];
                if self.home.towns() >= 3 {
                    self.home.berth = self.home.partner;
                }
                self.sound(Cue::Rig);
                self.show(Page::Haven);
                self.mark();
            }
            (Page::Haven, Forge) => self.workshop(true),
            (Page::Haven, Confirm) => self.show(Page::Chart),
            (Page::Chart, Atlas) => self.atlas(),
            (Page::Atlas, Back) => self.leave_atlas(),
            (Page::Atlas, Select(i)) if i < 8 => self.selection = i,
            (Page::Atlas, Confirm) => {
                let route = Route::ALL[self.selection as usize];
                if self.ledger.surveyed(route) || Route::chart(&self.home).contains(&route) {
                    self.trip = Trip::sail(&self.home, route);
                    self.depart();
                } else {
                    self.sound(Cue::Knock);
                }
            }
            (Page::Chart, Select(i)) if i < 3 => self.selection = i,
            (Page::Chart, Confirm) => {
                let route = Route::chart(&self.home)[self.selection as usize];
                self.trip = Trip::sail(&self.home, route);
                self.depart();
            }
            (Page::Chart | Page::Fleet, Back) => self.show(Page::Haven),
            (Page::Forge, Back) => self.close_menu(),
            (Page::Forge, Next) if self.from_port => {
                self.selection = if self.selection < 3 { 3 } else { 0 }
            }
            (Page::Forge, Select(i)) if i < 3 || (i < 5 && self.from_port) => self.selection = i,
            (Page::Forge, Confirm) => {
                let gear = GEAR[self.selection as usize];
                if self.home.rig(gear, &mut self.trip.catch) {
                    self.sound(Cue::Rig);
                    if self.from_port {
                        self.changed = 12;
                        self.mark();
                    } else {
                        self.show(Page::Sea);
                        self.sea.lay_reef(&self.trip, &self.home);
                        self.inform(Notice::Equip, 115);
                        self.mark();
                    }
                }
            }
            _ => return,
        }
        if matches!(action, Select(_) | Next) {
            self.changed = 10;
            self.sound(Cue::Pick);
        }
    }

    fn update_settings(&mut self) {
        #[cfg(any(feature = "persistence", test))]
        {
            self.checkpoint.home.assist = self.home.assist;
            self.checkpoint.home.quiet = self.home.quiet;
            #[cfg(feature = "persistence")]
            {
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }

    pub(super) fn workshop(&mut self, from_port: bool) {
        self.from_port = from_port;
        self.show(Page::Forge);
    }

    fn close_menu(&mut self) {
        self.show(if self.from_port {
            Page::Haven
        } else {
            Page::Sea
        });
    }

    fn depart(&mut self) {
        self.offer_order();
        self.sea = Arena::new(Sea::new(self.viewport), &self.home, &self.trip);
        self.show(Page::Sea);
        self.awake = false;
        self.from_port = false;
        self.inform(Notice::Steering, 0);
        self.sound(Cue::Sail);
        self.mark();
    }

    fn deeper(&mut self) {
        self.trip.seed = next_seed(self.trip.seed);
        if self.trip.leg == 2 {
            self.trip.route = self.trip.route.next(self.trip.seed);
            self.trip.hearts = self.home.max_hearts();
        }
        self.trip.leg = (self.trip.leg + 1) % 3;
        self.depart();
    }

    fn dock(&mut self, safe: bool) {
        self.order = Default::default();
        self.ledger.active = 0;
        self.wrecked = self.home.settle(&self.trip, safe);
        self.trip = Trip::sail(&self.home, Route::Shoal);
        self.show(if safe { Page::Haven } else { Page::Wreck });
        self.from_port = true;
        self.awake = false;
        if safe {
            self.sound(Cue::Sail)
        } else {
            self.sound(Cue::Splash)
        }
        self.mark();
    }

    fn finish_tide(&mut self) {
        self.land_order();
        self.ledger.active = 0;
        self.trip.cleared = self.trip.cleared.saturating_add(1);
        self.trip.catch = self.trip.catch.saturating_add(4 + self.sea.kills.min(12));
        self.home.record = self.home.record.max(self.trip.cleared);
        self.sound(Cue::Star);
        self.show(if self.trip.leg == 2 {
            Page::Found
        } else {
            Page::Landfall
        });
        self.mark();
    }

    fn rise(&mut self) {
        if self.ledger.loaded(super::Game::Market) {
            self.trip.catch = self.trip.catch.saturating_add(8);
            self.ledger.active &= !super::Game::Market.bit();
            self.sea.burst(super::Effect::Treasure, self.sea.player.pos);
        }
        self.sea.high = true;
        self.sea.elapsed = 0;
        self.sea.spawn = 0;
        self.sea.foes.fill(None);
        self.sea.shots.fill(None);
        self.sea.player.thrown = None;
        self.sea.player.ready = 0;
        self.sea.player.fire = false;
        self.sea.player.guard = 0;
        self.sea.player.distance = crate::types::Fixed::ZERO;
        self.sound(Cue::Wave);
        if self.trip.leg == 2 {
            self.sea.boss.locks = 3;
            self.sea.boss.volley = 115;
            self.sea.player.pos = self.sea.size.at(128, 194);
            self.sea.player.velocity = Default::default();
            self.sea.player.dash = 0;
            self.sea.player.skim = 0;
            self.sea.player.airtime = 0;
            self.sea.player.impact = 0;
            self.sea.sparks.fill(Default::default());
            self.sea.rocks.fill(None);
            self.sea.escorts.fill(None);
            self.sea.player.draft = super::DEEP as u8;
            self.sea.loot.fill(None);
            self.steering = Default::default();
            self.inform(Notice::Locks, 116);
        } else {
            if self.sea.weather == Weather::Moon {
                self.inform(Notice::Moonlit, 100);
            } else {
                self.inform(Notice::High, 85);
            }
            self.spawn_enemy();
        }
    }

    pub(super) fn advance_sea(&mut self) {
        self.sea.elapsed += 1;
        for spark in &mut self.sea.sparks {
            spark.ttl = spark.ttl.saturating_sub(1)
        }
        self.scuttle();
        self.sail_escorts();
        self.gather();
        if self.page != Page::Sea {
            return;
        }
        let now = self.sea.elapsed;
        if self.sea.high {
            if self.trip.leg == 2 {
                self.octopus();
            } else if self.sea.weather == Weather::Moon && now % 450 == 65 {
                self.sea.wash_up(Prize::Pearl);
            }
            self.skirmish();
        } else {
            if now % 140 == 0 {
                self.sea.wash_up(Prize::Logs);
                if now % 420 == 0 {
                    self.sea.wash_up(Prize::Chest)
                }
            }
            if now == 355 || (self.trip.route == Route::Mangrove && now == 815) {
                self.sea.wash_up(Prize::Sailor);
            }
            if now == 550 && self.trip.hearts < self.home.max_hearts() {
                self.sea.wash_up(Prize::Heart);
            }
            if self.home.built != 0 && now >= 330 {
                self.skirmish();
            }
        }
        if self.trip.hearts == 0 {
            self.dock(false);
        } else if self.sea.high && self.trip.leg == 2 && self.sea.boss.locks == 0 {
            if self.sea.boss.hurt == 0 {
                self.finish_tide();
            }
        } else if now >= PERIOD {
            if !self.sea.high {
                self.rise();
            } else if self.trip.leg == 2 {
                self.dock(false);
            } else {
                self.finish_tide();
            }
        }
    }
}
