use super::input::{keyboard, post_tick_system};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{
    QUEUE_TOP, RailDamage, STATION_LEFT, modal_frame, modal_render, queue_slot_left, rail_damage,
    surface_render,
};
use super::state::{PostModalSurface, PostSurface};
use super::style::{
    ACCENT, BACKGROUND, BOARD, CONTROL, CONTROL_DISABLED, MISS, MUTED, STATION_COLORS, TEXT,
};
use crate::core::i18n::{Locale, Phrase, locale};
use crate::gallery::play::art::{Backdrop, Keycap, Tiles, cap_render};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::gallery::play::post::{
    MAIN_Y, PostModal, PostModel, SHIFT_COUNT, SHIFTS, STATION_Y, STATIONS, SWITCH_X,
};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, Text};
use core::fmt;

const STATION_LETTERS: [&str; 3] = ["A", "B", "C"];
/// The foot of the board, under the rails.
const FOOT_TOP: i32 = QUEUE_TOP + 2;

/// The one status line, at the foot of the board.
struct StatusLine {
    started: bool,
    finished: bool,
    running: bool,
    missed: u8,
    streak: u8,
}

impl fmt::Display for StatusLine {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (missed, streak) = (self.missed, self.streak);
        let missed_word = tr!(en: "missed", zh: "错投");
        let streak_word = tr!(en: "streak", zh: "连对");
        if !self.started {
            write!(
                output,
                "{}",
                tr!(en: "▶ to start · tap S1 S2 to switch", zh: "按 ▶ 开始 · 点 S1 S2 拨道岔")
            )
        } else if self.finished {
            let done = tr!(en: "Shift done", zh: "这一班送完了");
            write!(output, "{done} · {missed_word} {missed}")
        } else if self.running {
            write!(output, "{missed_word} {missed} · {streak_word} {streak}")
        } else {
            let paused = tr!(en: "Paused", zh: "已暂停");
            write!(
                output,
                "{paused} · {missed_word} {missed} · {streak_word} {streak}"
            )
        }
    }
}

fn run_label(running: bool) -> &'static str {
    if running { "Ⅱ" } else { "▶" }
}

fn speed_label(speed_x2: u8) -> &'static str {
    match speed_x2 {
        1 => "0.5×",
        3 => "1.5×",
        _ => "1×",
    }
}

fn destination_letter(destination: Option<u8>) -> &'static str {
    destination.map_or("", |station| STATION_LETTERS[usize::from(station)])
}

fn destination_color(destination: Option<u8>) -> Color {
    destination
        .map(|station| STATION_COLORS[usize::from(station)])
        .unwrap_or(TEXT)
}

fn control_color(active: bool, enabled: bool) -> Color {
    if active {
        ACCENT
    } else if enabled {
        CONTROL
    } else {
        CONTROL_DISABLED
    }
}

fn control_text_color(active: bool, enabled: bool) -> Color {
    if active {
        BACKGROUND
    } else if enabled {
        TEXT
    } else {
        Color::rgb(117, 130, 149)
    }
}

fn starred(mask: u8, shift: u8) -> bool {
    mask & (1 << shift) != 0
}

fn tile_text_color(current: bool, starred: bool) -> Color {
    if current {
        BACKGROUND
    } else if starred {
        STATION_COLORS[0]
    } else {
        TEXT
    }
}

struct ShiftLabel(u8);

impl fmt::Display for ShiftLabel {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            output,
            "{:02} {}",
            self.0 + 1,
            SHIFTS[usize::from(self.0)].name
        )
    }
}

/// A shift in the list: name, size and pace, then its star and best score.
struct ShiftTile {
    shift: u8,
    starred: bool,
    best: u16,
}

impl fmt::Display for ShiftTile {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shift = &SHIFTS[usize::from(self.shift)];
        let tenths = u32::from(shift.spawn_period) * 10 / 120;
        let (parcels, whole, tenth) = (shift.parcels.len(), tenths / 10, tenths % 10);
        writeln!(output, "{}", ShiftLabel(self.shift))?;
        match locale() {
            Locale::ZhCn => writeln!(output, "{parcels} 件 · 每 {whole}.{tenth} 秒")?,
            _ => writeln!(output, "{parcels} parcels · every {whole}.{tenth} s")?,
        }
        let star = if self.starred { "★" } else { "☆" };
        if self.best == 0 {
            output.write_str(star)
        } else {
            write!(
                output,
                "{star} {} {}",
                tr!(en: "best", zh: "最高"),
                self.best
            )
        }
    }
}

