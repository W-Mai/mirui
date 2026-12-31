mod assets;
pub mod control;
pub mod scope;
pub mod terrain;

use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::types::Color;
use mirui::ui::IgnoreHitTest;
use mirui::ui::widgets::{BackgroundBlur, Button, Slider, Text};

use control::{FlightDeck, FlightMode, flight_tick};
use scope::{paint_pid_scope, scope_card};
use terrain::{JetActor, TerrainActor, chase_viewport, sync_stage};

// Cascaded Flight Control System (FCS-01) — Multi-file self-contained .mirx project:
//   mirvm.toml  -> bundles assets/jet.mirx & generates `mod assets;`
//   control.rs  -> FlightDeck model & cascaded outer-guidance + inner Roll PID physics
//   terrain.rs  -> 2.5D canyon HeightField, camera, chase viewport + per-file #[preview]
//   scope.rs    -> Roll PID step-response oscilloscope + per-file #[preview]
const ACCENT: ColorToken = ColorToken::Primary;
const SAFE_COLOR: ColorToken = ColorToken::Success;
const WARN_COLOR: ColorToken = ColorToken::Error;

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

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(FlightDeck)) {
    app.add_timer(flight_tick::timer(state.clone()));
    app.add_system(sync_stage::system(state.clone()));
    app.add_system(paint_pid_scope::system(state));
}

