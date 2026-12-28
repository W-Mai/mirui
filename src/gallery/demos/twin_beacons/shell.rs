use super::geometry::target_box;
use super::input::{board_tap, keyboard, swipe_end};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{Lanterns, sample_motion, surface_render};
use super::state::{
    StationTarget, TwinHintService, TwinSurface, TwinTrack, direct_twin, next, select_map_level,
};
use super::style::{APRICOT, FLOOR, MINT, MUTED, TEXT};
use crate::core::i18n::Phrase;
use crate::gallery::play::art::{
    Backdrop, CLEAR, Emblem, Keycap, Tiles, cap_render, emblem_render,
};
use crate::gallery::play::art::{PanelArt, PanelPage, panel_render};
use crate::gallery::play::expeditions::{
    BoardFrame, BoardMotion, ChapterLine, ChapterTitle, ChartTabs, Direction4, ExpeditionModal,
    ExpeditionPanel, ExpeditionUiModel, HintText, LevelNumber, LevelTile, MAP_FOOTER, MAP_TITLE,
    MapSummary, ResultStars, RouteLine, START_CHAPTER, StepLine, SwipeStart, chart_tabs_render,
    chinese, install_expedition_motion, result_next, result_title, route_render, swipe_cancel,
    swipe_start, twin_level,
};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::gallery::play::twin::{
    CHAPTER_MECHANICS, CHAPTER_NAMES, CHAPTER_TIPS, TwinMessage, TwinModel, mapped,
};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, TextAlign, TextVerticalAlign};
use core::fmt;

const STATION: Phrase = tr!(en: "STATION", zh: "站");
const CLEARED: Phrase = tr!(en: "STATION CLEAR", zh: "本站完成");
const NEXT: Phrase = tr!(en: "Next →", zh: "下一站 →");
const INK: Color = Color::rgb(12, 36, 55);
const INK_RED: Color = Color::rgb(153, 33, 27);
const OVERLAY: Color = Color::rgba(2, 14, 27, 155);

fn level_par(level: u8) -> u8 {
    twin_level(level).map_or(0, |level| level.par())
}

fn level_mode(level: u8) -> u8 {
    twin_level(level).map_or(0, |level| level.mode())
}

fn chapter_name(level: u8) -> Phrase {
    CHAPTER_NAMES[usize::from(level / 6).min(5)]
}

fn chapter_of(level: u8) -> usize {
    usize::from(level / 6).min(5)
}

/// Where B goes for the keys ↑ → ↓ ← under the level's rule, lined up with
/// the row for A.
struct BRoute(u8);

impl fmt::Display for BRoute {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("B")?;
        for direction in Direction4::ALL {
            write!(output, "  {}", mapped(direction, self.0).arrow())?;
        }
        Ok(())
    }
}

struct StatusText(TwinMessage);

impl fmt::Display for StatusText {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phrase = match self.0 {
            TwinMessage::Ready => tr!(
                en: "Park A and B on their rings at once",
                zh: "让 A 和 B 同时停在各自的圆环上"
            ),
            TwinMessage::Blocked => tr!(en: "Both beacons are blocked", zh: "两边都被挡住了"),
            TwinMessage::KeyCollected => tr!(
                en: "A has the key: the gates are open",
                zh: "A 取到钥片，闸门打开了"
            ),
            TwinMessage::Undone => tr!(en: "Move undone", zh: "已撤回一步"),
            TwinMessage::Hint(direction, remaining) => {
                return write!(
                    output,
                    "{}",
                    HintText {
                        direction,
                        remaining
                    }
                );
            }
            TwinMessage::Complete => tr!(en: "Both beacons are home", zh: "A 和 B 同时到站"),
        };
        output.write_str(phrase.get())
    }
}

struct ResultStats {
    steps: u16,
    par: u8,
}

impl fmt::Display for ResultStats {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        if chinese() {
            write!(output, "{} 步 · 最少 {} 步", self.steps, self.par)
        } else {
            write!(output, "{} moves · par {}", self.steps, self.par)
        }
    }
}