struct ModalTitle {
    modal: PostModal,
    shift: u8,
}

impl fmt::Display for ModalTitle {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.modal {
            PostModal::Shifts => write!(output, "{}", tr!(en: "Shifts", zh: "选择班次")),
            PostModal::Summary => write!(
                output,
                "{} {}",
                SHIFTS[usize::from(self.shift)].name,
                tr!(en: "done", zh: "完成")
            ),
            PostModal::Reset => write!(
                output,
                "{}",
                tr!(en: "Restart this shift?", zh: "重来这一班？")
            ),
            PostModal::None => Ok(()),
        }
    }
}

struct ModalSubtitle {
    modal: PostModal,
    missed: u8,
}

impl fmt::Display for ModalSubtitle {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let missed = self.missed;
        let phrase = match self.modal {
            PostModal::Shifts => tr!(
                en: "Sort every parcel right to earn ★.",
                zh: "全部送对，这一班得 ★。"
            ),
            PostModal::Summary if missed == 0 => {
                tr!(en: "All sorted right: ★ earned.", zh: "全部送对，得 ★。")
            }
            PostModal::Summary => {
                return match locale() {
                    Locale::ZhCn => write!(output, "错投 {missed} 件。全部送对才得 ★。"),
                    _ => write!(output, "{missed} sent astray. Sort all right for ★."),
                };
            }
            PostModal::Reset => tr!(
                en: "Sent parcels and score start over.",
                zh: "已送出的包裹和分数会清零。"
            ),
            PostModal::None => return Ok(()),
        };
        write!(output, "{phrase}")
    }
}

/// What a restart would throw away.
struct ShiftProgress {
    shift: u8,
    sent: u8,
    parcels: u8,
    score: u16,
}

impl fmt::Display for ShiftProgress {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            sent,
            parcels,
            score,
            ..
        } = *self;
        let name = SHIFTS[usize::from(self.shift)].name;
        match locale() {
            Locale::ZhCn => write!(output, "{name} · 已送 {sent} / {parcels} 件 · {score} 分"),
            _ => write!(output, "{name} · sent {sent}/{parcels} · {score} pts"),
        }
    }
}

/// The summary's best score, marked when this shift beat it.
struct BestLine {
    best: u16,
    new_best: bool,
}

impl fmt::Display for BestLine {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = if self.new_best {
            tr!(en: "New best", zh: "新高")
        } else {
            tr!(en: "Best", zh: "最高")
        };
        write!(output, "{label} {:04}", self.best)
    }
}

/// A count of parcels on the summary, right or astray.
struct ParcelCount {
    label: Phrase,
    count: u8,
}

impl fmt::Display for ParcelCount {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match locale() {
            Locale::ZhCn => write!(output, "{} {} 件", self.label, self.count),
            _ => write!(output, "{} {}", self.label, self.count),
        }
    }
}

/// The summary's way forward: the next shift, or the list after the last.
struct NextLabel(u8);

impl fmt::Display for NextLabel {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match SHIFTS.get(usize::from(self.0) + 1) {
            Some(next) => write!(
                output,
                "{} {} →",
                tr!(en: "Next:", zh: "下一班 ·"),
                next.name
            ),
            None => write!(output, "{}", tr!(en: "☰ Shifts", zh: "☰ 选班次")),
        }
    }
}

fn modal_top(modal: PostModal) -> i32 {
    modal_frame(modal).y.to_int()
}

