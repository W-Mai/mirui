use super::{
    Bridge, CELL_SIZE, CORES, CoreKind, District, Dock, FluxPad, GUARDS, GuardKind, Harbor,
    HarborProp, INITIAL_SIDE, Layout, Location, MAX_BRIDGES, MAX_BUOYS, MAX_DOCKS, MAX_FLUX_PADS,
    MAX_PROPS, MAX_SIDE, MIN_DOCK, PropKind, SPAWN, length_squared, offset,
};
use mirui::types::Fixed;

struct Rng(u32);

impl Rng {
    fn new(seed: u32, level: u32) -> Self {
        Self(seed ^ level.wrapping_mul(0x9e37_79b9))
    }

    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) as usize
    }
}

impl Harbor {
    pub fn generate(seed: u32, level: u32) -> Self {
        let mut rng = Rng::new(seed, level);
        let district = match level.saturating_sub(1) % 4 {
            0 => District::Outer,
            1 => District::Locks,
            2 => District::Relay,
            _ => District::Storm,
        };
        let growth = level.saturating_sub(1) as usize;
        let side = (INITIAL_SIDE + growth.min((MAX_SIDE - INITIAL_SIDE) / 2) * 2).min(MAX_SIDE);
        let budget = (1 + growth / 2).min(MAX_DOCKS);
        let edge = side as i32 * CELL_SIZE;

        let (docks, mut bridges, count) = partition_docks(side, budget, &mut rng);
        let mut layout = build_deck(&docks, &mut bridges, side, count, &mut rng);

        let gate = Location::new(13, edge - 13);
        let exit = Location::new(edge - 13, 13);
        let cargo_gate = (count > 1 || district == District::Locks)
            .then_some(Location::new(edge - 13, edge - 13));
        let reserved = [Some(SPAWN), Some(gate), Some(exit), cargo_gate];

        place_buildings(&mut layout, &docks, &bridges, reserved, level, &mut rng);

        let mut cores = [SPAWN; CORES];
        for slot in 0..CORES {
            let dock = docks[slot % count].unwrap();
            cores[slot] = find_berth(&layout, dock, rng.next(), |point| {
                [SPAWN, gate, exit]
                    .into_iter()
                    .chain(cargo_gate)
                    .chain(cores[..slot].iter().copied())
                    .all(|other| !point.within(other, Fixed::from_int(8)))
            });
        }
        let core_kinds = core_variants(level);
        let guard_count = match level {
            1 => 1,
            2 => 2,
            3 | 4 => 3,
            _ => GUARDS as u8,
        };
        let guards = core::array::from_fn(|slot| {
            let dock = docks[(slot + 1) % count].unwrap();
            find_berth(&layout, dock, rng.next(), |point| {
                !point.within(SPAWN, Fixed::from_int(14)) && !point.within(exit, Fixed::from_int(8))
            })
        });
        let guard_kinds = guard_variants(level, district);
        let flux_pads = place_flux_pads(
            &layout, &docks, count, district, level, gate, cargo_gate, exit, cores, &mut rng,
        );
        let props = place_props(&layout, &docks, count, side, district, &mut rng);
        let buoys = place_buoys(edge);

        Self {
            district,
            level,
            cores,
            core_kinds,
            guards,
            guard_kinds,
            guard_count,
            phase: (rng.next() % 240) as u16,
            gate,
            cargo_gate,
            exit,
            docks,
            bridges,
            flux_pads,
            props,
            buoys,
            layout,
        }
    }
}

