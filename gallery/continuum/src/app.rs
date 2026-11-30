use crate::math::{fx, fxi};
use crate::presentation::{CarLivery, SoundCue, cue_id, view::build};
use crate::sim::{
    CameraMode, ContinuumSim, DriveInput, HoverPhase, JournalEntry, SpeedUnit, StyleId, UiLang,
};
use crate::world::{RoadStructure, SkyMood, WorldId};
use mirui::{
    core::model::ModelHandle,
    ecs::DeltaTimeMs,
    input::event::{
        input::Key,
        lifecycle::{HostFocusChanged, HostVisibilityChanged},
    },
    prelude::*,
};
use mirui_sprite_stack::{SpriteStackPlugin, StackStage};

mod input;

pub const VIEWPORT: (u16, u16) = (960, 560);
pub const COMPACT_VIEWPORT: (u16, u16) = (128, 128);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MenuTab {
    #[default]
    None,
    World,
    Style,
    Camera,
    Surveyor,
    Journal,
    Settings,
}

/// Compact observed HUD snapshot so `ui!` widgets stay fast and allocation-minimal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HudSnapshot {
    pub station_m: u32,
    pub speed_kmh: u16,
    pub elevation_m: i32,
    pub grade_tenths: i16,
    pub world: WorldId,
    pub next_world: Option<WorldId>,
    pub structure: RoadStructure,
    pub structure_rem_m: u16,
    pub style: StyleId,
    pub split_style: Option<StyleId>,
    pub split_pct: u8,
    pub camera: CameraMode,
    pub unit: SpeedUnit,
    pub lang: UiLang,
    pub sky_mood: SkyMood,
    pub current_sky_pin: Option<SkyMood>,
    pub world_mask: u16,
    pub livery: CarLivery,
    pub autopilot: bool,
    pub hovering: bool,
    pub airborne: bool,
    pub off_road: bool,
    pub wallpaper: bool,
    pub inset_radar: bool,
    pub banner_world: Option<WorldId>,
    pub surveyor_active: bool,
    pub hud_dimmed: bool,
    pub journal_count: u8,
}

impl HudSnapshot {
    fn from_sim(sim: &ContinuumSim, livery: CarLivery, hud_dimmed: bool) -> Self {
        let blend = sim.current_blend();
        let smp = sim.current_road_sample();
        let rem = sim
            .road
            .structure_remaining_m(sim.car.s)
            .map(|(_, m)| m.to_int().max(0) as u16)
            .unwrap_or(0);
        Self {
            station_m: sim.car.s.max(Fixed::ZERO).to_int() as u32,
            speed_kmh: sim.car.speed_kmh().clamp(Fixed::ZERO, fxi(999)).to_int() as u16,
            elevation_m: sim.car.y.to_int(),
            grade_tenths: (smp.grade * 1000).to_int() as i16,
            world: blend.primary,
            next_world: if blend.is_transition() {
                Some(blend.secondary)
            } else {
                None
            },
            structure: sim.car.current_structure,
            structure_rem_m: rem,
            style: sim.style,
            split_style: sim.split_curtain.map(|(s, _)| s),
            split_pct: sim
                .split_curtain
                .map(|(_, r)| (r * 100).to_int().clamp(0, 100) as u8)
                .unwrap_or(50),
            camera: sim.camera_mode,
            unit: sim.unit,
            lang: sim.lang,
            sky_mood: sim.schedule.sky_for(blend.dominant()),
            current_sky_pin: sim.schedule.world_sky_pin(blend.dominant()),
            world_mask: sim.schedule.enabled_mask(),
            livery,
            autopilot: sim.autopilot,
            hovering: matches!(
                sim.car.hover.phase,
                HoverPhase::Folding | HoverPhase::Hovering
            ),
            airborne: sim.car.airborne,
            off_road: sim.car.off_road,
            wallpaper: sim.wallpaper_mode,
            inset_radar: sim.inset_radar,
            banner_world: (sim.banner_timer > fx(5, 100)).then_some(sim.banner_world),
            surveyor_active: sim.road.surveyor_pin.active,
            hud_dimmed,
            journal_count: sim.journal.len() as u8,
        }
    }
}

