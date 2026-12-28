use super::geometry::panel_box;
use super::input::{keyboard, map_tap, swipe_end};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{sample_motion, surface_render};
use super::state::{
    FoldHintService, FoldSurface, FoldTrack, MapTarget, direct_fold, next, select_map_level,
};
use super::style::{BG, BLUE, MUTED, PAPER};
use crate::core::i18n::Phrase;
use crate::gallery::play::art::{
    Backdrop, CLEAR, Emblem, Keycap, Tiles, cap_render, emblem_render,
};
use crate::gallery::play::art::{PanelArt, PanelPage, panel_render};
use crate::gallery::play::expeditions::{
    BoardFrame, BoardMotion, ChapterLine, ChapterTitle, ChartTabs, Direction4, ExpeditionModal,
    ExpeditionPanel, ExpeditionUiModel, HintText, LevelNumber, LevelTile, MAP_FOOTER, MAP_TITLE,
    MapSummary, ResultStars, RouteLine, START_CHAPTER, StepLine, SwipeStart, chart_tabs_render,
    chinese, fold_level, install_expedition_motion, result_next, result_title, route_render,
    swipe_cancel, swipe_start,
};
use crate::gallery::play::fold::{
    CHAPTER_MECHANICS, CHAPTER_NAMES, CHAPTER_TIPS, FoldMessage, FoldModel,
};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, TextAlign, TextVerticalAlign};
use core::fmt;

const LEVEL: Phrase = tr!(en: "LEVEL", zh: "关");
const CLEARED: Phrase = tr!(en: "ARK DOCKED", zh: "方舟已归港");
const NEXT: Phrase = tr!(en: "Next →", zh: "下一海域 →");
const INK: Color = Color::rgb(12, 36, 55);
const INK_RED: Color = Color::rgb(153, 33, 27);
const OVERLAY: Color = Color::rgba(5, 20, 48, 151);

fn level_par(level: u8) -> u8 {
    fold_level(level).map_or(0, |level| level.par())
}

fn level_seals(level: u8) -> u8 {
    fold_level(level).map_or(0, |level| level.seal_count())
}

fn chapter_of(level: u8) -> usize {
    usize::from(level / 6).min(5)
}

fn chapter_name(level: u8) -> Phrase {
    CHAPTER_NAMES[chapter_of(level)]
}

/// The status line: the last event, with the direction of a refused roll.
struct StatusText {
    message: FoldMessage,
    refused: Direction4,
}

impl fmt::Display for StatusText {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phrase = match self.message {
            FoldMessage::Ready => tr!(
                en: "Roll the hull upright into the harbor",
                zh: "翻滚船体，让它直立停进终点"
            ),
            FoldMessage::Unsupported => {
                let arrow = self.refused.arrow();
                return if chinese() {
                    write!(output, "向 {arrow} 翻滚会落水，没有执行")
                } else {
                    write!(output, "Rolling {arrow} would sink the hull")
                };
            }
            FoldMessage::Seal => tr!(en: "Seal collected", zh: "收下一枚徽记"),
            FoldMessage::Bridge(true) => tr!(en: "The bridge is up", zh: "桥已升起"),
            FoldMessage::Bridge(false) => tr!(en: "The bridge is down", zh: "桥已收起"),
            FoldMessage::Undone => tr!(en: "Move undone", zh: "已撤回一步"),
            FoldMessage::Hint(direction, remaining) => {
                return write!(
                    output,
                    "{}",
                    HintText {
                        direction,
                        remaining
                    }
                );
            }
            FoldMessage::Complete => tr!(en: "The ark is home, upright", zh: "方舟直立入港"),
        };
        output.write_str(phrase.get())
    }
}

/// Seals aboard out of the level's seals.
struct SealCount {
    collected: u8,
    total: u8,
}

impl fmt::Display for SealCount {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "◆ {}/{}", self.collected, self.total)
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
fn pad_color(message: FoldMessage, direction: Direction4) -> Color {
    match message {
        FoldMessage::Hint(hinted, _) if hinted == direction => INK_RED,
        _ => INK,
    }
}

