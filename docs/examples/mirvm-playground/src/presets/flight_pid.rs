use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui::types::Color;
use mirui::ui::{ComputedRect, IgnoreHitTest};
use mirui::ui::widgets::{BackgroundBlur, Button, Canvas, Slider, Text};
use mirui_playground::FlightStage;
use mirui_sprite_stack::{Camera, Pose, Resolution, StackViewport};

// Cascaded Flight Control System (FCS-01):
// Outer runway guidance -> target_roll -> Inner Kp/Ki/Kd Roll PID -> sin(roll) lift -> jet_x
// Alt+Drag camera constants or tune P/I/D live to watch wing rock, damping & lateral tracking!
const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;
const CAMERA_YAW_DEG: i32 = 8;
const CAMERA_PITCH_DEG: i32 = 25;
const CAMERA_SCALE_BITS: i32 = 340;
const STEP_SAMPLES: i32 = 22;

#[model(export)]
pub struct FlightDeck {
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
    pub mode: u8,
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
            kp: Fixed::from_bits(820), // 3.20
            ki: Fixed::from_bits(102), // 0.40
            kd: Fixed::from_bits(384), // 1.50
            target_x: Fixed::from_int(10),
            jet_x: Fixed::from_int(-8),
            vel_x: Fixed::ZERO,
            target_roll: Fixed::from_int(32),
            roll: Fixed::from_int(-14),
            roll_rate: Fixed::ZERO,
            roll_int: Fixed::ZERO,
            pitch: Fixed::from_int(4),
            altitude: Fixed::from_int(14),
            flight_z: Fixed::ZERO,
            mode: 1,
            phase: 0,
            step_tick: 0,
            gust: Fixed::ZERO,
            show_alert: false,
            compact: false,
            compact_scope: false,
        }
    }

    pub fn set_kp(&mut self, v: Fixed) {
        self.kp = v.clamp(Fixed::from_bits(102), Fixed::from_bits(1792)); // 0.40 .. 7.00
        self.excite_bank();
    }

    pub fn set_ki(&mut self, v: Fixed) {
        self.ki = v.clamp(Fixed::ZERO, Fixed::from_bits(768)); // 0.00 .. 3.00
        self.excite_bank();
    }

    pub fn set_kd(&mut self, v: Fixed) {
        self.kd = v.clamp(Fixed::ZERO, Fixed::from_bits(768)); // 0.00 .. 3.00
        self.excite_bank();
    }

    fn excite_bank(&mut self) {
        // Flip commanded runway lane so the roll attitude PID step response shows immediately
        self.target_x = if self.target_x >= Fixed::ZERO {
            Fixed::from_int(-11)
        } else {
            Fixed::from_int(11)
        };
        self.step_tick = 0;
    }

    pub fn select_mode(&mut self, idx: u8) {
        self.mode = idx % 3;
        self.step_tick = 0;
        if self.mode == 0 {
            // HOV: dead-level runway hold under steady asymmetric wing-trim torque (tests Ki)
            self.kp = Fixed::from_bits(614); // 2.40
            self.ki = Fixed::from_bits(192); // 0.75
            self.kd = Fixed::from_bits(486); // 1.90
            self.target_x = Fixed::ZERO;
            self.roll_rate = Fixed::from_int(55);
            self.show_alert = false;
        } else if self.mode == 1 {
            // CRS: balanced cascaded S-lane autopilot tracking
            self.kp = Fixed::from_bits(820); // 3.20
            self.ki = Fixed::from_bits(102); // 0.40
            self.kd = Fixed::from_bits(384); // 1.50
            self.target_x = Fixed::from_int(10);
            self.show_alert = false;
        } else {
            // ACR: underdamped high-P / low-D roll flutter & wide canyon overshoot
            self.kp = Fixed::from_bits(1485); // 5.80
            self.ki = Fixed::from_bits(230);  // 0.90
            self.kd = Fixed::from_bits(46);   // 0.18
            self.target_x = Fixed::from_int(-13);
            self.roll_rate = Fixed::from_int(140);
            self.show_alert = true;
        }
    }

    pub fn cycle_mode(&mut self) {
        let next = (self.mode + 1) % 3;
        self.select_mode(next);
    }

    pub fn trigger_gust(&mut self) {
        let dir = if self.roll >= Fixed::ZERO {
            Fixed::from_int(-1)
        } else {
            Fixed::ONE
        };
        self.gust = dir * Fixed::from_int(260);
        self.roll_rate = self.roll_rate + dir * Fixed::from_int(155);
        self.pitch = Fixed::from_int(14);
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
        self.kd < Fixed::from_bits(140) && self.kp > Fixed::from_bits(768)
    }

    pub fn tick(&mut self) {
        self.phase = (self.phase + 5) % 360;
        self.step_tick = self.step_tick + 1;

        // Periodic lane reversals in CRS & ACR so cascaded guidance + roll PID run continuously
        let period = if self.mode == 2 { 64 } else { 88 };
        if self.mode != 0 && self.step_tick >= period {
            self.step_tick = 0;
            let span = if self.mode == 2 {
                Fixed::from_int(13)
            } else {
                Fixed::from_int(10)
            };
            self.target_x = if self.target_x > Fixed::ZERO {
                -span
            } else {
                span
            };
        }

        // Advance forward over the repeating 32x6=192-unit canyon runway
        let speed = if self.mode == 0 {
            Fixed::from_bits(200)
        } else if self.mode == 1 {
            Fixed::from_bits(380)
        } else {
            Fixed::from_bits(560)
        };
        let next_z = self.flight_z + speed;
        self.flight_z = if next_z >= Fixed::from_int(192) {
            next_z - Fixed::from_int(192)
        } else {
            next_z
        };

        // 1. OUTER LOOP — Runway lateral guidance commands target bank angle (+deg = bank right -> +x)
        let err_x = self.target_x - self.jet_x;
        self.target_roll = (err_x * Fixed::from_bits(580) - self.vel_x * Fixed::from_bits(460))
            .clamp(Fixed::from_int(-42), Fixed::from_int(42));

        // 2. INNER LOOP — Tunable Kp / Ki / Kd Attitude Roll PID (derivative-on-measurement)
        let dt = Fixed::from_bits(32);        // 0.125s physics step
        let roll_damp = Fixed::from_bits(16); // 0.062 tiny aerodynamic roll damping
        let roll_err = self.target_roll - self.roll;
        self.roll_int = (self.roll_int + roll_err * dt)
            .clamp(Fixed::from_int(-18), Fixed::from_int(18));
        let trim_torque = if self.mode == 0 {
            Fixed::from_int(-32)
        } else {
            Fixed::ZERO
        };

        // u = Kp * err + Ki * int - Kd * roll_rate (Betaflight/PX4 style: zero derivative kick)
        let torque = self.kp * roll_err + self.ki * self.roll_int - self.kd * self.roll_rate;
        let roll_accel = (torque - roll_damp * self.roll_rate + self.gust + trim_torque)
            .clamp(Fixed::from_int(-480), Fixed::from_int(480));
        self.roll_rate = (self.roll_rate + roll_accel * dt)
            .clamp(Fixed::from_int(-260), Fixed::from_int(260));
        self.roll = (self.roll + self.roll_rate * dt)
            .clamp(Fixed::from_int(-64), Fixed::from_int(64));

        // 3. REAL AERODYNAMICS — Bank angle generates lateral lift sin(roll) & vertical lift drop
        let lift_lat = Fixed::sin_deg(self.roll) * Fixed::from_int(34);
        let lat_drag = (self.vel_x * Fixed::from_bits(150)) / Fixed::ONE;
        self.vel_x = (self.vel_x + (lift_lat - lat_drag) * dt)
            .clamp(Fixed::from_int(-36), Fixed::from_int(36));
        self.jet_x = (self.jet_x + self.vel_x * dt)
            .clamp(Fixed::from_int(-16), Fixed::from_int(16));

        // Vertical lift loss during steep banks: (1 - cos(roll)) naturally dips nose & altitude
        let lift_loss = Fixed::ONE - Fixed::cos_deg(self.roll);
        let target_pitch = Fixed::from_int(3)
            + (self.gust.abs() * Fixed::from_bits(12)) / Fixed::ONE
            - lift_loss * Fixed::from_int(14);
        self.pitch = self.pitch + ((target_pitch - self.pitch) * Fixed::from_bits(96)) / Fixed::ONE;

        let bob = Fixed::cos_deg(Fixed::from_int(self.phase)) * Fixed::from_bits(180);
        self.altitude = (Fixed::from_int(14) + bob - lift_loss * Fixed::from_int(9))
            .clamp(Fixed::from_int(5), Fixed::from_int(22));

        if self.gust.abs() > Fixed::from_int(6) {
            self.gust = (self.gust * Fixed::from_bits(208)) / Fixed::ONE;
        } else if self.gust != Fixed::ZERO {
            self.gust = Fixed::ZERO;
        }
    }
}

