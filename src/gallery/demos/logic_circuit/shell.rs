use super::input::{
    circuit_tick_system, keyboard, surface_drag_end, surface_drag_move, surface_drag_start,
    surface_tap,
};
use super::keys::{BenchKey, Face, key_render};
use super::motion::{Contact, snap_plug};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{large_gate, modal_render, pad_top, surface_render, trace_base};
use super::state::{CircuitModalSurface, CircuitSurface};
use super::style::{
    ACCENT, BACKGROUND, GREEN, INK, LIVE_TOP, MUTED, OUTPUT_PAD, PAD_HEIGHT, PAD_LEFT, PAD_WIDTH,
    PRIMARY_TOP, RED, SCAN_TOP, SIDE_LEFT, SIDE_WIDTH, TOOLS_TOP, TRUTH_TOP, live_step, truth_font,
    truth_step,
};
use crate::core::i18n::{Locale, Phrase, locale};
use crate::gallery::play::art::{Backdrop, CLEAR, Keycap, PanelArt, Tiles, cap_render};
use crate::gallery::play::circuit::{
    CircuitError, CircuitGate, CircuitModal, CircuitModel, CircuitPage, Controls, Evaluation,
    GateKind, GateSet, MAX_GATES, SET_SIZE, SignalSource, TASK_COUNT, TASKS, TraceSample, TruthRow,
    VerifyResult,
};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::ComputedRect;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, TextAlign};
use core::fmt;

const TITLE: Phrase = tr!(en: "LOGIC BENCH", zh: "逻辑电路台");
const HELP: Phrase = tr!(
    en: "Drag a wire or tap output then input\nUnwire: tap a wired input\nEdit: tap the selected gate; － removes it\nDrag gates to move them; tap A B C to flip them\nEvery row must pass; fewer gates earn more stars\nKeys: 1 2 3 flip inputs · Z undo · Enter check",
    zh: "连线：从输出端拖到输入端，也可先点输出再点输入\n拆线：点已接线的输入端\n改门：再点一下选中的门；－ 删除它\n门可以拖动；点 A B C 切换 0 和 1\n每一行都对才算通过，门越少星越多\n按键：1 2 3 切换输入 · Z 撤销 · 回车 验证"
);

/// A column of a table: one value per line from the top.
fn column_style(align: TextAlign) -> ParagraphStyle {
    ParagraphStyle::default().with_align(align)
}

fn chinese() -> bool {
    locale() == Locale::ZhCn
}

fn control_text_color(enabled: bool) -> Color {
    if enabled { BACKGROUND } else { MUTED }
}

/// The stars of a task, the earned ones filled: `★★☆`.
struct StarRow(u8);

impl fmt::Display for StarRow {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for star in 0..3 {
            out.write_str(if star < self.0 { "★" } else { "☆" })?;
        }
        Ok(())
    }
}

/// "NAND only" for a task that limits the gate kinds; nothing otherwise.
struct OnlyGates(GateSet);

impl fmt::Display for OnlyGates {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_all() {
            return Ok(());
        }
        let locale = locale();
        let zh = locale == Locale::ZhCn;
        if zh {
            out.write_str("只用")?;
        }
        let kinds = GateKind::ALL
            .into_iter()
            .filter(|kind| self.0.contains(*kind));
        for (index, kind) in kinds.enumerate() {
            if index > 0 {
                out.write_str(if zh { "、" } else { "/" })?;
            }
            out.write_str(kind.label().pick(locale))?;
        }
        if !zh {
            out.write_str(" only")?;
        }
        Ok(())
    }
}

/// `☰ 02 · Both On ★★☆` on the task button.
struct TaskLabel {
    task: u8,
    stars: u8,
}

impl fmt::Display for TaskLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "☰ {:02} · {}",
            self.task + 1,
            TASKS[usize::from(self.task)].name
        )?;
        if self.stars > 0 {
            write!(out, " {}", StarRow(self.stars))?;
        }
        Ok(())
    }
}

struct InputLabel {
    index: u8,
    on: bool,
}

impl fmt::Display for InputLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{} {}",
            char::from(b'A' + self.index),
            u8::from(self.on)
        )
    }
}

struct GateLabel(Option<CircuitGate>);

impl fmt::Display for GateLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(gate) = self.0 {
            write!(out, "G{}\n{}", gate.id, gate.kind.label())
        } else {
            Ok(())
        }
    }
}

struct OutputLabel(Evaluation);

impl fmt::Display for OutputLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.complete {
            write!(out, "Y {}", u8::from(self.0.value))
        } else {
            out.write_str("Y ?")
        }
    }
}

/// Input bits of a row, A first: `0 1 0`.
struct Bits {
    inputs: u8,
    count: u8,
}

impl fmt::Display for Bits {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for index in 0..self.count {
            if index > 0 {
                out.write_str(" ")?;
            }
            write!(out, "{}", u8::from(self.inputs & (1 << index) != 0))?;
        }
        Ok(())
    }
}

/// Named input bits of a row: `A=1 B=0`.
struct NamedBits {
    inputs: u8,
    count: u8,
}

impl fmt::Display for NamedBits {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for index in 0..self.count {
            if index > 0 {
                out.write_str(" ")?;
            }
            write!(
                out,
                "{}={}",
                char::from(b'A' + index),
                u8::from(self.inputs & (1 << index) != 0)
            )?;
        }
        Ok(())
    }
}

/// The input names over a column of bits: `A B C`.
struct InputNames(u8);

impl fmt::Display for InputNames {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for index in 0..self.0 {
            if index > 0 {
                out.write_str(" ")?;
            }
            write!(out, "{}", char::from(b'A' + index))?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Column {
    /// Every input bit of the row.
    Bits(u8),
    /// One input bit.
    Input(u8),
    Expected,
    Actual,
    Verdict,
}

/// One column of a truth table, a value per line.
struct TableColumn {
    rows: [Option<TruthRow>; 8],
    column: Column,
}

impl fmt::Display for TableColumn {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, row) in self.rows.iter().flatten().enumerate() {
            if index > 0 {
                out.write_str("\n")?;
            }
            match self.column {
                Column::Bits(count) => write!(
                    out,
                    "{}",
                    Bits {
                        inputs: row.inputs,
                        count,
                    }
                )?,
                Column::Input(bit) => {
                    write!(out, "{}", u8::from(row.inputs & (1 << bit) != 0))?;
                }
                Column::Expected => write!(out, "{}", u8::from(row.expected))?,
                Column::Actual if row.complete => write!(out, "{}", u8::from(row.actual))?,
                Column::Actual => out.write_str("?")?,
                Column::Verdict if row.passes() => {
                    write!(out, "{}", tr!(en: "PASS", zh: "通过"))?;
                }
                Column::Verdict => write!(out, "{}", tr!(en: "FAIL", zh: "未过"))?,
            }
        }
        Ok(())
    }
}