/// The pad key a hint points to lights up.
fn pad_color(message: TwinMessage, direction: Direction4) -> Color {
    match message {
        TwinMessage::Hint(hinted, _) if hinted == direction => INK_RED,
        _ => INK,
    }
}

#[compose]
fn map_level_button(
    game: model!(TwinModel),
    expedition: model!(ExpeditionUiModel),
    slot: u8,
) -> Entity {
    ui! {
        View (grow: 1, height: 60) {
            if ${ expedition.chapter() * 6 + slot > game.unlocked() } {
                Column (
                    grow: 1,
                    height: 60,
                    gap: 3,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center
                ) [
                    IgnoreHitTest,
                ] {
                    View (frame: 24) [
                        Emblem(9, 0),
                    ]
                    Text (
                        text: ${ format_args!("{:02}", expedition.chapter() * 6 + slot + 1) },
                        capacity: 4,
                        height: 19,
                        font: TITLE_FACE,
                        font_size: 12,
                        text_color: MUTED,
                        paragraph: ParagraphStyle::label()
                    )
                }
            } else {
                Button (
                    text: ${
                        LevelTile {
                            level: expedition.chapter() * 6 + slot,
                            stars: game.progress().stars(expedition.chapter() * 6 + slot),
                            current: expedition.chapter() * 6 + slot == game.level_index(),
                            locked: false,
                        }
                    },
                    capacity: 16,
                    grow: 1,
                    height: 60,
                    size: ButtonSize::Compact,
                    font_size: 12,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    text_color: ${ if expedition.chapter() * 6 + slot == game.level_index() { INK_RED } else { INK } },
                    pressed_text_color: INK_RED
                ) [
                    Keycap(10),
                ] on Tap { select_map_level(&game, &expedition, slot); }
            }
        }
    }
}

#[compose]
fn chapter_tab(expedition: model!(ExpeditionUiModel), chapter: u8) -> Entity {
    ui! {
        Button (
            text: ${ format_args!("0{}", chapter + 1) },
            capacity: 4,
            size: ButtonSize::Compact,
            grow: 1,
            height: 30,
            font: TITLE_FACE,
            font_size: 14,
            normal_color: CLEAR,
            pressed_color: Color::rgba(248, 254, 248, 56),
            text_color: ${ if expedition.chapter() == chapter { INK } else { TEXT } },
            pressed_text_color: INK_RED
        ) on Tap { expedition.select_chapter(chapter); }
    }
}

#[compose]
fn compose_header(game: model!(TwinModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Row (left: 6, top: 3, frame: (468, 28), gap: 4, align: AlignItems::Center) {
            Row (height: 28, padding: 6, gap: 4, align: AlignItems::Center) [
                Keycap(11),
            ] {
                Text (
                    text: tr!(en : "TWIN BEACONS", zh : "双子信标"),
                    id: "twin_title",
                    font: TITLE_FACE,
                    font_size: 14,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${ format_args!("T{:02}", game.level_index() + 1) },
                    capacity: 4,
                    id: "twin_level",
                    width: 23,
                    font_size: 10,
                    text_color: MINT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ chapter_name(game.level_index()) },
                    capacity: 24,
                    id: "twin_chapter",
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
            }
            View (grow: 1)
            Text (
                text: ${
                    StepLine {
                        steps: game.steps(),
                        par: level_par(game.level_index()),
                        hints: game.hints(),
                    }
                },
                capacity: 48,
                id: "twin_steps",
                height: 27,
                padding: 6,
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::label()
            ) [
                Keycap(11),
            ]
            Button (
                "ⓘ",
                id: "twin_rules_button",
                width: 32,
                height: 28,
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK,
                pressed_text_color: INK_RED
            ) [
                Keycap(10),
            ] on Tap { expedition.open_rules(); }
            Button (
                "☰",
                id: "twin_map_button",
                width: 32,
                height: 28,
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK,
                pressed_text_color: INK_RED
            ) [
                Keycap(10),
            ] on Tap { expedition.open(game.level_index()); }
        }
    }
}

