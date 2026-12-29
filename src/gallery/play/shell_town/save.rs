//! Resume on dry land, at the last completed tide, or at the launch point.
//! Mid-fight kills, loot and rescues are credited together on settlement.
use super::{Arena, GEAR, Home, Notice, Page, Port, Route, Sea, Town, Trip};
use crate::gallery::play::expeditions::{
    ExpeditionSaveError as Error, finish_packet, validate_packet,
};

const PAYLOAD: usize = 49;
pub(crate) const SAVE_LEN: usize = PAYLOAD + 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Checkpoint {
    pub(super) home: Home,
    trip: Trip,
    anchor: Page,
}

impl Checkpoint {
    pub(super) fn new(home: Home, trip: Trip) -> Self {
        Self {
            home,
            trip,
            anchor: Page::Sea,
        }
    }

    pub(super) fn capture(model: &Town) -> Self {
        let anchor = match model.page {
            Page::Landfall | Page::Found | Page::Sea => model.page,
            _ => Page::Haven,
        };
        Self {
            home: model.home,
            trip: model.trip,
            anchor,
        }
    }

    pub(crate) fn decode(buf: &[u8]) -> Result<Self, Error> {
        validate_packet(buf, PAYLOAD)?;
        if &buf[..4] != b"SHT1" {
            return Err(Error::InvalidMagic);
        }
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
        let (anchor, leg) = match buf[37] {
            0..=2 => (Page::Sea, buf[37]),
            3..=5 => (Page::Landfall, buf[37] - 3),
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
        Ok(Self { home, trip, anchor })
    }
}

impl Town {
    pub(crate) fn encode_into(&self, buf: &mut [u8]) -> Result<(), Error> {
        if buf.len() < SAVE_LEN {
            return Err(Error::BufferTooSmall);
        }
        let Checkpoint { home, trip, anchor } = self.checkpoint;
        buf[..4].copy_from_slice(b"SHT1");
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
        buf[38] = (trip.route as u8) << 4 | trip.hearts;
        buf[39..41].copy_from_slice(&trip.catch.to_le_bytes());
        buf[41..45].copy_from_slice(&trip.cleared.to_le_bytes());
        buf[45..49].copy_from_slice(&trip.seed.to_le_bytes());
        finish_packet(buf, PAYLOAD);
        Ok(())
    }

    pub(crate) fn restore(&mut self, checkpoint: Checkpoint) {
        self.checkpoint = checkpoint;
        self.home = checkpoint.home;
        self.trip = checkpoint.trip;
        self.show(checkpoint.anchor);
        self.awake = false;
        self.from_port = self.page == Page::Haven;
        self.sea = Arena::new(Sea::new(self.viewport), &self.home, &self.trip);
        self.clock.reset();
        self.sounds.fill(None);
        if self.page == Page::Sea {
            self.inform(Notice::Steering, 0);
        }
    }
}