struct TruthRows(u8);

impl fmt::Display for TruthRows {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if chinese() {
            write!(out, "真值表 · {} 行", 1 << self.0)
        } else {
            write!(out, "TRUTH TABLE · {} ROWS", 1 << self.0)
        }
    }
}

struct LastSample {
    sample: Option<TraceSample>,
    count: u8,
}

impl fmt::Display for LastSample {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(sample) = self.sample else {
            return Ok(());
        };
        write!(
            out,
            "{} → {}",
            Bits {
                inputs: sample.inputs,
                count: self.count,
            },
            match sample.output {
                Some(true) => '1',
                Some(false) => '0',
                None => '?',
            }
        )
    }
}

struct SampleHeader(u8);

impl fmt::Display for SampleHeader {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} → Y", InputNames(self.0))
    }
}

/// `Gates 2 · par 2`: the gates on the board and the fewest for three stars.
struct GatesLine {
    gates: u8,
    par: u8,
}

impl fmt::Display for GatesLine {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if chinese() {
            write!(out, "门数 {} · 最少 {}", self.gates, self.par)
        } else {
            write!(out, "Gates {} · par {}", self.gates, self.par)
        }
    }
}

/// Reflect what remains after each connection, including leads plugged in reverse order.
fn wiring_tip(
    task: u8,
    pending: SignalSource,
    gates: [Option<CircuitGate>; MAX_GATES],
    output: SignalSource,
    rows: [Option<TruthRow>; 8],
) -> Phrase {
    let has_lead = pending != SignalSource::None;
    if !has_lead && rows.iter().flatten().all(|row| row.passes()) {
        return tr!(en: "Every row matches. Tap Check to finish the task.", zh: "每一行都对了，点右下角完成验证。");
    }
    if task == 0 {
        if let Some(gate) = gates.iter().flatten().find(|g| g.kind == GateKind::Not) {
            let source = SignalSource::Gate(gate.id);
            if pending == source && output != source {
                return tr!(en: "Tap the left dot of Y to finish the wire.", zh: "点 Y 左侧的圆点，接上非门的输出。");
            }
            if pending == SignalSource::Input(0) && gate.a != pending {
                return tr!(en: "Tap the left dot of NOT to connect A.", zh: "点非门左侧的圆点，接入 A。");
            }
            if !has_lead {
                if gate.a == SignalSource::Input(0) {
                    return tr!(en: "Tap the right dot of NOT, then the left dot of Y.", zh: "点非门右侧的圆点，再点 Y 左侧的圆点。");
                }
                if output == source {
                    return tr!(en: "Connect A to the left dot of NOT.", zh: "把 A 接到非门左侧的圆点。");
                }
            }
        } else if !has_lead {
            return tr!(en:"Add a NOT gate to invert A.",zh:"先加一个非门，把 A 取反。");
        }
    }
    if has_lead {
        return tr!(en: "Tap an input to finish the wire", zh: "点一个输入端完成接线");
    }
    TASKS[usize::from(task)].hint
}

struct StatusLine {
    page: CircuitPage,
    notice: Option<CircuitError>,
    verify: Option<VerifyResult>,
    pending: bool,
    allowed: GateSet,
    count: u8,
    tip: Phrase,
}

impl fmt::Display for StatusLine {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(notice) = self.notice {
            let words = match notice {
                CircuitError::Cycle => tr!(en: "That wire would close a loop", zh: "不能接成回路"),
                CircuitError::Duplicate => {
                    tr!(en: "This pin already carries that signal", zh: "这里已经接着这个信号")
                }
                CircuitError::Full => {
                    tr!(en: "Six gates at most: remove one first", zh: "最多 6 个门，先删掉一个")
                }
                CircuitError::Overlap => {
                    tr!(en: "No room: drag a gate aside first", zh: "没有空位，先拖开一个门")
                }
                CircuitError::NotAllowed => {
                    return write!(
                        out,
                        "{}{}",
                        tr!(en: "This task: ", zh: "本题"),
                        OnlyGates(self.allowed)
                    );
                }
                CircuitError::InvalidGate => {
                    tr!(en: "Tap a gate to select it first", zh: "先点一个门选中它")
                }
                CircuitError::InvalidSource | CircuitError::InvalidInput => {
                    tr!(en: "Tap an output, then an input", zh: "先点输出端，再点输入端")
                }
            };
            return write!(out, "{words}");
        }
        if self.pending {
            return write!(out, "{}", self.tip);
        }
        if let Some(result) = self.verify {
            if result.won {
                return if chinese() {
                    write!(out, "★ 全部 {} 行通过", result.total)
                } else {
                    write!(out, "★ All {} rows pass", result.total)
                };
            }
            if !result.wired {
                return write!(out, "{}", tr!(en: "Y is not wired yet", zh: "Y 还没接线"));
            }
            let Some(row) = result.failure.filter(|row| row.complete) else {
                return write!(
                    out,
                    "{}",
                    tr!(en: "A gate input is still open", zh: "有门的输入端空着")
                );
            };
            let bits = NamedBits {
                inputs: row.inputs,
                count: self.count,
            };
            let expected = u8::from(row.expected);
            return if chinese() {
                write!(
                    out,
                    "{}/{} 行通过 · {} 时 Y 应为 {}",
                    result.passed, result.total, bits, expected
                )
            } else {
                write!(
                    out,
                    "{}/{} rows pass · at {}, Y should be {}",
                    result.passed, result.total, bits, expected
                )
            };
        }
        write!(
            out,
            "{}",
            match self.page {
                CircuitPage::Wire => self.tip,
                CircuitPage::Trace =>
                    tr!(en: "Step through the rows or scan them in a loop. A dashed line means Y is open.",zh:"单步记录一行，扫描自动循环。虚线表示输出未接通。"),
                CircuitPage::Truth =>
                    tr!(en: "Tap a row or flip a switch to check the output.",zh:"点一行或点右侧开关，检查不同输入的输出。"),
            }
        )
    }
}

fn status_color(notice: Option<CircuitError>, verify: Option<VerifyResult>) -> Color {
    match (notice, verify) {
        (Some(_), _) => RED,
        (None, Some(result)) if result.won => GREEN,
        (None, Some(_)) => INK,
        (None, None) => MUTED,
    }
}

fn gate_left(positions: [Option<(i16, i16)>; MAX_GATES], index: usize) -> i32 {
    positions[index].map_or(0, |(x, _)| i32::from(x) - 31)
}