#[compose]
fn compose_routes(game: model!(TwinModel)) -> Entity {
    ui! {
        Row (left: 48, top: 35, frame: (384, 20), justify: JustifyContent::SpaceBetween) {
            Text (
                "A  ↑  →  ↓  ←",
                id: "twin_route_a",
                width: 98,
                height: 20,
                font_size: 10,
                text_color: Color::rgb(16, 56, 157),
                paragraph: ParagraphStyle::label()
            ) [
                Keycap(10),
            ]
            Text (
                text: ${ BRoute(level_mode(game.level_index())) },
                capacity: 24,
                id: "twin_route_b",
                width: 98,
                height: 20,
                font_size: 10,
                text_color: INK_RED,
                paragraph: ParagraphStyle::label()
            ) [
                Keycap(10),
            ]
        }
    }
}

#[compose]
fn pad_key(game: model!(TwinModel), direction: Direction4) -> Entity {
    ui! {
        Button (
            text: direction.arrow(),
            width: 36,
            height: 35,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ pad_color(game.message(), direction) },
            pressed_text_color: INK_RED
        ) [
            Keycap(10),
        ] on Tap { game.move_direction(direction); }
    }
}

#[compose]
fn compose_controls(game: model!(TwinModel), hints: TwinHintService) -> Entity {
    ui! {
        Row (left: 6, top: 278, frame: (468, 36), gap: 5, align: AlignItems::Center) {
            Button (
                "↺",
                id: "twin_undo",
                width: 36,
                height: 35,
                size: ButtonSize::Compact,
                font_size: 20,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: ${ if game.steps() > 0 { INK } else { Color::rgb(80, 104, 112) } },
                pressed_text_color: INK_RED
            ) [
                Keycap(10),
            ] on Tap { game.undo(); }
            Button (
                "↻",
                id: "twin_restart",
                width: 36,
                height: 35,
                size: ButtonSize::Compact,
                font_size: 20,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK,
                pressed_text_color: INK_RED
            ) [
                Keycap(10),
            ] on Tap { game.restart(); }
            Button (
                "?",
                id: "twin_hint",
                width: 36,
                height: 35,
                size: ButtonSize::Compact,
                font_size: 20,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK,
                pressed_text_color: INK_RED
            ) [
                Keycap(10),
            ] on Tap { hints.request(&game); }
            Text (
                text: ${ StatusText(game.message()) },
                capacity: 64,
                id: "twin_status",
                grow: 1,
                height: 35,
                padding: 5,
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::default()
                    .with_align(TextAlign::Center)
                    .with_vertical_align(TextVerticalAlign::Center)
            ) [
                Keycap(11),
            ]
            pad_key (game, Direction4::Left)
            pad_key (game, Direction4::Up)
            pad_key (game, Direction4::Down)
            pad_key (game, Direction4::Right)
        }
    }
}

#[compose]
fn compose_banner(game: model!(TwinModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Row (
            id: "twin_banner",
            visible: ${
                expedition.banner() && expedition.panel() == ExpeditionPanel::None
                    && game.modal() == ExpeditionModal::None
            },
            left: 129,
            top: 278,
            frame: (179, 36),
            gap: 6,
            align: AlignItems::Center,
            justify: JustifyContent::Center
        ) [
            IgnoreHitTest,
            Keycap(11),
        ] {
            Text (
                text: ${
                    LevelNumber {
                        level: game.level_index(),
                        unit: STATION,
                    }
                },
                capacity: 16,
                id: "twin_banner_title",
                font_size: 10,
                text_color: MINT,
                paragraph: ParagraphStyle::label()
            )
            Text (
                text: ${ chapter_name(game.level_index()) },
                capacity: 24,
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::label()
            )
        }
    }
}