fn partition_docks(
    side: usize,
    budget: usize,
    rng: &mut Rng,
) -> (
    [Option<Dock>; MAX_DOCKS],
    [Option<Bridge>; MAX_BRIDGES],
    usize,
) {
    let mut docks = [None; MAX_DOCKS];
    docks[0] = Some(Dock {
        min: [0; 2],
        end: [side; 2],
    });
    let mut bridges = [None; MAX_BRIDGES];
    let mut count = 1;
    while count < budget {
        let mut cut = None;
        let mut seen = 0;
        for (slot, &dock) in docks[..count].iter().enumerate() {
            let dock = dock.expect("active dock");
            for axis in 0..2 {
                let across = 1 - axis;
                let largest_gap = if budget >= 4 { 4 } else { 3 };
                for gap in 2..=largest_gap {
                    let first = dock.min[axis] + MIN_DOCK;
                    let last = dock.end[axis].saturating_sub(MIN_DOCK + gap);
                    for start in first..=last {
                        let mut channel = dock;
                        channel.min[axis] = start;
                        channel.end[axis] = start + gap;
                        for lane in dock.min[across] + 2..dock.end[across] - 2 {
                            let bridge = Bridge {
                                axis,
                                start: start - 1,
                                end: start + gap + 1,
                                lane,
                            };
                            if bridges.into_iter().flatten().any(|old: Bridge| {
                                let landings = old.footprint();
                                channel.overlaps(landings) || bridge.footprint().overlaps(landings)
                            }) {
                                continue;
                            }
                            seen += 1;
                            if rng.next().is_multiple_of(seen) {
                                cut = Some((slot, channel, bridge));
                            }
                        }
                    }
                }
            }
        }
        let Some((slot, channel, bridge)) = cut else {
            break;
        };
        let mut a = docks[slot].unwrap();
        let mut b = a;
        a.end[bridge.axis] = channel.min[bridge.axis];
        b.min[bridge.axis] = channel.end[bridge.axis];
        docks[slot] = Some(a);
        docks[count] = Some(b);
        bridges[count - 1] = Some(bridge);
        count += 1;
    }
    (docks, bridges, count)
}

fn build_deck(
    docks: &[Option<Dock>; MAX_DOCKS],
    bridges: &mut [Option<Bridge>; MAX_BRIDGES],
    side: usize,
    count: usize,
    rng: &mut Rng,
) -> Layout {
    let mut layout = Layout::empty(side);
    for dock in docks.iter().copied().flatten() {
        dock.fill(&mut layout.land);
    }
    if count == 1 {
        let axis = rng.next() % 2;
        let bridge = Bridge {
            axis,
            start: side / 2 - 3,
            end: side / 2 + 3,
            lane: side / 2,
        };
        let mut basin = bridge.footprint();
        basin.min[axis] += 1;
        basin.end[axis] -= 1;
        basin.min[1 - axis] -= 1;
        basin.end[1 - axis] += 1;
        let mut water = [0; MAX_SIDE];
        basin.fill(&mut water);
        for (land, water) in layout.land.iter_mut().zip(water) {
            *land &= !water;
        }
        bridges[0] = Some(bridge);
    }
    layout.deck = layout.land;
    for bridge in bridges.iter().copied().flatten() {
        let deck = bridge.footprint();
        deck.fill(&mut layout.deck);
        deck.fill(&mut layout.crossings);
        if bridge.axis == 0 {
            deck.fill(&mut layout.east_west);
        }
    }
    layout
}

fn place_buildings(
    layout: &mut Layout,
    docks: &[Option<Dock>; MAX_DOCKS],
    bridges: &[Option<Bridge>; MAX_BRIDGES],
    reserved: [Option<Location>; 4],
    level: u32,
    rng: &mut Rng,
) {
    for (slot, dock) in docks.iter().copied().enumerate() {
        let Some(dock) = dock else { continue };
        let corner = [0, 1].map(|i| if dock.min[i] == 0 { 0 } else { dock.end[i] - 1 });
        if layout.on_land(corner[0], corner[1]) && !layout.on_bridge(corner) {
            layout.obstacles[corner[1]] |= 1 << corner[0];
            layout.heights[corner[1]][corner[0]] = if slot == 0 {
                6
            } else {
                (5 + (rng.next() % 4)) as u8
            };
        }
        if dock.end[0] - dock.min[0] >= 6 {
            let wing_x = if corner[0] == 0 { 1 } else { corner[0] - 1 };
            try_add_building(
                layout,
                [wing_x, corner[1]],
                (4 + (rng.next() % 3)) as u8,
                bridges,
                reserved,
            );
        }
        if dock.end[0] - dock.min[0] >= 7 && dock.end[1] - dock.min[1] >= 7 && level >= 2 {
            let bx = dock.min[0] + 2 + (rng.next() % (dock.end[0] - dock.min[0] - 4));
            let bz = dock.min[1] + 2 + (rng.next() % (dock.end[1] - dock.min[1] - 4));
            try_add_building(
                layout,
                [bx, bz],
                (5 + (rng.next() % 4)) as u8,
                bridges,
                reserved,
            );
        }
    }
}

