use super::{WorldBlend, WorldId, WorldSchedule};
use crate::math::{abs, fbm2, lerp, ridged_fbm2, sin, smoothstep};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerrainMaterial {
    GroundLow,
    GroundMid,
    GroundHigh,
    Cliff,
    Liquid,
}

/// Deterministic raw landform elevation (meters) for one world at `(x, z)`.
pub fn raw_terrain_height(seed: u32, world: WorldId, x: f32, z: f32) -> f32 {
    let s = seed.wrapping_add((world as u32) * 7919);
    match world {
        WorldId::Alpine => {
            // Broad valley trough meandering gently around x=0, flanked by dramatic ridged alpine peaks.
            let valley_center = sin(z * 0.0022) * 85.0 + sin(z * 0.0057) * 32.0;
            let dist = abs(x - valley_center);
            let valley_wall = smoothstep(26.0, 210.0, dist) * 62.0;
            let ridges = ridged_fbm2(s, x * 0.0042, z * 0.0042, 4) * 58.0;
            let foothills = (fbm2(s ^ 0x221, x * 0.011, z * 0.011, 3) - 0.5) * 18.0;
            let pass_wave = sin(z * 0.0031) * 14.0;
            -10.0
                + valley_wall
                + ridges * (0.35 + smoothstep(18.0, 140.0, dist) * 0.65)
                + foothills
                + pass_wave
        }
        WorldId::Hills => {
            let rolling = (fbm2(s, x * 0.0055, z * 0.0055, 3) - 0.45) * 28.0;
            let knolls = sin(x * 0.014) * sin(z * 0.012) * 6.5;
            4.0 + rolling + knolls
        }
        WorldId::Valley => {
            let river_center = sin(z * 0.003) * 55.0 - 24.0;
            let d = abs(x - river_center);
            let channel = smoothstep(14.0, 48.0, d) * 14.0 - 7.0;
            let slopes = smoothstep(55.0, 180.0, d) * 34.0;
            let detail = (fbm2(s, x * 0.009, z * 0.009, 3) - 0.5) * 8.0;
            channel + slopes + detail
        }
        WorldId::Coast => {
            // Sea on the right (+X > shoreline), rugged coastal cliffs & headlands on the left (-X).
            let shore_x =
                18.0 + sin(z * 0.0026) * 44.0 + (fbm2(s ^ 0x77, z * 0.006, 0.5, 2) - 0.5) * 28.0;
            let inland = shore_x - x;
            if inland < 0.0 {
                // Underwater sloping down cleanly, occasional offshore sea-stack rock.
                let sea_bed = (inland * 0.16).max(-16.0);
                let stack =
                    smoothstep(0.76, 0.88, ridged_fbm2(s ^ 0x555, x * 0.018, z * 0.018, 2)) * 18.0;
                sea_bed + stack
            } else {
                let beach = smoothstep(0.0, 26.0, inland) * 5.0;
                let headland = smoothstep(24.0, 140.0, inland) * 38.0;
                let crag = ridged_fbm2(s, x * 0.0065, z * 0.0065, 3)
                    * 22.0
                    * smoothstep(16.0, 90.0, inland);
                beach + headland + crag
            }
        }
        WorldId::Desert => {
            // Sweeping transverse dunes + occasional flat-topped red-rock mesas.
            let wind_phase = x * 0.022 + z * 0.015 + fbm2(s, x * 0.004, z * 0.004, 2) * 3.2;
            let dune = (1.0 - abs(sin(wind_phase))) * 11.5;
            let macro_swell = (fbm2(s ^ 0x91, x * 0.0038, z * 0.0038, 3) - 0.5) * 22.0;
            let mesa_n = fbm2(s ^ 0x419, x * 0.0048, z * 0.0048, 2);
            let mesa = smoothstep(0.67, 0.72, mesa_n) * 24.0;
            2.0 + dune + macro_swell + mesa
        }
        WorldId::City => {
            // Broad flat metropolis terrace with a canal depression along one side.
            let canal_x = -62.0 + sin(z * 0.002) * 18.0;
            let canal = -smoothstep(24.0, 8.0, abs(x - canal_x)) * 11.0;
            let gentle = (fbm2(s, x * 0.004, z * 0.004, 2) - 0.5) * 4.0;
            2.5 + canal + gentle
        }
        WorldId::Cavern => {
            let floor = (fbm2(s, x * 0.008, z * 0.008, 3) - 0.5) * 16.0;
            let pool = -smoothstep(0.68, 0.80, fbm2(s ^ 0x33, x * 0.007, z * 0.007, 2)) * 12.0;
            -2.0 + floor + pool
        }
        WorldId::Inferno => {
            let lava_river = sin(z * 0.004) * 38.0;
            let bank = smoothstep(16.0, 62.0, abs(x - lava_river)) * 26.0 - 9.0;
            let spires = ridged_fbm2(s, x * 0.009, z * 0.009, 3) * 24.0;
            bank + spires
        }
        WorldId::Abyss => {
            let trench = (fbm2(s, x * 0.006, z * 0.006, 3) - 0.5) * 22.0;
            let seamount = ridged_fbm2(s ^ 0x99, x * 0.005, z * 0.005, 3) * 28.0;
            -6.0 + trench + seamount
        }
        WorldId::Heaven => {
            // Sky-island archipelagos rising cleanly above the cloud sea (liquid_y = -18).
            let island_n = fbm2(s, x * 0.0052, z * 0.0052, 3);
            let island = smoothstep(0.46, 0.64, island_n) * 38.0;
            let terrace = ridged_fbm2(s ^ 0x101, x * 0.009, z * 0.009, 2)
                * 12.0
                * smoothstep(0.5, 0.72, island_n);
            -26.0 + island + terrace
        }
        WorldId::Space => {
            // Sparse asteroid outcrops below a high suspended star-bridge.
            let cluster = smoothstep(0.62, 0.82, fbm2(s, x * 0.007, z * 0.007, 3)) * 32.0;
            -38.0 + cluster
        }
        WorldId::UpsideDown => {
            // Fractured rift terrain with sharp craggy walls and eerie central trench.
            let crags = ridged_fbm2(s, x * 0.0075, z * 0.0075, 4) * 34.0;
            let rift_wall = smoothstep(22.0, 120.0, abs(x)) * 22.0;
            let swell = (fbm2(s ^ 0x666, x * 0.012, z * 0.012, 2) - 0.5) * 10.0;
            -4.0 + crags * 0.55 + rift_wall + swell
        }
    }
}