#[compose]
fn compose_header(model: model!(PostModel)) -> Entity {
    ui! {
        Text (
            tr!(en : "POCKET POST", zh : "轨道邮局"),
            id: "post_title",
            left: 12,
            top: 6,
            frame: (92, 20),
            font: TITLE_FACE,
            font_size: 13,
            text_color: TEXT,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${ ShiftLabel(model.shift()) },
            capacity: 24,
            id: "post_shift",
            left: 112,
            top: 6,
            frame: (76, 20),
            font_size: 10,
            text_color: ACCENT,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${
                format_args!(
                    "{} {}/{}", tr!(en : "Sorted", zh : "送对"), model.delivered(), model
                    .parcel_count()
                )
            },
            capacity: 16,
            id: "post_sorted",
            left: 213,
            top: 6,
            frame: (80, 20),
            font_size: 10,
            text_color: MUTED,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Button (
            text: ${ run_label(model.running()) },
            capacity: 4,
            id: "post_run",
            left: 300,
            top: 2,
            frame: (36, 28),
            size: ButtonSize::Compact,
            font_size: 14,
            normal_color: ${ control_color(model.running() || !model.started(), true) },
            pressed_color: ACCENT,
            text_color: BACKGROUND,
            border_radius: 7
        ) [
            Keycap(10),
        ] on Tap { model.toggle_running(); }
    };
    ui! {
        Button (
            "＋",
            id: "post_send",
            left: 340,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: ${ control_color(false, model.can_send()) },
            pressed_color: ACCENT,
            text_color: ${ control_text_color(false, model.can_send()) },
            border_radius: 7
        ) [
            Keycap(11),
        ] on Tap { model.spawn_manual(); }
    };
    ui! {
        Button (
            text: ${ speed_label(model.speed_x2()) },
            capacity: 8,
            id: "post_speed",
            left: 372,
            top: 2,
            frame: (38, 28),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CONTROL,
            pressed_color: ACCENT,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 7
        ) [
            Keycap(11),
        ] on Tap { model.cycle_speed(); }
    };
    ui! {
        Button (
            "↻",
            id: "post_restart",
            left: 414,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CONTROL,
            pressed_color: ACCENT,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 7
        ) [
            Keycap(11),
        ] on Tap { model.open_reset(); }
    };
    ui! {
        Button (
            "☰",
            id: "post_shifts",
            left: 446,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CONTROL,
            pressed_color: ACCENT,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 7
        ) [
            Keycap(11),
        ] on Tap { model.open_shifts(); }
    }
}

#[compose]
fn station_labels(station: usize) -> Entity {
    let row = STATION_Y[station];
    ui! {
        Text (
            STATION_LETTERS[station],
            left: STATION_LEFT + 20,
            top: row + 6,
            frame: 14,
            font_size: 10,
            text_color: STATION_COLORS[station],
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            STATIONS[station],
            left: STATION_LEFT + 30,
            top: row + 6,
            frame: (56, 14),
            font_size: 10,
            text_color: MUTED,
            paragraph: ParagraphStyle::label_start()
        )
    }
}

#[compose]
fn compose_route_labels(model: model!(PostModel)) -> Entity {
    ui! {
        View (
            id: "post_route_labels",
            left: 0,
            top: 0,
            frame: (480, 320)
        ) {
            Text (
                tr!(en : "IN", zh : "入口"),
                left: 18,
                top: MAIN_Y + 19,
                frame: (30, 13),
                font_size: 10,
                text_color: ACCENT,
                paragraph: ParagraphStyle::label()
            )
            Text (
                "S1",
                left: SWITCH_X[0] - 14,
                top: MAIN_Y + 20,
                frame: (28, 14),
                font_size: 10,
                text_color: ACCENT,
                paragraph: ParagraphStyle::label()
            )
            Text (
                "S2",
                left: SWITCH_X[1] - 28,
                top: MAIN_Y + 20,
                frame: (28, 14),
                font_size: 10,
                text_color: ACCENT,
                paragraph: ParagraphStyle::label()
            )
            station_labels (0)
            station_labels (1)
            station_labels (2)
            Text (
                text: ${ format_args!("{}", model.arrivals() [0]) },
                capacity: 3,
                id: "post_station_0",
                left: STATION_LEFT + 82,
                top: STATION_Y[0] + 6,
                frame: (17, 14),
                font_size: 10,
                text_color: STATION_COLORS[0],
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ format_args!("{}", model.arrivals() [1]) },
                capacity: 3,
                id: "post_station_1",
                left: STATION_LEFT + 82,
                top: STATION_Y[1] + 6,
                frame: (17, 14),
                font_size: 10,
                text_color: STATION_COLORS[1],
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ format_args!("{}", model.arrivals() [2]) },
                capacity: 3,
                id: "post_station_2",
                left: STATION_LEFT + 82,
                top: STATION_Y[2] + 6,
                frame: (17, 14),
                font_size: 10,
                text_color: STATION_COLORS[2],
                paragraph: ParagraphStyle::label_end()
            )
        }
    }
}