#[compose]
fn compose_result_overlay(
    game: model!(TwinModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "twin_result",
            visible: ${ game.modal() != ExpeditionModal::None },
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 74,
                top: 54,
                frame: (332, 212),
                padding: 19,
                gap: 10,
                align: AlignItems::Center
            ) [
                PanelPage,
            ] {
                Text (
                    text: ${ result_title(game.modal(), game.level_index(), CLEARED) },
                    capacity: 24,
                    id: "twin_result_title",
                    frame: (280, 26),
                    font_size: 20,
                    text_color: MINT,
                    paragraph: ParagraphStyle::label()
                )
                Row (frame: (230, 40), gap: 33, align: AlignItems::Center) {
                    View (frame: (28, 40)) [
                        Emblem(0, 1),
                    ]
                    View (id: "twin_result_stars", frame: (108, 34)) [
                        ResultStars::new(APRICOT, FLOOR),
                    ]
                    View (frame: (28, 40)) [
                        Emblem(1, 1),
                    ]
                }
                Text (
                    text: ${
                        ResultStats {
                            steps: game.steps(),
                            par: level_par(game.level_index()),
                        }
                    },
                    capacity: 32,
                    id: "twin_result_stats",
                    frame: (280, 14),
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "Par with no hints earns ★★★", zh :
                        "不用提示、按最少步数到站得 ★★★"
                    ),
                    frame: (280, 14),
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Row (frame: (292, 34), gap: 8) {
                    Button (
                        text: tr!(en : "↻ Retry", zh : "↻ 重来"),
                        size: ButtonSize::Compact,
                        grow: 1,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: TEXT,
                        pressed_text_color: MINT
                    ) [
                        Keycap(11),
                    ] on Tap { game.restart(); }
                    Button (
                        text: tr!(en : "☰ Map", zh : "☰ 航图"),
                        size: ButtonSize::Compact,
                        grow: 1,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: TEXT,
                        pressed_text_color: MINT
                    ) [
                        Keycap(11),
                    ] on Tap { expedition.open(game.level_index()); }
                    Button (
                        text: ${ result_next(game.modal(), NEXT) },
                        capacity: 20,
                        id: "twin_next",
                        size: ButtonSize::Compact,
                        grow: 1.3,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: INK,
                        pressed_text_color: INK_RED
                    ) [
                        Keycap(10),
                    ] on Tap { next(&game, &expedition); }
                }
            }
        } on Tap { }
    }
}

#[compose]
fn compose_map_overlay(game: model!(TwinModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            id: "twin_map",
            visible: ${ expedition.panel() == ExpeditionPanel::Map },
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 15,
                top: 24,
                frame: (450, 272),
                padding: 16,
                gap: 7
            ) [
                PanelPage,
            ] {
                Row (height: 32, align: AlignItems::Center) {
                    View (width: 32)
                    Row (
                        grow: 1,
                        height: 32,
                        gap: 8,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        View (frame: (19, 27)) [
                            Emblem(0, 0),
                        ]
                        Text (
                            text: MAP_TITLE,
                            height: 30,
                            font_size: 20,
                            text_color: APRICOT,
                            paragraph: ParagraphStyle::label()
                        )
                        View (frame: (19, 27)) [
                            Emblem(1, 0),
                        ]
                    }
                    Button (
                        "×",
                        size: ButtonSize::Compact,
                        frame: (32, 32),
                        font_size: 20,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: TEXT,
                        pressed_text_color: MINT
                    ) [
                        Keycap(11),
                    ] on Tap { expedition.close(); }
                }
                Text (
                    text: ${
                        MapSummary {
                            cleared: game.progress().completed_count(),
                            chapter: expedition.chapter(),
                        }
                    },
                    capacity: 48,
                    id: "twin_map_summary",
                    width: 418,
                    height: 14,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Row (height: 32, gap: 6) [
                    ChartTabs {
                        expedition: expedition.clone(),
                        selected: 10,
                        other: 11,
                    },
                ] {
                    View (id: "twin_map_chapter_0", grow: 1, height: 30) {
                        chapter_tab (expedition, 0)
                    }
                    View (id: "twin_map_chapter_1", grow: 1, height: 30) {
                        chapter_tab (expedition, 1)
                    }
                    View (id: "twin_map_chapter_2", grow: 1, height: 30) {
                        chapter_tab (expedition, 2)
                    }
                    View (id: "twin_map_chapter_3", grow: 1, height: 30) {
                        chapter_tab (expedition, 3)
                    }
                    View (id: "twin_map_chapter_4", grow: 1, height: 30) {
                        chapter_tab (expedition, 4)
                    }
                    View (id: "twin_map_chapter_5", grow: 1, height: 30) {
                        chapter_tab (expedition, 5)
                    }
                }
                Text (
                    text: ${ CHAPTER_NAMES[usize::from(expedition.chapter())] },
                    capacity: 24,
                    id: "twin_map_chapter_name",
                    width: 418,
                    height: 22,
                    font_size: 14,
                    text_color: MINT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_MECHANICS[usize::from(expedition.chapter())] },
                    capacity: 64,
                    id: "twin_map_chapter_mechanic",
                    width: 418,
                    height: 16,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label()
                )
                Row (height: 60, gap: 7) [
                    RouteLine(APRICOT),
                ] {
                    View (id: "twin_map_level_0", grow: 1, height: 60) {
                        map_level_button (game, expedition, 0)
                    }
                    View (id: "twin_map_level_1", grow: 1, height: 60) {
                        map_level_button (game, expedition, 1)
                    }
                    View (id: "twin_map_level_2", grow: 1, height: 60) {
                        map_level_button (game, expedition, 2)
                    }
                    View (id: "twin_map_level_3", grow: 1, height: 60) {
                        map_level_button (game, expedition, 3)
                    }
                    View (id: "twin_map_level_4", grow: 1, height: 60) {
                        map_level_button (game, expedition, 4)
                    }
                    View (id: "twin_map_level_5", grow: 1, height: 60) {
                        map_level_button (game, expedition, 5)
                    }
                }
                Text (
                    text: MAP_FOOTER,
                    width: 418,
                    height: 16,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
            }
        } on Tap { }
    }
}

