//! Resume on dry land, at the last completed tide, or at the launch point.
//! Mid-fight kills, loot and rescues are credited together on settlement.
use super::{Arena, GEAR, Home, Notice, Page, Port, Route, Sea, Town, Trip};
use crate::gallery::play::expeditions::{
    ExpeditionSaveError as Error, finish_packet, validate_packet,
};

use super::{Job, Ledger, Order, Outfit, Rig, TOOLS, TRIGGERS};

// The first 49 bytes hold the expedition. The pier record is persisted
// even when a side trip starts from a paused, unbanked crossing.
const CROSSING: usize = 49;
const PIER: usize = CROSSING + 31;
const PAYLOAD: usize = PIER + 12;
pub(crate) const SAVE_LEN: usize = PAYLOAD + 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Checkpoint {
    pub(crate) home: Home,
    trip: Trip,
    anchor: Page,
    pub(crate) ledger: Ledger,
    order: Order,
    pub(crate) rig: Rig,
}

impl Checkpoint {
    pub(super) fn new(home: Home, trip: Trip) -> Self {
        Self {
            home,
            trip,
            anchor: Page::Sea,
            ledger: Ledger::default(),
            order: Order::default(),
            rig: Rig::default(),
        }
    }

    pub(super) fn capture(model: &Town) -> Self {
        let anchor = match model.page {
            Page::Landfall | Page::Found | Page::Sea => model.page,
            Page::Loadout => Page::Landfall,
            _ => Page::Haven,
        };
        Self {
            home: model.home,
            trip: model.trip,
            anchor,
            ledger: model.ledger,
            order: model.order,
            rig: model.outfit.rig,
        }
    }

