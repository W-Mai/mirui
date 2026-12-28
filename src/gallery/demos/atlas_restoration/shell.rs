use super::geometry::{board_geometry_for_level, clue_line, clues_for_level};
use super::input::{
    keyboard, surface_drag_end, surface_drag_move, surface_drag_start, surface_tap,
};
use super::motion::{Exposure, expose};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{print_render, subject_render, surface_render, switch_render};
use super::state::{
    ChartSubject, PicturePrint, PictureSurface, PictureTrack, PlotSwitch, direct_picture, next,
    select_map_level,
};
use super::style::{APRICOT, BG, CELL, DONE, GRID, MUTED, TEXT};
use crate::core::i18n::Phrase;
use crate::gallery::play::art::{
    Backdrop, CLEAR, Emblem, Keycap, Tiles, cap_render, emblem_render,
};
use crate::gallery::play::art::{PanelArt, PanelPage, panel_render};
use crate::gallery::play::expeditions::{
    ChapterLine, ChapterTitle, ChartTabs, ExpeditionModal, ExpeditionPanel, ExpeditionUiModel,
    LevelNumber, LevelTile, MAP_FOOTER, MAP_TITLE, MapSummary, ResultStars, RouteLine,
    START_CHAPTER, chart_tabs_render, chinese, install_expedition_motion, picture_level,
    result_next, result_title, route_render,
};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::gallery::play::picture::{
    CHAPTER_MECHANICS, CHAPTER_NAMES, PictureMessage, PictureModel, PictureTool,
};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, TextAlign, TextVerticalAlign};
use crate::ui::{ComputedRect, IgnoreHitTest};
use core::fmt;

const ATLAS: Phrase = tr!(en: "ATLAS", zh: "幅");
const CLEARED: Phrase = tr!(en: "ATLAS RESTORED", zh: "图谱已复原");
const NEXT: Phrase = tr!(en: "Next →", zh: "下一幅 →");
const OVERLAY: Color = Color::rgba(4, 8, 22, 172);

struct ClueLabel {
    level: u8,
    row: bool,
    line: u8,
}

impl fmt::Display for ClueLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = picture_level(self.level).expect("validated Picture level");
        if self.line >= level.size() {
            return Ok(());
        }
        let mut clues = [0; 5];
        let len = clues_for_level(self.level, self.row, self.line, &mut clues);
        for (index, clue) in clues[..len].iter().enumerate() {
            if index != 0 {
                // Leave a clear break between runs, especially a pair of
                // single cells next to a ten-cell row.
                out.write_str(if self.row { "  " } else { "\n" })?;
            }
            write!(out, "{clue}")?;
        }
        Ok(())
    }
}

struct StatusLabel {
    message: PictureMessage,
    size: u8,
}

impl fmt::Display for StatusLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phrase = match self.message {
            PictureMessage::Ready => tr!(
                en: "Fill cells to match the numbers on the edges",
                zh: "按边上的数字填格子"
            ),
            PictureMessage::Observed => tr!(
                en: "Cells in a gold frame are given",
                zh: "金框格子是给定的，不能改"
            ),
            PictureMessage::Undone => tr!(en: "Stroke undone", zh: "已撤回上一笔"),
            PictureMessage::Hint(cell) => {
                let (row, column) = (cell / self.size + 1, cell % self.size + 1);
                return if chinese() {
                    write!(out, "已标出第 {row} 行第 {column} 列")
                } else {
                    write!(out, "Revealed row {row}, column {column}")
                };
            }
            PictureMessage::Checked(0) => tr!(en: "No mistakes so far", zh: "目前没有填错"),
            PictureMessage::Checked(errors) => {
                return match (chinese(), errors) {
                    (true, _) => write!(out, "有 {errors} 格填错了，已标出"),
                    (false, 1) => out.write_str("1 cell is wrong, now framed"),
                    (false, _) => write!(out, "{errors} cells are wrong, now framed"),
                };
            }
            PictureMessage::Complete => tr!(en: "Atlas restored", zh: "图谱已复原"),
        };
        out.write_str(phrase.get())
    }
}

/// The board size, and the hints taken if any.
struct Readout {
    size: u8,
    hints: u16,
}

impl fmt::Display for Readout {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}×{}", self.size, self.size)?;
        if self.hints != 0 {
            let hint = if chinese() { "提示" } else { "HINT" };
            write!(out, " · {hint} {}", self.hints)?;
        }
        Ok(())
    }
}

