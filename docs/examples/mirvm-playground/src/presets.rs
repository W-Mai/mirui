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
            container: true,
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
                            animate: (bg_color = SNAPPY),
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

            Row (width: Dimension::FULL, gap: 8, padding: @width { if width < Fixed::from_int(280) { Padding::px(0) } else { Padding::hv_px(4, 0) } }) {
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
            container: true,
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
                            animate: (bg_color = SNAPPY),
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

            Row (width: Dimension::FULL, gap: 8, padding: @width { if width < Fixed::from_int(280) { Padding::px(0) } else { Padding::hv_px(4, 0) } }) {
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

pub const MOTION_LAB: &str = r#"#[model(export)]
pub struct MotionLab {
    #[observe]
    pub alert_open: bool,
    #[observe]
    pub level: i32,
}

#[model]
impl MotionLab {
    pub fn new() -> Self {
        Self { alert_open: false, level: 24 }
    }

    pub fn toggle_alert(&mut self) {
        self.alert_open = !self.alert_open;
        self.level = if self.alert_open { 86 } else { 24 };
    }
}

#[compose(export)]
pub fn panel(state: model!(MotionLab)) -> Entity {
    let smooth = animated!(SMOOTH, state.level());
    ui! {
        Column (
            container: true,
            width: Dimension::FULL,
            padding: 16,
            gap: 12,
            border_radius: 12,
            bg_color: ColorToken::Surface
        ) {
            Row (
                gap: 10,
                align: AlignItems::Center,
                direction: @width {
                    if width < Fixed::from_int(300) { FlexDirection::Column } else { FlexDirection::Row }
                }
            ) {
                Image (id: "pulse", src: "pulse_frames", frame: (32, 32))
                Text (font_size: 18, t!("motion.title"))
            }
            Row (gap: 12, align: AlignItems::Center) {
                View (
                    id: "motion_tile",
                    frame: (36, 36),
                    bg_color: ${ if state.alert_open() { ColorToken::Error } else { ColorToken::Primary } },
                    border_radius: ${ if state.alert_open() { 16 } else { 6 } },
                    scale: ${ if state.alert_open() { 1.12 } else { 1.0 } },
                    animate: (bg_color = SNAPPY, border_radius = SMOOTH, scale = BOUNCY)
                )
                Text ("{:02}%", id: "motion_readout", font_size: 26, capacity: 8, smooth.get())
                Button (height: 32, t!("motion.toggle")) on Tap { state.toggle_alert(); }
            }
            Stack (width: Dimension::FULL, height: 46) {
                if ${ state.alert_open() } {
                    View (
                        id: "motion_alert",
                        width: Dimension::FULL,
                        height: 42,
                        padding: Padding::hv_px(12, 8),
                        border_radius: 8,
                        bg_color: ColorToken::SurfaceVariant,
                        enter: SNAPPY.slide_px(0, 12).scale(Fixed::from_f32(0.94)).fade(),
                        exit: INTERACTIVE.scale(Fixed::from_f32(0.92)).fade()
                    ) [OffscreenRender::new()] {
                        Text (t!("motion.alert"))
                    }
                }
            }
        }
    }
}
"#;

pub const ECS_LAB: &str = r#"
// The panel is the preview entry point. Setup supplies the card's class rule.
#[component]
struct Beacon {
    elapsed: i32,
    pulses: i32,
}

#[component]
struct Beat {
    count: i32,
}

#[model]
pub struct Pace {
    #[observe]
    pub beats: i32,
}

#[model]
impl Pace {
    pub fn new() -> Self {
        Self { beats: 0 }
    }

    pub fn beat(&mut self) {
        self.beats = self.beats + 1;
    }
}

#[event]
fn trigger_pulse(delay: i32, rows: query!(Entity, mut Beacon)) {
    for (_, beacon) in rows {
        beacon.elapsed = delay;
    }
}

#[system(export)]
fn charge(
    rows: query!(Entity, mut Beacon),
    dt: res!(DeltaTimeMs),
    commands: commands!(),
) {
    for (entity, beacon) in rows {
        beacon.elapsed = beacon.elapsed + dt.0 as i32;
        if beacon.elapsed >= 1600 {
            beacon.elapsed = 0;
            beacon.pulses = beacon.pulses + 1;
            commands.insert(entity, Pulse(SNAPPY.motion(Fixed::from_int(32), Fixed::from_int(192))));
        }
    }
}

#[animate(component = Pulse, export)]
fn stretch(value: motion!(), style: component!(mut Style)) {
    style.layout.width = Dimension::Px(value);
}

#[timer(every = 250, export)]
fn heartbeat(pace: model!(Pace)) {
    pace.beat();
}

#[system(export)]
fn show_beat(pace: model!(Pace), rows: query!(mut Beat, mut Style)) {
    for (beat, style) in rows {
        if beat.count != pace.beats() {
            beat.count = pace.beats();
            style.layout.width = Dimension::Px(Fixed::from_int(8 + (beat.count % 4) * 8));
        }
    }
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>, pace: model!(Pace)) {
    app.with_style_sheet(
        StyleSheet::new().class(
            "beacon-shell",
            style!(
                bg_color: ColorToken::Surface,
                border: (ColorToken::Outline, 1),
                border_radius: 14
            )
        )
    );
    app.add_system(charge::system());
    app.add_system(Pulse::system());
    app.add_system(show_beat::system(pace.clone()));
    app.add_timer(heartbeat::timer(pace));
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Column (
            id: "beacon-card",
            class: "beacon-shell",
            width: Dimension::FULL,
            padding: 14,
            gap: 12
        ) {
            Row (
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                width: Dimension::FULL
            ) {
                Text (font_size: 17, text_color: ColorToken::OnSurface, t!("ecs.title"))
                Row (gap: 6, align: AlignItems::Center) [
                    IgnoreHitTest,
                ] {
                    Stack (frame: (32, 6)) {
                        View (
                            id: "beat",
                            frame: (8, 6),
                            border_radius: 3,
                            bg_color: ColorToken::Success
                        ) [
                            Beat { count: 0 },
                        ]
                    }
                    Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, t!("ecs.beat"))
                }
            }
            Stack (
                width: Dimension::FULL,
                height: 78,
                border_radius: 10,
                bg_color: ColorToken::SurfaceVariant,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                View () [
                    DropShadow::new(id("beacon")).with_offset(0, 4).with_blur_radius(4).with_opacity(110),
                    IgnoreHitTest,
                ]
                View (
                    id: "beacon",
                    frame: (32, 32),
                    border_radius: 9,
                    bg_color: ColorToken::Primary
                ) [
                    Beacon { elapsed: 1600, pulses: 0 },
                    TransformOrigin::CENTRE,
                    WidgetTransform3D(
                        Transform3D::rotate_y_perspective(Fixed::from_int(12), Fixed::from_int(160)),
                    ),
                    HitTarget,
                ] on Tap(trigger_pulse::callback(1600))
            }
            Text (
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                t!("ecs.caption")
            )
            Button (height: 32, width: Dimension::FULL, t!("ecs.pulse")) on Tap(trigger_pulse::callback(1600))
        }
    }
}
"#;

