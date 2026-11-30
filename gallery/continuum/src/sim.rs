use crate::math::{PI, abs, clamp, cos, fx, fxi, hash_u32, lerp, mul_wide, sin, wrap_angle};
use crate::world::{
    PropKind, ROAD_HALF_WIDTH, RoadNetwork, RoadSample, RoadStructure, SkyMood, SurveyorPin,
    WorldBlend, WorldId, WorldProp, WorldSchedule, collect_visible_props, shaped_ground_height,
};
use mirui::types::Fixed;

pub const HOVER_ENGAGE_MPS: Fixed = fx(1111, 100); // 40 km/h
pub const HOVER_DISENGAGE_MPS: Fixed = fx(556, 100); // 20 km/h
pub const GRAVITY_MPS2: Fixed = fx(981, 100);
pub const JOURNAL_CAP: usize = 16;
pub const TRAFFIC_CAP: usize = 6;
pub const CRITTER_CAP: usize = 12;
pub const SCORCH_CAP: usize = 6;

/// Visual stylization mode for `SceneLayers::post_tile` (8 curated styles).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum StyleId {
    #[default]
    Voxel = 0,
    Ink = 1,
    Qianjiang = 2,
    Blueprint = 3,
    Cel = 4,
    Woodblock = 5,
    Pixel = 6,
    Dither = 7,
}

