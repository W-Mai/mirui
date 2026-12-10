use mirui::prelude::*;
use mirui_sprite_stack::{HeightField, StackStage};

use crate::terrain::{TERRAIN_CELL_SIZE, TERRAIN_ROWS, build_flight_terrain};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FlightMode {
    Hover,
    Cruise,
    Acro,
}

#[model(export)]
pub struct FlightDeck {
    // Live 2.5D scene models (owned directly by this dynamic module)
    pub stage: model!(owned StackStage),
    pub terrain: model!(owned HeightField),
    // Inner Attitude Roll PID gains (tuned live via sliders)
    #[observe]
    pub kp: Fixed,
    #[observe]
    pub ki: Fixed,
    #[observe]
    pub kd: Fixed,
    // Outer runway guidance state
    #[observe]
    pub target_x: Fixed,
    #[observe]
    pub jet_x: Fixed,
    #[observe]
    pub vel_x: Fixed,
    // Inner Roll attitude loop state
    #[observe]
    pub target_roll: Fixed,
    #[observe]
    pub roll: Fixed,
    #[observe]
    pub roll_rate: Fixed,
    #[observe]
    pub roll_int: Fixed,
    // Coupled pitch, altitude & forward flight progress
    #[observe]
    pub pitch: Fixed,
    #[observe]
    pub altitude: Fixed,
    #[observe]
    pub flight_z: Fixed,
    // Avionics mode & UI state
    #[observe]
    pub mode: FlightMode,
    #[observe]
    pub phase: i32,
    #[observe]
    pub step_tick: i32,
    #[observe]
    pub gust: Fixed,
    #[observe]
    pub show_alert: bool,
    #[observe]
    pub compact: bool,
    #[observe]
    pub compact_scope: bool,
}

#[model]
impl FlightDeck {
    pub fn new() -> Self {
        Self {
            stage: StackStage::bounded(4).into(),
            terrain: build_flight_terrain().into(),
            kp: 3.2.into(),
            ki: 0.4.into(),
            kd: 1.5.into(),
            target_x: 10.into(),
            jet_x: (-8).into(),
            vel_x: Fixed::ZERO,
            target_roll: 32.into(),
            roll: (-14).into(),
            roll_rate: Fixed::ZERO,
            roll_int: Fixed::ZERO,
            pitch: 4.into(),
            altitude: 14.into(),
            flight_z: Fixed::ZERO,
            mode: FlightMode::Cruise,
            phase: 0,
            step_tick: 0,
            gust: Fixed::ZERO,
            show_alert: false,
            compact: false,
            compact_scope: false,
        }
    }

    pub fn set_kp(&mut self, v: Fixed) {
        self.kp = v.clamp(0.4.into(), 7.0.into());
        self.excite_bank();
    }

    pub fn set_ki(&mut self, v: Fixed) {
        self.ki = v.clamp(Fixed::ZERO, 3.0.into());
        self.excite_bank();
    }

    pub fn set_kd(&mut self, v: Fixed) {
        self.kd = v.clamp(Fixed::ZERO, 3.0.into());
        self.excite_bank();
    }

    fn excite_bank(&mut self) {
        // Flip commanded runway lane so the roll attitude PID step response shows immediately
        self.target_x = if self.target_x >= Fixed::ZERO {
            (-11).into()
        } else {
            11.into()
        };
        self.step_tick = 0;
    }

    pub fn select_mode(&mut self, mode: FlightMode) {
        self.mode = mode;
        self.step_tick = 0;
        match mode {
            FlightMode::Hover => {
                // HOV: dead-level runway hold under steady asymmetric wing-trim torque (tests Ki)
                self.kp = 2.4.into();
                self.ki = 0.75.into();
                self.kd = 1.9.into();
                self.target_x = Fixed::ZERO;
                self.roll_rate = 55.into();
                self.show_alert = false;
            }
            FlightMode::Cruise => {
                // CRS: balanced cascaded S-lane autopilot tracking
                self.kp = 3.2.into();
                self.ki = 0.4.into();
                self.kd = 1.5.into();
                self.target_x = 10.into();
                self.show_alert = false;
            }
            FlightMode::Acro => {
                // ACR: underdamped high-P / low-D roll flutter & wide canyon overshoot
                self.kp = 5.8.into();
                self.ki = 0.9.into();
                self.kd = 0.18.into();
                self.target_x = (-13).into();
                self.roll_rate = 140.into();
                self.show_alert = true;
            }
        }
    }

    pub fn cycle_mode(&mut self) {
        let next = match self.mode {
            FlightMode::Hover => FlightMode::Cruise,
            FlightMode::Cruise => FlightMode::Acro,
            FlightMode::Acro => FlightMode::Hover,
        };
        self.select_mode(next);
    }