struct ResultStats {
    hints: u16,
    size: u8,
}

impl fmt::Display for ResultStats {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if chinese() {
            write!(out, "提示 {} 次 · {}×{}", self.hints, self.size, self.size)
        } else {
            write!(out, "Hints {} · {}×{}", self.hints, self.size, self.size)
        }
    }
}

fn level_size(level: u8) -> u8 {
    picture_level(level)
        .expect("validated Picture level")
        .size()
}

fn chapter_of(level: u8) -> usize {
    usize::from(level / 6).min(5)
}

fn chapter_name(level: u8) -> Phrase {
    CHAPTER_NAMES[chapter_of(level)]
}

fn cell_size(level: u8) -> i32 {
    board_geometry_for_level(level).cell
}

fn row_clue_left(level: u8) -> i32 {
    let geometry = board_geometry_for_level(level);
    geometry.x - geometry.row_clues
}

fn row_clue_width(level: u8) -> i32 {
    board_geometry_for_level(level).row_clues - 13
}

fn row_clue_top(level: u8, line: u8) -> i32 {
    let geometry = board_geometry_for_level(level);
    geometry.y + i32::from(line) * geometry.cell
}

fn column_clue_left(level: u8, line: u8) -> i32 {
    let geometry = board_geometry_for_level(level);
    geometry.x + i32::from(line) * geometry.cell
}

fn column_clue_top(level: u8) -> i32 {
    let geometry = board_geometry_for_level(level);
    geometry.y - geometry.column_clues
}

fn column_clue_height(level: u8) -> i32 {
    board_geometry_for_level(level).column_clues - 11
}

/// The clues and tools give way to an open panel or result, which would
/// otherwise sit over them.
fn playing(panel: ExpeditionPanel, modal: ExpeditionModal) -> bool {
    panel == ExpeditionPanel::None && modal == ExpeditionModal::None
}

fn clue_font(level: u8) -> u16 {
    if level_size(level) <= 6 { 17 } else { 11 }
}

/// The clues of a line that already matches them dim.
fn clue_color(matched: u32, bit: u32) -> Color {
    if matched & (1 << bit) != 0 {
        DONE
    } else {
        TEXT
    }
}

#[compose]
fn map_level_button(
    model: model!(PictureModel),
    expedition: model!(ExpeditionUiModel),
    slot: u8,
) -> Entity {
    ui! {
        View (grow: 1, height: 60) {
            if ${ expedition.chapter() * 6 + slot > model.unlocked() } {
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
                        Emblem(10, 0),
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
                            stars: model.progress().stars(expedition.chapter() * 6 + slot),
                            current: expedition.chapter() * 6 + slot == model.level_index(),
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
                    text_color: ${ if expedition.chapter() * 6 + slot == model.level_index() { APRICOT } else { TEXT } },
                    pressed_text_color: APRICOT
                ) [
                    Keycap(3),
                ] on Tap { select_map_level(&model, &expedition, slot); }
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
            pressed_color: Color::rgba(142, 197, 255, 100),
            text_color: TEXT,
            pressed_text_color: TEXT
        ) on Tap { expedition.select_chapter(chapter); }
    }
}

#[compose]
fn compose_header(model: model!(PictureModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Column (left: 338, top: 3, frame: (134, 48), gap: 7) {
            Row (height: 23, gap: 4, align: AlignItems::Center) {
                Text (
                    text: tr!(en : "ATLAS RESTORATION", zh : "星图修复局"),
                    id: "picture_title",
                    grow: 1,
                    height: 23,
                    font: TITLE_FACE,
                    font_size: if chinese() { 14 } else { 11 },
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${ format_args!("A{:02}", model.level_index() + 1) },
                    capacity: 4,
                    id: "picture_level",
                    width: 22,
                    height: 22,
                    font: TITLE_FACE,
                    font_size: 12,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_end()
                )
            }
            Row (height: 15, align: AlignItems::Center) {
                Text (
                    text: ${ chapter_name(model.level_index()) },
                    capacity: 24,
                    id: "picture_chapter",
                    grow: 1,
                    height: 14,
                    font_size: 10,
                    text_color: GRID,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        Readout {
                            size: level_size(model.level_index()),
                            hints: model.hints(),
                        }
                    },
                    capacity: 32,
                    id: "picture_progress",
                    height: 14,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label_end()
                )
            }
        }
    };
    ui! {
        Row (left: 262, top: 291, frame: (61, 26), gap: 5) {
            Button (
                "ⓘ",
                id: "picture_rules_button",
                width: 28,
                height: 26,
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT
            ) [
                Keycap(0),
            ] on Tap { expedition.open_rules(); }
            Button (
                "☰",
                id: "picture_map_button",
                width: 28,
                height: 26,
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT
            ) [
                Keycap(0),
            ] on Tap { expedition.open(model.level_index()); }
        }
    }
}

