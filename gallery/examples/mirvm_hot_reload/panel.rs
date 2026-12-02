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
use mirui::ui::widgets::{Button, Image, Text};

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

    pub fn rev(&mut self, delta: i32) {
        let bonus = match self.mode {
            DriveMode::Eco => 0,
            DriveMode::Sport => 300,
            DriveMode::Boost => 600,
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

    pub fn reset(&mut self) {
        self.rpm = 2400;
        self.mode = DriveMode::Eco;
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (style: PANEL_CARD, width: Dimension::FULL, height: 224, container: true) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 8, align: AlignItems::Center) {
                    Image (src: "emblem_img", frame: (22, 22))
                    Column (gap: 1) {
                        Text (
                            font_size: 14,
                            text_color: ColorToken::OnSurface,
                            t!("hud.banner")
                        )
                        Text (
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            "ECU | CAN-FD 500K"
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
                        border_radius: 3,
                        bg_color: ${
                            match state.mode() {
                                DriveMode::Eco => ColorToken::Success,
                                DriveMode::Sport => ColorToken::Primary,
                                DriveMode::Boost => ColorToken::Error,
                            }
                        }
                    )
                    Text (
                        capacity: 12,
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        ${
                            match state.mode() {
                                DriveMode::Eco => "ECO",
                                DriveMode::Sport => "SPORT",
                                DriveMode::Boost => "BOOST",
                            }
                        }
                    )
                }
            }
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: @width { if width < Fixed::from_int(310) { 26_u16 } else { 34_u16 } },
                        text_color: ColorToken::OnSurface,
                        ${ format_args!("{:04}", state.rpm()) }
                    )
                    Text (
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        "RPM"
                    )
                }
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
            Column (style: GAUGE_WELL, width: Dimension::FULL, height: 24) {
                Row (width: Dimension::FULL, gap: 3, padding: @width { if width < Fixed::from_int(310) { Padding::px(0) } else { Padding::hv_px(2, 0) } }, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            grow: 1,
                            height: 14,
                            animate: (bg_color = SNAPPY, border_radius = SMOOTH),
                            border_radius: ${ if state.rpm() >= (idx + 1) * 600 { 3 } else { 1 } },
                            bg_color: ${
                                if state.rpm() >= (idx + 1) * 600 {
                                    if idx >= 11 { ColorToken::Error } else { ColorToken::Primary }
                                } else {
                                    ColorToken::Surface
                                }
                            }
                        )
                    }
                }
            }
            Row (width: Dimension::FULL, gap: 8) {
                Button (style: BTN_PRIMARY, grow: 1.25, height: 30, capacity: 16, "+400 RPM") on Tap { state.rev(400); }
                Button (style: BTN_NEUTRAL, grow: 1, height: 30, capacity: 12, "Mode") on Tap { state.cycle_mode(); }
                Button (style: BTN_GHOST, grow: 1, height: 30, capacity: 12, "Reset") on Tap { state.reset(); }
            }
            Row (width: Dimension::FULL, gap: 8, align: AlignItems::Center) {
                Button (style: BTN_NEUTRAL, frame: (92, 24), "Alert") on Tap { state.toggle_alert(); }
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
                        ) [OffscreenRender::new()] {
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
                Image (src: "emblem_img", frame: (18, 18))
                Text (font_size: 11, text_color: ColorToken::OnSurface, "IMG 24x24")
            }
            Row (style: ASSET_CHIP) {
                Image (src: "bolt_vec", frame: (18, 18), color: ColorToken::Primary)
                Text (font_size: 11, text_color: ColorToken::OnSurface, "VEC 24vb")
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
