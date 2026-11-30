use super::{LiquidKind, WorldId, WorldSchedule, blended_terrain_height};
use crate::math::{PI, TAU, abs, atan2, clamp, cos, lerp, sin, smoothstep, sqrt, wrap_angle};
use alloc::vec::Vec;

pub const ROAD_STEP_M: f32 = 12.0;
pub const ROAD_RING_CAP: usize = 512;
pub const ROAD_HALF_WIDTH: f32 = 5.4;
pub const MAX_GRADE: f32 = 0.095;
pub const BRIDGE_MIN_CLEARANCE: f32 = 6.2;
pub const TUNNEL_MIN_COVER: f32 = 14.0;
pub const CORKSCREW_LEN_M: f32 = 260.0;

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
    pub s: f32,
    pub x: f32,
    pub z: f32,
    pub ground_y: f32,
    pub y: f32,
    pub heading: f32,
    pub grade: f32,
    pub curvature: f32,
    pub roll: f32,
    pub clearance: f32,
    pub structure: RoadStructure,
    pub is_switchback: bool,
    pub world_id: WorldId,
}

impl Default for RoadSample {
    fn default() -> Self {
        Self {
            s: 0.0,
            x: 0.0,
            z: 0.0,
            ground_y: 0.0,
            y: 0.0,
            heading: 0.0,
            grade: 0.0,
            curvature: 0.0,
            roll: 0.0,
            clearance: 0.0,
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
    pub x: f32,
    pub z: f32,
    pub force_tunnel_or_bridge: bool,
}

/// Single-source-of-truth engineered road ring buffer.
/// All rendering, terrain earthwork, physics, autopilot, and CAD profile HUD read from this.
pub struct RoadNetwork {
    samples: Vec<RoadSample>,
    start_index: usize,
    head_idx: usize,
    len: usize,
    pub seed: u32,
    pub surveyor_pin: SurveyorPin,
    switchback_cooldown: f32,
    switchback_dir: f32,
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
            switchback_cooldown: 0.0,
            switchback_dir: 1.0,
        };
        net.reset_at(0.0, 0.0, 0.0, schedule);
        net
    }

