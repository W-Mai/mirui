use super::FluxRun;
use crate::{
    gameplay::{Mode, Session},
    presentation::camera::Viewpoint,
};
use mirui::{
    core::model::ModelHandle,
    input::event::{
        input::{Key, PhysicalKey},
        lifecycle::{HostFocusChanged, HostVisibilityChanged},
    },
};

#[derive(Clone, Copy)]
pub(crate) enum Control {
    Up,
    Right,
    Down,
    Left,
    Magnet,
    Boost,
}

impl FluxRun {
    pub(crate) fn on_key(&mut self, key: PhysicalKey, pressed: bool, repeat: bool) -> bool {
        if self.exhibition {
            return false;
        }
        let viewpoint = match key {
            PhysicalKey::Digit7 | PhysicalKey::Numpad7 => Some(Viewpoint::Northwest),
            PhysicalKey::Digit8 | PhysicalKey::Numpad8 => Some(Viewpoint::North),
            PhysicalKey::Digit9 | PhysicalKey::Numpad9 => Some(Viewpoint::Northeast),
            PhysicalKey::Digit4 | PhysicalKey::Numpad4 => Some(Viewpoint::West),
            PhysicalKey::Digit5 | PhysicalKey::Numpad5 => Some(Viewpoint::Overhead),
            PhysicalKey::Digit6 | PhysicalKey::Numpad6 => Some(Viewpoint::East),
            PhysicalKey::Digit1 | PhysicalKey::Numpad1 => Some(Viewpoint::Southwest),
            PhysicalKey::Digit2 | PhysicalKey::Numpad2 => Some(Viewpoint::South),
            PhysicalKey::Digit3 | PhysicalKey::Numpad3 => Some(Viewpoint::Southeast),
            PhysicalKey::Digit0 | PhysicalKey::Numpad0 => Some(Viewpoint::Follow),
            _ => None,
        };
        if let Some(viewpoint) = viewpoint {
            if pressed && !repeat {
                self.select_camera(viewpoint);
            }
            return true;
        }
        let control = match key {
            PhysicalKey::ArrowUp | PhysicalKey::KeyW => Control::Up,
            PhysicalKey::ArrowRight | PhysicalKey::KeyD => Control::Right,
            PhysicalKey::ArrowDown | PhysicalKey::KeyS => Control::Down,
            PhysicalKey::ArrowLeft | PhysicalKey::KeyA => Control::Left,
            PhysicalKey::Space | PhysicalKey::KeyJ => Control::Magnet,
            PhysicalKey::ShiftLeft | PhysicalKey::ShiftRight | PhysicalKey::KeyK => Control::Boost,
            PhysicalKey::Escape
            | PhysicalKey::KeyP
            | PhysicalKey::KeyT
            | PhysicalKey::KeyV
            | PhysicalKey::Enter => {
                if pressed && !repeat {
                    match key {
                        PhysicalKey::KeyT => self.set_pilot(self.game.mode != Mode::Auto),
                        PhysicalKey::KeyV => self.cycle_camera(),
                        PhysicalKey::Enter => match self.game.session {
                            Session::Title | Session::Results => self.start(Mode::Manual),
                            Session::Paused => self.menu(),
                            Session::Running | Session::Departed => (),
                        },
                        PhysicalKey::Escape if self.camera_menu => self.toggle_camera_menu(),
                        _ => self.menu(),
                    }
                }
                return true;
            }
            _ => return false,
        };
        set_button(&mut self.held, control, pressed);
        true
    }
}

pub(super) fn set_button(state: &mut u8, control: Control, pressed: bool) {
    let bit = 1 << control as u8;
    if pressed {
        *state |= bit;
    } else {
        *state &= !bit;
    }
}

#[mirui::event]
pub(super) fn key(event: event!(Key), model: model!(FluxRun)) -> bool {
    let Some(key) = event.physical else {
        return false;
    };
    let mut handled = false;
    model.update(|game| {
        handled = game.on_key(key, event.pressed, event.repeat == Some(true));
    });
    handled
}

#[mirui::event]
pub(super) fn focus(event: event!(HostFocusChanged), model: model!(FluxRun)) {
    model.set_focus(event.focused);
}

#[mirui::event]
pub(super) fn visibility(event: event!(HostVisibilityChanged), model: model!(FluxRun)) {
    model.set_visible(event.visible);
}