pub const NEARBY: &str = r#"const HANDHELD_SHELL: StylePreset = style! {
    padding: 12,
    gap: 8,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
    border_radius: 12,
};

const SCREEN_BEZEL: StylePreset = style! {
    padding: 6,
    gap: 6,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
};

const TAB_LABEL: StylePreset<Text> = style! {
    font_size: 11,
    text_color: ColorToken::OnSurface,
    grow: 1,
    height: Dimension::FULL,
    paragraph: ParagraphStyle::label(),
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PaletteKind {
    Forest,
    Sunset,
    Night,
}

#[model]
pub struct Launcher {
    #[observe]
    pub selected: i32,
    #[observe]
    pub palette: PaletteKind,
    #[observe]
    pub sound: bool,
    #[observe]
    pub volume: Fixed,
}

#[model]
impl Launcher {
    pub fn new() -> Self {
        Self {
            selected: 0,
            palette: PaletteKind::Forest,
            sound: true,
            volume: Fixed::from_int(72),
        }
    }

    pub fn move_cursor(&mut self, delta: i32) {
        self.selected = (self.selected + delta + 4) % 4;
    }

    pub fn cycle_palette(&mut self) {
        self.palette = match self.palette {
            PaletteKind::Forest => PaletteKind::Sunset,
            PaletteKind::Sunset => PaletteKind::Night,
            PaletteKind::Night => PaletteKind::Forest,
        };
    }

    pub fn set_sound(&mut self, on: bool) {
        self.sound = on;
    }

    pub fn set_volume(&mut self, v: Fixed) {
        self.volume = v.clamp(Fixed::ZERO, Fixed::from_int(100));
    }
}

#[model]
pub struct Room {
    #[observe]
    pub tick: i32,
    #[observe]
    pub scanning: bool,
    #[observe]
    pub peers: i32,
}

#[model]
impl Room {
    pub fn new() -> Self {
        Self {
            tick: 0,
            scanning: true,
            peers: 3,
        }
    }

    pub fn advance(&mut self) {
        self.tick = (self.tick + 1) % 360;
        if self.scanning && self.tick % 45 == 0 {
            self.peers = 2 + (self.tick / 45) % 4;
        }
    }

    pub fn toggle_scan(&mut self) {
        self.scanning = !self.scanning;
    }
}

#[model(export)]
pub struct NearbyState {
    #[observe]
    pub tab: u8,
    pub launcher: model!(owned Launcher),
    pub room: model!(owned Room),
}

#[model]
impl NearbyState {
    pub fn new() -> Self {
        Self {
            tab: 0,
            launcher: Launcher::new().into(),
            room: Room::new().into(),
        }
    }

    pub fn set_tab(&mut self, next: u8) {
        self.tab = next;
    }

    pub fn step_scene(&mut self) {
        self.room.advance();
    }

    pub fn next_game(&mut self) {
        self.launcher.move_cursor(1);
    }

    pub fn prev_game(&mut self) {
        self.launcher.move_cursor(-1);
    }

    pub fn next_palette(&mut self) {
        self.launcher.cycle_palette();
    }
}

#[component]
struct SceneTag;

#[timer(every = 80, export)]
fn heartbeat(state: model!(NearbyState)) {
    state.step_scene();
}

#[system(order = Animation, export)]
fn theme_nearby(state: model!(NearbyState), theme: res!(Theme), commands: commands!()) {
    let want = match state.launcher().palette() {
        PaletteKind::Forest => "forest",
        PaletteKind::Sunset => "sunset",
        PaletteKind::Night => "night",
    };
    if theme.id().as_str() != want {
        match state.launcher().palette() {
            PaletteKind::Forest => commands.set_theme(
                Theme::dark()
                    .with(ColorToken::Surface, Color::rgb(20, 32, 26))
                    .with(ColorToken::SurfaceVariant, Color::rgb(31, 49, 40))
                    .with(ColorToken::Primary, Color::rgb(112, 214, 140))
                    .with(ColorToken::Secondary, Color::rgb(235, 198, 102))
                    .with(ColorToken::OnSurface, Color::rgb(228, 242, 232))
                    .with(ColorToken::OnSurfaceVariant, Color::rgb(142, 174, 152))
                    .with(ColorToken::Outline, Color::rgb(64, 98, 78))
                    .with(ColorToken::Error, Color::rgb(234, 108, 96))
                    .with_info(ThemeInfo::new("forest", "Forest", "Nearby forest palette")),
            ),
            PaletteKind::Sunset => commands.set_theme(
                Theme::dark()
                    .with(ColorToken::Surface, Color::rgb(36, 22, 28))
                    .with(ColorToken::SurfaceVariant, Color::rgb(54, 34, 42))
                    .with(ColorToken::Primary, Color::rgb(246, 148, 96))
                    .with(ColorToken::Secondary, Color::rgb(242, 206, 114))
                    .with(ColorToken::OnSurface, Color::rgb(250, 236, 226))
                    .with(ColorToken::OnSurfaceVariant, Color::rgb(188, 148, 142))
                    .with(ColorToken::Outline, Color::rgb(104, 68, 76))
                    .with(ColorToken::Error, Color::rgb(238, 92, 104))
                    .with_info(ThemeInfo::new("sunset", "Sunset", "Nearby sunset palette")),
            ),
            PaletteKind::Night => commands.set_theme(
                Theme::dark()
                    .with(ColorToken::Surface, Color::rgb(16, 20, 34))
                    .with(ColorToken::SurfaceVariant, Color::rgb(28, 34, 56))
                    .with(ColorToken::Primary, Color::rgb(106, 168, 255))
                    .with(ColorToken::Secondary, Color::rgb(140, 226, 212))
                    .with(ColorToken::OnSurface, Color::rgb(226, 234, 248))
                    .with(ColorToken::OnSurfaceVariant, Color::rgb(138, 152, 184))
                    .with(ColorToken::Outline, Color::rgb(62, 74, 112))
                    .with(ColorToken::Error, Color::rgb(242, 112, 126))
                    .with_info(ThemeInfo::new("night", "Night", "Nearby night palette")),
            ),
        }
    }
}

#[system(order = Animation, export)]
fn paint_nearby(
    state: model!(NearbyState),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with SceneTag;),
) {
    let t = state.room().tick();
    let sel = state.launcher().selected();
    let scanning = state.room().scanning();
    let primary = theme.resolve(ColorToken::Primary);
    let secondary = theme.resolve(ColorToken::Secondary);
    let surface = theme.resolve(ColorToken::Surface);
    let outline = theme.resolve(ColorToken::Outline);
    let fg = theme.resolve(ColorToken::OnSurface);

    for (canvas, rect) in rows {
        let w = rect.0.w.to_int().max(160);
        let h = rect.0.h.to_int().max(96);
        canvas.clear();

        // Pixel sky + ground horizon
        canvas.fill_rect(0, 0, w, h, surface);
        canvas.fill_rect(0, h - 24, w, 24, outline);

        // Twinkling pixel stars
        let mut sx = 18;
        while sx < w - 12 {
            let sy = 10 + ((sx * 7 + t) % 28);
            let sz = if (sx + t / 4) % 2 == 0 { 3 } else { 2 };
            canvas.fill_rect(sx, sy, sz, sz, secondary);
            sx = sx + 34;
        }

        // Radar signal pulse rings bounded inside the handheld bezel
        let cx = w / 2;
        let cy = h - 40;
        if scanning {
            let r1 = 8 + (t * 2) % 30;
            let r2 = 8 + (t * 2 + 15) % 30;
            canvas.stroke_circle(cx, cy, r1, 2, primary);
            canvas.stroke_circle(cx, cy, r2, 1, secondary);
        }

        // Pixel hills
        canvas.fill_rounded_rect(12, h - 36, 68, 22, 6, outline);
        canvas.fill_rounded_rect(w - 86, h - 42, 74, 28, 8, outline);

        // Walking pixel explorer sprite (bobbing feet)
        let wx = 24 + ((t * 3) % (w - 48).max(1));
        let bob = if (t / 3) % 2 == 0 { 0 } else { 2 };
        canvas.fill_rect(wx, h - 38 - bob, 10, 10, primary);
        canvas.fill_rect(wx + 2, h - 36 - bob, 2, 2, surface);
        canvas.fill_rect(wx + 6, h - 36 - bob, 2, 2, surface);
        canvas.fill_rect(wx + 1, h - 28, 3, 4 + bob, fg);
        canvas.fill_rect(wx + 6, h - 28, 3, 6 - bob, fg);

        // Selected cartridge pixel badge on right
        let bx = w - 42;
        let by = 12;
        canvas.fill_rounded_rect(bx, by, 30, 26, 4, outline);
        let accent = if sel % 2 == 0 { primary } else { secondary };
        canvas.fill_rect(bx + 5, by + 5, 20, 10, accent);
        canvas.fill_rect(bx + 8 + sel * 3, by + 18, 6, 4, fg);
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(NearbyState)) {
    app.add_timer(heartbeat::timer(state.clone()));
    app.add_system(theme_nearby::system(state.clone()));
    app.add_system(paint_nearby::system(state));
}

#[compose(export)]
pub fn panel(state: model!(NearbyState)) -> Entity {
    ui! {
        Column (
            id: "nearby_root",
            style: HANDHELD_SHELL,
            width: Dimension::FULL,
            grow: 1
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::Center) {
                    Icon (path: ICON_STAR, color: ColorToken::Primary, width: 14, height: 14)
                    Text (
                        font: FontToken::custom("nearby_pixel"),
                        font_size: 13,
                        text_color: ColorToken::OnSurface,
                        "NEARBY"
                    )
                }
                Button (
                    height: 24,
                    padding: Padding::hv(8, 2),
                    border_radius: 6,
                    font_size: 10,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Primary,
                    text_color: ColorToken::OnSurface,
                    capacity: 12,
                    ${ match state.launcher().palette() {
                        PaletteKind::Forest => "Forest [T]",
                        PaletteKind::Sunset => "Sunset [T]",
                        PaletteKind::Night => "Night [T]",
                    }}
                ) on Tap {
                    state.next_palette();
                }
            }

            Column (style: SCREEN_BEZEL, width: Dimension::FULL, grow: 1) {
                Canvas (width: Dimension::FULL, height: 104) [SceneTag]

                TabBar (
                    id: "nearby_tabs",
                    width: Dimension::FULL,
                    height: 26,
                    count: 3,
                    selected: ${ state.tab() },
                    indicator_color: ColorToken::Primary,
                    indicator_height: Fixed::from_int(2)
                ) {
                    Text ("Shelf", style: TAB_LABEL)
                    Text ("Radar", style: TAB_LABEL)
                    Text ("System", style: TAB_LABEL)
                } on SelectionChanged {
                    state.set_tab(event.new);
                }

                Stack (width: Dimension::FULL, grow: 1) {
                    Column (gap: 6, padding: 6) [TabContent { tab_bar: id("nearby_tabs"), index: 0 }] {
                        Text (
                            capacity: 32,
                            font_size: 12,
                            text_color: ColorToken::Primary,
                            ${ match state.launcher().selected() {
                                0 => "01 · PIXEL FLIGHT",
                                1 => "02 · MOSS STUDY",
                                2 => "03 · ECHO WALKER",
                                _ => "04 · TIDAL ATLAS",
                            }}
                        )
                        Row (width: Dimension::FULL, gap: 6) {
                            Button (grow: 1, height: 26, border_radius: 6, font_size: 10, "< Prev") on Tap {
                                state.prev_game();
                            }
                            Button (grow: 1, height: 26, border_radius: 6, font_size: 10, "Next >") on Tap {
                                state.next_game();
                            }
                        }
                    }

                    Column (gap: 6, padding: 6) [TabContent { tab_bar: id("nearby_tabs"), index: 1 }] {
                        Text (
                            capacity: 32,
                            font_size: 12,
                            text_color: ColorToken::OnSurface,
                            ${ format_args!("Peers nearby: {} ({})", state.room().peers(), if state.room().scanning() { "SCAN" } else { "IDLE" }) }
                        )
                        Button (
                            width: Dimension::FULL,
                            height: 26,
                            border_radius: 6,
                            font_size: 10,
                            ${ if state.room().scanning() { "Pause Radar [Space]" } else { "Resume Radar [Space]" } }
                        ) on Tap {
                            state.room().toggle_scan();
                        }
                    }

                    Column (gap: 6, padding: 6) [TabContent { tab_bar: id("nearby_tabs"), index: 2 }] {
                        Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                            Text (font_size: 11, text_color: ColorToken::OnSurface, "Sound FX")
                            Switch (on: ${ state.launcher().sound() }) on Toggled {
                                state.launcher().set_sound(event.now);
                            }
                        }
                        Row (width: Dimension::FULL, gap: 8, align: AlignItems::Center) {
                            Text (
                                capacity: 12,
                                font_size: 10,
                                text_color: ColorToken::OnSurfaceVariant,
                                ${ format_args!("Vol {:02}", state.launcher().volume().to_int()) }
                            )
                            Slider (
                                grow: 1,
                                height: 18,
                                min: Fixed::ZERO,
                                max: Fixed::from_int(100),
                                value: ${ state.launcher().volume() }
                            ) on ValueChanged {
                                state.launcher().set_volume(event.new);
                            }
                        }
                    }
                }
            }
        } on Key {
            if event.pressed {
                match event.physical {
                    Some(PhysicalKey::ArrowRight | PhysicalKey::KeyD) => state.next_game(),
                    Some(PhysicalKey::ArrowLeft | PhysicalKey::KeyA) => state.prev_game(),
                    Some(PhysicalKey::KeyT) => state.next_palette(),
                    Some(PhysicalKey::Space | PhysicalKey::Enter) => {
                        state.room().toggle_scan();
                    }
                    _ => {}
                }
            }
        }
    }
}
"#;