#[compose(export)]
pub fn panel(state: model!(FlightDeck)) -> Entity {
    ui! {
        Scroll (frame: Dimension::FULL) [
            ScrollConfig {
                direction: ScrollAxis::Both,
                ..Default::default()
            },
        ] {
            Column (
                min_width: 128,
                min_height: 128,
                id: "flight_deck",
                frame: Dimension::FULL,
                padding: @(width, height) { Padding::all((width.min(height) / 32).clamp(4.into(), 10.into())) },
                row_gap: @height { (height / 44).clamp(3.into(), 7.into()) },
                bg_color: ColorToken::Surface,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) {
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
                            visible: @id(flight_deck).width { flight_deck.width >= 184 },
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
                                ${
                                    match state.mode() {
                                        FlightMode::Hover => "HOV",
                                        FlightMode::Cruise => "CRS",
                                        FlightMode::Acro => "ACR",
                                    }
                                }
                            ) on Tap { state.cycle_mode(); }
                            Button (
                                style: TOOLBAR_BTN,
                                padding: (6, 1),
                                normal_color: ColorToken::SurfaceVariant,
                                text_color: ACCENT,
                                ${ if state.compact_scope() { "3D" } else { "PID" } }
                            ) on Tap { state.toggle_compact_view(); }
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
                                    text_color: ${
                                        if state.mode() == FlightMode::Hover {
                                            ColorToken::OnPrimary
                                        } else {
                                            ColorToken::OnSurfaceVariant
                                        }
                                    },
                                    "HOV"
                                ) on Tap { state.select_mode(FlightMode::Hover); }
                                Button (
                                    style: MODE_CHIP,
                                    normal_color: ${ if state.mode() == FlightMode::Cruise { ACCENT } else { ColorToken::SurfaceVariant } },
                                    text_color: ${
                                        if state.mode() == FlightMode::Cruise {
                                            ColorToken::OnPrimary
                                        } else {
                                            ColorToken::OnSurfaceVariant
                                        }
                                    },
                                    "CRS"
                                ) on Tap { state.select_mode(FlightMode::Cruise); }
                                Button (
                                    style: MODE_CHIP,
                                    normal_color: ${
                                        if state.mode() == FlightMode::Acro {
                                            WARN_COLOR
                                        } else {
                                            ColorToken::SurfaceVariant
                                        }
                                    },
                                    text_color: ${
                                        if state.mode() == FlightMode::Acro {
                                            ColorToken::OnPrimary
                                        } else {
                                            ColorToken::OnSurfaceVariant
                                        }
                                    },
                                    "ACR"
                                ) on Tap { state.select_mode(FlightMode::Acro); }
                            }
                        }
                        Button (
                            style: TOOLBAR_BTN,
                            normal_color: ColorToken::SurfaceVariant,
                            text_color: ColorToken::OnSurface,
                            "GUST"
                        ) on Tap { state.trigger_gust(); }
                        if ${ !state.compact() } {
                            Button (
                                style: TOOLBAR_BTN,
                                normal_color: ${ if state.show_alert() { WARN_COLOR } else { ColorToken::SurfaceVariant } },
                                text_color: ${ if state.show_alert() { ColorToken::OnPrimary } else { ColorToken::OnSurface } },
                                "HUD"
                            ) on Tap { state.toggle_alert(); }
                        }
                    }
                }

                // ── Main Instrument Bay (2.5D Chase Viewport + Roll PID Scope) ───
                Stack (
                    width: Dimension::FULL,
                    grow: 1,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center
                ) {
                    View (frame: 0) [
                        TerrainActor { mounted: false },
                        IgnoreHitTest,
                    ]
                    View (frame: 0) [
                        JetActor { mounted: false },
                        IgnoreHitTest,
                    ]
                    Row (frame: Dimension::FULL, gap: 8) {
                        if ${ !state.compact() || !state.compact_scope() } {
                            Column (height: Dimension::FULL, grow: 1.55, gap: 5) {
                                chase_viewport (state)
                                // Digital Avionics Telemetry Strip
                                Row (
                                    visible: @(id(flight_deck).width, id(flight_deck).height) { flight_deck.width >= 206 && flight_deck.height >= 180 },
                                    style: SURFACE_WELL,
                                    width: Dimension::FULL,
                                    padding: (8, 4),
                                    border_radius: 6,
                                    justify: JustifyContent::SpaceBetween,
                                    align: AlignItems::Center
                                ) {
                                    Row (gap: 4, align: AlignItems::Center) {
                                        Text (
                                            font_size: 9,
                                            text_color: ColorToken::OnSurfaceVariant,
                                            "ROLL"
                                        )
                                        Text (
                                            capacity: 10,
                                            font_size: 10,
                                            text_color: ${ if state.roll().abs() > 38 { WARN_COLOR } else { ColorToken::OnSurface } },
                                            ${ format_args!("{:+.0}d", state.roll()) }
                                        )
                                    }
                                    Row (gap: 4, align: AlignItems::Center) {
                                        Text (
                                            font_size: 9,
                                            text_color: ColorToken::OnSurfaceVariant,
                                            "CMD"
                                        )
                                        Text (
                                            capacity: 10,
                                            font_size: 10,
                                            text_color: SAFE_COLOR,
                                            ${ format_args!("{:+.0}d", state.target_roll()) }
                                        )
                                    }
                                    if ${ !state.compact() } {
                                        Row (gap: 4, align: AlignItems::Center) {
                                            Text (
                                                font_size: 9,
                                                text_color: ColorToken::OnSurfaceVariant,
                                                "RATE"
                                            )
                                            Text (
                                                capacity: 10,
                                                font_size: 10,
                                                text_color: ACCENT,
                                                ${ format_args!("{:+.0}", state.roll_rate()) }
                                            )
                                        }
                                    }
                                    Row (gap: 4, align: AlignItems::Center) {
                                        Text (
                                            font_size: 9,
                                            text_color: ColorToken::OnSurfaceVariant,
                                            "X-ERR"
                                        )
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
                            scope_card (state)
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
                            Text (
                                font_size: 9,
                                text_color: WARN_COLOR,
                                "CASCADED FCS · ROLL AXIS"
                            )
                            Text (
                                capacity: 42,
                                font_size: 10,
                                text_color: Color::rgb(236, 240, 248),
                                ${
                                    format_args!(
                                        "Roll {:+.0}d (Cmd {:+.0}d) · X {:+.1}", state.roll(), state.target_roll(),
                                        state.jet_x()
                                    )
                                }
                            )
                        }
                    }
                }

                // ── Recessed PID Gain Rack ───────────────────────────────────────
                Row (
                    style: SURFACE_WELL,
                    width: Dimension::FULL,
                    padding: @(parent.width, parent.height) {
                        if parent.width < 186 || parent.height < 176 {
                            Padding::all(4)
                        } else {
                            Padding::hv(9, 6)
                        }
                    },
                    gap: 10,
                    align: AlignItems::Center
                ) {
                    Column (grow: 1, gap: 2) {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Row (font_size: 9, text_color: ColorToken::OnSurfaceVariant) {
                                Text ("P")
                                Text (
                                    visible: @id(flight_deck).width { flight_deck.width >= 186 },
                                    " · PROP"
                                )
                            }
                            Text (
                                capacity: 10,
                                font_size: 10,
                                text_color: ACCENT,
                                ${ format_args!("{:.2}", state.kp()) }
                            )
                        }
                        Slider (
                            id: "kp_slider",
                            frame: (Dimension::FULL, 16),
                            min: Fixed::from(0.4),
                            max: 7,
                            value: ${ state.kp() }
                        ) on ValueChanged { state.set_kp(event.new); }
                    }
                    if ${ !state.compact() } {
                        Column (grow: 1, gap: 2) {
                            Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                                Text (
                                    font_size: 9,
                                    text_color: ColorToken::OnSurfaceVariant,
                                    "I · INTG"
                                )
                                Text (
                                    capacity: 10,
                                    font_size: 10,
                                    text_color: ACCENT,
                                    ${ format_args!("{:.2}", state.ki()) }
                                )
                            }
                            Slider (
                                id: "ki_slider",
                                frame: (Dimension::FULL, 16),
                                min: 0,
                                max: 3,
                                value: ${ state.ki() }
                            ) on ValueChanged { state.set_ki(event.new); }
                        }
                    }
                    Column (grow: 1, gap: 2) {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                            Row (font_size: 9, text_color: ColorToken::OnSurfaceVariant) {
                                Text ("D")
                                Text (
                                    visible: @id(flight_deck).width { flight_deck.width >= 186 },
                                    " · DAMP"
                                )
                            }
                            Text (
                                capacity: 10,
                                font_size: 10,
                                text_color: ACCENT,
                                ${ format_args!("{:.2}", state.kd()) }
                            )
                        }
                        Slider (
                            id: "kd_slider",
                            frame: (Dimension::FULL, 16),
                            min: 0,
                            max: 3,
                            value: ${ state.kd() }
                        ) on ValueChanged { state.set_kd(event.new); }
                    }
                }
            } on SizeChanged { state.set_compact(event.new.width < 400); }
        }
    }
}

#[preview(name = "GCS · Wide", size = (540, 320), theme = "dark")]
#[preview(name = "Cockpit · Daylight", size = (540, 320), theme = "light")]
#[preview(name = "Handheld · Compact", size = (320, 260), theme = "dark")]
pub fn flight_preview(state: model!(FlightDeck)) -> Entity {
    ui! {
        panel (state)
    }
}
