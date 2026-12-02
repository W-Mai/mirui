pub const TELEMETRY_HUD: &str = r#"const PANEL_CARD: StylePreset = style! {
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
        Self { rpm: 4800, mode: DriveMode::Sport }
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
        Column (
            id: "hud",
            style: PANEL_CARD,
            width: Dimension::FULL,
            grow: 1,
            justify: JustifyContent::SpaceBetween
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 8, align: AlignItems::Center) {
                    Image (src: "emblem_img", frame: (22, 22))
                    Column (gap: 1) {
                        Text (font_size: 14, text_color: ColorToken::OnSurface, t!("hud.banner"))
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "mircc -> .mirx -> mirvm")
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
                        bg_color: ${ match state.mode() {
                            DriveMode::Eco => ColorToken::Success,
                            DriveMode::Sport => ColorToken::Primary,
                            DriveMode::Boost => ColorToken::Error,
                        }}
                    ) {}
                    Text (
                        capacity: 12,
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        ${ match state.mode() {
                            DriveMode::Eco => "ECO",
                            DriveMode::Sport => "SPORT",
                            DriveMode::Boost => "BOOST",
                        }}
                    )
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: @(id(hud).width) {
                            if hud.width < Fixed::from_int(280) { 24_u16 }
                            else if hud.width > Fixed::from_int(440) { 44_u16 }
                            else { 34_u16 }
                        },
                        text_color: ColorToken::OnSurface,
                        ${ format_args!("{:04}", state.rpm()) }
                    )
                    Text (font_size: 11, text_color: ColorToken::OnSurfaceVariant, "RPM")
                }
                Column (gap: 3, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 20,
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        ${ format_args!("BOOST +{}.{} BAR", (state.rpm() / 400 + 2) / 10, (state.rpm() / 400 + 2) % 10) }
                    )
                    Text (
                        capacity: 20,
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        ${ format_args!("OIL  {}.{} C", 72 + state.rpm() / 320, (state.rpm() / 32) % 10) }
                    )
                }
            }

            Column (style: GAUGE_WELL, width: Dimension::FULL, height: 26) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 3, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            grow: 1,
                            height: Dimension::FULL,
                            border_radius: 3,
                            bg_color: ${
                                if state.rpm() >= (idx + 1) * 600 {
                                    if idx >= 11 { ColorToken::Error } else { ColorToken::Primary }
                                } else {
                                    ColorToken::Surface
                                }
                            }
                        ) {}
                    }
                }
            }

            Row (width: Dimension::FULL, gap: 8) {
                Button (style: BTN_PRIMARY, grow: 1.4, height: 32, capacity: 16, "+400 RPM") on Tap {
                    state.rev(400);
                }
                Button (style: BTN_NEUTRAL, grow: 1.0, height: 32, capacity: 12, "Mode") on Tap {
                    state.cycle_mode();
                }
                Button (style: BTN_GHOST, grow: 0.9, height: 32, capacity: 12, "Reset") on Tap {
                    state.reset();
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::Center) {
                    Image (src: "bolt_vec", frame: (14, 14), color: ColorToken::Primary)
                    Text (font: FontToken::custom("hud_mono"), font_size: 10, text_color: ColorToken::OnSurfaceVariant, "hud_mono + bolt_vec")
                }
                Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, t!("bundle.tag"))
            }
        }
    }
}
"#;

pub const TRACK_HUD: &str = r#"const PANEL_CARD: StylePreset = style! {
    padding: 14,
    gap: 12,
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
        Self { rpm: 4800, mode: DriveMode::Sport }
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
        Column (
            id: "hud",
            style: PANEL_CARD,
            width: Dimension::FULL,
            grow: 1,
            justify: JustifyContent::SpaceBetween
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 8, align: AlignItems::Center) {
                    Image (src: "track_emblem", frame: (22, 22))
                    Column (gap: 1) {
                        Text (font_size: 14, text_color: ColorToken::OnSurface, t!("track.banner"))
                        Text (font_size: 10, text_color: ColorToken::Primary, "HOT-SWAPPED | STATE KEPT")
                    }
                }
                Row (
                    padding: Padding::hv(9, 3),
                    gap: 5,
                    border_radius: 10,
                    align: AlignItems::Center,
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Primary, 1)
                ) {
                    Column (frame: (6, 6), border_radius: 3, bg_color: ColorToken::Success) {}
                    Text (
                        capacity: 16,
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        ${ match state.mode() {
                            DriveMode::Eco => "CRUISE",
                            DriveMode::Sport => "ATTACK",
                            DriveMode::Boost => "OVERDRIVE",
                        }}
                    )
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: @(id(hud).width) {
                            if hud.width < Fixed::from_int(280) { 24_u16 }
                            else if hud.width > Fixed::from_int(440) { 44_u16 }
                            else { 34_u16 }
                        },
                        text_color: ColorToken::OnSurface,
                        ${ format_args!("{:04}", state.rpm()) }
                    )
                    Text (font_size: 11, text_color: ColorToken::OnSurfaceVariant, "RPM")
                }
                Column (gap: 3, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 24,
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        ${ format_args!("LOAD  {:.1}%", Fixed::from_int(state.rpm()) / Fixed::from_int(90)) }
                    )
                    Text (
                        capacity: 24,
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        ${ format_args!("HEX   0x{:04X}", state.rpm()) }
                    )
                }
            }

            Column (style: GAUGE_WELL, width: Dimension::FULL, height: 26) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 3, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            grow: 1,
                            height: Dimension::FULL,
                            border_radius: 3,
                            bg_color: ${
                                if state.rpm() >= (idx + 1) * 600 {
                                    if idx >= 10 { ColorToken::Error } else { ColorToken::Success }
                                } else {
                                    ColorToken::Surface
                                }
                            }
                        ) {}
                    }
                }
            }

            Row (width: Dimension::FULL, gap: 8) {
                Button (style: BTN_PRIMARY, grow: 1.4, height: 32, capacity: 16, "+600 REV") on Tap {
                    state.rev(600);
                }
                Button (style: BTN_NEUTRAL, grow: 1.0, height: 32, capacity: 12, "Map") on Tap {
                    state.cycle_mode();
                }
                Button (style: BTN_GHOST, grow: 0.9, height: 32, capacity: 12, "Zero") on Tap {
                    state.reset();
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::Center) {
                    Image (src: "bolt_vec", frame: (14, 14), color: ColorToken::Success)
                    Text (font: FontToken::custom("hud_mono"), font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Apex Crest + hud_mono")
                }
                Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, t!("bundle.tag"))
            }
        }
    }
}
"#;
