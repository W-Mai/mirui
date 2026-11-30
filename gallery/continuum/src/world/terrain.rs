use super::{WorldBlend, WorldId, WorldSchedule};
use crate::math::{abs, fbm2, fx, fxi, lerp, mul_wide, ridged_fbm2, sin, smoothstep};
use mirui::types::Fixed;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerrainMaterial {
    GroundLow,
    GroundMid,
    GroundHigh,
    Cliff,
    Liquid,
}

/// Deterministic raw landform elevation (meters) in pure `Fixed` arithmetic.
pub fn raw_terrain_height(seed: u32, world: WorldId, x: Fixed, z: Fixed) -> Fixed {
    let s = seed.wrapping_add((world as u32) * 7919);
    match world {
        WorldId::Alpine => {
            let valley_center = sin(z / 450) * 85 + sin(z / 175) * 32;
            let dist = abs(x - valley_center);
            let valley_wall = smoothstep(fxi(26), fxi(210), dist) * 62;
            let ridges = ridged_fbm2(s, x / 238, z / 238, 4) * 58;
            let foothills = (fbm2(s ^ 0x221, x / 90, z / 90, 3) - Fixed::HALF) * 18;
            let pass_wave = sin(z / 320) * 14;
            let ridge_weight =
                fx(35, 100) + mul_wide(smoothstep(fxi(18), fxi(140), dist), fx(65, 100));
            fxi(-10) + valley_wall + mul_wide(ridges, ridge_weight) + foothills + pass_wave
        }
        WorldId::Hills => {
            let rolling = (fbm2(s, x / 170, z / 170, 4) - fx(44, 100)) * 32;
            let knolls = mul_wide(sin(x / 78), sin(z / 92)) * fx(15, 2);
            let ridge_accent = smoothstep(
                fx(55, 100),
                fx(88, 100),
                ridged_fbm2(s ^ 0x411, x / 145, z / 145, 2),
            ) * 14;
            fxi(5) + rolling + knolls + ridge_accent
        }
        WorldId::Valley => {
            let river_center = sin(z / 310) * 58 - fxi(26) + sin(z / 135) * 14;
            let d = abs(x - river_center);
            // Flat valley floor with carved meandering river channel and flanking green hills.
            let channel = smoothstep(fxi(12), fxi(34), d) * 12 - fxi(6);
            let slopes = smoothstep(fxi(48), fxi(168), d) * 42;
            let detail = (fbm2(s, x / 108, z / 108, 3) - Fixed::HALF) * 9;
            channel + slopes + detail
        }
        WorldId::Coast => {
            let shore_x = fxi(18)
                + sin(z / 385) * 44
                + (fbm2(s ^ 0x77, z / 166, Fixed::HALF, 2) - Fixed::HALF) * 28;
            let inland = shore_x - x;
            if inland < Fixed::ZERO {
                let sea_bed = (inland * fx(16, 100)).max(fxi(-16));
                let stack = smoothstep(
                    fx(76, 100),
                    fx(88, 100),
                    ridged_fbm2(s ^ 0x555, x / 56, z / 56, 2),
                ) * 18;
                sea_bed + stack
            } else {
                let beach = smoothstep(Fixed::ZERO, fxi(26), inland) * 5;
                let headland = smoothstep(fxi(24), fxi(140), inland) * 38;
                let crag = mul_wide(
                    ridged_fbm2(s, x / 154, z / 154, 3) * 22,
                    smoothstep(fxi(16), fxi(90), inland),
                );
                beach + headland + crag
            }
        }
        WorldId::Desert => {
            let wind_phase = x / 45 + z / 66 + fbm2(s, x / 250, z / 250, 2) * fx(16, 5);
            let dune = (Fixed::ONE - abs(sin(wind_phase))) * fx(23, 2);
            let macro_swell = (fbm2(s ^ 0x91, x / 260, z / 260, 3) - Fixed::HALF) * 22;
            let mesa_n = fbm2(s ^ 0x419, x / 208, z / 208, 2);
            let mesa = smoothstep(fx(67, 100), fx(72, 100), mesa_n) * 24;
            fxi(2) + dune + macro_swell + mesa
        }
        WorldId::City => {
            let canal_x = fxi(-62) + sin(z / 500) * 18;
            let canal = -smoothstep(fxi(24), fxi(8), abs(x - canal_x)) * 11;
            let gentle = (fbm2(s, x / 250, z / 250, 2) - Fixed::HALF) * 4;
            fx(5, 2) + canal + gentle
        }
        WorldId::Cavern => {
            let floor = (fbm2(s, x / 118, z / 118, 3) - Fixed::HALF) * 18;
            let mound = ridged_fbm2(s ^ 0x992, x / 96, z / 96, 2) * 16;
            // Dramatic cavern stone columns standing from floor toward vault roof.
            let pillar =
                smoothstep(fx(72, 100), fx(80, 100), fbm2(s ^ 0x993, x / 84, z / 84, 2)) * 58;
            let pool = -smoothstep(
                fx(68, 100),
                fx(80, 100),
                fbm2(s ^ 0x33, x / 142, z / 142, 2),
            ) * 12;
            (fxi(-3) + floor + mound + pool).max(pillar - fxi(4))
        }
        WorldId::Inferno => {
            let lava_river = sin(z / 225) * 42 + sin(z / 96) * 12;
            let d = abs(x - lava_river);
            let bank = smoothstep(fxi(13), fxi(48), d) * 24 - fxi(6);
            let spires = ridged_fbm2(s, x / 98, z / 98, 4) * 32;
            let plateau_w = smoothstep(fxi(18), fxi(56), d);
            bank + mul_wide(spires, plateau_w)
        }
        WorldId::Abyss => {
            let trench = (fbm2(s, x / 158, z / 158, 3) - Fixed::HALF) * 18;
            let ridges = smoothstep(
                fx(52, 100),
                fx(86, 100),
                ridged_fbm2(s ^ 0x99, x / 124, z / 124, 3),
            ) * 30;
            let seamount = smoothstep(
                fx(62, 100),
                fx(88, 100),
                fbm2(s ^ 0x77c, x / 220, z / 220, 2),
            ) * 34;
            fxi(-7) + trench + ridges + seamount
        }
        WorldId::Heaven => {
            let island_n = fbm2(s, x / 192, z / 192, 3);
            let island = smoothstep(fx(46, 100), fx(64, 100), island_n) * 38;
            let terrace = mul_wide(
                ridged_fbm2(s ^ 0x101, x / 111, z / 111, 2) * 12,
                smoothstep(Fixed::HALF, fx(72, 100), island_n),
            );
            fxi(-26) + island + terrace
        }
        WorldId::Space => {
            // Land has fallen away far below the planetary cloud deck; only the floating road remains.
            fxi(-92)
        }
        WorldId::UpsideDown => {
            let crags = ridged_fbm2(s, x / 133, z / 133, 4) * 34;
            let rift_wall = smoothstep(fxi(22), fxi(120), abs(x)) * 22;
            let swell = (fbm2(s ^ 0x666, x / 84, z / 84, 2) - Fixed::HALF) * 10;
            fxi(-4) + mul_wide(crags, fx(55, 100)) + rift_wall + swell
        }
    }
}

