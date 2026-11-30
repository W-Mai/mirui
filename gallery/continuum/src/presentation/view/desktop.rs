use crate::app::{ContinuumApp, MenuTab};
use crate::math::{fx, fxi};
use crate::sim::{CameraMode, SpeedUnit, StyleId, UiLang};
use crate::world::{RoadStructure, SkyMood, WorldId};
use alloc::format;
use mirui::{
    prelude::*,
    ui::theme::ColorToken::Surface,
    ui::widgets::{Button, ButtonSize, ParagraphStyle, Text, TextAlign, TextOverflow},
};
use mirui_sprite_stack::{Resolution, StackViewport, ViewportContent, ViewportOverlay};

const PANEL_BG: Color = Color::rgba(12, 18, 28, 204);
const PANEL_BG_DIM: Color = Color::rgba(12, 18, 28, 72);
const DRAWER_BG: Color = Color::rgba(14, 22, 34, 228);
const BTN_BG: Color = Color::rgba(30, 44, 64, 224);
const BTN_ACTIVE: Color = Color::rgb(242, 114, 52);
const BORDER_COL: Color = Color::rgba(128, 168, 206, 92);
const BORDER_COL_DIM: Color = Color::rgba(128, 168, 206, 30);
const INK_LIGHT: Color = Color::rgb(240, 246, 252);
const INK_DIM: Color = Color::rgba(240, 246, 252, 96);
const INK_MUTED: Color = Color::rgb(162, 190, 214);
const ACCENT_CYAN: Color = Color::rgb(78, 232, 248);
const ACCENT_GOLD: Color = Color::rgb(252, 206, 98);

fn label_style(align: TextAlign) -> ParagraphStyle {
    ParagraphStyle {
        align,
        overflow: TextOverflow::Clip,
        ..ParagraphStyle::label()
    }
}

fn format_station(meters: u32, unit: SpeedUnit) -> alloc::string::String {
    match unit {
        SpeedUnit::Kmh => format!("K{}+{:03}", meters / 1000, meters % 1000),
        SpeedUnit::Mph => {
            let mi_hundredths = (meters as u64 * 100) / 1609;
            format!("MI {}.{:02}", mi_hundredths / 100, mi_hundredths % 100)
        }
    }
}

fn world_label(world: WorldId, lang: UiLang) -> &'static str {
    match lang {
        UiLang::En => world.spec().name_en,
        UiLang::Zh => match world {
            WorldId::Alpine => "SHAN JIAN",
            WorldId::Hills => "QIU LING",
            WorldId::Valley => "HE GU",
            WorldId::Coast => "YAN HAI",
            WorldId::Desert => "SHA MO",
            WorldId::City => "CHENG SHI",
            WorldId::Cavern => "DI DI",
            WorldId::Inferno => "DI YU",
            WorldId::Abyss => "SHEN HAI",
            WorldId::Heaven => "TIAN TANG",
            WorldId::Space => "TAI KONG",
            WorldId::UpsideDown => "DIAN DAO",
        },
    }
}

#[mirui::compose]
fn pill_btn(
    label: &'static str,
    active: impl Into<Prop<bool>>,
    width: i32,
    on_press: impl Fn() + 'static,
) -> Entity {
    let active = active.into();
    ui! {
        Button (
            text: label,
            size: ButtonSize::Custom,
            frame: (width, 24),
            shrink: 0,
            font_size: 10,
            padding: Padding::all(3),
            border_radius: 6,
            normal_color: ${ ThemedColor::from(if active.get() { BTN_ACTIVE } else { BTN_BG }) },
            text_color: ThemedColor::from(INK_LIGHT),
            pressed_color: ThemedColor::from(ACCENT_GOLD),
            pressed_text_color: ThemedColor::from(Color::rgb(12, 18, 28))
        ) on Tap { on_press(); }
    }
}