pub const ORBIT_CONSOLE: &str = r#"#[model(export)]
pub struct OrbitState {
    #[observe]
    pub angle: i32,
    #[observe]
    pub speed: Fixed,
    #[observe]
    pub paused: bool,
}

#[model]
impl OrbitState {
    pub fn new() -> Self {
        Self {
            angle: 24,
            speed: Fixed::from_int(3),
            paused: false,
        }
    }

    pub fn tick(&mut self) {
        if !self.paused {
            self.angle = (self.angle + self.speed.to_int().max(1)) % 360;
        }
    }

    pub fn set_speed(&mut self, v: Fixed) {
        self.speed = v.clamp(Fixed::ONE, Fixed::from_int(12));
    }

    pub fn set_paused(&mut self, p: bool) {
        self.paused = p;
    }
}

#[component]
struct OrbitScope;

#[timer(every = 33, export)]
fn orbit_tick(state: model!(OrbitState)) {
    state.tick();
}

#[system(order = Animation, export)]
fn paint_orbit(
    state: model!(OrbitState),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with OrbitScope;),
) {
    let a = Fixed::from_int(state.angle());
    let b = Fixed::from_int((state.angle() * 2 + 120) % 360);
    let primary = theme.resolve(ColorToken::Primary);
    let secondary = theme.resolve(ColorToken::Secondary);
    let outline = theme.resolve(ColorToken::Outline);
    let surface = theme.resolve(ColorToken::SurfaceVariant);

    for (canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let cx = w / Fixed::from_int(2);
        let cy = h / Fixed::from_int(2);
        let r1 = Fixed::from_int(38);
        let r2 = Fixed::from_int(62);
        let x1 = cx + Fixed::cos_deg(a) * r1;
        let y1 = cy + Fixed::sin_deg(a) * r1;
        let x2 = cx + Fixed::cos_deg(b) * r2;
        let y2 = cy + Fixed::sin_deg(b) * r2;

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);
        canvas.stroke_circle(cx, cy, r1, 1, outline);
        canvas.stroke_circle(cx, cy, r2, 1, outline);
        canvas.arc(cx, cy, r2, a, a + Fixed::from_int(75), 3, primary);
        canvas.line(cx, cy, x1, y1, 1, outline);
        canvas.line(x1, y1, x2, y2, 2, secondary);
        canvas.fill_circle(cx, cy, 8, primary);
        canvas.fill_circle(x1, y1, 5, secondary);
        canvas.fill_circle(x2, y2, 4, ColorToken::OnSurface);
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(OrbitState)) {
    app.add_timer(orbit_tick::timer(state.clone()));
    app.add_system(paint_orbit::system(state));
}

