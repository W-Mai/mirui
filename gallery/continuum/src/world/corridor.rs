use super::{ROAD_HALF_WIDTH, RoadNetwork, RoadStructure, WorldSchedule, blended_terrain_height};
use crate::math::{abs, clamp, fx, fxi, lerp, mul_wide, smoothstep};
use mirui::types::{Fixed, Fixed64};

/// Computes earthwork-shaped ground elevation around the engineered roadbed (pure `Fixed`).
pub fn shaped_ground_height(
    road: &RoadNetwork,
    schedule: &WorldSchedule,
    x: Fixed,
    z: Fixed,
    hint_s: Fixed,
) -> Fixed {
    let (sample, lat, d2) = road.nearest_sample(x, z, hint_s);
    let raw = blended_terrain_height(road.seed, schedule, x, z, sample.s);

    if d2 > Fixed64::from_int(42 * 42) {
        return raw;
    }

    let alat = abs(lat);
    let shoulder = ROAD_HALF_WIDTH + fx(16, 10);
    match sample.structure {
        RoadStructure::Bridge | RoadStructure::Corkscrew => {
            if alat < shoulder + fxi(6) {
                raw.min(sample.y - fx(26, 10))
            } else {
                raw
            }
        }
        RoadStructure::Tunnel => {
            if alat < shoulder + fxi(4) {
                raw.max(sample.y + fx(85, 10))
            } else {
                raw
            }
        }
        RoadStructure::Ground | RoadStructure::Cut | RoadStructure::Embankment => {
            let bed = sample.y - fx(12, 100);
            if alat <= shoulder {
                bed
            } else {
                let outside = alat - shoulder;
                let max_span = if raw > sample.y {
                    clamp(mul_wide(raw - sample.y, fx(85, 100)), fxi(5), fxi(26))
                } else {
                    clamp(mul_wide(sample.y - raw, fx(155, 100)), fxi(6), fxi(30))
                };
                let t = smoothstep(Fixed::ZERO, max_span, outside);
                lerp(bed, raw, t)
            }
        }
    }
}
