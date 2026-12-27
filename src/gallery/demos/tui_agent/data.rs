//! Static catalogs, paragraph presets, tool-card templates, and typed markers for `tui_agent`.

use alloc::borrow::Cow;

use crate::ui::theme::ColorToken;
use crate::ui::widgets::{ParagraphStyle, TextOverflow, TextStyle, TextWrap};

pub(super) const MAX_ENTRIES: usize = 12;
pub(super) const MAX_TOOL_LINES: usize = 5;
pub(super) const MAX_SLASH_COMMANDS: usize = 6;
pub(super) const MODEL_COUNT: usize = 3;

pub(super) const MODELS: [&str; MODEL_COUNT] = ["mirui-coder", "sonnet-4", "local-q4"];

pub(super) const ENTRY_HEADER_IDS: [&str; MAX_ENTRIES] = [
    "agent_entry_0",
    "agent_entry_1",
    "agent_entry_2",
    "agent_entry_3",
    "agent_entry_4",
    "agent_entry_5",
    "agent_entry_6",
    "agent_entry_7",
    "agent_entry_8",
    "agent_entry_9",
    "agent_entry_10",
    "agent_entry_11",
];

pub(super) const SLASH_ITEM_IDS: [&str; MAX_SLASH_COMMANDS] = [
    "agent_slash_0",
    "agent_slash_1",
    "agent_slash_2",
    "agent_slash_3",
    "agent_slash_4",
    "agent_slash_5",
];

pub(super) const LABEL_START: ParagraphStyle =
    ParagraphStyle::label_start().with_overflow(TextOverflow::Ellipsis);
pub(super) const LABEL_BOLD_START: ParagraphStyle = ParagraphStyle::label_start()
    .with_overflow(TextOverflow::Ellipsis)
    .with_text_style(TextStyle::BOLD);
pub(super) const LABEL_CENTER: ParagraphStyle =
    ParagraphStyle::label().with_overflow(TextOverflow::Ellipsis);
pub(super) const LABEL_END: ParagraphStyle =
    ParagraphStyle::label_end().with_overflow(TextOverflow::Ellipsis);