#[compose(export)]
pub fn panel(state: model!(OrbitState)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            grow: 1,
            padding: 14,
            gap: 10,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Text (font_size: 13, text_color: ColorToken::OnSurface, "ORBIT CONSOLE")
                Text (
                    capacity: 16,
                    font_size: 11,
                    text_color: ColorToken::Primary,
                    ${ format_args!("PHASE {:03} deg", state.angle()) }
                )
            }
            Canvas (width: Dimension::FULL, grow: 1, min_height: 140) [OrbitScope]
            Row (width: Dimension::FULL, gap: 10, align: AlignItems::Center) {
                Text (font_size: 11, text_color: ColorToken::OnSurfaceVariant, "Speed")
                Slider (
                    grow: 1,
                    height: 20,
                    min: Fixed::ONE,
                    max: Fixed::from_int(12),
                    value: ${ state.speed() }
                ) on ValueChanged {
                    state.set_speed(event.new);
                }
                Switch (on: ${ !state.paused() }) on Toggled {
                    state.set_paused(!event.now);
                }
            }
        }
    }
}
"#;

pub const TABBAR_WIDGETS: &str = r#"const TAB_ITEM: StylePreset<Text> = style! {
    font_size: 12,
    text_color: ColorToken::OnSurface,
    grow: 1,
    height: Dimension::FULL,
    paragraph: ParagraphStyle::label(),
};

