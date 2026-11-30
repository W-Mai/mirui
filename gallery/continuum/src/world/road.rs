use super::{LiquidKind, WorldId, WorldSchedule, blended_terrain_height};
use crate::math::{
    PI, TAU, abs, atan2, clamp, cos, dist2_wide, div_wide, fx, fxi, lerp, lerp_angle, mul_wide,
    rem_euclid_fixed, sin, smoothstep, wrap_angle,
};
use alloc::vec::Vec;
use mirui::types::{Fixed, Fixed64};

pub const ROAD_STEP_M: Fixed = fxi(12);
pub const ROAD_RING_CAP: usize = 512;
pub const ROAD_HALF_WIDTH: Fixed = fx(54, 10);
pub const MAX_GRADE: Fixed = fx(95, 1000);
pub const BRIDGE_MIN_CLEARANCE: Fixed = fx(62, 10);
pub const TUNNEL_MIN_COVER: Fixed = fxi(14);
pub const CORKSCREW_LEN_M: Fixed = fxi(260);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RoadStructure {
    #[default]
    Ground,
    Cut,
    Embankment,
    Bridge,
    Tunnel,
    Corkscrew,
}

#[derive(Clone, Copy, Debug)]
pub struct RoadSample {
    pub s: Fixed,
    pub x: Fixed,
    pub z: Fixed,
    pub ground_y: Fixed,
    pub y: Fixed,
    pub heading: Fixed,
    pub grade: Fixed,
    pub curvature: Fixed,
    pub roll: Fixed,
    pub clearance: Fixed,
    pub structure: RoadStructure,
    pub is_switchback: bool,
    pub world_id: WorldId,
}

impl Default for RoadSample {
    fn default() -> Self {
        Self {
            s: Fixed::ZERO,
            x: Fixed::ZERO,
            z: Fixed::ZERO,
            ground_y: Fixed::ZERO,
            y: Fixed::ZERO,
            heading: Fixed::ZERO,
            grade: Fixed::ZERO,
            curvature: Fixed::ZERO,
            roll: Fixed::ZERO,
            clearance: Fixed::ZERO,
            structure: RoadStructure::Ground,
            is_switchback: false,
            world_id: WorldId::Alpine,
        }
    }
}

/// Optional live route anchor placed in Surveyor Mode.
#[derive(Clone, Copy, Debug, Default)]
pub struct SurveyorPin {
    pub active: bool,
    pub x: Fixed,
    pub z: Fixed,
    pub force_tunnel_or_bridge: bool,
}

/// Single-source-of-truth engineered road ring buffer (pure fixed-point, zero per-frame alloc).
pub struct RoadNetwork {
    samples: Vec<RoadSample>,
    start_index: usize,
    head_idx: usize,
    len: usize,
    pub seed: u32,
    pub surveyor_pin: SurveyorPin,
    switchback_cooldown: Fixed,
    switchback_dir: Fixed,
}

impl RoadNetwork {
    pub fn new(seed: u32, schedule: &WorldSchedule) -> Self {
        let mut samples = Vec::new();
        samples.reserve_exact(ROAD_RING_CAP);
        samples.resize(ROAD_RING_CAP, RoadSample::default());

        let mut net = Self {
            samples,
            start_index: 0,
            head_idx: 0,
            len: 0,
            seed,
            surveyor_pin: SurveyorPin::default(),
            switchback_cooldown: Fixed::ZERO,
            switchback_dir: Fixed::ONE,
        };
        net.reset_at(Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, schedule);
        net
    }

    pub fn reset_at(&mut self, start_s: Fixed, x: Fixed, z: Fixed, schedule: &WorldSchedule) {
        let base_index = (start_s.max(Fixed::ZERO) / ROAD_STEP_M).to_int().max(0) as usize;
        self.start_index = base_index;
        self.head_idx = 0;
        self.len = 0;
        self.switchback_cooldown = Fixed::ZERO;

        let s0 = fxi(base_index as i32) * 12;
        let blend = schedule.blend_at(s0, x);
        let gy = blended_terrain_height(self.seed, schedule, x, z, s0);
        let y = initial_road_elevation(gy, blend);
        let roll = corkscrew_roll_at(s0, schedule);
        let first = RoadSample {
            s: s0,
            x,
            z,
            ground_y: gy,
            y,
            heading: Fixed::ZERO,
            grade: Fixed::ZERO,
            curvature: Fixed::ZERO,
            roll,
            clearance: y - gy,
            structure: classify_structure(y - gy, blend, roll),
            is_switchback: false,
            world_id: blend.dominant(),
        };
        self.push_sample(first);
        self.ensure_ahead(s0, schedule);
    }