const ROWS: [&str; 10] = [
    "pic_row_0",
    "pic_row_1",
    "pic_row_2",
    "pic_row_3",
    "pic_row_4",
    "pic_row_5",
    "pic_row_6",
    "pic_row_7",
    "pic_row_8",
    "pic_row_9",
];
const COLUMNS: [&str; 10] = [
    "pic_col_0",
    "pic_col_1",
    "pic_col_2",
    "pic_col_3",
    "pic_col_4",
    "pic_col_5",
    "pic_col_6",
    "pic_col_7",
    "pic_col_8",
    "pic_col_9",
];

#[compose]
fn compose_clues(model: model!(PictureModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            left: 0,
            top: 0,
            frame: (327, 290),
            visible: ${ playing(expedition.panel(), model.modal()) }
        ) [
            IgnoreHitTest,
        ] {
            walk 0u8..10 with line {
                Text (
                    text: ${
                        ClueLabel {
                            level: model.level_index(),
                            row: true,
                            line,
                        }
                    },
                    capacity: 16,
                    id: ROWS[usize::from(line)],
                    visible: ${ line < level_size(model.level_index()) },
                    left: ${ row_clue_left(model.level_index()) },
                    top: ${ row_clue_top(model.level_index(), line) },
                    width: ${ row_clue_width(model.level_index()) },
                    height: ${ cell_size(model.level_index()) },
                    font: TITLE_FACE,
                    font_size: ${ clue_font(model.level_index()) },
                    text_color: ${ clue_color(model.matched_lines(), u32::from(line)) },
                    paragraph: ParagraphStyle::label_end()
                )
                Text (
                    text: ${
                        ClueLabel {
                            level: model.level_index(),
                            row: false,
                            line,
                        }
                    },
                    capacity: 16,
                    id: COLUMNS[usize::from(line)],
                    visible: ${ line < level_size(model.level_index()) },
                    left: ${ column_clue_left(model.level_index(), line) },
                    top: ${ column_clue_top(model.level_index()) },
                    width: ${ cell_size(model.level_index()) },
                    height: ${ column_clue_height(model.level_index()) },
                    font: TITLE_FACE,
                    font_size: ${ clue_font(model.level_index()) },
                    text_color: ${ clue_color(model.matched_lines(), u32::from(line) + 16) },
                    paragraph: ${
                        ParagraphStyle::default()
                            .with_align(TextAlign::Center)
                            .with_vertical_align(TextVerticalAlign::End)
                            .with_line_height(clue_line(level_size(model.level_index())))
                    }
                )
            }
        }
    }
}

