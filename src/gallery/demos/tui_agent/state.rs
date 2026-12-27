//! Bounded reactive model state and deterministic streaming state machine for `tui_agent`.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::prelude::*;
use crate::ui::theme::ColorToken;

use super::data::{
    BENCH_STREAM_LINES, DIFF_STREAM_LINES, DetailLine, EntryKind, LineTone, MAX_ENTRIES,
    MAX_SLASH_COMMANDS, MAX_TOOL_LINES, MODEL_COUNT, MODELS, PLAN_STREAM_LINES, SLASH_COMMANDS,
    STARTER_EDIT_LINES, STARTER_READ_LINES, STARTER_TEST_LINES, SlashAction, TEST_STREAM_LINES,
    ToolVerb,
};

#[derive(Clone, Debug)]
struct TranscriptEntry {
    kind: EntryKind,
    badge: Cow<'static, str>,
    badge_color: ColorToken,
    title: Cow<'static, str>,
    status: Cow<'static, str>,
    status_color: ColorToken,
    body: String,
    expanded: bool,
    details: Vec<DetailLine>,
}

#[derive(Clone, Debug)]
enum StreamKind {
    Diff,
    Test,
    Plan,
    Bench,
    Custom { prompt_preview: String },
}

#[derive(Clone, Debug)]
struct ActiveStream {
    kind: StreamKind,
    elapsed_ms: u32,
    stage: u8,
    tool_entry_idx: Option<usize>,
    assistant_entry_idx: Option<usize>,
}

#[crate::model]
pub(super) struct AgentState {
    #[observe]
    pub(super) streaming: bool,
    #[observe]
    pub(super) model_idx: usize,
    #[observe]
    pub(super) tokens_tenths_k: u32,
    #[observe]
    pub(super) entry_count: usize,
    #[observe]
    pub(super) transcript_rev: u32,
    #[observe]
    pub(super) slash_open: bool,
    #[observe]
    pub(super) slash_count: usize,
    #[observe]
    pub(super) slash_selected: usize,
    #[observe]
    pub(super) slash_rev: u32,
    entries: Vec<TranscriptEntry>,
    active_stream: Option<ActiveStream>,
    slash_filter: PickerFilter,
}

impl AgentState {
    pub(super) fn new() -> Self {
        let mut slash_filter = PickerFilter::with_capacity(MAX_SLASH_COMMANDS);
        slash_filter.filter("", SLASH_COMMANDS.iter().map(|c| c.name));

        let mut state = Self {
            streaming: false,
            model_idx: 0,
            tokens_tenths_k: 42, // "4.2k tok"
            entry_count: 0,
            transcript_rev: 1,
            slash_open: false,
            slash_count: slash_filter.len(),
            slash_selected: 0,
            slash_rev: 1,
            entries: Vec::with_capacity(MAX_ENTRIES),
            active_stream: None,
            slash_filter,
        };
        state.populate_starter_session();
        state
    }