#[mirui::compose]
fn top_telemetry(model: model!(ContinuumApp)) -> Entity {
    let start = label_style(TextAlign::Start);
    ui! {
        View (
            id: "continuum_hud",
            width: Dimension::FULL,
            height: @(id(continuum_hud).width) {
                if continuum_hud.width < fxi(740) {
                    Dimension::px(60)
                } else {
                    Dimension::px(34)
                }
            },
            direction: @(id(continuum_hud).width) {
                if continuum_hud.width < fxi(740) {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                }
            },
            padding: Padding::hv(9, 5),
            gap: 6,
            bg_color: ${ if model.hud().hud_dimmed { PANEL_BG_DIM } else { PANEL_BG } },
            border_radius: 8,
            border_width: 1,
            border_color: ${ if model.hud().hud_dimmed { BORDER_COL_DIM } else { BORDER_COL } },
            align: AlignItems::Stretch
        ) {
            Row (
                grow: 1,
                min_width: 0,
                min_height: 20,
                height: 20,
                gap: 8,
                align: AlignItems::Center
            ) {
                Text (
                    text: ${
                        let hud = model.hud();
                        let w_cur = world_label(hud.world, hud.lang);
                        let world_txt = match hud.next_world {
                            Some(next) => format!("{} -> {}", w_cur, world_label(next, hud.lang)),
                            None => alloc::string::String::from(w_cur),
                        };
                        format!("{}  {}", format_station(hud.station_m, hud.unit), world_txt)
                    },
                    font_size: 12,
                    height: 16,
                    min_width: 0,
                    grow: 1,
                    text_color: ${ if model.hud().hud_dimmed { INK_DIM } else { INK_LIGHT } },
                    paragraph: start.clone()
                )
                Text (
                    text: ${
                        let hud = model.hud();
                        let tag = match hud.structure {
                            RoadStructure::Bridge => format!("BRG {}m", hud.structure_rem_m),
                            RoadStructure::Tunnel => format!("TUN {}m", hud.structure_rem_m),
                            RoadStructure::Corkscrew => alloc::string::String::from("TWIST 180"),
                            _ if hud.hovering => alloc::string::String::from("HOVER"),
                            _ => {
                                let sign = if hud.grade_tenths < 0 { "-" } else { "+" };
                                let a = hud.grade_tenths.unsigned_abs();
                                format!("{sign}{}.{}%", a / 10, a % 10)
                            }
                        };
                        match hud.unit {
                            SpeedUnit::Kmh => {
                                format!("{} km/h  {}m  {}", hud.speed_kmh, hud.elevation_m, tag)
                            }
                            SpeedUnit::Mph => {
                                let mph = (u32::from(hud.speed_kmh) * 621) / 1000;
                                let ft = (hud.elevation_m * 328) / 100;
                                format!("{mph} mph  {ft}ft  {tag}")
                            }
                        }
                    },
                    font_size: 11,
                    height: 16,
                    shrink: 0,
                    text_color: ${
                        if model.hud().hovering {
                            ACCENT_CYAN
                        } else {
                            ACCENT_GOLD
                        }
                    },
                    paragraph: start
                )
            }
            Row (
                height: 24,
                gap: 5,
                shrink: 0,
                align: AlignItems::Center,
                justify: JustifyContent::FlexEnd
            ) {
                pill_btn (
                    "AUTO",
                    ${ model.hud().autopilot },
                    44,
                    {
                        let m = model.clone();
                        move || m.toggle_autopilot()
                    }
                )
                pill_btn (
                    "WORLD",
                    ${ model.menu() == MenuTab::World },
                    50,
                    {
                        let m = model.clone();
                        move || m.toggle_menu(MenuTab::World)
                    }
                )
                pill_btn (
                    "STYLE",
                    ${ model.menu() == MenuTab::Style },
                    48,
                    {
                        let m = model.clone();
                        move || m.toggle_menu(MenuTab::Style)
                    }
                )
                pill_btn (
                    "CAM",
                    ${ model.menu() == MenuTab::Camera },
                    40,
                    {
                        let m = model.clone();
                        move || m.toggle_menu(MenuTab::Camera)
                    }
                )
                pill_btn (
                    "SURV",
                    ${ model.menu() == MenuTab::Surveyor },
                    44,
                    {
                        let m = model.clone();
                        move || m.toggle_menu(MenuTab::Surveyor)
                    }
                )
                pill_btn (
                    "LOG",
                    ${ model.menu() == MenuTab::Journal },
                    36,
                    {
                        let m = model.clone();
                        move || m.toggle_menu(MenuTab::Journal)
                    }
                )
                pill_btn (
                    "SET",
                    ${ model.menu() == MenuTab::Settings },
                    36,
                    {
                        let m = model.clone();
                        move || m.toggle_menu(MenuTab::Settings)
                    }
                )
                pill_btn (
                    "H",
                    false,
                    22,
                    {
                        let m = model.clone();
                        move || m.toggle_wallpaper()
                    }
                )
            }
        }
    }
}

