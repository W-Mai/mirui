use mirui::prelude::*;
use mirui::types::Transform3D;
use mirui::ui::{ComputedRect, IgnoreHitTest};
use mirui::ui::widgets::{
    BackgroundBlur, Button, Canvas, DropShadow, ParagraphStyle, Slider, TabBar, Text,
    TransformOrigin, WidgetTransform3D,
};

const TAB_ITEM: StylePreset<Text> = style! {
    font_size: 11,
    text_color: ColorToken::OnSurface,
    grow: 1,
    height: Dimension::FULL,
    paragraph: ParagraphStyle::label(),
};

// Try Alt+Dragging any number or clicking a ColorToken swatch to hot-reload live!
const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;
const STEP_SAMPLES: i32 = 28;
const ADVISORY_TILT_DEG: i32 = 10;

#[model(export)]
pub struct FlightDeck {
    #[observe]
    pub kp: Fixed,
    #[observe]
    pub ki: Fixed,
    #[observe]
    pub kd: Fixed,
    #[observe]
    pub roll_deg: i32,
    #[observe]
    pub pitch_deg: i32,
    #[observe]
    pub mode: u8,
    #[observe]
    pub phase: i32,
    #[observe]
    pub gust: Fixed,
    #[observe]
    pub show_alert: bool,
}

#[model]
impl FlightDeck {
    pub fn new() -> Self {
        Self {
            kp: Fixed::from_bits(435),   // 1.70
            ki: Fixed::from_bits(77),    // 0.30
            kd: Fixed::from_bits(115),   // 0.45
            roll_deg: 12,
            pitch_deg: 5,
            mode: 1,
            phase: 0,
            gust: Fixed::ZERO,
            show_alert: false,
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
            // Hover: heavily damped, level attitude
            self.kp = Fixed::from_bits(307);
            self.ki = Fixed::from_bits(51);
            self.kd = Fixed::from_bits(205);
            self.roll_deg = 2;
            self.pitch_deg = 0;
            self.show_alert = false;
        } else if idx == 1 {
            // Cruise: balanced authority
            self.kp = Fixed::from_bits(435);
            self.ki = Fixed::from_bits(77);
            self.kd = Fixed::from_bits(115);
            self.roll_deg = 12;
            self.pitch_deg = 5;
            self.show_alert = false;
        } else {
            // Acro: crisp high-P bank with slight overshoot
            self.kp = Fixed::from_bits(794);
            self.ki = Fixed::from_bits(128);
            self.kd = Fixed::from_bits(70);
            self.roll_deg = -22;
            self.pitch_deg = 11;
            self.show_alert = true;
        }
    }

    pub fn trigger_gust(&mut self) {
        self.gust = Fixed::from_int(14);
    }

    pub fn toggle_alert(&mut self) {
        self.show_alert = !self.show_alert;
    }

    pub fn tick(&mut self) {
        self.phase = (self.phase + 4) % 360;
        if self.gust > Fixed::from_bits(8) {
            self.gust = (self.gust * Fixed::from_bits(232)) / Fixed::ONE;
        } else if self.gust != Fixed::ZERO {
            self.gust = Fixed::ZERO;
        }
    }
}

#[component]
struct HorizonCanvas;

#[component]
struct PidScopeCanvas;

#[component]
struct AdvisoryCard;

#[timer(every = 33, export)]
fn flight_tick(state: model!(FlightDeck)) {
    state.tick();
}