    pub fn trigger_gust(&mut self) {
        let dir: Fixed = if self.roll >= Fixed::ZERO {
            (-1).into()
        } else {
            Fixed::ONE
        };
        self.gust = dir * 260;
        self.roll_rate = self.roll_rate + dir * 155;
        self.pitch = 14.into();
    }

    pub fn toggle_alert(&mut self) {
        self.show_alert = !self.show_alert;
    }

    pub fn toggle_compact_view(&mut self) {
        self.compact_scope = !self.compact_scope;
    }

    pub fn set_compact(&mut self, is_compact: bool) {
        if self.compact != is_compact {
            self.compact = is_compact;
        }
    }

    pub fn is_oscillating(&self) -> bool {
        self.kd < Fixed::from(0.55) && self.kp > 3
    }

    pub fn tick(&mut self) {
        self.phase = (self.phase + 5) % 360;
        self.step_tick += 1;

        // Periodic lane reversals in CRS & ACR so cascaded guidance + roll PID run continuously
        let period = match self.mode {
            FlightMode::Acro => 64,
            _ => 88,
        };
        if self.mode != FlightMode::Hover && self.step_tick >= period {
            self.step_tick = 0;
            let span: Fixed = match self.mode {
                FlightMode::Acro => 13.into(),
                _ => 10.into(),
            };
            self.target_x = if self.target_x > Fixed::ZERO {
                -span
            } else {
                span
            };
        }

        // Advance forward over the repeating canyon runway
        let speed: Fixed = match self.mode {
            FlightMode::Hover => 0.78.into(),
            FlightMode::Cruise => 1.48.into(),
            FlightMode::Acro => 2.19.into(),
        };
        let loop_len = (TERRAIN_ROWS as i32) * TERRAIN_CELL_SIZE;
        let next_z = self.flight_z + speed;
        self.flight_z = if next_z >= loop_len {
            next_z - Fixed::from(loop_len)
        } else {
            next_z
        };

        // 1. OUTER LOOP — Runway lateral guidance commands target bank angle (+deg = bank right -> +x)
        let err_x = self.target_x - self.jet_x;
        self.target_roll = (err_x * Fixed::from(2.27) - self.vel_x * Fixed::from(1.8))
            .clamp((-42).into(), 42.into());

        // 2. INNER LOOP — Tunable Kp / Ki / Kd Attitude Roll PID (derivative-on-measurement)
        let dt: Fixed = 0.125.into();
        let roll_damp: Fixed = 0.062.into();
        let roll_err = self.target_roll - self.roll;
        self.roll_int = (self.roll_int + roll_err * dt)
            .clamp((-18).into(), 18.into());
        let trim_torque: Fixed = match self.mode {
            FlightMode::Hover => (-32).into(),
            _ => Fixed::ZERO,
        };

        // u = Kp * err + Ki * int - Kd * roll_rate (Betaflight/PX4 style: zero derivative kick)
        let torque = self.kp * roll_err + self.ki * self.roll_int - self.kd * self.roll_rate;
        let roll_accel = (torque - roll_damp * self.roll_rate + self.gust + trim_torque)
            .clamp((-480).into(), 480.into());
        self.roll_rate = (self.roll_rate + roll_accel * dt)
            .clamp((-260).into(), 260.into());
        self.roll = (self.roll + self.roll_rate * dt)
            .clamp((-64).into(), 64.into());

        // 3. REAL AERODYNAMICS — Bank angle generates lateral lift sin(roll) & vertical lift drop
        let lift_lat = Fixed::sin_deg(self.roll) * 34;
        let lat_drag = self.vel_x * Fixed::from(0.59);
        self.vel_x = (self.vel_x + (lift_lat - lat_drag) * dt)
            .clamp((-36).into(), 36.into());
        self.jet_x = (self.jet_x + self.vel_x * dt)
            .clamp((-16).into(), 16.into());

        // Vertical lift loss during steep banks: (1 - cos(roll)) naturally dips nose & altitude
        let lift_loss = Fixed::ONE - Fixed::cos_deg(self.roll);
        let target_pitch = Fixed::from(3)
            + self.gust.abs() * Fixed::from(0.047)
            - lift_loss * 14;
        self.pitch = self.pitch + (target_pitch - self.pitch) * Fixed::from(0.375);

        let bob = Fixed::cos_deg(self.phase.into()) * Fixed::from(0.7);
        self.altitude = (Fixed::from(14) + bob - lift_loss * 9)
            .clamp(5.into(), 22.into());

        if self.gust.abs() > 6 {
            self.gust = self.gust * Fixed::from(0.81);
        } else if self.gust != Fixed::ZERO {
            self.gust = Fixed::ZERO;
        }
    }
}

#[timer(every = 33, export)]
pub fn flight_tick(state: model!(FlightDeck)) {
    state.tick();
}
