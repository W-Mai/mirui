//! Layer 2: Curated product-grade composite application scenarios (Orbit-Console aesthetic)
//! plus the live `ShowcaseReel` scorecard overlay.

use alloc::format;
use alloc::string::String;
use alloc::vec;

use mirui::anim::{Spring, SpringConfig};
use mirui::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use mirui::input::event::sim::{SimAction, SimTimeline};
use mirui::prelude::*;
use mirui::render::command::DrawCommand;
use mirui::render::font::FontStack;
use mirui::render::raster::FillRule;
use mirui::render::scene::Paint;
use mirui::types::{Color, Dimension, Fixed, Point, Transform};
use mirui::ui::dirty::Dirty;
use mirui::ui::layout::Padding;
use mirui::ui::widgets::lazy_list::CreateCell;
use mirui::ui::widgets::{Canvas, LazyList, ParagraphStyle, TabContent};
use mirui_macros::{component, compose, event, model, system, ui, view};

use crate::assets::{BenchTextures, FONT_DISPLAY_SDF, ui_font_stack};
use crate::cap_graphics::build_bench_app;
use crate::metrics::ThroughputMetric;
use crate::profile::{BenchProfile, find_spec};
use crate::runner::{RunConfig, VisualRunOutput, run_visual_passes};
use crate::score::ScoreCard;
use crate::theme::{PATH_DIAL_NEEDLE, palette};

#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
use mirui::types::Transform3D;
#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
use mirui::ui::OffscreenRender;
#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
use mirui::ui::widgets::{BackgroundBlur, DropShadow, WidgetTransform3D};

// ===========================================================================
// Scene 1: `scene_orbit_cockpit` — Orbit Telemetry Cockpit
// ===========================================================================

#[model]
pub(crate) struct OrbitTelemetry {
    #[observe]
    frame: u32,
    #[observe]
    altitude_km: i32,
    #[observe]
    velocity_ms: i32,
    #[observe]
    bus_temp_c: i32,
    #[observe]
    link_dbm: i32,
    #[observe]
    power_pct: i32,
    #[observe]
    status_ok: bool,
}

#[model]
impl OrbitTelemetry {
    pub(crate) fn step(&mut self, frame: u32) {
        self.frame = frame;
        // 60 Hz fast channels
        let s = Fixed::sin_deg(Fixed::from_int(((frame * 7) % 360) as i32));
        self.altitude_km = 408 + (s * Fixed::from_int(12)).to_int();
        self.velocity_ms = 7660 + (s * Fixed::from_int(45)).to_int();
        // 10 Hz medium channels (every 6 frames)
        if frame.is_multiple_of(6) {
            self.bus_temp_c = 28 + ((frame / 6) % 9) as i32;
            self.link_dbm = -64 - ((frame / 6) % 11) as i32;
        }
        // 2 Hz slow channels (every 30 frames)
        if frame.is_multiple_of(30) {
            self.power_pct = 84 + ((frame / 30) % 14) as i32;
            self.status_ok = !((frame / 30) % 4 == 3);
        }
    }
}

#[component]
struct OrbitWaveCanvas {
    width: u16,
    height: u16,
}

#[derive(Clone, Copy)]
struct OrbitTick(u32);

#[system]
fn update_orbit_wave_system(tick: res!(OrbitTick), canvases: query!(mut Canvas, OrbitWaveCanvas)) {
    let f = tick.0 as i32;
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let w = i32::from(cfg.width);
        let h = i32::from(cfg.height);
        // Calibrated instrument gridlines
        for g in 1..4 {
            let gy = (h * g) / 4;
            canvas.line(0, gy, w, gy, 1, palette::GRID_SUBTLE);
        }
        let segs = if w < 140 { 24 } else { 48 };
        let mid = Fixed::from_int(h / 2);
        let amp = Fixed::from_int((h / 2 - 4).max(4));
        for ch in 0..2 {
            let color = if ch == 0 {
                palette::ACCENT_BLUE
            } else {
                palette::ACCENT_CYAN
            };
            let mut px = Fixed::ZERO;
            let mut py = mid;
            for i in 0..=segs {
                let x = Fixed::from_ratio(i * w, segs);
                let deg =
                    Fixed::from_int((i * 22 + f * (if ch == 0 { 8 } else { 13 }) + ch * 90) % 360);
                let y = mid
                    + Fixed::sin_deg(deg)
                        * amp
                        * Fixed::from_ratio(if ch == 0 { 8 } else { 5 }, 10);
                if i > 0 {
                    canvas.line(px, py, x, y, Fixed::from_ratio(3, 2), color);
                }
                px = x;
                py = y;
            }
        }
    }
}

