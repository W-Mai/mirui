use super::{ROAD_HALF_WIDTH, RoadNetwork, RoadStructure, WorldSchedule, blended_terrain_height};
use crate::math::{abs, smoothstep};

/// Computes earthwork-shaped ground elevation around the engineered roadbed:
/// - Flat roadbed shoulder platform (`|lat| <= ROAD_HALF_WIDTH + 1.5`)
/// - 1:0.8 rock cut slope when road cuts below terrain
/// - 1:1.6 embankment slope when road fills above terrain
/// - Bridges leave the valley untouched below the deck (clamped beneath beam soffit)
/// - Tunnels keep overburden intact above the tunnel arch
pub fn shaped_ground_height(
    road: &RoadNetwork,
    schedule: &WorldSchedule,
    x: f32,
    z: f32,
    hint_s: f32,
) -> f32 {
    let (sample, lat, d2) = road.nearest_sample(x, z, hint_s);
    let raw = blended_terrain_height(road.seed, schedule, x, z, sample.s);

    // Far from corridor -> raw landform untouched.
    if d2 > 42.0 * 42.0 {
        return raw;
    }

    let alat = abs(lat);
    let shoulder = ROAD_HALF_WIDTH + 1.6;
    match sample.structure {
        RoadStructure::Bridge | RoadStructure::Corkscrew => {
            // Beneath a bridge, keep ground cleanly below girder soffit so piers show underneath.
            if alat < shoulder + 6.0 {
                let soffit = sample.y - 2.6;
                raw.min(soffit)
            } else {
                raw
            }
        }
        RoadStructure::Tunnel => {
            // Keep mountain overburden cleanly above tunnel crown.
            if alat < shoulder + 4.0 {
                raw.max(sample.y + 8.5)
            } else {
                raw
            }
        }
        RoadStructure::Ground | RoadStructure::Cut | RoadStructure::Embankment => {
            if alat <= shoulder {
                sample.y - 0.12
            } else {
                let outside = alat - shoulder;
                let max_span = if raw > sample.y {
                    // 1:0.8 rock cut slope
                    ((raw - sample.y) * 0.85).clamp(5.0, 26.0)
                } else {
                    // 1:1.6 embankment fill
                    ((sample.y - raw) * 1.55).clamp(6.0, 30.0)
                };
                let t = smoothstep(0.0, max_span, outside);
                (sample.y - 0.12) * (1.0 - t) + raw * t
            }
        }
    }
}