#[mirui::compose]
fn world_drawer(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Column (
            padding: Padding::all(6),
            gap: 4,
            bg_color: DRAWER_BG,
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::FlexEnd
        ) {
            Row (gap: 4, align: AlignItems::Center) {
                pill_btn (
                    "ALPINE",
                    ${ model.hud().world == WorldId::Alpine },
                    52,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Alpine)
                    }
                )
                pill_btn (
                    "HILLS",
                    ${ model.hud().world == WorldId::Hills },
                    46,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Hills)
                    }
                )
                pill_btn (
                    "VALLEY",
                    ${ model.hud().world == WorldId::Valley },
                    52,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Valley)
                    }
                )
                pill_btn (
                    "COAST",
                    ${ model.hud().world == WorldId::Coast },
                    48,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Coast)
                    }
                )
                pill_btn (
                    "DESERT",
                    ${ model.hud().world == WorldId::Desert },
                    52,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Desert)
                    }
                )
                pill_btn (
                    "CITY",
                    ${ model.hud().world == WorldId::City },
                    42,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::City)
                    }
                )
                pill_btn (
                    "SKY",
                    false,
                    38,
                    {
                        let m = model.clone();
                        move || m.cycle_sky_mood()
                    }
                )
            }
            Row (gap: 4, align: AlignItems::Center) {
                pill_btn (
                    "CAVERN",
                    ${ model.hud().world == WorldId::Cavern },
                    52,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Cavern)
                    }
                )
                pill_btn (
                    "INFERN",
                    ${ model.hud().world == WorldId::Inferno },
                    52,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Inferno)
                    }
                )
                pill_btn (
                    "ABYSS",
                    ${ model.hud().world == WorldId::Abyss },
                    48,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Abyss)
                    }
                )
                pill_btn (
                    "HEAVEN",
                    ${ model.hud().world == WorldId::Heaven },
                    54,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Heaven)
                    }
                )
                pill_btn (
                    "SPACE",
                    ${ model.hud().world == WorldId::Space },
                    48,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::Space)
                    }
                )
                pill_btn (
                    "UPSIDE",
                    ${ model.hud().world == WorldId::UpsideDown },
                    52,
                    {
                        let m = model.clone();
                        move || m.select_world(WorldId::UpsideDown)
                    }
                )
                pill_btn (
                    "PAINT",
                    false,
                    44,
                    {
                        let m = model.clone();
                        move || m.cycle_livery()
                    }
                )
            }
        }
    }
}