fn gate_top(positions: [Option<(i16, i16)>; MAX_GATES], index: usize, count: u8) -> i32 {
    positions[index].map_or(0, |(_, y)| {
        i32::from(y) - if large_gate(y, count) { 27 } else { 13 }
    })
}

fn gate_leading(positions: [Option<(i16, i16)>; MAX_GATES], index: usize, count: u8) -> i32 {
    if positions[index].is_some_and(|(_, y)| large_gate(y, count)) {
        43
    } else {
        13
    }
}

fn table_top(inputs: u8) -> i32 {
    LIVE_TOP + (live_step(inputs) - i32::from(table_font(inputs))) / 2
}

fn table_font(count: u8) -> u16 {
    match count {
        1 => 18,
        2 => 14,
        _ => 10,
    }
}

fn gate_color(gate: Option<CircuitGate>, selected: u8) -> Color {
    if gate.is_some_and(|gate| gate.id == selected) {
        ACCENT
    } else {
        INK
    }
}

fn trace_label_top(index: usize, input_count: u8) -> i32 {
    let channel = if index == 3 {
        usize::from(input_count)
    } else {
        index
    };
    let n = usize::from(input_count) + 1;
    trace_base(channel, n) + 65 / (n as i32) - 7
}

struct AddLabel(Option<GateKind>);

impl fmt::Display for AddLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(kind) => write!(out, "＋ {}", kind.label()),
            None => write!(out, "＋ {}", tr!(en: "Gate", zh: "门")),
        }
    }
}

/// The main button: check the board, then move on.
struct PrimaryLabel(Controls);

impl fmt::Display for PrimaryLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.0.won {
            write!(out, "{}", tr!(en: "☑ Check", zh: "☑ 验证"))
        } else {
            write!(out, "{}", NextLabel(self.0.last_task))
        }
    }
}

struct NextLabel(bool);

impl fmt::Display for NextLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = if self.0 {
            tr!(en: "Tasks", zh: "选题")
        } else {
            tr!(en: "Next →", zh: "下一题 →")
        };
        write!(out, "{words}")
    }
}

struct ScanLabel(bool);

impl fmt::Display for ScanLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = if self.0 {
            tr!(en: "Ⅱ Pause", zh: "Ⅱ 暂停")
        } else {
            tr!(en: "▶ Scan", zh: "▶ 扫描")
        };
        write!(out, "{words}")
    }
}

struct TraceMode(bool);

impl fmt::Display for TraceMode {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = if self.0 {
            tr!(en: "AUTO ▶", zh: "自动 ▶")
        } else {
            tr!(en: "STEP", zh: "单步")
        };
        write!(out, "{words}")
    }
}

struct ModalTitle {
    modal: CircuitModal,
    selected: u8,
}

impl fmt::Display for ModalTitle {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.modal {
            CircuitModal::None | CircuitModal::Result => Ok(()),
            CircuitModal::Tasks => write!(out, "{}", tr!(en: "Choose a task", zh: "选择任务")),
            CircuitModal::GateTypes { adding: true } => {
                write!(out, "{}", tr!(en: "Add a gate", zh: "添加逻辑门"))
            }
            CircuitModal::GateTypes { adding: false } => {
                write!(out, "{} G{}", tr!(en: "Edit", zh: "修改"), self.selected)
            }
            CircuitModal::Help => write!(out, "{}", tr!(en: "How to play", zh: "操作说明")),
        }
    }
}

struct ModalSubtitle {
    modal: CircuitModal,
    allowed: GateSet,
    free: u8,
}

impl fmt::Display for ModalSubtitle {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CircuitModal::GateTypes { adding } = self.modal else {
            return Ok(());
        };
        if !self.allowed.is_all() {
            write!(out, "{}", OnlyGates(self.allowed))?;
            if adding {
                out.write_str(" · ")?;
            }
        }
        if adding {
            if chinese() {
                write!(out, "还能再放 {} 个", self.free)?;
            } else {
                write!(out, "room for {} more", self.free)?;
            }
        }
        Ok(())
    }
}

struct ModalButtonLabel {
    modal: CircuitModal,
    index: usize,
}

impl fmt::Display for ModalButtonLabel {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = match self.modal {
            CircuitModal::GateTypes { .. } if self.index < GateKind::ALL.len() => {
                GateKind::ALL[self.index].label()
            }
            CircuitModal::GateTypes { adding: false } if self.index == 5 => {
                tr!(en: "Delete", zh: "删除")
            }
            CircuitModal::Help if self.index == 3 => tr!(en: "Restart", zh: "重新开始"),
            CircuitModal::Help if self.index == 4 => tr!(en: "Solution", zh: "参考解"),
            CircuitModal::Help if self.index == 5 => tr!(en: "Got it", zh: "明白了"),
            _ => return Ok(()),
        };
        write!(out, "{words}")
    }
}

fn modal_button_visible(modal: CircuitModal, index: usize) -> bool {
    match modal {
        CircuitModal::GateTypes { adding } => {
            index < GateKind::ALL.len() || (!adding && index == 5)
        }
        CircuitModal::Help => index >= 3,
        CircuitModal::Tasks | CircuitModal::None | CircuitModal::Result => false,
    }
}

fn is_gate(modal: CircuitModal, index: usize) -> bool {
    matches!(modal, CircuitModal::GateTypes { .. }) && index < GateKind::ALL.len()
}

fn selected_kind(gates: [Option<CircuitGate>; MAX_GATES], selected: u8) -> Option<GateKind> {
    gates
        .into_iter()
        .flatten()
        .find(|gate| gate.id == selected)
        .map(|gate| gate.kind)
}

/// The gate's current kind while editing it, and the close button of help.
fn modal_button_active(modal: CircuitModal, index: usize, kind: Option<GateKind>) -> bool {
    match modal {
        CircuitModal::GateTypes { adding: false } => {
            index < GateKind::ALL.len() && kind == Some(GateKind::ALL[index])
        }
        CircuitModal::Help => index == 5,
        _ => false,
    }
}

fn modal_button_enabled(modal: CircuitModal, index: usize, allowed: GateSet) -> bool {
    !matches!(modal, CircuitModal::GateTypes { .. })
        || index >= GateKind::ALL.len()
        || allowed.contains(GateKind::ALL[index])
}

fn modal_button_text_color(
    modal: CircuitModal,
    index: usize,
    allowed: GateSet,
    kind: Option<GateKind>,
) -> Color {
    if modal_button_active(modal, index, kind) {
        BACKGROUND
    } else if !modal_button_enabled(modal, index, allowed) {
        MUTED
    } else if matches!(modal, CircuitModal::GateTypes { adding: false }) && index == 5 {
        RED
    } else {
        INK
    }
}

const TASK_NUMBERS: [&str; TASK_COUNT] = [
    "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12",
];