fn try_add_building(
    layout: &mut Layout,
    cell: [usize; 2],
    height: u8,
    bridges: &[Option<Bridge>; MAX_BRIDGES],
    reserved: [Option<Location>; 4],
) {
    let [x, z] = cell;
    if !layout.on_land(x, z) || layout.on_bridge(cell) || layout.blocked(x, z) {
        return;
    }
    let center = Location {
        point: layout.center(cell),
    };
    if reserved
        .into_iter()
        .flatten()
        .any(|loc| center.within(loc, Fixed::from_int(11)))
    {
        return;
    }
    for bridge in bridges.iter().flatten() {
        let fp = bridge.footprint();
        if x + 1 >= fp.min[0] && x <= fp.end[0] && z + 1 >= fp.min[1] && z <= fp.end[1] {
            return;
        }
    }
    layout.obstacles[z] |= 1 << x;
    layout.heights[z][x] = height;
    let visited = layout.connected_from(layout.cell(SPAWN.point));
    let ok = (0..layout.side()).all(|rz| {
        (0..layout.side()).all(|rx| !layout.passable(rx, rz) || (visited[rz] & (1 << rx) != 0))
    }) && reserved
        .into_iter()
        .flatten()
        .all(|loc| layout.open(loc.point));
    if !ok {
        layout.obstacles[z] &= !(1 << x);
        layout.heights[z][x] = 0;
    }
}

fn core_variants(level: u32) -> [CoreKind; CORES] {
    core::array::from_fn(|slot| match level {
        1 => CoreKind::Standard,
        2 if slot == CORES - 1 => CoreKind::Volatile,
        2 => CoreKind::Standard,
        _ => match (slot + level as usize) % 5 {
            0 => CoreKind::Volatile,
            2 => CoreKind::Heavy,
            _ => CoreKind::Standard,
        },
    })
}

fn guard_variants(level: u32, district: District) -> [GuardKind; GUARDS] {
    core::array::from_fn(|slot| match (level, slot) {
        (1, _) => GuardKind::Rammer,
        (2, 0) => GuardKind::Rammer,
        (2, _) => GuardKind::Skimmer,
        (3, 0) => GuardKind::Rammer,
        (3, 1) => GuardKind::Skimmer,
        (3, _) => GuardKind::Rammer,
        (_, 0) => GuardKind::Rammer,
        (_, 1) => GuardKind::Skimmer,
        (_, 2) => GuardKind::Disruptor,
        (_, _) if district == District::Storm => GuardKind::Disruptor,
        _ => GuardKind::Skimmer,
    })
}