#[compose]
fn orbit_power_card(m: model!(OrbitTelemetry), sdf_stack: FontStack) -> Entity {
    ui! {
        Column (grow: 1.0, padding: 8, gap: 2, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
            Text ("POWER", font_size: 10, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
            Text (text: ${ format!("{}%", m.power_pct()) }, font_size: 18, font_stack: sdf_stack, text_color: ColorToken::Success, paragraph: ParagraphStyle::label_start())
        }
    }
}

#[compose]
fn orbit_secondary_row(m: model!(OrbitTelemetry)) -> Entity {
    let m_tmp = m.clone();
    let m_rf = m.clone();
    let m_tk = m.clone();
    ui! {
        Row (width: Dimension::FULL, gap: 8) {
            Column (grow: 1.0, padding: 8, gap: 2, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
                Text ("BUS TEMP", font_size: 10, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                Text (text: ${ format!("{}°C", m_tmp.bus_temp_c()) }, font_size: 16, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
            }
            Column (grow: 1.0, padding: 8, gap: 2, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
                Text ("RF LINK", font_size: 10, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                Text (text: ${ format!("{} dBm", m_rf.link_dbm()) }, font_size: 16, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
            }
            Column (grow: 1.0, padding: 8, gap: 2, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
                Text ("TICK", font_size: 10, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                Text (text: ${ format!("#{:04}", m_tk.frame()) }, font_size: 16, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
            }
        }
    }
}

/// `scene_orbit_cockpit`: Orbit-Console dark telemetry cockpit testing multi-rate reactive
/// fan-out, Flexbox cards, rounded borders, coverage text, and waveform Canvas dirty merging.
pub fn run_orbit_cockpit(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("scene_orbit_cockpit").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let compact = config.profile == BenchProfile::Compact;
    let pad = if compact { 5 } else { 12 };
    let wave_w = config.profile.width().saturating_sub((pad * 2 + 12) as u16);
    let wave_h = match config.profile {
        BenchProfile::Compact => 36u16,
        BenchProfile::Embedded => 104u16,
        BenchProfile::Rich => 152u16,
    };

    // @bench-snippet:start scene_orbit_cockpit
    let telemetry = app
        .add_model(OrbitTelemetry {
            frame: 0,
            altitude_km: 408,
            velocity_ms: 7660,
            bus_temp_c: 28,
            link_dbm: -64,
            power_pct: 92,
            status_ok: true,
        })
        .finish();
    app.add_resource(OrbitTick(0));
    app.add_system(update_orbit_wave_system::system());

    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let m = telemetry.clone();
    let sdf_stack = FontStack::new(FONT_DISPLAY_SDF);
    app.compose(root, move |cx| {
        let m_dot = m.clone();
        let m_stat = m.clone();
        let m_alt = m.clone();
        let m_vel = m.clone();
        let m_extra = m.clone();
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: if compact { 4 } else { 8 }, bg_color: palette::BG_DEEP) {
                // Header bar with live status pill
                Row (width: Dimension::FULL, height: if compact { 16 } else { 26 }, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if compact { "ORBIT" } else { "ORBIT CONSOLE" }, font_size: if compact { 10 } else { 14 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Row (
                        padding: Padding::hv_px(if compact { 5 } else { 8 }, 2),
                        gap: 4,
                        align: AlignItems::Center,
                        bg_color: palette::PANEL,
                        border_radius: 10,
                        border_width: 1,
                        border_color: palette::BORDER
                    ) {
                        View (
                            width: 6,
                            height: 6,
                            border_radius: 3,
                            bg_color: ${ if m_dot.status_ok() { palette::ACCENT_MINT } else { palette::ACCENT_AMBER } }
                        )
                        Text (
                            text: ${ if compact { if m_stat.status_ok() { "OK" } else { "TR" } } else if m_stat.status_ok() { "NOMINAL" } else { "TRIM" } },
                            font_size: if compact { 8 } else { 10 },
                            text_color: ColorToken::OnSurface,
                            paragraph: ParagraphStyle::label()
                        )
                    }
                }
                // Metric card grid (2x2 on Compact, 2x3 on Embedded/Rich)
                Row (width: Dimension::FULL, gap: if compact { 4 } else { 8 }) {
                    Column (grow: 1.0, padding: Padding::px(if compact { 4 } else { 8 }), gap: 2, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
                        Text (if compact { "ALT KM" } else { "ALTITUDE" }, font_size: if compact { 8 } else { 10 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                        Text (text: ${ if compact { format!("{}", m_alt.altitude_km()) } else { format!("{} KM", m_alt.altitude_km()) } }, font_size: if compact { 12 } else { 18 }, font_stack: sdf_stack.clone(), text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_start())
                    }
                    Column (grow: 1.0, padding: Padding::px(if compact { 4 } else { 8 }), gap: 2, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
                        Text (if compact { "VEL M/S" } else { "VELOCITY" }, font_size: if compact { 8 } else { 10 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                        Text (text: ${ if compact { format!("{}", m_vel.velocity_ms()) } else { format!("{} M/S", m_vel.velocity_ms()) } }, font_size: if compact { 12 } else { 18 }, font_stack: sdf_stack.clone(), text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_start())
                    }
                    walk 0..(if compact { 0usize } else { 1usize }) with _p {
                        orbit_power_card (m_extra.clone(), sdf_stack.clone())
                    }
                }
                walk 0..(if compact { 0usize } else { 1usize }) with _r2 {
                    orbit_secondary_row (m_extra.clone())
                }
                // Dual-channel waveform telemetry panel
                Column (grow: 1.0, width: Dimension::FULL, padding: Padding::px(if compact { 4 } else { 8 }), gap: 4, bg_color: palette::PANEL, border_radius: 8, border_width: 1, border_color: palette::BORDER) {
                    walk 0..(if compact { 0usize } else { 1usize }) with _wh {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Text ("ATTITUDE · GYRO X/Y", font_size: 10, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                            Text ("60 Hz", font_size: 10, text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_end())
                        }
                    }
                    Canvas (grow: 1.0, width: Dimension::FULL) [OrbitWaveCanvas { width: wave_w, height: wave_h }]
                }
            }
        }
    });
    // @bench-snippet:end

    let drive = telemetry.clone();
    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |app, frame| {
            drive.step(frame);
            app.add_resource(OrbitTick(frame));
        },
        |timing, dirty| {
            (
                ThroughputMetric::new("fps", "FPS", timing.fps),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

// ===========================================================================
// Scene 2: `scene_chrono_dial` — Precision Vector Chrono Dial
// ===========================================================================

#[model]
struct DialState {
    #[observe]
    angle_deg: Fixed,
    #[observe]
    rpm_pct: i32,
}

#[model]
impl DialState {
    fn set_pose(&mut self, angle: Fixed, pct: i32) {
        self.angle_deg = angle;
        self.rpm_pct = pct;
    }
}

#[component]
#[derive(Clone, Copy)]
struct DialBezel {
    size: u16,
    sweep_deg: Fixed,
}

#[system]
fn draw_dial_bezel_system(canvases: query!(mut Canvas, DialBezel)) {
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let s = i32::from(cfg.size);
        let cx = Fixed::from_int(s / 2);
        let cy = Fixed::from_int(s / 2);
        let outer_r = Fixed::from_int(s / 2 - 4);
        let arc_r = Fixed::from_int(s / 2 - if s < 150 { 12 } else { 24 });
        let stroke = Fixed::from_int(if s < 150 { 6 } else { 14 });

        // Outer dial housing ring
        canvas.fill_circle(cx, cy, outer_r, palette::PANEL);
        canvas.stroke_circle(cx, cy, outer_r, Fixed::ONE, palette::BORDER);

        // 60 calibrated perimeter ticks (major every 5 ticks)
        let tick_count = if s < 150 { 24 } else { 60 };
        for i in 0..tick_count {
            let deg = Fixed::from_int(-210 + (i * 240) / tick_count);
            let major = i % 5 == 0;
            let r0 = outer_r - Fixed::from_int(if major { 8 } else { 4 });
            let r1 = outer_r - Fixed::from_int(2);
            let c = Fixed::cos_deg(deg);
            let sn = Fixed::sin_deg(deg);
            canvas.line(
                cx + c * r0,
                cy + sn * r0,
                cx + c * r1,
                cy + sn * r1,
                if major {
                    Fixed::from_ratio(3, 2)
                } else {
                    Fixed::ONE
                },
                if major {
                    palette::TEXT_PRIMARY
                } else {
                    palette::BORDER
                },
            );
        }

        // Background track + live thick anti-aliased sweep arc (-210° .. +30°)
        canvas.arc(
            cx,
            cy,
            arc_r,
            Fixed::from_int(150),
            Fixed::from_int(390),
            stroke,
            palette::GRID_SUBTLE,
        );
        let end_deg = Fixed::from_int(150) + cfg.sweep_deg;
        canvas.arc(
            cx,
            cy,
            arc_r,
            Fixed::from_int(150),
            end_deg,
            stroke,
            palette::ACCENT_BLUE,
        );
        // Center hub
        canvas.fill_circle(
            cx,
            cy,
            Fixed::from_int(if s < 150 { 4 } else { 8 }),
            palette::ACCENT_CYAN,
        );
    }
}

#[component]
#[derive(Clone, Copy)]
struct DialNeedleView {
    scale: Fixed,
    sweep_deg: Fixed,
}

#[view(component = DialNeedleView, name = "DialNeedleView", priority = 60)]
fn render_dial_needle(state: component!(), paint: paint!()) {
    let rect = paint.rect();
    let cx = rect.x + rect.w / 2;
    let cy = rect.y + rect.h / 2;
    // Arc starts at 150° (bottom-left) and sweeps clockwise by `sweep_deg`.
    // PATH_DIAL_NEEDLE points straight up (-90° = 270°) with pivot at (12, 46), so rotating
    // by `240° + sweep_deg` aligns the coral pointer directly with the live arc tip.
    let rot_deg = Fixed::from_int(240) + state.sweep_deg;
    let local = Transform::translate(cx, cy)
        .compose(&Transform::rotate_deg(rot_deg))
        .compose(&Transform::scale(state.scale, state.scale))
        .compose(&Transform::translate(
            Fixed::from_int(-12),
            Fixed::from_int(-46),
        ));
    let xform = paint.transform().compose(&local);
    let fill = Paint::Color(palette::ACCENT_CORAL);
    paint.draw(&DrawCommand::FillPath {
        path: &PATH_DIAL_NEEDLE,
        transform: xform,
        paint: &fill,
        fill_rule: FillRule::NonZero,
        opa: 245,
    });
}

#[derive(Clone, Copy)]
struct DialAngleRes(Fixed);

#[system]
fn sync_dial_system(
    angle: res!(DialAngleRes),
    bezels: query!(mut DialBezel),
    needles: query!(Entity, mut DialNeedleView),
    commands: commands!(),
) {
    let deg = angle.0;
    for mut b in bezels {
        b.sweep_deg = deg;
    }
    for (entity, mut needle) in needles {
        needle.sweep_deg = deg;
        commands.insert(entity, Dirty);
    }
}

#[compose]
fn dial_thrust_label(m: model!(DialState)) -> Entity {
    ui! {
        Text (
            text: ${ format!("{}° THRUST", m.angle_deg().to_int()) },
            font_size: 11,
            text_color: ColorToken::Secondary,
            paragraph: ParagraphStyle::label()
        )
    }
}

/// `scene_chrono_dial`: circular gauge with 60 ticks, sweeping thick Arc, spring-driven
/// affine rotated vector needle, large SDF digital readout, and translucent info pill.
pub fn run_chrono_dial(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("scene_chrono_dial").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let compact = config.profile == BenchProfile::Compact;
    let w = i32::from(config.profile.width());
    let h = i32::from(config.profile.height());
    let dial_size = (w.min(h) - if compact { 8 } else { 28 }).max(96) as u16;
    let dial_x = (w - i32::from(dial_size)) / 2;
    let dial_y = (h - i32::from(dial_size)) / 2;
    let needle_scale = Fixed::from_ratio(i32::from(dial_size), 130);

    let sdf_stack = FontStack::new(FONT_DISPLAY_SDF);

    // @bench-snippet:start scene_chrono_dial
    let dial_model = app
        .add_model(DialState {
            angle_deg: Fixed::from_int(120),
            rpm_pct: 50,
        })
        .finish();
    app.with_widget(render_dial_needle::view());
    app.add_resource(DialAngleRes(Fixed::from_int(120)));
    app.add_system(sync_dial_system::system());
    app.add_system(draw_dial_bezel_system::system());

    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let m = dial_model.clone();
    app.compose(root, move |cx| {
        let m_rpm = m.clone();
        let m_ang = m.clone();
        ui! {
            View (grow: 1.0, width: Dimension::FULL, height: Dimension::FULL, bg_color: palette::BG_DEEP) {
                Canvas (left: dial_x, top: dial_y, width: i32::from(dial_size), height: i32::from(dial_size)) [
                    DialBezel { size: dial_size, sweep_deg: Fixed::from_int(120) }
                ]
                View (left: dial_x, top: dial_y, width: i32::from(dial_size), height: i32::from(dial_size)) [
                    DialNeedleView { scale: needle_scale, sweep_deg: Fixed::from_int(120) },
                ]
                // Large scaled SDF center readout + translucent metric capsule
                Column (
                    left: dial_x + i32::from(dial_size) / 4,
                    top: dial_y + (i32::from(dial_size) * 58) / 100,
                    width: i32::from(dial_size) / 2,
                    padding: Padding::hv_px(6, if compact { 2 } else { 6 }),
                    gap: 2,
                    align: AlignItems::Center,
                    bg_color: Color::rgba(17, 19, 23, 185),
                    border_radius: 10,
                    border_width: 1,
                    border_color: palette::BORDER
                ) {
                    Text (
                        text: ${ format!("{:02}%", m_rpm.rpm_pct()) },
                        font_size: if compact { 18 } else { 44 },
                        font_stack: sdf_stack.clone(),
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label()
                    )
                    walk 0..(if compact { 0usize } else { 1usize }) with _th {
                        dial_thrust_label (m_ang.clone())
                    }
                }
            }
        }
    });
    // @bench-snippet:end

    let mut spring = Spring::preset(
        Fixed::from_int(30),
        Fixed::from_int(210),
        SpringConfig {
            duration_ms: 420,
            bounce: Fixed::from_ratio(22, 100),
        },
    );
    let drive = dial_model.clone();
    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |app, frame| {
            if frame.is_multiple_of(24) {
                let target = if (frame / 24).is_multiple_of(2) {
                    Fixed::from_int(215)
                } else {
                    Fixed::from_int(40)
                };
                spring.retarget(target, None);
            }
            spring.tick(16);
            let deg = spring.position.clamp(Fixed::ZERO, Fixed::from_int(240));
            let pct = (deg.to_int() * 100) / 240;
            drive.set_pose(deg, pct);
            app.add_resource(DialAngleRes(deg));
        },
        |timing, dirty| {
            (
                ThroughputMetric::new("fps", "FPS", timing.fps),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

// ===========================================================================
// Scene 3: `scene_media_console` — Multi-Page Media Console + Modal Tail Latency
// ===========================================================================

#[model]
struct MediaConsoleState {
    #[observe]
    modal_open: bool,
    #[observe]
    playing: bool,
}

#[model]
impl MediaConsoleState {
    fn set_modal(&mut self, open: bool) {
        self.modal_open = open;
    }

    fn toggle_play(&mut self) {
        self.playing = !self.playing;
    }
}

fn format_media_track(idx: u32) -> String {
    #[cfg(feature = "cjk-font")]
    {
        format!("频道 {:02} · 实时流", idx + 1)
    }
    #[cfg(not(feature = "cjk-font"))]
    {
        format!("TRACK {:02} · ORBIT LIVE", idx + 1)
    }
}

#[compose]
fn media_sub_label(item: model!(mirui::ui::widgets::lazy_list::ListItem)) -> Entity {
    ui! {
        Text (
            text: ${ format!("0{}:{:02} · 48kHz PCM", 2 + (item.index() % 4), (item.index() * 11) % 60) },
            font_size: 10,
            text_color: ColorToken::OnSurfaceVariant,
            paragraph: ParagraphStyle::label_start()
        )
    }
}

#[event]
fn build_media_cell(event: event!(CreateCell), compact: bool) -> Entity {
    let it_title = event.item.clone();
    let it_sub = event.item.clone();
    // Zero-copy handle over static Flash MIRX bytes; CreateCell only runs once per pooled row.
    let cover_tex = BenchTextures::load().radar_rgb565;
    let stack = ui_font_stack();
    ui! {
        Row (
            width: Dimension::FULL,
            height: if compact { 28 } else { 52 },
            padding: Padding::hv_px(if compact { 4 } else { 8 }, if compact { 2 } else { 6 }),
            gap: if compact { 6 } else { 10 },
            align: AlignItems::Center,
            bg_color: palette::PANEL,
            border_radius: 6
        ) {
            Image (src: cover_tex, width: if compact { 20 } else { 36 }, height: if compact { 20 } else { 36 }, radius: 4)
            Column (grow: 1.0, gap: 1) {
                Text (
                    text: ${ format_media_track(it_title.index()) },
                    font_size: if compact { 10 } else { 13 },
                    font_stack: stack.clone(),
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label_start()
                )
                walk 0..(if compact { 0usize } else { 1usize }) with _s {
                    media_sub_label (it_sub.clone())
                }
            }
        }
    }
}

/// `scene_media_console`: multi-tab media console with `LazyList`, controls (`Slider`/`Switch`/
/// `Button`), tab transitions, and fullscreen translucent modal overlay measuring `P95/P99`.
pub fn run_media_console(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("scene_media_console").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let compact = config.profile == BenchProfile::Compact;
    let w = i32::from(config.profile.width());
    let h = i32::from(config.profile.height());

    // @bench-snippet:start scene_media_console
    let state = app
        .add_model(MediaConsoleState {
            modal_open: false,
            playing: true,
        })
        .finish();
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let m = state.clone();
    app.compose(root, move |cx| {
        let m_btn = m.clone();
        let m_tap = m.clone();
        let m_modal = m.clone();
        ui! {
            View (grow: 1.0, width: Dimension::FULL, height: Dimension::FULL, bg_color: palette::BG_DEEP) {
                Column (left: 0, top: 0, width: Dimension::FULL, height: Dimension::FULL, padding: Padding::px(if compact { 4 } else { 10 }), gap: if compact { 4 } else { 8 }) {
                    // Main tabbed deck
                    View (grow: 1.0, width: Dimension::FULL, bg_color: palette::PANEL, border_radius: 8, clip_children: true) {
                        // Page 0: LazyList cover feed
                        LazyList (
                            id: "media_list",
                            left: 0,
                            top: 0,
                            width: Dimension::FULL,
                            height: Dimension::FULL,
                            items: 48u32,
                            item_extent: Fixed::from_int(if compact { 28 } else { 52 }),
                            clip_children: true
                        ) [
                            TabContent { tab_bar: id("media_tabs"), index: 0 },
                            ScrollOffset { x: Fixed::ZERO, y: Fixed::ZERO },
                            ScrollConfig { direction: ScrollAxis::Vertical, elastic: false, ..Default::default() },
                        ] on LazyList::CreateCell(build_media_cell::callback(compact))
                        // Page 1: Interactive EQ controls
                        Column (left: 0, top: 0, width: Dimension::FULL, height: Dimension::FULL, padding: Padding::px(if compact { 6 } else { 14 }), gap: if compact { 6 } else { 12 }) [
                            TabContent { tab_bar: id("media_tabs"), index: 1 },
                        ] {
                            Text ("AUDIO · EQ CONTROLS", font_size: if compact { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                            Slider (min: 0, max: 100, value: 64, width: Dimension::FULL, height: if compact { 16 } else { 24 })
                            Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                                Text ("SPATIAL", font_size: if compact { 9 } else { 12 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                                Switch (on: true, width: if compact { 36 } else { 48 }, height: if compact { 18 } else { 24 })
                            }
                            Button (text: ${ if m_btn.playing() { "PAUSE" } else { "PLAY" } }, width: Dimension::FULL, height: if compact { 22 } else { 34 }) on Tap { m_tap.toggle_play(); }
                        }
                        // Page 2: Signal & Bus Status
                        Column (left: 0, top: 0, width: Dimension::FULL, height: Dimension::FULL, padding: Padding::px(if compact { 6 } else { 14 }), gap: 6) [
                            TabContent { tab_bar: id("media_tabs"), index: 2 },
                        ] {
                            Text ("STREAM STATUS", font_size: if compact { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                            Text ("CODEC: PCM-48 · 0 DROPS", font_size: if compact { 8 } else { 12 }, text_color: ColorToken::Success, paragraph: ParagraphStyle::label_start())
                            Text ("BUFFER: 32 KiB RING", font_size: if compact { 8 } else { 12 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                        }
                    }
                    // Bottom 3-tab selector bar
                    TabBar (id: "media_tabs", width: Dimension::FULL, height: if compact { 22 } else { 36 }, count: 3, indicator_height: Fixed::from_int(3), font_size: if compact { 9 } else { 12 }) {
                        Text ("LIST", grow: 1.0, height: Dimension::FULL, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label())
                        Text ("EQ", grow: 1.0, height: Dimension::FULL, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label())
                        Text ("INFO", grow: 1.0, height: Dimension::FULL, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label())
                    }
                }
                // Translucent fullscreen modal scrim (toggled periodically to measure worst-case tail latency)
                if ${ m_modal.modal_open() } {
                    View (
                        left: 0,
                        top: 0,
                        width: Dimension::FULL,
                        height: Dimension::FULL,
                        bg_color: Color::rgba(8, 10, 14, 175),
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        Column (
                            width: (w * 74) / 100,
                            padding: Padding::px(if compact { 8 } else { 16 }),
                            gap: if compact { 4 } else { 10 },
                            bg_color: palette::PANEL_ELEVATED,
                            border_radius: 12,
                            border_width: 1,
                            border_color: palette::ACCENT_BLUE
                        ) {
                            Text ("OUTPUT PRESET", font_size: if compact { 10 } else { 14 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                            Text ("STUDIO FLAT · 24-BIT", font_size: if compact { 8 } else { 12 }, text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_start())
                        }
                    }
                }
            }
        }
    });

    // Deterministic input timeline: scroll list -> tap EQ tab -> tap INFO tab -> tap LIST tab.
    let tab_y = Fixed::from_int(h - if compact { 12 } else { 22 });
    app.add_resource(
        SimTimeline::new(vec![
            SimAction::drag(
                Point {
                    x: Fixed::from_int(w / 2),
                    y: Fixed::from_int((h * 65) / 100),
                },
                Point {
                    x: Fixed::from_int(w / 2),
                    y: Fixed::from_int((h * 25) / 100),
                },
                180,
                mirui::anim::ease::linear,
            ),
            SimAction::tap(Point {
                x: Fixed::from_int(w / 2),
                y: tab_y,
            }),
            SimAction::wait(160),
            SimAction::tap(Point {
                x: Fixed::from_int((w * 5) / 6),
                y: tab_y,
            }),
            SimAction::wait(120),
            SimAction::tap(Point {
                x: Fixed::from_int(w / 6),
                y: tab_y,
            }),
            SimAction::wait(120),
        ])
        .looping(true),
    );
    // @bench-snippet:end

    let drive = state.clone();
    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |_app, frame| {
            // Open modal scrim periodically (frames 20..26 in every 32-frame cycle)
            let cycle = frame % 32;
            drive.set_modal((20..26).contains(&cycle));
        },
        |timing, dirty| {
            (
                ThroughputMetric::new("fps", "FPS", timing.fps),
                vec![
                    ThroughputMetric::new("p99_us", "µs", timing.p99_us()),
                    ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px),
                ],
            )
        },
    )
}

// ===========================================================================
// Scene 4 (Extended): `scene_glass_3d_stage` — Aurora Glass & 3D Cover Stage
// ===========================================================================

#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
#[component]
struct AuroraCanvas {
    width: u16,
    height: u16,
}

#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
#[component]
struct StageCard3D {
    index: u8,
    width: i32,
    height: i32,
}

#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
#[system]
fn animate_glass_3d_stage_system(
    tick: res!(OrbitTick),
    canvases: query!(mut Canvas, AuroraCanvas),
    cards: query!(Entity, mut WidgetTransform3D, StageCard3D),
    commands: commands!(),
) {
    let f = tick.0 as i32;
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let w = i32::from(cfg.width);
        let h = i32::from(cfg.height);
        canvas.fill_rect(0, 0, w, h, palette::BG_DEEP);
        let bands = [
            (palette::ACCENT_BLUE, 0),
            (palette::ACCENT_CYAN, 110),
            (palette::ACCENT_VIOLET, 220),
        ];
        for (color, offset) in bands {
            let deg = Fixed::from_int((f * 4 + offset) % 360);
            let cx = Fixed::from_int(w / 2) + Fixed::cos_deg(deg) * Fixed::from_int(w / 3);
            let cy = Fixed::from_int(h / 3) + Fixed::sin_deg(deg) * Fixed::from_int(h / 4);
            canvas.fill_circle(cx, cy, Fixed::from_int((w.min(h) / 3).max(28)), color);
        }
    }
    for (entity, mut xf, card) in cards {
        let base_deg = match card.index {
            0 => -28,
            1 => 0,
            _ => 28,
        };
        let wobble = (Fixed::sin_deg(Fixed::from_int((f * 6 + i32::from(card.index) * 50) % 360))
            * Fixed::from_int(14))
        .to_int();
        let _ = (card.width, card.height);
        xf.0 = Transform3D::rotate_y_perspective(
            Fixed::from_int(base_deg + wobble),
            Fixed::from_int(460),
        );
        commands.insert(entity, Dirty);
    }
}

/// `scene_glass_3d_stage`: aurora backdrop + `BackgroundBlur`/`DropShadow` frosted banner +
/// `WidgetTransform3D` tilted cover gallery cards.
#[cfg(all(feature = "tier-effects", feature = "tier-projective"))]
pub fn run_glass_3d_stage(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("scene_glass_3d_stage").expect("spec");
    let surface = crate::surface::BenchSurface::wrap(
        mirui::surface::framebuf::FramebufSurface::builder(
            config.profile.width(),
            config.profile.height(),
            (|_, _| {}) as crate::surface::NoopBenchFlush,
        )
        .format(config.profile.format())
        .headless(true)
        .build(),
        true,
    );
    let collector = crate::runner::PhaseCollector::new();
    let mut app = mirui::app::App::builder(surface)
        .config(config.profile.app_config())
        .renderer(
            crate::surface::BenchRendererFactory::projective(config.accelerator)
                .with_quality(config.quality),
        )
        .manual_clock()
        .build();
    crate::theme::install_theme(&mut app);
    app.add_plugin(crate::assets::BenchFontPlugin::with_mode(config.font_mode));
    app.add_plugin(crate::runner::BenchTimingPlugin::new(collector.clone()));

    let tex = BenchTextures::load();
    let w = config.profile.width();
    let h = config.profile.height();
    let card_w = (i32::from(w) / 4).max(40);
    let card_h = (i32::from(h) * 44) / 100;

    // @bench-snippet:start scene_glass_3d_stage
    app.add_resource(OrbitTick(0));
    app.add_system(animate_glass_3d_stage_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            View (grow: 1.0, width: Dimension::FULL, height: Dimension::FULL) {
                Canvas (left: 0, top: 0, width: Dimension::FULL, height: Dimension::FULL) [
                    AuroraCanvas { width: w, height: h }
                ]
                // Frosted glass top notification card
                View (
                    id: "stage_glass_banner",
                    left: 16,
                    top: 14,
                    width: i32::from(w) - 32,
                    height: if h < 200 { 32 } else { 58 },
                    padding: Padding::hv_px(12, 8),
                    bg_color: Color::rgba(22, 25, 32, 155),
                    border_radius: 12,
                    border_width: 1,
                    border_color: Color::rgba(255, 255, 255, 45)
                ) [
                    OffscreenRender::new(),
                    BackgroundBlur::new(8),
                ] {
                    Row (grow: 1.0, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                        Text ("AURORA GLASS · 3D STAGE", font_size: if w < 200 { 9 } else { 14 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                        Text ("BLUR + 3D", font_size: if w < 200 { 8 } else { 11 }, text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_end())
                    }
                }
                View (left: 16, top: 14, width: i32::from(w) - 32, height: if h < 200 { 32 } else { 58 }) [
                    DropShadow::new(id("stage_glass_banner"))
                        .with_blur_radius(8)
                        .with_offset(0, 5)
                        .with_opacity(160)
                ]
                // 3D perspective cover row
                Row (
                    left: 0,
                    top: if h < 200 { 54 } else { 92 },
                    width: Dimension::FULL,
                    height: card_h + 24,
                    justify: JustifyContent::SpaceAround,
                    align: AlignItems::Center
                ) {
                    walk 0..3u8 with i {
                        Column (
                            width: card_w,
                            height: card_h,
                            padding: 8,
                            gap: 6,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            bg_color: palette::PANEL_ELEVATED,
                            border_radius: 10,
                            border_width: 1,
                            border_color: palette::ACCENT_BLUE
                        ) [
                            WidgetTransform3D(Transform3D::IDENTITY),
                            StageCard3D { index: i, width: card_w, height: card_h },
                        ] {
                            Image (
                                src: if i == 1 { tex.orb_rgba8888.clone() } else { tex.radar_rgb565.clone() },
                                width: (card_w - 20).max(24),
                                height: (card_w - 20).max(24)
                            )
                            walk 0..(if w >= 240 { 1usize } else { 0usize }) with _l {
                                Text (
                                    text: format!("STAGE {}", i + 1),
                                    font_size: 11,
                                    text_color: ColorToken::OnSurface,
                                    paragraph: ParagraphStyle::label()
                                )
                            }
                        }
                    }
                }
            }
        }
    });
    // @bench-snippet:end

    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        |app, frame| {
            app.add_resource(OrbitTick(frame));
        },
        |timing, dirty| {
            (
                ThroughputMetric::new("fps", "FPS", timing.fps),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

// ===========================================================================
// `ShowcaseReel` On-Screen Scorecard Summary View
// ===========================================================================

/// Declarative summary screen displaying the completed tier-scoped `mirui Score v1`,
/// stability index (`0-100`), and four pillar bars directly inside a live `mirui::App`.
#[compose]
pub fn scorecard_screen(card: ScoreCard) -> Entity {
    let sdf_stack = FontStack::new(FONT_DISPLAY_SDF);
    let compact = card.profile == BenchProfile::Compact;
    let total = card.total_score;
    let stability = card.stability;
    let tier_label = card.profile.label();
    let pillars = card.pillars;

    ui! {
        Column (grow: 1.0, padding: Padding::px(if compact { 6 } else { 18 }), gap: if compact { 4 } else { 12 }, bg_color: palette::BG_DEEP) {
            Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                Text ("MIRUI BENCHMARK", font_size: if compact { 9 } else { 14 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                Text (tier_label, font_size: if compact { 8 } else { 11 }, text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_end())
            }
            Row (
                width: Dimension::FULL,
                padding: Padding::px(if compact { 6 } else { 14 }),
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center,
                bg_color: palette::PANEL,
                border_radius: 10,
                border_width: 1,
                border_color: palette::ACCENT_BLUE
            ) {
                Column (gap: 2) {
                    Text ("MIRUI SCORE V1", font_size: if compact { 8 } else { 11 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                    Text (format!("{total}"), font_size: if compact { 24 } else { 48 }, font_stack: sdf_stack.clone(), text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_start())
                }
                Column (align: AlignItems::FlexEnd, gap: 2) {
                    Text ("STABILITY", font_size: if compact { 8 } else { 11 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_end())
                    Text (format!("{stability}/100"), font_size: if compact { 14 } else { 24 }, font_stack: sdf_stack.clone(), text_color: ColorToken::Success, paragraph: ParagraphStyle::label_end())
                }
            }
            Column (grow: 1.0, width: Dimension::FULL, gap: if compact { 3 } else { 8 }) {
                walk 0..4usize with idx {
                    Row (
                        width: Dimension::FULL,
                        padding: Padding::hv_px(if compact { 6 } else { 10 }, if compact { 3 } else { 8 }),
                        justify: JustifyContent::SpaceBetween,
                        align: AlignItems::Center,
                        bg_color: palette::PANEL,
                        border_radius: 6
                    ) {
                        Text (pillars[idx].pillar.label_en(), font_size: if compact { 8 } else { 12 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                        Text (format!("{}  (S:{})", pillars[idx].score, pillars[idx].stability), font_size: if compact { 8 } else { 12 }, text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_end())
                    }
                }
            }
        }
    }
}