/// Smoothly blended raw terrain height across world boundaries.
pub fn blended_terrain_height(
    seed: u32,
    schedule: &WorldSchedule,
    x: f32,
    z: f32,
    approx_s: f32,
) -> f32 {
    let blend = schedule.blend_at(approx_s, x);
    let h_a = raw_terrain_height(seed, blend.primary, x, z);
    if blend.t <= 0.001 || blend.primary == blend.secondary {
        return h_a;
    }
    let h_b = raw_terrain_height(seed, blend.secondary, x, z);
    lerp(h_a, h_b, blend.t)
}

/// Classifies surface material from elevation, slope magnitude, and world blend.
pub fn classify_material(y: f32, slope: f32, blend: WorldBlend) -> TerrainMaterial {
    let (liquid_kind, liquid_y, _) = blend.blended_liquid();
    if liquid_kind != super::LiquidKind::None
        && liquid_kind != super::LiquidKind::OceanCeiling
        && y <= liquid_y + 0.15
    {
        return TerrainMaterial::Liquid;
    }
    if slope > 0.72 {
        return TerrainMaterial::Cliff;
    }
    match blend.dominant() {
        WorldId::Alpine => {
            if y > 28.0 {
                TerrainMaterial::GroundHigh
            } else if y > 9.0 {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
        WorldId::Coast => {
            if y < liquid_y + 3.2 {
                TerrainMaterial::GroundLow
            } else if y < 18.0 {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundHigh
            }
        }
        WorldId::Desert => {
            if y > 18.0 {
                TerrainMaterial::GroundHigh
            } else if y > 8.0 {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
        WorldId::Heaven => {
            if y > 6.0 {
                TerrainMaterial::GroundHigh
            } else if y > -4.0 {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
        _ => {
            if y > 14.0 {
                TerrainMaterial::GroundHigh
            } else if y > 2.0 {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
    }
}