#[component]
struct FlightDeckRoot;

#[component]
struct PidScopeCanvas;

#[timer(every = 33, export)]
fn flight_tick(state: model!(FlightDeck)) {
    state.tick();
}

#[system(order = Animation, export)]
fn drive_flight(
    state: model!(FlightDeck),
    stage: res!(FlightStage),
    decks: query!(ComputedRect; with FlightDeckRoot;),
) {
    for rect in decks {
        if rect.0.w > Fixed::from_int(40) {
            state.set_compact(rect.0.w < Fixed::from_int(400));
        }
    }
    let yaw_crab = (state.vel_x() * Fixed::from_bits(140) / Fixed::ONE)
        .clamp(Fixed::from_int(-22), Fixed::from_int(22));
    stage.set_jet_pose(Pose {
        position: [state.jet_x(), state.altitude(), state.flight_z()],
        yaw: yaw_crab,
        pitch: state.pitch(),
        // StackViewport +roll tilts left wing down; negate so +roll = right wing down (+x turn)
        roll: -state.roll(),
    });
}

#[system(order = Animation, export)]
fn paint_pid_scope(
    state: model!(FlightDeck),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with PidScopeCanvas;),
) {
    let kp = state.kp();
    let ki = state.ki();
    let kd = state.kd();
    let gust = state.gust();
    let cursor_idx = (state.phase() * STEP_SAMPLES) / 360;

    let surface = theme.resolve(ColorToken::SurfaceVariant);
    let outline = theme.resolve(ColorToken::Outline);
    let accent = theme.resolve(ACCENT);
    let safe = theme.resolve(SAFE_COLOR);
    let warn = theme.resolve(WARN_COLOR);
    let ink = theme.resolve(ColorToken::OnSurface);

    for (canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let pad_x = Fixed::from_int(8);
        let pad_top = Fixed::from_int(8);
        let bar_h = Fixed::from_int(16);
        let pad_bot = bar_h + Fixed::from_int(8);
        let plot_w = (w - pad_x * Fixed::from_int(2)).max(Fixed::from_int(36));
        let plot_h = (h - pad_top - pad_bot).max(Fixed::from_int(36));
        let base_y = h - pad_bot;
        let target_y = base_y - (plot_h * Fixed::from_bits(168)) / Fixed::ONE; // 30 deg setpoint

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 6, surface);

        // Avionics oscilloscope graticule (horizontal levels + vertical time ticks)
        let mid_y = base_y - (plot_h * Fixed::from_bits(84)) / Fixed::ONE;
        let q1_x = pad_x + plot_w / Fixed::from_int(4);
        let q2_x = pad_x + plot_w / Fixed::from_int(2);
        let q3_x = pad_x + (plot_w * Fixed::from_int(3)) / Fixed::from_int(4);
        canvas.line(pad_x, base_y, w - pad_x, base_y, 1, outline);
        canvas.line(pad_x, mid_y, w - pad_x, mid_y, 1, outline);
        canvas.line(q1_x, pad_top, q1_x, base_y, 1, outline);
        canvas.line(q2_x, pad_top, q2_x, base_y, 1, outline);
        canvas.line(q3_x, pad_top, q3_x, base_y, 1, outline);
        canvas.line(pad_x, target_y, w - pad_x, target_y, 1, safe);

        // Exact Inner Roll PID step response (0 -> 30 deg, derivative-on-measurement -Kd * rate)
        let dt = Fixed::from_bits(46); // 0.18s step across 22 samples (~3.8s window)
        let damp = Fixed::from_bits(14);
        let mut y = Fixed::ZERO;
        let mut rate = Fixed::ZERO;
        let mut integ = Fixed::ZERO;
        let mut prev_x = pad_x;
        let mut prev_py = base_y;
        let inv_span = plot_w / Fixed::from_int(STEP_SAMPLES - 1);
        let scale_y = (plot_h * Fixed::from_bits(168)) / Fixed::ONE;

        let mut i = 0;
        while i < STEP_SAMPLES {
            let x = pad_x + inv_span * Fixed::from_int(i);
            let err = Fixed::ONE - y;
            integ = (integ + err * dt).clamp(Fixed::from_int(-2), Fixed::from_int(2));
            let disturb = if i == 10 {
                gust.abs() / Fixed::from_int(140)
            } else {
                Fixed::ZERO
            };
            let u = kp * err + ki * integ - kd * rate - disturb;
            rate = (rate + (u - damp * rate) * dt).clamp(Fixed::from_int(-14), Fixed::from_int(14));
            y = (y + rate * dt).clamp(Fixed::from_bits(-40), Fixed::from_bits(460));

            let py = (base_y - y * scale_y).clamp(pad_top, base_y);
            if i > 0 {
                let col = if y > Fixed::from_bits(284) { warn } else { accent };
                canvas.line(prev_x, prev_py, x, py, 2, col);
            }
            if i == cursor_idx {
                canvas.line(x, pad_top, x, base_y, 1, outline);
                canvas.fill_circle(x, py, 3, ink);
                canvas.fill_circle(x, py, 2, accent);
            }
            prev_x = x;
            prev_py = py;
            i = i + 1;
        }

        // Live Bank Angle Tracker (-60 deg .. 0 .. +60 deg): green = CMD, dot = ACTUAL roll
        let bar_y = h - Fixed::from_int(10);
        let center_x = pad_x + plot_w / Fixed::from_int(2);
        let half_w = plot_w / Fixed::from_int(2);
        canvas.line(pad_x, bar_y, w - pad_x, bar_y, 2, outline);
        canvas.line(
            center_x,
            bar_y - Fixed::from_int(4),
            center_x,
            bar_y + Fixed::from_int(4),
            1,
            outline,
        );

        let cmd_px = (center_x + (state.target_roll() * half_w) / Fixed::from_int(60))
            .clamp(pad_x, w - pad_x);
        let act_px = (center_x + (state.roll() * half_w) / Fixed::from_int(60))
            .clamp(pad_x, w - pad_x);
        let bank_err = (state.target_roll() - state.roll()).abs();
        let err_col = if bank_err > Fixed::from_int(14) {
            warn
        } else {
            accent
        };
        canvas.line(cmd_px, bar_y, act_px, bar_y, 3, err_col);
        canvas.fill_circle(cmd_px, bar_y, 3, safe);
        canvas.fill_circle(act_px, bar_y, 4, ink);
        canvas.fill_circle(act_px, bar_y, 2, err_col);
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(FlightDeck)) {
    app.add_timer(flight_tick::timer(state.clone()));
    app.add_system(drive_flight::system(state.clone()));
    app.add_system(paint_pid_scope::system(state));
}

