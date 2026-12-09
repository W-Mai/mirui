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

// Try Alt+Dragging camera angles or clicking a ColorToken swatch to hot-reload live!
const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;
const CAMERA_YAW_DEG: i32 = 16;
const CAMERA_PITCH_DEG: i32 = 30;
const CAMERA_SCALE_BITS: i32 = 290;
const STEP_SAMPLES: i32 = 28;

#[model(export)]
pub struct FlightDeck {
    #[observe]
    pub kp: Fixed,
    #[observe]
    pub ki: Fixed,
    #[observe]
    pub kd: Fixed,
    #[observe]
    pub target_roll: Fixed,
    #[observe]
    pub roll: Fixed,
    #[observe]
    pub roll_vel: Fixed,
    #[observe]
    pub roll_int: Fixed,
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
            kp: Fixed::from_bits(435), // 1.70
            ki: Fixed::from_bits(77),  // 0.30
            kd: Fixed::from_bits(115), // 0.45
            target_roll: Fixed::from_int(14),
            roll: Fixed::from_int(8),
            roll_vel: Fixed::ZERO,
            roll_int: Fixed::ZERO,
            pitch: Fixed::from_int(4),
            altitude: Fixed::from_int(14),
            flight_z: Fixed::ZERO,
            mode: 1,
            phase: 0,
            gust: Fixed::ZERO,
            show_alert: false,
            compact: false,
            compact_scope: false,
        }
    }

    pub fn set_kp(&mut self, v: Fixed) {
        self.kp = v.clamp(Fixed::from_bits(76), Fixed::from_int(4));
    }

    pub fn set_ki(&mut self, v: Fixed) {
        self.ki = v.clamp(Fixed::ZERO, Fixed::from_bits(384));
    }

    pub fn set_kd(&mut self, v: Fixed) {
        self.kd = v.clamp(Fixed::ZERO, Fixed::from_bits(460));
    }

    pub fn select_mode(&mut self, idx: u8) {
        self.mode = idx;
        if idx == 0 {
            // Hover: heavily damped, level flight
            self.kp = Fixed::from_bits(307);
            self.ki = Fixed::from_bits(51);
            self.kd = Fixed::from_bits(205);
            self.target_roll = Fixed::ZERO;
            self.pitch = Fixed::from_int(2);
            self.show_alert = false;
        } else if idx == 1 {
            // Cruise: balanced bank authority
            self.kp = Fixed::from_bits(435);
            self.ki = Fixed::from_bits(77);
            self.kd = Fixed::from_bits(115);
            self.target_roll = Fixed::from_int(14);
            self.pitch = Fixed::from_int(5);
            self.show_alert = false;
        } else {
            // Acro: aggressive high-P bank with lively overshoot
            self.kp = Fixed::from_bits(794);
            self.ki = Fixed::from_bits(128);
            self.kd = Fixed::from_bits(64);
            self.target_roll = Fixed::from_int(-28);
            self.pitch = Fixed::from_int(10);
            self.show_alert = true;
        }
    }

    pub fn trigger_gust(&mut self) {
        self.gust = Fixed::from_int(24);
        self.roll_vel = self.roll_vel + Fixed::from_int(52);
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
        self.phase = (self.phase + 4) % 360;
        // Advance forward over the repeating 32x6=192-unit canyon runway
        let speed = if self.mode == 0 {
            Fixed::from_bits(180)
        } else if self.mode == 1 {
            Fixed::from_bits(340)
        } else {
            Fixed::from_bits(500)
        };
        let next_z = self.flight_z + speed;
        self.flight_z = if next_z >= Fixed::from_int(192) {
            next_z - Fixed::from_int(192)
        } else {
            next_z
        };

        // Closed-loop discrete PID roll stabilization in Q24.8 Fixed
        let dt = Fixed::from_bits(36); // ~0.14s scaled physics step
        let drag = Fixed::from_bits(72);
        let sway = Fixed::sin_deg(Fixed::from_int(self.phase)) * Fixed::from_int(2);
        let err = (self.target_roll + sway) - self.roll;
        self.roll_int = (self.roll_int + err * dt).clamp(Fixed::from_int(-18), Fixed::from_int(18));
        let u = self.kp * err + self.ki * self.roll_int - self.kd * self.roll_vel;
        self.roll_vel = (self.roll_vel + (u - drag * self.roll_vel - self.gust) * dt)
            .clamp(Fixed::from_int(-120), Fixed::from_int(120));
        self.roll = (self.roll + self.roll_vel * dt).clamp(Fixed::from_int(-48), Fixed::from_int(48));

        let bob = Fixed::cos_deg(Fixed::from_int(self.phase)) * Fixed::from_bits(384);
        self.altitude = Fixed::from_int(14) + bob;

        if self.gust > Fixed::from_bits(10) {
            self.gust = (self.gust * Fixed::from_bits(220)) / Fixed::ONE;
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
    let pitch_bob = state.pitch() + Fixed::sin_deg(Fixed::from_int(state.phase())) * Fixed::from_int(2);
    stage.set_jet_pose(Pose {
        position: [Fixed::ZERO, state.altitude(), state.flight_z()],
        yaw: Fixed::ZERO,
        pitch: pitch_bob,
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
        let pad_y = Fixed::from_int(12);
        let plot_w = (w - pad_x * Fixed::from_int(2)).max(Fixed::from_int(40));
        let plot_h = (h - pad_y * Fixed::from_int(2)).max(Fixed::from_int(40));
        let base_y = h - pad_y;
        let target_y = base_y - (plot_h * Fixed::from_bits(176)) / Fixed::ONE;

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);

        // Reference grid + setpoint 1.0 target line
        let mid_y = base_y - (plot_h * Fixed::from_bits(88)) / Fixed::ONE;
        let top_y = pad_y + Fixed::from_int(4);
        canvas.line(pad_x, base_y, w - pad_x, base_y, 1, outline);
        canvas.line(pad_x, mid_y, w - pad_x, mid_y, 1, outline);
        canvas.line(pad_x, top_y, w - pad_x, top_y, 1, outline);
        canvas.line(pad_x, target_y, w - pad_x, target_y, 1, safe);

        // Closed-loop 2nd-order PID step response in Q24.8 Fixed
        let dt = Fixed::from_bits(64);
        let drag = Fixed::from_bits(84);
        let mut y = Fixed::ZERO;
        let mut vel = Fixed::ZERO;
        let mut integ = Fixed::ZERO;
        let mut prev_err = Fixed::ONE;
        let mut prev_x = pad_x;
        let mut prev_py = base_y;

        let mut i = 0;
        while i < STEP_SAMPLES {
            let x = pad_x + (plot_w * Fixed::from_int(i)) / Fixed::from_int(STEP_SAMPLES - 1);
            let err = Fixed::ONE - y;
            integ = (integ + err * dt).clamp(Fixed::from_int(-2), Fixed::from_int(2));
            let deriv = (err - prev_err) / dt;
            let disturbance = if i == 12 { gust / Fixed::from_int(24) } else { Fixed::ZERO };
            let u = kp * err + ki * integ + kd * deriv - disturbance;
            vel = vel + (u - drag * vel) * dt;
            y = (y + vel * dt).clamp(Fixed::from_bits(-38), Fixed::from_bits(396));
            prev_err = err;

            let py = (base_y - (y * plot_h * Fixed::from_bits(176)) / Fixed::ONE)
                .clamp(pad_y, base_y);
            if i > 0 {
                let col = if y > Fixed::from_bits(287) { warn } else { accent };
                canvas.line(prev_x, prev_py, x, py, 2, col);
            }
            if i == cursor_idx {
                canvas.line(x, pad_y, x, base_y, 1, outline);
                canvas.fill_circle(x, py, 4, ink);
                canvas.fill_circle(x, py, 2, accent);
            }
            prev_x = x;
            prev_py = py;
            i = i + 1;
        }
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(FlightDeck)) {
    app.add_timer(flight_tick::timer(state.clone()));
    app.add_system(drive_flight::system(state.clone()));
    app.add_system(paint_pid_scope::system(state));
}

fn chase_camera(z: Fixed, alt: Fixed) -> Camera {
    Camera {
        center: [Fixed::ZERO, alt - Fixed::from_int(6), z + Fixed::from_int(10)],
        yaw: Fixed::from_int(CAMERA_YAW_DEG),
        pitch: Fixed::from_int(CAMERA_PITCH_DEG),
        scale: Fixed::from_bits(CAMERA_SCALE_BITS),
        focal_distance: Some(Fixed::from_int(150)),
        range: Fixed::from_int(88),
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
                        text_color: ${ if state.kp() > Fixed::from_bits(640) { WARN_COLOR } else { SAFE_COLOR } },
                        ${ if state.kp() > Fixed::from_bits(640) { "OVERSHOOT" } else { "DAMPED" } }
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
                            camera: ${ chase_camera(state.flight_z(), state.altitude()) },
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
                        frame: (206, 52),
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
                        Text (font_size: 10, text_color: WARN_COLOR, "BANK / GAIN ADVISORY")
                        Text (
                            capacity: 36,
                            font_size: 10,
                            text_color: Color::rgb(236, 240, 248),
                            ${ format_args!("Roll {:.1} deg · Kp {:.2}", state.roll(), state.kp()) }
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
                    Slider (id: "kp_slider", width: Dimension::FULL, height: 18, min: Fixed::from_bits(76), max: Fixed::from_int(4), value: ${ state.kp() }) on ValueChanged {
                        state.set_kp(event.new);
                    }
                }
                if ${ !state.compact() } {
                    Column (grow: 1, gap: 2) {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Ki")
                            Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.ki()) })
                        }
                        Slider (id: "ki_slider", width: Dimension::FULL, height: 18, min: Fixed::ZERO, max: Fixed::from_bits(384), value: ${ state.ki() }) on ValueChanged {
                            state.set_ki(event.new);
                        }
                    }
                }
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Kd")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kd()) })
                    }
                    Slider (id: "kd_slider", width: Dimension::FULL, height: 18, min: Fixed::ZERO, max: Fixed::from_bits(460), value: ${ state.kd() }) on ValueChanged {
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