#[mirui::model]
pub struct ContinuumApp {
    pub(crate) stage: model!(owned StackStage),
    pub(crate) sim: ContinuumSim,
    #[observe]
    pub(crate) revision: u64,
    #[observe]
    pub hud: HudSnapshot,
    #[observe]
    pub(crate) menu: MenuTab,
    pub(crate) livery: CarLivery,
    pub(crate) pending_cue: Option<SoundCue>,
    pub(super) held: u8,
    pub(super) idle_s: Fixed,
    focused: bool,
    suspended: bool,
    prev_hovering: bool,
    prev_world: WorldId,
    prev_corkscrew: bool,
}

impl Default for ContinuumApp {
    fn default() -> Self {
        Self::new()
    }
}

impl ContinuumApp {
    pub fn new() -> Self {
        let sim = ContinuumSim::new(0x434f_4e54);
        let livery = CarLivery::PearlIvory;
        let hud = HudSnapshot::from_sim(&sim, livery, false);
        let prev_hovering = hud.hovering;
        let prev_world = hud.world;
        Self {
            stage: StackStage::bounded(0).into(),
            sim,
            revision: 1,
            hud,
            menu: MenuTab::None,
            livery,
            pending_cue: None,
            held: 0,
            idle_s: Fixed::ZERO,
            focused: true,
            suspended: false,
            prev_hovering,
            prev_world,
            prev_corkscrew: false,
        }
    }

    fn refresh(&mut self) {
        let dimmed = self.sim.autopilot && self.menu == MenuTab::None && self.idle_s >= fxi(30);
        self.hud = HudSnapshot::from_sim(&self.sim, self.livery, dimmed);
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn wake_hud(&mut self) {
        self.idle_s = Fixed::ZERO;
    }

    pub fn journal_entry(&self, idx: usize) -> Option<JournalEntry> {
        self.sim.journal.recent(idx)
    }
}

#[mirui::model]
impl ContinuumApp {
    pub fn advance(&mut self, delta_ms: u32) {
        if self.suspended {
            return;
        }
        let dt = fx(delta_ms.clamp(1, 50) as i32, 1000);
        if self.sim.autopilot && self.menu == MenuTab::None && self.held == 0 {
            self.idle_s = (self.idle_s + dt).min(fxi(60));
        } else {
            self.idle_s = Fixed::ZERO;
        }
        let bit = |k: input::DriveKey| (self.held & (1 << k as u8)) != 0;
        let throttle = if bit(input::DriveKey::Up) {
            Fixed::ONE
        } else if bit(input::DriveKey::Down) {
            -Fixed::ONE
        } else {
            Fixed::ZERO
        };
        let steer = if bit(input::DriveKey::Right) {
            Fixed::ONE
        } else if bit(input::DriveKey::Left) {
            -Fixed::ONE
        } else {
            Fixed::ZERO
        };

        let prev_shock = self.sim.car.landing_shock;
        let prev_bump = self.sim.car.collision_shock;
        let prev_flash = self.sim.lightning_flash;
        self.sim.step(
            dt,
            DriveInput {
                throttle,
                steer,
                reset_to_road: false,
            },
        );

        let cur_world = self.sim.current_blend().dominant();
        let cur_hover = matches!(
            self.sim.car.hover.phase,
            HoverPhase::Folding | HoverPhase::Hovering
        );
        let cur_corkscrew = self.sim.car.current_structure == RoadStructure::Corkscrew;

        if cur_world != self.prev_world {
            self.pending_cue = Some(match cur_world {
                WorldId::Cavern => SoundCue::CavernEcho,
                WorldId::Inferno => SoundCue::InfernoRumble,
                WorldId::Abyss => SoundCue::AbyssSonar,
                WorldId::Space => SoundCue::SpaceShimmer,
                _ => SoundCue::WorldCrossing,
            });
            self.prev_world = cur_world;
        } else if cur_corkscrew && !self.prev_corkscrew {
            self.pending_cue = Some(SoundCue::CorkscrewChime);
        } else if cur_hover != self.prev_hovering {
            self.pending_cue = Some(if cur_hover {
                SoundCue::HoverEngage
            } else {
                SoundCue::HoverDisengage
            });
            self.prev_hovering = cur_hover;
        } else if self.sim.car.collision_shock > prev_bump + fx(18, 100) {
            self.pending_cue = Some(SoundCue::CollisionBump);
        } else if self.sim.car.landing_shock > prev_shock + fx(12, 100) {
            self.pending_cue = Some(SoundCue::LandingThud);
        } else if self.sim.lightning_flash > prev_flash + Fixed::HALF {
            self.pending_cue = Some(SoundCue::LightningCrack);
        }
        self.prev_corkscrew = cur_corkscrew;

        self.refresh();
    }