    pub fn first_s(&self) -> Fixed {
        fxi(self.start_index as i32) * 12
    }

    pub fn last_s(&self) -> Fixed {
        if self.len == 0 {
            self.first_s()
        } else {
            fxi((self.start_index + self.len - 1) as i32) * 12
        }
    }

    #[inline]
    fn get_by_offset(&self, offset: usize) -> &RoadSample {
        let slot = (self.head_idx + offset) % ROAD_RING_CAP;
        &self.samples[slot]
    }

    #[inline]
    fn get_by_offset_mut(&mut self, offset: usize) -> &mut RoadSample {
        let slot = (self.head_idx + offset) % ROAD_RING_CAP;
        &mut self.samples[slot]
    }

    fn push_sample(&mut self, sample: RoadSample) {
        if self.len < ROAD_RING_CAP {
            let slot = (self.head_idx + self.len) % ROAD_RING_CAP;
            self.samples[slot] = sample;
            self.len += 1;
        } else {
            self.samples[self.head_idx] = sample;
            self.head_idx = (self.head_idx + 1) % ROAD_RING_CAP;
            self.start_index += 1;
        }
    }

    pub fn reroute_from(&mut self, cut_s: Fixed, schedule: &WorldSchedule) {
        if self.len < 4 {
            return;
        }
        let min_idx = self.start_index + 2;
        let target_index =
            ((cut_s.max(Fixed::ZERO) / ROAD_STEP_M).to_int().max(0) as usize).max(min_idx);
        if target_index < self.start_index + self.len {
            self.len = (target_index - self.start_index + 1).max(2);
        }
        self.ensure_ahead(cut_s, schedule);
    }

    pub fn ensure_ahead(&mut self, current_s: Fixed, schedule: &WorldSchedule) {
        let target_s = current_s + fxi(2_800);
        let mut steps = 0usize;
        while self.last_s() < target_s && steps < ROAD_RING_CAP {
            self.advance_one(schedule);
            steps += 1;
        }
    }

    fn advance_one(&mut self, schedule: &WorldSchedule) {
        let prev = *self.get_by_offset(self.len - 1);
        let next_s = prev.s + ROAD_STEP_M;
        let roll = corkscrew_roll_at(next_s, schedule);
        let in_corkscrew = is_in_corkscrew_twist(next_s, schedule);
        let blend = schedule.blend_at(next_s, prev.x);

        let (next_heading, is_switchback) = if in_corkscrew {
            let target_h = clamp(-prev.x / 250, fx(-18, 100), fx(18, 100));
            (lerp_angle(prev.heading, target_h, fx(22, 100)), false)
        } else {
            self.choose_horizontal_heading(prev, next_s, schedule)
        };

        let curvature = wrap_angle(next_heading - prev.heading) / 12;
        let nx = prev.x + sin(next_heading) * 12;
        let nz = prev.z + cos(next_heading) * 12;
        let ground_y = blended_terrain_height(self.seed, schedule, nx, nz, next_s);

        let mut target_y = self.desired_elevation(nx, nz, ground_y, blend, in_corkscrew);

        let spec = blend.dominant().spec();
        if !in_corkscrew && abs(curvature) < fx(1, 100) && spec.crest_intensity > fx(1, 10) {
            let phase = div_wide(rem_euclid_fixed(next_s, fxi(540)), fxi(540));
            if phase > fx(52, 100) && phase < fx(88, 100) {
                let local = div_wide(phase - fx(52, 100), fx(36, 100));
                let env = sin(mul_wide(local, PI));
                let roller = mul_wide(
                    mul_wide(sin(mul_wide(local, TAU) * 3), fx(28, 10)),
                    mul_wide(spec.crest_intensity, env),
                );
                target_y += roller;
            }
        }

        let max_dy = mul_wide(MAX_GRADE, ROAD_STEP_M);
        let desired_dy = clamp(target_y - prev.y, -max_dy, max_dy);
        let prev_dy = mul_wide(prev.grade, ROAD_STEP_M);
        let smoothed_dy = clamp(lerp(prev_dy, desired_dy, fx(38, 100)), -max_dy, max_dy);
        let mut y = prev.y + smoothed_dy;

        let (liquid_kind, liquid_y, clearance_req) = blend.blended_liquid();
        if liquid_kind != LiquidKind::None && liquid_kind != LiquidKind::OceanCeiling {
            let min_bridge_y = liquid_y + clearance_req;
            if ground_y < liquid_y + fx(3, 2) && y < min_bridge_y {
                y = (prev.y + max_dy).min(min_bridge_y);
            }
        }

        if blend.dominant() == WorldId::City && blend.t < Fixed::HALF {
            let city_deck = ground_y + fx(21, 2);
            if y < city_deck {
                y = (prev.y + max_dy).min(city_deck);
            }
        }

        let grade = (y - prev.y) / 12;
        let clearance = y - ground_y;
        let structure = if in_corkscrew {
            RoadStructure::Corkscrew
        } else {
            classify_structure(clearance, blend, roll)
        };

        if self.surveyor_pin.active {
            let d2 = dist2_wide(self.surveyor_pin.x - nx, self.surveyor_pin.z - nz);
            if d2 < Fixed64::from_int(48 * 48) || nz > self.surveyor_pin.z + fxi(40) {
                self.surveyor_pin.active = false;
            }
        }

        self.push_sample(RoadSample {
            s: next_s,
            x: nx,
            z: nz,
            ground_y,
            y,
            heading: next_heading,
            grade,
            curvature,
            roll,
            clearance,
            structure,
            is_switchback,
            world_id: blend.dominant(),
        });

        if self.len >= 4 && !in_corkscrew {
            let i_mid = self.len - 2;
            let a = self.get_by_offset(i_mid - 1).y;
            let b = self.get_by_offset(i_mid).y;
            let c = self.get_by_offset(i_mid + 1).y;
            let smooth_y = a / 5 + (b * 3) / 5 + c / 5;
            let mid = self.get_by_offset_mut(i_mid);
            if mid.structure != RoadStructure::Bridge {
                mid.y = smooth_y;
                mid.clearance = mid.y - mid.ground_y;
            }
        }
    }