#[compose]
fn rule_line(icon: u8, line: Phrase) -> Entity {
    ui! {
        Row (height: 23, gap: 8, align: AlignItems::Center) {
            View (frame: 22) [
                Emblem(icon, 1),
            ]
            Text (
                text: line,
                height: 20,
                grow: 1,
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
        }
    }
}

#[compose]
fn compose_rules_overlay(expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            id: "twin_rules",
            visible: ${ expedition.panel() == ExpeditionPanel::Rules },
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 14,
                top: 33,
                frame: (452, 254),
                padding: 20,
                gap: 7
            ) [
                PanelPage,
            ] {
                Row (height: 32, align: AlignItems::Center) {
                    View (width: 32)
                    Text (
                        text: tr!(en : "TWIN BEACONS · RULES", zh : "双子信标 · 规则"),
                        grow: 1,
                        height: 30,
                        font_size: 20,
                        text_color: APRICOT,
                        paragraph: ParagraphStyle::label()
                    )
                    Button (
                        "×",
                        size: ButtonSize::Compact,
                        frame: (32, 32),
                        font_size: 20,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: TEXT,
                        pressed_text_color: MINT
                    ) [
                        Keycap(11),
                    ] on Tap { expedition.close(); }
                }
                rule_line (
                    0,
                    tr!(
                        en : "Swipe or use the arrows. A blocked lantern waits.", zh :
                        "滑动或按方向键，A 和 B 同时走。撞墙的灯原地停留。"
                    )
                )
                rule_line (
                    2,
                    tr!(
                        en : "Stop on both matching rings together. The first can move off.", zh :
                        "A 和 B 要同时停在同色光圈上。先到的灯还会继续走。"
                    )
                )
                rule_line (
                    5,
                    tr!(
                        en : "Tap either board to move one step toward that spot.", zh :
                        "点任一块石板，信标就朝点的位置走一格。"
                    )
                )
                rule_line (
                    1,
                    tr!(
                        en : "Watch the arrows over B. Its directions change each chapter.", zh :
                        "看右边石板上方的箭头。新章节里，B 的方向会变。"
                    )
                )
                rule_line (
                    8,
                    tr!(
                        en : "Only A can take the key. Both gates open on the next move.", zh :
                        "只有 A 能取钥片。从下一步起，两边的闸门都能通过。"
                    )
                )
                Text (
                    text: tr!(
                        en : "Arrows/WASD Move  ·  Z Undo  ·  R Retry  ·  H Hint  ·  Enter Next", zh
                        :
                        "方向键/WASD 移动  ·  Z 撤销  ·  R 重来  ·  H 提示  ·  Enter 继续"
                    ),
                    height: 19,
                    width: 412,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
            }
        } on Tap { }
    }
}