fn chase_camera(x: Fixed, z: Fixed, alt: Fixed) -> Camera {
    Camera {
        center: [x / Fixed::from_int(3), alt - Fixed::from_int(5), z + Fixed::from_int(9)],
        yaw: Fixed::from_int(CAMERA_YAW_DEG),
        pitch: Fixed::from_int(CAMERA_PITCH_DEG),
        scale: Fixed::from_bits(CAMERA_SCALE_BITS),
        focal_distance: Some(Fixed::from_int(140)),
        range: Fixed::from_int(86),
    }
}

fn viewport_resolution() -> Resolution {
    Resolution::Integer {
        limit: [NonZeroU16::new(200).unwrap(), NonZeroU16::new(128).unwrap()],
        minimum: [64, 44],
        scale: NonZeroU16::new(2).unwrap(),
    }
}

#[compose(export)]
pub fn panel(state: model!(FlightDeck)) -> Entity {
    ui! {
        Column (
            id: "flight_deck",
            container: true,
            width: Dimension::FULL,
            grow: 1,
            padding: @(id(flight_deck).width) {
                if flight_deck.width < Fixed::from_int(400) { Padding::all(7) }
                else { Padding::all(10) }
            },
            row_gap: @(id(flight_deck).width) {
                if flight_deck.width < Fixed::from_int(400) { Fixed::from_int(5) }
                else { Fixed::from_int(7) }
            },
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) [FlightDeckRoot] {
            // ── Avionics Header Strip ────────────────────────────────────────
            Row (
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                gap: 6
            ) {
                Row (gap: 6, align: AlignItems::Center) {
                    View (
                        frame: (7, 7),
                        border_radius: 4,
                        bg_color: ${ if state.is_oscillating() { WARN_COLOR } else { SAFE_COLOR } }
                    )
                    Text (
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        ${ if state.compact() { "FCS-01" } else { "FCS-01 · ROLL PID" } }
                    )
                    if ${ !state.compact() } {
                        Row (
                            padding: Padding::hv(6, 2),
                            border_radius: 4,
                            bg_color: ColorToken::SurfaceVariant,
                            border: (ColorToken::Outline, 1)
                        ) {
                            Text (
                                capacity: 10,
                                font_size: 9,
                                text_color: ${ if state.is_oscillating() { WARN_COLOR } else { SAFE_COLOR } },
                                ${ if state.is_oscillating() { "OSC WARN" } else { "LOCKED" } }
                            )
                        }
                    }
                }

                // Segmented Flight Mode Switcher + Triggers
                Row (gap: 5, align: AlignItems::Center) {
                    if ${ state.compact() } {
                        Button (
                            height: 21,
                            padding: Padding::hv(6, 1),
                            border_radius: 5,
                            font_size: 9,
                            normal_color: ACCENT,
                            pressed_color: ColorToken::Secondary,
                            text_color: ColorToken::OnPrimary,
                            ${ if state.mode() == 0 { "HOV" } else if state.mode() == 1 { "CRS" } else { "ACR" } }
                        ) on Tap {
                            state.cycle_mode();
                        }
                        Button (
                            height: 21,
                            padding: Padding::hv(6, 1),
                            border_radius: 5,
                            font_size: 9,
                            normal_color: ColorToken::SurfaceVariant,
                            pressed_color: ColorToken::Outline,
                            text_color: ACCENT,
                            ${ if state.compact_scope() { "3D" } else { "PID" } }
                        ) on Tap {
                            state.toggle_compact_view();
                        }
                    } else {
                        Row (
                            padding: Padding::all(2),
                            gap: 2,
                            border_radius: 6,
                            bg_color: ColorToken::SurfaceVariant,
                            border: (ColorToken::Outline, 1)
                        ) {
                            Button (
                                height: 19,
                                padding: Padding::hv(7, 1),
                                border_radius: 4,
                                font_size: 9,
                                normal_color: ${ if state.mode() == 0 { ACCENT } else { ColorToken::SurfaceVariant } },
                                pressed_color: ColorToken::Outline,
                                text_color: ${ if state.mode() == 0 { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } },
                                "HOV"
                            ) on Tap {
                                state.select_mode(0);
                            }
                            Button (
                                height: 19,
                                padding: Padding::hv(7, 1),
                                border_radius: 4,
                                font_size: 9,
                                normal_color: ${ if state.mode() == 1 { ACCENT } else { ColorToken::SurfaceVariant } },
                                pressed_color: ColorToken::Outline,
                                text_color: ${ if state.mode() == 1 { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } },
                                "CRS"
                            ) on Tap {
                                state.select_mode(1);
                            }
                            Button (
                                height: 19,
                                padding: Padding::hv(7, 1),
                                border_radius: 4,
                                font_size: 9,
                                normal_color: ${ if state.mode() == 2 { WARN_COLOR } else { ColorToken::SurfaceVariant } },
                                pressed_color: ColorToken::Outline,
                                text_color: ${ if state.mode() == 2 { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } },
                                "ACR"
                            ) on Tap {
                                state.select_mode(2);
                            }
                        }
                    }

                    Button (
                        height: 21,
                        padding: Padding::hv(7, 1),
                        border_radius: 5,
                        font_size: 9,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Outline,
                        text_color: ColorToken::OnSurface,
                        "GUST"
                    ) on Tap {
                        state.trigger_gust();
                    }
                    if ${ !state.compact() } {
                        Button (
                            height: 21,
                            padding: Padding::hv(7, 1),
                            border_radius: 5,
                            font_size: 9,
                            normal_color: ${ if state.show_alert() { WARN_COLOR } else { ColorToken::SurfaceVariant } },
                            pressed_color: ColorToken::Outline,
                            text_color: ${ if state.show_alert() { ColorToken::OnPrimary } else { ColorToken::OnSurface } },
                            "HUD"
                        ) on Tap {
                            state.toggle_alert();
                        }
                    }
                }
            }

            // ── Main Instrument Bay (2.5D Chase Viewport + Roll PID Scope) ───
            Stack (
                width: Dimension::FULL,
                grow: 1,
                min_height: 112,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 8) {
                    if ${ !state.compact() || !state.compact_scope() } {
                        Column (height: Dimension::FULL, grow: 1.55, gap: 5) {
                            StackViewport (
                                id: "flight_viewport",
                                camera: ${ chase_camera(state.jet_x(), state.flight_z(), state.altitude()) },
                                resolution: viewport_resolution(),
                                width: Dimension::FULL,
                                grow: 1,
                                bg_color: Color::rgb(11, 21, 36),
                                border: (ColorToken::Outline, 1)
                            )
                            // Digital Avionics Telemetry Strip
                            Row (
                                width: Dimension::FULL,
                                padding: Padding::hv(8, 4),
                                border_radius: 6,
                                bg_color: ColorToken::SurfaceVariant,
                                border: (ColorToken::Outline, 1),
                                justify: JustifyContent::SpaceBetween,
                                align: AlignItems::Center
                            ) {
                                Row (gap: 4, align: AlignItems::Center) {
                                    Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "ROLL")
                                    Text (
                                        capacity: 10,
                                        font_size: 10,
                                        text_color: ${ if state.roll().abs() > Fixed::from_int(38) { WARN_COLOR } else { ColorToken::OnSurface } },
                                        ${ format_args!("{:+.0}d", state.roll()) }
                                    )
                                }
                                Row (gap: 4, align: AlignItems::Center) {
                                    Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "CMD")
                                    Text (
                                        capacity: 10,
                                        font_size: 10,
                                        text_color: SAFE_COLOR,
                                        ${ format_args!("{:+.0}d", state.target_roll()) }
                                    )
                                }
                                if ${ !state.compact() } {
                                    Row (gap: 4, align: AlignItems::Center) {
                                        Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "RATE")
                                        Text (
                                            capacity: 10,
                                            font_size: 10,
                                            text_color: ACCENT,
                                            ${ format_args!("{:+.0}", state.roll_rate()) }
                                        )
                                    }
                                }
                                Row (gap: 4, align: AlignItems::Center) {
                                    Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "X-ERR")
                                    Text (
                                        capacity: 10,
                                        font_size: 10,
                                        text_color: ColorToken::OnSurface,
                                        ${ format_args!("{:+.1}", state.target_x() - state.jet_x()) }
                                    )
                                }
                            }
                        }
                    }

                    if ${ !state.compact() || state.compact_scope() } {
                        Column (
                            height: Dimension::FULL,
                            grow: 1,
                            padding: Padding::all(6),
                            gap: 4,
                            border_radius: 7,
                            bg_color: ColorToken::SurfaceVariant,
                            border: (ColorToken::Outline, 1)
                        ) {
                            Row (
                                width: Dimension::FULL,
                                justify: JustifyContent::SpaceBetween,
                                align: AlignItems::Center
                            ) {
                                Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "ROLL STEP 0->30d")
                                Text (
                                    capacity: 10,
                                    font_size: 9,
                                    text_color: ${ if state.is_oscillating() { WARN_COLOR } else { SAFE_COLOR } },
                                    ${ if state.is_oscillating() { "UNDERDAMP" } else { "STABLE" } }
                                )
                            }
                            Canvas (
                                id: "pid_scope",
                                width: Dimension::FULL,
                                grow: 1
                            ) [PidScopeCanvas]
                        }
                    }
                }

                if ${ state.show_alert() && !state.compact() } {
                    Column (
                        id: "advisory_badge",
                        frame: (224, 52),
                        padding: 8,
                        gap: 2,
                        border_radius: 8,
                        border: (WARN_COLOR, 1),
                        bg_color: Color::rgba(14, 18, 28, 184),
                        justify: JustifyContent::Center,
                        enter: SNAPPY.slide_px(0, -10).fade(),
                        exit: INTERACTIVE.fade()
                    ) [
                        BackgroundBlur::new(Fixed::from_int(8)),
                        IgnoreHitTest,
                    ] {
                        Text (font_size: 9, text_color: WARN_COLOR, "CASCADED FCS · ROLL AXIS")
                        Text (
                            capacity: 42,
                            font_size: 10,
                            text_color: Color::rgb(236, 240, 248),
                            ${ format_args!("Roll {:+.0}d (Cmd {:+.0}d) · X {:+.1}", state.roll(), state.target_roll(), state.jet_x()) }
                        )
                    }
                }
            }

            // ── Recessed PID Gain Rack ───────────────────────────────────────
            Row (
                width: Dimension::FULL,
                padding: Padding::hv(9, 6),
                gap: 10,
                border_radius: 7,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                align: AlignItems::Center
            ) {
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "P · PROP")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kp()) })
                    }
                    Slider (id: "kp_slider", width: Dimension::FULL, height: 16, min: Fixed::from_bits(102), max: Fixed::from_bits(1792), value: ${ state.kp() }) on ValueChanged {
                        state.set_kp(event.new);
                    }
                }
                if ${ !state.compact() } {
                    Column (grow: 1, gap: 2) {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "I · INTG")
                            Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.ki()) })
                        }
                        Slider (id: "ki_slider", width: Dimension::FULL, height: 16, min: Fixed::ZERO, max: Fixed::from_bits(768), value: ${ state.ki() }) on ValueChanged {
                            state.set_ki(event.new);
                        }
                    }
                }
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "D · DAMP")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kd()) })
                    }
                    Slider (id: "kd_slider", width: Dimension::FULL, height: 16, min: Fixed::ZERO, max: Fixed::from_bits(768), value: ${ state.kd() }) on ValueChanged {
                        state.set_kd(event.new);
                    }
                }
            }
        }
    }
}

#[preview(name = "GCS · Wide", size = (540, 320), theme = "dark")]
#[preview(name = "Cockpit · Daylight", size = (540, 320), theme = "light")]
#[preview(name = "Handheld · Compact", size = (320, 260), theme = "dark")]
pub fn flight_preview(state: model!(FlightDeck)) -> Entity {
    ui! { panel(state) }
}