pub(super) const PROSE_WRAP: ParagraphStyle = ParagraphStyle::new().with_wrap(TextWrap::Word);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryKind {
    User,
    Tool,
    Assistant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolVerb {
    Read,
    Edit,
    Test,
    Diff,
    Plan,
    Bench,
}

impl ToolVerb {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Read => "Read",
            Self::Edit => "Edit",
            Self::Test => "Test",
            Self::Diff => "Diff",
            Self::Plan => "Plan",
            Self::Bench => "Bench",
        }
    }

    pub(super) const fn color(self) -> ColorToken {
        match self {
            Self::Read => ColorToken::Secondary,
            Self::Edit | Self::Diff => ColorToken::Primary,
            Self::Test => ColorToken::Success,
            Self::Plan => ColorToken::Tertiary,
            Self::Bench => ColorToken::Primary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineTone {
    Context,
    Added,
    Removed,
    Success,
    Accent,
    Plain,
}

impl LineTone {
    pub(super) const fn color(self) -> ColorToken {
        match self {
            Self::Context => ColorToken::OnSurfaceVariant,
            Self::Added | Self::Success => ColorToken::Success,
            Self::Removed => ColorToken::Error,
            Self::Accent => ColorToken::Primary,
            Self::Plain => ColorToken::OnSurface,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct DetailLine {
    pub(super) tone: LineTone,
    pub(super) text: Cow<'static, str>,
}

impl DetailLine {
    pub(super) const fn borrowed(tone: LineTone, text: &'static str) -> Self {
        Self {
            tone,
            text: Cow::Borrowed(text),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlashAction {
    Diff,
    Test,
    Plan,
    Bench,
    Model,
    Clear,
}

#[derive(Clone, Copy)]
pub(super) struct SlashCommand {
    pub(super) name: &'static str,
    pub(super) desc: &'static str,
    pub(super) action: SlashAction,
}

pub(super) const SLASH_COMMANDS: [SlashCommand; MAX_SLASH_COMMANDS] = [
    SlashCommand {
        name: "/diff",
        desc: "Stream a staged patch preview card",
        action: SlashAction::Diff,
    },
    SlashCommand {
        name: "/test",
        desc: "Run tui_backend verification suite",
        action: SlashAction::Test,
    },
    SlashCommand {
        name: "/plan",
        desc: "Draft a 3-step implementation plan",
        action: SlashAction::Plan,
    },
    SlashCommand {
        name: "/bench",
        desc: "Report ESP32-S3 / TUI ANSI diff bytes",
        action: SlashAction::Bench,
    },
    SlashCommand {
        name: "/model",
        desc: "Cycle active inference model",
        action: SlashAction::Model,
    },
    SlashCommand {
        name: "/clear",
        desc: "Reset transcript to welcome state",
        action: SlashAction::Clear,
    },
];

pub(super) const STARTER_READ_LINES: [DetailLine; 4] = [
    DetailLine::borrowed(
        LineTone::Context,
        "142 | let mut any_cell_changed = full || clear_sixel;",
    ),
    DetailLine::borrowed(LineTone::Context, "144 | for idx in 0..total {"),
    DetailLine::borrowed(
        LineTone::Accent,
        "145 |   if !grid.cells_equal(idx) { any_cell_changed = true; break; }",
    ),
    DetailLine::borrowed(
        LineTone::Context,
        "151 | if !any_cell_changed && !cursor_changed { return &self.out; }",
    ),
];

pub(super) const STARTER_EDIT_LINES: [DetailLine; 4] = [
    DetailLine::borrowed(
        LineTone::Context,
        "@@ -248,3 +248,5 @@ impl<I, F> MemoryTuiSurface<I, F>",
    ),
    DetailLine::borrowed(
        LineTone::Removed,
        "-  &self.ansi_log[self.last_frame_start..]",
    ),
    DetailLine::borrowed(
        LineTone::Added,
        "+  if self.record_ansi_log { &self.ansi_log[self.last_frame_start..] }",
    ),
    DetailLine::borrowed(LineTone::Added, "+  else { self.encoder.last_bytes() }"),
];

pub(super) const STARTER_TEST_LINES: [DetailLine; 3] = [
    DetailLine::borrowed(
        LineTone::Success,
        "ok  headless_tui_renders_cjk_emoji_spans_and_tabs_with_auto_fonts",
    ),
    DetailLine::borrowed(
        LineTone::Success,
        "ok  native_1x1_ui_macro_widgets_borders_and_focus_work",
    ),
    DetailLine::borrowed(
        LineTone::Context,
        "result: 20 passed  0 failed  0 B idle  0 steady allocs",
    ),
];

pub(super) const DIFF_STREAM_LINES: [DetailLine; 4] = [
    DetailLine::borrowed(
        LineTone::Context,
        "@@ -148,4 +148,6 @@ impl AnsiDiffEncoder",
    ),
    DetailLine::borrowed(
        LineTone::Removed,
        "-  if !any_cell_changed && !cursor_changed {",
    ),
    DetailLine::borrowed(
        LineTone::Added,
        "+  if !any_cell_changed && !cursor_changed && !emit_images && !clear_kitty {",
    ),
    DetailLine::borrowed(
        LineTone::Added,
        "+      return &self.out; // 0 B idle fast path",
    ),
];

pub(super) const TEST_STREAM_LINES: [DetailLine; 4] = [
    DetailLine::borrowed(
        LineTone::Context,
        "running 20 tests (mirui_render_text::tui_backend)",
    ),
    DetailLine::borrowed(LineTone::Success, "ok  ansi_diff_idle_emits_zero_bytes"),
    DetailLine::borrowed(LineTone::Success, "ok  box_drawing_junction_merging"),
    DetailLine::borrowed(LineTone::Success, "ok  20 passed  0 failed  0 B idle"),
];

pub(super) const PLAN_STREAM_LINES: [DetailLine; 3] = [
    DetailLine::borrowed(
        LineTone::Accent,
        "[1] Audit ansi_diff idle scan & DEC 2026 envelope skip",
    ),
    DetailLine::borrowed(
        LineTone::Plain,
        "[2] Verify Scrollbar reserve gutter across 80x24 / 100x30 / 120x36",
    ),
    DetailLine::borrowed(
        LineTone::Success,
        "[3] Lock MemoryTuiSurface dark/light & 0 B idle regressions",
    ),
];

pub(super) const BENCH_STREAM_LINES: [DetailLine; 4] = [
    DetailLine::borrowed(
        LineTone::Context,
        "target: 100x30 TrueColor TUI / ESP32-S3 bridge",
    ),
    DetailLine::borrowed(LineTone::Plain, "full redraw    : 4.8 KB  (initial paint)"),
    DetailLine::borrowed(
        LineTone::Accent,
        "spinner tick   : 19 B    (single cell SGR delta)",
    ),
    DetailLine::borrowed(
        LineTone::Success,
        "idle frame     : 0 B     (0 heap allocs / frame)",
    ),
];

// Marker components for zero-World typed queries inside `#[event]` and `#[system]`.
#[crate::component]
pub(super) struct ComposerInputMarker;

#[crate::component]
pub(super) struct TranscriptScrollMarker;