    fn choose_horizontal_heading(
        &mut self,
        prev: RoadSample,
        next_s: Fixed,
        schedule: &WorldSchedule,
    ) -> (Fixed, bool) {
        self.switchback_cooldown = (self.switchback_cooldown - ROAD_STEP_M).max(Fixed::ZERO);
        let ahead_x = prev.x + sin(prev.heading) * 60;
        let ahead_z = prev.z + cos(prev.heading) * 60;
        let ahead_gy =
            blended_terrain_height(self.seed, schedule, ahead_x, ahead_z, next_s + fxi(60));
        let raw_slope = abs(ahead_gy - prev.y) / 60;

        if raw_slope > fx(24, 100)
            && self.switchback_cooldown <= Fixed::ZERO
            && !self.surveyor_pin.active
            && prev.world_id == WorldId::Alpine
        {
            self.switchback_cooldown = fxi(210);
            self.switchback_dir = -self.switchback_dir;
            let hairpin = clamp(
                prev.heading + mul_wide(self.switchback_dir, fx(34, 100)),
                fx(-92, 100),
                fx(92, 100),
            );
            return (hairpin, true);
        }

        let mut best_heading = prev.heading;
        let mut best_cost = Fixed::MAX;

        for slot in -6..=6 {
            let delta = fx(slot * 42, 1000);
            let cand_h = clamp(prev.heading + delta, fx(-95, 100), fx(95, 100));
            let mut cost = mul_wide(delta, delta) * 26;
            let mut cx = prev.x;
            let mut cz = prev.z;
            let mut cy = prev.y;
            let step_dx = sin(cand_h) * 30;
            let step_dz = cos(cand_h) * 30;

            for step in 1..=3 {
                cx += step_dx;
                cz += step_dz;
                let s_probe = next_s + fxi(step * 30);
                let blend = schedule.blend_at(s_probe, cx);
                let gy = blended_terrain_height(self.seed, schedule, cx, cz, s_probe);
                let climb = abs(gy - cy);
                cost += mul_wide(climb, fx(145, 100));
                let (liq, liq_y, _) = blend.blended_liquid();
                if liq != LiquidKind::None && liq != LiquidKind::OceanCeiling && gy < liq_y {
                    cost += mul_wide(liq_y - gy, fx(5, 2)) + fxi(14);
                }
                cost += abs(cx) / 56;
                if self.surveyor_pin.active {
                    let dx = self.surveyor_pin.x - cx;
                    let dz = self.surveyor_pin.z - cz;
                    if dz > fxi(-15) {
                        let desired_h = atan2(dx, dz.max(fxi(12)));
                        let err = abs(wrap_angle(cand_h - desired_h));
                        cost += err * 85;
                    }
                }
                cy = lerp(cy, gy, fx(4, 10));
            }

            if cost < best_cost {
                best_cost = cost;
                best_heading = cand_h;
            }
        }

        let turn = abs(wrap_angle(best_heading - prev.heading));
        (best_heading, turn > fx(19, 100))
    }

