use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::t;
use mirui::ui::widgets::{Button, Image, Text};

const PANEL_CARD: StylePreset = style! {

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
    padding: 0,
};

const BTN_NEUTRAL: StylePreset<Button> = style! {
    normal_color: ColorToken::SurfaceVariant,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurface,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    padding: 0,
};

const BTN_GHOST: StylePreset<Button> = style! {
    normal_color: ColorToken::Surface,
    pressed_color: ColorToken::SurfaceVariant,
    text_color: ColorToken::OnSurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    padding: 0,
};

#[derive(Clone, Copy, PartialEq, Eq)]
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
}

#[model]
impl Telemetry {
    pub fn new() -> Self {
        Self {
            rpm: 4800,
            mode: DriveMode::Sport,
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

    pub fn reset(&mut self) {
        self.rpm = 2400;
        self.mode = DriveMode::Eco;
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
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
                id: "hud",
                style: PANEL_CARD,
                padding: @(width, height) { Padding::all((width.min(height) / 18).clamp(5.into(), 14.into())) },
                row_gap: @height { (height / 24).clamp(3.into(), 10.into()) },
                frame: Dimension::FULL,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 8, align: AlignItems::Center) {
                        Image (src: "emblem_img", frame: 22)
                        Column (visible: @id(hud).width { hud.width >= 216 }, gap: 1) {
                            Text (
                                font_size: 14,
                                text_color: ColorToken::OnSurface,
                                t!("hud.banner")
                            )
                            Text (
                                font_size: 10,
                                text_color: ColorToken::OnSurfaceVariant,
                                "mircc -> .mirx -> mirvm"
                            )
                        }
                    }
                    Row (
                        padding: (6, 2),
                        gap: 5,
                        border_radius: 10,
                        align: AlignItems::Center,
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Outline, 1)
                    ) {
                        View (
                            frame: 6,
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
                Row (
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 6, align: AlignItems::FlexEnd) {
                        Text (
                            capacity: 12,
                            font_size: @(id(hud).width, id(hud).height) {
                                if hud.width < 280 || hud.height < 180 {
                                    24_u16
                                } else if hud.width > 440 {
                                    44_u16
                                } else {
                                    34_u16
                                }
                            },
                            text_color: ColorToken::OnSurface,
                            ${ format_args!("{:04}", state.rpm()) }
                        )
                        Text (font_size: 11, text_color: ColorToken::OnSurfaceVariant, "RPM")
                    }
                    Column (
                        visible: @id(hud).width { hud.width >= 212 },
                        gap: 3,
                        align: AlignItems::FlexEnd
                    ) {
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
                Column (
                    style: GAUGE_WELL,
                    width: Dimension::FULL,
                    height: @parent.height { if parent.height < 192 { 18 } else { 26 } }
                ) {
                    Row (frame: Dimension::FULL, gap: 2, align: AlignItems::Center) {
                        walk 0..14 with idx {
                            View (
                                grow: 1,
                                height: Dimension::FULL,
                                border_radius: 3,
                                animate: (bg_color = SNAPPY),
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
                Row (
                    width: Dimension::FULL,
                    font_size: @parent.width { if parent.width < 212 { 8_u16 } else { 11_u16 } },
                    height: @parent.height { if parent.height < 192 { 23 } else { 32 } },
                    column_gap: @parent.width { if parent.width < 212 { 3 } else { 8 } },
                    padding: @parent.width { if parent.width < 280 { Padding::ZERO } else { Padding::hv(4, 0) } }
                ) {
                    Button (
                        style: BTN_PRIMARY,
                        grow: 1.4,
                        height: Dimension::FULL,
                        capacity: 16,
                        "+400 RPM"
                    ) on Tap { state.rev(400); }
                    Button (
                        style: BTN_NEUTRAL,
                        grow: 1,
                        height: Dimension::FULL,
                        capacity: 12,
                        "Mode"
                    ) on Tap { state.cycle_mode(); }
                    Button (
                        style: BTN_GHOST,
                        grow: 0.9,
                        height: Dimension::FULL,
                        capacity: 12,
                        "Reset"
                    ) on Tap { state.reset(); }
                }
                Row (
                    visible: @(parent.width, parent.height) { parent.width >= 360 && parent.height >= 220 },
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 6, align: AlignItems::Center) {
                        Image (src: "bolt_vec", frame: 14, color: ColorToken::Primary)
                        Text (
                            font: FontToken::custom("hud_mono"),
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            "hud_mono + bolt_vec"
                        )
                    }
                    Text (
                        font_size: 10,
                        text_color: ColorToken::OnSurfaceVariant,
                        t!("bundle.tag")
                    )
                }
            }
        }
    }
}

#[preview(name = "HUD · Default", size = (440, 260), theme = "dark")]
#[preview(name = "Compact · 240", size = (240, 240), theme = "dark")]
#[preview(name = "Daylight · Light", size = (440, 260), theme = "light")]
pub fn hud_preview(state: model!(Telemetry)) -> Entity {
    ui! {
        panel (state)
    }
}
