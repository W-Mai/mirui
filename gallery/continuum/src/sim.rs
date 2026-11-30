use crate::math::{PI, abs, clamp, cos, lerp, sin, wrap_angle};
use crate::world::{
    ROAD_HALF_WIDTH, RoadNetwork, RoadSample, RoadStructure, SkyMood, SurveyorPin, WorldBlend,
    WorldId, WorldSchedule, shaped_ground_height,
};

pub const HOVER_ENGAGE_MPS: f32 = 11.11; // 40 km/h
pub const HOVER_DISENGAGE_MPS: f32 = 5.56; // 20 km/h
pub const GRAVITY_MPS2: f32 = 9.81;
pub const JOURNAL_CAP: usize = 16;

/// Visual stylization mode for `SceneLayers::post_tile`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum StyleId {
    #[default]
    Voxel = 0,
    Ink = 1,
    Qianjiang = 2,
    Blueprint = 3,
    Cel = 4,
    Dither = 5,
}

impl StyleId {
    pub const ALL: [Self; 6] = [
        Self::Voxel,
        Self::Ink,
        Self::Qianjiang,
        Self::Blueprint,
        Self::Cel,
        Self::Dither,
    ];

    pub const fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Voxel => "体素",
            Self::Ink => "水墨",
            Self::Qianjiang => "浅绛",
            Self::Blueprint => "蓝图",
            Self::Cel => "赛璐璐",
            Self::Dither => "墨水屏",
        }
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            Self::Voxel => "Voxel",
            Self::Ink => "Ink",
            Self::Qianjiang => "Qianjiang",
            Self::Blueprint => "Blueprint",
            Self::Cel => "Cel",
            Self::Dither => "Dither",
        }
    }

    pub const fn has_colophon(self) -> bool {
        matches!(self, Self::Ink | Self::Qianjiang)
    }
}

/// Active camera framing mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CameraMode {
    #[default]
    Chase = 0,
    Director = 1,
    Diorama = 2,
    Drone = 3,
    SideScroll = 4,
    Hood = 5,
    Surveyor = 6,
}

impl CameraMode {
    pub const ALL: [Self; 7] = [
        Self::Chase,
        Self::Director,
        Self::Diorama,
        Self::Drone,
        Self::SideScroll,
        Self::Hood,
        Self::Surveyor,
    ];

    pub const fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Chase => "追车",
            Self::Director => "导演",
            Self::Diorama => "沙盘",
            Self::Drone => "航拍",
            Self::SideScroll => "长卷",
            Self::Hood => "引擎盖",
            Self::Surveyor => "勘测",
        }
    }
}

/// Three-stage hover conversion state for the redesigned Stratos-GT Tourer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HoverPhase {
    #[default]
    WheelsDown,
    Lifting,
    Folding,
    Hovering,
    Unfolding,
    Lowering,
}

/// Live articulated hover-wheel telemetry driving the 5-part `SolidStack` car assembly.
#[derive(Clone, Copy, Debug)]
pub struct HoverRig {
    pub phase: HoverPhase,
    /// `0.0` = standard ride height, `1.0` = full hover clearance.
    pub lift: f32,
    /// `0.0` = upright rolling wheels, `1.0` = wheels folded 90° flat beneath the chassis.
    pub fold: f32,
    /// Luminous underside thruster intensity `[0.0, 1.0]`.
    pub glow: f32,
}

impl Default for HoverRig {
    fn default() -> Self {
        Self {
            phase: HoverPhase::WheelsDown,
            lift: 0.0,
            fold: 0.0,
            glow: 0.0,
        }
    }
}