/// The rows of the task picker, one set each.
const SET_NAMES: [Phrase; 3] = [
    tr!(en: "Basics", zh: "入门"),
    tr!(en: "NAND only", zh: "只用与非门"),
    tr!(en: "3 inputs", zh: "三输入"),
];

fn tile_left(task: u8) -> i32 {
    101 + (i32::from(task) % SET_SIZE as i32) * 86
}

fn tile_top(task: u8) -> i32 {
    79 + (i32::from(task) / SET_SIZE as i32) * 61
}

/// `★ 7 / 36`: the stars of every task together.
struct TotalStars([u8; TASK_COUNT]);

impl fmt::Display for TotalStars {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let earned: u32 = self.0.iter().map(|stars| u32::from(*stars)).sum();
        write!(out, "★ {} / {}", earned, TASK_COUNT * 3)
    }
}

struct ResultTitle(u8);

impl fmt::Display for ResultTitle {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if chinese() {
            write!(out, "任务 {:02} 通过", self.0 + 1)
        } else {
            write!(out, "Task {:02} passed", self.0 + 1)
        }
    }
}

/// Under the stars: the gates used, and the fewest when stars were missed.
struct ResultLine {
    gates: u8,
    par: u8,
    stars: u8,
}

impl fmt::Display for ResultLine {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let plural = if self.gates == 1 { "" } else { "s" };
        match (chinese(), self.stars == 3) {
            (true, true) => write!(out, "用了 {} 个门 · 三星", self.gates),
            (true, false) => write!(out, "用了 {} 个门 · 最少 {} 个", self.gates, self.par),
            (false, true) => write!(out, "{} gate{plural} · full marks", self.gates),
            (false, false) => write!(out, "{} gate{plural} · par is {}", self.gates, self.par),
        }
    }
}

