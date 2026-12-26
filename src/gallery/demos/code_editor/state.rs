//! Reactive HUD state and semantic colour tones for the 100,000-line `CodeEditor` demo.

use crate::ui::theme::ColorToken;
use crate::ui::widgets::code_editor::{LineNumberMode, SyntaxLanguage};

use super::corpus::INITIAL_LINE_COUNT;

/// Short 1-word toolbar label for the active [`SyntaxLanguage`].
#[must_use]
pub(super) const fn language_short(language: SyntaxLanguage) -> &'static str {
    match language {
        SyntaxLanguage::Rust => "Rust",
        SyntaxLanguage::Python => "Py",
        SyntaxLanguage::Json => "JSON",
        SyntaxLanguage::Toml => "TOML",
        SyntaxLanguage::Markdown => "MD",
        SyntaxLanguage::Diff => "Diff",
        SyntaxLanguage::CLike => "C",
        SyntaxLanguage::Plain => "Txt",
    }
}

/// Full display name for the active [`SyntaxLanguage`].
#[must_use]
pub(super) const fn language_name(language: SyntaxLanguage) -> &'static str {
    match language {
        SyntaxLanguage::Rust => "Rust",
        SyntaxLanguage::Python => "Python",
        SyntaxLanguage::Json => "JSON",
        SyntaxLanguage::Toml => "TOML",
        SyntaxLanguage::Markdown => "Markdown",
        SyntaxLanguage::Diff => "Diff",
        SyntaxLanguage::CLike => "C-Like",
        SyntaxLanguage::Plain => "Plain",
    }
}

/// Semantic tone for phase and status readouts, mapped through the active [`crate::ui::Theme`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PhaseTone {
    #[default]
    Primary,
    Secondary,
    Success,
    Tertiary,
    Error,
}

impl PhaseTone {
    #[inline]
    #[must_use]
    pub const fn token(self) -> ColorToken {
        match self {
            Self::Primary => ColorToken::Primary,
            Self::Secondary => ColorToken::Secondary,
            Self::Success => ColorToken::Success,
            Self::Tertiary => ColorToken::Tertiary,
            Self::Error => ColorToken::Error,
        }
    }
}

/// Observable HUD state synced from `CodeEditor` events, toolbar controls, and the showcase driver.
#[crate::model]
pub struct EditorHud {
    #[observe]
    pub(super) phase: &'static str,
    #[observe]
    pub(super) phase_tone: PhaseTone,
    #[observe]
    pub(super) line: u32,
    #[observe]
    pub(super) col: u32,
    #[observe]
    pub(super) scroll_top_line: u32,
    #[observe]
    pub(super) scrolling_mode: bool,
    #[observe]
    pub(super) cursors: u16,
    #[observe]
    pub(super) line_count: u32,
    #[observe]
    pub(super) modified: bool,
    #[observe]
    pub(super) autoplay: bool,
    #[observe]
    pub(super) wrap_enabled: bool,
    #[observe]
    pub(super) line_numbers: LineNumberMode,
    #[observe]
    pub(super) search_active: bool,
    #[observe]
    pub(super) split_view: bool,
    #[observe]
    pub(super) language: SyntaxLanguage,
    #[observe]
    pub(super) read_only: bool,
    #[observe]
    pub(super) info_open: bool,
}

impl EditorHud {
    #[must_use]
    pub fn new(autoplay: bool) -> Self {
        Self {
            phase: if autoplay { "100K" } else { "READY" },
            phase_tone: PhaseTone::Primary,
            line: 1,
            col: 1,
            scroll_top_line: 1,
            scrolling_mode: false,
            cursors: 1,
            line_count: INITIAL_LINE_COUNT as u32,
            modified: false,
            autoplay,
            wrap_enabled: false,
            line_numbers: LineNumberMode::Absolute,
            search_active: false,
            split_view: false,
            language: SyntaxLanguage::Rust,
            read_only: false,
            info_open: false,
        }
    }
}

#[crate::model]
impl EditorHud {
    pub(super) fn set_phase(&mut self, phase: &'static str, tone: PhaseTone, scrolling_mode: bool) {
        self.phase = phase;
        self.phase_tone = tone;
        self.scrolling_mode = scrolling_mode;
    }

    pub(super) fn on_cursor(&mut self, line: u32, col: u32, cursors: u16) {
        self.line = line + 1;
        self.col = col + 1;
        self.cursors = cursors.max(1);
    }

    pub(super) fn set_scroll_top(&mut self, top_line: u32) {
        if self.scroll_top_line != top_line {
            self.scroll_top_line = top_line;
        }
    }

    pub(super) fn on_changed(&mut self, line_count: u32, modified: bool) {
        self.line_count = line_count;
        self.modified = modified;
    }

    pub(super) fn set_autoplay(&mut self, autoplay: bool) {
        self.autoplay = autoplay;
        if !autoplay {
            self.scrolling_mode = false;
            self.phase = "MANUAL";
            self.phase_tone = PhaseTone::Secondary;
        } else {
            self.phase = "AUTO";
            self.phase_tone = PhaseTone::Primary;
        }
    }

    pub(super) fn toggle_autoplay(&mut self) {
        let next = !self.autoplay;
        self.set_autoplay(next);
    }

    pub(super) fn set_wrap(&mut self, enabled: bool) {
        self.wrap_enabled = enabled;
    }

    pub(super) fn set_line_numbers(&mut self, mode: LineNumberMode) {
        self.line_numbers = mode;
    }

    pub(super) fn set_search_active(&mut self, active: bool) {
        self.search_active = active;
    }

    pub(super) fn toggle_split(&mut self) {
        self.split_view = !self.split_view;
    }

    pub(super) fn cycle_language(&mut self) {
        self.language = match self.language {
            SyntaxLanguage::Rust => SyntaxLanguage::Python,
            SyntaxLanguage::Python => SyntaxLanguage::Json,
            SyntaxLanguage::Json => SyntaxLanguage::Toml,
            SyntaxLanguage::Toml => SyntaxLanguage::Markdown,
            SyntaxLanguage::Markdown => SyntaxLanguage::Diff,
            SyntaxLanguage::Diff | SyntaxLanguage::CLike | SyntaxLanguage::Plain => {
                SyntaxLanguage::Rust
            }
        };
    }

    pub(super) fn toggle_read_only(&mut self) {
        self.read_only = !self.read_only;
    }

    pub(super) fn toggle_info(&mut self) {
        self.info_open = !self.info_open;
    }

    pub(super) fn set_info_open(&mut self, open: bool) {
        self.info_open = open;
    }

    pub(super) fn reset_document_state(&mut self) {
        self.line = 1;
        self.col = 1;
        self.scroll_top_line = 1;
        self.scrolling_mode = false;
        self.cursors = 1;
        self.line_count = INITIAL_LINE_COUNT as u32;
        self.modified = false;
        self.wrap_enabled = false;
        self.search_active = false;
        self.line_numbers = LineNumberMode::Absolute;
        self.language = SyntaxLanguage::Rust;
        self.read_only = false;
        self.info_open = false;
    }
}