impl HoverRig {
    pub fn update(&mut self, speed_mps: f32, dt: f32) {
        let want_hover = match self.phase {
            HoverPhase::WheelsDown | HoverPhase::Lowering | HoverPhase::Unfolding => {
                speed_mps >= HOVER_ENGAGE_MPS
            }
            HoverPhase::Lifting | HoverPhase::Folding | HoverPhase::Hovering => {
                speed_mps >= HOVER_DISENGAGE_MPS
            }
        };

        let rate = dt * 2.4;
        if want_hover {
            match self.phase {
                HoverPhase::WheelsDown | HoverPhase::Lowering => {
                    self.phase = HoverPhase::Lifting;
                }
                HoverPhase::Unfolding => {
                    self.phase = HoverPhase::Folding;
                }
                _ => {}
            }
            match self.phase {
                HoverPhase::Lifting => {
                    self.lift = (self.lift + rate).min(1.0);
                    if self.lift >= 1.0 {
                        self.phase = HoverPhase::Folding;
                    }
                }
                HoverPhase::Folding => {
                    self.fold = (self.fold + rate).min(1.0);
                    self.glow = (self.glow + rate * 1.2).min(1.0);
                    if self.fold >= 1.0 {
                        self.phase = HoverPhase::Hovering;
                    }
                }
                HoverPhase::Hovering => {
                    self.lift = lerp(self.lift, 0.78, (dt * 4.0).min(1.0));
                    self.fold = 1.0;
                    self.glow = 1.0;
                }
                _ => {}
            }
        } else {
            match self.phase {
                HoverPhase::Hovering | HoverPhase::Folding => {
                    self.phase = HoverPhase::Unfolding;
                }
                HoverPhase::Lifting => {
                    self.phase = HoverPhase::Lowering;
                }
                _ => {}
            }
            match self.phase {
                HoverPhase::Unfolding => {
                    self.lift = (self.lift + rate * 0.5).min(1.0);
                    self.fold = (self.fold - rate).max(0.0);
                    self.glow = (self.glow - rate * 1.4).max(0.0);
                    if self.fold <= 0.0 {
                        self.phase = HoverPhase::Lowering;
                    }
                }
                HoverPhase::Lowering => {
                    self.lift = (self.lift - rate).max(0.0);
                    self.glow = (self.glow - rate * 2.0).max(0.0);
                    if self.lift <= 0.0 {
                        self.phase = HoverPhase::WheelsDown;
                    }
                }
                HoverPhase::WheelsDown => {
                    self.lift = 0.0;
                    self.fold = 0.0;
                    self.glow = 0.0;
                }
                _ => {}
            }
        }
    }

    pub fn ride_offset(&self) -> f32 {
        self.lift * 0.34
    }

    pub fn wheel_fold_deg(&self) -> f32 {
        self.fold * 90.0
    }
}

/// Real-time driver control inputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct DriveInput {
    /// `[-1.0, 1.0]`: positive = accelerate, negative = brake/reverse.
    pub throttle: f32,
    /// `[-1.0, 1.0]`: negative = left, positive = right.
    pub steer: f32,
    pub reset_to_road: bool,
}

/// Complete live vehicle kinematic & visual state.
#[derive(Clone, Copy, Debug)]
pub struct CarState {
    pub s: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub vy: f32,
    pub speed_mps: f32,
    pub heading: f32,
    pub pitch: f32,
    pub roll: f32,
    pub lateral_offset: f32,
    pub steer_angle: f32,
    pub wheel_spin: f32,
    pub braking: bool,
    pub off_road: bool,
    pub airborne: bool,
    pub air_time: f32,
    pub landing_shock: f32,
    pub suspension_compress: f32,
    pub hover: HoverRig,
    pub current_structure: RoadStructure,
}

impl Default for CarState {
    fn default() -> Self {
        Self {
            s: 0.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            vy: 0.0,
            speed_mps: 24.0,
            heading: 0.0,
            pitch: 0.0,
            roll: 0.0,
            lateral_offset: 0.0,
            steer_angle: 0.0,
            wheel_spin: 0.0,
            braking: false,
            off_road: false,
            airborne: false,
            air_time: 0.0,
            landing_shock: 0.0,
            suspension_compress: 0.0,
            hover: HoverRig::default(),
            current_structure: RoadStructure::Ground,
        }
    }
}

impl CarState {
    pub fn speed_kmh(&self) -> f32 {
        self.speed_mps * 3.6
    }
}

/// Recorded landmark milestone in the automatic Field Journal.
#[derive(Clone, Copy, Debug)]
pub struct JournalEntry {
    pub station_s: f32,
    pub world: WorldId,
    pub style: StyleId,
    pub structure: RoadStructure,
    pub caption: &'static str,
}

#[derive(Clone, Debug)]
pub struct FieldJournal {
    entries: [Option<JournalEntry>; JOURNAL_CAP],
    count: usize,
    write_cursor: usize,
    last_recorded_s: f32,
}