#[compose]
fn compose_tools(model: model!(PictureModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Column (
            left: 338,
            top: 147,
            frame: (134, 167),
            gap: 9,
            visible: ${ playing(expedition.panel(), model.modal()) }
        ) {
            Button (
                text: tr!(en : "■ Fill", zh : "■ 填色"),
                id: "picture_fill",
                size: ButtonSize::Compact,
                height: 30,
                width: 134,
                font: TITLE_FACE,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT,
                pressed_text_color: TEXT
            ) [
                PlotSwitch {
                    model: model.clone(),
                    tool: PictureTool::Fill,
                },
            ] on Tap { model.set_tool(PictureTool::Fill); }
            Button (
                text: tr!(en : "× Mark", zh : "× 标空"),
                id: "picture_mark",
                size: ButtonSize::Compact,
                height: 30,
                width: 134,
                font: TITLE_FACE,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT,
                pressed_text_color: TEXT
            ) [
                PlotSwitch {
                    model: model.clone(),
                    tool: PictureTool::Mark,
                },
            ] on Tap { model.set_tool(PictureTool::Mark); }
            Row (height: 30, gap: 5) {
                Button (
                    text: "↺",
                    id: "picture_undo",
                    size: ButtonSize::Compact,
                    height: 30,
                    width: 36,
                    font_size: 20,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    text_color: ${ if model.history_len() > 0 { TEXT } else { MUTED } },
                    pressed_text_color: TEXT
                ) [
                    Keycap(0),
                ] on Tap { model.undo(); }
                Button (
                    text: "↻",
                    id: "picture_restart",
                    size: ButtonSize::Compact,
                    height: 30,
                    width: 36,
                    font_size: 20,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    text_color: TEXT,
                    pressed_text_color: TEXT
                ) [
                    Keycap(0),
                ] on Tap { model.restart(); }
                Button (
                    text: tr!(en : "? Hint", zh : "? 提示"),
                    id: "picture_hint",
                    size: ButtonSize::Compact,
                    height: 30,
                    grow: 1,
                    font_size: 10,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    text_color: TEXT,
                    pressed_text_color: TEXT
                ) [
                    Keycap(0),
                ] on Tap { model.reveal_hint(); }
            }
            Button (
                text: tr!(en : "Check", zh : "检查"),
                id: "picture_check",
                size: ButtonSize::Compact,
                height: 35,
                width: 134,
                font: TITLE_FACE,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BG,
                pressed_text_color: BG
            ) [
                Keycap(2),
            ] on Tap { model.check(); }
        }
    };
    ui! {
        Text (
            text: ${
                StatusLabel {
                    message: model.message(),
                    size: level_size(model.level_index()),
                }
            },
            capacity: 64,
            id: "picture_status",
            left: 6,
            top: 291,
            frame: (251, 26),
            font_size: 10,
            text_color: TEXT,
            paragraph: ParagraphStyle::default().with_vertical_align(TextVerticalAlign::Center)
        )
    }
}

#[compose]
fn compose_banner(model: model!(PictureModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        Row (
            id: "picture_banner",
            visible: ${ expedition.banner() && playing(expedition.panel(), model.modal()) },
            left: 6,
            top: 291,
            frame: (251, 27),
            gap: 6,
            align: AlignItems::Center,
            bg_color: BG
        ) [
            IgnoreHitTest,
        ] {
            Text (
                text: ${
                    LevelNumber {
                        level: model.level_index(),
                        unit: ATLAS,
                    }
                },
                capacity: 16,
                id: "picture_banner_title",
                font: TITLE_FACE,
                font_size: 14,
                text_color: TEXT,
                paragraph: ParagraphStyle::label()
            )
            Text (
                text: ${ chapter_name(model.level_index()) },
                capacity: 24,
                font_size: 10,
                text_color: GRID,
                paragraph: ParagraphStyle::label()
            )
        }
    }
}

#[compose]
fn compose_result_modal(
    model: model!(PictureModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "picture_result",
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY,
            visible: ${ model.modal() != ExpeditionModal::None }
        ) [
            TouchAction::None,
        ] {
            Column (
                left: 74,
                top: 54,
                frame: (332, 216),
                padding: 19,
                gap: 8,
                align: AlignItems::Center
            ) [
                PanelPage,
            ] {
                Text (
                    text: ${ result_title(model.modal(), model.level_index(), CLEARED) },
                    capacity: 24,
                    id: "picture_result_title",
                    frame: (280, 26),
                    font_size: 20,
                    text_color: APRICOT,
                    paragraph: ParagraphStyle::label()
                )
                Row (frame: (260, 42), justify: JustifyContent::Center, align: AlignItems::Center) [
                    PicturePrint {
                        model: model.clone(),
                    },
                ] {
                    View (id: "picture_result_stars", frame: (108, 34)) [
                        ResultStars::new(APRICOT, CELL),
                    ]
                }
                Text (
                    text: ${
                        ResultStats {
                            hints: model.hints(),
                            size: level_size(model.level_index()),
                        }
                    },
                    capacity: 32,
                    id: "picture_result_stats",
                    frame: (280, 18),
                    font_size: 12,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(en : "No hints earns ★★★", zh : "不用提示完成得 ★★★"),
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
                        pressed_text_color: TEXT
                    ) [
                        Keycap(0),
                    ] on Tap { model.restart(); }
                    Button (
                        text: tr!(en : "☰ Map", zh : "☰ 航图"),
                        size: ButtonSize::Compact,
                        grow: 1,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: TEXT,
                        pressed_text_color: TEXT
                    ) [
                        Keycap(0),
                    ] on Tap { expedition.open(model.level_index()); }
                    Button (
                        text: ${ result_next(model.modal(), NEXT) },
                        capacity: 20,
                        id: "picture_next",
                        size: ButtonSize::Compact,
                        grow: 1.3,
                        height: 34,
                        font_size: 10,
                        normal_color: CLEAR,
                        pressed_color: CLEAR,
                        text_color: TEXT,
                        pressed_text_color: TEXT
                    ) [
                        Keycap(1),
                    ] on Tap { next(&model, &expedition); }
                }
            }
        } on Tap { }
    }
}

