use super::{ContinuumApp, MenuTab};
use crate::math::fx;
use crate::world::WorldId;
use mirui::{
    core::model::ModelHandle,
    input::event::{
        input::{Key, PhysicalKey},
        lifecycle::{HostFocusChanged, HostVisibilityChanged},
    },
};

#[derive(Clone, Copy)]
pub(super) enum DriveKey {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
}

impl ContinuumApp {
    pub(super) fn on_key(&mut self, key: PhysicalKey, pressed: bool, repeat: bool) -> bool {
        if pressed {
            self.wake_hud();
        }
        let drive = match key {
            PhysicalKey::KeyW | PhysicalKey::ArrowUp => Some(DriveKey::Up),
            PhysicalKey::KeyS | PhysicalKey::ArrowDown => Some(DriveKey::Down),
            PhysicalKey::KeyA | PhysicalKey::ArrowLeft => Some(DriveKey::Left),
            PhysicalKey::KeyD | PhysicalKey::ArrowRight => Some(DriveKey::Right),
            _ => None,
        };
        if let Some(dk) = drive {
            let bit = 1u8 << (dk as u8);
            if pressed {
                self.held |= bit;
            } else {
                self.held &= !bit;
            }
            return true;
        }

        if !pressed || repeat {
            return false;
        }

        match key {
            PhysicalKey::KeyP => self.toggle_autopilot(),
            PhysicalKey::KeyV => self.cycle_style(),
            PhysicalKey::KeyN => self.next_world(),
            PhysicalKey::KeyC => self.cycle_camera(),
            PhysicalKey::KeyB => self.toggle_split_curtain(),
            PhysicalKey::KeyH => self.toggle_wallpaper(),
            PhysicalKey::KeyR => self.return_to_road(),
            PhysicalKey::KeyL => self.cycle_livery(),
            PhysicalKey::KeyG => self.toggle_radar(),
            PhysicalKey::KeyT => self.cycle_sky_mood(),
            PhysicalKey::KeyQ => self.nudge_split(fx(-8, 100)),
            PhysicalKey::KeyE => self.nudge_split(fx(8, 100)),
            PhysicalKey::Digit1 => self.select_world(WorldId::Alpine),
            PhysicalKey::Digit2 => self.select_world(WorldId::Hills),
            PhysicalKey::Digit3 => self.select_world(WorldId::Valley),
            PhysicalKey::Digit4 => self.select_world(WorldId::Coast),
            PhysicalKey::Digit5 => self.select_world(WorldId::Desert),
            PhysicalKey::Digit6 => self.select_world(WorldId::City),
            PhysicalKey::Digit7 => self.select_world(WorldId::Cavern),
            PhysicalKey::Digit8 => self.select_world(WorldId::Inferno),
            PhysicalKey::Digit9 => self.select_world(WorldId::Abyss),
            PhysicalKey::Digit0 => self.select_world(WorldId::Heaven),
            PhysicalKey::Minus => self.select_world(WorldId::Space),
            PhysicalKey::Equal => self.select_world(WorldId::UpsideDown),
            PhysicalKey::Escape => {
                if self.menu != MenuTab::None {
                    self.menu = MenuTab::None;
                    self.refresh();
                } else if self.sim.wallpaper_mode {
                    self.toggle_wallpaper();
                }
            }
            _ => return false,
        }
        true
    }
}

#[mirui::event]
pub(super) fn key(event: event!(Key), model: model!(ContinuumApp)) -> bool {
    let Some(physical) = event.physical else {
        return false;
    };
    let mut handled = false;
    model.update(|app| {
        handled = app.on_key(physical, event.pressed, event.repeat == Some(true));
    });
    handled
}

#[mirui::event]
pub(super) fn focus(event: event!(HostFocusChanged), model: model!(ContinuumApp)) {
    model.set_focus(event.focused);
}

#[mirui::event]
pub(super) fn visibility(event: event!(HostVisibilityChanged), model: model!(ContinuumApp)) {
    model.set_visible(event.visible);
}