#[allow(clippy::too_many_arguments)]
fn place_flux_pads(
    layout: &Layout,
    docks: &[Option<Dock>; MAX_DOCKS],
    count: usize,
    district: District,
    level: u32,
    gate: Location,
    cargo_gate: Option<Location>,
    exit: Location,
    cores: [Location; CORES],
    rng: &mut Rng,
) -> [Option<FluxPad>; MAX_FLUX_PADS] {
    let mut flux_pads: [Option<FluxPad>; MAX_FLUX_PADS] = [None; MAX_FLUX_PADS];
    let pad_budget = match district {
        District::Relay => 3.min(count + 1),
        District::Storm => 2,
        District::Locks if level >= 4 => 2,
        District::Outer if level >= 3 => 1,
        _ => 0,
    }
    .min(MAX_FLUX_PADS);
    let side = layout.side();
    let mut pad_count = 0;
    for attempt in 0..pad_budget * 8 {
        if pad_count >= pad_budget {
            break;
        }
        let dock = docks[(attempt + pad_count) % count].unwrap();
        let w = dock.end[0].saturating_sub(dock.min[0] + 2);
        let h = dock.end[1].saturating_sub(dock.min[1] + 2);
        if w == 0 || h == 0 {
            continue;
        }
        let cx = dock.min[0] + 1 + (rng.next() % w);
        let cz = dock.min[1] + 1 + (rng.next() % h);
        let cell = [cx, cz];
        if !layout.passable(cx, cz) || layout.on_bridge(cell) {
            continue;
        }
        let loc = Location {
            point: layout.center(cell),
        };
        let clear = [SPAWN, gate, exit]
            .into_iter()
            .chain(cargo_gate)
            .chain(cores)
            .all(|other| !loc.within(other, Fixed::from_int(7)))
            && flux_pads[..pad_count]
                .iter()
                .flatten()
                .all(|other| !loc.within(other.location, Fixed::from_int(14)));
        if !clear {
            continue;
        }
        let target = cargo_gate
            .filter(|&cg| {
                length_squared(offset(cg.point, loc.point))
                    < length_squared(offset(gate.point, loc.point))
            })
            .unwrap_or(gate);
        let delta = offset(target.point, loc.point);
        let dir = if delta[0].abs() >= delta[1].abs() {
            [if delta[0] >= Fixed::ZERO { 1 } else { -1 }, 0]
        } else {
            [0, if delta[1] >= Fixed::ZERO { 1 } else { -1 }]
        };
        let ahead_x = (cx as i32 + i32::from(dir[0])).clamp(0, side as i32 - 1) as usize;
        let ahead_z = (cz as i32 + i32::from(dir[1])).clamp(0, side as i32 - 1) as usize;
        if !layout.passable(ahead_x, ahead_z) {
            continue;
        }
        flux_pads[pad_count] = Some(FluxPad {
            cell,
            location: loc,
            dir,
        });
        pad_count += 1;
    }
    flux_pads
}

