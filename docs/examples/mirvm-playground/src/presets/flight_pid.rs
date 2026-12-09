use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui::types::Color;
use mirui::ui::{ComputedRect, IgnoreHitTest};
use mirui::ui::widgets::{
    BackgroundBlur, Button, Canvas, ParagraphStyle, Slider, TabBar, Text,
};
use mirui_playground::FlightStage;
use mirui_sprite_stack::{Camera, Pose, Resolution, StackViewport};

const TAB_ITEM: StylePreset<Text> = style! {
    font_size: 11,
    text_color: ColorToken::OnSurface,
    grow: 1,
    height: Dimension::FULL,
    paragraph: ParagraphStyle::label(),
};

// Try Alt+Dragging camera angles or dragging Kp/Ki/Kd to watch the 2.5D jet react live!
const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;
const CAMERA_YAW_DEG: i32 = 8;
const CAMERA_PITCH_DEG: i32 = 26;
const CAMERA_SCALE_BITS: i32 = 330;
const STEP_SAMPLES: i32 = 24;

#[model(export)]
pub struct FlightDeck {
    #[observe]
    pub kp: Fixed,
    #[observe]
    pub ki: Fixed,
    #[observe]
    pub kd: Fixed,
    #[observe]
    pub target_x: Fixed,
    #[observe]
    pub jet_x: Fixed,
    #[observe]
    pub vel_x: Fixed,
    #[observe]
    pub err_int: Fixed,
    #[observe]
    pub prev_err: Fixed,
    #[observe]
    pub roll: Fixed,
    #[observe]
    pub pitch: Fixed,
    #[observe]
    pub altitude: Fixed,
    #[observe]
    pub flight_z: Fixed,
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
            kp: Fixed::from_bits(563), // 2.20
            ki: Fixed::from_bits(64),  // 0.25
            kd: Fixed::from_bits(154), // 0.60
            target_x: Fixed::from_int(11),
            jet_x: Fixed::from_int(-8),
            vel_x: Fixed::ZERO,
            err_int: Fixed::ZERO,
            prev_err: Fixed::from_int(19),
            roll: Fixed::from_int(-18),
            pitch: Fixed::from_int(4),
            altitude: Fixed::from_int(13),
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
        self.kp = v.clamp(Fixed::from_bits(51), Fixed::from_bits(1280)); // 0.20 .. 5.00
        self.excite_step();
    }

    pub fn set_ki(&mut self, v: Fixed) {
        self.ki = v.clamp(Fixed::ZERO, Fixed::from_bits(640)); // 0.00 .. 2.50
        self.excite_step();
    }

    pub fn set_kd(&mut self, v: Fixed) {
        self.kd = v.clamp(Fixed::ZERO, Fixed::from_bits(640)); // 0.00 .. 2.50
        self.excite_step();
    }

    fn excite_step(&mut self) {
        // Flip target lane immediately on gain edits so PID response is unmistakable on the 3D jet!
        let next_t = if self.target_x >= Fixed::ZERO {
            Fixed::from_int(-12)
        } else {
            Fixed::from_int(12)
        };
        self.target_x = next_t;
        self.step_tick = 0;
    }

    pub fn select_mode(&mut self, idx: u8) {
        self.mode = idx;
        self.step_tick = 0;
        if idx == 0 {
            // Hover: critically damped centerline lock (steady crosswind tests Ki!)
            self.kp = Fixed::from_bits(460); // 1.80
            self.ki = Fixed::from_bits(90);  // 0.35
            self.kd = Fixed::from_bits(345); // 1.35
            self.target_x = Fixed::ZERO;
            self.vel_x = Fixed::from_int(18);
            self.show_alert = false;
        } else if idx == 1 {
            // Cruise: crisp periodic S-lane autopilot step maneuvers
            self.kp = Fixed::from_bits(563); // 2.20
            self.ki = Fixed::from_bits(64);  // 0.25
            self.kd = Fixed::from_bits(154); // 0.60
            self.target_x = Fixed::from_int(11);
            self.show_alert = false;
        } else {
            // Acro: underdamped high-P / low-D aggressive weaving + overshoot!
            self.kp = Fixed::from_bits(1075); // 4.20
            self.ki = Fixed::from_bits(205);  // 0.80
            self.kd = Fixed::from_bits(38);   // 0.15
            self.target_x = Fixed::from_int(-14);
            self.vel_x = Fixed::from_int(26);
            self.show_alert = true;
        }
    }

    pub fn trigger_gust(&mut self) {
        let dir = if self.jet_x >= Fixed::ZERO {
            Fixed::from_int(-1)
        } else {
            Fixed::ONE
        };
        self.gust = dir * Fixed::from_int(42);
        self.vel_x = self.vel_x + dir * Fixed::from_int(32);
        self.pitch = Fixed::from_int(18);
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

    pub fn tick(&mut self) {
        self.phase = (self.phase + 5) % 360;
        self.step_tick = self.step_tick + 1;

        // Periodic autopilot step reversals in Cruise & Acro so live PID behavior is always visible
        let period = if self.mode == 2 { 58 } else { 78 };
        if self.mode != 0 && self.step_tick >= period {
            self.step_tick = 0;
            let span = if self.mode == 2 {
                Fixed::from_int(14)
            } else {
                Fixed::from_int(11)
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

        // Real 2nd-order discrete PID lateral & roll controller (minimal natural drag so Kd matters!)
        let dt = Fixed::from_bits(34);   // 0.133s step
        let drag = Fixed::from_bits(12); // 0.047 tiny natural air damping
        let err = self.target_x - self.jet_x;
        self.err_int = (self.err_int + err * dt).clamp(Fixed::from_int(-28), Fixed::from_int(28));
        let deriv = (err - self.prev_err) / dt;
        self.prev_err = err;

        // Steady light crosswind in Hover so Ki visibly eliminates steady-state offset
        let crosswind = if self.mode == 0 {
            Fixed::from_int(9)
        } else {
            Fixed::ZERO
        };

        let u = self.kp * err + self.ki * self.err_int + self.kd * deriv;
        let accel = (u - drag * self.vel_x + self.gust - crosswind)
            .clamp(Fixed::from_int(-220), Fixed::from_int(220));
        self.vel_x = (self.vel_x + accel * dt).clamp(Fixed::from_int(-68), Fixed::from_int(68));
        self.jet_x = (self.jet_x + self.vel_x * dt).clamp(Fixed::from_int(-24), Fixed::from_int(24));

        // Bank angle directly reflects control authority + lateral velocity (dramatic ±62 deg roll!)
        let desired_roll = (-(accel * Fixed::from_bits(110) / Fixed::ONE)
            - self.vel_x * Fixed::from_bits(220) / Fixed::ONE)
            .clamp(Fixed::from_int(-62), Fixed::from_int(62));
        self.roll = self.roll + ((desired_roll - self.roll) * Fixed::from_bits(128)) / Fixed::ONE;

        // Coupled pitch & altitude dip during hard banks and gusts
        let target_pitch = Fixed::from_int(3)
            + (self.gust.abs() * Fixed::from_bits(80)) / Fixed::ONE
            - (self.roll.abs() * Fixed::from_bits(36)) / Fixed::ONE;
        self.pitch = self.pitch + ((target_pitch - self.pitch) * Fixed::from_bits(90)) / Fixed::ONE;

        let bob = Fixed::cos_deg(Fixed::from_int(self.phase)) * Fixed::from_bits(260);
        let bank_drop = (self.roll.abs() * Fixed::from_bits(32)) / Fixed::ONE;
        self.altitude = (Fixed::from_int(14) + bob - bank_drop).clamp(Fixed::from_int(5), Fixed::from_int(22));

        if self.gust.abs() > Fixed::from_bits(16) {
            self.gust = (self.gust * Fixed::from_bits(212)) / Fixed::ONE;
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
    let yaw_crab = (state.vel_x() * Fixed::from_bits(130) / Fixed::ONE)
        .clamp(Fixed::from_int(-24), Fixed::from_int(24));
    stage.set_jet_pose(Pose {
        position: [state.jet_x(), state.altitude(), state.flight_z()],
        yaw: yaw_crab,
        pitch: state.pitch(),
        roll: state.roll(),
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
        let pad_x = Fixed::from_int(10);
        let pad_top = Fixed::from_int(10);
        let bar_h = Fixed::from_int(16);
        let pad_bot = bar_h + Fixed::from_int(10);
        let plot_w = (w - pad_x * Fixed::from_int(2)).max(Fixed::from_int(40));
        let plot_h = (h - pad_top - pad_bot).max(Fixed::from_int(36));
        let base_y = h - pad_bot;
        let target_y = base_y - (plot_h * Fixed::from_bits(168)) / Fixed::ONE; // setpoint = 1.0

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);

        // Reference grid + green setpoint line
        let mid_y = base_y - (plot_h * Fixed::from_bits(84)) / Fixed::ONE;
        canvas.line(pad_x, base_y, w - pad_x, base_y, 1, outline);
        canvas.line(pad_x, mid_y, w - pad_x, mid_y, 1, outline);
        canvas.line(pad_x, target_y, w - pad_x, target_y, 1, safe);

        // Matched 2nd-order discrete PID step response (same low drag so Kd / Kp / Ki effects pop!)
        let dt = Fixed::from_bits(56);
        let drag = Fixed::from_bits(12);
        let mut y = Fixed::ZERO;
        let mut vel = Fixed::ZERO;
        let mut integ = Fixed::ZERO;
        let mut prev_err = Fixed::ONE;
        let mut prev_x = pad_x;
        let mut prev_py = base_y;
        let inv_span = plot_w / Fixed::from_int(STEP_SAMPLES - 1);
        let scale_y = (plot_h * Fixed::from_bits(168)) / Fixed::ONE;

        let mut i = 0;
        while i < STEP_SAMPLES {
            let x = pad_x + inv_span * Fixed::from_int(i);
            let err = Fixed::ONE - y;
            integ = (integ + err * dt).clamp(Fixed::from_int(-3), Fixed::from_int(3));
            let deriv = (err - prev_err) / dt;
            let disturbance = if i == 11 {
                gust.abs() / Fixed::from_int(24)
            } else {
                Fixed::ZERO
            };
            let u = kp * err + ki * integ + kd * deriv - disturbance;
            vel = (vel + (u - drag * vel) * dt).clamp(Fixed::from_int(-12), Fixed::from_int(12));
            y = (y + vel * dt).clamp(Fixed::from_bits(-50), Fixed::from_bits(460));
            prev_err = err;

            let py = (base_y - y * scale_y).clamp(pad_top, base_y);
            if i > 0 {
                let col = if y > Fixed::from_bits(286) { warn } else { accent };
                canvas.line(prev_x, prev_py, x, py, 2, col);
            }
            if i == cursor_idx {
                canvas.line(x, pad_top, x, base_y, 1, outline);
                canvas.fill_circle(x, py, 4, ink);
                canvas.fill_circle(x, py, 2, accent);
            }
            prev_x = x;
            prev_py = py;
            i = i + 1;
        }

        // Live lateral tracker bar at bottom: green = target lane, blue/red dot = actual jet_x!
        let bar_y = h - Fixed::from_int(12);
        let center_x = pad_x + plot_w / Fixed::from_int(2);
        let half_w = plot_w / Fixed::from_int(2);
        canvas.line(pad_x, bar_y, w - pad_x, bar_y, 2, outline);
        canvas.line(center_x, bar_y - Fixed::from_int(4), center_x, bar_y + Fixed::from_int(4), 1, outline);

        let tgt_px = (center_x + (state.target_x() * half_w) / Fixed::from_int(22))
            .clamp(pad_x, w - pad_x);
        let jet_px = (center_x + (state.jet_x() * half_w) / Fixed::from_int(22))
            .clamp(pad_x, w - pad_x);
        let err_abs = (state.target_x() - state.jet_x()).abs();
        let dot_col = if err_abs > Fixed::from_int(6) { warn } else { accent };
        canvas.line(tgt_px, bar_y, jet_px, bar_y, 3, dot_col);
        canvas.fill_circle(tgt_px, bar_y, 3, safe);
        canvas.fill_circle(jet_px, bar_y, 4, ink);
        canvas.fill_circle(jet_px, bar_y, 2, dot_col);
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
        // Elastic partial lateral follow (x / 3) so the jet visibly darts across the runway centerline!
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
                if flight_deck.width < Fixed::from_int(400) { Padding::all(8) }
                else { Padding::all(12) }
            },
            row_gap: @(id(flight_deck).width) {
                if flight_deck.width < Fixed::from_int(400) { Fixed::from_int(6) }
                else { Fixed::from_int(8) }
            },
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) [FlightDeckRoot] {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween, gap: 6) {
                Row (gap: 6, align: AlignItems::Center) {
                    Text (
                        font_size: @(id(flight_deck).width) {
                            if flight_deck.width < Fixed::from_int(400) { 11_u16 }
                            else { 12_u16 }
                        },
                        text_color: ColorToken::OnSurface,
                        ${ if state.compact() { "FLIGHT PID" } else { "FLIGHT PID DECK" } }
                    )
                    Text (
                        capacity: 14,
                        font_size: 10,
                        text_color: ${ if state.kd() < Fixed::from_bits(90) && state.kp() > Fixed::from_bits(512) { WARN_COLOR } else { SAFE_COLOR } },
                        ${ if state.kd() < Fixed::from_bits(90) && state.kp() > Fixed::from_bits(512) { "RINGING" } else { "LOCKED" } }
                    )
                }
                Row (gap: 5, align: AlignItems::Center) {
                    if ${ state.compact() } {
                        Button (
                            height: 22,
                            padding: Padding::hv(7, 2),
                            border_radius: 6,
                            font_size: 10,
                            normal_color: ColorToken::SurfaceVariant,
                            pressed_color: ColorToken::Outline,
                            text_color: ACCENT,
                            ${ if state.compact_scope() { "3D Jet" } else { "Scope" } }
                        ) on Tap {
                            state.toggle_compact_view();
                        }
                    }
                    Button (
                        height: 22,
                        padding: Padding::hv(8, 2),
                        border_radius: 6,
                        font_size: 10,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Outline,
                        text_color: ColorToken::OnSurface,
                        "Gust"
                    ) on Tap {
                        state.trigger_gust();
                    }
                    if ${ !state.compact() } {
                        Button (
                            height: 22,
                            padding: Padding::hv(8, 2),
                            border_radius: 6,
                            font_size: 10,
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

            TabBar (
                id: "flight_modes",
                width: Dimension::FULL,
                height: 26,
                count: 3,
                selected: ${ state.mode() },
                indicator_color: ACCENT,
                indicator_height: Fixed::from_int(3)
            ) {
                Text ("Hover", style: TAB_ITEM)
                Text ("Cruise", style: TAB_ITEM)
                Text ("Acro", style: TAB_ITEM)
            } on SelectionChanged {
                state.select_mode(event.new);
            }

            Stack (
                width: Dimension::FULL,
                grow: 1,
                min_height: 92,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 8) {
                    if ${ !state.compact() || !state.compact_scope() } {
                        StackViewport (
                            id: "flight_viewport",
                            camera: ${ chase_camera(state.jet_x(), state.flight_z(), state.altitude()) },
                            resolution: viewport_resolution(),
                            height: Dimension::FULL,
                            grow: 1.55,
                            bg_color: Color::rgb(13, 25, 42),
                            border: (ColorToken::Outline, 1)
                        )
                    }
                    if ${ !state.compact() || state.compact_scope() } {
                        Canvas (
                            id: "pid_scope",
                            height: Dimension::FULL,
                            grow: 1,
                            border: (ColorToken::Outline, 1),
                            border_radius: 8
                        ) [PidScopeCanvas]
                    }
                }

                if ${ state.show_alert() && !state.compact() } {
                    Column (
                        id: "advisory_badge",
                        frame: (216, 52),
                        padding: 8,
                        gap: 2,
                        border_radius: 9,
                        border: (WARN_COLOR, 1),
                        bg_color: Color::rgba(16, 20, 30, 178),
                        justify: JustifyContent::Center,
                        enter: SNAPPY.slide_px(0, -10).fade(),
                        exit: INTERACTIVE.fade()
                    ) [
                        BackgroundBlur::new(Fixed::from_int(8)),
                        IgnoreHitTest,
                    ] {
                        Text (font_size: 10, text_color: WARN_COLOR, "AUTOPILOT PID TELEMETRY")
                        Text (
                            capacity: 38,
                            font_size: 10,
                            text_color: Color::rgb(236, 240, 248),
                            ${ format_args!("X {:.1} -> {:.0} · Roll {:.0} deg", state.jet_x(), state.target_x(), state.roll()) }
                        )
                    }
                }
            }

            Row (width: Dimension::FULL, gap: 10, align: AlignItems::Center) {
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Kp")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kp()) })
                    }
                    Slider (id: "kp_slider", width: Dimension::FULL, height: 18, min: Fixed::from_bits(51), max: Fixed::from_bits(1280), value: ${ state.kp() }) on ValueChanged {
                        state.set_kp(event.new);
                    }
                }
                if ${ !state.compact() } {
                    Column (grow: 1, gap: 2) {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Ki")
                            Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.ki()) })
                        }
                        Slider (id: "ki_slider", width: Dimension::FULL, height: 18, min: Fixed::ZERO, max: Fixed::from_bits(640), value: ${ state.ki() }) on ValueChanged {
                            state.set_ki(event.new);
                        }
                    }
                }
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Kd")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kd()) })
                    }
                    Slider (id: "kd_slider", width: Dimension::FULL, height: 18, min: Fixed::ZERO, max: Fixed::from_bits(640), value: ${ state.kd() }) on ValueChanged {
                        state.set_kd(event.new);
                    }
                }
            }
        }
    }
}

#[preview(name = "Flight Deck · Wide", size = (500, 300), theme = "dark")]
#[preview(name = "Cockpit · Light", size = (500, 300), theme = "light")]
#[preview(name = "Instrument · Compact", size = (320, 260), theme = "dark")]
pub fn flight_preview(state: model!(FlightDeck)) -> Entity {
    ui! { panel(state) }
}