#[compose]
fn compose_briefing_overlay(
    game: model!(TwinModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "twin_briefing",
            visible: ${ expedition.panel() == ExpeditionPanel::Briefing },
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 32,
                top: 58,
                frame: (416, 204),
                padding: 15,
                gap: 10,
                align: AlignItems::Center
            ) [
                PanelPage,
            ] {
                Text (
                    text: ${
                        ChapterTitle {
                            chapter: game.level_index() / 6,
                            name: chapter_name(game.level_index()),
                        }
                    },
                    capacity: 40,
                    id: "twin_briefing_title",
                    frame: (384, 26),
                    font_size: 14,
                    text_color: MINT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_MECHANICS[chapter_of(game.level_index())] },
                    capacity: 64,
                    id: "twin_briefing_mechanic",
                    frame: (384, 20),
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_TIPS[chapter_of(game.level_index())][0] },
                    capacity: 64,
                    id: "twin_briefing_tip_0",
                    frame: (384, 19),
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_TIPS[chapter_of(game.level_index())][1] },
                    capacity: 64,
                    id: "twin_briefing_tip_1",
                    frame: (384, 19),
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Button (
                    text: START_CHAPTER,
                    size: ButtonSize::Compact,
                    frame: (190, 35),
                    font_size: 10,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    text_color: INK,
                    pressed_text_color: INK_RED
                ) [
                    Keycap(10),
                ] on Tap { expedition.close(); }
            }
        } on Tap { }
    }
}

#[compose]
fn summary_tab(expedition: model!(ExpeditionUiModel), chapter: u8) -> Entity {
    ui! {
        Button (
            text: ${ format_args!("0{}", chapter + 1) },
            capacity: 4,
            size: ButtonSize::Compact,
            grow: 1,
            height: 26,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: TEXT,
            pressed_text_color: MINT
        ) [
            Keycap(11),
        ] on Tap { expedition.open(chapter * 6); }
    }
}

#[compose]
fn compose_summary_overlay(
    game: model!(TwinModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "twin_summary",
            visible: ${ expedition.panel() == ExpeditionPanel::Summary },
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 36,
                top: 38,
                frame: (408, 244),
                padding: 15,
                gap: 5
            ) [
                PanelPage,
            ] {
                Text (
                    text: tr!(en : "EXPEDITION LOG · TWIN BEACONS", zh : "远征档案 · 双子信标"),
                    height: 25,
                    width: 378,
                    font_size: 17,
                    text_color: MINT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "All 36 stations done. Tap a chapter to play it again.", zh :
                        "36 站全部完成。点章节编号可以重新挑战。"
                    ),
                    height: 16,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: game.progress(),
                            chapter: 0,
                            name: CHAPTER_NAMES[0],
                        }
                    },
                    capacity: 48,
                    id: "twin_summary_line_0",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: game.progress(),
                            chapter: 1,
                            name: CHAPTER_NAMES[1],
                        }
                    },
                    capacity: 48,
                    id: "twin_summary_line_1",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: game.progress(),
                            chapter: 2,
                            name: CHAPTER_NAMES[2],
                        }
                    },
                    capacity: 48,
                    id: "twin_summary_line_2",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: game.progress(),
                            chapter: 3,
                            name: CHAPTER_NAMES[3],
                        }
                    },
                    capacity: 48,
                    id: "twin_summary_line_3",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: game.progress(),
                            chapter: 4,
                            name: CHAPTER_NAMES[4],
                        }
                    },
                    capacity: 48,
                    id: "twin_summary_line_4",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: game.progress(),
                            chapter: 5,
                            name: CHAPTER_NAMES[5],
                        }
                    },
                    capacity: 48,
                    id: "twin_summary_line_5",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Row (height: 27, gap: 5) {
                    summary_tab (expedition, 0)
                    summary_tab (expedition, 1)
                    summary_tab (expedition, 2)
                    summary_tab (expedition, 3)
                    summary_tab (expedition, 4)
                    summary_tab (expedition, 5)
                }
            }
        } on Tap { }
    }
}

