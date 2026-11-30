use super::{
    ROAD_HALF_WIDTH, ROAD_STEP_M, RoadNetwork, RoadStructure, WorldId, WorldSchedule,
    shaped_ground_height,
};
use crate::math::{PI, cos, hash_u32, sin};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropKind {
    PineTree,
    SnowPole,
    Sailboat,
    SeaRock,
    Lighthouse,
    Cactus,
    RoadSign,
    Tumbleweed,
    CityTower,
    MetroTrain,
    HeavenPagoda,
    Crane,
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
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub scale: f32,
    pub variant: u8,
    pub station_s: f32,
}

/// Deterministically populates visible roadside landmarks, structures, and dynamic world props
/// around `center_s` into caller-provided `out` with zero heap allocations.
pub fn collect_visible_props(
    road: &RoadNetwork,
    schedule: &WorldSchedule,
    center_s: f32,
    time_s: f32,
    out: &mut [WorldProp],
) -> usize {
    if out.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    let s_min = (center_s - 48.0).max(road.first_s());
    let s_max = (center_s + 260.0).min(road.last_s());

    let start_slot = (s_min / ROAD_STEP_M) as i32;
    let end_slot = (s_max / ROAD_STEP_M) as i32;

    let mut prev_struct = road.sample_at(s_min).structure;

    for slot in start_slot..=end_slot {
        if count >= out.len() {
            break;
        }
        let s = (slot as f32) * ROAD_STEP_M;
        let smp = road.sample_at(s);
        let right_x = cos(smp.heading);
        let right_z = -sin(smp.heading);
        let h = hash_u32(road.seed ^ (slot as u32).wrapping_mul(0x9e37_79b1));

        // 1. Structural engineering props: Tunnel portals, Bridge piers, Corkscrew red-light arches.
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
                    pitch: 0.0,
                    roll: smp.roll,
                    scale: 1.0,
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
                    pitch: 0.0,
                    roll: smp.roll,
                    scale: 1.0,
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
                    pitch: 0.0,
                    roll: 0.0,
                    scale: smp.clearance.clamp(5.0, 28.0),
                    variant: 0,
                    station_s: s,
                },
            );
        }

        // Skip roadside trees inside tunnels.
        if smp.structure == RoadStructure::Tunnel {
            continue;
        }

        // 2. World-specific landmarks & dynamic scenery.
        match smp.world_id {
            WorldId::Alpine | WorldId::Hills | WorldId::Valley => {
                // Red/white snow poles flanking road shoulders.
                if slot.rem_euclid(3) == 0 && smp.structure != RoadStructure::Bridge {
                    let side = if (h & 1) == 0 { 1.0 } else { -1.0 };
                    let lat = side * (ROAD_HALF_WIDTH + 1.4);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::SnowPole,
                            world: smp.world_id,
                            x: smp.x + right_x * lat,
                            y: smp.y,
                            z: smp.z + right_z * lat,
                            yaw: smp.heading,
                            pitch: 0.0,
                            roll: 0.0,
                            scale: 1.0,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
                // Conifer clusters along slopes.
                if (h & 3) != 0 {
                    let side = if (h & 4) == 0 { 1.0 } else { -1.0 };
                    let dist = ROAD_HALF_WIDTH + 6.5 + ((h >> 4) & 31) as f32 * 0.9;
                    let px = smp.x + right_x * side * dist;
                    let pz = smp.z + right_z * side * dist;
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    if py > -12.0 && py < 34.0 {
                        push_prop(
                            out,
                            &mut count,
                            WorldProp {
                                kind: PropKind::PineTree,
                                world: smp.world_id,
                                x: px,
                                y: py,
                                z: pz,
                                yaw: ((h >> 9) & 15) as f32 * 0.4,
                                pitch: 0.0,
                                roll: 0.0,
                                scale: 0.8 + ((h >> 13) & 7) as f32 * 0.08,
                                variant: ((h >> 16) & 3) as u8,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::Coast => {
                // Offshore sailboats on the sea side (+X).
                if slot.rem_euclid(7) == 0 {
                    let dist = 24.0 + ((h >> 4) & 31) as f32 * 1.1;
                    let px = smp.x + right_x * dist;
                    let pz = smp.z + right_z * dist + sin(time_s * 0.4 + s * 0.02) * 3.0;
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Sailboat,
                            world: WorldId::Coast,
                            x: px,
                            y: 0.2,
                            z: pz,
                            yaw: smp.heading + 0.35 + sin(time_s * 0.6 + s) * 0.08,
                            pitch: 0.0,
                            roll: sin(time_s * 1.3 + s * 0.1) * 0.08,
                            scale: 1.0,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
                // Coastal lighthouse on headlands every ~360 m, or sea rocks.
                if slot.rem_euclid(26) == 5 {
                    let px = smp.x - right_x * 22.0;
                    let pz = smp.z - right_z * 22.0;
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(1.0);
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
                            pitch: 0.0,
                            roll: 0.0,
                            scale: 1.2,
                            variant: 0,
                            station_s: s,
                        },
                    );
                } else if slot.rem_euclid(3) == 1 {
                    let side = if (h & 1) == 0 { 1.0 } else { -1.0 };
                    let dist = ROAD_HALF_WIDTH + 8.0 + ((h >> 5) & 15) as f32;
                    let px = smp.x + right_x * side * dist;
                    let pz = smp.z + right_z * side * dist;
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(-0.5);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::SeaRock,
                            world: WorldId::Coast,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: (h & 7) as f32 * 0.8,
                            pitch: 0.0,
                            roll: 0.0,
                            scale: 0.9 + ((h >> 8) & 7) as f32 * 0.1,
                            variant: (h & 1) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::Desert => {
                if slot.rem_euclid(11) == 0 {
                    let side = if (h & 1) == 0 { 1.0 } else { -1.0 };
                    let lat = side * (ROAD_HALF_WIDTH + 3.2);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::RoadSign,
                            world: WorldId::Desert,
                            x: smp.x + right_x * lat,
                            y: smp.y,
                            z: smp.z + right_z * lat,
                            yaw: smp.heading,
                            pitch: 0.0,
                            roll: 0.0,
                            scale: 1.0,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                } else if (h & 3) != 0 {
                    let side = if (h & 2) == 0 { 1.0 } else { -1.0 };
                    let dist = ROAD_HALF_WIDTH + 7.0 + ((h >> 4) & 31) as f32 * 0.9;
                    let px = smp.x + right_x * side * dist;
                    let pz = smp.z + right_z * side * dist;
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
                            yaw: (h & 15) as f32 * 0.4,
                            pitch: 0.0,
                            roll: 0.0,
                            scale: 0.85 + ((h >> 10) & 7) as f32 * 0.08,
                            variant: (h & 2) as u8,
                            station_s: s,
                        },
                    );
                }
                // Rolling tumbleweed blowing across the highway!
                if slot.rem_euclid(13) == 4 {
                    let drift = ((time_s * 6.5 + (slot as f32) * 3.1) % 34.0) - 17.0;
                    let px = smp.x + right_x * drift;
                    let pz = smp.z + right_z * drift;
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(smp.y);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Tumbleweed,
                            world: WorldId::Desert,
                            x: px,
                            y: py + 0.5 + (sin(time_s * 5.0 + s) * 0.35).abs(),
                            z: pz,
                            yaw: smp.heading,
                            pitch: 0.0,
                            roll: time_s * 4.5,
                            scale: 1.0,
                            variant: 0,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::City => {
                // Lit skyline towers flanking both sides of the elevated viaduct.
                for side in [-1.0_f32, 1.0_f32] {
                    if slot.rem_euclid(2) == 0 {
                        let bh = hash_u32(h ^ if side > 0.0 { 0x1337 } else { 0x7331 });
                        let dist = ROAD_HALF_WIDTH + 14.0 + ((bh >> 4) & 15) as f32 * 1.4;
                        let px = smp.x + right_x * side * dist;
                        let pz = smp.z + right_z * side * dist;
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
                                pitch: 0.0,
                                roll: 0.0,
                                scale: 1.0 + ((bh >> 8) & 7) as f32 * 0.18,
                                variant: (bh & 3) as u8,
                                station_s: s,
                            },
                        );
                    }
                }
            }
            WorldId::Heaven | WorldId::Space => {
                // Floating island pagoda/temple & gliding crane flocks above the cloud sea.
                if slot.rem_euclid(16) == 2 {
                    let side = if (h & 1) == 0 { 1.0 } else { -1.0 };
                    let px = smp.x + right_x * side * 24.0;
                    let pz = smp.z + right_z * side * 24.0;
                    let py = shaped_ground_height(road, schedule, px, pz, s).max(smp.y - 4.0);
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::HeavenPagoda,
                            world: smp.world_id,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: smp.heading,
                            pitch: 0.0,
                            roll: 0.0,
                            scale: 1.15,
                            variant: (h & 1) as u8,
                            station_s: s,
                        },
                    );
                }
                if slot.rem_euclid(7) == 3 {
                    let phase = time_s * 1.4 + s * 0.04;
                    let side = sin(phase * 0.35) * 18.0;
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: PropKind::Crane,
                            world: smp.world_id,
                            x: smp.x + right_x * side,
                            y: smp.y + 8.5 + sin(phase) * 1.8,
                            z: smp.z + right_z * side,
                            yaw: smp.heading + 0.15,
                            pitch: sin(phase * 2.0) * 0.12,
                            roll: cos(phase * 0.7) * 0.15,
                            scale: 1.0,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
            WorldId::UpsideDown | WorldId::Inferno | WorldId::Cavern | WorldId::Abyss => {
                // Eerie bending tentacles & glowing spore pods flanking the inverted road!
                if slot.rem_euclid(2) == 0 {
                    let side = if (h & 1) == 0 { 1.0 } else { -1.0 };
                    let dist = ROAD_HALF_WIDTH + 4.5 + ((h >> 4) & 15) as f32 * 0.7;
                    let px = smp.x + right_x * side * dist;
                    let pz = smp.z + right_z * side * dist;
                    let py = shaped_ground_height(road, schedule, px, pz, s);
                    let proximity = (1.0 - ((s - center_s).abs() / 42.0)).clamp(0.0, 1.0);
                    // Tentacles bend menacingly inward toward the car as it approaches!
                    let bend =
                        -side * (0.18 + proximity * 0.42) + sin(time_s * 2.2 + s * 0.1) * 0.1;
                    push_prop(
                        out,
                        &mut count,
                        WorldProp {
                            kind: if (h & 7) == 0 {
                                PropKind::SporePod
                            } else {
                                PropKind::Tentacle
                            },
                            world: smp.world_id,
                            x: px,
                            y: py,
                            z: pz,
                            yaw: smp.heading,
                            pitch: 0.0,
                            roll: smp.roll + bend,
                            scale: 0.9 + ((h >> 8) & 7) as f32 * 0.12,
                            variant: (h & 3) as u8,
                            station_s: s,
                        },
                    );
                }
            }
        }
    }

    // 3. Oncoming elevated metro train in City world (passes every ~22 seconds along parallel viaduct).
    let cur_smp = road.sample_at(center_s);
    if cur_smp.world_id == WorldId::City && count + 3 <= out.len() {
        let cycle = 22.0;
        let phase = (time_s % cycle) / cycle;
        let train_s = center_s + (1.0 - phase * 1.6) * 210.0;
        if train_s >= s_min && train_s <= s_max {
            for car_i in 0..3 {
                let cs = train_s + (car_i as f32) * 14.0;
                let tsmp = road.sample_at(cs);
                let rx = cos(tsmp.heading);
                let rz = -sin(tsmp.heading);
                let lat = ROAD_HALF_WIDTH + 7.6;
                push_prop(
                    out,
                    &mut count,
                    WorldProp {
                        kind: PropKind::MetroTrain,
                        world: WorldId::City,
                        x: tsmp.x + rx * lat,
                        y: tsmp.y + 1.8,
                        z: tsmp.z + rz * lat,
                        yaw: tsmp.heading + PI,
                        pitch: 0.0,
                        roll: 0.0,
                        scale: 1.0,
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