    fn desired_elevation(
        &self,
        x: Fixed,
        z: Fixed,
        ground_y: Fixed,
        blend: super::WorldBlend,
        in_corkscrew: bool,
    ) -> Fixed {
        if in_corkscrew {
            return ground_y.max(fxi(12));
        }
        let (liq, liq_y, clearance_req) = blend.blended_liquid();
        let mut target = ground_y + fx(6, 10);
        if liq != LiquidKind::None && liq != LiquidKind::OceanCeiling {
            let bridge_floor = liq_y + clearance_req;
            if ground_y < liq_y + fxi(2) {
                target = target.max(bridge_floor);
            }
        }
        if self.surveyor_pin.active && self.surveyor_pin.force_tunnel_or_bridge {
            let dz = abs(self.surveyor_pin.z - z);
            let dx = abs(self.surveyor_pin.x - x);
            if dz < fxi(140) && dx < fxi(90) {
                target = target.min(ground_y - fxi(16)).max(liq_y + clearance_req);
            }
        }
        target
    }

    pub fn sample_at(&self, s: Fixed) -> RoadSample {
        if self.len == 0 {
            return RoadSample::default();
        }
        let clamped_s = clamp(s, self.first_s(), self.last_s());
        let rel = (clamped_s - self.first_s()) / 12;
        let idx0 = (rel.floor().to_int().max(0) as usize).min(self.len - 1);
        let idx1 = (idx0 + 1).min(self.len - 1);
        let t = clamp(rel - fxi(idx0 as i32), Fixed::ZERO, Fixed::ONE);
        let a = *self.get_by_offset(idx0);
        let b = *self.get_by_offset(idx1);
        if idx0 == idx1 {
            return a;
        }
        RoadSample {
            s: lerp(a.s, b.s, t),
            x: lerp(a.x, b.x, t),
            z: lerp(a.z, b.z, t),
            ground_y: lerp(a.ground_y, b.ground_y, t),
            y: lerp(a.y, b.y, t),
            heading: lerp_angle(a.heading, b.heading, t),
            grade: lerp(a.grade, b.grade, t),
            curvature: lerp(a.curvature, b.curvature, t),
            roll: lerp(a.roll, b.roll, t),
            clearance: lerp(a.clearance, b.clearance, t),
            structure: if t < Fixed::HALF {
                a.structure
            } else {
                b.structure
            },
            is_switchback: a.is_switchback || b.is_switchback,
            world_id: if t < Fixed::HALF {
                a.world_id
            } else {
                b.world_id
            },
        }
    }

    /// Returns `(sample, signed_lateral_offset, squared_distance_wide)`.
    pub fn nearest_sample(
        &self,
        x: Fixed,
        z: Fixed,
        hint_s: Fixed,
    ) -> (RoadSample, Fixed, Fixed64) {
        if self.len == 0 {
            return (RoadSample::default(), Fixed::ZERO, Fixed64::ZERO);
        }
        let center_offset = ((hint_s - self.first_s()) / 12)
            .to_int()
            .clamp(0, (self.len - 1) as i32) as usize;
        let lo = center_offset.saturating_sub(28);
        let hi = (center_offset + 36).min(self.len - 1);

        let mut best_idx = center_offset;
        let mut best_d2 = Fixed64::from_int(i64::MAX / 256);
        for i in lo..=hi {
            let smp = self.get_by_offset(i);
            let d2 = dist2_wide(x - smp.x, z - smp.z);
            if d2 < best_d2 {
                best_d2 = d2;
                best_idx = i;
            }
        }
        let smp = *self.get_by_offset(best_idx);
        let dx = x - smp.x;
        let dz = z - smp.z;
        let along = mul_wide(dx, sin(smp.heading)) + mul_wide(dz, cos(smp.heading));
        let refined = self.sample_at(smp.s + clamp(along, -ROAD_STEP_M, ROAD_STEP_M));
        let rdx = x - refined.x;
        let rdz = z - refined.z;
        let rlat = mul_wide(rdx, cos(refined.heading)) - mul_wide(rdz, sin(refined.heading));
        (refined, rlat, dist2_wide(rdx, rdz))
    }

