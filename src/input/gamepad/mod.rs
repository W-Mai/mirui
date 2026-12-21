//! Cross-platform, zero-allocation gamepad state and backend abstraction.
//!
//! Core types (`GamepadButton`, `Stick`, `GamepadState`, `Gamepads`,
//! `GamepadBackend`) are pure `no_std` with fixed inline storage for up to
//! [`MAX_GAMEPADS`] controllers and radial deadzone normalization in `Fixed`.

use crate::types::Fixed;

#[cfg(all(feature = "sdl-gamepad", not(target_arch = "wasm32")))]
mod sdl;
#[cfg(all(feature = "web-gamepad", target_arch = "wasm32"))]
mod web;

#[cfg(all(feature = "sdl-gamepad", not(target_arch = "wasm32")))]
pub use sdl::SdlGamepadBackend;
#[cfg(all(feature = "web-gamepad", target_arch = "wasm32"))]
pub use web::WebGamepadBackend;

/// Maximum number of concurrently tracked gamepads (fixed stack storage).
pub const MAX_GAMEPADS: usize = 4;

/// Default radial deadzone (~0.18 in Q24.8 `Fixed`).
pub const DEFAULT_DEADZONE: Fixed = Fixed::from_ratio(46, 256);

/// Standard 16-button layout matching W3C Gamepad and SDL GameController maps.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(u8)]
pub enum GamepadButton {
    /// Bottom face button (A / Cross).
    South = 0,
    /// Right face button (B / Circle).
    East = 1,
    /// Left face button (X / Square).
    West = 2,
    /// Top face button (Y / Triangle).
    North = 3,
    LeftBumper = 4,
    RightBumper = 5,
    LeftTrigger = 6,
    RightTrigger = 7,
    Select = 8,
    Start = 9,
    LeftStick = 10,
    RightStick = 11,
    DPadUp = 12,
    DPadDown = 13,
    DPadLeft = 14,
    DPadRight = 15,
}

impl GamepadButton {
    pub const ALL: [Self; 16] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::LeftBumper,
        Self::RightBumper,
        Self::LeftTrigger,
        Self::RightTrigger,
        Self::Select,
        Self::Start,
        Self::LeftStick,
        Self::RightStick,
        Self::DPadUp,
        Self::DPadDown,
        Self::DPadLeft,
        Self::DPadRight,
    ];

    #[inline]
    pub const fn bit(self) -> u16 {
        1_u16 << (self as u8)
    }
}

/// Normalized 2D analog stick vector in `[-1.0, 1.0]`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Stick {
    pub x: Fixed,
    pub y: Fixed,
}

impl Stick {
    pub const ZERO: Self = Self {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    };

    #[inline]
    pub const fn is_zero(self) -> bool {
        self.x.to_bits() == 0 && self.y.to_bits() == 0
    }

    /// Applies circular radial deadzone normalization in pure integer math
    /// (`no_std`, zero floats), smoothly remapping `[deadzone, 1.0]` onto
    /// `[0.0, 1.0]` while clamping diagonal magnitudes to the unit circle.
    pub fn radial_deadzone(raw_x: Fixed, raw_y: Fixed, deadzone: Fixed) -> Self {
        let clamped_x = raw_x.clamp(-Fixed::ONE, Fixed::ONE);
        let clamped_y = raw_y.clamp(-Fixed::ONE, Fixed::ONE);
        let xb = i64::from(clamped_x.to_bits());
        let yb = i64::from(clamped_y.to_bits());
        let mag_sq = (xb * xb + yb * yb) as u64;
        if mag_sq == 0 {
            return Self::ZERO;
        }
        // Q8^2 = Q16; shift by 16 -> Q32 so isqrt yields Q16 magnitude (65536 == 1.0).
        let mag_q16 = (mag_sq << 16).isqrt();
        let dz_bits = deadzone
            .clamp(Fixed::ZERO, Fixed::from_ratio(250, 256))
            .to_bits() as u64;
        let dz_q16 = dz_bits << 8;
        if mag_q16 <= dz_q16 {
            return Self::ZERO;
        }
        let span = (65_536_u64).saturating_sub(dz_q16).max(1);
        let eff_q16 = (((mag_q16 - dz_q16) * 65_536) / span).min(65_536);
        // xb is Q8, eff_q16 / mag_q16 is dimensionless -> result is Q8 in [-256, 256].
        let sx = (xb * (eff_q16 as i64)) / (mag_q16 as i64);
        let sy = (yb * (eff_q16 as i64)) / (mag_q16 as i64);
        Self {
            x: Fixed::from_bits(sx.clamp(-256, 256) as i32),
            y: Fixed::from_bits(sy.clamp(-256, 256) as i32),
        }
    }
}

/// Raw per-slot gamepad sample returned by a [`GamepadBackend`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GamepadSnapshot {
    pub connected: bool,
    pub left_x: Fixed,
    pub left_y: Fixed,
    pub right_x: Fixed,
    pub right_y: Fixed,
    pub left_trigger: Fixed,
    pub right_trigger: Fixed,
    pub buttons: u16,
}