#[model(export)]
pub struct WidgetLab {
    #[observe]
    pub tab: u8,
    #[observe]
    pub level: Fixed,
    #[observe]
    pub enabled: bool,
    #[observe]
    pub starred: bool,
}

#[model]
impl WidgetLab {
    pub fn new() -> Self {
        Self {
            tab: 0,
            level: Fixed::from_int(64),
            enabled: true,
            starred: true,
        }
    }

    pub fn select_tab(&mut self, t: u8) {
        self.tab = t;
    }

    pub fn set_level(&mut self, v: Fixed) {
        self.level = v.clamp(Fixed::ZERO, Fixed::from_int(100));
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
    }

    pub fn set_starred(&mut self, on: bool) {
        self.starred = on;
    }
}

#[compose(export)]
pub fn panel(state: model!(WidgetLab)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            grow: 1,
            padding: 14,
            gap: 10,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::Center) {
                    Icon (path: ICON_HOME, color: ColorToken::Primary, width: 16, height: 16)
                    Text (font_size: 13, text_color: ColorToken::OnSurface, "WIDGETS & TABBAR")
                }
                if ${ state.starred() } {
                    Icon (path: ICON_STAR, color: ColorToken::Primary, width: 16, height: 16)
                } else {
                    Icon (path: ICON_HEART, color: ColorToken::Error, width: 16, height: 16)
                }
            }
            TabBar (
                id: "lab_tabs",
                width: Dimension::FULL,
                height: 32,
                count: 3,
                selected: ${ state.tab() },
                indicator_color: ColorToken::Primary,
                indicator_height: Fixed::from_int(3)
            ) {
                Text ("Controls", style: TAB_ITEM)
                Text ("Icons", style: TAB_ITEM)
                Text ("Status", style: TAB_ITEM)
            } on SelectionChanged {
                state.select_tab(event.new);
            }
            Stack (
                width: Dimension::FULL,
                grow: 1,
                border_radius: 8,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Column (padding: 12, gap: 10) [TabContent { tab_bar: id("lab_tabs"), index: 0 }] {
                    Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 12, text_color: ColorToken::OnSurface, "Power Output")
                        Switch (on: ${ state.enabled() }) on Toggled {
                            state.set_enabled(event.now);
                        }
                    }
                    Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                        Text (font_size: 12, text_color: ColorToken::OnSurface, "Favorite Star")
                        Checkbox (checked: ${ state.starred() }) on Toggled {
                            state.set_starred(event.now);
                        }
                    }
                    Slider (
                        width: Dimension::FULL,
                        height: 22,
                        min: Fixed::ZERO,
                        max: Fixed::from_int(100),
                        value: ${ state.level() }
                    ) on ValueChanged {
                        state.set_level(event.new);
                    }
                    ProgressBar (
                        width: Dimension::FULL,
                        height: 8,
                        value: ${ state.level() / Fixed::from_int(100) }
                    )
                }
                Row (
                    padding: 14,
                    gap: 14,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center
                ) [TabContent { tab_bar: id("lab_tabs"), index: 1 }] {
                    Icon (path: ICON_HOME, color: ColorToken::Primary, width: 24, height: 24)
                    Icon (path: ICON_STAR, color: ColorToken::Secondary, width: 24, height: 24)
                    Icon (path: ICON_HEART, color: ColorToken::Error, width: 24, height: 24)
                    Icon (path: ICON_PLAY, color: ColorToken::Success, width: 24, height: 24)
                    Icon (path: ICON_CHECK, color: ColorToken::OnSurface, width: 24, height: 24)
                }
                Column (padding: 12, gap: 6) [TabContent { tab_bar: id("lab_tabs"), index: 2 }] {
                    Text (
                        capacity: 32,
                        font_size: 13,
                        text_color: ColorToken::Primary,
                        ${ format_args!("Level: {}%", state.level().to_int()) }
                    )
                    Text (
                        capacity: 32,
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        ${ format_args!("Output: {} · Star: {}", state.enabled(), state.starred()) }
                    )
                }
            }
        }
    }
}
"#;