    pub fn set_autopilot(&mut self, enabled: bool) {
        self.sim.autopilot = enabled;
        if enabled {
            self.sim.return_to_road();
        }
        self.refresh();
    }

    pub fn toggle_autopilot(&mut self) {
        self.set_autopilot(!self.sim.autopilot);
    }

    pub fn select_world(&mut self, world: WorldId) {
        self.sim.request_world(world);
        self.pending_cue = Some(SoundCue::WorldCrossing);
        self.refresh();
    }

    pub fn next_world(&mut self) {
        self.sim.next_world();
        self.pending_cue = Some(SoundCue::WorldCrossing);
        self.refresh();
    }

    pub fn jump_to_world(&mut self, world: WorldId) {
        self.sim.schedule.reset_at(self.sim.car.s, world);
        self.sim.road.reset_at(
            self.sim.car.s,
            self.sim.car.x,
            self.sim.car.z,
            &self.sim.schedule,
        );
        self.sim.return_to_road();
        self.sim.seed_living_world();
        self.sim.banner_world = world;
        self.sim.banner_timer = fxi(4);
        self.prev_world = world;
        self.refresh();
    }

    pub fn select_style(&mut self, style: StyleId) {
        self.sim.set_style(style);
        self.pending_cue = Some(SoundCue::StyleBrush);
        self.refresh();
    }

    pub fn cycle_style(&mut self) {
        self.sim.cycle_style();
        self.pending_cue = Some(SoundCue::StyleBrush);
        self.refresh();
    }

    pub fn toggle_split_curtain(&mut self) {
        self.sim.toggle_split_curtain();
        self.pending_cue = Some(SoundCue::StyleBrush);
        self.refresh();
    }

    pub fn nudge_split(&mut self, delta: Fixed) {
        if let Some((_, cur)) = self.sim.split_curtain {
            self.sim.set_split_ratio(cur + delta);
            self.refresh();
        }
    }

    pub fn cycle_camera(&mut self) {
        self.sim.camera_mode = self.sim.camera_mode.next();
        self.refresh();
    }

    pub fn set_camera(&mut self, mode: CameraMode) {
        self.sim.camera_mode = mode;
        self.refresh();
    }

    pub fn cycle_sky_mood(&mut self) {
        self.wake_hud();
        self.sim.cycle_sky_mood();
        self.refresh();
    }

    pub fn cycle_current_world_sky_pin(&mut self) {
        self.wake_hud();
        let w = self.sim.current_blend().dominant();
        self.sim.schedule.cycle_world_sky_pin(w);
        self.refresh();
    }

    pub fn toggle_world_in_loop(&mut self, world: WorldId) {
        self.wake_hud();
        self.sim.schedule.toggle_world(world);
        self.refresh();
    }

    pub fn toggle_unit(&mut self) {
        self.wake_hud();
        self.sim.unit = self.sim.unit.toggle();
        self.refresh();
    }