impl Default for FieldJournal {
    fn default() -> Self {
        Self {
            entries: [None; JOURNAL_CAP],
            count: 0,
            write_cursor: 0,
            last_recorded_s: -500.0,
        }
    }
}

impl FieldJournal {
    pub fn record(
        &mut self,
        station_s: f32,
        world: WorldId,
        style: StyleId,
        structure: RoadStructure,
        caption: &'static str,
    ) {
        if station_s - self.last_recorded_s < 180.0 && self.count > 0 {
            return;
        }
        self.last_recorded_s = station_s;
        self.entries[self.write_cursor] = Some(JournalEntry {
            station_s,
            world,
            style,
            structure,
            caption,
        });
        self.write_cursor = (self.write_cursor + 1) % JOURNAL_CAP;
        self.count = (self.count + 1).min(JOURNAL_CAP);
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns entries ordered newest-first.
    pub fn recent(&self, index: usize) -> Option<JournalEntry> {
        if index >= self.count {
            return None;
        }
        let slot = (self.write_cursor + JOURNAL_CAP - 1 - index) % JOURNAL_CAP;
        self.entries[slot]
    }
}

/// Active style wipe transition state.
#[derive(Clone, Copy, Debug)]
pub struct StyleTransition {
    pub from: StyleId,
    pub to: StyleId,
    /// `0.0` = `from`, `1.0` = `to` complete.
    pub progress: f32,
}

/// Complete headless simulation state for Mirui Continuum.
pub struct ContinuumSim {
    pub schedule: WorldSchedule,
    pub road: RoadNetwork,
    pub car: CarState,
    pub journal: FieldJournal,
    pub autopilot: bool,
    pub style: StyleId,
    pub style_transition: StyleTransition,
    /// Optional live split-curtain comparison (`Some((second_style, split_ratio))`).
    pub split_curtain: Option<(StyleId, f32)>,
    pub camera_mode: CameraMode,
    pub inset_radar: bool,
    pub wallpaper_mode: bool,
    pub time_s: f32,
    pub banner_timer: f32,
    pub banner_world: WorldId,
    pub colophon_timer: f32,
    pub lightning_flash: f32,
    lightning_cooldown: f32,
    last_world: WorldId,
    last_structure: RoadStructure,
}

impl ContinuumSim {
    pub fn new(seed: u32) -> Self {
        let schedule = WorldSchedule::new(seed);
        let road = RoadNetwork::new(seed, &schedule);
        let smp = road.sample_at(0.0);
        let mut car = CarState {
            s: 0.0,
            x: smp.x,
            y: smp.y,
            z: smp.z,
            speed_mps: WorldId::Alpine.spec().target_speed_mps,
            heading: smp.heading,
            current_structure: smp.structure,
            ..CarState::default()
        };
        car.hover.update(car.speed_mps, 1.0);

        let mut journal = FieldJournal::default();
        journal.record(
            0.0,
            WorldId::Alpine,
            StyleId::Voxel,
            smp.structure,
            "启程 · 山间公路",
        );

        Self {
            schedule,
            road,
            car,
            journal,
            autopilot: true,
            style: StyleId::Voxel,
            style_transition: StyleTransition {
                from: StyleId::Voxel,
                to: StyleId::Voxel,
                progress: 1.0,
            },
            split_curtain: None,
            camera_mode: CameraMode::Chase,
            inset_radar: true,
            wallpaper_mode: false,
            time_s: 0.0,
            banner_timer: 4.0,
            banner_world: WorldId::Alpine,
            colophon_timer: 8.0,
            lightning_flash: 0.0,
            lightning_cooldown: 3.2,
            last_world: WorldId::Alpine,
            last_structure: smp.structure,
        }
    }

    pub fn current_blend(&self) -> WorldBlend {
        self.schedule.blend_at(self.car.s, self.car.x)
    }

    pub fn current_road_sample(&self) -> RoadSample {
        self.road.sample_at(self.car.s)
    }

    pub fn set_style(&mut self, next: StyleId) {
        if next == self.style {
            return;
        }
        self.style_transition = StyleTransition {
            from: self.style,
            to: next,
            progress: 0.0,
        };
        self.style = next;
        if next.has_colophon() {
            self.colophon_timer = 8.0;
        }
    }

    pub fn cycle_style(&mut self) {
        self.set_style(self.style.next());
    }