#[compose]
fn board_target(
    game: model!(TwinModel),
    expedition: model!(ExpeditionUiModel),
    station: u8,
) -> Entity {
    ui! {
        View (
            left: target_box(usize::from(station)).0,
            top: target_box(usize::from(station)).1,
            frame: (target_box(usize::from(station)).2, target_box(usize::from(station)).3)
        ) [
            StationTarget {
                game: game.clone(),
                expedition: expedition.clone(),
                station,
            },
            TouchAction::None,
        ] on Tap(board_tap::callback())
    }
}

#[compose]
fn build_widgets(
    game: model!(TwinModel),
    expedition: model!(ExpeditionUiModel),
    hints: TwinHintService,
) {
    ui! {
        View (id: "twin_surface", frame: (480, 320), clip_children: true) [
            TwinSurface {
                game: game.clone(),
                expedition: expedition.clone(),
            },
            TwinTrack::default(),
            BoardMotion::default(),
            SwipeStart::default(),
            TouchAction::None,
        ] {
            board_target (game, expedition, 0)
            board_target (game, expedition, 1)
            compose_header (game, expedition)
            compose_routes (game)
            compose_controls (game, hints)
            compose_banner (game, expedition)
            compose_result_overlay (game, expedition)
            compose_map_overlay (game, expedition)
            compose_rules_overlay (expedition)
            compose_briefing_overlay (game, expedition)
            compose_summary_overlay (game, expedition)
        }
            on DragStart(swipe_start::callback())
            on DragEnd(swipe_end::callback())
            on DragCancel(swipe_cancel::callback())
    };
}

fn setup_with_models<B, F, Capture>(app: &mut App<B, F>, parent: Entity, capture: Capture)
where
    B: Surface,
    F: RendererFactory<B>,
    Capture: FnOnce(
        &<TwinModel as crate::core::model::Model>::Handle,
        &<ExpeditionUiModel as crate::core::model::Model>::Handle,
    ),
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(PanelArt::open(include_bytes!("../assets/play/bamboo.mirx")));
    app.with_widgets([
        panel_render::view(),
        chart_tabs_render::view(),
        route_render::view(),
    ]);
    app.add_resource(BoardFrame::<TwinTrack>::default());
    app.add_system(sample_motion::system());
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/shrine.mirx")));
    app.add_resource(Lanterns(Tiles::open(
        include_bytes!("../assets/play/lantern.mirx"),
        36,
    )));
    app.add_resource(Tiles::open(
        include_bytes!("../assets/play/beacons.mirx"),
        32,
    ));
    app.with_widgets([
        surface_render::view(),
        cap_render::view(),
        emblem_render::view(),
    ]);
    #[cfg(feature = "persistence")]
    install_persistence(app);
    let game = app.add_model(TwinModel::default()).finish();
    let expedition = app.add_model(ExpeditionUiModel::default()).finish();
    capture(&game, &expedition);
    install_expedition_motion(app, &expedition);
    app.add_system(direct_twin::system(game.clone(), expedition.clone()));
    let hints = TwinHintService::new();
    app.add_resource(hints.clone());
    app.on_event(
        Key::EVENT,
        keyboard::callback(game.clone(), expedition.clone()),
    );
    app.compose(parent, build_widgets(game, expedition, hints));
}

pub(super) fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    setup_with_models(app, parent, |_, _| {});
}

#[cfg(test)]
pub(super) fn setup_test_app<B, F>(
    app: &mut App<B, F>,
    parent: Entity,
) -> (
    <TwinModel as crate::core::model::Model>::Handle,
    <ExpeditionUiModel as crate::core::model::Model>::Handle,
)
where
    B: Surface,
    F: RendererFactory<B>,
{
    let mut handles = None;
    setup_with_models(app, parent, |game, expedition| {
        handles = Some((game.clone(), expedition.clone()));
    });
    handles.expect("Twin models are captured during setup")
}