#[compose]
fn map_level_button(
    game: model!(FoldModel),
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
                    View (frame: 26, bg_color: BLUE, border_radius: 13) [
                        Emblem(8, 3),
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
            pressed_color: Color::rgba(248, 254, 248, 58),
            text_color: ${ if expedition.chapter() == chapter { PAPER } else { INK } },
            pressed_text_color: BLUE
        ) on Tap { expedition.select_chapter(chapter); }
    }
}

#[compose]
fn compose_header(game: model!(FoldModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Row (left: 6, top: 3, frame: (468, 28), gap: 4, align: AlignItems::Center) {
            Row (height: 28, padding: 6, gap: 4, align: AlignItems::Center) [
                Keycap(10),
            ] {
                Text (
                    text: tr!(en : "FOLDING ARK", zh : "折叠方舟"),
                    id: "fold_title",
                    font: TITLE_FACE,
                    font_size: 14,
                    text_color: BG,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${ format_args!("F{:02}", game.level_index() + 1) },
                    capacity: 4,
                    id: "fold_level",
                    width: 23,
                    font_size: 10,
                    text_color: INK_RED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ chapter_name(game.level_index()) },
                    capacity: 24,
                    id: "fold_chapter",
                    font_size: 10,
                    text_color: BG,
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
                id: "fold_steps",
                height: 27,
                padding: 6,
                font_size: 10,
                text_color: BG,
                paragraph: ParagraphStyle::label()
            ) [
                Keycap(10),
            ]
            Button (
                "ⓘ",
                id: "fold_rules_button",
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
                id: "fold_map_button",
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
    };
    ui! {
        Text (
            text: ${
                SealCount {
                    collected: game.seals_collected(),
                    total: level_seals(game.level_index()),
                }
            },
            capacity: 16,
            id: "fold_seals",
            visible: ${ level_seals(game.level_index()) != 0 },
            left: 4,
            top: 40,
            frame: (60, 23),
            font_size: 10,
            text_color: BG,
            paragraph: ParagraphStyle::label()
        ) [
            Keycap(10),
        ]
    }
}

#[compose]
fn pad_key(game: model!(FoldModel), direction: Direction4) -> Entity {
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
fn compose_controls(game: model!(FoldModel), hints: FoldHintService) -> Entity {
    ui! {
        Row (left: 6, top: 278, frame: (468, 36), gap: 5, align: AlignItems::Center) {
            Button (
                "↺",
                id: "fold_undo",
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
                id: "fold_restart",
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
                id: "fold_hint",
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
                text: ${
                    StatusText {
                        message: game.message(),
                        refused: game.board().bump,
                    }
                },
                capacity: 64,
                id: "fold_status",
                grow: 1,
                height: 35,
                padding: 5,
                font_size: 10,
                text_color: BG,
                paragraph: ParagraphStyle::default()
                    .with_align(TextAlign::Center)
                    .with_vertical_align(TextVerticalAlign::Center)
            ) [
                Keycap(10),
            ]
            pad_key (game, Direction4::Left)
            pad_key (game, Direction4::Up)
            pad_key (game, Direction4::Down)
            pad_key (game, Direction4::Right)
        }
    }
}

#[compose]
fn compose_banner(game: model!(FoldModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Row (
            id: "fold_banner",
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
            Keycap(10),
        ] {
            Text (
                text: ${
                    LevelNumber {
                        level: game.level_index(),
                        unit: LEVEL,
                    }
                },
                capacity: 16,
                id: "fold_banner_title",
                font_size: 10,
                text_color: INK_RED,
                paragraph: ParagraphStyle::label()
            )
            Text (
                text: ${ chapter_name(game.level_index()) },
                capacity: 24,
                font_size: 10,
                text_color: BG,
                paragraph: ParagraphStyle::label()
            )
        }
    }
}

#[compose]
fn compose_result_overlay(
    game: model!(FoldModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "fold_result",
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
                top: 43,
                frame: (332, 224),
                padding: 19,
                gap: 8,
                align: AlignItems::Center
            ) [
                PanelPage,
            ] {
                Text (
                    text: ${ result_title(game.modal(), game.level_index(), CLEARED) },
                    capacity: 24,
                    id: "fold_result_title",
                    frame: (280, 26),
                    font_size: 20,
                    text_color: INK_RED,
                    paragraph: ParagraphStyle::label()
                )
                Row (frame: (242, 40), gap: 27, align: AlignItems::Center) {
                    View (frame: 40) [
                        Emblem(9, 1),
                    ]
                    View (id: "fold_result_stars", frame: (108, 34)) [
                        ResultStars::new(INK_RED, Color::rgb(187, 180, 163)),
                    ]
                    View (frame: 40) [
                        Emblem(7, 1),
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
                    id: "fold_result_stats",
                    frame: (280, 17),
                    font_size: 12,
                    text_color: INK,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "Par with no hints earns ★★★", zh :
                        "不用提示、按最少步数入港得 ★★★"
                    ),
                    frame: (280, 14),
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Row (frame: (274, 34), gap: 8) {
                    Button (
                        text: tr!(en : "↻ Retry", zh : "↻ 重来"),
                        size: ButtonSize::Compact,
                        grow: 1,
                        height: 34,
                        font_size: 11,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: INK,
                        pressed_text_color: INK_RED
                    ) [
                        Keycap(2),
                    ] on Tap { game.restart(); }
                    Button (
                        text: tr!(en : "☰ Map", zh : "☰ 航图"),
                        size: ButtonSize::Compact,
                        grow: 1,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: INK,
                        pressed_text_color: INK_RED
                    ) [
                        Keycap(2),
                    ] on Tap { expedition.open(game.level_index()); }
                    Button (
                        text: ${ result_next(game.modal(), NEXT) },
                        capacity: 24,
                        id: "fold_next",
                        size: ButtonSize::Compact,
                        grow: 1.3,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: PAPER,
                        pressed_text_color: PAPER
                    ) [
                        Keycap(6),
                    ] on Tap { next(&game, &expedition); }
                }
            }
        } on Tap { }
    }
}

#[compose]
fn compose_map_overlay(game: model!(FoldModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            id: "fold_map",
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
                    Text (
                        text: MAP_TITLE,
                        grow: 1,
                        height: 30,
                        font_size: 20,
                        text_color: INK_RED,
                        paragraph: ParagraphStyle::label()
                    )
                    Button (
                        "×",
                        size: ButtonSize::Compact,
                        frame: (32, 32),
                        font_size: 20,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: INK,
                        pressed_text_color: INK_RED
                    ) [
                        Keycap(2),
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
                    id: "fold_map_summary",
                    width: 418,
                    height: 14,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Row (height: 32, gap: 6) [
                    ChartTabs {
                        expedition: expedition.clone(),
                        selected: 6,
                        other: 2,
                    },
                ] {
                    View (id: "fold_map_chapter_0", grow: 1, height: 30) {
                        chapter_tab (expedition, 0)
                    }
                    View (id: "fold_map_chapter_1", grow: 1, height: 30) {
                        chapter_tab (expedition, 1)
                    }
                    View (id: "fold_map_chapter_2", grow: 1, height: 30) {
                        chapter_tab (expedition, 2)
                    }
                    View (id: "fold_map_chapter_3", grow: 1, height: 30) {
                        chapter_tab (expedition, 3)
                    }
                    View (id: "fold_map_chapter_4", grow: 1, height: 30) {
                        chapter_tab (expedition, 4)
                    }
                    View (id: "fold_map_chapter_5", grow: 1, height: 30) {
                        chapter_tab (expedition, 5)
                    }
                }
                Text (
                    text: ${ CHAPTER_NAMES[usize::from(expedition.chapter())] },
                    capacity: 24,
                    id: "fold_map_chapter_name",
                    width: 418,
                    height: 22,
                    font_size: 14,
                    text_color: INK_RED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_MECHANICS[usize::from(expedition.chapter())] },
                    capacity: 64,
                    id: "fold_map_chapter_mechanic",
                    width: 418,
                    height: 16,
                    font_size: 11,
                    text_color: INK,
                    paragraph: ParagraphStyle::label()
                )
                Row (height: 60, gap: 7) [
                    RouteLine(BLUE),
                ] {
                    View (id: "fold_map_level_0", grow: 1, height: 60) {
                        map_level_button (game, expedition, 0)
                    }
                    View (id: "fold_map_level_1", grow: 1, height: 60) {
                        map_level_button (game, expedition, 1)
                    }
                    View (id: "fold_map_level_2", grow: 1, height: 60) {
                        map_level_button (game, expedition, 2)
                    }
                    View (id: "fold_map_level_3", grow: 1, height: 60) {
                        map_level_button (game, expedition, 3)
                    }
                    View (id: "fold_map_level_4", grow: 1, height: 60) {
                        map_level_button (game, expedition, 4)
                    }
                    View (id: "fold_map_level_5", grow: 1, height: 60) {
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
        Row (height: 26, gap: 11, align: AlignItems::Center) {
            View (frame: 26) [
                Emblem(icon, 0),
            ]
            Text (
                text: line,
                grow: 1,
                height: 22,
                font_size: 11,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
        }
    }
}
#[compose]
fn compose_rules_overlay(expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            id: "fold_rules",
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
                padding: 18,
                gap: 6
            ) [
                PanelPage,
            ] {
                Row (height: 32, align: AlignItems::Center) {
                    View (width: 32)
                    Text (
                        text: tr!(en : "FOLDING ARK · RULES", zh : "折叠方舟 · 规则"),
                        grow: 1,
                        height: 30,
                        font_size: 20,
                        text_color: INK_RED,
                        paragraph: ParagraphStyle::label()
                    )
                    Button (
                        "×",
                        size: ButtonSize::Compact,
                        frame: (32, 32),
                        font_size: 20,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: INK,
                        pressed_text_color: INK_RED
                    ) [
                        Keycap(2),
                    ] on Tap { expedition.close(); }
                }
                rule_line (
                    7,
                    tr!(
                        en : "Swipe, tap or use the arrows. Stand on one tile or lie across two.", zh :
                        "滑动、点格子或按方向键翻滚。直立占一格，平躺占两格。"
                    )
                )
                rule_line (
                    3,
                    tr!(
                        en : "Only cross thin ice lying down. A blocked roll costs no move.", zh :
                        "薄冰上只能平躺。会落水的一步不执行，也不计步数。"
                    )
                )
                rule_line (
                    9,
                    tr!(
                        en : "Roll over every gold seal to collect it.", zh :
                        "经过金色徽记即可收集，归港前记得收齐。"
                    )
                )
                rule_line (
                    5,
                    tr!(
                        en : "Stand on the round switch to raise or lower the bridge.", zh :
                        "直立压在开关上可以升降桥。平躺经过不会触发。"
                    )
                )
                rule_line (
                    4,
                    tr!(
                        en : "Dock upright on the blue ring with all the seals.", zh :
                        "收齐徽记后，直立停在光圈上即可归港。"
                    )
                )
                Text (
                    text: tr!(
                        en : "WASD roll · Z undo · R restart · H hint · Enter next", zh :
                        "WASD 翻滚 · Z 撤销 · R 重来 · H 提示 · Enter 继续"
                    ),
                    height: 16,
                    font_size: 10,
                    text_color: BLUE,
                    paragraph: ParagraphStyle::label_start()
                )
            }
        } on Tap { }
    }
}

#[compose]
fn compose_briefing_overlay(
    game: model!(FoldModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "fold_briefing",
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
                    id: "fold_briefing_title",
                    frame: (384, 26),
                    font_size: 14,
                    text_color: INK_RED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_MECHANICS[chapter_of(game.level_index())] },
                    capacity: 64,
                    id: "fold_briefing_mechanic",
                    frame: (384, 20),
                    font_size: 10,
                    text_color: INK,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_TIPS[chapter_of(game.level_index())][0] },
                    capacity: 72,
                    id: "fold_briefing_tip_0",
                    frame: (384, 19),
                    font_size: 11,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_TIPS[chapter_of(game.level_index())][1] },
                    capacity: 72,
                    id: "fold_briefing_tip_1",
                    frame: (384, 19),
                    font_size: 11,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Button (
                    text: START_CHAPTER,
                    size: ButtonSize::Compact,
                    frame: (190, 35),
                    font_size: 12,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    text_color: PAPER,
                    pressed_text_color: PAPER
                ) [
                    Keycap(6),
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
            height: 30,
            font_size: 13,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: INK,
            pressed_text_color: INK_RED
        ) [
            Keycap(2),
        ] on Tap { expedition.open(chapter * 6); }
    }
}