#[mirui::compose]
fn style_drawer(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Row (
            padding: Padding::all(6),
            gap: 4,
            bg_color: DRAWER_BG,
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::Center
        ) {
            pill_btn (
                "VOXEL",
                ${ model.hud().style == StyleId::Voxel },
                48,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Voxel)
                }
            )
            pill_btn (
                "INK",
                ${ model.hud().style == StyleId::Ink },
                38,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Ink)
                }
            )
            pill_btn (
                "QIANJ",
                ${ model.hud().style == StyleId::Qianjiang },
                50,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Qianjiang)
                }
            )
            pill_btn (
                "CAD",
                ${ model.hud().style == StyleId::Blueprint },
                40,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Blueprint)
                }
            )
            pill_btn (
                "CEL",
                ${ model.hud().style == StyleId::Cel },
                36,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Cel)
                }
            )
            pill_btn (
                "PRINT",
                ${ model.hud().style == StyleId::Woodblock },
                44,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Woodblock)
                }
            )
            pill_btn (
                "PIXEL",
                ${ model.hud().style == StyleId::Pixel },
                44,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Pixel)
                }
            )
            pill_btn (
                "1-BIT",
                ${ model.hud().style == StyleId::Dither },
                42,
                {
                    let m = model.clone();
                    move || m.select_style(StyleId::Dither)
                }
            )
            pill_btn (
                "SPLIT",
                ${ model.hud().split_style.is_some() },
                46,
                {
                    let m = model.clone();
                    move || m.toggle_split_curtain()
                }
            )
            pill_btn (
                "<",
                false,
                24,
                {
                    let m = model.clone();
                    move || m.nudge_split(fx(-1, 10))
                }
            )
            pill_btn (
                ">",
                false,
                24,
                {
                    let m = model.clone();
                    move || m.nudge_split(fx(1, 10))
                }
            )
        }
    }
}

#[mirui::compose]
fn camera_drawer(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Row (
            padding: Padding::all(6),
            gap: 4,
            bg_color: DRAWER_BG,
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::Center
        ) {
            pill_btn (
                "CHASE",
                ${ model.hud().camera == CameraMode::Chase },
                48,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Chase)
                }
            )
            pill_btn (
                "DIR",
                ${ model.hud().camera == CameraMode::Director },
                36,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Director)
                }
            )
            pill_btn (
                "DRONE",
                ${ model.hud().camera == CameraMode::Drone },
                48,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Drone)
                }
            )
            pill_btn (
                "SIDE",
                ${ model.hud().camera == CameraMode::SideScroll },
                40,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::SideScroll)
                }
            )
            pill_btn (
                "LOW",
                ${ model.hud().camera == CameraMode::Low },
                38,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Low)
                }
            )
            pill_btn (
                "FRONT",
                ${ model.hud().camera == CameraMode::Front },
                48,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Front)
                }
            )
            pill_btn (
                "HOOD",
                ${ model.hud().camera == CameraMode::Hood },
                44,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Hood)
                }
            )
            pill_btn (
                "DIOR",
                ${ model.hud().camera == CameraMode::Diorama },
                42,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Diorama)
                }
            )
            pill_btn (
                "SURV",
                ${ model.hud().camera == CameraMode::Surveyor },
                42,
                {
                    let m = model.clone();
                    move || m.set_camera(CameraMode::Surveyor)
                }
            )
        }
    }
}

#[mirui::compose]
fn surveyor_drawer(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Row (
            padding: Padding::all(6),
            gap: 5,
            bg_color: DRAWER_BG,
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::Center
        ) {
            Text (
                text: "LIVE ROUTE",
                font_size: 10,
                height: 14,
                text_color: ACCENT_CYAN,
                paragraph: label_style(TextAlign::Start)
            )
            pill_btn (
                "PIN LEFT",
                false,
                64,
                {
                    let m = model.clone();
                    move || m.place_surveyor_pin(fxi(-65), fxi(420), false)
                }
            )
            pill_btn (
                "PIN RIGHT",
                false,
                68,
                {
                    let m = model.clone();
                    move || m.place_surveyor_pin(fxi(65), fxi(420), false)
                }
            )
            pill_btn (
                "BORE TUNNEL",
                false,
                80,
                {
                    let m = model.clone();
                    move || m.place_surveyor_pin(Fixed::ZERO, fxi(380), true)
                }
            )
            pill_btn (
                "CLEAR",
                model.hud().surveyor_active,
                48,
                {
                    let m = model.clone();
                    move || m.clear_surveyor_pin()
                }
            )
        }
    }
}