#[compose]
fn compose_map_panel(model: model!(PictureModel), expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            id: "picture_map",
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY,
            visible: ${ expedition.panel() == ExpeditionPanel::Map }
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
                        text_color: TEXT,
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
                        pressed_text_color: TEXT
                    ) [
                        Keycap(0),
                    ] on Tap { expedition.close(); }
                }
                Text (
                    text: ${
                        MapSummary {
                            cleared: model.progress().completed_count(),
                            chapter: expedition.chapter(),
                        }
                    },
                    capacity: 48,
                    id: "picture_map_summary",
                    width: 418,
                    height: 14,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Row (height: 32, gap: 6) [
                    ChartTabs {
                        expedition: expedition.clone(),
                        selected: 1,
                        other: 0,
                    },
                ] {
                    View (id: "picture_map_chapter_0", grow: 1, height: 30) {
                        chapter_tab (expedition, 0)
                    }
                    View (id: "picture_map_chapter_1", grow: 1, height: 30) {
                        chapter_tab (expedition, 1)
                    }
                    View (id: "picture_map_chapter_2", grow: 1, height: 30) {
                        chapter_tab (expedition, 2)
                    }
                    View (id: "picture_map_chapter_3", grow: 1, height: 30) {
                        chapter_tab (expedition, 3)
                    }
                    View (id: "picture_map_chapter_4", grow: 1, height: 30) {
                        chapter_tab (expedition, 4)
                    }
                    View (id: "picture_map_chapter_5", grow: 1, height: 30) {
                        chapter_tab (expedition, 5)
                    }
                }
                Row (height: 48, align: AlignItems::Center, gap: 12) {
                    View (width: 18)
                    View (frame: (64, 48)) [
                        ChartSubject {
                            expedition: expedition.clone(),
                        },
                    ]
                    Column (grow: 1, gap: 2) {
                        Text (
                            text: ${ CHAPTER_NAMES[usize::from(expedition.chapter())] },
                            capacity: 32,
                            id: "picture_map_chapter_name",
                            height: 22,
                            font_size: 14,
                            text_color: TEXT,
                            paragraph: ParagraphStyle::label_start()
                        )
                        Text (
                            text: ${ CHAPTER_MECHANICS[usize::from(expedition.chapter())] },
                            capacity: 64,
                            id: "picture_map_chapter_mechanic",
                            height: 18,
                            font_size: 11,
                            text_color: GRID,
                            paragraph: ParagraphStyle::label_start()
                        )
                    }
                }
                Row (height: 60, gap: 7) [
                    RouteLine(GRID),
                ] {
                    View (id: "picture_map_level_0", grow: 1, height: 60) {
                        map_level_button (model, expedition, 0)
                    }
                    View (id: "picture_map_level_1", grow: 1, height: 60) {
                        map_level_button (model, expedition, 1)
                    }
                    View (id: "picture_map_level_2", grow: 1, height: 60) {
                        map_level_button (model, expedition, 2)
                    }
                    View (id: "picture_map_level_3", grow: 1, height: 60) {
                        map_level_button (model, expedition, 3)
                    }
                    View (id: "picture_map_level_4", grow: 1, height: 60) {
                        map_level_button (model, expedition, 4)
                    }
                    View (id: "picture_map_level_5", grow: 1, height: 60) {
                        map_level_button (model, expedition, 5)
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
        Row (height: 25, gap: 11, align: AlignItems::Center) {
            View (frame: 22) [
                Emblem(icon, 0),
            ]
            Text (
                text: line,
                grow: 1,
                height: 22,
                font_size: 11,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
        }
    }
}
#[compose]
fn compose_rules_panel(expedition: model!(ExpeditionUiModel)) -> Entity {
    ui! {
        View (
            id: "picture_rules",
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY,
            visible: ${ expedition.panel() == ExpeditionPanel::Rules }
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
                        text: tr!(en : "ATLAS RESTORATION · RULES", zh : "星图修复局 · 规则"),
                        grow: 1,
                        height: 30,
                        font_size: 20,
                        text_color: TEXT,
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
                        pressed_text_color: TEXT
                    ) [
                        Keycap(0),
                    ] on Tap { expedition.close(); }
                }
                rule_line (
                    4,
                    tr!(
                        en : "Each number is a run of filled cells in its row or column.", zh :
                        "边缘数字表示这一行或列中连续填色段的长度。"
                    )
                )
                Row (height: 26, gap: 3, align: AlignItems::Center) {
                    Text (
                        "2  1",
                        font: TITLE_FACE,
                        font_size: 14,
                        text_color: APRICOT,
                        frame: (32, 21),
                        paragraph: ParagraphStyle::label()
                    )
                    View (frame: 20) [
                        Emblem(5, 0),
                    ]
                    View (frame: 20) [
                        Emblem(5, 0),
                    ]
                    View (frame: 20) [
                        Emblem(6, 0),
                    ]
                    View (frame: 20) [
                        Emblem(5, 0),
                    ]
                    View (width: 4)
                    Text (
                        text: tr!(
                            en : "Fill two, skip at least one, then fill one.", zh :
                            "填两格，至少空一格，再填一格。"
                        ),
                        grow: 1,
                        height: 21,
                        font_size: 11,
                        text_color: TEXT,
                        paragraph: ParagraphStyle::label_start()
                    )
                }
                rule_line (
                    5,
                    tr!(
                        en : "Drag with Fill or Mark. Undo takes back the whole stroke.", zh :
                        "选填色或标空，按住拖动连着画。撤销会撤回一整笔。"
                    )
                )
                rule_line (
                    7,
                    tr!(
                        en : "Gold cells are fixed. You can leave empty cells unmarked.", zh :
                        "金框格子是给定的，不能修改。空格不必全部标叉。"
                    )
                )
                rule_line (
                    8,
                    tr!(
                        en : "Clues dim when matched. Check highlights wrong cells.", zh :
                        "一行填对后，它的数字不再高亮。检查会框出填错的格子。"
                    )
                )
                Text (
                    text: tr!(
                        en : "Arrows/WASD select · Space fill · X mark · Z undo · H hint · C check",
                        zh :
                        "方向键/WASD 选格 · 空格 填色 · X 标空 · Z 撤销 · H 提示 · C 检查"
                    ),
                    height: 18,
                    font_size: 10,
                    text_color: GRID,
                    paragraph: ParagraphStyle::label_start()
                )
            }
        } on Tap { }
    }
}