pub const GLASS_THEME: &str = r#"#[model(export)]
pub struct GlassState {
    #[observe]
    pub dark: bool,
    #[observe]
    pub tilt: Fixed,
    #[observe]
    pub blur: Fixed,
}

#[model]
impl GlassState {
    pub fn new() -> Self {
        Self {
            dark: true,
            tilt: Fixed::from_int(14),
            blur: Fixed::from_int(6),
        }
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub fn set_tilt(&mut self, v: Fixed) {
        self.tilt = v.clamp(Fixed::from_int(-32), Fixed::from_int(32));
    }

    pub fn set_blur(&mut self, v: Fixed) {
        self.blur = v.clamp(Fixed::ZERO, Fixed::from_int(16));
    }
}

#[event]
fn toggle_theme(state: model!(GlassState), theme: res!(Theme), commands: commands!()) {
    if theme.id().as_str() == "dark" {
        commands.set_theme("light");
        state.set_dark(false);
    } else {
        commands.set_theme("dark");
        state.set_dark(true);
    }
}

#[component]
struct TiltCard;

#[component]
struct FrostedPill;

#[system(order = Animation, export)]
fn sync_glass(
    state: model!(GlassState),
    theme: res!(Theme),
    cards: query!(mut WidgetTransform3D; with TiltCard;),
    pills: query!(mut BackgroundBlur; with FrostedPill;),
) {
    let is_dark = theme.id().as_str() == "dark";
    if state.dark() != is_dark {
        state.set_dark(is_dark);
    }
    let angle = state.tilt();
    let radius = state.blur();
    for xform in cards {
        xform.0 = Transform3D::rotate_y_perspective(angle, Fixed::from_int(220));
    }
    for blur in pills {
        blur.radius = radius;
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(GlassState)) {
    app.add_system(sync_glass::system(state));
}

#[compose(export)]
pub fn panel(state: model!(GlassState)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            grow: 1,
            padding: 14,
            gap: 10,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Text (font_size: 13, text_color: ColorToken::OnSurface, "GLASS & 3D THEME")
                Button (
                    height: 26,
                    padding: Padding::hv(10, 2),
                    border_radius: 6,
                    font_size: 10,
                    ${ if state.dark() { "Switch Light" } else { "Switch Dark" } }
                ) on Tap(toggle_theme::callback(state))
            }
            Stack (
                width: Dimension::FULL,
                grow: 1,
                min_height: 118,
                border_radius: 10,
                bg_color: ColorToken::SurfaceVariant,
                align: AlignItems::Center,
                justify: JustifyContent::Center
            ) {
                View () [
                    DropShadow::new(id("glass_card")).with_offset(0, 8).with_blur_radius(8).with_opacity(110),
                    IgnoreHitTest,
                ]
                Column (
                    id: "glass_card",
                    frame: (184, 78),
                    padding: 12,
                    gap: 4,
                    border_radius: 10,
                    bg_color: ColorToken::Primary,
                    justify: JustifyContent::FlexStart
                ) [
                    TiltCard,
                    TransformOrigin::CENTRE,
                    WidgetTransform3D(Transform3D::IDENTITY),
                ] {
                    Text (font_size: 13, text_color: ColorToken::OnPrimary, "MIRUI 3D CARD")
                    Text (
                        capacity: 32,
                        font_size: 10,
                        text_color: ColorToken::OnPrimary,
                        ${ format_args!("Tilt {} deg · Blur {}px", state.tilt().to_int(), state.blur().to_int()) }
                    )
                }
                Column (
                    width: Dimension::FULL,
                    height: Dimension::FULL,
                    padding: 8,
                    align: AlignItems::Center,
                    justify: JustifyContent::FlexEnd
                ) [IgnoreHitTest] {
                    Row (
                        padding: Padding::hv(10, 4),
                        border_radius: 8,
                        border: (ColorToken::Outline, 1)
                    ) [
                        FrostedPill,
                        BackgroundBlur::new(Fixed::from_int(6)),
                        IgnoreHitTest,
                    ] {
                        Text (font_size: 10, text_color: ColorToken::OnSurface, "FROSTED GLASS")
                    }
                }
            }
            Row (width: Dimension::FULL, gap: 8, align: AlignItems::Center) {
                Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "3D")
                Slider (
                    grow: 1,
                    height: 18,
                    min: Fixed::from_int(-32),
                    max: Fixed::from_int(32),
                    value: ${ state.tilt() }
                ) on ValueChanged {
                    state.set_tilt(event.new);
                }
                Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Blur")
                Slider (
                    grow: 1,
                    height: 18,
                    min: Fixed::ZERO,
                    max: Fixed::from_int(16),
                    value: ${ state.blur() }
                ) on ValueChanged {
                    state.set_blur(event.new);
                }
            }
        }
    }
}
"#;