#[compose]
fn compose_header(model: model!(CircuitModel)) -> Entity {
    ui! {
        Text (
            TITLE,
            left: 8,
            top: 4,
            frame: (76, 18),
            font: TITLE_FACE,
            font_size: if locale() == Locale::ZhCn { 14 } else { 10 },
            text_color: BACKGROUND,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Button (
            tr!(en : "Wire", zh : "布线"),
            id: "circuit_tab_wire",
            left: 88,
            top: 1,
            frame: (42, 24),
            size: ButtonSize::Compact,
            font_size: 11,
            normal_color: ${ if model.page() == CircuitPage::Wire { ACCENT } else { INK } },
            pressed_color: ACCENT,
            pressed_text_color: BACKGROUND,
            text_color: BACKGROUND,
            border_radius: 5
        ) on Tap { model.set_page(CircuitPage::Wire); }
    };
    ui! {
        Button (
            tr!(en : "Truth", zh : "真值"),
            id: "circuit_tab_truth",
            left: 132,
            top: 1,
            frame: (42, 24),
            size: ButtonSize::Compact,
            font_size: 11,
            normal_color: ${ if model.page() == CircuitPage::Truth { ACCENT } else { INK } },
            pressed_color: ACCENT,
            pressed_text_color: BACKGROUND,
            text_color: BACKGROUND,
            border_radius: 5
        ) on Tap { model.set_page(CircuitPage::Truth); }
    };
    ui! {
        Button (
            tr!(en : "Trace", zh : "时序"),
            id: "circuit_tab_trace",
            left: 176,
            top: 1,
            frame: (42, 24),
            size: ButtonSize::Compact,
            font_size: 11,
            normal_color: ${ if model.page() == CircuitPage::Trace { ACCENT } else { INK } },
            pressed_color: ACCENT,
            pressed_text_color: BACKGROUND,
            text_color: BACKGROUND,
            border_radius: 5
        ) on Tap { model.set_page(CircuitPage::Trace); }
    };
    ui! {
        Button (
            text: ${
                TaskLabel {
                    task: model.task(),
                    stars: model.stars()[usize::from(model.task())],
                }
            },
            capacity: 48,
            id: "circuit_task",
            left: 226,
            top: 1,
            frame: (222, 24),
            size: ButtonSize::Compact,
            font_size: 11,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: INK,
            pressed_text_color: INK
        ) [
            Keycap(9),
        ] on Tap { model.open_modal(CircuitModal::Tasks); }
    };
    ui! {
        Button (
            "?",
            id: "circuit_help",
            left: 452,
            top: 1,
            frame: 24,
            size: ButtonSize::Compact,
            font_size: 12,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: INK,
            pressed_text_color: INK
        ) [
            Keycap(9),
        ] on Tap { model.open_modal(CircuitModal::Help); }
    }
}

/// The pad of input `index`: its name and value, flipped by a tap.
#[compose]
fn compose_input_pad(model: model!(CircuitModel), index: u8) -> Entity {
    ui! {
        Text (
            text: ${
                InputLabel {
                    index,
                    on: model.input_values()[usize::from(index)],
                }
            },
            capacity: 4,
            left: PAD_LEFT,
            top: ${ pad_top(index, model.input_count()) + 2 },
            frame: (PAD_WIDTH, 17),
            font_size: 10,
            text_color: INK,
            paragraph: ParagraphStyle::label(),
            visible: ${ index < model.input_count() }
        )
    };
    ui! {
        Button (
            "",
            left: PAD_LEFT,
            top: ${ pad_top(index, model.input_count()) },
            frame: (PAD_WIDTH, PAD_HEIGHT),
            size: ButtonSize::Custom,
            normal_color: CLEAR,
            pressed_color: Color::rgba(5, 42, 94, 60),
            border_radius: 7,
            visible: ${ index < model.input_count() }
        ) on Tap { model.toggle_input(index); }
    }
}

/// The name and kind of the gate in slot `index`, inside its body.
#[compose]
fn compose_gate_label(model: model!(CircuitModel), index: usize) -> Entity {
    ui! {
        Text (
            text: ${ GateLabel(model.gates()[index]) },
            capacity: 16,
            left: ${ gate_left(model.gate_positions(), index) },
            top: ${ gate_top(model.gate_positions(), index, model.gate_len()) },
            width: 62,
            height: ${ 2 * gate_leading(model.gate_positions(), index, model.gate_len()) },
            font_size: 10,
            text_color: ${ gate_color(model.gates()[index], model.selected()) },
            paragraph: ${
                column_style(TextAlign::Center)
                    .with_line_height(gate_leading(model.gate_positions(), index, model.gate_len()))
            },
            visible: ${ model.gates()[index].is_some() }
        )
    }
}

/// The live truth table beside the board, and the gate count under it.
#[compose]
fn compose_live_table(model: model!(CircuitModel)) -> Entity {
    ui! {
        Text (
            text: ${ TASKS[usize::from(model.task())].code },
            capacity: 32,
            id: "circuit_live_code",
            left: SIDE_LEFT,
            top: 34,
            frame: (SIDE_WIDTH, 15),
            font_size: 10,
            text_color: INK,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${ OnlyGates(model.allowed()) },
            capacity: 40,
            id: "circuit_live_gates",
            left: SIDE_LEFT,
            top: 49,
            frame: (SIDE_WIDTH, 12),
            font_size: 10,
            text_color: ACCENT,
            paragraph: ParagraphStyle::label_start(),
            visible: ${ !model.allowed().is_all() }
        )
    };
    ui! {
        Text (
            text: ${ InputNames(model.input_count()) },
            capacity: 8,
            left: SIDE_LEFT + 2,
            top: 64,
            frame: (44, 12),
            font_size: 10,
            text_color: BACKGROUND,
            paragraph: ParagraphStyle::label()
        )
    };
    ui! {
        Text (
            "Y",
            left: SIDE_LEFT + 48,
            top: 64,
            frame: (22, 12),
            font_size: 10,
            text_color: BACKGROUND,
            paragraph: ParagraphStyle::label()
        )
    };
    ui! {
        Text (
            tr!(en : "Goal", zh : "目标"),
            left: SIDE_LEFT + 72,
            top: 64,
            frame: (32, 12),
            font_size: 10,
            text_color: BACKGROUND,
            paragraph: ParagraphStyle::label()
        )
    };
    ui! {
        Text (
            text: ${
                TableColumn {
                    rows: model.truth_rows(),
                    column: Column::Bits(model.input_count()),
                }
            },
            capacity: 64,
            id: "circuit_live_inputs",
            left: SIDE_LEFT + 2,
            top: ${ table_top(model.input_count()) },
            width: 44,
            height: ${ (1i32 << model.input_count()) * live_step(model.input_count()) },
            font: TITLE_FACE,
            font_size: ${ table_font(model.input_count()) },
            text_color: INK,
            paragraph: ${ column_style(TextAlign::Center).with_line_height(live_step(model.input_count())) }
        )
    };
    ui! {
        Text (
            text: ${
                TableColumn {
                    rows: model.truth_rows(),
                    column: Column::Actual,
                }
            },
            capacity: 16,
            id: "circuit_live_actual",
            left: SIDE_LEFT + 48,
            top: ${ table_top(model.input_count()) },
            width: 22,
            height: ${ (1i32 << model.input_count()) * live_step(model.input_count()) },
            font: TITLE_FACE,
            font_size: ${ table_font(model.input_count()) },
            text_color: INK,
            paragraph: ${ column_style(TextAlign::Center).with_line_height(live_step(model.input_count())) }
        )
    };
    ui! {
        Text (
            text: ${
                TableColumn {
                    rows: model.truth_rows(),
                    column: Column::Expected,
                }
            },
            capacity: 16,
            id: "circuit_live_expected",
            left: SIDE_LEFT + 72,
            top: ${ table_top(model.input_count()) },
            width: 32,
            height: ${ (1i32 << model.input_count()) * live_step(model.input_count()) },
            font: TITLE_FACE,
            font_size: ${ table_font(model.input_count()) },
            text_color: MUTED,
            paragraph: ${ column_style(TextAlign::Center).with_line_height(live_step(model.input_count())) }
        )
    };
    ui! {
        Text (
            text: ${
                GatesLine {
                    gates: model.gate_len(),
                    par: model.par(),
                }
            },
            capacity: 32,
            id: "circuit_gates_line",
            left: SIDE_LEFT,
            top: 210,
            frame: (SIDE_WIDTH, 14),
            font_size: 10,
            text_color: ${ if model.gate_len() <= model.par() { GREEN } else { MUTED } },
            paragraph: ParagraphStyle::label_start()
        )
    }
}

/// Add, remove and undo under the live table.
#[compose]
fn compose_board_tools(model: model!(CircuitModel)) -> Entity {
    ui! {
        Button (
            text: ${ AddLabel(model.controls().single_kind) },
            capacity: 24,
            id: "circuit_add",
            left: SIDE_LEFT,
            top: TOOLS_TOP,
            frame: (52, 28),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ control_text_color(model.controls().can_add) }
        ) [
            BenchKey {
                model: model.clone(),
                face: Face::Add,
            },
        ] on Tap { model.start_add_gate(); }
    };
    ui! {
        Button (
            "－",
            id: "circuit_remove",
            left: SIDE_LEFT + 54,
            top: TOOLS_TOP,
            frame: (26, 28),
            size: ButtonSize::Compact,
            font_size: 12,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ control_text_color(model.controls().can_edit) }
        ) [
            BenchKey {
                model: model.clone(),
                face: Face::Remove,
            },
        ] on Tap { model.remove_from_tap(); }
    };
    ui! {
        Button (
            "↺",
            id: "circuit_undo",
            left: SIDE_LEFT + 82,
            top: TOOLS_TOP,
            frame: (24, 28),
            size: ButtonSize::Compact,
            font_size: 12,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ control_text_color(model.controls().can_undo) }
        ) [
            BenchKey {
                model: model.clone(),
                face: Face::Undo,
            },
        ] on Tap { model.undo(); }
    }
}

#[compose]
fn compose_wire_page(model: model!(CircuitModel)) -> Entity {
    ui! {
        View (
            id: "circuit_wire_page",
            left: 0,
            top: 0,
            frame: (480, 296),
            visible: ${ model.page() == CircuitPage::Wire && model.modal() == CircuitModal::None }
        ) {
            compose_input_pad (model, 0)
            compose_input_pad (model, 1)
            compose_input_pad (model, 2)
            compose_gate_label (model, 0)
            compose_gate_label (model, 1)
            compose_gate_label (model, 2)
            compose_gate_label (model, 3)
            compose_gate_label (model, 4)
            compose_gate_label (model, 5)
            Text (
                text: ${ OutputLabel(model.shown_output()) },
                capacity: 4,
                id: "circuit_output",
                left: OUTPUT_PAD.0,
                top: OUTPUT_PAD.1 + 2,
                frame: (OUTPUT_PAD.2, 17),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label()
            )
            compose_live_table (model)
            compose_board_tools (model)
        }
    }
}

/// One column of the truth page.
/// The columns of the truth page before the verdict: what, left edge, width.
const TRUTH_COLUMNS: [(Column, i32, i32); 5] = [
    (Column::Input(0), 18, 24),
    (Column::Input(1), 46, 24),
    (Column::Input(2), 74, 24),
    (Column::Expected, 118, 64),
    (Column::Actual, 196, 64),
];