    pub fn toggle_split_curtain(&mut self) {
        if self.split_curtain.is_some() {
            self.split_curtain = None;
        } else {
            let compare = match self.style {
                StyleId::Blueprint => StyleId::Ink,
                StyleId::Ink | StyleId::Qianjiang => StyleId::Blueprint,
                _ => StyleId::Ink,
            };
            self.split_curtain = Some((compare, 0.5));
        }
    }

    pub fn set_split_ratio(&mut self, ratio: f32) {
        if let Some((_, ref mut split)) = self.split_curtain {
            *split = clamp(ratio, 0.12, 0.88);
        }
    }

    pub fn request_world(&mut self, target: WorldId) {
        let cut_s = self.schedule.request_world(self.car.s, target);
        self.road.reroute_from(cut_s, &self.schedule);
    }

    pub fn next_world(&mut self) {
        let next = self.schedule.next_in_cycle(self.current_blend().dominant());
        self.request_world(next);
    }

    pub fn cycle_sky_mood(&mut self) {
        self.schedule.sky_mood = self.schedule.sky_mood.next();
    }

    pub fn set_sky_mood(&mut self, mood: SkyMood) {
        self.schedule.sky_mood = mood;
    }

    /// Places a live Surveyor waypoint ahead of the car and re-routes the road network immediately.
    pub fn place_surveyor_pin(&mut self, lateral_offset: f32, forward_m: f32, force_cut: bool) {
        let ahead = self
            .road
            .sample_at(self.car.s + clamp(forward_m, 160.0, 900.0));
        let rx = cos(ahead.heading);
        let rz = -sin(ahead.heading);
        self.road.surveyor_pin = SurveyorPin {
            active: true,
            x: ahead.x + rx * lateral_offset,
            z: ahead.z + rz * lateral_offset,
            force_tunnel_or_bridge: force_cut,
        };
        let cut_s = self.car.s + 140.0;
        self.road.reroute_from(cut_s, &self.schedule);
    }

    /// Teleports cleanly to a recorded Field Journal entry.
    pub fn jump_to_journal(&mut self, entry: JournalEntry) {
        self.schedule.reset_at(entry.station_s, entry.world);
        self.road
            .reset_at(entry.station_s, 0.0, entry.station_s, &self.schedule);
        let smp = self.road.sample_at(entry.station_s);
        self.car.s = smp.s;
        self.car.x = smp.x;
        self.car.y = smp.y;
        self.car.z = smp.z;
        self.car.heading = smp.heading;
        self.car.roll = smp.roll;
        self.car.lateral_offset = 0.0;
        self.car.off_road = false;
        self.car.airborne = false;
        self.car.vy = 0.0;
        self.car.current_structure = smp.structure;
        self.set_style(entry.style);
        self.banner_world = entry.world;
        self.banner_timer = 4.0;
        self.last_world = entry.world;
        self.last_structure = smp.structure;
    }

    /// Resets the car onto the highway centerline without resetting mileage.
    pub fn return_to_road(&mut self) {
        let smp = self.road.sample_at(self.car.s);
        self.car.x = smp.x;
        self.car.y = smp.y;
        self.car.z = smp.z;
        self.car.heading = smp.heading;
        self.car.lateral_offset = 0.0;
        self.car.off_road = false;
        self.car.airborne = false;
        self.car.vy = 0.0;
    }