#[compose]
fn compose_foot(model: model!(PostModel)) -> Entity {
    let queue_label = style!(
    top: FOOT_TOP,
    frame: (17, 14),
    paragraph: ParagraphStyle::label()
    );
    ui! {
        View (
            id: "post_foot",
            left: 0,
            top: 0,
            frame: (480, 320),
            font_size: 10
        ) {
            Text (
                tr!(en : "Next", zh : "待发"),
                left: 14,
                top: FOOT_TOP,
                frame: (34, 14),
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ destination_letter(model.queued_slots()[0]) },
                capacity: 1,
                id: "post_queue_0",
                visible: ${ model.queued_slots()[0].is_some() },
                style: queue_label.clone(),
                left: queue_slot_left(0) + 1,
                text_color: ${ destination_color(model.queued_slots()[0]) }
            )
            Text (
                text: ${ destination_letter(model.queued_slots()[1]) },
                capacity: 1,
                id: "post_queue_1",
                visible: ${ model.queued_slots()[1].is_some() },
                style: queue_label.clone(),
                left: queue_slot_left(1) + 1,
                text_color: ${ destination_color(model.queued_slots()[1]) }
            )
            Text (
                text: ${ destination_letter(model.queued_slots()[2]) },
                capacity: 1,
                id: "post_queue_2",
                visible: ${ model.queued_slots()[2].is_some() },
                style: queue_label.clone(),
                left: queue_slot_left(2) + 1,
                text_color: ${ destination_color(model.queued_slots()[2]) }
            )
            Text (
                text: ${ destination_letter(model.queued_slots()[3]) },
                capacity: 1,
                id: "post_queue_3",
                visible: ${ model.queued_slots()[3].is_some() },
                style: queue_label.clone(),
                left: queue_slot_left(3) + 1,
                text_color: ${ destination_color(model.queued_slots()[3]) }
            )
            Text (
                text: ${ destination_letter(model.queued_slots()[4]) },
                capacity: 1,
                id: "post_queue_4",
                visible: ${ model.queued_slots()[4].is_some() },
                style: queue_label,
                left: queue_slot_left(4) + 1,
                text_color: ${ destination_color(model.queued_slots()[4]) }
            )
            Text (
                text: ${
                    format_args!(
                        "{} {}/{}", tr!(en : "On rails", zh : "在途"), model.active_len(), model
                        .in_flight()
                    )
                },
                capacity: 16,
                id: "post_in_transit",
                left: 172,
                top: FOOT_TOP,
                frame: (76, 14),
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    StatusLine {
                        started: model.started(),
                        finished: model.finished(),
                        running: model.running(),
                        missed: model.missed(),
                        streak: model.streak(),
                    }
                },
                capacity: 48,
                id: "post_status",
                left: 252,
                top: FOOT_TOP,
                frame: (214, 14),
                text_color: ${ if model.missed() > 0 && model.started() { MISS } else { ACCENT } },
                paragraph: ParagraphStyle::label_end()
            )
        }
    }
}

#[compose]
pub(super) fn build_widgets(model: model!(PostModel)) {
    ui! {
        View (id: "post_surface", frame: (480, 320), clip_children: true) [
            PostSurface {
                model: model.clone(),
            },
            TouchAction::None,
            RailDamage::default(),
        ] {
            View (
                id: "post_page",
                left: 0,
                top: 0,
                frame: (480, 320),
                visible: ${ model.modal() == PostModal::None }
            ) {
                compose_header (model)
                compose_route_labels (model)
                compose_switches (model)
                compose_foot (model)
            }
            compose_modal (model)
        }
    };
}

/// The two switches are buttons over their discs on the board.
#[compose]
fn compose_switches(model: model!(PostModel)) -> Entity {
    ui! {
        View (
            id: "post_switches",
            left: 0,
            top: 0,
            frame: (480, 320)
        ) {
            Button (
                "",
                id: "post_switch_0",
                left: SWITCH_X[0] - 23,
                top: MAIN_Y - 23,
                frame: 46,
                size: ButtonSize::Custom,
                normal_color: Color::rgba(0, 0, 0, 0),
                pressed_color: Color::rgba(170, 208, 231, 56),
                border_radius: 23
            ) on Tap { model.toggle_switch(0); }
            Button (
                "",
                id: "post_switch_1",
                left: SWITCH_X[1] - 23,
                top: MAIN_Y - 23,
                frame: 46,
                size: ButtonSize::Custom,
                normal_color: Color::rgba(0, 0, 0, 0),
                pressed_color: Color::rgba(170, 208, 231, 56),
                border_radius: 23
            ) on Tap { model.toggle_switch(1); }
        }
    }
}

