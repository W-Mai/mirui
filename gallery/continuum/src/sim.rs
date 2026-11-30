use crate::math::{PI, abs, clamp, cos, fx, fxi, lerp, mul_wide, sin, wrap_angle};
use crate::world::{
    ROAD_HALF_WIDTH, RoadNetwork, RoadSample, RoadStructure, SkyMood, SurveyorPin, WorldBlend,
    WorldId, WorldSchedule, shaped_ground_height,
};
use mirui::types::Fixed;

pub const HOVER_ENGAGE_MPS: Fixed = fx(1111, 100); // 40 km/h
pub const HOVER_DISENGAGE_MPS: Fixed = fx(556, 100); // 20 km/h
pub const GRAVITY_MPS2: Fixed = fx(981, 100);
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

/// Active camera framing mode (9 viewpoints: full Continuum suite + Diorama & Surveyor).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CameraMode {
    #[default]
    Chase = 0,
    Director = 1,
    Drone = 2,
    SideScroll = 3,
    Low = 4,
    Front = 5,
    Hood = 6,
    Diorama = 7,
    Surveyor = 8,
}

impl CameraMode {
    pub const ALL: [Self; 9] = [
        Self::Chase,
        Self::Director,
        Self::Drone,
        Self::SideScroll,
        Self::Low,
        Self::Front,
        Self::Hood,
        Self::Diorama,
        Self::Surveyor,
    ];

    pub const fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Chase => "追车",
            Self::Director => "导演",
            Self::Drone => "航拍",
            Self::SideScroll => "侧拍",
            Self::Low => "低机位",
            Self::Front => "正面",
            Self::Hood => "引擎盖",
            Self::Diorama => "沙盘",
            Self::Surveyor => "勘测",
        }
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            Self::Chase => "CHASE",
            Self::Director => "DIR",
            Self::Drone => "DRONE",
            Self::SideScroll => "SIDE",
            Self::Low => "LOW",
            Self::Front => "FRONT",
            Self::Hood => "HOOD",
            Self::Diorama => "DIORAMA",
            Self::Surveyor => "SURVEY",
        }
    }
}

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

#[derive(Clone, Copy, Debug)]
pub struct HoverRig {
    pub phase: HoverPhase,
    pub lift: Fixed,
    pub fold: Fixed,
    pub glow: Fixed,
}

impl Default for HoverRig {
    fn default() -> Self {
        Self {
            phase: HoverPhase::WheelsDown,
            lift: Fixed::ZERO,
            fold: Fixed::ZERO,
            glow: Fixed::ZERO,
        }
    }
}

