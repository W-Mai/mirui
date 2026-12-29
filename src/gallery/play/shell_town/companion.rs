//! Fishing companions stay in the log. Choose one before each tide. A
//! change from a paused voyage takes effect on the next departure.
use super::{Cue, Ledger, Page, Town, fishing::SPECIES};

pub(crate) const TRAIN_COST: u16 = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Companion {
    Clown,
    Flying,
    Puffer,
    Lion,
    Seahorse,
    Angler,
    Butterfly,
    Jelly,
    Ray,
}

impl Companion {
    // Same order as the three rows in the catch log and the sprite atlas.
    pub(crate) const ALL: [Self; SPECIES] = [
        Self::Clown,
        Self::Flying,
        Self::Puffer,
        Self::Lion,
        Self::Seahorse,
        Self::Angler,
        Self::Butterfly,
        Self::Jelly,
        Self::Ray,
    ];

    pub(crate) fn bit(self) -> u16 {
        1 << self as u8
    }
}

impl Ledger {
    pub(crate) fn companion(self, i: u8) -> Option<Companion> {
        let fish = *Companion::ALL.get(usize::from(i))?;
        (self.fish[i as usize] > 0).then_some(fish)
    }

    pub(crate) fn trainee(self) -> Option<Companion> {
        self.buddy.filter(|fish| self.trained & fish.bit() == 0)
    }
}

impl Town {
    pub(super) fn choose_companion(&mut self) {
        if let Some(mate) = self.ledger.companion(self.selection) {
            self.ledger.buddy = (self.ledger.buddy != Some(mate)).then_some(mate);
            self.sound(Cue::Rig);
            self.save_visit();
        } else {
            self.sound(Cue::Knock);
        }
    }

    pub(super) fn train(&mut self) {
        if self.page == Page::Landfall
            && self.trip.leg == 2
            && let Some(fish) = self.ledger.trainee()
            && self.trip.catch.saturating_add(self.home.timber) >= TRAIN_COST
        {
            self.home.spend(TRAIN_COST, &mut self.trip.catch);
            self.ledger.trained |= fish.bit();
            self.sound(Cue::Star);
            self.mark();
        }
    }

    pub(super) fn skill(&self, fish: Companion) -> u8 {
        if self.sea.buddy == Some(fish) {
            1 + u8::from(self.ledger.trained & fish.bit() != 0)
        } else {
            0
        }
    }

    pub(crate) fn can_dive(&self, at: super::Vec2) -> bool {
        self.sea.depth(at) >= 5 && (!self.roaming() || self.sea.obstruction(at, 7).is_none())
    }

    pub(crate) fn sailing_with(&self) -> Option<Companion> {
        if self.awake {
            self.sea.buddy
        } else {
            self.ledger.buddy
        }
    }
}