    pub(crate) fn decode(buf: &[u8]) -> Result<Self, Error> {
        let len = match buf.get(..4) {
            Some(b"SHT1") => CROSSING,
            Some(b"SHT2") => PIER,
            Some(b"SHT3") => PAYLOAD,
            Some(_) => return Err(Error::InvalidMagic),
            None => return Err(Error::InvalidLength),
        };
        validate_packet(buf, len)?;
        let previous = len == CROSSING;
        let word = |n: usize| u16::from_le_bytes([buf[n], buf[n + 1]]);
        let long = |n: usize| u32::from_le_bytes([buf[n], buf[n + 1], buf[n + 2], buf[n + 3]]);
        let port = |n: usize| {
            Port::ALL
                .get(buf[n] as usize)
                .copied()
                .ok_or(Error::InvalidState)
        };
        let mut home = Home {
            timber: word(4),
            plans: buf[6],
            built: buf[7],
            deck: [None; 3],
            ports: [word(11), word(13), word(15)],
            // Two setting bits followed by three two-bit harbour ranks.
            rank: core::array::from_fn(|i| buf[32] >> (2 + i * 2) & 3),
            partner: port(17)?,
            berth: port(18)?,
            salvage: word(19),
            voyages: long(21),
            record: long(25),
            rescues: word(29),
            befriended: buf[31],
            assist: buf[32] & 1 != 0,
            quiet: buf[32] & 2 != 0,
            reduce_motion: len == PAYLOAD && buf[91] & 2 != 0,
            seed: long(33),
        };
        if home.plans & 7 != 7
            || home.plans > 31
            || home.built & !home.plans != 0
            || home
                .rank
                .iter()
                .zip(home.ports)
                .any(|(&rank, count)| rank != 0 && count == 0)
            || (home.towns() > 0
                && (home.ports[home.berth as usize] == 0 || home.ports[home.partner as usize] == 0))
        {
            return Err(Error::InvalidState);
        }
        for (i, &code) in buf[8..11].iter().enumerate() {
            if code == 0 {
                continue;
            }
            let gear = *GEAR.get(code as usize - 1).ok_or(Error::InvalidState)?;
            if i >= home.slots()
                || (i > 0 && home.deck[i - 1].is_none())
                || home.has(gear)
                || home.built & gear.bit() == 0
            {
                return Err(Error::InvalidState);
            }
            home.deck[i] = Some(gear);
        }
        // The upper nibble is zero or one plus the fish index. The
        // original crossing format used the whole byte for the anchor.
        let place = if previous { buf[37] } else { buf[37] & 15 };
        let (anchor, leg) = match place {
            0..=2 => (Page::Sea, place),
            3..=5 => (Page::Landfall, place - 3),
            6 => (Page::Found, 2),
            7 => (Page::Haven, 0),
            _ => return Err(Error::InvalidState),
        };
        let route = *Route::ALL
            .get((buf[38] >> 4) as usize)
            .ok_or(Error::InvalidState)?;
        let hearts = buf[38] & 15;
        let trip = Trip {
            route,
            leg,
            hearts,
            catch: word(39),
            cleared: long(41),
            seed: long(45),
        };
        if hearts == 0
            || hearts > home.max_hearts()
            || trip.cleared > home.record
            || (anchor == Page::Haven && (trip.catch != 0 || trip.cleared != 0))
        {
            return Err(Error::InvalidState);
        }
        let mut ledger = Ledger::default();
        let mut order = Order::default();
        if !previous {
            ledger.wins = [word(49), word(51), word(53)];
            ledger.stars.copy_from_slice(&buf[55..58]);
            ledger.fish.copy_from_slice(&buf[58..67]);
            ledger.best = word(67);
            if let Some(i) = (buf[37] >> 4).checked_sub(1) {
                ledger.buddy = Some(ledger.companion(i).ok_or(Error::InvalidState)?);
            }
            // The supply bytes keep their low three bits. The remaining
            // bits hold the nine training marks in catch-log order.
            ledger.ready = buf[69] & 7;
            ledger.active = buf[70] & 7;
            ledger.trained = u16::from(buf[69] >> 3) | u16::from(buf[70] >> 3) << 5;
            ledger.seed = long(71);
            ledger.stamps = long(75);
            let job = buf[79] >> 4;
            order.progress = buf[79] & 15;
            if job != 0 {
                let item = *Job::ALL
                    .get(usize::from(job - 1))
                    .ok_or(Error::InvalidState)?;
                order.job = Some(item);
                if order.progress > item.quota()
                    || anchor == Page::Haven
                    || (anchor == Page::Sea && order.progress != 0)
                    || (order.complete() && ledger.sealed(route) & item.bit() == 0)
                {
                    return Err(Error::InvalidState);
                }
            } else if order.progress != 0 {
                return Err(Error::InvalidState);
            }
            if ledger.trained & !ledger.caught() != 0
                || (ledger.trained != 0 && home.towns() == 0)
                || (anchor != Page::Sea && ledger.active != 0)
                || ledger
                    .stars
                    .iter()
                    .zip(ledger.wins)
                    .any(|(&s, w)| s > 3 || (s == 0) != (w == 0))
                || ledger.caught().count_ones() > u32::from(ledger.wins[1])
                || ledger.fish.iter().any(|&cm| cm > 170)
                || (0..3)
                    .any(|i| (ledger.active | ledger.ready) & (1 << i) != 0 && ledger.wins[i] == 0)
            {
                return Err(Error::InvalidState);
            }
        }
        let mut rig = Rig::default();
        if len == PAYLOAD {
            for (side, pair) in rig.sides.iter_mut().zip(buf[80..84].chunks_exact(2)) {
                if let Some(i) = pair[0].checked_sub(1) {
                    side.trigger = Some(*TRIGGERS.get(i as usize).ok_or(Error::InvalidState)?);
                }
                if let Some(i) = pair[1].checked_sub(1) {
                    side.tool = Some(*TOOLS.get(i as usize).ok_or(Error::InvalidState)?);
                }
            }
            rig.flags.copy_from_slice(&buf[84..89]);
            rig.displayed = buf[89];
            rig.booked = buf[90];
            rig.pursuit = buf[91] & 1 != 0;
            let bare = anchor == Page::Haven || (anchor == Page::Sea && trip.cleared == 0);
            if (buf[80] != 0 && buf[80] == buf[82])
                || (buf[81] != 0 && buf[81] == buf[83])
                || (rig.filled() && (bare || home.built == 0))
                || buf[88] & 0xf0 != 0
                || (rig.count() != 0 && home.towns() == 0 && anchor != Page::Found)
                || (rig.displayed != 0 && !rig.owns(rig.displayed - 1))
                || (rig.booked != 0
                    && (!rig.owns(rig.booked - 1)
                        || home.towns() == 0
                        || trip.leg != 0
                        || trip.cleared != 0
                        || anchor != Page::Sea))
                || buf[91] & !3 != 0
                || (rig.pursuit
                    && (home.towns() == 0
                        || trip.cleared < 3
                        || anchor == Page::Haven
                        || (anchor != Page::Sea && trip.leg == 2)))
            {
                return Err(Error::InvalidState);
            }
        }
        Ok(Self {
            home,
            trip,
            anchor,
            ledger,
            order,
            rig,
        })
    }
}

