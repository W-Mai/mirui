use mirui::types::Fixed;

mod generate;
mod layout;

pub(crate) use layout::Layout;

pub const CORES: usize = 5;
pub const GUARDS: usize = 4;
pub(crate) const INITIAL_SIDE: usize = 12;
pub(crate) const MAX_SIDE: usize = 22;
pub(crate) const MIN_DOCK: usize = 5;
pub(crate) const CELL_SIZE: i32 = 6;
pub(crate) const INITIAL_EXTENT: i32 = INITIAL_SIDE as i32 * CELL_SIZE;
pub const SPAWN: Location = Location::new(13, 13);
pub(crate) const MAX_DOCKS: usize = CORES;
pub(crate) const MAX_BRIDGES: usize = MAX_DOCKS - 1;
pub(crate) const BRIDGE_HEIGHT: i32 = 8;
pub(crate) const MAX_FLUX_PADS: usize = 4;
pub(crate) const MAX_PROPS: usize = 14;
pub(crate) const MAX_BUOYS: usize = 6;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Dock {
    pub min: [usize; 2],
    pub end: [usize; 2],
}

impl Dock {
    pub(crate) fn overlaps(self, other: Self) -> bool {
        (0..2).all(|i| self.min[i] < other.end[i] && other.min[i] < self.end[i])
    }

    pub fn center(self) -> Location {
        Location::new(
            ((self.min[0] + self.end[0]) as i32 * CELL_SIZE) / 2,
            ((self.min[1] + self.end[1]) as i32 * CELL_SIZE) / 2,
        )
    }

    pub(crate) fn fill(self, rows: &mut [u32; MAX_SIDE]) {
        let mask = ((1u32 << (self.end[0] - self.min[0])) - 1) << self.min[0];
        for row in &mut rows[self.min[1]..self.end[1]] {
            *row |= mask;
        }
    }