#[compose]
fn compose_summary_overlay(
    game: model!(FoldModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "fold_summary",
            visible: ${ expedition.panel() == ExpeditionPanel::Summary },
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 28,
                top: 25,
                frame: (424, 270),
                padding: 15,
                gap: 5
            ) [
                PanelPage,
            ] {
                Text (
                    text: tr!(en : "EXPEDITION LOG · FOLDING ARK", zh : "远征档案 · 折叠方舟"),
                    height: 25,
                    width: 378,
                    font_size: 17,
                    text_color: INK_RED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "All 36 levels done. Tap a chapter to play it again.", zh :
                        "36 关全部完成。点章节编号可以重新挑战。"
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
                    id: "fold_summary_line_0",
                    height: 17,
                    font_size: 10,
                    text_color: INK,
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
                    id: "fold_summary_line_1",
                    height: 17,
                    font_size: 10,
                    text_color: INK,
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
                    id: "fold_summary_line_2",
                    height: 17,
                    font_size: 10,
                    text_color: INK,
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
                    id: "fold_summary_line_3",
                    height: 17,
                    font_size: 10,
                    text_color: INK,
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
                    id: "fold_summary_line_4",
                    height: 17,
                    font_size: 10,
                    text_color: INK,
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
                    id: "fold_summary_line_5",
                    height: 17,
                    font_size: 10,
                    text_color: INK,
                    paragraph: ParagraphStyle::label_start()
                )
                Row (height: 30, width: 338, gap: 5) {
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
fn build_widgets(
    game: model!(FoldModel),
    expedition: model!(ExpeditionUiModel),
    hints: FoldHintService,
) {
    ui! {
        View (id: "fold_surface", frame: (480, 320), clip_children: true) [
            FoldSurface {
                game: game.clone(),
                expedition: expedition.clone(),
            },
            FoldTrack::default(),
            BoardMotion::default(),
            SwipeStart::default(),
            TouchAction::None,
        ] {
            View (
                id: "fold_board",
                left: panel_box().0,
                top: panel_box().1,
                frame: (panel_box().2, panel_box().3)
            ) [
                MapTarget {
                    game: game.clone(),
                    expedition: expedition.clone(),
                },
                TouchAction::None,
            ] on Tap(map_tap::callback())
            compose_header (game, expedition)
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
        &<FoldModel as crate::core::model::Model>::Handle,
        &<ExpeditionUiModel as crate::core::model::Model>::Handle,
    ),
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(PanelArt::open(include_bytes!("../assets/play/letter.mirx")));
    app.with_widgets([
        panel_render::view(),
        chart_tabs_render::view(),
        route_render::view(),
    ]);
    app.add_resource(BoardFrame::<FoldTrack>::default());
    app.add_system(sample_motion::system());
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/waves.mirx")));
    app.add_resource(Tiles::open(include_bytes!("../assets/play/ark.mirx"), 34));
    app.add_resource(super::render::PaperHull(Backdrop::open(include_bytes!(
        "../assets/play/ark_roll.mirx"
    ))));
    app.with_widgets([
        surface_render::view(),
        super::render::landing_render::view(),
        cap_render::view(),
        emblem_render::view(),
    ]);
    #[cfg(feature = "persistence")]
    install_persistence(app);
    let game = app.add_model(FoldModel::default()).finish();
    let expedition = app.add_model(ExpeditionUiModel::default()).finish();
    capture(&game, &expedition);
    install_expedition_motion(app, &expedition);
    app.add_system(direct_fold::system(game.clone(), expedition.clone()));
    let hints = FoldHintService::new();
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
    <FoldModel as crate::core::model::Model>::Handle,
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
    handles.expect("Fold models are captured during setup")
}