    pub fn set_unit(&mut self, unit: SpeedUnit) {
        self.wake_hud();
        self.sim.unit = unit;
        self.refresh();
    }

    pub fn toggle_lang(&mut self) {
        self.wake_hud();
        self.sim.lang = self.sim.lang.toggle();
        self.refresh();
    }

    pub fn set_lang(&mut self, lang: UiLang) {
        self.wake_hud();
        self.sim.lang = lang;
        self.refresh();
    }

    pub fn cycle_livery(&mut self) {
        self.livery = self.livery.next();
        self.refresh();
    }

    pub fn toggle_wallpaper(&mut self) {
        self.sim.wallpaper_mode = !self.sim.wallpaper_mode;
        if self.sim.wallpaper_mode {
            self.menu = MenuTab::None;
        }
        self.refresh();
    }

    pub fn toggle_radar(&mut self) {
        self.sim.inset_radar = !self.sim.inset_radar;
        self.refresh();
    }

    pub fn toggle_menu(&mut self, tab: MenuTab) {
        self.wake_hud();
        self.menu = if self.menu == tab { MenuTab::None } else { tab };
        if self.menu == MenuTab::Surveyor {
            self.sim.camera_mode = CameraMode::Surveyor;
        }
        self.refresh();
    }

    pub fn place_surveyor_pin(&mut self, lateral_m: Fixed, forward_m: Fixed, force_cut: bool) {
        self.sim.place_surveyor_pin(lateral_m, forward_m, force_cut);
        self.sim.camera_mode = CameraMode::Surveyor;
        self.pending_cue = Some(SoundCue::SurveyorPin);
        self.refresh();
    }

    pub fn clear_surveyor_pin(&mut self) {
        self.sim.road.surveyor_pin.active = false;
        self.refresh();
    }

    pub fn jump_journal_slot(&mut self, slot: usize) {
        if let Some(entry) = self.sim.journal.recent(slot) {
            self.sim.jump_to_journal(entry);
            self.menu = MenuTab::None;
            self.pending_cue = Some(SoundCue::WorldCrossing);
            self.refresh();
        }
    }

    pub fn return_to_road(&mut self) {
        self.sim.return_to_road();
        self.refresh();
    }

    pub(super) fn set_focus(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.held = 0;
        }
    }

    pub(super) fn set_visible(&mut self, visible: bool) {
        self.suspended = !visible;
        if !visible {
            self.held = 0;
        }
    }
}

#[mirui::system(order = Animation)]
fn simulate(
    model: model!(ContinuumApp),
    delta: res!(DeltaTimeMs),
    audio: res!(optional mirui::audio::AudioHandle),
) {
    model.advance(u32::from(delta.0));
    let mut cue = None;
    model.update(|state| {
        cue = state.pending_cue.take();
    });
    if let Some(audio) = audio.as_deref()
        && let Some(cue) = cue
    {
        audio.play(cue_id(cue));
    }
}

/// Install Continuum with the adaptive Desktop / Ultra-wide Banner layout.
pub fn setup_app<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
) -> ContinuumAppHandle {
    install(app, root, false)
}

/// Install Continuum with the bounded 128×128 Compact layout for embedded displays.
pub fn setup_compact_app<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
) -> ContinuumAppHandle {
    install(app, root, true)
}

fn install<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
    compact: bool,
) -> ContinuumAppHandle {
    let model = app.add_model(ContinuumApp::new()).finish();
    app.add_plugin(SpriteStackPlugin);
    app.add_system(simulate::system(model.clone()));
    app.on_event(Key::EVENT, input::key::callback(model.clone()));
    app.on_event(
        HostFocusChanged::EVENT,
        input::focus::callback(model.clone()),
    );
    app.on_event(
        HostVisibilityChanged::EVENT,
        input::visibility::callback(model.clone()),
    );
    app.compose(root, build(model.clone(), compact));
    model
}