    pub fn fill_profile_window(
        &self,
        s_start: Fixed,
        s_end: Fixed,
        out: &mut [RoadSample],
    ) -> usize {
        if out.is_empty() || self.len == 0 {
            return 0;
        }
        let n = out.len();
        let denom = (n - 1).max(1) as i32;
        for (i, slot) in out.iter_mut().enumerate() {
            let t = fx(i as i32, denom);
            *slot = self.sample_at(lerp(s_start, s_end, t));
        }
        n
    }

    pub fn structure_remaining_m(&self, s: Fixed) -> Option<(RoadStructure, Fixed)> {
        let cur = self.sample_at(s);
        if !matches!(
            cur.structure,
            RoadStructure::Bridge | RoadStructure::Tunnel | RoadStructure::Corkscrew
        ) {
            return None;
        }
        let mut probe = s;
        let max_probe = (s + fxi(1_200)).min(self.last_s());
        while probe < max_probe {
            probe += ROAD_STEP_M;
            if self.sample_at(probe).structure != cur.structure {
                return Some((cur.structure, (probe - s).max(Fixed::ZERO)));
            }
        }
        Some((cur.structure, (max_probe - s).max(Fixed::ZERO)))
    }

    pub fn crest_curvature_at(&self, s: Fixed) -> Fixed {
        let h_back = self.sample_at(s - fxi(4)).y;
        let h_mid = self.sample_at(s).y;
        let h_fwd = self.sample_at(s + fxi(4)).y;
        let d2y = (h_back + h_fwd - h_mid * 2) / 16;
        (-d2y).max(Fixed::ZERO)
    }
}

fn initial_road_elevation(ground_y: Fixed, blend: super::WorldBlend) -> Fixed {
    let (liq, liq_y, clearance) = blend.blended_liquid();
    if liq != LiquidKind::None && liq != LiquidKind::OceanCeiling && ground_y < liq_y + fx(3, 2) {
        (liq_y + clearance).max(ground_y + fx(6, 10))
    } else if blend.dominant() == WorldId::City {
        ground_y + fx(21, 2)
    } else {
        ground_y + fx(6, 10)
    }
}

fn classify_structure(clearance: Fixed, blend: super::WorldBlend, roll: Fixed) -> RoadStructure {
    let eps = fx(2, 100);
    if (roll > eps && roll < PI - eps) || (roll > PI + eps && roll < TAU - eps) {
        return RoadStructure::Corkscrew;
    }
    let (liq, liq_y, _) = blend.blended_liquid();
    let over_liquid = liq != LiquidKind::None
        && liq != LiquidKind::OceanCeiling
        && clearance > fxi(2)
        && ((blend.dominant() == WorldId::Heaven || blend.dominant() == WorldId::Space)
            || (liq_y > fxi(-30) && clearance > fxi(5)));
    if clearance >= BRIDGE_MIN_CLEARANCE || over_liquid || blend.dominant() == WorldId::City {
        RoadStructure::Bridge
    } else if clearance <= -TUNNEL_MIN_COVER {
        RoadStructure::Tunnel
    } else if clearance <= fx(-18, 10) {
        RoadStructure::Cut
    } else if clearance >= fx(18, 10) {
        RoadStructure::Embankment
    } else {
        RoadStructure::Ground
    }
}

pub fn corkscrew_roll_at(s: Fixed, schedule: &WorldSchedule) -> Fixed {
    let blend = schedule.blend_at(s, Fixed::ZERO);
    if blend.primary == WorldId::UpsideDown {
        let entry_end = blend.segment_start_s + CORKSCREW_LEN_M;
        let exit_start = blend.segment_end_s - CORKSCREW_LEN_M;
        if s < entry_end {
            mul_wide(smoothstep(blend.segment_start_s, entry_end, s), PI)
        } else if s > exit_start {
            PI + mul_wide(smoothstep(exit_start, blend.segment_end_s, s), PI)
        } else {
            PI
        }
    } else {
        Fixed::ZERO
    }
}

pub fn is_in_corkscrew_twist(s: Fixed, schedule: &WorldSchedule) -> bool {
    let r = corkscrew_roll_at(s, schedule);
    let eps = fx(2, 100);
    (r > eps && r < PI - eps) || (r > PI + eps && r < TAU - eps)
}