#[system(order = Animation, export)]
fn paint_horizon(
    state: model!(FlightDeck),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with HorizonCanvas;),
) {
    let phase = Fixed::from_int(state.phase());
    let gust = state.gust();
    let sway_roll = Fixed::sin_deg(phase) * Fixed::from_int(3) + gust;
    let sway_pitch = Fixed::cos_deg(phase) * Fixed::from_int(2);
    let roll = Fixed::from_int(state.roll_deg()) + sway_roll;
    let pitch = Fixed::from_int(state.pitch_deg()) + sway_pitch;

    let surface = theme.resolve(ColorToken::SurfaceVariant);
    let outline = theme.resolve(ColorToken::Outline);
    let accent = theme.resolve(ACCENT);
    let safe = theme.resolve(SAFE_COLOR);
    let warn = theme.resolve(WARN_COLOR);
    let ink = theme.resolve(ColorToken::OnSurface);

    let cos_r = Fixed::cos_deg(roll);
    let sin_r = Fixed::sin_deg(roll);
    let bank_warn = roll.abs() > Fixed::from_int(20);
    let ring_col = if bank_warn { warn } else { accent };

    for (canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let cx = w / Fixed::from_int(2);
        let cy = h / Fixed::from_int(2);
        let radius = (w.min(h) / Fixed::from_int(2) - Fixed::from_int(8)).max(Fixed::from_int(28));
        let pitch_px = pitch * Fixed::from_int(2);
        let hx = cx - sin_r * pitch_px;
        let hy = cy + cos_r * pitch_px;

        // Outer instrument rings & top bank arc
        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);
        canvas.stroke_circle(cx, cy, radius, 1, outline);
        canvas.stroke_circle(cx, cy, radius - Fixed::from_int(14), 1, outline);
        canvas.arc(
            cx,
            cy,
            radius,
            Fixed::from_int(210),
            Fixed::from_int(330),
            2,
            ring_col,
        );

        // Tilted artificial horizon line
        let span = radius - Fixed::from_int(6);
        let x1 = hx - cos_r * span;
        let y1 = hy - sin_r * span;
        let x2 = hx + cos_r * span;
        let y2 = hy + sin_r * span;
        canvas.line(x1, y1, x2, y2, 2, safe);

        // +10 / -10 pitch ladder bars
        let ladder = span / Fixed::from_int(2);
        let up_off = Fixed::from_int(14);
        let lx1 = hx - sin_r * up_off - cos_r * ladder;
        let ly1 = hy + cos_r * up_off - sin_r * ladder;
        let lx2 = hx - sin_r * up_off + cos_r * ladder;
        let ly2 = hy + cos_r * up_off + sin_r * ladder;
        canvas.line(lx1, ly1, lx2, ly2, 1, outline);

        let dn_off = Fixed::from_int(-14);
        let dx1 = hx - sin_r * dn_off - cos_r * ladder;
        let dy1 = hy + cos_r * dn_off - sin_r * ladder;
        let dx2 = hx - sin_r * dn_off + cos_r * ladder;
        let dy2 = hy + cos_r * dn_off + sin_r * ladder;
        canvas.line(dx1, dy1, dx2, dy2, 1, outline);

        // Bank indicator dot on top arc
        let bank_a = Fixed::from_int(270) + roll;
        let bx = cx + Fixed::cos_deg(bank_a) * radius;
        let by = cy + Fixed::sin_deg(bank_a) * radius;
        canvas.fill_circle(bx, by, 4, ring_col);

        // Fixed aircraft boresight reticle at center
        canvas.line(cx - Fixed::from_int(16), cy, cx - Fixed::from_int(5), cy, 2, ink);
        canvas.line(cx + Fixed::from_int(5), cy, cx + Fixed::from_int(16), cy, 2, ink);
        canvas.fill_circle(cx, cy, 3, accent);
    }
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
        let target_y = base_y - (plot_h * Fixed::from_bits(176)) / Fixed::ONE; // 0.69 height = setpoint 1.0

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);

        // Reference grid + setpoint 1.0 target line
        let mid_y = base_y - (plot_h * Fixed::from_bits(88)) / Fixed::ONE;
        let top_y = pad_y + Fixed::from_int(4);
        canvas.line(pad_x, base_y, w - pad_x, base_y, 1, outline);
        canvas.line(pad_x, mid_y, w - pad_x, mid_y, 1, outline);
        canvas.line(pad_x, top_y, w - pad_x, top_y, 1, outline);
        canvas.line(pad_x, target_y, w - pad_x, target_y, 1, safe);

        // Simulate real discrete closed-loop 2nd-order PID step response in Q24.8 Fixed
        let dt = Fixed::from_bits(64); // 0.25s step
        let drag = Fixed::from_bits(84); // 0.33 natural air damping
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
            let disturbance = if i == 12 { gust / Fixed::from_int(20) } else { Fixed::ZERO };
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