#[compose]
fn compose_briefing_panel(
    model: model!(PictureModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "picture_briefing",
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY,
            visible: ${ expedition.panel() == ExpeditionPanel::Briefing }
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
                            chapter: model.level_index() / 6,
                            name: chapter_name(model.level_index()),
                        }
                    },
                    capacity: 48,
                    id: "picture_briefing_title",
                    frame: (384, 26),
                    font_size: 16,
                    text_color: APRICOT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${ CHAPTER_MECHANICS[chapter_of(model.level_index())] },
                    capacity: 64,
                    id: "picture_briefing_mechanic",
                    frame: (384, 20),
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "Start with the rows and columns that have big numbers.", zh :
                        "数字大的行和列最好先填。"
                    ),
                    frame: (384, 19),
                    font_size: 11,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "Runs need a gap between them; gold-framed cells are given.", zh :
                        "两段之间至少空一格；金框格子是给定的。"
                    ),
                    frame: (384, 19),
                    font_size: 11,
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
                    text_color: TEXT,
                    pressed_text_color: TEXT
                ) [
                    Keycap(1),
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
            pressed_text_color: TEXT
        ) [
            Keycap(0),
        ] on Tap { expedition.open(chapter * 6); }
    }
}

#[compose]
fn compose_summary_panel(
    model: model!(PictureModel),
    expedition: model!(ExpeditionUiModel),
) -> Entity {
    ui! {
        View (
            id: "picture_summary",
            left: 0,
            top: 0,
            frame: (480, 320),
            bg_color: OVERLAY,
            visible: ${ expedition.panel() == ExpeditionPanel::Summary }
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
                    text: tr!(
                        en : "EXPEDITION LOG · ATLAS RESTORATION", zh :
                        "远征档案 · 星图修复局"
                    ),
                    height: 25,
                    width: 378,
                    font_size: 17,
                    text_color: APRICOT,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: tr!(
                        en : "All 36 atlases restored. Tap a chapter to play it again.", zh :
                        "36 幅图谱全部复原。点章节编号可以重新挑战。"
                    ),
                    height: 16,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: model.progress(),
                            chapter: 0,
                            name: CHAPTER_NAMES[0],
                        }
                    },
                    capacity: 48,
                    id: "picture_summary_line_0",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: model.progress(),
                            chapter: 1,
                            name: CHAPTER_NAMES[1],
                        }
                    },
                    capacity: 48,
                    id: "picture_summary_line_1",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: model.progress(),
                            chapter: 2,
                            name: CHAPTER_NAMES[2],
                        }
                    },
                    capacity: 48,
                    id: "picture_summary_line_2",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: model.progress(),
                            chapter: 3,
                            name: CHAPTER_NAMES[3],
                        }
                    },
                    capacity: 48,
                    id: "picture_summary_line_3",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: model.progress(),
                            chapter: 4,
                            name: CHAPTER_NAMES[4],
                        }
                    },
                    capacity: 48,
                    id: "picture_summary_line_4",
                    height: 17,
                    font_size: 10,
                    text_color: TEXT,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${
                        ChapterLine {
                            progress: model.progress(),
                            chapter: 5,
                            name: CHAPTER_NAMES[5],
                        }
                    },
                    capacity: 48,
                    id: "picture_summary_line_5",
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
fn build_widgets(model: model!(PictureModel), expedition: model!(ExpeditionUiModel)) {
    ui! {
        View (id: "picture_surface", frame: (480, 320), clip_children: true) [
            PictureSurface {
                model: model.clone(),
                expedition: expedition.clone(),
            },
            PictureTrack::default(),
            TouchAction::None,
        ] {
            compose_header (model, expedition)
            compose_clues (model, expedition)
            compose_tools (model, expedition)
            compose_banner (model, expedition)
            compose_result_modal (model, expedition)
            compose_map_panel (model, expedition)
            compose_rules_panel (expedition)
            compose_briefing_panel (model, expedition)
            compose_summary_panel (model, expedition)
        }
            on Tap(|event: event!(Tap), rows: query!(PictureSurface, optional ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.map(|rect| rect.0);
                surface_tap(surface, rect, event.x, event.y)
            })
            on DragStart(|event: event!(DragStart), rows: query!(PictureSurface, optional ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.map(|rect| rect.0);
                surface_drag_start(surface, rect, event.x, event.y)
            })
            on DragMove(|event: event!(DragMove), rows: query!(PictureSurface, optional ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.map(|rect| rect.0);
                surface_drag_move(surface, rect, event.x, event.y)
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(PictureSurface)| {
                let Some(surface) = rows.get(event.target) else {
                    return false;
                };
                surface_drag_end(surface, false)
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(PictureSurface)| {
                let Some(surface) = rows.get(event.target) else {
                    return false;
                };
                surface_drag_end(surface, true)
            })
    };
}

pub(super) fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(PanelArt::open(include_bytes!(
        "../assets/play/starchart.mirx"
    )));
    app.add_resource(Tiles::open(
        include_bytes!("../assets/play/plotter.mirx"),
        32,
    ));
    app.with_widgets([
        panel_render::view(),
        cap_render::view(),
        emblem_render::view(),
        switch_render::view(),
        subject_render::view(),
        chart_tabs_render::view(),
        route_render::view(),
    ]);
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/charts.mirx")));
    #[cfg(feature = "persistence")]
    install_persistence(app);
    let model = app.add_model(PictureModel::default()).finish();
    let expedition = app.add_model(ExpeditionUiModel::default()).finish();
    install_expedition_motion(app, &expedition);
    app.add_resource(Exposure::default());
    app.add_system(expose::system());
    app.add_system(direct_picture::system(model.clone(), expedition.clone()));
    app.on_event(
        Key::EVENT,
        keyboard::callback(model.clone(), expedition.clone()),
    );
    app.with_widgets([surface_render::view(), print_render::view()]);
    app.compose(parent, build_widgets(model, expedition));
}