    fn populate_starter_session(&mut self) {
        self.entries.clear();
        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::User,
            badge: Cow::Borrowed("you"),
            badge_color: ColorToken::Primary,
            title: Cow::Borrowed("Audit ansi_diff idle path and run tui_backend tests"),
            status: Cow::Borrowed(""),
            status_color: ColorToken::OnSurfaceVariant,
            body: String::new(),
            expanded: false,
            details: Vec::new(),
        });
        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::Tool,
            badge: Cow::Borrowed(ToolVerb::Read.label()),
            badge_color: ToolVerb::Read.color(),
            title: Cow::Borrowed("src/surface/tui/ansi_diff.rs (L118-L162)"),
            status: Cow::Borrowed("4 lines"),
            status_color: ColorToken::OnSurfaceVariant,
            body: String::new(),
            expanded: false,
            details: STARTER_READ_LINES.to_vec(),
        });
        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::Tool,
            badge: Cow::Borrowed(ToolVerb::Edit.label()),
            badge_color: ToolVerb::Edit.color(),
            title: Cow::Borrowed("src/surface/tui/memory.rs"),
            status: Cow::Borrowed("+2 -1"),
            status_color: ColorToken::Success,
            body: String::new(),
            expanded: true,
            details: STARTER_EDIT_LINES.to_vec(),
        });
        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::Tool,
            badge: Cow::Borrowed(ToolVerb::Test.label()),
            badge_color: ToolVerb::Test.color(),
            title: Cow::Borrowed("cargo test --test mirui_render_text tui_backend"),
            status: Cow::Borrowed("20 passed  0 failed  0 B idle"),
            status_color: ColorToken::Success,
            body: String::new(),
            expanded: false,
            details: STARTER_TEST_LINES.to_vec(),
        });
        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::Assistant,
            badge: Cow::Borrowed("mirui-agent"),
            badge_color: ColorToken::Primary,
            title: Cow::Borrowed(""),
            status: Cow::Borrowed("mirui-coder"),
            status_color: ColorToken::OnSurfaceVariant,
            body: String::from(
                "Verified zero-byte idle fast path in ansi_diff.rs and guarded last_ansi_frame() when log recording is off.\nAll 20 tui_backend tests pass with 0 B emitted on unchanged frames.",
            ),
            expanded: false,
            details: Vec::new(),
        });
        self.entry_count = self.entries.len();
        self.transcript_rev = self.transcript_rev.wrapping_add(1);
    }

    fn push_entry_raw(&mut self, entry: TranscriptEntry) -> usize {
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.remove(0);
            if let Some(stream) = &mut self.active_stream {
                stream.tool_entry_idx = stream.tool_entry_idx.and_then(|i| i.checked_sub(1));
                stream.assistant_entry_idx =
                    stream.assistant_entry_idx.and_then(|i| i.checked_sub(1));
            }
        }
        self.entries.push(entry);
        self.entry_count = self.entries.len();
        self.entries.len() - 1
    }

    fn finish_inflight_stream_immediately(&mut self) {
        let Some(stream) = self.active_stream.take() else {
            return;
        };
        if let Some(idx) = stream.tool_entry_idx
            && let Some(entry) = self.entries.get_mut(idx)
            && entry.status.as_ref() == "running..."
        {
            entry.status = Cow::Borrowed("done");
            entry.status_color = ColorToken::Success;
        }
        if let Some(idx) = stream.assistant_entry_idx
            && let Some(entry) = self.entries.get_mut(idx)
            && entry.status.as_ref() == "streaming..."
        {
            entry.status = Cow::Borrowed(MODELS[self.model_idx]);
        }
        self.streaming = false;
    }

    fn start_stream(&mut self, user_text: Cow<'static, str>, kind: StreamKind) {
        self.finish_inflight_stream_immediately();
        self.slash_open = false;

        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::User,
            badge: Cow::Borrowed("you"),
            badge_color: ColorToken::Primary,
            title: user_text,
            status: Cow::Borrowed(""),
            status_color: ColorToken::OnSurfaceVariant,
            body: String::new(),
            expanded: false,
            details: Vec::new(),
        });

        let (verb, title, initial_line) = match &kind {
            StreamKind::Diff => (
                ToolVerb::Diff,
                Cow::Borrowed("src/surface/tui/ansi_diff.rs"),
                DetailLine::borrowed(LineTone::Context, "inspecting staged hunk..."),
            ),
            StreamKind::Test => (
                ToolVerb::Test,
                Cow::Borrowed("cargo test --test mirui_render_text tui_backend"),
                DetailLine::borrowed(LineTone::Context, "compiling test target..."),
            ),
            StreamKind::Plan => (
                ToolVerb::Plan,
                Cow::Borrowed("Implementation Checklist"),
                DetailLine::borrowed(LineTone::Context, "synthesizing 3-step checklist..."),
            ),
            StreamKind::Bench => (
                ToolVerb::Bench,
                Cow::Borrowed("ESP32-S3 / TUI ANSI Diff"),
                DetailLine::borrowed(LineTone::Context, "sampling steady-state frame bytes..."),
            ),
            StreamKind::Custom { .. } => (
                ToolVerb::Read,
                Cow::Borrowed("src/surface/tui/ + src/ui/widgets/"),
                DetailLine::borrowed(LineTone::Context, "scanning relevant crate modules..."),
            ),
        };

        let mut initial_details = Vec::with_capacity(MAX_TOOL_LINES);
        initial_details.push(initial_line);
        let tool_idx = self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::Tool,
            badge: Cow::Borrowed(verb.label()),
            badge_color: verb.color(),
            title,
            status: Cow::Borrowed("running..."),
            status_color: ColorToken::Primary,
            body: String::new(),
            expanded: true,
            details: initial_details,
        });

        self.active_stream = Some(ActiveStream {
            kind,
            elapsed_ms: 0,
            stage: 0,
            tool_entry_idx: Some(tool_idx),
            assistant_entry_idx: None,
        });
        self.streaming = true;
        self.tokens_tenths_k = self.tokens_tenths_k.saturating_add(1);
        self.transcript_rev = self.transcript_rev.wrapping_add(1);
    }

    fn apply_stream_stage(&mut self, next_stage: u8) {
        let Some(stream) = self.active_stream.clone() else {
            return;
        };
        let active_model = MODELS[self.model_idx];
        match next_stage {
            1 => {
                if let Some(idx) = stream.tool_entry_idx
                    && let Some(entry) = self.entries.get_mut(idx)
                {
                    entry.details.clear();
                    match &stream.kind {
                        StreamKind::Diff => {
                            entry.details.extend_from_slice(&DIFF_STREAM_LINES[..2]);
                        }
                        StreamKind::Test => {
                            entry.details.extend_from_slice(&TEST_STREAM_LINES[..2]);
                        }
                        StreamKind::Plan => {
                            entry.details.extend_from_slice(&PLAN_STREAM_LINES[..2]);
                        }
                        StreamKind::Bench => {
                            entry.details.extend_from_slice(&BENCH_STREAM_LINES[..2]);
                        }
                        StreamKind::Custom { prompt_preview } => {
                            entry.details.push(DetailLine::borrowed(
                                LineTone::Context,
                                "checked tui_agent layout & reactive bounds",
                            ));
                            entry.details.push(DetailLine {
                                tone: LineTone::Accent,
                                text: Cow::Owned(alloc::format!("focus: {prompt_preview}")),
                            });
                        }
                    }
                }
                self.tokens_tenths_k = self.tokens_tenths_k.saturating_add(1);
            }
            2 => {
                if let Some(idx) = stream.tool_entry_idx
                    && let Some(entry) = self.entries.get_mut(idx)
                {
                    entry.details.clear();
                    match &stream.kind {
                        StreamKind::Diff => {
                            entry.details.extend_from_slice(&DIFF_STREAM_LINES);
                            entry.status = Cow::Borrowed("+2 -1");
                            entry.status_color = ColorToken::Success;
                        }
                        StreamKind::Test => {
                            entry.details.extend_from_slice(&TEST_STREAM_LINES);
                            entry.status = Cow::Borrowed("20 passed  0 failed  0 B idle");
                            entry.status_color = ColorToken::Success;
                        }
                        StreamKind::Plan => {
                            entry.details.extend_from_slice(&PLAN_STREAM_LINES);
                            entry.status = Cow::Borrowed("3 steps");
                            entry.status_color = ColorToken::Success;
                        }
                        StreamKind::Bench => {
                            entry.details.extend_from_slice(&BENCH_STREAM_LINES);
                            entry.status = Cow::Borrowed("0 B idle");
                            entry.status_color = ColorToken::Success;
                        }
                        StreamKind::Custom { prompt_preview } => {
                            entry.details.push(DetailLine::borrowed(
                                LineTone::Context,
                                "checked tui_agent layout & reactive bounds",
                            ));
                            entry.details.push(DetailLine {
                                tone: LineTone::Accent,
                                text: Cow::Owned(alloc::format!("focus: {prompt_preview}")),
                            });
                            entry.details.push(DetailLine::borrowed(
                                LineTone::Success,
                                "status: verified 0 B idle & ColorToken-only styling",
                            ));
                            entry.status = Cow::Borrowed("3 matches");
                            entry.status_color = ColorToken::Success;
                        }
                    }
                }
                let chunk1 = match &stream.kind {
                    StreamKind::Diff => String::from("Patch preview ready for ansi_diff.rs."),
                    StreamKind::Test => String::from("All 20 tui_backend tests passed cleanly."),
                    StreamKind::Plan => String::from("Drafted a 3-step execution checklist."),
                    StreamKind::Bench => String::from("Steady-state idle frames emit 0 B ANSI."),
                    StreamKind::Custom { prompt_preview } => {
                        alloc::format!("Reviewed \"{prompt_preview}\".")
                    }
                };
                let asst_idx = self.push_entry_raw(TranscriptEntry {
                    kind: EntryKind::Assistant,
                    badge: Cow::Borrowed("mirui-agent"),
                    badge_color: ColorToken::Primary,
                    title: Cow::Borrowed(""),
                    status: Cow::Borrowed("streaming..."),
                    status_color: ColorToken::Primary,
                    body: chunk1,
                    expanded: false,
                    details: Vec::new(),
                });
                if let Some(active) = &mut self.active_stream {
                    active.assistant_entry_idx = Some(asst_idx);
                }
                self.tokens_tenths_k = self.tokens_tenths_k.saturating_add(2);
            }
            3 => {
                if let Some(idx) = self
                    .active_stream
                    .as_ref()
                    .and_then(|s| s.assistant_entry_idx)
                    && let Some(entry) = self.entries.get_mut(idx)
                {
                    let chunk2 = match &stream.kind {
                        StreamKind::Diff => {
                            " Image and Kitty clear flags now share the zero-byte guard."
                        }
                        StreamKind::Test => {
                            " Verified CJK/Emoji clusters, box-drawing merges, and idle diff."
                        }
                        StreamKind::Plan => {
                            " Step 1 audits idle skips; Step 2 locks responsive viewports."
                        }
                        StreamKind::Bench => {
                            " Incremental spinner deltas stay at 19 B with zero heap churn."
                        }
                        StreamKind::Custom { .. } => {
                            " Confirmed cell-native bounds, dark/light tokens, and bounded memory."
                        }
                    };
                    entry.body.push_str(chunk2);
                }
                self.tokens_tenths_k = self.tokens_tenths_k.saturating_add(1);
            }
            _ => {
                if let Some(idx) = self
                    .active_stream
                    .as_ref()
                    .and_then(|s| s.assistant_entry_idx)
                    && let Some(entry) = self.entries.get_mut(idx)
                {
                    let chunk3 = match &stream.kind {
                        StreamKind::Diff => "\nReady to apply or run /test.",
                        StreamKind::Test => "\nIdle state restored (0 dirty cells).",
                        StreamKind::Plan => "\nRun /test or /bench to execute the next step.",
                        StreamKind::Bench => "\nWithin ESP32-S3 / MCU no_std heap budget.",
                        StreamKind::Custom { .. } => {
                            "\nReady for follow-up edits or slash commands."
                        }
                    };
                    entry.body.push_str(chunk3);
                    entry.status = Cow::Borrowed(active_model);
                    entry.status_color = ColorToken::OnSurfaceVariant;
                }
                self.active_stream = None;
                self.streaming = false;
            }
        }
        self.transcript_rev = self.transcript_rev.wrapping_add(1);
    }

    fn truncate_preview(raw: &str) -> String {
        let trimmed = raw.trim();
        let mut out = String::new();
        for (count, ch) in trimmed.chars().enumerate() {
            if count >= 44 {
                out.push_str("...");
                break;
            }
            if ch == '\n' || ch == '\r' {
                out.push(' ');
            } else {
                out.push(ch);
            }
        }
        out
    }
}

