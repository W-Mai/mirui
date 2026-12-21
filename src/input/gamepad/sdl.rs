use sdl2::controller::{Axis, Button, GameController};

use super::{GamepadBackend, GamepadButton, GamepadSnapshot, MAX_GAMEPADS};
use crate::types::Fixed;

/// Safe SDL2 game-controller backend supporting up to [`MAX_GAMEPADS`] hot-plugged pads.
pub struct SdlGamepadBackend {
    subsystem: Option<sdl2::GameControllerSubsystem>,
    init_attempted: bool,
    controllers: [Option<(u32, GameController)>; MAX_GAMEPADS],
}

impl Default for SdlGamepadBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SdlGamepadBackend {
    pub const fn new() -> Self {
        Self {
            subsystem: None,
            init_attempted: false,
            controllers: [None, None, None, None],
        }
    }

    fn ensure_subsystem(&mut self) -> Option<&sdl2::GameControllerSubsystem> {
        if !self.init_attempted {
            self.init_attempted = true;
            if let Ok(sdl) = sdl2::init()
                && let Ok(subsystem) = sdl.game_controller()
            {
                self.subsystem = Some(subsystem);
            }
        }
        self.subsystem.as_ref()
    }

    fn sync_hotplug(&mut self) {
        let Some(subsystem) = self.subsystem.as_ref() else {
            return;
        };
        subsystem.update();

        for slot in &mut self.controllers {
            if let Some((_, controller)) = slot
                && !controller.attached()
            {
                *slot = None;
            }
        }

        if self.controllers.iter().all(Option::is_some) {
            return;
        }

        let Ok(num) = subsystem.num_joysticks() else {
            return;
        };
        for joy_idx in 0..num {
            if !subsystem.is_game_controller(joy_idx) {
                continue;
            }
            // SAFETY: `joy_idx` is in `0..num` from SDL's live joystick list.
            let raw_id = unsafe {
                sdl2::sys::SDL_JoystickGetDeviceInstanceID(joy_idx as ::core::ffi::c_int)
            };
            if raw_id < 0 {
                continue;
            }
            let instance_id = raw_id as u32;
            if self
                .controllers
                .iter()
                .any(|slot| slot.as_ref().is_some_and(|(id, _)| *id == instance_id))
            {
                continue;
            }
            let Some(empty) = self.controllers.iter_mut().find(|slot| slot.is_none()) else {
                break;
            };
            let Ok(controller) = subsystem.open(joy_idx) else {
                continue;
            };
            *empty = Some((controller.instance_id(), controller));
        }
    }
}

fn axis_signed(raw: i16) -> Fixed {
    // Map -32768..=32767 to Q24.8 -256..=256.
    let bits = (i32::from(raw) * 256 / 32_767).clamp(-256, 256);
    Fixed::from_bits(bits)
}

fn axis_trigger(raw: i16) -> Fixed {
    let bits = (i32::from(raw).max(0) * 256 / 32_767).clamp(0, 256);
    Fixed::from_bits(bits)
}

impl GamepadBackend for SdlGamepadBackend {
    fn poll(&mut self, out: &mut [GamepadSnapshot; MAX_GAMEPADS]) {
        *out = [GamepadSnapshot::default(); MAX_GAMEPADS];
        if self.ensure_subsystem().is_none() {
            return;
        }
        self.sync_hotplug();

        for (dst, slot) in out.iter_mut().zip(self.controllers.iter()) {
            let Some((_, pad)) = slot.as_ref() else {
                continue;
            };
            if !pad.attached() {
                continue;
            }
            let lt = axis_trigger(pad.axis(Axis::TriggerLeft));
            let rt = axis_trigger(pad.axis(Axis::TriggerRight));
            let mut snap = GamepadSnapshot {
                connected: true,
                left_x: axis_signed(pad.axis(Axis::LeftX)),
                left_y: axis_signed(pad.axis(Axis::LeftY)),
                right_x: axis_signed(pad.axis(Axis::RightX)),
                right_y: axis_signed(pad.axis(Axis::RightY)),
                left_trigger: lt,
                right_trigger: rt,
                buttons: 0,
            };
            snap.set_button(GamepadButton::South, pad.button(Button::A));
            snap.set_button(GamepadButton::East, pad.button(Button::B));
            snap.set_button(GamepadButton::West, pad.button(Button::X));
            snap.set_button(GamepadButton::North, pad.button(Button::Y));
            snap.set_button(GamepadButton::LeftBumper, pad.button(Button::LeftShoulder));
            snap.set_button(
                GamepadButton::RightBumper,
                pad.button(Button::RightShoulder),
            );
            snap.set_button(GamepadButton::LeftTrigger, lt > Fixed::HALF);
            snap.set_button(GamepadButton::RightTrigger, rt > Fixed::HALF);
            snap.set_button(GamepadButton::Select, pad.button(Button::Back));
            snap.set_button(GamepadButton::Start, pad.button(Button::Start));
            snap.set_button(GamepadButton::LeftStick, pad.button(Button::LeftStick));
            snap.set_button(GamepadButton::RightStick, pad.button(Button::RightStick));
            snap.set_button(GamepadButton::DPadUp, pad.button(Button::DPadUp));
            snap.set_button(GamepadButton::DPadDown, pad.button(Button::DPadDown));
            snap.set_button(GamepadButton::DPadLeft, pad.button(Button::DPadLeft));
            snap.set_button(GamepadButton::DPadRight, pad.button(Button::DPadRight));
            *dst = snap;
        }
    }
}