impl Town {
    pub(crate) fn encode_into(&self, buf: &mut [u8]) -> Result<(), Error> {
        if buf.len() < SAVE_LEN {
            return Err(Error::BufferTooSmall);
        }
        let Checkpoint {
            home,
            trip,
            anchor,
            ledger,
            order,
            rig,
        } = self.checkpoint;
        buf[..4].copy_from_slice(b"SHT3");
        buf[4..6].copy_from_slice(&home.timber.to_le_bytes());
        buf[6] = home.plans;
        buf[7] = home.built;
        for (dst, gear) in buf[8..11].iter_mut().zip(home.deck) {
            *dst = gear.map_or(0, |g| g as u8 + 1);
        }
        for (dst, count) in buf[11..17].chunks_exact_mut(2).zip(home.ports) {
            dst.copy_from_slice(&count.to_le_bytes());
        }
        buf[17] = home.partner as u8;
        buf[18] = home.berth as u8;
        buf[19..21].copy_from_slice(&home.salvage.to_le_bytes());
        buf[21..25].copy_from_slice(&home.voyages.to_le_bytes());
        buf[25..29].copy_from_slice(&home.record.to_le_bytes());
        buf[29..31].copy_from_slice(&home.rescues.to_le_bytes());
        buf[31] = home.befriended;
        buf[32] = u8::from(home.assist) | u8::from(home.quiet) << 1;
        for (i, rank) in home.rank.into_iter().enumerate() {
            buf[32] |= rank << (2 + i * 2);
        }
        buf[33..37].copy_from_slice(&home.seed.to_le_bytes());
        buf[37] = match anchor {
            Page::Sea => trip.leg,
            Page::Landfall => trip.leg + 3,
            Page::Found => 6,
            _ => 7,
        };
        buf[37] |= ledger.buddy.map_or(0, |fish| (fish as u8 + 1) << 4);
        buf[38] = (trip.route as u8) << 4 | trip.hearts;
        buf[39..41].copy_from_slice(&trip.catch.to_le_bytes());
        buf[41..45].copy_from_slice(&trip.cleared.to_le_bytes());
        buf[45..49].copy_from_slice(&trip.seed.to_le_bytes());
        for (dest, n) in buf[49..55].chunks_exact_mut(2).zip(ledger.wins) {
            dest.copy_from_slice(&n.to_le_bytes());
        }
        buf[55..58].copy_from_slice(&ledger.stars);
        buf[58..67].copy_from_slice(&ledger.fish);
        buf[67..69].copy_from_slice(&ledger.best.to_le_bytes());
        buf[69] = ledger.ready | (ledger.trained as u8) << 3;
        buf[70] = ledger.active | ((ledger.trained >> 5) as u8) << 3;
        buf[71..75].copy_from_slice(&ledger.seed.to_le_bytes());
        buf[75..79].copy_from_slice(&ledger.stamps.to_le_bytes());
        buf[79] = order
            .job
            .map_or(0, |j| ((j as u8 + 1) << 4) | order.progress);
        for (dst, side) in buf[80..84].chunks_exact_mut(2).zip(rig.sides) {
            dst[0] = side.trigger.map_or(0, |t| t as u8 + 1);
            dst[1] = side.tool.map_or(0, |t| t as u8 + 1);
        }
        buf[84..89].copy_from_slice(&rig.flags);
        buf[89] = rig.displayed;
        buf[90] = rig.booked;
        buf[91] = u8::from(rig.pursuit) | (u8::from(home.reduce_motion) << 1);
        finish_packet(buf, PAYLOAD);
        Ok(())
    }

    pub(crate) fn restore(&mut self, checkpoint: Checkpoint) {
        self.checkpoint = checkpoint;
        self.home = checkpoint.home;
        self.ledger = checkpoint.ledger;
        self.order = checkpoint.order;
        self.pier = Default::default();
        self.trip = checkpoint.trip;
        self.outfit = Outfit::new(self.trip.seed, checkpoint.rig);
        self.show(checkpoint.anchor);
        self.awake = false;
        self.from_port = self.page == Page::Haven;
        self.sea = Arena::new(Sea::new(self.viewport), &self.home, &self.trip);
        self.clock.reset();
        self.pier_clock.reset();
        self.sounds.fill(None);
        if self.page == Page::Sea {
            self.inform(Notice::Steering, 0);
        }
    }
}