#[crate::model]
impl AgentState {
    #[observe]
    pub(super) fn model_label(&self) -> Cow<'static, str> {
        Cow::Borrowed(MODELS[self.model_idx % MODEL_COUNT])
    }

    pub(super) fn cycle_model(&mut self) {
        self.model_idx = (self.model_idx + 1) % MODEL_COUNT;
    }

    pub(super) fn clear_session(&mut self) {
        self.active_stream = None;
        self.streaming = false;
        self.slash_open = false;
        self.entries.clear();
        self.push_entry_raw(TranscriptEntry {
            kind: EntryKind::Assistant,
            badge: Cow::Borrowed("mirui-agent"),
            badge_color: ColorToken::Primary,
            title: Cow::Borrowed(""),
            status: Cow::Borrowed(MODELS[self.model_idx % MODEL_COUNT]),
            status_color: ColorToken::OnSurfaceVariant,
            body: String::from(
                "Session cleared. Ask a question or type / to inspect diffs, tests, plans, and benchmarks.",
            ),
            expanded: false,
            details: Vec::new(),
        });
        self.tokens_tenths_k = 4; // "0.4k tok"
        self.transcript_rev = self.transcript_rev.wrapping_add(1);
    }

    pub(super) fn run_slash_action(&mut self, action: SlashAction) {
        self.slash_open = false;
        match action {
            SlashAction::Diff => self.start_stream(Cow::Borrowed("/diff"), StreamKind::Diff),
            SlashAction::Test => self.start_stream(Cow::Borrowed("/test"), StreamKind::Test),
            SlashAction::Plan => self.start_stream(Cow::Borrowed("/plan"), StreamKind::Plan),
            SlashAction::Bench => self.start_stream(Cow::Borrowed("/bench"), StreamKind::Bench),
            SlashAction::Model => self.cycle_model(),
            SlashAction::Clear => self.clear_session(),
        }
    }

    pub(super) fn submit_input(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        self.slash_open = false;
        if let Some(cmd) = SLASH_COMMANDS
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(trimmed))
        {
            self.run_slash_action(cmd.action);
            return;
        }
        let preview = Self::truncate_preview(trimmed);
        self.start_stream(
            Cow::Owned(String::from(trimmed)),
            StreamKind::Custom {
                prompt_preview: preview,
            },
        );
    }

    /// Advance the active streaming reply by `dt_ms`, incrementing `transcript_rev` whenever
    /// visible transcript content changes.
    pub(super) fn advance_stream(&mut self, dt_ms: u32) {
        let Some(stream) = &mut self.active_stream else {
            return;
        };
        stream.elapsed_ms = stream.elapsed_ms.saturating_add(dt_ms);
        let elapsed = stream.elapsed_ms;
        let current_stage = stream.stage;
        let target_stage = if elapsed >= 1200 {
            4
        } else if elapsed >= 950 {
            3
        } else if elapsed >= 650 {
            2
        } else if elapsed >= 300 {
            1
        } else {
            0
        };
        if target_stage <= current_stage {
            return;
        }
        for step in (current_stage + 1)..=target_stage {
            if let Some(active) = &mut self.active_stream {
                active.stage = step;
            }
            self.apply_stream_stage(step);
        }
    }

    pub(super) fn toggle_entry_expanded(&mut self, idx: usize) {
        if let Some(entry) = self.entries.get_mut(idx)
            && entry.kind == EntryKind::Tool
        {
            entry.expanded = !entry.expanded;
            self.transcript_rev = self.transcript_rev.wrapping_add(1);
        }
    }

    pub(super) fn entry_kind(&self, idx: usize) -> Option<EntryKind> {
        self.entries.get(idx).map(|e| e.kind)
    }

    pub(super) fn entry_badge(&self, idx: usize) -> Cow<'static, str> {
        self.entries
            .get(idx)
            .map_or(Cow::Borrowed(""), |e| e.badge.clone())
    }

    pub(super) fn entry_badge_color(&self, idx: usize) -> ColorToken {
        self.entries
            .get(idx)
            .map_or(ColorToken::Primary, |e| e.badge_color)
    }

    pub(super) fn entry_title(&self, idx: usize) -> Cow<'static, str> {
        self.entries
            .get(idx)
            .map_or(Cow::Borrowed(""), |e| e.title.clone())
    }

    pub(super) fn entry_status(&self, idx: usize) -> Cow<'static, str> {
        self.entries
            .get(idx)
            .map_or(Cow::Borrowed(""), |e| e.status.clone())
    }

    pub(super) fn entry_status_color(&self, idx: usize) -> ColorToken {
        self.entries
            .get(idx)
            .map_or(ColorToken::OnSurfaceVariant, |e| e.status_color)
    }

    pub(super) fn entry_body(&self, idx: usize) -> Cow<'static, str> {
        self.entries
            .get(idx)
            .map_or(Cow::Borrowed(""), |e| Cow::Owned(e.body.clone()))
    }

    pub(super) fn entry_expanded(&self, idx: usize) -> bool {
        self.entries.get(idx).is_some_and(|e| e.expanded)
    }

    pub(super) fn entry_detail_count(&self, idx: usize) -> usize {
        self.entries
            .get(idx)
            .map_or(0, |e| e.details.len().min(MAX_TOOL_LINES))
    }

    pub(super) fn entry_detail_text(&self, idx: usize, line_idx: usize) -> Cow<'static, str> {
        self.entries
            .get(idx)
            .and_then(|e| e.details.get(line_idx))
            .map_or(Cow::Borrowed(""), |line| line.text.clone())
    }

    pub(super) fn entry_detail_color(&self, idx: usize, line_idx: usize) -> ColorToken {
        self.entries
            .get(idx)
            .and_then(|e| e.details.get(line_idx))
            .map_or(ColorToken::OnSurfaceVariant, |line| line.tone.color())
    }

    pub(super) fn open_slash_with_query(&mut self, raw: &str) {
        let query = raw.trim().strip_prefix('/').unwrap_or(raw.trim());
        self.slash_filter
            .filter(query, SLASH_COMMANDS.iter().map(|c| &c.name[1..]));
        self.slash_count = self.slash_filter.len();
        if self.slash_selected >= self.slash_count {
            self.slash_selected = 0;
        }
        self.slash_open = true;
        self.slash_rev = self.slash_rev.wrapping_add(1);
    }

    pub(super) fn close_slash(&mut self) {
        if self.slash_open {
            self.slash_open = false;
        }
    }

    pub(super) fn step_slash_selected(&mut self, delta: i32) {
        if self.slash_count == 0 {
            return;
        }
        let max_idx = (self.slash_count - 1) as i32;
        let next = (self.slash_selected as i32 + delta).clamp(0, max_idx) as usize;
        if next != self.slash_selected {
            self.slash_selected = next;
            self.slash_rev = self.slash_rev.wrapping_add(1);
        }
    }

    pub(super) fn slash_row_name(&self, visible_idx: usize) -> Cow<'static, str> {
        self.slash_filter
            .source_index(visible_idx)
            .and_then(|idx| SLASH_COMMANDS.get(idx))
            .map_or(Cow::Borrowed(""), |c| Cow::Borrowed(c.name))
    }

    pub(super) fn slash_row_desc(&self, visible_idx: usize) -> Cow<'static, str> {
        self.slash_filter
            .source_index(visible_idx)
            .and_then(|idx| SLASH_COMMANDS.get(idx))
            .map_or(Cow::Borrowed(""), |c| Cow::Borrowed(c.desc))
    }

    pub(super) fn slash_command_at(
        &self,
        visible_idx: usize,
    ) -> Option<(Cow<'static, str>, SlashAction)> {
        self.slash_filter
            .source_index(visible_idx)
            .and_then(|idx| SLASH_COMMANDS.get(idx))
            .map(|c| (Cow::Borrowed(c.name), c.action))
    }
}