    pub(crate) fn contains_cell(self, [x, z]: [usize; 2]) -> bool {
        (self.min[0]..self.end[0]).contains(&x) && (self.min[1]..self.end[1]).contains(&z)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Bridge {
    pub axis: usize,
    pub start: usize,
    pub end: usize,
    pub lane: usize,
}

impl Bridge {
    pub fn footprint(self) -> Dock {
        let mut min = [self.lane - 1; 2];
        let mut end = [self.lane + 2; 2];
        min[self.axis] = self.start;
        end[self.axis] = self.end;
        Dock { min, end }
    }

    pub fn center(self) -> Location {
        self.footprint().center()
    }

    pub fn height(self, at: [Fixed; 2]) -> Option<Fixed> {
        let bounds = self.footprint();
        let coordinate = |cell: usize| Fixed::from_int(cell as i32 * CELL_SIZE);
        if (0..2).any(|i| at[i] < coordinate(bounds.min[i]) || at[i] >= coordinate(bounds.end[i])) {
            return None;
        }
        let along = at[self.axis];
        Some(
            (along - coordinate(self.start))
                .min(coordinate(self.end) - along)
                .min(Fixed::from_int(BRIDGE_HEIGHT)),
        )
    }

    pub fn length(self) -> usize {
        (self.end - self.start) * CELL_SIZE as usize
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Location {
    pub point: [Fixed; 2],
}

impl Location {
    pub const fn new(x: i32, z: i32) -> Self {
        Self {
            point: [Fixed::from_int(x), Fixed::from_int(z)],
        }
    }

    pub fn within(self, other: Self, radius: Fixed) -> bool {
        length_squared(offset(self.point, other.point)) <= radius * radius
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum District {
    Outer,
    Locks,
    Relay,
    Storm,
}

impl District {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Outer => "OUTER BASIN",
            Self::Locks => "TWIN LOCKS",
            Self::Relay => "RELAY ARCHIPELAGO",
            Self::Storm => "STORM FOUNDRY",
        }
    }

    pub const fn compact_label(self) -> &'static str {
        match self {
            Self::Outer => "BASIN",
            Self::Locks => "LOCKS",
            Self::Relay => "RELAY",
            Self::Storm => "STORM",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CoreKind {
    #[default]
    Standard,
    Volatile,
    Heavy,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GuardKind {
    #[default]
    Rammer,
    Skimmer,
    Disruptor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FluxPad {
    pub cell: [usize; 2],
    pub location: Location,
    /// Unit cardinal direction of magnetic rail acceleration.
    pub dir: [i8; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PropKind {
    Lighthouse,
    Crane,
    Container,
    Coil,
    Radar,
    Beacon,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct HarborProp {
    pub kind: PropKind,
    pub position: [Fixed; 3],
    pub yaw: Fixed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Harbor {
    pub district: District,
    pub level: u32,
    pub cores: [Location; CORES],
    pub core_kinds: [CoreKind; CORES],
    pub guards: [Location; GUARDS],
    pub guard_kinds: [GuardKind; GUARDS],
    pub guard_count: u8,
    pub phase: u16,
    pub gate: Location,
    pub(crate) cargo_gate: Option<Location>,
    pub exit: Location,
    pub(crate) docks: [Option<Dock>; MAX_DOCKS],
    pub(crate) bridges: [Option<Bridge>; MAX_BRIDGES],
    pub(crate) flux_pads: [Option<FluxPad>; MAX_FLUX_PADS],
    pub(crate) props: [Option<HarborProp>; MAX_PROPS],
    pub(crate) buoys: [Option<Location>; MAX_BUOYS],
    pub(crate) layout: Layout,
}

impl Harbor {
    pub(crate) fn extent(&self) -> i32 {
        self.layout.extent()
    }

    pub(crate) fn recovery_gates(&self) -> impl Iterator<Item = Location> + use<> {
        [Some(self.gate), self.cargo_gate].into_iter().flatten()
    }

    pub(crate) fn nearest_gate(&self, cargo: Location) -> Location {
        self.recovery_gates()
            .min_by_key(|gate| length_squared(offset(cargo.point, gate.point)))
            .unwrap_or(self.gate)
    }

    pub(crate) fn recovery_open(&self, gate: Location, tick: u32) -> bool {
        if self.district != District::Locks {
            return true;
        }
        let cycle = tick.wrapping_add(u32::from(self.phase)) % 240;
        if gate == self.gate {
            cycle < 156
        } else {
            cycle >= 84
        }
    }

    pub(crate) fn field(&self) -> Location {
        self.cores[CORES / 2]
    }

    /// Returns `(surge_active, telegraph_progress)` for storm visuals and physics.
    pub(crate) fn storm_state(&self, tick: u32) -> (bool, Fixed) {
        if self.district != District::Storm {
            return (false, Fixed::ZERO);
        }
        let phase = tick.wrapping_add(u32::from(self.phase)) % 240;
        if phase >= 140 {
            (true, Fixed::ONE)
        } else if phase >= 108 {
            (false, Fixed::from_ratio((phase - 108) as i32, 32))
        } else {
            (false, Fixed::ZERO)
        }
    }

    pub fn magnetic_field(&self, position: Location, tick: u32) -> [Fixed; 2] {
        let phase = tick.wrapping_add(u32::from(self.phase)) % 240;
        if self.district == District::Storm
            && phase >= 140
            && position.within(self.field(), Fixed::from_int(12))
        {
            let strength =
                Fixed::from_ratio(1, 14) + Fixed::from_ratio((self.level.min(8) as i32) - 1, 160);
            [
                if phase < 190 { strength } else { -strength },
                Fixed::from_ratio(1, 36),
            ]
        } else {
            [Fixed::ZERO; 2]
        }
    }

    pub(crate) fn flux_pad_boost(&self, position: Location) -> [Fixed; 2] {
        for pad in self.flux_pads.into_iter().flatten() {
            if position.within(pad.location, Fixed::from_ratio(32, 10)) {
                return [
                    Fixed::from_ratio(i32::from(pad.dir[0]) * 19, 100),
                    Fixed::from_ratio(i32::from(pad.dir[1]) * 19, 100),
                ];
            }
        }
        [Fixed::ZERO; 2]
    }

    pub(crate) fn height(&self, at: Location) -> Fixed {
        if !self.layout.on_bridge(self.layout.cell(at.point)) {
            return Fixed::ZERO;
        }
        self.bridges
            .into_iter()
            .flatten()
            .find_map(|bridge| bridge.height(at.point))
            .unwrap_or(Fixed::ZERO)
    }

    pub fn advance(&self, from: Location, desired: [Fixed; 2]) -> Location {
        let [mut x, mut z] =
            desired.map(|v| v.clamp(Fixed::from_int(2), Fixed::from_int(self.extent() - 2)));
        let can_move = |from, to| {
            self.layout.open(to)
                && !self
                    .layout
                    .side_crossing(self.layout.cell(from), self.layout.cell(to))
        };
        if !can_move(from.point, [x, from.point[1]]) {
            x = from.point[0];
        }
        if !can_move([x, from.point[1]], [x, z]) {
            z = from.point[1];
        }
        Location { point: [x, z] }
    }
}

pub fn offset(a: [Fixed; 2], b: [Fixed; 2]) -> [Fixed; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

pub fn add(a: [Fixed; 2], b: [Fixed; 2]) -> [Fixed; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn scaled(a: [Fixed; 2], scale: Fixed) -> [Fixed; 2] {
    a.map(|v| v * scale)
}

pub fn dot(a: [Fixed; 2], b: [Fixed; 2]) -> Fixed {
    a[0] * b[0] + a[1] * b[1]
}

pub fn length_squared(v: [Fixed; 2]) -> Fixed {
    dot(v, v)
}

pub fn direction(v: [Fixed; 2]) -> [Fixed; 2] {
    let length = length_squared(v).sqrt();
    if length.is_zero() {
        [Fixed::ZERO; 2]
    } else {
        v.map(|p| p / length)
    }
}