/// Smoothly blended raw terrain height across world boundaries.
pub fn blended_terrain_height(
    seed: u32,
    schedule: &WorldSchedule,
    x: Fixed,
    z: Fixed,
    approx_s: Fixed,
) -> Fixed {
    let blend = schedule.blend_at(approx_s, x);
    let h_a = raw_terrain_height(seed, blend.primary, x, z);
    if blend.t <= fx(1, 256) || blend.primary == blend.secondary {
        return h_a;
    }
    let h_b = raw_terrain_height(seed, blend.secondary, x, z);
    lerp(h_a, h_b, blend.t)
}

/// Classifies surface material from elevation, slope magnitude, and world blend.
pub fn classify_material(y: Fixed, slope: Fixed, blend: WorldBlend) -> TerrainMaterial {
    let (liquid_kind, liquid_y, _) = blend.blended_liquid();
    if liquid_kind != super::LiquidKind::None
        && liquid_kind != super::LiquidKind::OceanCeiling
        && y <= liquid_y + fx(15, 100)
    {
        return TerrainMaterial::Liquid;
    }
    if slope > fx(72, 100) {
        return TerrainMaterial::Cliff;
    }
    match blend.dominant() {
        WorldId::Alpine => {
            if y > fxi(28) {
                TerrainMaterial::GroundHigh
            } else if y > fxi(9) {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
        WorldId::Coast => {
            if y < liquid_y + fx(32, 10) {
                TerrainMaterial::GroundLow
            } else if y < fxi(18) {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundHigh
            }
        }
        WorldId::Desert => {
            if y > fxi(18) {
                TerrainMaterial::GroundHigh
            } else if y > fxi(8) {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
        WorldId::Heaven => {
            if y > fxi(6) {
                TerrainMaterial::GroundHigh
            } else if y > fxi(-4) {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
        _ => {
            if y > fxi(14) {
                TerrainMaterial::GroundHigh
            } else if y > fxi(2) {
                TerrainMaterial::GroundMid
            } else {
                TerrainMaterial::GroundLow
            }
        }
    }
}
