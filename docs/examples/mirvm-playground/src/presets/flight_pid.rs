use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui::types::Color;
use mirui::ui::{ComputedRect, IgnoreHitTest};
use mirui::ui::widgets::{BackgroundBlur, Button, Canvas, Slider, Text};
use mirui_sprite_stack::{
    Camera, HeightField, Pose, Resolution, SpriteStackAssets, StackStage, StackViewport,
    StackVisual, TerrainCell, TerrainGrid,
};

// Cascaded Flight Control System (FCS-01):
// Outer runway guidance -> target_roll -> Inner Kp/Ki/Kd Roll PID -> sin(roll) lift -> jet_x
// Terrain palette, canyon HeightField, StackStage, camera & pose all compile live in mircc!
const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;
const CAMERA_YAW_DEG: i32 = 8;
const CAMERA_PITCH_DEG: i32 = 25;
const CAMERA_SCALE: f32 = 1.33;
const TERRAIN_COLS: u16 = 32;
const TERRAIN_ROWS: u16 = 16;
const TERRAIN_CELL_SIZE: i32 = 6;
const STEP_SAMPLES: i32 = 22;

fn terrain_palette() -> Vec<Color> {
    vec![
        Color::rgb(18, 42, 68),    // 0: deep ocean / river water
        Color::rgb(26, 62, 92),    // 1: coastal shallows
        Color::rgb(46, 54, 66),    // 2: runway asphalt
        Color::rgb(198, 214, 234), // 3: runway centerline stripe
        Color::rgb(245, 168, 52),  // 4: amber runway edge beacon
        Color::rgb(34, 88, 64),    // 5: pine lowland
        Color::rgb(48, 114, 78),   // 6: sunlit meadow / ridge
        Color::rgb(78, 92, 108),   // 7: alpine slate rock
        Color::rgb(112, 128, 146), // 8: high canyon crest
        Color::rgb(218, 228, 240), // 9: snow-capped peak
    ]
}

fn build_flight_terrain() -> HeightField {
    let grid = TerrainGrid::repeating([TERRAIN_COLS, TERRAIN_ROWS], TERRAIN_CELL_SIZE.into())
        .unwrap()
        .with_elevation((-16).into(), 3.into())
        .unwrap();
    let mut field = HeightField::empty(grid, terrain_palette());
    let rows = TERRAIN_ROWS;

    // 1. Coastal river shallows + central runway asphalt (wraps around col 0)
    let _ = field.fill_rect([3, 0], [1, rows], TerrainCell { level: 0, material: 1 });
    let _ = field.fill_rect([28, 0], [1, rows], TerrainCell { level: 0, material: 1 });
    let _ = field.fill_rect([0, 0], [3, rows], TerrainCell { level: 1, material: 2 });
    let _ = field.fill_rect([30, 0], [2, rows], TerrainCell { level: 1, material: 2 });

    // 2. Stepped canyon walls: pine foothills -> meadow -> alpine slate -> snow crests
    let _ = field.fill_rect([6, 0], [2, rows], TerrainCell { level: 3, material: 5 });
    let _ = field.fill_rect([24, 0], [2, rows], TerrainCell { level: 3, material: 5 });
    let _ = field.fill_rect([8, 0], [2, rows], TerrainCell { level: 5, material: 6 });
    let _ = field.fill_rect([22, 0], [2, rows], TerrainCell { level: 5, material: 6 });
    let _ = field.fill_rect([10, 0], [2, rows], TerrainCell { level: 7, material: 7 });
    let _ = field.fill_rect([20, 0], [2, rows], TerrainCell { level: 7, material: 7 });
    let _ = field.fill_rect([12, 0], [2, rows], TerrainCell { level: 9, material: 8 });
    let _ = field.fill_rect([18, 0], [2, rows], TerrainCell { level: 9, material: 8 });
    let _ = field.fill_rect([14, 0], [4, rows], TerrainCell { level: 11, material: 9 });

    // 3. Runway centerline dashes, amber edge beacons, and staggered canyon ridges
    for band in 0..4 {
        let r = (band * 4) as u16;
        let _ = field.fill_rect([0, r], [1, 2], TerrainCell { level: 1, material: 3 });
        let _ = field.set_cell([2, r], TerrainCell { level: 1, material: 4 });
        let _ = field.set_cell([30, r], TerrainCell { level: 1, material: 4 });
        let _ = field.fill_rect([7, r], [2, 2], TerrainCell { level: 5, material: 6 });
        let _ = field.fill_rect([23, r + 2], [2, 2], TerrainCell { level: 5, material: 6 });
        let _ = field.fill_rect([11, r + 1], [2, 2], TerrainCell { level: 9, material: 8 });
        let _ = field.fill_rect([19, r], [2, 2], TerrainCell { level: 9, material: 8 });
        let _ = field.fill_rect([13, r + 2], [2, 2], TerrainCell { level: 11, material: 9 });
    }
    field
}