impl GamepadSnapshot {
    /// Sets a button bit inside `self.buttons`.
    #[inline]
    pub fn set_button(&mut self, button: GamepadButton, pressed: bool) {
        if pressed {
            self.buttons |= button.bit();
        } else {
            self.buttons &= !button.bit();
        }
    }
}

/// Processed per-slot gamepad state with radial deadzone and edge detection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GamepadState {
    pub connected: bool,
    pub left_stick: Stick,
    pub right_stick: Stick,
    pub left_trigger: Fixed,
    pub right_trigger: Fixed,
    held: u16,
    just_pressed: u16,
    just_released: u16,
}

impl GamepadState {
    #[inline]
    pub const fn is_down(&self, button: GamepadButton) -> bool {
        self.held & button.bit() != 0
    }

    #[inline]
    pub const fn just_pressed(&self, button: GamepadButton) -> bool {
        self.just_pressed & button.bit() != 0
    }

    #[inline]
    pub const fn just_released(&self, button: GamepadButton) -> bool {
        self.just_released & button.bit() != 0
    }

    /// Return `true` if any button on this gamepad is currently held down.
    #[inline]
    pub const fn is_any_button_down(&self) -> bool {
        self.held != 0
    }

    /// Return `true` if any button in `buttons` is currently held down.
    #[inline]
    pub fn any_down(&self, buttons: &[GamepadButton]) -> bool {
        buttons.iter().any(|&button| self.is_down(button))
    }

    /// Return `true` if any button in `buttons` transitioned down on this tick.
    #[inline]
    pub fn any_just_pressed(&self, buttons: &[GamepadButton]) -> bool {
        buttons.iter().any(|&button| self.just_pressed(button))
    }

    /// Returns `true` when any button, trigger, or stick exceeds deadzone.
    #[inline]
    pub const fn any_input(&self) -> bool {
        self.held != 0
            || !self.left_stick.is_zero()
            || !self.right_stick.is_zero()
            || self.left_trigger.to_bits() > 0
            || self.right_trigger.to_bits() > 0
    }

    /// Digital D-pad directional axis as `(-1 | 0 | 1, -1 | 0 | 1)`.
    pub const fn dpad_axis(&self) -> (i8, i8) {
        let x = (self.is_down(GamepadButton::DPadRight) as i8)
            - (self.is_down(GamepadButton::DPadLeft) as i8);
        let y = (self.is_down(GamepadButton::DPadDown) as i8)
            - (self.is_down(GamepadButton::DPadUp) as i8);
        (x, y)
    }

    /// Combined movement vector: prefers non-zero `left_stick` and falls back
    /// to normalized D-pad direction.
    pub fn move_vector(&self) -> Stick {
        if !self.left_stick.is_zero() {
            return self.left_stick;
        }
        let (dx, dy) = self.dpad_axis();
        if dx == 0 && dy == 0 {
            return Stick::ZERO;
        }
        if dx != 0 && dy != 0 {
            // 1 / sqrt(2) ≈ 181 / 256 in Q24.8.
            let diag = Fixed::from_ratio(181, 256);
            Stick {
                x: if dx > 0 { diag } else { -diag },
                y: if dy > 0 { diag } else { -diag },
            }
        } else {
            Stick {
                x: Fixed::from_int(i32::from(dx)),
                y: Fixed::from_int(i32::from(dy)),
            }
        }
    }

    fn update(&mut self, snapshot: GamepadSnapshot, deadzone: Fixed) {
        if !snapshot.connected {
            let released = self.held;
            *self = Self {
                just_released: released,
                ..Self::default()
            };
            return;
        }
        let prev = self.held;
        let next = snapshot.buttons;
        self.connected = true;
        self.left_stick = Stick::radial_deadzone(snapshot.left_x, snapshot.left_y, deadzone);
        self.right_stick = Stick::radial_deadzone(snapshot.right_x, snapshot.right_y, deadzone);
        self.left_trigger = snapshot.left_trigger.clamp(Fixed::ZERO, Fixed::ONE);
        self.right_trigger = snapshot.right_trigger.clamp(Fixed::ZERO, Fixed::ONE);
        self.held = next;
        self.just_pressed = next & !prev;
        self.just_released = prev & !next;
    }

    fn clear_inputs(&mut self) {
        self.left_stick = Stick::ZERO;
        self.right_stick = Stick::ZERO;
        self.left_trigger = Fixed::ZERO;
        self.right_trigger = Fixed::ZERO;
        self.held = 0;
        self.just_pressed = 0;
        self.just_released = 0;
    }
}

/// Zero-allocation ECS resource storing up to [`MAX_GAMEPADS`] live gamepads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Gamepads {
    slots: [GamepadState; MAX_GAMEPADS],
    active_slot: Option<usize>,
    deadzone: Fixed,
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}