#[compose]
fn shift_tile(model: model!(PostModel), shift: u8, left: i32, top: i32) -> Entity {
    ui! {
        Button (
            text: ${
                ShiftTile {
                    shift,
                    starred: starred(model.starred(), shift),
                    best: model.best()[usize::from(shift)],
                }
            },
            capacity: 64,
            visible: ${ model.modal() == PostModal::Shifts },
            left: left,
            top: top,
            frame: (134, 90),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: ${ control_color(model.shift() == shift, true) },
            pressed_color: ACCENT,
            text_color: ${ tile_text_color(model.shift() == shift, starred(model.starred(), shift)) },
            border_radius: 7
        ) on Tap { model.load_shift(shift); }
    }
}

#[compose]
fn compose_shift_list(model: model!(PostModel)) -> Entity {
    ui! {
        View (
            id: "post_shift_list",
            left: 0,
            top: 0,
            frame: (480, 320),
            visible: ${ model.modal() == PostModal::Shifts }
        ) {
            Text (
                text: ${ format_args!("★ {} / {SHIFT_COUNT}", model.starred().count_ones()) },
                capacity: 12,
                id: "post_shift_stars",
                left: 330,
                top: 42,
                frame: (88, 18),
                font_size: 10,
                text_color: STATION_COLORS[0],
                paragraph: ParagraphStyle::label_end()
            )
            shift_tile (model, 0, 29, 82)
            shift_tile (model, 1, 172, 82)
            shift_tile (model, 2, 315, 82)
            shift_tile (model, 3, 29, 178)
            shift_tile (model, 4, 172, 178)
            shift_tile (model, 5, 315, 178)
            Text (
                tr!(
                    en : "Keys: A S switches · Space run · Enter next · R restart · Esc shifts",
                    zh :
                    "按键：A S 拨道岔 · 空格 开始 · 回车 下一班 · R 重来 · Esc 班次"
                ),
                id: "post_keys",
                left: 29,
                top: 274,
                frame: (420, 14),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
        }
    }
}

#[compose]
fn compose_summary(model: model!(PostModel)) -> Entity {
    ui! {
        Text (
            text: ${ format_args!("{:04}", model.score()) },
            capacity: 5,
            id: "post_summary_score",
            visible: ${ model.modal() == PostModal::Summary },
            left: 42,
            top: 119,
            frame: (175, 48),
            font_size: 35,
            text_color: ACCENT,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            tr!(en : "POINTS", zh : "得分"),
            id: "post_summary_points",
            visible: ${ model.modal() == PostModal::Summary },
            left: 44,
            top: 166,
            frame: (130, 14),
            font_size: 10,
            text_color: MUTED,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${
                BestLine {
                    best: model.current_best(),
                    new_best: model.new_best(),
                }
            },
            capacity: 24,
            id: "post_summary_best",
            visible: ${ model.modal() == PostModal::Summary },
            left: 44,
            top: 182,
            frame: (170, 15),
            font_size: 10,
            text_color: ${ if model.new_best() { ACCENT } else { MUTED } },
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${
                ParcelCount {
                    label: tr!(en : "Right", zh : "正确"),
                    count: model.delivered(),
                }
            },
            capacity: 20,
            id: "post_summary_correct",
            visible: ${ model.modal() == PostModal::Summary },
            left: 262,
            top: 121,
            frame: (134, 22),
            font_size: 20,
            text_color: STATION_COLORS[0],
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${
                ParcelCount {
                    label: tr!(en : "Astray", zh : "错投"),
                    count: model.missed(),
                }
            },
            capacity: 20,
            id: "post_summary_missed",
            visible: ${ model.modal() == PostModal::Summary },
            left: 262,
            top: 152,
            frame: (134, 16),
            font_size: 10,
            text_color: ${ if model.missed() > 0 { MISS } else { MUTED } },
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Button (
            id: "post_summary_again",
            visible: ${ model.modal() == PostModal::Summary },
            left: 29,
            top: 217,
            frame: (204, 34),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CONTROL,
            pressed_color: ACCENT,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 7
        ) [
            Text::label(tr!(en : "↻ Again", zh : "↻ 再来一次")),
        ] on Tap { model.restart(); }
    };
    ui! {
        Button (
            text: ${ NextLabel(model.shift()) },
            capacity: 32,
            id: "post_summary_next",
            visible: ${ model.modal() == PostModal::Summary },
            left: 245,
            top: 217,
            frame: (204, 34),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: ACCENT,
            pressed_color: ACCENT,
            text_color: BACKGROUND,
            border_radius: 7
        ) on Tap { model.next_shift(); }
    }
}

#[compose]
fn compose_reset(model: model!(PostModel)) -> Entity {
    ui! {
        Text (
            text: ${
                ShiftProgress {
                    shift: model.shift(),
                    sent: model.delivered() + model.missed(),
                    parcels: model.parcel_count(),
                    score: model.score(),
                }
            },
            capacity: 64,
            id: "post_reset_progress",
            visible: ${ model.modal() == PostModal::Reset },
            left: 29,
            top: 156,
            frame: (420, 18),
            font_size: 10,
            text_color: TEXT,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Button (
            id: "post_reset_cancel",
            visible: ${ model.modal() == PostModal::Reset },
            left: 29,
            top: 217,
            frame: (204, 34),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CONTROL,
            pressed_color: ACCENT,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 7
        ) [
            Text::label(tr!(en : "Keep going", zh : "继续这一班")),
        ] on Tap { model.close_modal(); }
    };
    ui! {
        Button (
            id: "post_reset_confirm",
            visible: ${ model.modal() == PostModal::Reset },
            left: 245,
            top: 217,
            frame: (204, 34),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: ACCENT,
            pressed_color: ACCENT,
            text_color: BACKGROUND,
            border_radius: 7
        ) [
            Text::label(tr!(en : "↻ Restart", zh : "↻ 重来")),
        ] on Tap { model.restart(); }
    }
}

#[compose]
fn compose_modal(model: model!(PostModel)) -> Entity {
    ui! {
        View (
            id: "post_modal",
            left: 0,
            top: 0,
            frame: (480, 320),
            clip_children: true,
            visible: ${ model.modal() != PostModal::None }
        ) [
            PostModalSurface {
                model: model.clone(),
            },
            TouchAction::None,
        ] {
            Text (
                text: ${
                    ModalTitle {
                        modal: model.modal(),
                        shift: model.shift(),
                    }
                },
                capacity: 32,
                id: "post_modal_title",
                left: 29,
                top: ${ modal_top(model.modal()) + 11 },
                frame: (290, 22),
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    ModalSubtitle {
                        modal: model.modal(),
                        missed: model.missed(),
                    }
                },
                capacity: 64,
                id: "post_modal_subtitle",
                left: 29,
                top: ${ modal_top(model.modal()) + 33 },
                frame: (390, 15),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                "×",
                id: "post_modal_close",
                left: 428,
                top: ${ modal_top(model.modal()) + 8 },
                frame: 24,
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CONTROL,
                pressed_color: ACCENT,
                pressed_text_color: BOARD,
                text_color: TEXT,
                border_radius: 6
            ) on Tap { model.close_modal(); }
            compose_shift_list (model)
            compose_summary (model)
            compose_reset (model)
        } on Tap { }
    }
}

pub(super) fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/cirrus.mirx")));
    app.add_resource(Tiles::open(
        include_bytes!("../assets/play/havens.mirx"),
        68,
    ));
    app.add_resource(super::render::Carriage {
        cars: Tiles::open(include_bytes!("../assets/play/airmail.mirx"), 36),
        box_wings: Tiles::open(include_bytes!("../assets/play/airbox.mirx"), 56),
    });
    app.with_widget(cap_render::view());
    #[cfg(feature = "persistence")]
    install_persistence(app);
    app.with_widget(surface_render::view())
        .with_widget(modal_render::view());
    let model = app.add_model(PostModel::default()).finish();
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    app.add_system(post_tick_system::system(model.clone()))
        .add_system(rail_damage::system());
    app.compose(parent, build_widgets(model));
}
