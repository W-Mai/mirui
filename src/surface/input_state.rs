use alloc::collections::VecDeque;

use crate::input::event::input::{InputEvent, PointerButton, PointerKind, WHEEL_LINE_PIXELS};
use crate::types::Fixed;

/// Driver-agnostic axis events fed into [`PointerState`]. Each backend
/// translates its native input protocol (Linux evdev, NuttX
/// `touch_sample_s`, etc.) into a stream of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputAxis {
    Slot(u8),
    TrackingId(i32),
    AbsX(i32),
    AbsY(i32),
    #[cfg(any(test, target_os = "linux"))]
    RelX(i32),
    #[cfg(any(test, target_os = "linux"))]
    RelY(i32),
    #[cfg(any(test, target_os = "linux"))]
    RelWheel(i32),
    #[cfg(any(test, target_os = "linux"))]
    RelHWheel(i32),
    #[cfg(any(test, target_os = "linux"))]
    Button(PointerButton, bool),
    Sync,
}

pub(crate) struct PointerState {
    kind: PointerKind,
    width: u16,
    height: u16,
    abs_min_x: i32,
    abs_max_x: i32,
    abs_min_y: i32,
    abs_max_y: i32,
    slot: u8,
    last_xy: [(Fixed, Fixed); 16],
    last_buttons: [u8; 16],
    dirty: u16,
    wheel_dx: i32,
    wheel_dy: i32,
}

impl PointerState {
    pub(crate) fn new(
        width: u16,
        height: u16,
        abs_min_x: i32,
        abs_max_x: i32,
        abs_min_y: i32,
        abs_max_y: i32,
        kind: PointerKind,
    ) -> Self {
        Self {
            kind,
            width,
            height,
            abs_min_x,
            abs_max_x,
            abs_min_y,
            abs_max_y,
            slot: 0,
            last_xy: [(Fixed::ZERO, Fixed::ZERO); 16],
            last_buttons: [0; 16],
            dirty: 0,
            wheel_dx: 0,
            wheel_dy: 0,
        }
    }

    pub(crate) fn process(&mut self, axis: InputAxis, queue: &mut VecDeque<InputEvent>) {
        match axis {
            InputAxis::Slot(s) => {
                self.slot = s.min(15);
            }
            InputAxis::TrackingId(value) => {
                let i = self.slot as usize;
                let bit = PointerButton::Primary.bit();
                if value < 0 {
                    if self.last_buttons[i] & bit != 0 {
                        let (x, y) = self.last_xy[i];
                        queue.push_back(InputEvent::PointerUp {
                            kind: self.kind,
                            id: self.slot,
                            button: PointerButton::Primary,
                            x,
                            y,
                        });
                        self.last_buttons[i] &= !bit;
                    }
                } else if self.last_buttons[i] & bit == 0 {
                    let (x, y) = self.last_xy[i];
                    queue.push_back(InputEvent::PointerDown {
                        kind: self.kind,
                        id: self.slot,
                        button: PointerButton::Primary,
                        x,
                        y,
                    });
                    self.last_buttons[i] |= bit;
                }
            }
            InputAxis::AbsX(value) => {
                let i = self.slot as usize;
                self.last_xy[i].0 =
                    map_axis(value, self.abs_min_x, self.abs_max_x, self.width as i32);
                self.dirty |= 1 << i;
            }
            InputAxis::AbsY(value) => {
                let i = self.slot as usize;
                self.last_xy[i].1 =
                    map_axis(value, self.abs_min_y, self.abs_max_y, self.height as i32);
                self.dirty |= 1 << i;
            }
            #[cfg(any(test, target_os = "linux"))]
            InputAxis::RelX(delta) => {
                let nx = (self.last_xy[0].0 + Fixed::from_int(delta))
                    .max(Fixed::ZERO)
                    .min(Fixed::from_int(self.width as i32 - 1));
                self.last_xy[0].0 = nx;
                self.dirty |= 1;
            }
            #[cfg(any(test, target_os = "linux"))]
            InputAxis::RelY(delta) => {
                let ny = (self.last_xy[0].1 + Fixed::from_int(delta))
                    .max(Fixed::ZERO)
                    .min(Fixed::from_int(self.height as i32 - 1));
                self.last_xy[0].1 = ny;
                self.dirty |= 1;
            }
            #[cfg(any(test, target_os = "linux"))]
            InputAxis::RelWheel(delta) => self.wheel_dy = self.wheel_dy.saturating_add(delta),
            #[cfg(any(test, target_os = "linux"))]
            InputAxis::RelHWheel(delta) => self.wheel_dx = self.wheel_dx.saturating_add(delta),
            #[cfg(any(test, target_os = "linux"))]
            InputAxis::Button(button, true) => {
                let i = self.slot as usize;
                let bit = button.bit();
                if self.last_buttons[i] & bit == 0 {
                    let (x, y) = self.last_xy[i];
                    queue.push_back(InputEvent::PointerDown {
                        kind: self.kind,
                        id: self.slot,
                        button,
                        x,
                        y,
                    });
                    self.last_buttons[i] |= bit;
                }
            }
            #[cfg(any(test, target_os = "linux"))]
            InputAxis::Button(button, false) => {
                let i = self.slot as usize;
                let bit = button.bit();
                if self.last_buttons[i] & bit != 0 {
                    let (x, y) = self.last_xy[i];
                    queue.push_back(InputEvent::PointerUp {
                        kind: self.kind,
                        id: self.slot,
                        button,
                        x,
                        y,
                    });
                    self.last_buttons[i] &= !bit;
                }
            }
            InputAxis::Sync => {
                let dirty = core::mem::take(&mut self.dirty);
                for i in 0..16 {
                    if dirty & (1 << i) == 0 {
                        continue;
                    }
                    let (x, y) = self.last_xy[i];
                    queue.push_back(InputEvent::PointerMove {
                        kind: self.kind,
                        id: i as u8,
                        x,
                        y,
                    });
                }
                let dx = core::mem::take(&mut self.wheel_dx);
                let dy = core::mem::take(&mut self.wheel_dy);
                if dx != 0 || dy != 0 {
                    let (x, y) = self.last_xy[0];
                    queue.push_back(InputEvent::Wheel {
                        dx: wheel_ticks_to_pixels(dx),
                        dy: wheel_ticks_to_pixels(dy),
                        x,
                        y,
                    });
                }
            }
        }
    }
}

fn wheel_ticks_to_pixels(ticks: i32) -> Fixed {
    Fixed::from_int(
        ticks
            .saturating_mul(WHEEL_LINE_PIXELS.to_int())
            .clamp(Fixed::MIN.to_int(), Fixed::MAX.to_int()),
    )
}

fn map_axis(value: i32, min: i32, max: i32, screen: i32) -> Fixed {
    let span = (max - min).max(1);
    let v = value.saturating_sub(min);
    let scaled = (v as i64 * screen as i64 / span as i64) as i32;
    Fixed::from_int(scaled.max(0).min(screen))
}

#[cfg(test)]
#[path = "../../tests/unit/surface/input_state.rs"]
mod tests;