impl StyleId {
    pub const ALL: [Self; 8] = [
        Self::Voxel,
        Self::Ink,
        Self::Qianjiang,
        Self::Blueprint,
        Self::Cel,
        Self::Woodblock,
        Self::Pixel,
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
            Self::Woodblock => "版画",
            Self::Pixel => "像素",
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
            Self::Woodblock => "Woodblock",
            Self::Pixel => "Pixel",
            Self::Dither => "Dither",
        }
    }

    pub const fn has_colophon(self) -> bool {
        matches!(self, Self::Ink | Self::Qianjiang | Self::Woodblock)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpeedUnit {
    #[default]
    Kmh,
    Mph,
}

impl SpeedUnit {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Kmh => Self::Mph,
            Self::Mph => Self::Kmh,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UiLang {
    #[default]
    En,
    Zh,
}

impl UiLang {
    pub const fn toggle(self) -> Self {
        match self {
            Self::En => Self::Zh,
            Self::Zh => Self::En,
        }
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
    pub collision_shock: Fixed,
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
            collision_shock: Fixed::ZERO,
            suspension_compress: Fixed::ZERO,
            hover: HoverRig::default(),
            current_structure: RoadStructure::Ground,
        }
    }
}

/// Oncoming or slow-lane highway traffic car (zero-alloc fixed pool).
#[derive(Clone, Copy, Debug, Default)]
pub struct TrafficCar {
    pub active: bool,
    pub oncoming: bool,
    pub s: Fixed,
    pub lane: Fixed,
    pub speed_mps: Fixed,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub heading: Fixed,
    pub pitch: Fixed,
    pub variant: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CritterKind {
    #[default]
    Deer,
    Bird,
    Bat,
    SporeBurst,
}

/// Ambient roadside wildlife & airborne flocks with knock-up tumble physics.
#[derive(Clone, Copy, Debug, Default)]
pub struct Critter {
    pub active: bool,
    pub kind: CritterKind,
    pub s: Fixed,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub vx: Fixed,
    pub vy: Fixed,
    pub vz: Fixed,
    pub yaw: Fixed,
    pub tumble: Fixed,
    pub knocked: bool,
    pub life_s: Fixed,
    pub variant: u8,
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

/// Charred ground scorch crater left by every 5th Upside-Down lightning strike.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScorchMark {
    pub active: bool,
    pub x: Fixed,
    pub y: Fixed,
    pub z: Fixed,
    pub heading: Fixed,
    pub age_s: Fixed,
}

pub struct ContinuumSim {
    pub schedule: WorldSchedule,
    pub road: RoadNetwork,
    pub car: CarState,
    pub traffic: [TrafficCar; TRAFFIC_CAP],
    pub critters: [Critter; CRITTER_CAP],
    pub scorches: [ScorchMark; SCORCH_CAP],
    pub journal: FieldJournal,
    pub autopilot: bool,
    pub style: StyleId,
    pub style_transition: StyleTransition,
    pub split_curtain: Option<(StyleId, Fixed)>,
    pub camera_mode: CameraMode,
    pub unit: SpeedUnit,
    pub lang: UiLang,
    pub inset_radar: bool,
    pub wallpaper_mode: bool,
    pub time_s: Fixed,
    pub banner_timer: Fixed,
    pub banner_world: WorldId,
    pub colophon_timer: Fixed,
    pub lightning_flash: Fixed,
    pub upside_dwell_s: Fixed,
    lightning_cooldown: Fixed,
    lightning_count: u32,
    scorch_cursor: usize,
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

        let mut sim = Self {
            schedule,
            road,
            car,
            traffic: [TrafficCar::default(); TRAFFIC_CAP],
            critters: [Critter::default(); CRITTER_CAP],
            scorches: [ScorchMark::default(); SCORCH_CAP],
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
            unit: SpeedUnit::Kmh,
            lang: UiLang::En,
            inset_radar: true,
            wallpaper_mode: false,
            time_s: Fixed::ZERO,
            banner_timer: fxi(4),
            banner_world: WorldId::Alpine,
            colophon_timer: fxi(8),
            lightning_flash: Fixed::ZERO,
            upside_dwell_s: Fixed::ZERO,
            lightning_cooldown: fx(32, 10),
            lightning_count: 0,
            scorch_cursor: 0,
            last_world: WorldId::Alpine,
            last_structure: smp.structure,
        };
        sim.seed_living_world();
        sim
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
        self.seed_living_world();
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
        self.car.collision_shock =
            (self.car.collision_shock - mul_wide(dt, fx(32, 10))).max(Fixed::ZERO);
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
        for sc in &mut self.scorches {
            if sc.active {
                sc.age_s += dt;
                if sc.age_s > fxi(14) {
                    sc.active = false;
                }
            }
        }
        if dominant == WorldId::UpsideDown {
            self.upside_dwell_s = (self.upside_dwell_s + dt).min(fxi(90));
            self.lightning_cooldown -= dt;
            if self.lightning_cooldown <= Fixed::ZERO {
                self.lightning_flash = Fixed::ONE;
                self.lightning_count = self.lightning_count.wrapping_add(1);
                // Every 5th bolt strikes the highway ahead, stamping a glowing scorch crater.
                if self.lightning_count.is_multiple_of(5) {
                    let strike = self.road.sample_at(self.car.s + fxi(34));
                    self.scorches[self.scorch_cursor] = ScorchMark {
                        active: true,
                        x: strike.x,
                        y: strike.y,
                        z: strike.z,
                        heading: strike.heading,
                        age_s: Fixed::ZERO,
                    };
                    self.scorch_cursor = (self.scorch_cursor + 1) % SCORCH_CAP;
                }
                let jitter = (self.car.s.to_int().rem_euclid(5)) * 45;
                self.lightning_cooldown = fx(260 + jitter, 100);
            }
        } else {
            self.upside_dwell_s = (self.upside_dwell_s - dt * 3).max(Fixed::ZERO);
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
            let mut desired_lat = fx(135, 100);
            // Smoothly shift into passing lane if a slower same-way traffic car sits directly ahead.
            for tc in &self.traffic {
                if tc.active
                    && !tc.oncoming
                    && tc.s > self.car.s
                    && tc.s < self.car.s + fxi(48)
                    && abs(tc.lane - desired_lat) < fx(18, 10)
                {
                    desired_lat = fx(-135, 100);
                    break;
                }
            }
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

        self.update_traffic_and_critters(dt, dominant);
        if !self.autopilot && self.car.off_road {
            self.resolve_offroad_obstacle_collisions();
        }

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

    pub fn seed_living_world(&mut self) {
        let dominant = self.current_blend().dominant();
        for i in 0..TRAFFIC_CAP {
            self.respawn_traffic_slot(i, fxi(48 + (i as i32) * 38), dominant);
        }
        for i in 0..CRITTER_CAP {
            self.respawn_critter_slot(i, fxi(28 + (i as i32) * 22), dominant);
        }
    }

    fn world_has_traffic(world: WorldId) -> bool {
        matches!(
            world,
            WorldId::Alpine
                | WorldId::Hills
                | WorldId::Valley
                | WorldId::Coast
                | WorldId::Desert
                | WorldId::City
                | WorldId::Heaven
        )
    }

    fn respawn_traffic_slot(&mut self, slot: usize, ahead_m: Fixed, dominant: WorldId) {
        if !Self::world_has_traffic(dominant) {
            self.traffic[slot].active = false;
            return;
        }
        let h = hash_u32(
            self.road.seed ^ (slot as u32).wrapping_mul(0x9e37_79b1) ^ (self.car.s.to_int() as u32),
        );
        let oncoming = (slot & 1) == 0;
        let s = (self.car.s + ahead_m).clamp(self.road.first_s(), self.road.last_s());
        let smp = self.road.sample_at(s);
        let lane = if oncoming {
            fx(-195, 100)
        } else {
            fx(195, 100)
        };
        let speed = if oncoming {
            -fxi(15 + ((h & 7) as i32))
        } else {
            fxi(14 + ((h & 7) as i32))
        };
        let rx = cos(smp.heading);
        let rz = -sin(smp.heading);
        self.traffic[slot] = TrafficCar {
            active: true,
            oncoming,
            s,
            lane,
            speed_mps: speed,
            x: smp.x + mul_wide(rx, lane),
            y: smp.y,
            z: smp.z + mul_wide(rz, lane),
            heading: if oncoming {
                wrap_angle(smp.heading + PI)
            } else {
                smp.heading
            },
            pitch: if oncoming {
                -clamp(smp.grade, fx(-2, 10), fx(2, 10))
            } else {
                clamp(smp.grade, fx(-2, 10), fx(2, 10))
            },
            variant: ((h >> 4) & 3) as u8,
        };
    }

    fn respawn_critter_slot(&mut self, slot: usize, ahead_m: Fixed, dominant: WorldId) {
        let kind = match dominant {
            WorldId::Alpine | WorldId::Hills | WorldId::Valley => {
                if slot.is_multiple_of(3) {
                    CritterKind::Bird
                } else {
                    CritterKind::Deer
                }
            }
            WorldId::Coast | WorldId::Heaven => CritterKind::Bird,
            WorldId::Cavern | WorldId::UpsideDown => CritterKind::Bat,
            _ => {
                self.critters[slot].active = false;
                return;
            }
        };
        let h = hash_u32(
            self.road.seed
                ^ 0x517c_c1b7
                ^ (slot as u32).wrapping_mul(0x85eb_ca6b)
                ^ (self.car.s.to_int() as u32),
        );
        let s = (self.car.s + ahead_m).clamp(self.road.first_s(), self.road.last_s());
        let smp = self.road.sample_at(s);
        let rx = cos(smp.heading);
        let rz = -sin(smp.heading);
        let side = if (h & 1) == 0 {
            Fixed::ONE
        } else {
            -Fixed::ONE
        };
        let (lat, y, yaw) = match kind {
            CritterKind::Deer => {
                let d = ROAD_HALF_WIDTH + fx(22, 10) + fx((((h >> 3) & 15) as i32) * 9, 10);
                let l = mul_wide(side, d);
                let px = smp.x + mul_wide(rx, l);
                let pz = smp.z + mul_wide(rz, l);
                let py = shaped_ground_height(&self.road, &self.schedule, px, pz, s);
                (l, py, smp.heading + fx((((h >> 8) & 15) as i32) * 4, 10))
            }
            CritterKind::Bird | CritterKind::Bat => {
                let l = mul_wide(side, fx(4 + (((h >> 3) & 15) as i32), 1));
                let alt = smp.y + fxi(7 + (((h >> 8) & 7) as i32));
                (
                    l,
                    alt,
                    smp.heading + fx((((h >> 12) & 7) as i32 - 3) * 3, 10),
                )
            }
            CritterKind::SporeBurst => (Fixed::ZERO, smp.y, smp.heading),
        };
        self.critters[slot] = Critter {
            active: true,
            kind,
            s,
            x: smp.x + mul_wide(rx, lat),
            y,
            z: smp.z + mul_wide(rz, lat),
            vx: mul_wide(
                sin(yaw),
                if kind == CritterKind::Deer {
                    fx(12, 10)
                } else {
                    fxi(8)
                },
            ),
            vy: Fixed::ZERO,
            vz: mul_wide(
                cos(yaw),
                if kind == CritterKind::Deer {
                    fx(12, 10)
                } else {
                    fxi(8)
                },
            ),
            yaw,
            tumble: Fixed::ZERO,
            knocked: false,
            life_s: fxi(12),
            variant: ((h >> 16) & 3) as u8,
        };
    }

    fn update_traffic_and_critters(&mut self, dt: Fixed, dominant: WorldId) {
        let allow_traffic = Self::world_has_traffic(dominant);
        for i in 0..TRAFFIC_CAP {
            let mut tc = self.traffic[i];
            if !allow_traffic {
                self.traffic[i].active = false;
                continue;
            }
            if !tc.active || tc.s < self.car.s - fxi(45) || tc.s > self.car.s + fxi(300) {
                let ahead = fxi(135 + ((i as i32) * 29) % 120);
                self.respawn_traffic_slot(i, ahead, dominant);
                continue;
            }
            tc.s =
                (tc.s + mul_wide(tc.speed_mps, dt)).clamp(self.road.first_s(), self.road.last_s());
            let smp = self.road.sample_at(tc.s);
            let rx = cos(smp.heading);
            let rz = -sin(smp.heading);
            tc.x = smp.x + mul_wide(rx, tc.lane);
            tc.y = smp.y;
            tc.z = smp.z + mul_wide(rz, tc.lane);
            tc.heading = if tc.oncoming {
                wrap_angle(smp.heading + PI)
            } else {
                smp.heading
            };
            let g = clamp(smp.grade, fx(-2, 10), fx(2, 10));
            tc.pitch = if tc.oncoming { -g } else { g };

            // Check vehicle-to-vehicle bump (manual driving or close graze).
            let dx = self.car.x - tc.x;
            let dz = self.car.z - tc.z;
            if abs(dx) < fx(23, 10) && abs(dz) < fx(42, 10) && abs(self.car.y - tc.y) < fxi(3) {
                if !self.autopilot {
                    self.car.speed_mps = mul_wide(self.car.speed_mps, fx(65, 100));
                    self.car.collision_shock = fx(85, 100);
                    self.car.suspension_compress = fx(55, 100);
                }
                tc.active = false;
            }
            self.traffic[i] = tc;
        }

        for i in 0..CRITTER_CAP {
            let mut c = self.critters[i];
            if !c.active {
                let ahead = fxi(65 + ((i as i32) * 23) % 150);
                self.respawn_critter_slot(i, ahead, dominant);
                continue;
            }
            if c.knocked {
                c.life_s -= dt;
                c.vy -= mul_wide(GRAVITY_MPS2, dt);
                c.x += mul_wide(c.vx, dt);
                c.y += mul_wide(c.vy, dt);
                c.z += mul_wide(c.vz, dt);
                c.tumble += mul_wide(dt, fxi(9));
                let ground = shaped_ground_height(&self.road, &self.schedule, c.x, c.z, c.s);
                if c.y <= ground {
                    c.y = ground;
                    c.vy = mul_wide(-c.vy, fx(42, 100));
                    c.vx = mul_wide(c.vx, fx(72, 100));
                    c.vz = mul_wide(c.vz, fx(72, 100));
                }
                if c.life_s <= Fixed::ZERO {
                    c.active = false;
                }
            } else {
                if c.s < self.car.s - fxi(35) || c.s > self.car.s + fxi(240) {
                    let ahead = fxi(95 + ((i as i32) * 19) % 120);
                    self.respawn_critter_slot(i, ahead, dominant);
                    continue;
                }
                match c.kind {
                    CritterKind::Deer => {
                        c.x += mul_wide(c.vx, dt);
                        c.z += mul_wide(c.vz, dt);
                        c.y = shaped_ground_height(&self.road, &self.schedule, c.x, c.z, c.s);
                        // Knock-up ragdoll launch when struck by the player's GT!
                        let dx = c.x - self.car.x;
                        let dz = c.z - self.car.z;
                        if abs(dx) < fx(24, 10)
                            && abs(dz) < fx(32, 10)
                            && abs(c.y - self.car.y) < fx(25, 10)
                        {
                            c.knocked = true;
                            c.life_s = fx(36, 10);
                            let launch = self.car.speed_mps.max(fxi(10));
                            c.vx = mul_wide(sin(self.car.heading), mul_wide(launch, fx(85, 100)))
                                + if dx >= Fixed::ZERO { fxi(4) } else { fxi(-4) };
                            c.vz = mul_wide(cos(self.car.heading), mul_wide(launch, fx(85, 100)));
                            c.vy = mul_wide(launch, fx(42, 100)).clamp(fxi(5), fxi(15));
                            self.car.speed_mps = mul_wide(self.car.speed_mps, fx(86, 100));
                            self.car.collision_shock = fx(68, 100);
                            self.car.suspension_compress = fx(4, 10);
                        }
                    }
                    CritterKind::Bird | CritterKind::Bat => {
                        let flap = sin(self.time_s * 6 + fxi(i as i32));
                        c.x += mul_wide(c.vx, dt);
                        c.z += mul_wide(c.vz, dt);
                        c.y += mul_wide(flap, mul_wide(dt, fx(16, 10)));
                        c.tumble = mul_wide(flap, fx(22, 100));
                    }
                    CritterKind::SporeBurst => {
                        c.life_s -= dt;
                        c.y += mul_wide(c.vy, dt);
                        if c.life_s <= Fixed::ZERO {
                            c.active = false;
                        }
                    }
                }
            }
            self.critters[i] = c;
        }
    }

    /// Resolves solid impacts against roadside trees, stone walls, and towers when driving off-road.
    fn resolve_offroad_obstacle_collisions(&mut self) {
        let mut nearby = [WorldProp::default(); 24];
        let count = collect_visible_props(
            &self.road,
            &self.schedule,
            self.car.s,
            self.time_s,
            &mut nearby,
        );
        for prop in &nearby[..count] {
            let radius = match prop.kind {
                PropKind::CityTower | PropKind::Lighthouse | PropKind::HeavenPagoda => fx(46, 10),
                PropKind::PineTree
                | PropKind::BroadleafTree
                | PropKind::Cactus
                | PropKind::BasaltSpire
                | PropKind::CrystalCluster
                | PropKind::StoneWall => fx(22, 10),
                _ => continue,
            };
            let dx = self.car.x - prop.x;
            let dz = self.car.z - prop.z;
            if abs(dx) < radius && abs(dz) < radius {
                let push_x = if dx >= Fixed::ZERO { radius } else { -radius };
                let push_z = if dz >= Fixed::ZERO { radius } else { -radius };
                if abs(dx) >= abs(dz) {
                    self.car.x = prop.x + push_x;
                } else {
                    self.car.z = prop.z + push_z;
                }
                self.car.speed_mps = mul_wide(self.car.speed_mps, fx(32, 100));
                self.car.collision_shock = Fixed::ONE;
                self.car.suspension_compress = fx(75, 100);
                break;
            }
        }
    }
}
