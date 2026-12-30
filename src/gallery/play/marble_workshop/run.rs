//! The loadout is also the firing order. No projectile queue has to be grown
//! or rebuilt on a reload. Only the current prefix of the rack is active.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Theme {
    Candy,
    Forge,
    Pond,
    Magnet,
    Windows,
    Ink,
    Pocket,
    Theatre,
    Hotpot,
    Deep,
    Flats,
    Vinyl,
}

impl Theme {
    pub(crate) const ALL: [Self; 12] = [
        Self::Candy,
        Self::Forge,
        Self::Pond,
        Self::Magnet,
        Self::Windows,
        Self::Ink,
        Self::Pocket,
        Self::Theatre,
        Self::Hotpot,
        Self::Deep,
        Self::Flats,
        Self::Vinyl,
    ];

    pub(crate) fn bit(self) -> u16 {
        1 << self as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Marble {
    Plain,
    Iron,
    Ember,
    Volt,
}

impl Marble {
    #[cfg(feature = "persistence")]
    pub(super) const ALL: [Self; 4] = [Self::Plain, Self::Iron, Self::Ember, Self::Volt];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Choice {
    Load(Marble),
    Enhance(Marble),
    Spring,
    Brake,
    Bank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Run {
    pub(crate) theme: Theme,
    pub(crate) stage: u32,
    pub(crate) seed: u32,
    pub(crate) visited: u16,
    pub(crate) rack: [Marble; 5],
    pub(crate) spring: u8,
    pub(crate) brake: u8,
    pub(crate) bank: u8,
    pub(crate) enhanced: u8,
    pub(crate) best: u32,
    pub(crate) muted: bool,
}

impl Run {
    pub(super) fn new(theme: Theme, seed: u32, best: u32, muted: bool) -> Self {
        Self {
            theme,
            stage: 1,
            seed,
            visited: theme.bit(),
            rack: [Marble::Plain; 5],
            spring: 0,
            brake: 0,
            bank: 0,
            enhanced: 0,
            best,
            muted,
        }
    }

    pub(crate) fn capacity(&self) -> u8 {
        (1 + (self.stage - 1) / 2).min(5) as u8
    }

    /// The next reward also unlocks a shot after stages two, four, six and eight.
    pub(crate) fn adds_slot(&self) -> bool {
        self.stage % 2 == 0 && usize::from(self.capacity()) < self.rack.len()
    }

    pub(crate) fn chapter_finale(&self) -> bool {
        self.stage % 3 == 0
    }

    pub(super) fn starts_chapter(&self) -> bool {
        self.stage % 3 == 1
    }

    pub(crate) fn floors(&self) -> u8 {
        (1 + (self.stage - 1) / 4).min(3) as u8
    }

    pub(super) fn next_seed(&self) -> u32 {
        self.seed.wrapping_mul(1664525).wrapping_add(1013904223)
    }

    pub(crate) fn upgraded(&self, m: Marble) -> bool {
        self.enhanced & (1 << m as u8) != 0
    }
    pub(crate) fn offers(&self) -> [Choice; 3] {
        use Choice::*;
        use Marble::*;
        // The first reward always introduces the three types of ammunition.
        if self.stage == 1 {
            return [Load(Ember), Load(Iron), Load(Volt)];
        }
        let mut list = [
            Load(Iron),
            Load(Ember),
            Load(Volt),
            Spring,
            Bank,
            Brake,
            Enhance(Iron),
            Enhance(Ember),
            Enhance(Volt),
        ];
        let mut rng = self.next_seed();
        // Shuffle both the marbles and fittings, skipping completed fittings.
        for i in (1..list.len()).rev() {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            list.swap(i, (rng % (i as u32 + 1)) as usize);
        }
        let mut result = [Spring; 3];
        let mut count = 0;
        for choice in list {
            let allowed = match choice {
                Load(ball) => {
                    self.rack[..self.capacity() as usize]
                        .iter()
                        .any(|m| *m != ball)
                        || self.adds_slot()
                }
                Enhance(ball) => {
                    self.stage >= 4 && self.rack.contains(&ball) && !self.upgraded(ball)
                }
                Spring => self.spring < 3,
                Bank => self.bank < 3,
                Brake => true,
            };
            if allowed {
                result[count] = choice;
                count += 1;
                if count == 3 {
                    break;
                }
            }
        }
        // At least two different marbles and the consumable always fit.
        debug_assert_eq!(count, 3);
        result
    }

    pub(super) fn advance(&mut self, choice: Choice, slot: usize) {
        match choice {
            Choice::Load(ball) => self.rack[slot] = ball,
            Choice::Enhance(ball) => self.enhanced |= 1 << ball as u8,
            Choice::Spring => self.spring += 1,
            Choice::Brake => self.brake = self.brake.saturating_add(1),
            Choice::Bank => self.bank += 1,
        }
        self.stage = self.stage.saturating_add(1);
        self.seed = self.next_seed();
        if self.stage % 9 == 1 {
            self.visited = 0;
        }
    }
}