impl HoverRig {
    pub fn update(&mut self, speed_mps: Fixed, dt: Fixed) {
        let want_hover = match self.phase {
            HoverPhase::WheelsDown | HoverPhase::Lowering | HoverPhase::Unfolding => {
                speed_mps >= HOVER_ENGAGE_MPS
            }
            HoverPhase::Lifting | HoverPhase::Folding | HoverPhase::Hovering => {
                speed_mps >= HOVER_DISENGAGE_MPS
            }
        };

        let rate = mul_wide(dt, fx(24, 10));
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
                    self.lift = (self.lift + rate).min(Fixed::ONE);
                    if self.lift >= Fixed::ONE {
                        self.phase = HoverPhase::Folding;
                    }
                }
                HoverPhase::Folding => {
                    self.fold = (self.fold + rate).min(Fixed::ONE);
                    self.glow = (self.glow + mul_wide(rate, fx(12, 10))).min(Fixed::ONE);
                    if self.fold >= Fixed::ONE {
                        self.phase = HoverPhase::Hovering;
                    }
                }
                HoverPhase::Hovering => {
                    self.lift = lerp(self.lift, fx(78, 100), (dt * 4).min(Fixed::ONE));
                    self.fold = Fixed::ONE;
                    self.glow = Fixed::ONE;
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
                    self.lift = (self.lift + rate / 2).min(Fixed::ONE);
                    self.fold = (self.fold - rate).max(Fixed::ZERO);
                    self.glow = (self.glow - mul_wide(rate, fx(14, 10))).max(Fixed::ZERO);
                    if self.fold <= Fixed::ZERO {
                        self.phase = HoverPhase::Lowering;
                    }
                }
                HoverPhase::Lowering => {
                    self.lift = (self.lift - rate).max(Fixed::ZERO);
                    self.glow = (self.glow - rate * 2).max(Fixed::ZERO);
                    if self.lift <= Fixed::ZERO {
                        self.phase = HoverPhase::WheelsDown;
                    }
                }
                HoverPhase::WheelsDown => {
                    self.lift = Fixed::ZERO;
                    self.fold = Fixed::ZERO;
                    self.glow = Fixed::ZERO;
                }
                _ => {}
            }
        }
    }

    pub fn ride_offset(&self) -> Fixed {
        mul_wide(self.lift, fx(34, 100))
    }

    pub fn wheel_fold_deg(&self) -> Fixed {
        self.fold * 90
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DriveInput {
    pub throttle: Fixed,
    pub steer: Fixed,
    pub reset_to_road: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct CarState {
    pub s: Fixed,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub vy: Fixed,
    pub speed_mps: Fixed,
    pub heading: Fixed,
    pub pitch: Fixed,
    pub roll: Fixed,
    pub lateral_offset: Fixed,
    pub steer_angle: Fixed,
    pub wheel_spin: Fixed,
    pub braking: bool,
    pub off_road: bool,
    pub airborne: bool,
    pub air_time: Fixed,
    pub landing_shock: Fixed,
    pub suspension_compress: Fixed,
    pub hover: HoverRig,
    pub current_structure: RoadStructure,
}

impl Default for CarState {
    fn default() -> Self {
        Self {
            s: Fixed::ZERO,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            z: Fixed::ZERO,
            vy: Fixed::ZERO,
            speed_mps: fxi(24),
            heading: Fixed::ZERO,
            pitch: Fixed::ZERO,
            roll: Fixed::ZERO,
            lateral_offset: Fixed::ZERO,
            steer_angle: Fixed::ZERO,
            wheel_spin: Fixed::ZERO,
            braking: false,
            off_road: false,
            airborne: false,
            air_time: Fixed::ZERO,
            landing_shock: Fixed::ZERO,
            suspension_compress: Fixed::ZERO,
            hover: HoverRig::default(),
            current_structure: RoadStructure::Ground,
        }
    }
}

impl CarState {
    pub fn speed_kmh(&self) -> Fixed {
        mul_wide(self.speed_mps, fx(36, 10))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct JournalEntry {
    pub station_s: Fixed,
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
    last_recorded_s: Fixed,
}

impl Default for FieldJournal {
    fn default() -> Self {
        Self {
            entries: [None; JOURNAL_CAP],
            count: 0,
            write_cursor: 0,
            last_recorded_s: fxi(-500),
        }
    }
}

impl FieldJournal {
    pub fn record(
        &mut self,
        station_s: Fixed,
        world: WorldId,
        style: StyleId,
        structure: RoadStructure,
        caption: &'static str,
    ) {
        if station_s - self.last_recorded_s < fxi(180) && self.count > 0 {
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

    pub fn recent(&self, index: usize) -> Option<JournalEntry> {
        if index >= self.count {
            return None;
        }
        let slot = (self.write_cursor + JOURNAL_CAP - 1 - index) % JOURNAL_CAP;
        self.entries[slot]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StyleTransition {
    pub from: StyleId,
    pub to: StyleId,
    pub progress: Fixed,
}

pub struct ContinuumSim {
    pub schedule: WorldSchedule,
    pub road: RoadNetwork,
    pub car: CarState,
    pub journal: FieldJournal,
    pub autopilot: bool,
    pub style: StyleId,
    pub style_transition: StyleTransition,
    pub split_curtain: Option<(StyleId, Fixed)>,
    pub camera_mode: CameraMode,
    pub inset_radar: bool,
    pub wallpaper_mode: bool,
    pub time_s: Fixed,
    pub banner_timer: Fixed,
    pub banner_world: WorldId,
    pub colophon_timer: Fixed,
    pub lightning_flash: Fixed,
    lightning_cooldown: Fixed,
    last_world: WorldId,
    last_structure: RoadStructure,
}

impl ContinuumSim {
    pub fn new(seed: u32) -> Self {
        let schedule = WorldSchedule::new(seed);
        let road = RoadNetwork::new(seed, &schedule);
        let smp = road.sample_at(Fixed::ZERO);
        let mut car = CarState {
            s: Fixed::ZERO,
            x: smp.x,
            y: smp.y,
            z: smp.z,
            speed_mps: WorldId::Alpine.spec().target_speed_mps,
            heading: smp.heading,
            pitch: clamp(smp.grade, fx(-2, 10), fx(2, 10)),
            current_structure: smp.structure,
            ..CarState::default()
        };
        car.hover.update(car.speed_mps, Fixed::ONE);

        let mut journal = FieldJournal::default();
        journal.record(
            Fixed::ZERO,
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
                progress: Fixed::ONE,
            },
            split_curtain: None,
            camera_mode: CameraMode::Chase,
            inset_radar: true,
            wallpaper_mode: false,
            time_s: Fixed::ZERO,
            banner_timer: fxi(4),
            banner_world: WorldId::Alpine,
            colophon_timer: fxi(8),
            lightning_flash: Fixed::ZERO,
            lightning_cooldown: fx(32, 10),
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
            progress: Fixed::ZERO,
        };
        self.style = next;
        if next.has_colophon() {
            self.colophon_timer = fxi(8);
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
            self.split_curtain = Some((compare, Fixed::HALF));
        }
    }

    pub fn set_split_ratio(&mut self, ratio: Fixed) {
        if let Some((_, ref mut split)) = self.split_curtain {
            *split = clamp(ratio, fx(12, 100), fx(88, 100));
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

    pub fn place_surveyor_pin(&mut self, lateral_offset: Fixed, forward_m: Fixed, force_cut: bool) {
        let ahead = self
            .road
            .sample_at(self.car.s + clamp(forward_m, fxi(160), fxi(900)));
        let rx = cos(ahead.heading);
        let rz = -sin(ahead.heading);
        self.road.surveyor_pin = SurveyorPin {
            active: true,
            x: ahead.x + mul_wide(rx, lateral_offset),
            z: ahead.z + mul_wide(rz, lateral_offset),
            force_tunnel_or_bridge: force_cut,
        };
        let cut_s = self.car.s + fxi(140);
        self.road.reroute_from(cut_s, &self.schedule);
    }

    pub fn jump_to_journal(&mut self, entry: JournalEntry) {
        self.schedule.reset_at(entry.station_s, entry.world);
        self.road.reset_at(
            entry.station_s,
            Fixed::ZERO,
            entry.station_s,
            &self.schedule,
        );
        let smp = self.road.sample_at(entry.station_s);
        self.car.s = smp.s;
        self.car.x = smp.x;
        self.car.y = smp.y;
        self.car.z = smp.z;
        self.car.heading = smp.heading;
        self.car.pitch = clamp(smp.grade, fx(-2, 10), fx(2, 10));
        self.car.roll = smp.roll;
        self.car.lateral_offset = Fixed::ZERO;
        self.car.off_road = false;
        self.car.airborne = false;
        self.car.vy = Fixed::ZERO;
        self.car.current_structure = smp.structure;
        self.set_style(entry.style);
        self.banner_world = entry.world;
        self.banner_timer = fxi(4);
        self.last_world = entry.world;
        self.last_structure = smp.structure;
    }

    pub fn return_to_road(&mut self) {
        let smp = self.road.sample_at(self.car.s);
        self.car.s = smp.s;
        self.car.x = smp.x;
        self.car.y = smp.y;
        self.car.z = smp.z;
        self.car.heading = smp.heading;
        self.car.pitch = clamp(smp.grade, fx(-2, 10), fx(2, 10));
        self.car.lateral_offset = Fixed::ZERO;
        self.car.off_road = false;
        self.car.airborne = false;
        self.car.vy = Fixed::ZERO;
    }

    pub fn step(&mut self, dt_raw: Fixed, input: DriveInput) {
        let dt = clamp(dt_raw, fx(1, 256), fx(1, 20));
        self.time_s += dt;
        self.banner_timer = (self.banner_timer - dt).max(Fixed::ZERO);
        self.colophon_timer = (self.colophon_timer - dt).max(Fixed::ZERO);
        self.car.landing_shock =
            (self.car.landing_shock - mul_wide(dt, fx(28, 10))).max(Fixed::ZERO);
        self.car.suspension_compress = lerp(
            self.car.suspension_compress,
            Fixed::ZERO,
            (dt * 7).min(Fixed::ONE),
        );

        if self.style_transition.progress < Fixed::ONE {
            self.style_transition.progress =
                (self.style_transition.progress + mul_wide(dt, fx(85, 100))).min(Fixed::ONE);
        }

        if input.reset_to_road {
            self.return_to_road();
        }

        self.schedule.ensure_ahead(self.car.s);
        self.road.ensure_ahead(self.car.s, &self.schedule);

        let blend = self.schedule.blend_at(self.car.s, self.car.x);
        let dominant = blend.dominant();
        let spec = dominant.spec();

        self.lightning_flash = (self.lightning_flash - mul_wide(dt, fx(35, 10))).max(Fixed::ZERO);
        if dominant == WorldId::UpsideDown {
            self.lightning_cooldown -= dt;
            if self.lightning_cooldown <= Fixed::ZERO {
                self.lightning_flash = Fixed::ONE;
                let jitter = (self.car.s.to_int().rem_euclid(5)) * 45;
                self.lightning_cooldown = fx(260 + jitter, 100);
            }
        }

        let smp = self.road.sample_at(self.car.s);
        let ahead_smp = self.road.sample_at(self.car.s + fxi(26));
        let inverted_steer = if abs(smp.roll - PI) < fx(7, 10) {
            -Fixed::ONE
        } else {
            Fixed::ONE
        };

        if self.autopilot {
            let corner_factor = clamp(
                Fixed::ONE - abs(ahead_smp.curvature) * 14,
                fx(62, 100),
                Fixed::ONE,
            );
            let target_speed = mul_wide(spec.target_speed_mps, corner_factor);
            self.car.braking = target_speed + fxi(2) < self.car.speed_mps;
            self.car.speed_mps = lerp(
                self.car.speed_mps,
                target_speed,
                mul_wide(dt, fx(18, 10)).min(Fixed::ONE),
            );
            let desired_lat = fx(11, 10);
            self.car.lateral_offset = lerp(
                self.car.lateral_offset,
                desired_lat,
                mul_wide(dt, fx(32, 10)).min(Fixed::ONE),
            );
            let steer_err = wrap_angle(ahead_smp.heading - self.car.heading);
            self.car.steer_angle =
                clamp(mul_wide(steer_err, fx(14, 10)), fx(-55, 100), fx(55, 100));
            self.car.heading = wrap_angle(
                self.car.heading + mul_wide(steer_err, mul_wide(dt, fx(52, 10)).min(Fixed::ONE)),
            );
            self.car.off_road = false;

            let step_ds = mul_wide(self.car.speed_mps, dt);
            self.car.s += step_ds;
            if !self.car.airborne {
                let next_smp = self.road.sample_at(self.car.s);
                let rx = cos(next_smp.heading);
                let rz = -sin(next_smp.heading);
                self.car.x = next_smp.x + mul_wide(rx, self.car.lateral_offset);
                self.car.z = next_smp.z + mul_wide(rz, self.car.lateral_offset);
            } else {
                self.car.x += mul_wide(sin(self.car.heading), step_ds);
                self.car.z += mul_wide(cos(self.car.heading), step_ds);
            }
        } else {
            let grip = if self.car.off_road {
                fx(62, 100)
            } else {
                Fixed::ONE
            };
            let accel = if input.throttle >= Fixed::ZERO {
                mul_wide(mul_wide(input.throttle, fx(145, 10)), grip)
            } else {
                mul_wide(input.throttle * 22, grip)
            };
            self.car.braking = input.throttle < fx(-1, 10);
            let v2 = mul_wide(self.car.speed_mps, self.car.speed_mps);
            let drag = v2 / 84
                + if self.car.off_road {
                    fx(28, 10)
                } else {
                    fx(65, 100)
                };
            let slope_force = -mul_wide(sin(self.car.pitch), mul_wide(GRAVITY_MPS2, fx(85, 100)));
            if !self.car.airborne {
                self.car.speed_mps = clamp(
                    self.car.speed_mps + mul_wide(accel + slope_force - drag, dt),
                    Fixed::ZERO,
                    fxi(48),
                );
                let steer_cmd = mul_wide(input.steer, inverted_steer);
                self.car.steer_angle = lerp(
                    self.car.steer_angle,
                    mul_wide(steer_cmd, fx(6, 10)),
                    (dt * 9).min(Fixed::ONE),
                );
                let speed_turn = clamp(self.car.speed_mps / 14, fx(25, 100), fx(115, 100));
                let yaw_rate = mul_wide(mul_wide(self.car.steer_angle, speed_turn), fx(19, 10));
                self.car.heading = wrap_angle(self.car.heading + mul_wide(yaw_rate, dt));
            }
            let step_ds = mul_wide(self.car.speed_mps, dt);
            let nx = self.car.x + mul_wide(sin(self.car.heading), step_ds);
            let nz = self.car.z + mul_wide(cos(self.car.heading), step_ds);
            let (near_smp, lat, _) = self.road.nearest_sample(nx, nz, self.car.s);
            let rail = ROAD_HALF_WIDTH - fx(8, 10);
            if matches!(
                near_smp.structure,
                RoadStructure::Bridge | RoadStructure::Tunnel | RoadStructure::Corkscrew
            ) && abs(lat) > rail
            {
                let clamped_lat = clamp(lat, -rail, rail);
                let rx = cos(near_smp.heading);
                let rz = -sin(near_smp.heading);
                self.car.x = near_smp.x + mul_wide(rx, clamped_lat);
                self.car.z = near_smp.z + mul_wide(rz, clamped_lat);
                self.car.heading = lerp(self.car.heading, near_smp.heading, fx(35, 100));
                self.car.lateral_offset = clamped_lat;
                self.car.off_road = false;
            } else {
                self.car.x = nx;
                self.car.z = nz;
                self.car.lateral_offset = lat;
                self.car.off_road = abs(lat) > ROAD_HALF_WIDTH + fx(8, 10);
            }
            self.car.s = near_smp.s.max(self.car.s - fxi(2));
        }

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
            let centripetal = mul_wide(mul_wide(self.car.speed_mps, self.car.speed_mps), crest_k);
            if centripetal > mul_wide(GRAVITY_MPS2, fx(118, 100)) && self.car.speed_mps > fxi(22) {
                self.car.airborne = true;
                self.car.air_time = Fixed::ZERO;
                self.car.vy = mul_wide(cur_smp.grade, self.car.speed_mps).max(fx(26, 10));
            } else {
                self.car.y = surface_y;
                self.car.vy = mul_wide(cur_smp.grade, self.car.speed_mps);
            }
        }

        if self.car.airborne {
            self.car.air_time += dt;
            self.car.vy -= mul_wide(GRAVITY_MPS2, dt);
            self.car.y += mul_wide(self.car.vy, dt);
            if self.car.y <= surface_y {
                let impact = (-self.car.vy).max(Fixed::ZERO);
                self.car.y = surface_y;
                self.car.vy = Fixed::ZERO;
                self.car.airborne = false;
                self.car.landing_shock = clamp(impact / 9, fx(15, 100), Fixed::ONE);
                self.car.suspension_compress = clamp(impact / 11, fx(1, 10), fx(85, 100));
                if self.car.air_time > fx(3, 4) {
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

        let target_pitch = if self.car.airborne {
            clamp(
                mul_wide(self.car.vy, fx(35, 1000)),
                fx(-35, 100),
                fx(35, 100),
            )
        } else {
            clamp(cur_smp.grade, fx(-2, 10), fx(2, 10))
        };
        self.car.pitch = lerp(self.car.pitch, target_pitch, (dt * 8).min(Fixed::ONE));
        self.car.roll = cur_smp.roll;
        self.car.current_structure = cur_smp.structure;
        self.car.wheel_spin += mul_wide(mul_wide(self.car.speed_mps, dt), fx(22, 10));
        self.car.hover.update(self.car.speed_mps, dt);

        if dominant != self.last_world {
            self.last_world = dominant;
            self.banner_world = dominant;
            self.banner_timer = fx(42, 10);
            if self.style.has_colophon() {
                self.colophon_timer = fxi(8);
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
                        && rem > fxi(110)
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
