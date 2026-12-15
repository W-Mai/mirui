use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::icons::ICON_STAR;
use mirui::ui::widgets::{
    Button, Canvas, Icon, ParagraphStyle, Slider, Switch, TabBar, TabContent, Text,
};

const HANDHELD_SHELL: StylePreset = style! {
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
            volume: 72.into(),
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
        self.volume = v.clamp(Fixed::ZERO, 100.into());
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
            sx += 34;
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
            Row (
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Row (gap: 6, align: AlignItems::Center) {
                    Icon (path: ICON_STAR, color: ColorToken::Primary, frame: 14)
                    Text (
                        font: FontToken::custom("nearby_pixel"),
                        font_size: 13,
                        text_color: ColorToken::OnSurface,
                        "NEARBY"
                    )
                }
                Button (
                    height: 24,
                    padding: (8, 2),
                    border_radius: 6,
                    font_size: 10,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Primary,
                    text_color: ColorToken::OnSurface,
                    capacity: 12,
                    ${
                        match state.launcher().palette() {
                            PaletteKind::Forest => "Forest [T]",
                            PaletteKind::Sunset => "Sunset [T]",
                            PaletteKind::Night => "Night [T]",
                        }
                    }
                ) on Tap { state.next_palette(); }
            }
            Column (style: SCREEN_BEZEL, width: Dimension::FULL, grow: 1) {
                Canvas (frame: (Dimension::FULL, 104)) [
                    SceneTag,
                ]
                TabBar (
                    id: "nearby_tabs",
                    frame: (Dimension::FULL, 26),
                    count: 3,
                    selected: ${ state.tab() },
                    indicator_color: ColorToken::Primary,
                    indicator_height: 2
                ) {
                    Text ("Shelf", style: TAB_LABEL)
                    Text ("Radar", style: TAB_LABEL)
                    Text ("System", style: TAB_LABEL)
                } on SelectionChanged { state.set_tab(event.new); }
                Stack (width: Dimension::FULL, grow: 1) {
                    Column (gap: 6, padding: 6) [
                        TabContent {
                            tab_bar: id("nearby_tabs"),
                            index: 0,
                        },
                    ] {
                        Text (
                            capacity: 32,
                            font_size: 12,
                            text_color: ColorToken::Primary,
                            ${
                                match state.launcher().selected() {
                                    0 => "01 · PIXEL FLIGHT",
                                    1 => "02 · MOSS STUDY",
                                    2 => "03 · ECHO WALKER",
                                    _ => "04 · TIDAL ATLAS",
                                }
                            }
                        )
                        Row (width: Dimension::FULL, gap: 6) {
                            Button (
                                grow: 1,
                                height: 26,
                                border_radius: 6,
                                font_size: 10,
                                "< Prev"
                            ) on Tap { state.prev_game(); }
                            Button (
                                grow: 1,
                                height: 26,
                                border_radius: 6,
                                font_size: 10,
                                "Next >"
                            ) on Tap { state.next_game(); }
                        }
                    }
                    Column (gap: 6, padding: 6) [
                        TabContent {
                            tab_bar: id("nearby_tabs"),
                            index: 1,
                        },
                    ] {
                        Text (
                            capacity: 32,
                            font_size: 12,
                            text_color: ColorToken::OnSurface,
                            ${
                                format_args!(
                                    "Peers nearby: {} ({})", state.room().peers(), if state.room().scanning() {
                                    "SCAN" } else { "IDLE" }
                                )
                            }
                        )
                        Button (
                            frame: (Dimension::FULL, 26),
                            border_radius: 6,
                            font_size: 10,
                            ${ if state.room().scanning() { "Pause Radar [Space]" } else { "Resume Radar [Space]" } }
                        ) on Tap { state.room().toggle_scan(); }
                    }
                    Column (gap: 6, padding: 6) [
                        TabContent {
                            tab_bar: id("nearby_tabs"),
                            index: 2,
                        },
                    ] {
                        Row (
                            width: Dimension::FULL,
                            align: AlignItems::Center,
                            justify: JustifyContent::SpaceBetween
                        ) {
                            Text (font_size: 11, text_color: ColorToken::OnSurface, "Sound FX")
                            Switch (
                                frame: (40, 22),
                                off_color: ColorToken::Outline,
                                on: ${ state.launcher().sound() }
                            ) on Toggled { state.launcher().set_sound(event.now); }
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
                                min: 0,
                                max: 100,
                                value: ${ state.launcher().volume() }
                            ) on ValueChanged { state.launcher().set_volume(event.new); }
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

#[preview(name = "Handheld · 320", size = (320, 240), theme = "dark")]
#[preview(name = "Wide · 440", size = (440, 260), theme = "dark")]
pub fn nearby_preview(state: model!(NearbyState)) -> Entity {
    ui! {
        panel (state)
    }
}
