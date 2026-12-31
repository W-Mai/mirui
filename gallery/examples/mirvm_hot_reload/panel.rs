//! Dual-mode mirui module compiled BOTH natively (AOT via `rustc + mirui-macros`)
//! and dynamically at runtime (`mircc` -> `.mirx` -> `mirvm`).
//!
//! Styled strictly with mirui `ColorToken` roles so it follows `showcase-dark`,
//! `showcase-light`, or any host theme automatically without hardcoded RGB colors.

use mirui::prelude::*;
use mirui::render::font::FontToken;
use mirui::t;
use mirui::ui::OffscreenRender;
use mirui::ui::layout::{AlignItems, JustifyContent, Padding};
use mirui::ui::widgets::{Button, TransformOrigin};

const PANEL_CARD: StylePreset = style! {
    padding: 14,
    gap: 12,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
    border_radius: 10,
};

const GAUGE_WELL: StylePreset = style! {
    padding: 4,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 7,
};

const BTN_PRIMARY: StylePreset<Button> = style! {
    normal_color: ColorToken::Primary,
    pressed_color: ColorToken::Secondary,
    text_color: ColorToken::OnPrimary,
    border_radius: 8,
    font_size: 11,
};

const BTN_NEUTRAL: StylePreset<Button> = style! {
    normal_color: ColorToken::SurfaceVariant,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurface,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

const BTN_GHOST: StylePreset<Button> = style! {
    normal_color: ColorToken::Surface,
    pressed_color: ColorToken::SurfaceVariant,
    text_color: ColorToken::OnSurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

#[allow(dead_code)]
const BUNDLE_STRIP: StylePreset = style! {
    padding: Padding::hv_px(12, 8),
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 12,
    align: AlignItems::Center,
    justify: JustifyContent::SpaceBetween,
};

#[allow(dead_code)]
const ASSET_CHIP: StylePreset = style! {
    height: 28,
    padding: Padding::hv_px(10, 0),
    gap: 8,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    align: AlignItems::Center,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveMode {
    Eco,
    Sport,
    Boost,
}

#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub mode: DriveMode,
    #[observe]
    pub alert_open: bool,
}

impl Default for Telemetry {
    fn default() -> Self {
        Self::new()
    }
}

#[model]
impl Telemetry {
    pub fn new() -> Self {
        Self {
            rpm: 4800,
            mode: DriveMode::Sport,
            alert_open: false,
        }
    }

    pub fn rev(&mut self, delta: i32, track: bool) {
        let bonus = match self.mode {
            DriveMode::Eco => 0,
            DriveMode::Sport => {
                if track {
                    350
                } else {
                    300
                }
            }
            DriveMode::Boost => {
                if track {
                    700
                } else {
                    600
                }
            }
        };
        self.rpm = (self.rpm + delta + bonus).clamp(800, 9000);
    }

    pub fn cycle_mode(&mut self) {
        self.mode = match self.mode {
            DriveMode::Eco => DriveMode::Sport,
            DriveMode::Sport => DriveMode::Boost,
            DriveMode::Boost => DriveMode::Eco,
        };
    }

    pub fn toggle_alert(&mut self) {
        self.alert_open = !self.alert_open;
    }

    pub fn reset(&mut self, track: bool) {
        self.rpm = if track { 3000 } else { 2400 };
        self.mode = if track {
            DriveMode::Sport
        } else {
            DriveMode::Eco
        };
    }
}

// The host compiles the track variant with this default enabled.
const TRACK_HUD: bool = false;

#[component]
struct IndicatorStart;

#[system(export)]
fn start_indicator(rows: query!(Entity, IndicatorStart), commands: commands!()) {
    for (entity, _) in rows {
        commands.insert(
            entity,
            IndicatorSweep(SNAPPY.motion(Fixed::from_int(6), Fixed::from_int(16))),
        );
        commands.remove::<IndicatorStart>(entity);
    }
}

#[animate(component = IndicatorSweep, export)]
fn sweep_indicator(value: motion!(), style: component!(mut Style)) {
    style.layout.width = Dimension::Px(value);
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.with_style_sheet(StyleSheet::new().class("telemetry-indicator", style!(border_radius: 3)));
    app.add_system(start_indicator::system());
    app.add_system(IndicatorSweep::system());
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        panel_view (state, TRACK_HUD)
    }
}

#[compose]
pub fn panel_view(state: model!(Telemetry), track: bool) -> Entity {
    ui! {
        Column (id: "panel_card", style: PANEL_CARD, width: Dimension::FULL, height: 224) [
            TransformOrigin::CENTER,
        ] {
            Row (
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Image (
                        src: if track { "track_emblem" } else { "emblem_img" },
                        frame: (22, 22)
                    )
                    Column (gap: 1) {
                        if ${ track } {
                            Text (
                                font_size: 14,
                                text_color: ColorToken::OnSurface,
                                t!("track.banner")
                            )
                        } else {
                            Text (
                                font_size: 14,
                                text_color: ColorToken::OnSurface,
                                t!("hud.banner")
                            )
                        }
                        Text (
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            if track { "TRACK | CAN-FD 500K" } else { "ECU | CAN-FD 500K" }
                        )
                    }
                }
                Row (
                    padding: Padding::hv(9, 3),
                    gap: 5,
                    border_radius: 10,
                    align: AlignItems::Center,
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Outline, 1)
                ) {
                    Column (
                        frame: (6, 6),
                        class: "telemetry-indicator",
                        bg_color: ${
                            match state.mode() {
                                DriveMode::Eco => ColorToken::Success,
                                DriveMode::Sport => ColorToken::Primary,
                                DriveMode::Boost => ColorToken::Error,
                            }
                        }
                    ) [
                        IndicatorStart,
                    ]
                    Text (
                        capacity: 16,
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        ${
                            match state.mode() {
                                DriveMode::Eco => if track { "CRUISE" } else { "ECO" }
                                DriveMode::Sport => if track { "ATTACK" } else { "SPORT" }
                                DriveMode::Boost => if track { "OVERDRIVE" } else { "BOOST" }
                            }
                        }
                    )
                }
            }
            Row (
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: @id(panel_card).width { if panel_card.width < Fixed::from_int(310) { 26_u16 } else { 34_u16 } },
                        text_color: ColorToken::OnSurface,
                        ${ format_args!("{:04}", state.rpm()) }
                    )
                    Text (
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        "RPM"
                    )
                }
                if ${ track } {
                    Column (gap: 3, align: AlignItems::FlexEnd) {
                        Text (
                            capacity: 24,
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${
                                format_args!(
                                    "LOAD  {}.{}%", ((state.rpm() * 10 + 45) / 90) / 10, ((state.rpm() * 10 + 45) /
                                    90) % 10
                                )
                            }
                        )
                        Text (
                            capacity: 24,
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${ format_args!("HEX   0x{:04X}", state.rpm()) }
                        )
                    }
                } else {
                    Column (gap: 3, align: AlignItems::FlexEnd) {
                        Text (
                            capacity: 20,
                            font_size: 11,
                            text_color: ColorToken::OnSurface,
                            ${
                                format_args!(
                                    "BOOST +{}.{} BAR", (state.rpm() / 400 + 2) / 10, (state.rpm() / 400 + 2) % 10
                                )
                            }
                        )
                        Text (
                            capacity: 20,
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${ format_args!("OIL  {}.{} C", 72 + state.rpm() / 320, (state.rpm() / 32) % 10) }
                        )
                    }
                }
            }
            Column (style: GAUGE_WELL, width: Dimension::FULL, height: 24) {
                Row (
                    width: Dimension::FULL,
                    gap: 3,
                    padding: @id(panel_card).width {
                        if panel_card.width < Fixed::from_int(310) {
                            Padding::px(0)
                        } else {
                            Padding::hv_px(2, 0)
                        }
                    },
                    align: AlignItems::Center
                ) {
                    walk 0..14 with idx {
                        Column (
                            grow: 1,
                            height: 14,
                            animate: (bg_color = SNAPPY, border_radius = SMOOTH),
                            border_radius: ${ if state.rpm() >= (idx + 1) * 600 { 3 } else { 1 } },
                            bg_color: ${
                                if state.rpm() >= (idx + 1) * 600 {
                                    if idx >= (if track { 10 } else { 11 }) {
                                        ColorToken::Error
                                    } else if track {
                                        ColorToken::Success
                                    } else {
                                        ColorToken::Primary
                                    }
                                } else {
                                    ColorToken::Surface
                                }
                            }
                        )
                    }
                }
            }
            Row (width: Dimension::FULL, gap: 8) {
                Button (
                    style: BTN_PRIMARY,
                    grow: 1.25,
                    height: 30,
                    capacity: 16,
                    if track { "+600 REV" } else { "+400 RPM" }
                ) on Tap { state.rev(if track { 600 } else { 400 }, track); }
                Button (
                    style: BTN_NEUTRAL,
                    grow: 1,
                    height: 30,
                    capacity: 12,
                    if track { "Map" } else { "Mode" }
                ) on Tap { state.cycle_mode(); }
                Button (
                    style: BTN_GHOST,
                    grow: 1,
                    height: 30,
                    capacity: 12,
                    if track { "Zero" } else { "Reset" }
                ) on Tap { state.reset(track); }
            }
            Row (width: Dimension::FULL, gap: 8, align: AlignItems::Center) {
                Button (style: BTN_NEUTRAL, frame: (92, 28), "Alert") on Tap { state.toggle_alert(); }
                Stack (grow: 1, height: 24) {
                    if ${ state.alert_open() } {
                        View (
                            width: Dimension::FULL,
                            height: 24,
                            padding: Padding::hv_px(8, 3),
                            bg_color: ColorToken::SurfaceVariant,
                            border_radius: 6,
                            enter: SNAPPY.slide_px(0, 10).fade(),
                            exit: INTERACTIVE.fade()
                        ) [
                            OffscreenRender::new(),
                        ] {
                            Text (font_size: 11, "Signal above threshold")
                        }
                    }
                }
            }
        }
    }
}

#[compose(export)]
pub fn bundle_strip() -> Entity {
    ui! {
        Row (style: BUNDLE_STRIP, frame: (724, 48)) {
            Row (style: ASSET_CHIP) {
                Image (
                    src: if TRACK_HUD { "track_emblem" } else { "emblem_img" },
                    frame: (18, 18)
                )
                Text (
                    font_size: 11,
                    text_color: ColorToken::OnSurface,
                    if TRACK_HUD { "IMG Track 24x24" } else { "IMG 24x24" }
                )
            }
            Row (style: ASSET_CHIP) {
                Image (src: "bolt_vec", frame: (18, 18), color: ColorToken::Primary)
                Text (
                    font_size: 11,
                    text_color: ColorToken::OnSurface,
                    if TRACK_HUD { "VEC Apex Crest" } else { "VEC 24vb" }
                )
            }
            Row (style: ASSET_CHIP) {
                Text (
                    font: FontToken::custom("hud_mono"),
                    font_size: 10,
                    text_color: ColorToken::OnSurface,
                    "FONT hud_mono"
                )
            }
            Row (style: ASSET_CHIP) {
                Text (
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant,
                    t!("bundle.tag")
                )
            }
        }
    }
}