    pub fn step(&mut self, dt_raw: f32, input: DriveInput) {
        let dt = clamp(dt_raw, 0.001, 0.05);
        self.time_s += dt;
        self.banner_timer = (self.banner_timer - dt).max(0.0);
        self.colophon_timer = (self.colophon_timer - dt).max(0.0);
        self.car.landing_shock = (self.car.landing_shock - dt * 2.8).max(0.0);
        self.car.suspension_compress = lerp(self.car.suspension_compress, 0.0, (dt * 7.0).min(1.0));

        // Style wipe transition (~1.2s).
        if self.style_transition.progress < 1.0 {
            self.style_transition.progress = (self.style_transition.progress + dt * 0.85).min(1.0);
        }

        if input.reset_to_road {
            self.return_to_road();
        }

        // Ensure world spans & road samples extend well ahead of the car.
        self.schedule.ensure_ahead(self.car.s);
        self.road.ensure_ahead(self.car.s, &self.schedule);

        let blend = self.schedule.blend_at(self.car.s, self.car.x);
        let dominant = blend.dominant();
        let spec = dominant.spec();

        // Upside-Down periodic red lightning flash!
        self.lightning_flash = (self.lightning_flash - dt * 3.5).max(0.0);
        if dominant == WorldId::UpsideDown {
            self.lightning_cooldown -= dt;
            if self.lightning_cooldown <= 0.0 {
                self.lightning_flash = 1.0;
                self.lightning_cooldown = 2.6 + ((self.car.s as u32 % 5) as f32) * 0.45;
            }
        }

        // Steering & longitudinal dynamics.
        let smp = self.road.sample_at(self.car.s);
        let ahead_smp = self.road.sample_at(self.car.s + 26.0);
        let inverted_steer = if abs(smp.roll - PI) < 0.7 { -1.0 } else { 1.0 };

        if self.autopilot {
            // Smooth highway autopilot: keeps clean right-of-center touring line, slows slightly for tight hairpins.
            let corner_factor = clamp(1.0 - abs(ahead_smp.curvature) * 14.0, 0.62, 1.0);
            let target_speed = spec.target_speed_mps * corner_factor;
            self.car.braking = target_speed + 2.0 < self.car.speed_mps;
            self.car.speed_mps = lerp(self.car.speed_mps, target_speed, (dt * 1.8).min(1.0));
            let desired_lat = 1.1;
            self.car.lateral_offset =
                lerp(self.car.lateral_offset, desired_lat, (dt * 3.2).min(1.0));
            let desired_heading = ahead_smp.heading;
            let steer_err = wrap_angle(desired_heading - self.car.heading);
            self.car.steer_angle = clamp(steer_err * 1.4, -0.55, 0.55);
            self.car.heading = wrap_angle(self.car.heading + steer_err * (dt * 5.2).min(1.0));
            self.car.off_road = false;

            if !self.car.airborne {
                self.car.s += self.car.speed_mps * dt;
                let next_smp = self.road.sample_at(self.car.s);
                let rx = cos(next_smp.heading);
                let rz = -sin(next_smp.heading);
                self.car.x = next_smp.x + rx * self.car.lateral_offset;
                self.car.z = next_smp.z + rz * self.car.lateral_offset;
            } else {
                self.car.s += self.car.speed_mps * dt;
                self.car.x += sin(self.car.heading) * self.car.speed_mps * dt;
                self.car.z += cos(self.car.heading) * self.car.speed_mps * dt;
            }
        } else {
            // Manual driving with true off-road capability and slope physics.
            let grip = if self.car.off_road { 0.62 } else { 1.0 };
            let accel = if input.throttle >= 0.0 {
                input.throttle * 14.5 * grip
            } else {
                input.throttle * 22.0 * grip
            };
            self.car.braking = input.throttle < -0.1;
            let drag = 0.012 * self.car.speed_mps * self.car.speed_mps
                + if self.car.off_road { 2.8 } else { 0.65 };
            let slope_force = -sin(self.car.pitch) * GRAVITY_MPS2 * 0.85;
            if !self.car.airborne {
                self.car.speed_mps = clamp(
                    self.car.speed_mps + (accel + slope_force - drag) * dt,
                    0.0,
                    48.0,
                );
                let steer_cmd = input.steer * inverted_steer;
                self.car.steer_angle =
                    lerp(self.car.steer_angle, steer_cmd * 0.6, (dt * 9.0).min(1.0));
                let speed_turn = clamp(self.car.speed_mps / 14.0, 0.25, 1.15);
                self.car.heading =
                    wrap_angle(self.car.heading + self.car.steer_angle * speed_turn * 1.9 * dt);
            }
            let nx = self.car.x + sin(self.car.heading) * self.car.speed_mps * dt;
            let nz = self.car.z + cos(self.car.heading) * self.car.speed_mps * dt;
            let (near_smp, lat, _) = self.road.nearest_sample(nx, nz, self.car.s);
            // Guardrails on bridges, tunnels, and corkscrews keep manual cars safely on deck.
            if matches!(
                near_smp.structure,
                RoadStructure::Bridge | RoadStructure::Tunnel | RoadStructure::Corkscrew
            ) && abs(lat) > ROAD_HALF_WIDTH - 0.8
            {
                let clamped_lat = clamp(lat, -(ROAD_HALF_WIDTH - 0.8), ROAD_HALF_WIDTH - 0.8);
                let rx = cos(near_smp.heading);
                let rz = -sin(near_smp.heading);
                self.car.x = near_smp.x + rx * clamped_lat;
                self.car.z = near_smp.z + rz * clamped_lat;
                self.car.heading = lerp(self.car.heading, near_smp.heading, 0.35);
                self.car.lateral_offset = clamped_lat;
                self.car.off_road = false;
            } else {
                self.car.x = nx;
                self.car.z = nz;
                self.car.lateral_offset = lat;
                self.car.off_road = abs(lat) > ROAD_HALF_WIDTH + 0.8;
            }
            self.car.s = near_smp.s.max(self.car.s - 2.0);
        }

        // Ground height & ballistic crest airtime!
        let cur_smp = self.road.sample_at(self.car.s);
        let surface_y = if self.car.off_road {
            shaped_ground_height(
                &self.road,
                &self.schedule,
                self.car.x,
                self.car.z,
                self.car.s,
            )
        } else {
            cur_smp.y
        };

        if !self.car.airborne {
            let crest_k = self.road.crest_curvature_at(self.car.s);
            let centripetal = self.car.speed_mps * self.car.speed_mps * crest_k;
            if centripetal > GRAVITY_MPS2 * 1.18 && self.car.speed_mps > 22.0 {
                self.car.airborne = true;
                self.car.air_time = 0.0;
                self.car.vy = (cur_smp.grade * self.car.speed_mps).max(2.6);
            } else {
                self.car.y = surface_y;
                self.car.vy = cur_smp.grade * self.car.speed_mps;
            }
        }

        if self.car.airborne {
            self.car.air_time += dt;
            self.car.vy -= GRAVITY_MPS2 * dt;
            self.car.y += self.car.vy * dt;
            if self.car.y <= surface_y {
                let impact = (-self.car.vy).max(0.0);
                self.car.y = surface_y;
                self.car.vy = 0.0;
                self.car.airborne = false;
                self.car.landing_shock = clamp(impact / 9.0, 0.15, 1.0);
                self.car.suspension_compress = clamp(impact / 11.0, 0.1, 0.85);
                if self.car.air_time > 0.75 {
                    self.journal.record(
                        self.car.s,
                        dominant,
                        self.style,
                        cur_smp.structure,
                        "飞坡腾空",
                    );
                }
            }
        }

        // Pitch, roll (180° corkscrew lock!), wheel spin, and 40 km/h hover conversion!
        let target_pitch = if self.car.airborne {
            clamp(self.car.vy * 0.035, -0.35, 0.35)
        } else {
            clamp(cur_smp.grade, -0.2, 0.2)
        };
        self.car.pitch = lerp(self.car.pitch, target_pitch, (dt * 8.0).min(1.0));
        self.car.roll = cur_smp.roll;
        self.car.current_structure = cur_smp.structure;
        self.car.wheel_spin += self.car.speed_mps * dt * 2.2;
        self.car.hover.update(self.car.speed_mps, dt);

        // World crossing banner & automatic Field Journal milestone recording!
        if dominant != self.last_world {
            self.last_world = dominant;
            self.banner_world = dominant;
            self.banner_timer = 4.2;
            if self.style.has_colophon() {
                self.colophon_timer = 8.0;
            }
            self.journal.record(
                self.car.s,
                dominant,
                self.style,
                cur_smp.structure,
                dominant.spec().tagline_zh,
            );
        }
        if cur_smp.structure != self.last_structure {
            match cur_smp.structure {
                RoadStructure::Corkscrew => self.journal.record(
                    self.car.s,
                    dominant,
                    self.style,
                    RoadStructure::Corkscrew,
                    "麻花路翻转 · 天旋地转回龙驭",
                ),
                RoadStructure::Tunnel => self.journal.record(
                    self.car.s,
                    dominant,
                    self.style,
                    RoadStructure::Tunnel,
                    "穿山隧道",
                ),
                RoadStructure::Bridge => {
                    if let Some((_, rem)) = self.road.structure_remaining_m(self.car.s)
                        && rem > 110.0
                    {
                        self.journal.record(
                            self.car.s,
                            dominant,
                            self.style,
                            RoadStructure::Bridge,
                            "云崖特大桥",
                        );
                    }
                }
                _ => {}
            }
            self.last_structure = cur_smp.structure;
        }
    }
}