impl Gamepads {
    pub const fn new() -> Self {
        Self {
            slots: [GamepadState {
                connected: false,
                left_stick: Stick::ZERO,
                right_stick: Stick::ZERO,
                left_trigger: Fixed::ZERO,
                right_trigger: Fixed::ZERO,
                held: 0,
                just_pressed: 0,
                just_released: 0,
            }; MAX_GAMEPADS],
            active_slot: None,
            deadzone: DEFAULT_DEADZONE,
        }
    }

    pub const fn deadzone(&self) -> Fixed {
        self.deadzone
    }

    pub fn set_deadzone(&mut self, deadzone: impl Into<Fixed>) {
        self.deadzone = deadzone
            .into()
            .clamp(Fixed::ZERO, Fixed::from_ratio(250, 256));
    }

    pub fn slot(&self, index: usize) -> Option<&GamepadState> {
        self.slots.get(index)
    }

    pub fn connected_count(&self) -> usize {
        self.slots.iter().filter(|pad| pad.connected).count()
    }

    /// Iterates over all currently connected gamepads as `(slot_index, state)`.
    pub fn connected(&self) -> impl Iterator<Item = (usize, &GamepadState)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, pad)| pad.connected)
    }

    /// Returns the most recently active connected gamepad, or the first connected slot.
    pub fn active(&self) -> Option<&GamepadState> {
        if let Some(index) = self.active_slot
            && self.slots[index].connected
        {
            return Some(&self.slots[index]);
        }
        self.slots.iter().find(|pad| pad.connected)
    }

    /// Return `true` if `button` is currently held down on any connected gamepad.
    pub fn is_down(&self, button: GamepadButton) -> bool {
        self.slots
            .iter()
            .any(|pad| pad.connected && pad.is_down(button))
    }

    /// Return `true` if `button` transitioned down on this tick on any connected gamepad.
    pub fn just_pressed(&self, button: GamepadButton) -> bool {
        self.slots
            .iter()
            .any(|pad| pad.connected && pad.just_pressed(button))
    }

    /// Return `true` if `button` transitioned up on this tick on any gamepad
    /// (including a controller that disconnected on this tick).
    pub fn just_released(&self, button: GamepadButton) -> bool {
        self.slots.iter().any(|pad| pad.just_released(button))
    }

    /// Return `true` if any button on any connected gamepad is currently held down.
    pub fn is_any_button_down(&self) -> bool {
        self.slots
            .iter()
            .any(|pad| pad.connected && pad.is_any_button_down())
    }

    /// Return `true` if any button in `buttons` is currently held down on any connected gamepad.
    pub fn any_down(&self, buttons: &[GamepadButton]) -> bool {
        self.slots
            .iter()
            .any(|pad| pad.connected && pad.any_down(buttons))
    }

    /// Return `true` if any button in `buttons` transitioned down on this tick on any connected gamepad.
    pub fn any_just_pressed(&self, buttons: &[GamepadButton]) -> bool {
        self.slots
            .iter()
            .any(|pad| pad.connected && pad.any_just_pressed(buttons))
    }

    pub fn update_slot(&mut self, index: usize, snapshot: GamepadSnapshot) {
        let Some(slot) = self.slots.get_mut(index) else {
            return;
        };
        slot.update(snapshot, self.deadzone);
        if slot.connected && slot.any_input() {
            self.active_slot = Some(index);
        } else if self.active_slot == Some(index) && !slot.connected {
            self.active_slot = self.slots.iter().position(|pad| pad.connected);
        }
    }

    /// Updates all slots from a freshly polled snapshot array; returns `true`
    /// if any connected pad reported active input on this tick.
    pub fn update_all(&mut self, snapshots: &[GamepadSnapshot; MAX_GAMEPADS]) -> bool {
        let mut any_active = false;
        for (index, &snapshot) in snapshots.iter().enumerate() {
            self.update_slot(index, snapshot);
            if self.slots[index].connected && self.slots[index].any_input() {
                any_active = true;
            }
        }
        any_active
    }

    /// Clears all held buttons, sticks, and edge flags (called on app suspend
    /// to prevent stuck inputs across background/foreground transitions).
    pub fn clear_all(&mut self) {
        for slot in &mut self.slots {
            slot.clear_inputs();
        }
    }
}

/// Platform polling source for [`crate::app::plugins::GamepadPlugin`].
pub trait GamepadBackend {
    /// Populate `out` with the latest state of up to [`MAX_GAMEPADS`] pads.
    /// Implementations must avoid per-tick heap allocations.
    fn poll(&mut self, out: &mut [GamepadSnapshot; MAX_GAMEPADS]);
}

/// No-op backend for headless runs or applications injecting snapshots manually.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullGamepadBackend;

impl GamepadBackend for NullGamepadBackend {
    fn poll(&mut self, out: &mut [GamepadSnapshot; MAX_GAMEPADS]) {
        *out = [GamepadSnapshot::default(); MAX_GAMEPADS];
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/gamepad/tests.rs"]
mod tests;