const SURFACE_WELL: StylePreset = style! {
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 7,
};

const MODE_CHIP: StylePreset<Button> = style! {
    height: 19,
    padding: (7, 1),
    border_radius: 4,
    font_size: 9,
    pressed_color: ColorToken::Outline,
};

const TOOLBAR_BTN: StylePreset<Button> = style! {
    height: 21,
    padding: (7, 1),
    border_radius: 5,
    font_size: 9,
    pressed_color: ColorToken::Outline,
};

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

        // Advance forward over the repeating canyon runway (TERRAIN_ROWS * TERRAIN_CELL_SIZE)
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
        let dt: Fixed = 0.125.into();        // 0.125s physics step
        let roll_damp: Fixed = 0.062.into(); // tiny aerodynamic roll damping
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

#[component]
struct FlightDeckRoot;

#[component]
struct TerrainActor {
    mounted: bool,
}

#[component]
struct JetActor {
    mounted: bool,
}

#[component]
struct PidScopeCanvas;

#[timer(every = 33, export)]
fn flight_tick(state: model!(FlightDeck)) {
    state.tick();
}

#[system(order = Animation, export)]
fn drive_flight(
    state: model!(FlightDeck),
    stacks: res!(SpriteStackAssets),
    decks: query!(ComputedRect; with FlightDeckRoot;),
    terrains: query!(Entity, mut TerrainActor),
    jets: query!(Entity, mut JetActor),
    commands: commands!(),
) {
    for rect in decks {
        if rect.0.w > 40 {
            state.set_compact(rect.0.w < 400);
        }
    }
    let stage = state.stage();
    for (entity, actor) in terrains {
        if !actor.mounted {
            actor.mounted = true;
            commands
                .stage(&stage)
                .attach(entity, StackVisual::new(state.terrain()).at(Pose::default()));
        }
    }
    let yaw_crab = (state.vel_x() * Fixed::from(0.55))
        .clamp((-22).into(), 22.into());
    let jet_pose = Pose {
        position: [state.jet_x(), state.altitude(), state.flight_z()],
        yaw: yaw_crab,
        pitch: state.pitch(),
        // StackViewport +roll tilts left wing down; negate so +roll = right wing down (+x turn)
        roll: -state.roll(),
    };
    for (entity, actor) in jets {
        if !actor.mounted {
            if let Some(jet) = stacks.get("jet") {
                actor.mounted = true;
                commands
                    .stage(&stage)
                    .attach(entity, StackVisual::new(jet).at(jet_pose));
            }
        } else {
            commands.stage(&stage).set_pose(entity, jet_pose);
        }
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
        let pad_x: Fixed = 8.into();
        let pad_top: Fixed = 8.into();
        let bar_h: Fixed = 16.into();
        let pad_bot = bar_h + pad_top;
        let plot_w = (w - pad_x * 2).max(36.into());
        let plot_h = (h - pad_top - pad_bot).max(36.into());
        let base_y = h - pad_bot;
        let target_y = base_y - plot_h * Fixed::from(0.656); // 30 deg setpoint

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 6, surface);

        // Avionics oscilloscope graticule (horizontal levels + vertical time ticks)
        let mid_y = base_y - plot_h * Fixed::from(0.328);
        let q1_x = pad_x + plot_w / 4;
        let q2_x = pad_x + plot_w / 2;
        let q3_x = pad_x + (plot_w * 3) / 4;
        canvas.line(pad_x, base_y, w - pad_x, base_y, 1, outline);
        canvas.line(pad_x, mid_y, w - pad_x, mid_y, 1, outline);
        canvas.line(q1_x, pad_top, q1_x, base_y, 1, outline);
        canvas.line(q2_x, pad_top, q2_x, base_y, 1, outline);
        canvas.line(q3_x, pad_top, q3_x, base_y, 1, outline);
        canvas.line(pad_x, target_y, w - pad_x, target_y, 1, safe);

        // Exact Inner Roll PID step response (0 -> 30 deg, derivative-on-measurement -Kd * rate)
        let dt: Fixed = 0.18.into(); // 0.18s step across 22 samples (~3.8s window)
        let damp: Fixed = 0.055.into();
        let y_min: Fixed = (-0.15).into();
        let y_max: Fixed = 1.8.into();
        let over_mark: Fixed = 1.11.into();
        let mut y = Fixed::ZERO;
        let mut rate = Fixed::ZERO;
        let mut integ = Fixed::ZERO;
        let mut prev_x = pad_x;
        let mut prev_py = base_y;
        let inv_span = plot_w / (STEP_SAMPLES - 1);
        let scale_y = plot_h * Fixed::from(0.656);

        for i in 0..STEP_SAMPLES {
            let x = pad_x + inv_span * i;
            let err = Fixed::ONE - y;
            integ = (integ + err * dt).clamp((-2).into(), 2.into());
            let disturb = if i == 10 {
                gust.abs() / 140
            } else {
                Fixed::ZERO
            };
            let u = kp * err + ki * integ - kd * rate - disturb;
            rate = (rate + (u - damp * rate) * dt).clamp((-14).into(), 14.into());
            y = (y + rate * dt).clamp(y_min, y_max);

            let py = (base_y - y * scale_y).clamp(pad_top, base_y);
            if i > 0 {
                let col = if y > over_mark { warn } else { accent };
                canvas.line(prev_x, prev_py, x, py, 2, col);
            }
            if i == cursor_idx {
                canvas.line(x, pad_top, x, base_y, 1, outline);
                canvas.fill_circle(x, py, 3, ink);
                canvas.fill_circle(x, py, 2, accent);
            }
            prev_x = x;
            prev_py = py;
        }

        // Live Bank Angle Tracker (-60 deg .. 0 .. +60 deg): green = CMD, dot = ACTUAL roll
        let bar_y = h - Fixed::from(10);
        let center_x = pad_x + plot_w / 2;
        let half_w = plot_w / 2;
        let tick_half: Fixed = 4.into();
        canvas.line(pad_x, bar_y, w - pad_x, bar_y, 2, outline);
        canvas.line(
            center_x,
            bar_y - tick_half,
            center_x,
            bar_y + tick_half,
            1,
            outline,
        );

        let cmd_px = (center_x + (state.target_roll() * half_w) / 60)
            .clamp(pad_x, w - pad_x);
        let act_px = (center_x + (state.roll() * half_w) / 60)
            .clamp(pad_x, w - pad_x);
        let bank_err = (state.target_roll() - state.roll()).abs();
        let err_col = if bank_err > 14 {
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
        center: [x / 3, alt - Fixed::from(5), z + Fixed::from(9)],
        yaw: CAMERA_YAW_DEG.into(),
        pitch: CAMERA_PITCH_DEG.into(),
        scale: CAMERA_SCALE.into(),
        focal_distance: Some(140.into()),
        range: 86.into(),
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
                if flight_deck.width < 400 { Padding::all(7) }
                else { Padding::all(10) }
            },
            row_gap: @(id(flight_deck).width) {
                if flight_deck.width < 400 { 5.into() }
                else { 7.into() }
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
                        frame: 7,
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
                            padding: (6, 2),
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
                            style: TOOLBAR_BTN,
                            padding: (6, 1),
                            normal_color: ACCENT,
                            pressed_color: ColorToken::Secondary,
                            text_color: ColorToken::OnPrimary,
                            ${ match state.mode() {
                                FlightMode::Hover => "HOV",
                                FlightMode::Cruise => "CRS",
                                FlightMode::Acro => "ACR",
                            }}
                        ) on Tap {
                            state.cycle_mode();
                        }
                        Button (
                            style: TOOLBAR_BTN,
                            padding: (6, 1),
                            normal_color: ColorToken::SurfaceVariant,
                            text_color: ACCENT,
                            ${ if state.compact_scope() { "3D" } else { "PID" } }
                        ) on Tap {
                            state.toggle_compact_view();
                        }
                    } else {
                        Row (
                            padding: 2,
                            gap: 2,
                            border_radius: 6,
                            bg_color: ColorToken::SurfaceVariant,
                            border: (ColorToken::Outline, 1)
                        ) {
                            Button (
                                style: MODE_CHIP,
                                normal_color: ${ if state.mode() == FlightMode::Hover { ACCENT } else { ColorToken::SurfaceVariant } },
                                text_color: ${ if state.mode() == FlightMode::Hover { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } },
                                "HOV"
                            ) on Tap {
                                state.select_mode(FlightMode::Hover);
                            }
                            Button (
                                style: MODE_CHIP,
                                normal_color: ${ if state.mode() == FlightMode::Cruise { ACCENT } else { ColorToken::SurfaceVariant } },
                                text_color: ${ if state.mode() == FlightMode::Cruise { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } },
                                "CRS"
                            ) on Tap {
                                state.select_mode(FlightMode::Cruise);
                            }
                            Button (
                                style: MODE_CHIP,
                                normal_color: ${ if state.mode() == FlightMode::Acro { WARN_COLOR } else { ColorToken::SurfaceVariant } },
                                text_color: ${ if state.mode() == FlightMode::Acro { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } },
                                "ACR"
                            ) on Tap {
                                state.select_mode(FlightMode::Acro);
                            }
                        }
                    }

                    Button (
                        style: TOOLBAR_BTN,
                        normal_color: ColorToken::SurfaceVariant,
                        text_color: ColorToken::OnSurface,
                        "GUST"
                    ) on Tap {
                        state.trigger_gust();
                    }
                    if ${ !state.compact() } {
                        Button (
                            style: TOOLBAR_BTN,
                            normal_color: ${ if state.show_alert() { WARN_COLOR } else { ColorToken::SurfaceVariant } },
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
                View (frame: 0) [TerrainActor { mounted: false }, IgnoreHitTest]
                View (frame: 0) [JetActor { mounted: false }, IgnoreHitTest]
                Row (frame: Dimension::FULL, gap: 8) {
                    if ${ !state.compact() || !state.compact_scope() } {
                        Column (height: Dimension::FULL, grow: 1.55, gap: 5) {
                            StackViewport (
                                id: "flight_viewport",
                                stage: ${ state.stage() },
                                camera: ${ chase_camera(state.jet_x(), state.flight_z(), state.altitude()) },
                                resolution: viewport_resolution(),
                                width: Dimension::FULL,
                                grow: 1,
                                bg_color: Color::rgb(11, 21, 36),
                                border: (ColorToken::Outline, 1)
                            )
                            // Digital Avionics Telemetry Strip
                            Row (
                                style: SURFACE_WELL,
                                width: Dimension::FULL,
                                padding: (8, 4),
                                border_radius: 6,
                                justify: JustifyContent::SpaceBetween,
                                align: AlignItems::Center
                            ) {
                                Row (gap: 4, align: AlignItems::Center) {
                                    Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "ROLL")
                                    Text (
                                        capacity: 10,
                                        font_size: 10,
                                        text_color: ${ if state.roll().abs() > 38 { WARN_COLOR } else { ColorToken::OnSurface } },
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
                            style: SURFACE_WELL,
                            height: Dimension::FULL,
                            grow: 1,
                            padding: 6,
                            gap: 4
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
                        BackgroundBlur::new(8.into()),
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
                style: SURFACE_WELL,
                width: Dimension::FULL,
                padding: (9, 6),
                gap: 10,
                align: AlignItems::Center
            ) {
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "P · PROP")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kp()) })
                    }
                    Slider (id: "kp_slider", frame: (Dimension::FULL, 16), min: Fixed::from(0.4), max: 7, value: ${ state.kp() }) on ValueChanged {
                        state.set_kp(event.new);
                    }
                }
                if ${ !state.compact() } {
                    Column (grow: 1, gap: 2) {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "I · INTG")
                            Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.ki()) })
                        }
                        Slider (id: "ki_slider", frame: (Dimension::FULL, 16), min: 0, max: 3, value: ${ state.ki() }) on ValueChanged {
                            state.set_ki(event.new);
                        }
                    }
                }
                Column (grow: 1, gap: 2) {
                    Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 9, text_color: ColorToken::OnSurfaceVariant, "D · DAMP")
                        Text (capacity: 10, font_size: 10, text_color: ACCENT, ${ format_args!("{:.2}", state.kd()) })
                    }
                    Slider (id: "kd_slider", frame: (Dimension::FULL, 16), min: 0, max: 3, value: ${ state.kd() }) on ValueChanged {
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