/// Column `index` of `TRUTH_COLUMNS`.
#[compose]
fn compose_truth_column(model: model!(CircuitModel), index: usize) -> Entity {
    ui! {
        Text (
            text: ${
                TableColumn {
                    rows: model.truth_rows(),
                    column: TRUTH_COLUMNS[index].0,
                }
            },
            capacity: 64,
            left: TRUTH_COLUMNS[index].1,
            top: ${
                TRUTH_TOP
                    + (truth_step(model.input_count()) - i32::from(truth_font(model.input_count())))
                        / 2
            },
            frame: (TRUTH_COLUMNS[index].2, 192),
            font_size: ${ truth_font(model.input_count()) },
            text_color: INK,
            paragraph: ${ column_style(TextAlign::Center).with_line_height(truth_step(model.input_count())) },
            visible: ${
                match TRUTH_COLUMNS[index].0 {
                    Column::Input(bit) => bit < model.input_count(),
                    _ => true,
                }
            }
        )
    }
}

/// A column heading of the truth page.
#[compose]
fn compose_truth_heading(
    model: model!(CircuitModel),
    words: Phrase,
    bit: u8,
    left: i32,
    width: i32,
) -> Entity {
    ui! {
        Text (
            words,
            left: left,
            top: 56,
            frame: (width, 13),
            font_size: 10,
            text_color: BACKGROUND,
            paragraph: ParagraphStyle::label(),
            visible: ${ bit < model.input_count() }
        )
    }
}

#[compose]
fn compose_truth_page(model: model!(CircuitModel)) -> Entity {
    ui! {
        View (
            id: "circuit_truth_page",
            left: 0,
            top: 0,
            frame: (480, 296),
            visible: ${ model.page() == CircuitPage::Truth && model.modal() == CircuitModal::None }
        ) {
            Text (
                text: ${ TruthRows(model.input_count()) },
                capacity: 32,
                id: "circuit_truth_rows",
                left: 14,
                top: 36,
                frame: (142, 13),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "Tap a row to set inputs", zh : "点一行切换输入"),
                left: 158,
                top: 36,
                frame: (185, 13),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            compose_truth_heading (model, tr!(en : "A", zh : "A"), 0, 18, 24)
            compose_truth_heading (model, tr!(en : "B", zh : "B"), 1, 46, 24)
            compose_truth_heading (model, tr!(en : "C", zh : "C"), 2, 74, 24)
            compose_truth_heading (model, tr!(en : "EXPECT", zh : "目标"), 0, 118, 64)
            compose_truth_heading (model, tr!(en : "ACTUAL", zh : "实际"), 0, 196, 64)
            compose_truth_heading (model, tr!(en : "RESULT", zh : "结果"), 0, 274, 64)
            compose_truth_column (model, 0)
            compose_truth_column (model, 1)
            compose_truth_column (model, 2)
            compose_truth_column (model, 3)
            compose_truth_column (model, 4)
            Text (
                text: ${
                    TableColumn {
                        rows: model.truth_rows(),
                        column: Column::Verdict,
                    }
                },
                capacity: 64,
                id: "circuit_truth_result",
                left: 274,
                top: ${
                    TRUTH_TOP
                        + (truth_step(model.input_count()) - i32::from(truth_font(model.input_count())))
                            / 2
                },
                frame: (64, 192),
                font_size: ${ truth_font(model.input_count()) },
                text_color: INK,
                paragraph: ${ column_style(TextAlign::Center).with_line_height(truth_step(model.input_count())) }
            )
            Text (
                tr!(en : "TARGET", zh : "目标"),
                left: SIDE_LEFT,
                top: 36,
                frame: (SIDE_WIDTH, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ TASKS[usize::from(model.task())].name },
                capacity: 32,
                id: "circuit_truth_title",
                left: SIDE_LEFT,
                top: 52,
                frame: (SIDE_WIDTH, 16),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ TASKS[usize::from(model.task())].code },
                capacity: 32,
                id: "circuit_truth_code",
                left: SIDE_LEFT,
                top: 72,
                frame: (SIDE_WIDTH, 14),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ TASKS[usize::from(model.task())].goal },
                capacity: 96,
                id: "circuit_truth_desc",
                left: SIDE_LEFT,
                top: 92,
                frame: (SIDE_WIDTH, 56),
                font_size: 10,
                line_height: 14,
                text_color: MUTED,
                paragraph: ParagraphStyle::default()
            )
            Text (
                text: ${ OnlyGates(model.allowed()) },
                capacity: 40,
                id: "circuit_truth_gates",
                left: SIDE_LEFT,
                top: 154,
                frame: (SIDE_WIDTH, 12),
                font_size: 10,
                text_color: ACCENT,
                paragraph: ParagraphStyle::label_start(),
                visible: ${ !model.allowed().is_all() }
            )
        }
    }
}

/// The name of trace channel `index` (3 is Y), beside its line.
#[compose]
fn compose_trace_label(model: model!(CircuitModel), index: usize, name: &'static str) -> Entity {
    ui! {
        Text (
            name,
            left: 14,
            top: ${ trace_label_top(index, model.input_count()) },
            frame: (18, 14),
            font_size: 12,
            text_color: if index == 3 { INK } else { BACKGROUND },
            paragraph: ParagraphStyle::label(),
            visible: ${ index == 3 || index < usize::from(model.input_count()) }
        )
    }
}