#[mirui::compose]
fn journal_drawer(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Row (
            padding: Padding::all(6),
            gap: 4,
            bg_color: DRAWER_BG,
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::Center
        ) {
            Text (
                text: ${ format!("JOURNAL ({})", model.hud().journal_count) },
                font_size: 10,
                height: 14,
                text_color: ACCENT_GOLD,
                paragraph: label_style(TextAlign::Start)
            )
            pill_btn (
                "LATEST",
                false,
                54,
                {
                    let m = model.clone();
                    move || m.jump_journal_slot(0)
                }
            )
            pill_btn (
                "PREV",
                false,
                46,
                {
                    let m = model.clone();
                    move || m.jump_journal_slot(1)
                }
            )
            pill_btn (
                "ORIGIN",
                false,
                52,
                {
                    let m = model.clone();
                    move || {
                        let count = m.hud().journal_count as usize;
                        if count > 0 {
                            m.jump_journal_slot(count - 1);
                        }
                    }
                }
            )
        }
    }
}

#[mirui::compose]
fn settings_drawer(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Column (
            padding: Padding::all(6),
            gap: 4,
            bg_color: DRAWER_BG,
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::FlexEnd
        ) {
            Row (gap: 4, align: AlignItems::Center) {
                Text (
                    text: ${
                        let hud = model.hud();
                        let u = if hud.unit == SpeedUnit::Mph { "MPH" } else { "KM/H" };
                        let l = if hud.lang == UiLang::Zh { "ZH" } else { "EN" };
                        let p = match hud.current_sky_pin {
                            None => "AUTO",
                            Some(SkyMood::Noon) => "NOON",
                            Some(SkyMood::Golden) => "GOLD",
                            Some(SkyMood::Grey) => "GREY",
                        };
                        format!("{u}  {l}  PIN:{p}")
                    },
                    font_size: 10,
                    height: 14,
                    text_color: ACCENT_CYAN,
                    paragraph: label_style(TextAlign::Start)
                )
                pill_btn (
                    "UNIT",
                    ${ model.hud().unit == SpeedUnit::Mph },
                    42,
                    {
                        let m = model.clone();
                        move || m.toggle_unit()
                    }
                )
                pill_btn (
                    "LANG",
                    ${ model.hud().lang == UiLang::Zh },
                    42,
                    {
                        let m = model.clone();
                        move || m.toggle_lang()
                    }
                )
                pill_btn (
                    "SKY PIN",
                    ${ model.hud().current_sky_pin.is_some() },
                    58,
                    {
                        let m = model.clone();
                        move || m.cycle_current_world_sky_pin()
                    }
                )
                pill_btn (
                    "RADAR",
                    ${ model.hud().inset_radar },
                    48,
                    {
                        let m = model.clone();
                        move || m.toggle_radar()
                    }
                )
                pill_btn (
                    "PAINT",
                    false,
                    44,
                    {
                        let m = model.clone();
                        move || m.cycle_livery()
                    }
                )
            }
            Row (gap: 3, align: AlignItems::Center) {
                Text (
                    text: "LOOP:",
                    font_size: 9,
                    height: 14,
                    text_color: INK_MUTED,
                    paragraph: label_style(TextAlign::Start)
                )
                pill_btn (
                    "ALP",
                    ${ (model.hud().world_mask & (1 << WorldId::Alpine as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Alpine)
                    }
                )
                pill_btn (
                    "HIL",
                    ${ (model.hud().world_mask & (1 << WorldId::Hills as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Hills)
                    }
                )
                pill_btn (
                    "VAL",
                    ${ (model.hud().world_mask & (1 << WorldId::Valley as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Valley)
                    }
                )
                pill_btn (
                    "CST",
                    ${ (model.hud().world_mask & (1 << WorldId::Coast as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Coast)
                    }
                )
                pill_btn (
                    "DSR",
                    ${ (model.hud().world_mask & (1 << WorldId::Desert as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Desert)
                    }
                )
                pill_btn (
                    "CTY",
                    ${ (model.hud().world_mask & (1 << WorldId::City as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::City)
                    }
                )
                pill_btn (
                    "CAV",
                    ${ (model.hud().world_mask & (1 << WorldId::Cavern as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Cavern)
                    }
                )
                pill_btn (
                    "INF",
                    ${ (model.hud().world_mask & (1 << WorldId::Inferno as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Inferno)
                    }
                )
                pill_btn (
                    "ABY",
                    ${ (model.hud().world_mask & (1 << WorldId::Abyss as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Abyss)
                    }
                )
                pill_btn (
                    "HVN",
                    ${ (model.hud().world_mask & (1 << WorldId::Heaven as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Heaven)
                    }
                )
                pill_btn (
                    "SPC",
                    ${ (model.hud().world_mask & (1 << WorldId::Space as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::Space)
                    }
                )
                pill_btn (
                    "UPS",
                    ${ (model.hud().world_mask & (1 << WorldId::UpsideDown as u8)) != 0 },
                    34,
                    {
                        let m = model.clone();
                        move || m.toggle_world_in_loop(WorldId::UpsideDown)
                    }
                )
            }
        }
    }
}

#[mirui::compose]
fn world_banner(model: model!(ContinuumApp)) -> Entity {
    ui! {
        Column (
            padding: Padding::hv(16, 6),
            gap: 2,
            bg_color: Color::rgba(10, 14, 22, 188),
            border_radius: 8,
            border_width: 1,
            border_color: BORDER_COL,
            align: AlignItems::Center
        ) [
            mirui::ui::IgnoreHitTest,
        ] {
            Text (
                text: ${ model.hud().banner_world.map(|w| w.spec().name_en).unwrap_or("") },
                font_size: 14,
                height: 18,
                text_color: ACCENT_GOLD,
                paragraph: label_style(TextAlign::Center)
            )
            Text (
                text: "P:DRIVE  V:STYLE  N:WORLD  C:CAM  B:SPLIT  H:WALLPAPER",
                font_size: 9,
                height: 12,
                text_color: INK_MUTED,
                paragraph: label_style(TextAlign::Center)
            )
        }
    }
}

#[mirui::compose]
pub(super) fn desktop_shell(
    model: model!(ContinuumApp),
    resolution: Resolution,
    content: ViewportContent,
    overlay: ViewportOverlay,
) -> Entity {
    ui! {
        Column (
            style: StylePreset::EXPAND,
            bg_color: Surface,
            clip_children: true
        ) {
            StackViewport (
                stage: model.stage(),
                resolution: resolution,
                style: (StylePreset::FILL_W, StylePreset::EXPAND),
                clip_children: true
            ) [
                content,
                overlay,
            ] {
                if ${ !model.hud().wallpaper } {
                    Column (
                        style: StylePreset::OVERLAY,
                        padding: Padding::all(8),
                        justify: JustifyContent::SpaceBetween
                    ) [
                        mirui::ui::IgnoreHitTest,
                    ] {
                        Column (
                            style: (StylePreset::FILL_W, StylePreset::FIXED),
                            gap: 6,
                            align: AlignItems::FlexEnd
                        ) [
                            mirui::ui::IgnoreHitTest,
                        ] {
                            top_telemetry (model.clone())
                            if ${ model.menu() == MenuTab::World } {
                                world_drawer (model.clone())
                            }
                            if ${ model.menu() == MenuTab::Style } {
                                style_drawer (model.clone())
                            }
                            if ${ model.menu() == MenuTab::Camera } {
                                camera_drawer (model.clone())
                            }
                            if ${ model.menu() == MenuTab::Surveyor } {
                                surveyor_drawer (model.clone())
                            }
                            if ${ model.menu() == MenuTab::Journal } {
                                journal_drawer (model.clone())
                            }
                            if ${ model.menu() == MenuTab::Settings } {
                                settings_drawer (model.clone())
                            }
                        }
                        Row (
                            style: (StylePreset::FILL_W, StylePreset::FIXED),
                            justify: JustifyContent::Center,
                            align: AlignItems::FlexEnd
                        ) [
                            mirui::ui::IgnoreHitTest,
                        ] {
                            if ${ model.hud().banner_world.is_some() } {
                                world_banner (model.clone())
                            }
                        }
                    }
                }
            }
        }
    }
}
