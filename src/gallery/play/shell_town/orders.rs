//! A ship can carry one order per tide. Progress travels with the
//! expedition, and a seal is only issued at landfall.
use super::{Cue, Ledger, Page, Route, Town};

pub(crate) const FREIGHT: u16 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Job {
    Timber,
    Escort,
    Guard,
    Rescue,
}

impl Job {
    pub(crate) const ALL: [Self; 4] = [Self::Timber, Self::Escort, Self::Guard, Self::Rescue];

    pub(crate) fn quota(self) -> u8 {
        match self {
            Self::Timber => 8,
            Self::Escort => 3,
            Self::Guard => 2,
            Self::Rescue => 1,
        }
    }

    pub(crate) fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub(crate) job: Option<Job>,
    pub(crate) progress: u8,
}

impl Order {
    pub(crate) fn complete(self) -> bool {
        self.job.is_some_and(|j| self.progress == j.quota())
    }

    pub(super) fn add(&mut self, job: Job, units: u8) -> bool {
        if self.job != Some(job) || self.complete() {
            return false;
        }
        self.progress = self.progress.saturating_add(units).min(job.quota());
        self.complete()
    }
}

impl Ledger {
    pub(crate) fn sealed(self, route: Route) -> u8 {
        ((self.stamps >> (route as u32 * 4)) & 15) as u8
    }

    pub(crate) fn surveyed(self, route: Route) -> bool {
        self.sealed(route) == 15
    }

    pub(crate) fn missing(self, route: Route) -> Option<Job> {
        Job::ALL
            .into_iter()
            .find(|j| self.sealed(route) & j.bit() == 0)
    }
}

impl Town {
    pub(super) fn offer_order(&mut self) {
        self.order = Order::default();
        // The first trip teaches steering, the forge and blocking first.
        if self.home.built == 0 || (self.home.voyages == 0 && self.home.record == 0) {
            return;
        }
        let first = (self.trip.seed >> 12) as usize % 4;
        let done = self.ledger.sealed(self.trip.route);
        for k in 0..4 {
            let job = Job::ALL[(first + k) % 4];
            if done == 15 || done & job.bit() == 0 {
                self.order.job = Some(job);
                break;
            }
        }
    }

    pub(super) fn cycle_order(&mut self) {
        if let Some(job) = self.order.job {
            self.order.job = Some(Job::ALL[(job as usize + 1) % 4]);
            self.sound(Cue::Slide);
        }
    }

    pub(super) fn fulfil(&mut self, job: Job, units: u8) {
        if self.order.add(job, units) {
            self.sound(Cue::Star);
        }
    }

    pub(super) fn land_order(&mut self) {
        if let Some(job) = self.order.job
            && self.order.complete()
        {
            self.trip.catch = self.trip.catch.saturating_add(FREIGHT);
            self.ledger.stamps |= u32::from(job.bit()) << (self.trip.route as u32 * 4);
        }
    }

    pub(super) fn atlas(&mut self) {
        let current = Route::chart(&self.home)[self.selection as usize];
        self.show(Page::Atlas);
        self.selection = current as u8;
    }

    pub(super) fn leave_atlas(&mut self) {
        let route = self.selection;
        self.show(Page::Chart);
        self.selection = Route::chart(&self.home)
            .iter()
            .position(|r| *r as u8 == route)
            .unwrap_or(0) as u8;
    }
}