fn place_props(
    layout: &Layout,
    docks: &[Option<Dock>; MAX_DOCKS],
    count: usize,
    side: usize,
    district: District,
    rng: &mut Rng,
) -> [Option<HarborProp>; MAX_PROPS] {
    let mut props: [Option<HarborProp>; MAX_PROPS] = [None; MAX_PROPS];
    let mut prop_count = 0;
    let mut placed_lighthouse = false;
    let lighthouse_slot = docks
        .iter()
        .enumerate()
        .rev()
        .find_map(|(slot, dock)| {
            let dock = (*dock)?;
            let corner = [0, 1].map(|i| if dock.min[i] == 0 { 0 } else { dock.end[i] - 1 });
            (layout.blocked(corner[0], corner[1]) && corner != [0, 0]).then_some(slot)
        })
        .unwrap_or(0);

    for (slot, dock) in docks.iter().copied().enumerate() {
        let Some(dock) = dock else { continue };
        let corner = [0, 1].map(|i| if dock.min[i] == 0 { 0 } else { dock.end[i] - 1 });
        if layout.blocked(corner[0], corner[1]) && prop_count < MAX_PROPS {
            let h = i32::from(layout.building_height(corner[0], corner[1]));
            let [cx, cz] = layout.center(corner);
            let kind = if !placed_lighthouse && slot == lighthouse_slot && corner != [0, 0] {
                placed_lighthouse = true;
                PropKind::Lighthouse
            } else if corner == [0, 0] {
                PropKind::Container
            } else if district == District::Storm && slot == 1 {
                PropKind::Coil
            } else if slot % 2 == 1 {
                PropKind::Crane
            } else if rng.next().is_multiple_of(2) {
                PropKind::Radar
            } else {
                PropKind::Container
            };
            let yaw =
                Fixed::from_int(((corner[0] == 0) as i32 * 90) + ((corner[1] != 0) as i32 * 180));
            props[prop_count] = Some(HarborProp {
                kind,
                position: [cx, Fixed::from_int(h), cz],
                yaw,
            });
            prop_count += 1;
        }
        if !placed_lighthouse && count == 1 && prop_count < MAX_PROPS {
            let far = [side - 1, side - 1];
            if layout.on_land(far[0], far[1]) && !layout.on_bridge(far) {
                let [cx, cz] = layout.center(far);
                props[prop_count] = Some(HarborProp {
                    kind: PropKind::Lighthouse,
                    position: [cx, Fixed::ZERO, cz],
                    yaw: Fixed::from_int(225),
                });
                prop_count += 1;
                placed_lighthouse = true;
            }
        }
        if prop_count < MAX_PROPS {
            let bx = if dock.min[0] == 0 {
                1
            } else {
                dock.end[0] as i32 * CELL_SIZE - 1
            };
            let bz = if dock.min[1] == 0 {
                1
            } else {
                dock.end[1] as i32 * CELL_SIZE - 1
            };
            props[prop_count] = Some(HarborProp {
                kind: PropKind::Beacon,
                position: [Fixed::from_int(bx), Fixed::ZERO, Fixed::from_int(bz)],
                yaw: Fixed::ZERO,
            });
            prop_count += 1;
        }
    }
    for z in 0..side {
        for x in 0..side {
            if !layout.blocked(x, z) || prop_count >= MAX_PROPS {
                continue;
            }
            let [cx, cz] = layout.center([x, z]);
            let already = props[..prop_count].iter().flatten().any(|p| {
                (p.position[0] - cx).abs() < Fixed::from_int(2)
                    && (p.position[2] - cz).abs() < Fixed::from_int(2)
            });
            if already {
                continue;
            }
            let h = i32::from(layout.building_height(x, z));
            let kind = if (x + z) % 3 == 0 {
                PropKind::Crane
            } else if district == District::Storm && (x + z) % 3 == 1 {
                PropKind::Coil
            } else {
                PropKind::Container
            };
            let yaw = Fixed::from_int(((x + z) as i32 % 4) * 90);
            props[prop_count] = Some(HarborProp {
                kind,
                position: [cx, Fixed::from_int(h), cz],
                yaw,
            });
            prop_count += 1;
        }
    }
    props
}

fn place_buoys(edge: i32) -> [Option<Location>; MAX_BUOYS] {
    [
        Some(Location::new(-10, 12)),
        Some(Location::new(edge + 10, edge - 14)),
        Some(Location::new(edge / 2, -11)),
        Some(Location::new(edge / 2 + 8, edge + 11)),
        Some(Location::new(-11, edge - 10)),
        Some(Location::new(edge + 11, 14)),
    ]
}

fn find_berth(
    layout: &Layout,
    dock: Dock,
    seed: usize,
    clear: impl Fn(Location) -> bool,
) -> Location {
    let width = dock.end[0] - dock.min[0] - 2;
    let height = dock.end[1] - dock.min[1] - 2;
    for i in 0..width * height {
        let index = (i + seed) % (width * height);
        let cell = [
            dock.min[0] + 1 + index % width,
            dock.min[1] + 1 + index / width,
        ];
        let at = Location {
            point: layout.center(cell),
        };
        if layout.passable(cell[0], cell[1])
            && !layout.on_bridge(cell)
            && layout.open(at.point)
            && clear(at)
        {
            return at;
        }
    }
    for z in dock.min[1]..dock.end[1] {
        for x in dock.min[0]..dock.end[0] {
            let cell = [x, z];
            let at = Location {
                point: layout.center(cell),
            };
            if layout.passable(x, z)
                && !layout.on_bridge(cell)
                && layout.open(at.point)
                && clear(at)
            {
                return at;
            }
        }
    }
    unreachable!("generated dock has no room for its reserved berths")
}
