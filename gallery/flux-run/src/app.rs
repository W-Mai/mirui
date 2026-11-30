use crate::{
    gameplay::{Banner, Controls, Cue, Game, Mode, PassageFrame, Session},
    presentation::{
        SceneTone, build,
        camera::{CameraFrame, CameraRig, Viewpoint, steer_on_screen},
    },
    world::District,
};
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
pub(crate) use input::Control;
use input::set_button;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Hud {
    pub session: Session,
    pub mode: Mode,
    pub level: u32,
    pub district: District,
    pub name: &'static str,
    pub cores: u8,
    pub ready: bool,
    pub life: u8,
    pub boost: u8,
    pub combo: u8,
    pub banner: Option<Banner>,
    pub seconds: u32,
    pub revivals: u32,
    pub score: u32,
    pub best: u32,
    pub tether: bool,
    pub target: bool,
}

impl Hud {
    fn from_game(game: &Game) -> Self {
        Self {
            session: game.session,
            mode: game.mode,
            level: game.level,
            district: game.harbor.district,
            name: game.harbor.district.label(),
            cores: game.result.collected,
            ready: game.ready(),
            life: game.life,
            boost: game.boost_energy,
            combo: game.combo,
            banner: game.banner.map(|(b, _)| b),
            seconds: game.result.ticks / 63,
            revivals: game.result.revivals,
            score: if matches!(game.session, Session::Departed | Session::Results) {
                game.total
            } else {
                game.total.saturating_add(game.result.score)
            },
            best: game.best_for_run(),
            tether: game.tether.is_some(),
            target: game.target().is_some(),
        }
    }
}

#[mirui::model]
pub struct FluxRun {
    pub(crate) stage: model!(owned StackStage),
    pub(crate) game: Game,
    pub(crate) compact: bool,
    pub(crate) anim_ticks: u32,
    #[observe]
    pub(crate) revision: u64,
    #[observe]
    pub(crate) tone: SceneTone,
    #[observe]
    pub(crate) hud: Hud,
    #[observe]
    pub(crate) camera_scale: Fixed,
    #[observe]
    pub(crate) passage: Option<PassageFrame>,
    #[observe]
    pub(crate) camera_frame: CameraFrame,
    #[observe]
    pub(crate) camera_menu: bool,
    #[observe]
    pub(crate) exhibition: bool,
    exhibition_ms: u16,
    camera: CameraRig,
    pub(super) held: u8,
    touch: u8,
    suspended: bool,
    focused: bool,
}

impl FluxRun {
    pub fn level(&self) -> u32 {
        self.game.level
    }

    pub fn recovered(&self) -> u8 {
        self.game.result.collected
    }

    fn new(compact: bool, tone: SceneTone) -> Self {
        let game = Game::new(0x4652_554e);
        let camera = CameraRig::new(game.ship.location, &game.harbor);
        Self {
            stage: StackStage::bounded(0).into(),
            hud: Hud::from_game(&game),
            camera_scale: Fixed::from_int(4),
            passage: None,
            camera_frame: camera.frame(game.ship.location, &game.harbor),
            camera_menu: false,
            exhibition: false,
            exhibition_ms: 0,
            anim_ticks: 0,
            revision: 1,
            camera,
            game,
            compact,
            tone,
            held: 0,
            touch: 0,
            suspended: false,
            focused: true,
        }
    }

    fn refresh(&mut self) {
        self.passage = self.game.passage_frame();
        self.camera_frame = self
            .camera
            .frame(self.game.ship.location, &self.game.harbor);
        self.hud = Hud::from_game(&self.game);
        self.revision = self.revision.wrapping_add(1);
    }

    fn clear_controls(&mut self) {
        self.held = 0;
        self.touch = 0;
        self.game.cancel();
    }
}

#[mirui::model]
impl FluxRun {
    #[observe]
    pub(crate) fn viewpoint(&self) -> Viewpoint {
        self.camera.viewpoint()
    }

    pub(crate) fn toggle_camera_menu(&mut self) {
        if self.passage.is_none() {
            self.camera_menu = !self.camera_menu;
        }
    }

    pub(crate) fn select_camera(&mut self, viewpoint: Viewpoint) {
        if self.passage.is_some() {
            return;
        }
        self.camera
            .select(viewpoint, self.game.ship.location, &self.game.harbor);
        self.camera_menu = false;
        self.refresh();
    }

    pub(crate) fn cycle_compact_camera(&mut self) {
        self.select_camera(self.viewpoint().next_compact());
    }

    pub(crate) fn cycle_camera(&mut self) {
        self.select_camera(self.viewpoint().next());
    }

