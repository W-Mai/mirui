//! A trip risks its catch. Gear, blueprints and working harbours stay at home.
use super::Route;

pub(crate) const REST_COST: u16 = 8;
const FIRST_BOAT: u16 = 8;
const UPGRADES: [u16; 3] = [40, 90, 180];
pub(crate) const GEAR: [Gear; 5] = [
    Gear::Cannon,
    Gear::Net,
    Gear::Sail,
    Gear::Lamp,
    Gear::Mallet,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gear {
    Cannon,
    Net,
    Sail,
    Lamp,
    Mallet,
}

impl Gear {
    pub(crate) const fn bit(self) -> u8 {
        1 << self as u8
    }

    pub(crate) const fn price(self) -> u16 {
        match self {
            Self::Lamp => 32,
            Self::Mallet => 40,
            _ => 20,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Port {
    #[default]
    Fishery,
    Mill,
    Beacon,
}

impl Port {
    pub(crate) const ALL: [Self; 3] = [Self::Fishery, Self::Mill, Self::Beacon];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hull {
    Spiral,
    Jade,
    Coral,
    Swift,
    Vault,
    Fleet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Build {
    Locked,
    Short(u16),
    Buy(u16),
    Equip,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Home {
    pub(crate) timber: u16,
    pub(crate) plans: u8,
    pub(crate) built: u8,
    // Ordered by installation time. A full deck replaces the oldest mount.
    pub(crate) deck: [Option<Gear>; 3],
    pub(crate) ports: [u16; 3],
    pub(crate) rank: [u8; 3],
    pub(crate) partner: Port,
    pub(crate) berth: Port,
    pub(crate) salvage: u16,
    pub(crate) voyages: u32,
    pub(crate) record: u32,
    pub(crate) rescues: u16,
    pub(crate) befriended: u8,
    pub(crate) assist: bool,
    pub(crate) quiet: bool,
    pub(crate) reduce_motion: bool,
    pub(crate) seed: u32,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            timber: 18,
            plans: Gear::Cannon.bit() | Gear::Net.bit() | Gear::Sail.bit(),
            built: 0,
            deck: [None; 3],
            ports: [0; 3],
            rank: [0; 3],
            partner: Port::Fishery,
            berth: Port::Fishery,
            salvage: 0,
            voyages: 0,
            record: 0,
            rescues: 0,
            befriended: 0,
            assist: false,
            quiet: false,
            reduce_motion: false,
            seed: 0x713c_6895,
        }
    }
}

impl Home {
    pub(crate) fn towns(&self) -> u32 {
        self.ports.iter().map(|&n| u32::from(n)).sum()
    }

    pub(crate) fn hull(&self) -> Hull {
        match self.towns() {
            0 => Hull::Spiral,
            1 => Hull::Jade,
            2 => Hull::Coral,
            _ => match self.berth {
                Port::Mill => Hull::Swift,
                Port::Beacon => Hull::Vault,
                Port::Fishery => Hull::Fleet,
            },
        }
    }

    pub(crate) fn slots(&self) -> usize {
        self.towns().min(2) as usize + 1
    }

    pub(crate) fn has(&self, gear: Gear) -> bool {
        self.deck.contains(&Some(gear))
    }

    pub(crate) fn offer(&self, gear: Gear, catch: u16) -> Build {
        let price = gear.price();
        let purse = self.timber.saturating_add(catch);
        if self.plans & gear.bit() == 0 {
            Build::Locked
        } else if self.has(gear) {
            Build::Remove
        } else if self.built & gear.bit() != 0 {
            Build::Equip
        } else if purse < price {
            Build::Short(price - purse)
        } else {
            Build::Buy(price)
        }
    }

    pub(super) fn spend(&mut self, price: u16, catch: &mut u16) {
        let fresh = price.min(*catch);
        *catch -= fresh;
        self.timber -= price - fresh;
    }

    pub(crate) fn can_rest(&self, trip: &Trip) -> bool {
        trip.leg < 2
            && trip.hearts < self.max_hearts()
            && self.timber.saturating_add(trip.catch) >= REST_COST
    }

    pub(crate) fn rest(&mut self, trip: &mut Trip) -> bool {
        if !self.can_rest(trip) {
            return false;
        }
        self.spend(REST_COST, &mut trip.catch);
        trip.hearts += 1;
        true
    }

    pub(crate) fn rig(&mut self, gear: Gear, catch: &mut u16) -> bool {
        match self.offer(gear, *catch) {
            Build::Locked | Build::Short(_) => return false,
            Build::Remove => {
                if let Some(slot) = self.deck.iter().position(|g| *g == Some(gear)) {
                    self.deck[slot..].rotate_left(1);
                    self.deck[2] = None;
                }
                return true;
            }
            Build::Buy(price) => {
                self.spend(price, catch);
                self.built |= gear.bit();
            }
            Build::Equip => {}
        }
        let slots = self.slots();
        if let Some(free) = self.deck[..slots].iter().position(Option::is_none) {
            self.deck[free] = Some(gear);
        } else {
            self.deck[..slots].rotate_left(1);
            self.deck[slots - 1] = Some(gear);
        }
        true
    }

    pub(crate) fn aided_by(&self, port: Port) -> bool {
        self.partner == port && self.ports[port as usize] != 0
    }

    pub(crate) fn upgrade_price(&self, site: Port) -> Option<u16> {
        let i = site as usize;
        if self.ports[i] == 0 {
            return None;
        }
        UPGRADES.get(self.rank[i] as usize).copied()
    }

    pub(super) fn improve(&mut self, site: Port) -> bool {
        let Some(cost) = self.upgrade_price(site) else {
            return false;
        };
        if cost > self.timber {
            return false;
        }
        self.timber -= cost;
        self.rank[site as usize] += 1;
        true
    }

    pub(super) fn bonus(&self, port: Port) -> u8 {
        if self.aided_by(port) {
            self.rank[port as usize]
        } else {
            0
        }
    }

    // The harbour preview uses the same rates as a live voyage, even when
    // the player is inspecting a port that is not their current partner.
    pub(crate) fn fishery_supply(rank: u8) -> u16 {
        FIRST_BOAT + 2 * u16::from(rank)
    }

    pub(crate) fn reload_ticks(rank: u8) -> u16 {
        53 - 4 * u16::from(rank)
    }

    pub(crate) fn guard_ticks(&self, rank: u8) -> u8 {
        let base = if self.assist { 38 } else { super::GUARD };
        base + 2 * rank
    }

    pub(super) fn escort_interval(&self) -> u16 {
        Self::reload_ticks(self.bonus(Port::Mill))
    }

    pub(crate) fn max_hearts(&self) -> u8 {
        3 + (self.rescues / 4).min(2) as u8
    }

    pub(crate) fn found(&mut self, site: Port) {
        let count = &mut self.ports[site as usize];
        *count = count.saturating_add(1);
        self.berth = site;
        self.partner = site;
        self.salvage = self.salvage.saturating_add(FIRST_BOAT);
    }

    pub(crate) fn claimable(&self) -> u16 {
        self.salvage.min(u16::MAX - self.timber)
    }

    pub(crate) fn collect(&mut self) -> u16 {
        let claim = self.claimable();
        self.salvage -= claim;
        self.timber += claim;
        claim
    }

    pub(crate) fn landing(&self, trip: &Trip, safe: bool) -> u16 {
        let brought = if safe { trip.catch } else { trip.catch / 2 };
        brought.min(u16::MAX - self.timber)
    }

    pub(crate) fn settle(&mut self, trip: &Trip, safe: bool) -> u16 {
        let landed = self.landing(trip, safe);
        self.timber += landed;
        if trip.cleared > 0 {
            self.record = self.record.max(trip.cleared);
            // Founding has already supplied this crossing’s first boat.
            if self.towns() != 0 {
                let supply = if self.aided_by(Port::Fishery) {
                    Self::fishery_supply(self.bonus(Port::Fishery))
                } else {
                    4
                };
                let due = if safe && trip.leg == 2 {
                    supply.saturating_sub(FIRST_BOAT)
                } else {
                    supply
                };
                self.salvage = self.salvage.saturating_add(due);
            }
        }
        self.voyages = self.voyages.saturating_add(1);
        self.seed = next_seed(self.seed);
        landed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Trip {
    pub(crate) route: Route,
    pub(crate) cleared: u32,
    pub(crate) leg: u8,
    pub(crate) catch: u16,
    pub(crate) hearts: u8,
    pub(crate) seed: u32,
}

impl Trip {
    pub(crate) fn sail(home: &Home, route: Route) -> Self {
        Self {
            route,
            hearts: home.max_hearts(),
            seed: next_seed(home.seed ^ route as u32),
            ..Self::default()
        }
    }

    pub(crate) fn round(&self) -> u8 {
        self.leg + 1
    }
}

// All random choices are drawn from streams local to one crossing. The
// visit count may saturate without ever stopping the next departure.
pub(super) fn next_seed(seed: u32) -> u32 {
    seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}
