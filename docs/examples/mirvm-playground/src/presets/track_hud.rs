use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::t;
use mirui::ui::widgets::{Button, Image, Text};

const PANEL_CARD: StylePreset = style! {

    bg_color: ColorToken::Surface,
    border: (ColorToken::Primary, 1),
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
            DriveMode::Sport => 350,
            DriveMode::Boost => 700,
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
        self.rpm = 3000;
        self.mode = DriveMode::Sport;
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
                        Image (src: "track_emblem", frame: 22)
                        Column (visible: @id(hud).width { hud.width >= 216 }, gap: 1) {
                            Text (
                                font_size: 14,
                                text_color: ColorToken::OnSurface,
                                t!("track.banner")
                            )
                            Text (
                                font_size: 10,
                                text_color: ColorToken::Primary,
                                "Track Telemetry · v2"
                            )
                        }
                    }
                    Row (
                        padding: (6, 2),
                        gap: 5,
                        border_radius: 10,
                        align: AlignItems::Center,
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Primary, 1)
                    ) {
                        View (frame: 6, border_radius: 3, bg_color: ColorToken::Success)
                        Text (
                            capacity: 16,
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            ${
                                match state.mode() {
                                    DriveMode::Eco => "CRUISE",
                                    DriveMode::Sport => "ATTACK",
                                    DriveMode::Boost => "OVERDRIVE",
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
                            capacity: 24,
                            font_size: 11,
                            text_color: ColorToken::OnSurface,
                            ${ format_args!("LOAD  {:.1}%", Fixed::from(state.rpm()) / 90) }
                        )
                        Text (
                            capacity: 24,
                            font_size: 11,
                            text_color: ColorToken::OnSurfaceVariant,
                            ${ format_args!("HEX   0x{:04X}", state.rpm()) }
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
                                        if idx >= 10 { ColorToken::Error } else { ColorToken::Success }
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
                        "+600 REV"
                    ) on Tap { state.rev(600); }
                    Button (
                        style: BTN_NEUTRAL,
                        grow: 1,
                        height: Dimension::FULL,
                        capacity: 12,
                        "Map"
                    ) on Tap { state.cycle_mode(); }
                    Button (
                        style: BTN_GHOST,
                        grow: 0.9,
                        height: Dimension::FULL,
                        capacity: 12,
                        "Zero"
                    ) on Tap { state.reset(); }
                }
                Row (
                    visible: @(parent.width, parent.height) { parent.width >= 360 && parent.height >= 220 },
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 6, align: AlignItems::Center) {
                        Image (src: "bolt_vec", frame: 14, color: ColorToken::Success)
                        Text (
                            font: FontToken::custom("hud_mono"),
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            "Apex Crest + hud_mono"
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

#[preview(name = "Track · Dark", size = (440, 260), theme = "dark")]
#[preview(name = "Track · Compact", size = (240, 240), theme = "dark")]
#[preview(name = "Track · Light", size = (440, 260), theme = "light")]
pub fn hud_preview(state: model!(Telemetry)) -> Entity {
    ui! {
        panel (state)
    }
}