    pub(crate) fn set_tone(&mut self, tone: SceneTone) {
        self.tone = tone;
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn fit_camera(&mut self, size: [u16; 2]) {
        let [width, height] = size;
        self.camera_scale = Fixed::from_ratio(i32::from(width.saturating_sub(16).max(1)), 104)
            .min(Fixed::from_ratio(
                i32::from(height.saturating_sub(16).max(1)),
                86,
            ))
            .min(Fixed::from_int(6));
    }

    pub fn set_autoplay(&mut self, enabled: bool) {
        let exhibition = self.compact && enabled;
        if self.exhibition != exhibition {
            self.exhibition = exhibition;
            self.exhibition_ms = 0;
            if exhibition {
                self.camera_menu = false;
                self.camera.snap(Viewpoint::Follow);
            }
        }
        self.set_pilot(enabled);
    }

    pub(crate) fn set_pilot(&mut self, enabled: bool) {
        if enabled && self.game.session == Session::Title {
            self.start(Mode::Auto);
        } else {
            self.clear_controls();
            self.game
                .set_mode(if enabled { Mode::Auto } else { Mode::Manual });
            self.refresh();
        }
    }

    pub fn start(&mut self, mode: Mode) {
        self.clear_controls();
        self.game.set_mode(mode);
        self.game.start();
        self.refresh();
    }

    pub fn advance(&mut self, delta: u16) {
        if self.suspended || !self.focused {
            self.game.cue = Cue::None;
            return;
        }
        let step = delta.min(100);
        if step > 0 && self.game.session != Session::Paused {
            self.anim_ticks = self.anim_ticks.wrapping_add(u32::from((step / 16).max(1)));
        }
        let buttons = self.held | self.touch;
        let pressed = |control: Control| i8::from(buttons & (1u8 << control as u8) != 0);
        self.game.elapsed_ms(
            delta,
            Controls {
                axis: steer_on_screen(
                    pressed(Control::Right) - pressed(Control::Left),
                    pressed(Control::Up) - pressed(Control::Down),
                    self.camera_frame.yaw,
                ),
                magnet: pressed(Control::Magnet) != 0,
                boost: pressed(Control::Boost) != 0,
            },
        );
        self.camera.tick(step);
        if self.exhibition && self.game.session == Session::Running {
            self.exhibition_ms += step;
            if self.exhibition_ms >= 8_000 {
                self.exhibition_ms -= 8_000;
                self.cycle_compact_camera();
            }
        }
        if self.game.session == Session::Departed {
            self.camera_menu = false;
        }
        self.refresh();
    }

    pub(crate) fn menu(&mut self) {
        self.clear_controls();
        self.game.pause();
        self.refresh();
    }

    pub(crate) fn retry(&mut self) {
        self.clear_controls();
        self.game.restart();
        self.refresh();
    }

    pub(crate) fn title(&mut self) {
        self.clear_controls();
        self.game.session = Session::Title;
        self.refresh();
    }

    pub(crate) fn finish(&mut self) {
        self.clear_controls();
        self.game.finish();
        self.refresh();
    }

    pub(crate) fn button(&mut self, control: Control, down: bool) {
        set_button(&mut self.touch, control, down);
    }

    pub(crate) fn cancel_touch(&mut self, control: Control) {
        set_button(&mut self.touch, control, false);
        if matches!(control, Control::Magnet) {
            self.game.cancel();
        }
    }

    pub(super) fn set_focus(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.clear_controls();
        }
    }

    pub(super) fn set_visible(&mut self, visible: bool) {
        self.suspended = !visible;
        if !visible {
            self.clear_controls();
        }
    }
}

#[mirui::system(order = Animation)]
fn simulate(
    model: model!(FluxRun),
    delta: res!(DeltaTimeMs),
    theme: res!(Theme),
    audio: res!(optional mirui::audio::AudioHandle),
) {
    let tone = SceneTone::from_theme(&theme);
    if tone != model.tone() {
        model.set_tone(tone);
    }
    model.advance(delta.0);
    let cue = model.read(|state| state.game.cue);
    if let Some(audio) = audio.as_deref()
        && cue != Cue::None
    {
        audio.play(crate::presentation::sound::id(cue));
    }
}

/// Install the game with the desktop layout and 2x pixel-art resolution policy.
pub fn setup_app<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
) -> FluxRunHandle {
    install(app, root, false)
}

/// Install the same game with the Compact layout for a 128×128 display.
pub fn setup_compact_app<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
) -> FluxRunHandle {
    install(app, root, true)
}

fn install<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
    compact: bool,
) -> FluxRunHandle {
    let tone = SceneTone::from_theme(app.theme());
    let model = app.add_model(FluxRun::new(compact, tone)).finish();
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

#[cfg(test)]
#[path = "../tests/unit/app.rs"]
mod tests;