#[system(order = Animation, export)]
fn sync_advisory(
    state: model!(FlightDeck),
    cards: query!(mut WidgetTransform3D; with AdvisoryCard;),
) {
    let tilt = Fixed::from_int(ADVISORY_TILT_DEG) + state.gust() / Fixed::from_int(2);
    for xform in cards {
        xform.0 = Transform3D::rotate_y_perspective(tilt, Fixed::from_int(260));
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(FlightDeck)) {
    app.add_timer(flight_tick::timer(state.clone()));
    app.add_system(paint_horizon::system(state.clone()));
    app.add_system(paint_pid_scope::system(state.clone()));
    app.add_system(sync_advisory::system(state));
}

#[compose(export)]
pub fn panel(state: model!(FlightDeck)) -> Entity {
    ui! {
        Column (
            id: "flight_deck",
            width: Dimension::FULL,
            grow: 1,
            padding: 12,
            gap: 8,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween, gap: 8) {
                Row (gap: 6, align: AlignItems::Center) {
                    Text (font_size: 12, text_color: ColorToken::OnSurface, "FLIGHT PID DECK")
                    Text (
                        capacity: 18,
                        font_size: 10,
                        text_color: ${ if state.kp() > Fixed::from_bits(640) { WARN_COLOR } else { SAFE_COLOR } },
                        ${ if state.kp() > Fixed::from_bits(640) { "OVERSHOOT" } else { "DAMPED" } }
                    )
                }
                Row (gap: 6, align: AlignItems::Center) {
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
                    Button (
                        height: 22,
                        padding: Padding::hv(8, 2),
                        border_radius: 6,
                        font_size: 10,
                        normal_color: ${ if state.show_alert() { WARN_COLOR } else { ColorToken::SurfaceVariant } },
                        pressed_color: ColorToken::Outline,
                        text_color: ${ if state.show_alert() { ColorToken::OnPrimary } else { ColorToken::OnSurface } },
                        "HUD 3D"
                    ) on Tap {
                        state.toggle_alert();
                    }
                }
            }

            TabBar (
                id: "flight_modes",
                width: Dimension::FULL,
                height: 28,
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
                min_height: 126,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 8) {
                    Canvas (id: "horizon", height: Dimension::FULL, grow: 1, min_height: 120, border: (ColorToken::Outline, 1), border_radius: 8) [HorizonCanvas]
                    Canvas (id: "pid_scope", height: Dimension::FULL, grow: 1.45, min_height: 120, border: (ColorToken::Outline, 1), border_radius: 8) [PidScopeCanvas]
                }

                if ${ state.show_alert() } {
                    Stack (
                        width: Dimension::FULL,
                        height: Dimension::FULL,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) [IgnoreHitTest] {
                        View () [
                            DropShadow::new(id("advisory_badge"))
                                .with_offset(0, 6)
                                .with_blur_radius(8)
                                .with_opacity(110),
                            IgnoreHitTest,
                        ]
                        Column (
                            id: "advisory_badge",
                            frame: (196, 54),
                            padding: 8,
                            gap: 2,
                            border_radius: 9,
                            border: (WARN_COLOR, 1),
                            bg_color: ColorToken::Surface,
                            justify: JustifyContent::Center,
                            enter: SNAPPY.slide_px(0, -10).fade(),
                            exit: INTERACTIVE.fade()
                        ) [
                            BackgroundBlur::new(Fixed::from_int(8)),
                            AdvisoryCard,
                            TransformOrigin::CENTRE,
                            WidgetTransform3D(Transform3D::IDENTITY),
                            IgnoreHitTest,
                        ] {
                            Text (font_size: 10, text_color: WARN_COLOR, "BANK / GAIN ADVISORY")
                            Text (
                                capacity: 36,
                                font_size: 10,
                                text_color: ColorToken::OnSurface,
                                ${ format_args!("Roll {} deg · Kp {:.2}", state.roll_deg(), state.kp()) }
                            )
                        }
                    }
                }
            }

            Row (width: Dimension::FULL, gap: 10, align: AlignItems::Center) {
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Kp")
                        Text (capacity: 12, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kp()) })
                    }
                    Slider (id: "kp_slider", width: Dimension::FULL, height: 18, min: Fixed::from_bits(76), max: Fixed::from_int(4), value: ${ state.kp() }) on ValueChanged {
                        state.set_kp(event.new);
                    }
                }
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Ki")
                        Text (capacity: 12, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.ki()) })
                    }
                    Slider (id: "ki_slider", width: Dimension::FULL, height: 18, min: Fixed::ZERO, max: Fixed::from_bits(384), value: ${ state.ki() }) on ValueChanged {
                        state.set_ki(event.new);
                    }
                }
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Kd")
                        Text (capacity: 12, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kd()) })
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