#[compose]
fn compose_trace_page(model: model!(CircuitModel)) -> Entity {
    ui! {
        View (
            id: "circuit_trace_page",
            left: 0,
            top: 0,
            frame: (480, 296),
            visible: ${ model.page() == CircuitPage::Trace && model.modal() == CircuitModal::None }
        ) {
            compose_trace_label (model, 0, "A")
            compose_trace_label (model, 1, "B")
            compose_trace_label (model, 2, "C")
            compose_trace_label (model, 3, "Y")
            Text (
                tr!(en : "Step or scan to see the signals", zh : "点单步或扫描可查看信号"),
                left: 45,
                top: 128,
                frame: (270, 17),
                font_size: 12,
                text_color: BACKGROUND,
                paragraph: ParagraphStyle::label(),
                visible: ${ model.trace_len() == 0 }
            )
            Text (
                tr!(en : "LAST 32 STEPS", zh : "最近 32 步"),
                left: 14,
                top: 274,
                frame: (200, 12),
                font_size: 10,
                text_color: Color::rgb(156, 174, 183),
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "SCANNER", zh : "扫描"),
                left: SIDE_LEFT,
                top: 36,
                frame: (50, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ TraceMode(model.scanning()) },
                capacity: 16,
                id: "circuit_trace_mode",
                left: SIDE_LEFT + 50,
                top: 36,
                frame: (SIDE_WIDTH - 50, 12),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ format_args!("{} / 32", model.trace_len()) },
                capacity: 8,
                id: "circuit_trace_count",
                left: SIDE_LEFT,
                top: 52,
                frame: (SIDE_WIDTH, 28),
                font_size: 20,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ SampleHeader(model.input_count()) },
                capacity: 16,
                left: SIDE_LEFT,
                top: 90,
                frame: (SIDE_WIDTH, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start(),
                visible: ${ model.last_sample().is_some() }
            )
            Text (
                text: ${
                    LastSample {
                        sample: model.last_sample(),
                        count: model.input_count(),
                    }
                },
                capacity: 16,
                id: "circuit_trace_last",
                left: SIDE_LEFT,
                top: 104,
                frame: (SIDE_WIDTH, 14),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_start(),
                visible: ${ model.last_sample().is_some() }
            )
            Button (
                text: ${ ScanLabel(model.scanning()) },
                capacity: 16,
                id: "circuit_scan",
                left: SIDE_LEFT,
                top: SCAN_TOP,
                frame: (SIDE_WIDTH, 28),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: ${ if model.scanning() { INK } else { BACKGROUND } }
            ) [
                BenchKey {
                    model: model.clone(),
                    face: Face::Scan,
                },
            ] on Tap { model.toggle_scanning(); }
            Button (
                tr!(en : "Step", zh : "单步"),
                id: "circuit_step",
                left: SIDE_LEFT,
                top: TOOLS_TOP,
                frame: (52, 28),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND,
                pressed_text_color: BACKGROUND
            ) [
                Keycap(8),
            ] on Tap { model.step_trace(); }
            Button (
                tr!(en : "Clear", zh : "清空"),
                id: "circuit_clear",
                left: SIDE_LEFT + 54,
                top: TOOLS_TOP,
                frame: (52, 28),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: ${ control_text_color(model.controls().can_clear) }
            ) [
                BenchKey {
                    model: model.clone(),
                    face: Face::Clear,
                },
            ] on Tap { model.clear_trace(); }
        }
    }
}

/// The main button under every page, and the one status line.
#[compose]
fn compose_footer(model: model!(CircuitModel)) -> Entity {
    ui! {
        Button (
            text: ${ PrimaryLabel(model.controls()) },
            capacity: 24,
            id: "circuit_primary",
            left: SIDE_LEFT,
            top: PRIMARY_TOP,
            frame: (SIDE_WIDTH, 28),
            size: ButtonSize::Compact,
            font_size: 12,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            pressed_text_color: BACKGROUND,
            text_color: BACKGROUND,
            border_radius: 5
        ) [
            Keycap(8),
        ] on Tap { model.verify_or_next(); }
    };
    ui! {
        Text (
            text: ${
                StatusLine {
                    page: model.page(),
                    notice: model.notice(),
                    verify: model.verify_result(),
                    pending: model.pending() != SignalSource::None,
                    allowed: model.allowed(),
                    count: model.input_count(),
                    tip: wiring_tip(
                        model.task(),
                        model.pending(),
                        model.gates(),
                        model.output_source(),
                        model.truth_rows(),
                    ),
                }
            },
            capacity: 128,
            id: "circuit_status",
            left: 8,
            top: 298,
            frame: (464, 18),
            font_size: 10,
            text_color: ${ status_color(model.notice(), model.verify_result()) },
            paragraph: ParagraphStyle::label_start(),
            visible: ${ model.modal() == CircuitModal::None }
        )
    }
}

/// One tile of the task picker: number, stars once solved, and name.
#[compose]
fn compose_task_tile(model: model!(CircuitModel), task: u8) -> Entity {
    ui! {
        Button (
            "",
            left: tile_left(task),
            top: tile_top(task),
            frame: (80, 56),
            size: ButtonSize::Custom,
            normal_color: CLEAR,
            pressed_color: CLEAR
        ) [
            BenchKey {
                model: model.clone(),
                face: Face::Task(task),
            },
        ] {
            Text (
                TASK_NUMBERS[usize::from(task)],
                left: 7,
                top: 6,
                frame: (20, 14),
                font_size: 12,
                text_color: ${ if model.task() == task { BACKGROUND } else { INK } },
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ StarRow(model.stars()[usize::from(task)]) },
                capacity: 12,
                left: 30,
                top: 6,
                frame: (44, 12),
                font_size: 10,
                text_color: ${ if model.task() == task { BACKGROUND } else { ACCENT } },
                paragraph: ParagraphStyle::label_end(),
                visible: ${ model.stars()[usize::from(task)] > 0 }
            )
            Text (
                TASKS[usize::from(task)].name,
                left: 3,
                top: 34,
                frame: (74, 16),
                font_size: if chinese() { 11 } else { 10 },
                text_color: ${ if model.task() == task { BACKGROUND } else { INK } },
                paragraph: ParagraphStyle::label()
            )
        } on Tap { model.choose_task(usize::from(task)); }
    }
}

#[compose]
fn compose_set_name(set: usize) -> Entity {
    ui! {
        Text (
            SET_NAMES[set],
            left: 37,
            top: tile_top((set * SET_SIZE) as u8) + 33,
            frame: (60, 15),
            font_size: 10,
            text_color: INK,
            paragraph: ParagraphStyle::label()
        )
    }
}

#[compose]
fn compose_task_grid(model: model!(CircuitModel)) -> Entity {
    ui! {
        View (
            id: "circuit_task_grid",
            left: 0,
            top: 0,
            frame: (480, 320),
            visible: ${ model.modal() == CircuitModal::Tasks }
        ) {
            Text (
                text: ${ TotalStars(model.stars()) },
                capacity: 16,
                id: "circuit_task_stars",
                left: 287,
                top: 48,
                frame: (112, 16),
                font_size: 12,
                text_color: ACCENT,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                tr!(
                    en : "Lights show Y in truth table order", zh :
                    "灯表示每一行的目标输出"
                ),
                left: 56,
                top: 262,
                frame: (355, 16),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label()
            )
            compose_set_name (0)
            compose_set_name (1)
            compose_set_name (2)
            compose_task_tile (model, 0)
            compose_task_tile (model, 1)
            compose_task_tile (model, 2)
            compose_task_tile (model, 3)
            compose_task_tile (model, 4)
            compose_task_tile (model, 5)
            compose_task_tile (model, 6)
            compose_task_tile (model, 7)
            compose_task_tile (model, 8)
            compose_task_tile (model, 9)
            compose_task_tile (model, 10)
            compose_task_tile (model, 11)
        }
    }
}

