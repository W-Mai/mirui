use super::{
    ROAD_HALF_WIDTH, ROAD_STEP_M, RoadNetwork, RoadStructure, WorldId, WorldSchedule,
    shaped_ground_height,
};
use crate::math::{PI, abs, clamp, cos, fx, fxi, hash_u32, mul_wide, rem_euclid_fixed, sin};
use mirui::types::Fixed;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropKind {
    PineTree,
    BroadleafTree,
    StoneWall,
    SnowPole,
    StreetLamp,
    Sailboat,
    SeaRock,
    Lighthouse,
    Cactus,
    RoadSign,
    Tumbleweed,
    CityTower,
    MetroTrain,
    CrystalCluster,
    RoadTorch,
    BasaltSpire,
    KelpStalk,
    GlowFish,
    HeavenPagoda,
    Crane,
    SpaceBollard,
    CorkscrewArch,
    Tentacle,
    SporePod,
    BridgePier,
    TunnelPortal,
}

#[derive(Clone, Copy, Debug)]
pub struct WorldProp {
    pub kind: PropKind,
    pub world: WorldId,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub yaw: Fixed,
    pub pitch: Fixed,
    pub roll: Fixed,
    pub scale: Fixed,
    pub variant: u8,
    pub station_s: Fixed,
}

impl Default for WorldProp {
    fn default() -> Self {
        Self {
            kind: PropKind::PineTree,
            world: WorldId::Alpine,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            z: Fixed::ZERO,
            yaw: Fixed::ZERO,
            pitch: Fixed::ZERO,
            roll: Fixed::ZERO,
            scale: Fixed::ONE,
            variant: 0,
            station_s: Fixed::ZERO,
        }
    }
}

