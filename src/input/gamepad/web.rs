use wasm_bindgen::JsCast;

use super::{GamepadBackend, GamepadButton, GamepadSnapshot, MAX_GAMEPADS};
use crate::types::Fixed;

/// Browser Gamepad API (`navigator.getGamepads()`) backend.
#[derive(Clone, Copy, Debug, Default)]
pub struct WebGamepadBackend;

impl WebGamepadBackend {
    pub const fn new() -> Self {
        Self
    }
}

fn axis_fixed(axes: &js_sys::Array, index: u32) -> Fixed {
    if index >= axes.length() {
        return Fixed::ZERO;
    }
    let val = axes.get(index).as_f64().unwrap_or(0.0);
    let bits = (val * 256.0).clamp(-256.0, 256.0) as i32;
    Fixed::from_bits(bits)
}

fn button_info(buttons: &js_sys::Array, index: u32) -> (bool, Fixed) {
    if index >= buttons.length() {
        return (false, Fixed::ZERO);
    }
    let Ok(btn) = buttons.get(index).dyn_into::<web_sys::GamepadButton>() else {
        return (false, Fixed::ZERO);
    };
    let val = btn.value();
    let pressed = btn.pressed() || val > 0.5;
    let analog = Fixed::from_bits((val * 256.0).clamp(0.0, 256.0) as i32);
    (pressed, analog)
}

impl GamepadBackend for WebGamepadBackend {
    fn poll(&mut self, out: &mut [GamepadSnapshot; MAX_GAMEPADS]) {
        *out = [GamepadSnapshot::default(); MAX_GAMEPADS];
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(list) = window.navigator().get_gamepads() else {
            return;
        };
        let mut slot_index = 0;
        for i in 0..list.length() {
            if slot_index >= MAX_GAMEPADS {
                break;
            }
            let Ok(pad) = list.get(i).dyn_into::<web_sys::Gamepad>() else {
                continue;
            };
            if !pad.connected() {
                continue;
            }
            let axes = pad.axes();
            let buttons = pad.buttons();
            let (lt_down, lt_val) = button_info(&buttons, 6);
            let (rt_down, rt_val) = button_info(&buttons, 7);
            let mut snap = GamepadSnapshot {
                connected: true,
                left_x: axis_fixed(&axes, 0),
                left_y: axis_fixed(&axes, 1),
                right_x: axis_fixed(&axes, 2),
                right_y: axis_fixed(&axes, 3),
                left_trigger: lt_val,
                right_trigger: rt_val,
                buttons: 0,
            };
            let mapping = [
                (0, GamepadButton::South),
                (1, GamepadButton::East),
                (2, GamepadButton::West),
                (3, GamepadButton::North),
                (4, GamepadButton::LeftBumper),
                (5, GamepadButton::RightBumper),
                (8, GamepadButton::Select),
                (9, GamepadButton::Start),
                (10, GamepadButton::LeftStick),
                (11, GamepadButton::RightStick),
                (12, GamepadButton::DPadUp),
                (13, GamepadButton::DPadDown),
                (14, GamepadButton::DPadLeft),
                (15, GamepadButton::DPadRight),
            ];
            for (idx, button) in mapping {
                let (pressed, _) = button_info(&buttons, idx);
                snap.set_button(button, pressed);
            }
            snap.set_button(GamepadButton::LeftTrigger, lt_down);
            snap.set_button(GamepadButton::RightTrigger, rt_down);
            out[slot_index] = snap;
            slot_index += 1;
        }
    }
}