/// A button of the gate picker or of help, by its place in the 3 x 2 grid.
#[compose]
fn compose_modal_button(model: model!(CircuitModel), index: usize) -> Entity {
    ui! {
        Button (
            "",
            left: 44 + (index % 3) as i32 * 132,
            top: ${ if index < 3 { 107 } else if model.modal() == CircuitModal::Help { 224 } else { 181 } },
            width: 120,
            height: ${ if model.modal() == CircuitModal::Help { 38 } else { 64 } },
            size: ButtonSize::Custom,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            visible: ${ modal_button_visible(model.modal(), index) }
        ) [
            BenchKey {
                model: model.clone(),
                face: Face::Choice(index),
            },
        ] {
            Text (
                text: ${
                    ModalButtonLabel {
                        modal: model.modal(),
                        index,
                    }
                },
                capacity: 24,
                left: ${ if is_gate(model.modal(), index) { 59 } else { 0 } },
                top: ${
                    if is_gate(model.modal(), index) {
                        12
                    } else if model.modal() == CircuitModal::Help {
                        9
                    } else {
                        21
                    }
                },
                width: ${ if is_gate(model.modal(), index) { 57 } else { 120 } },
                height: 20,
                font_size: 12,
                text_color: ${
                    modal_button_text_color(
                        model.modal(),
                        index,
                        model.allowed(),
                        selected_kind(model.gates(), model.selected()),
                    )
                },
                paragraph: ParagraphStyle::label()
            )
        } on Tap { model.choose_modal_option(index); }
    }
}

/// The card after a pass: title, stars (painted), the gate count and the
/// way on.
#[compose]
fn compose_result_card(model: model!(CircuitModel)) -> Entity {
    ui! {
        View (
            id: "circuit_result",
            left: 0,
            top: 0,
            frame: (480, 320),
            visible: ${ model.modal() == CircuitModal::Result }
        ) {
            Text (
                text: ${ ResultTitle(model.task()) },
                capacity: 32,
                id: "circuit_result_title",
                left: 102,
                top: 85,
                frame: (276, 21),
                font_size: 14,
                text_color: INK,
                paragraph: ParagraphStyle::label()
            )
            Text (
                text: ${
                    ResultLine {
                        gates: model.gate_len(),
                        par: model.par(),
                        stars: model.verify_result().map_or(0, |result| result.stars),
                    }
                },
                capacity: 48,
                id: "circuit_result_line",
                left: 102,
                top: 158,
                frame: (276, 18),
                font_size: 12,
                text_color: MUTED,
                paragraph: ParagraphStyle::label()
            )
            Button (
                tr!(en : "Stay", zh : "留在本题"),
                id: "circuit_result_stay",
                left: 103,
                top: 185,
                frame: (112, 36),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK
            ) [
                Keycap(9),
            ] on Tap { model.choose_modal_option(1); }
            Button (
                text: ${ NextLabel(model.controls().last_task) },
                capacity: 24,
                id: "circuit_result_next",
                left: 226,
                top: 185,
                frame: (148, 36),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND
            ) [
                Keycap(8),
            ] on Tap { model.choose_modal_option(0); }
        }
    }
}

#[compose]
fn compose_modal(model: model!(CircuitModel)) -> Entity {
    ui! {
        View (
            id: "circuit_modal",
            left: 0,
            top: 0,
            frame: (480, 320),
            clip_children: true,
            visible: ${ model.modal() != CircuitModal::None }
        ) [
            CircuitModalSurface {
                model: model.clone(),
            },
            TouchAction::None,
        ] {
            Text (
                text: ${
                    ModalTitle {
                        modal: model.modal(),
                        selected: model.selected(),
                    }
                },
                capacity: 32,
                id: "circuit_modal_title",
                left: 75,
                top: 43,
                frame: (204, 24),
                font_size: 14,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    ModalSubtitle {
                        modal: model.modal(),
                        allowed: model.allowed(),
                        free: MAX_GATES as u8 - model.gate_len(),
                    }
                },
                capacity: 64,
                id: "circuit_modal_subtitle",
                left: 43,
                top: 81,
                frame: (380, 16),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start(),
                visible: ${ matches!(model.modal(), CircuitModal::GateTypes { .. }) }
            )
            Text (
                HELP,
                id: "circuit_modal_help",
                left: 74,
                top: 86,
                frame: (365, 138),
                font_size: 11,
                text_color: INK,
                line_height: 23,
                paragraph: ParagraphStyle::default(),
                visible: ${ model.modal() == CircuitModal::Help }
            )
            Button (
                "×",
                id: "circuit_modal_close",
                left: 409,
                top: 40,
                frame: (31, 30),
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND,
                visible: ${ model.modal() != CircuitModal::Result }
            ) [
                Keycap(8),
            ] on Tap { model.close_modal(); }
            compose_modal_button (model, 0)
            compose_modal_button (model, 1)
            compose_modal_button (model, 2)
            compose_modal_button (model, 3)
            compose_modal_button (model, 4)
            compose_modal_button (model, 5)
            compose_task_grid (model)
            compose_result_card (model)
        } on Tap { }
    }
}

#[compose]
pub(super) fn build_widgets(model: model!(CircuitModel)) {
    ui! {
        View (id: "circuit_surface", frame: (480, 320), clip_children: true) [
            CircuitSurface {
                model: model.clone(),
            },
            TouchAction::None,
        ] {
            compose_header (model)
            compose_wire_page (model)
            compose_truth_page (model)
            compose_trace_page (model)
            compose_footer (model)
            compose_modal (model)
        }
            on Tap(|event: event!(Tap), rows: query!(CircuitSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_tap(surface, rect, event.x, event.y)
            })
            on DragStart(|event: event!(DragStart), rows: query!(CircuitSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_start(surface, rect, event.x, event.y)
            })
            on DragMove(|event: event!(DragMove), rows: query!(CircuitSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_move(surface, rect, event.x, event.y)
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(CircuitSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_end(surface, rect, event.x, event.y, false)
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(CircuitSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_end(surface, rect, event.x, event.y, true)
            })
    };
}

pub(super) fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(Contact::default());
    app.add_system(snap_plug::system());
    app.add_resource(Backdrop::open(include_bytes!(
        "../assets/play/pegboard.mirx"
    )));
    app.add_resource(Tiles::open(
        include_bytes!("../assets/play/sockets.mirx"),
        40,
    ));
    app.add_resource(PanelArt::open(include_bytes!(
        "../assets/play/project.mirx"
    )));
    app.with_widget(cap_render::view())
        .with_widget(key_render::view());
    #[cfg(feature = "persistence")]
    install_persistence(app);
    app.with_widget(surface_render::view())
        .with_widget(modal_render::view());
    let model = app.add_model(CircuitModel::default()).finish();
    app.add_system(circuit_tick_system::system(model.clone()));
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    app.compose(parent, build_widgets(model));
}