/// Deterministically populates visible roadside landmarks & structures (pure `Fixed`, zero alloc).
pub fn collect_visible_props(
    road: &RoadNetwork,
    schedule: &WorldSchedule,
    center_s: Fixed,
    time_s: Fixed,
    out: &mut [WorldProp],
) -> usize {
    if out.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    let s_min = (center_s - fxi(180)).max(road.first_s());
    let s_max = (center_s + fxi(240)).min(road.last_s());

    let start_slot = (s_min / ROAD_STEP_M).to_int();
    let end_slot = (s_max / ROAD_STEP_M).to_int();

    let mut prev_struct = road.sample_at(s_min).structure;

    for slot in start_slot..=end_slot {
        if count >= out.len() {
            break;
        }
        let s = fxi(slot) * 12;
        let smp = road.sample_at(s);
        let right_x = cos(smp.heading);
        let right_z = -sin(smp.heading);
        let h = hash_u32(road.seed ^ (slot as u32).wrapping_mul(0x9e37_79b1));

        if (smp.structure == RoadStructure::Tunnel) != (prev_struct == RoadStructure::Tunnel) {
            push_prop(
                out,
                &mut count,
                WorldProp {
                    kind: PropKind::TunnelPortal,
                    world: smp.world_id,
                    x: smp.x,
                    y: smp.y,
                    z: smp.z,
                    yaw: smp.heading,
                    pitch: Fixed::ZERO,
                    roll: smp.roll,
                    scale: Fixed::ONE,
                    variant: 0,
                    station_s: s,
                },
            );
        }
        prev_struct = smp.structure;

        if smp.structure == RoadStructure::Corkscrew && slot.rem_euclid(2) == 0 {
            push_prop(
                out,
                &mut count,
                WorldProp {
                    kind: PropKind::CorkscrewArch,
                    world: WorldId::UpsideDown,
                    x: smp.x,
                    y: smp.y,
                    z: smp.z,
                    yaw: smp.heading,
                    pitch: Fixed::ZERO,
                    roll: smp.roll,
                    scale: Fixed::ONE,
                    variant: (slot.rem_euclid(4)) as u8,
                    station_s: s,
                },
            );
            continue;
        }

        if smp.structure == RoadStructure::Bridge
            && smp.world_id != WorldId::Space
            && slot.rem_euclid(3) == 0
        {
            push_prop(
                out,
                &mut count,
                WorldProp {
                    kind: PropKind::BridgePier,
                    world: smp.world_id,
                    x: smp.x,
                    y: smp.y,
                    z: smp.z,
                    yaw: smp.heading,
                    pitch: Fixed::ZERO,
                    roll: Fixed::ZERO,
                    scale: clamp(smp.clearance, fxi(5), fxi(28)),
                    variant: 0,
                    station_s: s,
                },
            );
        }

        if smp.structure == RoadStructure::Tunnel {
            continue;
        }

        match smp.world_id {
            WorldId::Alpine => {
                if slot.rem_euclid(3) == 0 && smp.structure != RoadStructure::Bridge {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(14, 10));
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::SnowPole,
                            world: WorldId::Alpine,
                            x: smp.x + mul_wide(right_x, lat),
                            y: smp.y,
                            z: smp.z + mul_wide(right_z, lat),
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: Fixed::ONE,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
                if (h & 3) != 0 {
                    let side = if (h & 4) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(65, 10) + fx((((h >> 4) & 31) as i32) * 9, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    if py > fxi(-12) && py < fxi(34) {
                        push_prop(
                            out,
                            &mut count,
                            WorldProp {
                                kind: PropKind::PineTree,
                                world: WorldId::Alpine,
                                x: px,
                                y: py,
                                z: pz,
                                yaw: fx((((h >> 9) & 15) as i32) * 4, 10),
                                pitch: Fixed::ZERO,
                                roll: Fixed::ZERO,
                                scale: fx(80 + (((h >> 13) & 7) as i32) * 8, 100),
                                variant: ((h >> 16) & 3) as u8,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::Hills => {
                // Dry-stacked stone walls lining farmland lanes + rounded broadleaf oaks.
                if slot.rem_euclid(3) == 0 && smp.structure != RoadStructure::Bridge {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(28, 10));
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::StoneWall,
                            world: WorldId::Hills,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: Fixed::ONE,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
                if (h & 3) != 0 {
                    let side = if (h & 4) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(72, 10) + fx((((h >> 4) & 31) as i32) * 10, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::BroadleafTree,
                            world: WorldId::Hills,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: fx((((h >> 9) & 15) as i32) * 4, 10),
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(88 + (((h >> 13) & 7) as i32) * 8, 100),
                            variant: ((h >> 16) & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::Valley => {
                // Lush river valley broadleaf groves & boulders along the banks.
                if (h & 3) != 0 {
                    let side = if (h & 4) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(68, 10) + fx((((h >> 4) & 31) as i32) * 9, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    if py > fx(8, 10) {
                        push_prop(
                            out,
                            &mut count,
                            WorldProp {
                                kind: if (h & 8) == 0 {
                                    PropKind::BroadleafTree
                                } else {
                                    PropKind::PineTree
                                },
                                world: WorldId::Valley,
                                x: px,
                                y: py,
                                z: pz,
                                yaw: fx((((h >> 9) & 15) as i32) * 4, 10),
                                pitch: Fixed::ZERO,
                                roll: Fixed::ZERO,
                                scale: fx(86 + (((h >> 13) & 7) as i32) * 9, 100),
                                variant: ((h >> 16) & 3) as u8,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::Coast => {
                if slot.rem_euclid(7) == 0 {
                    let dist = fxi(24) + fx((((h >> 4) & 31) as i32) * 11, 10);
                    let px = smp.x + mul_wide(right_x, dist);
                    let pz = smp.z
                        + mul_wide(right_z, dist)
                        + sin(mul_wide(time_s, fx(4, 10)) + s / 50) * 3;
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Sailboat,
                            world: WorldId::Coast,
                            x: px,
                            y: fx(2, 10),
                            z: pz,
                            yaw: smp.heading + fx(35, 100) + sin(time_s / 2 + s) * fx(8, 100),
                            pitch: Fixed::ZERO,
                            roll: sin(time_s + s / 10) * fx(8, 100),
                            scale: Fixed::ONE,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
                if slot.rem_euclid(26) == 5 {
                    let px = smp.x - right_x * 22;
                    let pz = smp.z - right_z * 22;
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(Fixed::ONE);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Lighthouse,
                            world: WorldId::Coast,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(12, 10),
                            variant: 0,
                            station_s: s,
                        },
                    );
                } else if slot.rem_euclid(3) == 1 {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fxi(8 + (((h >> 5) & 15) as i32));
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(-Fixed::HALF);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::SeaRock,
                            world: WorldId::Coast,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: fx(((h & 7) as i32) * 8, 10),
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(9 + (((h >> 8) & 7) as i32), 10),
                            variant: (h & 1) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::Desert => {
                if slot.rem_euclid(11) == 0 {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(32, 10));
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::RoadSign,
                            world: WorldId::Desert,
                            x: smp.x + mul_wide(right_x, lat),
                            y: smp.y,
                            z: smp.z + mul_wide(right_z, lat),
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: Fixed::ONE,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                } else if (h & 3) != 0 {
                    let side = if (h & 2) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fxi(7) + fx((((h >> 4) & 31) as i32) * 9, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Cactus,
                            world: WorldId::Desert,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: fx(((h & 15) as i32) * 4, 10),
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(85 + (((h >> 10) & 7) as i32) * 8, 100),
                            variant: (h & 2) as u8,
                            station_s: s,
                        },
                    );
                }
                if slot.rem_euclid(13) == 4 {
                    let drift =
                        rem_euclid_fixed(mul_wide(time_s, fx(13, 2)) + fx(slot * 31, 10), fxi(34))
                            - fxi(17);
                    let px = smp.x + mul_wide(right_x, drift);
                    let pz = smp.z + mul_wide(right_z, drift);
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(smp.y);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Tumbleweed,
                            world: WorldId::Desert,
                            x: px,
                            y: py + Fixed::HALF + mul_wide(abs(sin(time_s * 5 + s)), fx(35, 100)),
                            z: pz,
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: mul_wide(time_s, fx(9, 2)),
                            scale: Fixed::ONE,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::City => {
                // Warm cantilevered expressway streetlamps every 3 slots on alternating sides.
                if slot.rem_euclid(3) == 0 {
                    let side = if (slot / 3).rem_euclid(2) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(13, 10));
                    let lamp_yaw = if side.is_positive() {
                        smp.heading + PI
                    } else {
                        smp.heading
                    };
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::StreetLamp,
                            world: WorldId::City,
                            x: smp.x + mul_wide(right_x, lat),
                            y: smp.y,
                            z: smp.z + mul_wide(right_z, lat),
                            yaw: lamp_yaw,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: Fixed::ONE,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
                for side in [-Fixed::ONE, Fixed::ONE] {
                    if slot.rem_euclid(2) == 0 {
                        let bh = hash_u32(h ^ if side.is_positive() { 0x1337 } else { 0x7331 });
                        let dist =
                            ROAD_HALF_WIDTH + fxi(14) + fx((((bh >> 4) & 15) as i32) * 14, 10);
                        let lat = mul_wide(side, dist);
                        let px = smp.x + mul_wide(right_x, lat);
                        let pz = smp.z + mul_wide(right_z, lat);
                        let py = shaped_ground_height(road, schedule, px, pz, s);
                        push_prop(
                            out,
                            &mut count,
                            WorldProp {
                                kind: PropKind::CityTower,
                                world: WorldId::City,
                                x: px,
                                y: py,
                                z: pz,
                                yaw: smp.heading,
                                pitch: Fixed::ZERO,
                                roll: Fixed::ZERO,
                                scale: fx(100 + (((bh >> 8) & 7) as i32) * 18, 100),
                                variant: (bh & 3) as u8,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::Cavern => {
                // Warm roadside iron torches + glowing floor crystal clusters.
                if slot.rem_euclid(4) == 0 {
                    let side = if (slot / 4).rem_euclid(2) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(14, 10));
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::RoadTorch,
                            world: WorldId::Cavern,
                            x: smp.x + mul_wide(right_x, lat),
                            y: smp.y,
                            z: smp.z + mul_wide(right_z, lat),
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: Fixed::ONE,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
                if slot.rem_euclid(2) == 1 {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(62, 10) + fx((((h >> 4) & 23) as i32) * 9, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::CrystalCluster,
                            world: WorldId::Cavern,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: fx((((h >> 8) & 15) as i32) * 4, 10),
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(85 + (((h >> 12) & 7) as i32) * 10, 100),
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::Inferno => {
                // Roadside flame braziers + towering jagged volcanic basalt spires.
                if slot.rem_euclid(5) == 0 {
                    let side = if (slot / 5).rem_euclid(2) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(13, 10));
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::RoadTorch,
                            world: WorldId::Inferno,
                            x: smp.x + mul_wide(right_x, lat),
                            y: smp.y,
                            z: smp.z + mul_wide(right_z, lat),
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: Fixed::ONE,
                            variant: 1,
                            station_s: s,
                        },
                    );
                }
                if (h & 3) != 0 {
                    let side = if (h & 2) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(68, 10) + fx((((h >> 4) & 31) as i32) * 9, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    if py > fx(5, 10) {
                        push_prop(
                            out,
                            &mut count,
                            WorldProp {
                                kind: PropKind::BasaltSpire,
                                world: WorldId::Inferno,
                                x: px,
                                y: py,
                                z: pz,
                                yaw: fx((((h >> 8) & 15) as i32) * 4, 10),
                                pitch: Fixed::ZERO,
                                roll: Fixed::ZERO,
                                scale: fx(85 + (((h >> 12) & 7) as i32) * 12, 100),
                                variant: (h & 3) as u8,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::Abyss => {
                // Swaying kelp forests + schools of bioluminescent cyan fish overhead.
                if (h & 3) != 0 {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(55, 10) + fx((((h >> 4) & 23) as i32) * 9, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::KelpStalk,
                            world: WorldId::Abyss,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: fx((((h >> 8) & 7) as i32) * 8, 10),
                            pitch: Fixed::ZERO,
                            roll: mul_wide(sin(time_s + s / 18), fx(12, 100)),
                            scale: fx(85 + (((h >> 12) & 7) as i32) * 10, 100),
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
                if slot.rem_euclid(5) == 2 {
                    let phase = mul_wide(time_s, fx(12, 10)) + s / 24;
                    let side = sin(mul_wide(phase, fx(45, 100))) * 14;
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::GlowFish,
                            world: WorldId::Abyss,
                            x: smp.x + mul_wide(right_x, side),
                            y: smp.y + fx(65, 10) + mul_wide(sin(phase), fx(16, 10)),
                            z: smp.z + mul_wide(right_z, side),
                            yaw: smp.heading + mul_wide(cos(phase), fx(35, 100)),
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(95, 100),
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::Heaven => {
                if slot.rem_euclid(16) == 2 {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let lat = side * 24;
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(smp.y - fxi(4));
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::HeavenPagoda,
                            world: WorldId::Heaven,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: Fixed::ZERO,
                            scale: fx(115, 100),
                            variant: (h & 1) as u8,
                            station_s: s,
                        },
                    );
                }
                if slot.rem_euclid(7) == 3 {
                    let phase = mul_wide(time_s, fx(14, 10)) + s / 25;
                    let side = sin(mul_wide(phase, fx(35, 100))) * 18;
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Crane,
                            world: WorldId::Heaven,
                            x: smp.x + mul_wide(right_x, side),
                            y: smp.y + fx(17, 2) + mul_wide(sin(phase), fx(18, 10)),
                            z: smp.z + mul_wide(right_z, side),
                            yaw: smp.heading + fx(15, 100),
                            pitch: mul_wide(sin(phase * 2), fx(12, 100)),
                            roll: mul_wide(cos(mul_wide(phase, fx(7, 10))), fx(15, 100)),
                            scale: Fixed::ONE,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::Space => {
                // Luminous orbital parapet bollards lining both edges of the floating skyway.
                if slot.rem_euclid(2) == 0 {
                    for side in [-Fixed::ONE, Fixed::ONE] {
                        let lat = mul_wide(side, ROAD_HALF_WIDTH + fx(9, 10));
                        push_prop(
                            out,
                            &mut count,
                            WorldProp {
                                kind: PropKind::SpaceBollard,
                                world: WorldId::Space,
                                x: smp.x + mul_wide(right_x, lat),
                                y: smp.y,
                                z: smp.z + mul_wide(right_z, lat),
                                yaw: smp.heading,
                                pitch: Fixed::ZERO,
                                roll: Fixed::ZERO,
                                scale: Fixed::ONE,
                                variant: 0,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::UpsideDown => {
                if slot.rem_euclid(2) == 0 {
                    let side = if (h & 1) == 0 {
                        Fixed::ONE
                    } else {
                        -Fixed::ONE
                    };
                    let dist = ROAD_HALF_WIDTH + fx(45, 10) + fx((((h >> 4) & 15) as i32) * 7, 10);
                    let lat = mul_wide(side, dist);
                    let px = smp.x + mul_wide(right_x, lat);
                    let pz = smp.z + mul_wide(right_z, lat);
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    let proximity =
                        clamp(Fixed::ONE - abs(s - center_s) / 42, Fixed::ZERO, Fixed::ONE);
                    let bend = -mul_wide(side, fx(18, 100) + mul_wide(proximity, fx(42, 100)))
                        + mul_wide(sin(time_s * 2 + s / 10), fx(1, 10));
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: if (h & 7) == 0 {
                                PropKind::SporePod
                            } else {
                                PropKind::Tentacle
                            },
                            world: WorldId::UpsideDown,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: smp.heading,
                            pitch: Fixed::ZERO,
                            roll: smp.roll + bend,
                            scale: fx(90 + (((h >> 8) & 7) as i32) * 12, 100),
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
        }
    }

    let cur_smp = road.sample_at(center_s);
    if cur_smp.world_id == WorldId::City && count + 3 <= out.len() {
        let phase = rem_euclid_fixed(time_s, fxi(22)) / 22;
        let train_s = center_s + mul_wide(Fixed::ONE - mul_wide(phase, fx(16, 10)), fxi(210));
        if train_s >= s_min && train_s <= s_max {
            for car_i in 0..3 {
                let cs = train_s + fxi(car_i * 14);
                let tsmp = road.sample_at(cs);
                let rx = cos(tsmp.heading);
                let rz = -sin(tsmp.heading);
                let lat = ROAD_HALF_WIDTH + fx(76, 10);
                push_prop(
                    out,
                    &mut count,
                    WorldProp {
                        kind: PropKind::MetroTrain,
                        world: WorldId::City,
                        x: tsmp.x + mul_wide(rx, lat),
                        y: tsmp.y + fx(18, 10),
                        z: tsmp.z + mul_wide(rz, lat),
                        yaw: tsmp.heading + PI,
                        pitch: Fixed::ZERO,
                        roll: Fixed::ZERO,
                        scale: Fixed::ONE,
                        variant: car_i as u8,
                        station_s: cs,
                    },
                );
            }
        }
    }

    count
}

#[inline]
fn push_prop(out: &mut [WorldProp], count: &mut usize, prop: WorldProp) {
    if *count < out.len() {
        out[*count] = prop;
        *count += 1;
    }
}