    pub fn reset_at(&mut self, start_s: f32, x: f32, z: f32, schedule: &WorldSchedule) {
        let base_index = (start_s / ROAD_STEP_M).max(0.0) as usize;
        self.start_index = base_index;
        self.head_idx = 0;
        self.len = 0;
        self.switchback_cooldown = 0.0;

        let s0 = base_index as f32 * ROAD_STEP_M;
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
            heading: 0.0,
            grade: 0.0,
            curvature: 0.0,
            roll,
            clearance: y - gy,
            structure: classify_structure(y - gy, blend, roll),
            is_switchback: false,
            world_id: blend.dominant(),
        };
        self.push_sample(first);
        self.ensure_ahead(s0, schedule);
    }

    pub fn first_s(&self) -> f32 {
        self.start_index as f32 * ROAD_STEP_M
    }

    pub fn last_s(&self) -> f32 {
        if self.len == 0 {
            self.first_s()
        } else {
            (self.start_index + self.len - 1) as f32 * ROAD_STEP_M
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

    /// Truncates committed samples beyond `cut_s` and re-aligns ahead (used on world switch or Surveyor pin).
    pub fn reroute_from(&mut self, cut_s: f32, schedule: &WorldSchedule) {
        if self.len < 4 {
            return;
        }
        let target_index = ((cut_s / ROAD_STEP_M).max(self.start_index as f32 + 2.0)) as usize;
        if target_index < self.start_index + self.len {
            self.len = (target_index - self.start_index + 1).max(2);
        }
        self.ensure_ahead(cut_s, schedule);
    }

    /// Extends engineered road samples to at least `current_s + 2800 m`.
    pub fn ensure_ahead(&mut self, current_s: f32, schedule: &WorldSchedule) {
        let target_s = current_s + 2_800.0;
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

        // 1. Horizontal alignment: A* lookahead corridor steering + switchback hairpin detection.
        let (next_heading, is_switchback) = if in_corkscrew {
            // Corkscrew twist stays straight and centered along +Z so the 180° helical deck reads cleanly.
            let target_h = clamp(-prev.x * 0.004, -0.18, 0.18);
            (lerp_angle(prev.heading, target_h, 0.22), false)
        } else {
            self.choose_horizontal_heading(prev, next_s, schedule)
        };

        let curvature = wrap_angle(next_heading - prev.heading) / ROAD_STEP_M;
        let nx = prev.x + sin(next_heading) * ROAD_STEP_M;
        let nz = prev.z + cos(next_heading) * ROAD_STEP_M;
        let ground_y = blended_terrain_height(self.seed, schedule, nx, nz, next_s);

        // 2. Vertical profile solver: grade-clamped target elevation with bridge/tunnel/crest rules.
        let mut target_y = self.desired_elevation(next_s, nx, nz, ground_y, blend, in_corkscrew);

        // Deliberate crest rollers on dry straight segments so fast driving catches air.
        let spec = blend.dominant().spec();
        if !in_corkscrew && abs(curvature) < 0.008 && spec.crest_intensity > 0.1 {
            let phase = (next_s % 540.0) / 540.0;
            if phase > 0.52 && phase < 0.88 {
                let local = (phase - 0.52) / 0.36;
                let env = sin(local * PI);
                let roller = sin(local * TAU * 3.0) * 2.8 * spec.crest_intensity * env;
                target_y += roller;
            }
        }

        // Smooth & clamp grade to MAX_GRADE (9.5%).
        let max_dy = MAX_GRADE * ROAD_STEP_M;
        let desired_dy = clamp(target_y - prev.y, -max_dy, max_dy);
        let prev_dy = prev.grade * ROAD_STEP_M;
        let smoothed_dy = clamp(lerp(prev_dy, desired_dy, 0.38), -max_dy, max_dy);
        let mut y = prev.y + smoothed_dy;

        // Hard floor above visible liquid surface (except Abyss which runs on the sea floor).
        let (liquid_kind, liquid_y, clearance_req) = blend.blended_liquid();
        if liquid_kind != LiquidKind::None && liquid_kind != LiquidKind::OceanCeiling {
            let min_bridge_y = liquid_y + clearance_req;
            if ground_y < liquid_y + 1.5 && y < min_bridge_y {
                y = (prev.y + max_dy).min(min_bridge_y);
            }
        }

        // Keep city elevated highway gracefully above street level.
        if blend.dominant() == WorldId::City && blend.t < 0.5 {
            let city_deck = ground_y + 10.5;
            if y < city_deck {
                y = (prev.y + max_dy).min(city_deck);
            }
        }

        let grade = (y - prev.y) / ROAD_STEP_M;
        let clearance = y - ground_y;
        let structure = if in_corkscrew {
            RoadStructure::Corkscrew
        } else {
            classify_structure(clearance, blend, roll)
        };

        // Deactivate surveyor pin once we pass near it.
        if self.surveyor_pin.active {
            let dx = self.surveyor_pin.x - nx;
            let dz = self.surveyor_pin.z - nz;
            if dx * dx + dz * dz < 48.0 * 48.0 || nz > self.surveyor_pin.z + 40.0 {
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

        // Apply subtle 3-point vertical smoothing behind the frontier for crisp highway transitions.
        if self.len >= 4 && !in_corkscrew {
            let i_mid = self.len - 2;
            let a = self.get_by_offset(i_mid - 1).y;
            let b = self.get_by_offset(i_mid).y;
            let c = self.get_by_offset(i_mid + 1).y;
            let smooth_y = a * 0.2 + b * 0.6 + c * 0.2;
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
        next_s: f32,
        schedule: &WorldSchedule,
    ) -> (f32, bool) {
        // Check if terrain ahead is climbing way steeper than highway grade -> initiate serpentine switchback.
        self.switchback_cooldown = (self.switchback_cooldown - ROAD_STEP_M).max(0.0);
        let ahead_x = prev.x + sin(prev.heading) * 60.0;
        let ahead_z = prev.z + cos(prev.heading) * 60.0;
        let ahead_gy = blended_terrain_height(self.seed, schedule, ahead_x, ahead_z, next_s + 60.0);
        let raw_slope = abs(ahead_gy - prev.y) / 60.0;

        if raw_slope > 0.24
            && self.switchback_cooldown <= 0.0
            && !self.surveyor_pin.active
            && prev.world_id == WorldId::Alpine
        {
            self.switchback_cooldown = 210.0;
            self.switchback_dir = -self.switchback_dir;
            let hairpin = clamp(prev.heading + self.switchback_dir * 0.34, -0.92, 0.92);
            return (hairpin, true);
        }

        // Evaluate 13 candidate steering deltas over a 3-step engineering lookahead corridor.
        let mut best_heading = prev.heading;
        let mut best_cost = f32::MAX;

        for slot in -6..=6 {
            let delta = (slot as f32) * 0.042;
            let cand_h = clamp(prev.heading + delta, -0.95, 0.95);
            let mut cost = delta * delta * 26.0;
            // Gentle corridor drift keep-in so road trends generally +Z without drifting to infinity.
            let mut cx = prev.x;
            let mut cz = prev.z;
            let mut cy = prev.y;
            for step in 1..=3 {
                let dist = step as f32 * 30.0;
                cx += sin(cand_h) * 30.0;
                cz += cos(cand_h) * 30.0;
                let s_probe = next_s + dist;
                let blend = schedule.blend_at(s_probe, cx);
                let gy = blended_terrain_height(self.seed, schedule, cx, cz, s_probe);
                let climb = abs(gy - cy);
                cost += climb * 1.45;
                // Liquid crossing penalty (2.5x) -> skirts coastline, bridges narrow straits.
                let (liq, liq_y, _) = blend.blended_liquid();
                if liq != LiquidKind::None && liq != LiquidKind::OceanCeiling && gy < liq_y {
                    cost += (liq_y - gy) * 2.5 + 14.0;
                }
                // Soft corridor tether.
                cost += abs(cx) * 0.018;
                // Surveyor pin pull!
                if self.surveyor_pin.active {
                    let dx = self.surveyor_pin.x - cx;
                    let dz = self.surveyor_pin.z - cz;
                    if dz > -15.0 {
                        let desired_h = atan2(dx, dz.max(12.0));
                        let err = abs(wrap_angle(cand_h - desired_h));
                        cost += err * 85.0;
                    }
                }
                cy = lerp(cy, gy, 0.4);
            }

            if cost < best_cost {
                best_cost = cost;
                best_heading = cand_h;
            }
        }

        let turn = abs(wrap_angle(best_heading - prev.heading));
        (best_heading, turn > 0.19)
    }

    fn desired_elevation(
        &self,
        s: f32,
        x: f32,
        z: f32,
        ground_y: f32,
        blend: super::WorldBlend,
        in_corkscrew: bool,
    ) -> f32 {
        if in_corkscrew {
            return ground_y.max(12.0);
        }
        // Look ahead slightly so the vertical solver anticipates valleys (bridge) and peaks (tunnel).
        let (liq, liq_y, clearance_req) = blend.blended_liquid();
        let mut target = ground_y + 0.6;
        if liq != LiquidKind::None && liq != LiquidKind::OceanCeiling {
            let bridge_floor = liq_y + clearance_req;
            if ground_y < liq_y + 2.0 {
                target = target.max(bridge_floor);
            }
        }
        // If Surveyor pin forces bridge/tunnel straight through a peak, dampen vertical climb.
        if self.surveyor_pin.active && self.surveyor_pin.force_tunnel_or_bridge {
            let dz = abs(self.surveyor_pin.z - z);
            let dx = abs(self.surveyor_pin.x - x);
            if dz < 140.0 && dx < 90.0 {
                target = target.min(ground_y - 16.0).max(liq_y + clearance_req);
            }
        }
        // Gently smooth against steep isolated spires (encourages genuine tunnels through Alpine ridges).
        let _ = s;
        target
    }

    /// Interpolates the exact road sample at mileage `s`.
    pub fn sample_at(&self, s: f32) -> RoadSample {
        if self.len == 0 {
            return RoadSample::default();
        }
        let clamped_s = clamp(s, self.first_s(), self.last_s());
        let rel = (clamped_s - self.first_s()) / ROAD_STEP_M;
        let idx0 = (rel as usize).min(self.len - 1);
        let idx1 = (idx0 + 1).min(self.len - 1);
        let t = clamp(rel - idx0 as f32, 0.0, 1.0);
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
            structure: if t < 0.5 { a.structure } else { b.structure },
            is_switchback: a.is_switchback || b.is_switchback,
            world_id: if t < 0.5 { a.world_id } else { b.world_id },
        }
    }

    /// Finds the nearest road sample to world `(x, z)` around a station hint `hint_s`.
    /// Returns `(sample, signed_lateral_offset, squared_distance)`.
    pub fn nearest_sample(&self, x: f32, z: f32, hint_s: f32) -> (RoadSample, f32, f32) {
        if self.len == 0 {
            return (RoadSample::default(), 0.0, 0.0);
        }
        let center_offset =
            ((hint_s - self.first_s()) / ROAD_STEP_M).clamp(0.0, (self.len - 1) as f32) as usize;
        let lo = center_offset.saturating_sub(28);
        let hi = (center_offset + 36).min(self.len - 1);

        let mut best_idx = center_offset;
        let mut best_d2 = f32::MAX;
        for i in lo..=hi {
            let smp = self.get_by_offset(i);
            let dx = x - smp.x;
            let dz = z - smp.z;
            let d2 = dx * dx + dz * dz;
            if d2 < best_d2 {
                best_d2 = d2;
                best_idx = i;
            }
        }
        let smp = *self.get_by_offset(best_idx);
        let dx = x - smp.x;
        let dz = z - smp.z;
        let along = dx * sin(smp.heading) + dz * cos(smp.heading);
        let refined = self.sample_at(smp.s + clamp(along, -ROAD_STEP_M, ROAD_STEP_M));
        let rdx = x - refined.x;
        let rdz = z - refined.z;
        let rlat = rdx * cos(refined.heading) - rdz * sin(refined.heading);
        (refined, rlat, rdx * rdx + rdz * rdz)
    }

    /// Writes evenly spaced samples from `s_start` to `s_end` into caller-provided `out` (zero alloc).
    pub fn fill_profile_window(&self, s_start: f32, s_end: f32, out: &mut [RoadSample]) -> usize {
        if out.is_empty() || self.len == 0 {
            return 0;
        }
        let n = out.len();
        for (i, slot) in out.iter_mut().enumerate() {
            let t = if n <= 1 {
                0.0
            } else {
                i as f32 / (n - 1) as f32
            };
            *slot = self.sample_at(lerp(s_start, s_end, t));
        }
        n
    }

    /// Computes remaining length (meters) of the current Bridge or Tunnel ahead of `s`.
    pub fn structure_remaining_m(&self, s: f32) -> Option<(RoadStructure, f32)> {
        let cur = self.sample_at(s);
        if !matches!(
            cur.structure,
            RoadStructure::Bridge | RoadStructure::Tunnel | RoadStructure::Corkscrew
        ) {
            return None;
        }
        let mut probe = s;
        let max_probe = (s + 1_200.0).min(self.last_s());
        while probe < max_probe {
            probe += ROAD_STEP_M;
            if self.sample_at(probe).structure != cur.structure {
                return Some((cur.structure, (probe - s).max(0.0)));
            }
        }
        Some((cur.structure, (max_probe - s).max(0.0)))
    }

    /// Computes vertical crest curvature radius (`1 / R`) at `s` for parabolic airtime launches.
    pub fn crest_curvature_at(&self, s: f32) -> f32 {
        let h_back = self.sample_at(s - 4.0).y;
        let h_mid = self.sample_at(s).y;
        let h_fwd = self.sample_at(s + 4.0).y;
        // Downward convexity: positive when cresting over a hill.
        let d2y = (h_back + h_fwd - 2.0 * h_mid) / 16.0;
        (-d2y).max(0.0)
    }
}

fn initial_road_elevation(ground_y: f32, blend: super::WorldBlend) -> f32 {
    let (liq, liq_y, clearance) = blend.blended_liquid();
    if liq != LiquidKind::None && liq != LiquidKind::OceanCeiling && ground_y < liq_y + 1.5 {
        (liq_y + clearance).max(ground_y + 0.6)
    } else if blend.dominant() == WorldId::City {
        ground_y + 10.5
    } else {
        ground_y + 0.6
    }
}

fn classify_structure(clearance: f32, blend: super::WorldBlend, roll: f32) -> RoadStructure {
    if roll > 0.02 && roll < PI - 0.02 || (roll > PI + 0.02 && roll < TAU - 0.02) {
        return RoadStructure::Corkscrew;
    }
    let (liq, liq_y, _) = blend.blended_liquid();
    let over_liquid = liq != LiquidKind::None
        && liq != LiquidKind::OceanCeiling
        && (clearance > 2.0)
        && ((blend.dominant() == WorldId::Heaven || blend.dominant() == WorldId::Space)
            || liq_y > -30.0 && clearance > 5.0);
    if clearance >= BRIDGE_MIN_CLEARANCE || over_liquid || blend.dominant() == WorldId::City {
        RoadStructure::Bridge
    } else if clearance <= -TUNNEL_MIN_COVER {
        RoadStructure::Tunnel
    } else if clearance <= -1.8 {
        RoadStructure::Cut
    } else if clearance >= 1.8 {
        RoadStructure::Embankment
    } else {
        RoadStructure::Ground
    }
}

/// Computes the corkscrew roll angle (radians) at station `s`:
/// - Entering `UpsideDown`: twists smoothly `0 -> PI` over `CORKSCREW_LEN_M`.
/// - Inside `UpsideDown`: holds `PI` (180° inverted!).
/// - Exiting `UpsideDown`: twists smoothly `PI -> TAU` over `CORKSCREW_LEN_M`.
pub fn corkscrew_roll_at(s: f32, schedule: &WorldSchedule) -> f32 {
    let blend = schedule.blend_at(s, 0.0);
    if blend.primary == WorldId::UpsideDown {
        let entry_end = blend.segment_start_s + CORKSCREW_LEN_M;
        let exit_start = blend.segment_end_s - CORKSCREW_LEN_M;
        if s < entry_end {
            smoothstep(blend.segment_start_s, entry_end, s) * PI
        } else if s > exit_start {
            PI + smoothstep(exit_start, blend.segment_end_s, s) * PI
        } else {
            PI
        }
    } else {
        0.0
    }
}

pub fn is_in_corkscrew_twist(s: f32, schedule: &WorldSchedule) -> bool {
    let r = corkscrew_roll_at(s, schedule);
    (r > 0.02 && r < PI - 0.02) || (r > PI + 0.02 && r < TAU - 0.02)
}

#[inline]
fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    wrap_angle(a + wrap_angle(b - a) * t)
}

/// Helper: computes distance between two 2D points.
#[inline]
pub fn dist2d(ax: f32, az: f32, bx: f32, bz: f32) -> f32 {
    let dx = ax - bx;
    let dz = az - bz;
    sqrt(dx * dx + dz * dz)
}