pub const THREE_BODY: &str = r#"#[model(export)]
pub struct WaveState {
    #[observe]
    pub phase: i32,
    #[observe]
    pub count: i32,
    #[observe]
    pub running: bool,
}

#[model]
impl WaveState {
    pub fn new() -> Self {
        Self {
            phase: 0,
            count: 9,
            running: true,
        }
    }

    pub fn step(&mut self) {
        if self.running {
            self.phase = (self.phase + 5) % 360;
        }
    }

    pub fn toggle(&mut self) {
        self.running = !self.running;
    }

    pub fn cycle_count(&mut self) {
        self.count = if self.count >= 15 { 5 } else { self.count + 2 };
    }
}

#[component]
struct WaveField;

#[timer(every = 33, export)]
fn wave_tick(state: model!(WaveState)) {
    state.step();
}

#[system(order = Animation, export)]
fn paint_wave(
    state: model!(WaveState),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with WaveField;),
) {
    let phase = state.phase();
    let count = state.count();
    let primary = theme.resolve(ColorToken::Primary);
    let secondary = theme.resolve(ColorToken::Secondary);
    let surface = theme.resolve(ColorToken::SurfaceVariant);
    let outline = theme.resolve(ColorToken::Outline);

    for (canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let cy = h / Fixed::from_int(2);
        let amp = (h / Fixed::from_int(3)).max(Fixed::from_int(16));
        let step_x = w / Fixed::from_int(count + 1);

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);
        canvas.line(8, cy, w - Fixed::from_int(8), cy, 1, outline);

        let mut i = 0;
        let mut prev_x = Fixed::ZERO;
        let mut prev_y = cy;
        while i < count {
            let x = step_x * Fixed::from_int(i + 1);
            let a = Fixed::from_int((phase + i * 32) % 360);
            let b = Fixed::from_int((phase * 2 + i * 48) % 360);
            let y1 = cy + Fixed::sin_deg(a) * amp;
            let y2 = cy + Fixed::cos_deg(b) * (amp / Fixed::from_int(2));
            if i > 0 {
                canvas.line(prev_x, prev_y, x, y1, 2, primary);
            }
            canvas.line(x, cy, x, y2, 1, outline);
            canvas.fill_circle(x, y1, 5, primary);
            canvas.fill_circle(x, y2, 3, secondary);
            prev_x = x;
            prev_y = y1;
            i = i + 1;
        }
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(WaveState)) {
    app.add_timer(wave_tick::timer(state.clone()));
    app.add_system(paint_wave::system(state));
}

#[compose(export)]
pub fn panel(state: model!(WaveState)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            grow: 1,
            padding: 14,
            gap: 10,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Text (font_size: 13, text_color: ColorToken::OnSurface, "SIGNAL SCOPE")
                Text (
                    capacity: 20,
                    font_size: 11,
                    text_color: ColorToken::Primary,
                    ${ format_args!("{} nodes · {} deg", state.count(), state.phase()) }
                )
            }
            Canvas (width: Dimension::FULL, grow: 1, min_height: 140) [WaveField]
            Row (width: Dimension::FULL, gap: 8) {
                Button (grow: 1, height: 28, border_radius: 6, font_size: 11, ${ if state.running() { "Pause" } else { "Resume" } }) on Tap {
                    state.toggle();
                }
                Button (grow: 1, height: 28, border_radius: 6, font_size: 11, "Nodes +2") on Tap {
                    state.cycle_count();
                }
            }
        }
    }
}
"#;
