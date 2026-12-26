//! Deterministic 9-act virtualized `CodeEditor` showcase script and ECS animation system.
//!
//! Exercises 100,000-line scrolling (line-by-line hold, rapid `PageDown`/`PageUp`, pixel glide,
//! S-curve 50K/100K flywheel warps), live editing, line swapping, `Ctrl+D` dual-cursor typing,
//! viewport search highlights, hybrid line numbers, undo/redo, and zero-copy reset purely through
//! mirui's high-level `CodeEditorCommand` and `scroll_to` seams.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::core::history::HistoryLimits;
use crate::core::model::BindType;
use crate::ecs::commands::DeferredCommands;
use crate::ecs::{DeltaTimeMs, Entity};
use crate::input::event::scroll::ScrollOffset;
use crate::prelude::*;
use crate::ui::IdMap;
use crate::ui::widgets::TextDocument;
use crate::ui::widgets::code_editor::{
    CodeDiagnostic, CodeEditorCommand, GutterMark, GutterMarkKind, LineNumberMode, SearchQuery,
};

use super::corpus::INITIAL_LINE_COUNT;
use super::piece_table::BaseSource;
use super::state::{EditorHud, PhaseTone};

pub(super) const CODE_EDITOR_ID: &str = "code_editor_view";
pub(super) const CODE_EDITOR_SPLIT_ID: &str = "code_editor_split_view";
pub(super) const CODE_EDITOR_POPOVER_ID: &str = "code_editor_caret_popover";

pub(super) fn initial_gutter_marks() -> Vec<GutterMark> {
    vec![
        GutterMark::new(2, GutterMarkKind::Added),
        GutterMark::new(12, GutterMarkKind::Modified),
        GutterMark::new(24, GutterMarkKind::Added),
        GutterMark::new(49_996, GutterMarkKind::Modified),
        GutterMark::new(99_995, GutterMarkKind::Modified),
        GutterMark::new(99_997, GutterMarkKind::Added),
    ]
}

pub(super) fn initial_diagnostics(base: &BaseSource) -> Vec<CodeDiagnostic> {
    let mut diags = Vec::new();
    for (line, is_warn, msg) in [
        (6usize, true, "arithmetic assignment may wrap on u8"),
        (99_996usize, false, "tail entry point at 100k lines"),
    ] {
        let starts = base.line_starts();
        if line + 1 < starts.len() {
            let line_start = starts[line] as usize;
            let line_end = (starts[line + 1] as usize).saturating_sub(1);
            let slice = &base.source()[line_start..line_end];
            let trim_left = slice.len() - slice.trim_start().len();
            let start = line_start + trim_left;
            if start < line_end {
                let diag = if is_warn {
                    CodeDiagnostic::warning(start..line_end, msg)
                } else {
                    CodeDiagnostic::info(start..line_end, msg)
                };
                diags.push(diag);
            }
        }
    }
    diags
}

/// Reset the bound 100,000-line document back to its clean base corpus in `O(1)` time.
pub(super) fn reset_document(
    doc: &<TextDocument as BindType>::Shared,
    hud: &<EditorHud as BindType>::Shared,
    base: &BaseSource,
    editor: Entity,
    with_diagnostics: bool,
    commands: &mut DeferredCommands<'_>,
) {
    doc.disable_history();
    let _ = doc.set_text(base.source());
    doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    doc.mark_saved();
    hud.reset_document_state();
    commands.code_editor(editor, CodeEditorCommand::CollapseCursors);
    commands.code_editor(editor, CodeEditorCommand::SetSearch(SearchQuery::default()));
    commands.code_editor(
        editor,
        CodeEditorCommand::SetLineNumbers(LineNumberMode::Absolute),
    );
    commands.code_editor(
        editor,
        CodeEditorCommand::SetGutterMarks(initial_gutter_marks()),
    );
    if with_diagnostics {
        commands.code_editor(
            editor,
            CodeEditorCommand::SetDiagnostics(initial_diagnostics(base)),
        );
    }
    commands.code_editor(editor, CodeEditorCommand::JumpToLine(0));
    commands.scroll_to(editor, ScrollOffset::default());
}

#[derive(Clone, Copy)]
enum SimOp {
    Banner(&'static str, PhaseTone, bool),
    /// Step cursor lines `start_line + step * k` for `count` repeats.
    StepLines {
        start_line: i32,
        step_lines: i32,
        count: u16,
        interval_ms: u16,
    },
    /// Smooth pixel-level glide scrolling by bell-curve pixel delta per frame.
    PixelGlide {
        frames: u16,
        min_px: i32,
        peak_px: i32,
        dir: i32,
    },
    /// Smooth S-curve flywheel warp directly from current scroll offset to `target_line`.
    FlywheelToLine {
        target_line: u32,
        frames: u16,
    },
    /// Type a literal ASCII string character-by-character via `CodeEditorCommand::InsertText`.
    TypeStr {
        text: &'static str,
        char_ms: u16,
    },
    JumpToLine(u32),
    ToggleComment,
    MoveLinesUp {
        count: u16,
        interval_ms: u16,
    },
    MoveLinesDown {
        count: u16,
        interval_ms: u16,
    },
    SelectNextOccurrence,
    CollapseCursors,
    Search(&'static str),
    FindNext,
    ClearSearch,
    LineNumbers(LineNumberMode),
    Undo {
        count: u16,
        interval_ms: u16,
    },
    Redo {
        count: u16,
        interval_ms: u16,
    },
    Reset,
}

#[derive(Clone, Copy)]
struct DemoStep {
    pause_before_ms: u32,
    op: SimOp,
}

const fn step(pause_before_ms: u32, op: SimOp) -> DemoStep {
    DemoStep {
        pause_before_ms,
        op,
    }
}

const SCRIPT: &[DemoStep] = &[
    // Act 1: Continuous line-by-line auto-scroll (Lines 1 -> 53)
    step(450, SimOp::Banner("HOLD v", PhaseTone::Primary, false)),
    step(
        220,
        SimOp::StepLines {
            start_line: 1,
            step_lines: 1,
            count: 52,
            interval_ms: 48,
        },
    ),
    // Act 2: Rapid PageDown flip-book (+200 lines)
    step(350, SimOp::Banner("PGDN", PhaseTone::Secondary, false)),
    step(
        180,
        SimOp::StepLines {
            start_line: 62,
            step_lines: 10,
            count: 20,
            interval_ms: 95,
        },
    ),
    // Act 3: Smooth 60 FPS pixel-level glide
    step(350, SimOp::Banner("GLIDE", PhaseTone::Success, true)),
    step(
        160,
        SimOp::PixelGlide {
            frames: 90,
            min_px: 2,
            peak_px: 18,
            dir: 1,
        },
    ),
    // Act 4: S-curve flywheel warp to 50,000 + live edit & line comment toggle
    step(320, SimOp::Banner("WARP 50K", PhaseTone::Tertiary, true)),
    step(
        140,
        SimOp::FlywheelToLine {
            target_line: 49_990,
            frames: 88,
        },
    ),
    step(180, SimOp::JumpToLine(49_996)),
    step(300, SimOp::Banner("MID 50K", PhaseTone::Secondary, false)),
    step(
        140,
        SimOp::TypeStr {
            text: "  let mid = 50_000;\n",
            char_ms: 65,
        },
    ),
    step(260, SimOp::JumpToLine(49_996)),
    step(300, SimOp::Banner("COMM", PhaseTone::Secondary, false)),
    step(260, SimOp::ToggleComment),
    step(550, SimOp::ToggleComment),
    step(
        320,
        SimOp::Undo {
            count: 1,
            interval_ms: 0,
        },
    ),
    // Act 5: Second flywheel warp to 100,000 lines
    step(320, SimOp::Banner("WARP 100K", PhaseTone::Error, true)),
    step(
        140,
        SimOp::FlywheelToLine {
            target_line: 99_989,
            frames: 88,
        },
    ),
    step(180, SimOp::JumpToLine(99_995)),
    // Act 6: Live insert & Alt-Swap lines at Line 99,996
    step(320, SimOp::Banner("EDIT100K", PhaseTone::Success, false)),
    step(
        140,
        SimOp::TypeStr {
            text: "  let ok = 0xC3;\n",
            char_ms: 70,
        },
    ),
    step(240, SimOp::JumpToLine(99_995)),
    step(340, SimOp::Banner("SWAP ^", PhaseTone::Secondary, false)),
    step(
        220,
        SimOp::MoveLinesUp {
            count: 2,
            interval_ms: 340,
        },
    ),
    step(340, SimOp::Banner("SWAP v", PhaseTone::Secondary, false)),
    step(
        220,
        SimOp::MoveLinesDown {
            count: 2,
            interval_ms: 340,
        },
    ),
    // Act 7: Dual-cursor selection (`SelectNextOccurrence`) & simultaneous typing
    step(360, SimOp::Banner("2xCUR", PhaseTone::Tertiary, false)),
    step(160, SimOp::JumpToLine(99_995)),
    step(160, SimOp::Search("let")),
    step(180, SimOp::FindNext),
    step(320, SimOp::SelectNextOccurrence),
    step(
        420,
        SimOp::TypeStr {
            text: "let mut",
            char_ms: 95,
        },
    ),
    step(750, SimOp::Banner("UNDO 2x", PhaseTone::Primary, false)),
    step(
        260,
        SimOp::Undo {
            count: 1,
            interval_ms: 0,
        },
    ),
    step(320, SimOp::CollapseCursors),
    step(120, SimOp::ClearSearch),
    // Act 8: Viewport search highlight + Hybrid line numbers + Undo/Redo
    step(300, SimOp::Banner("FIND", PhaseTone::Primary, false)),
    step(140, SimOp::JumpToLine(99_992)),
    step(200, SimOp::Search("let")),
    step(500, SimOp::FindNext),
    step(500, SimOp::FindNext),
    step(480, SimOp::ClearSearch),
    step(300, SimOp::Banner("HYB#", PhaseTone::Tertiary, false)),
    step(220, SimOp::LineNumbers(LineNumberMode::Hybrid)),
    step(820, SimOp::LineNumbers(LineNumberMode::Absolute)),
    step(260, SimOp::Banner("UNDO", PhaseTone::Primary, false)),
    step(
        220,
        SimOp::Undo {
            count: 3,
            interval_ms: 300,
        },
    ),
    step(400, SimOp::Banner("REDO", PhaseTone::Success, false)),
    step(
        220,
        SimOp::Redo {
            count: 2,
            interval_ms: 300,
        },
    ),
    // Act 9: Rapid PageUp burst + reverse flywheel rewind to Line 1 + zero-copy reset
    step(350, SimOp::Banner("PGUP", PhaseTone::Secondary, false)),
    step(
        180,
        SimOp::StepLines {
            start_line: 99_980,
            step_lines: -10,
            count: 14,
            interval_ms: 90,
        },
    ),
    step(320, SimOp::Banner("REWIND", PhaseTone::Error, true)),
    step(
        140,
        SimOp::FlywheelToLine {
            target_line: 0,
            frames: 108,
        },
    ),
    step(260, SimOp::Reset),
];

/// Symmetrical bell-curve pixel delta per frame: rises from `min_px` to `peak_px` and back.
#[must_use]
pub fn bell_curve_px(frame: u16, total_frames: u16, min_px: i32, peak_px: i32) -> i32 {
    if total_frames <= 1 {
        return peak_px;
    }
    let t = i64::from(frame);
    let n = i64::from(total_frames - 1);
    let num = 4 * t * (n - t);
    let den = n * n;
    let bell_q12 = (num << 12) / den;
    let smooth_q12 = (bell_q12 * bell_q12) >> 12;
    let span = i64::from((peak_px - min_px).max(0));
    min_px + ((span * smooth_q12) >> 12) as i32
}

/// Quintic smootherstep `6u^5 - 15u^4 + 10u^3` evaluated in fixed Q16 (`0..=65536`).
///
/// Its derivative `30u^2(1-u)^2` is a smooth bell curve, guaranteeing exact arrival on target
/// lines with silky ease-in and ease-out at any font line height.
#[must_use]
pub fn smootherstep_q16(step_idx: u16, total_steps: u16) -> i64 {
    if total_steps == 0 || step_idx >= total_steps {
        return 65_536;
    }
    let u = (i64::from(step_idx) << 16) / i64::from(total_steps);
    let u2 = (u * u) >> 16;
    let u3 = (u2 * u) >> 16;
    let u4 = (u3 * u) >> 16;
    let u5 = (u4 * u) >> 16;
    (6 * u5 - 15 * u4 + 10 * u3).clamp(0, 65_536)
}

#[derive(Clone, Copy)]
enum RepeatKind {
    Lines { start_line: i32, step_lines: i32 },
    MoveUp,
    MoveDown,
    Undo,
    Redo,
}

#[derive(Clone, Copy)]
enum ActiveMotion {
    Idle {
        wait_ms: u32,
    },
    Repeat {
        kind: RepeatKind,
        done: u16,
        count: u16,
        interval_ms: u16,
        cooldown_ms: u32,
    },
    TypeStr {
        text: &'static str,
        byte_idx: usize,
        char_ms: u16,
        cooldown_ms: u32,
    },
    PixelGlide {
        frame: u16,
        total_frames: u16,
        min_px: i32,
        peak_px: i32,
        dir: i32,
        current_y_px: i32,
    },
    Flywheel {
        frame: u16,
        total_frames: u16,
        start_y_px: i32,
        target_y_px: i32,
    },
}

/// Resource owning the showcase script cursor, base corpus reference, and layout metrics.
pub struct ShowcasePlayer {
    pub(super) base: BaseSource,
    pub(super) line_height_px: i32,
    pub(super) with_diagnostics: bool,
    focused_once: bool,
    step_idx: usize,
    completed_cycles: u32,
    motion: ActiveMotion,
}

impl ShowcasePlayer {
    pub(super) fn new(base: BaseSource, line_height_px: i32, with_diagnostics: bool) -> Self {
        Self {
            base,
            line_height_px: line_height_px.max(1),
            with_diagnostics,
            focused_once: false,
            step_idx: 0,
            completed_cycles: 0,
            motion: ActiveMotion::Idle {
                wait_ms: SCRIPT[0].pause_before_ms,
            },
        }
    }

    pub(super) fn reset_script(&mut self) {
        self.step_idx = 0;
        self.motion = ActiveMotion::Idle {
            wait_ms: SCRIPT[0].pause_before_ms,
        };
    }

    #[cfg(test)]
    pub(crate) fn completed_cycles(&self) -> u32 {
        self.completed_cycles
    }
}

#[crate::system(order = Animation)]
#[allow(clippy::too_many_arguments)]
pub(super) fn drive_showcase(
    hud: model!(EditorHud),
    doc: model!(TextDocument),
    delta: res!(DeltaTimeMs),
    ids: res!(IdMap),
    player: res!(mut ShowcasePlayer),
    scrollers: query!(ScrollOffset),
    commands: commands!(),
) {
    let Some(editor) = ids.get(CODE_EDITOR_ID) else {
        return;
    };

    if !player.focused_once {
        player.focused_once = true;
        commands.focus(editor);
    }

    let current_y_px = scrollers
        .get(editor)
        .map_or(0, |offset| offset.y.to_int().max(0));
    let top_line = ((current_y_px / player.line_height_px) as u32)
        .saturating_add(1)
        .min(hud.line_count().max(1));
    hud.set_scroll_top(top_line);

    if !hud.autoplay() {
        return;
    }

    let dt_ms = u32::from(delta.0.clamp(1, 50));
    let line_height_px = player.line_height_px;
    let mut advance_step = false;

    match &mut player.motion {
        ActiveMotion::Idle { wait_ms } => {
            *wait_ms = wait_ms.saturating_sub(dt_ms);
            if *wait_ms == 0 {
                let op = SCRIPT[player.step_idx].op;
                match op {
                    SimOp::Banner(label, tone, scrolling) => {
                        hud.set_phase(label, tone, scrolling);
                        advance_step = true;
                    }
                    SimOp::StepLines {
                        start_line,
                        step_lines,
                        count,
                        interval_ms,
                    } => {
                        player.motion = ActiveMotion::Repeat {
                            kind: RepeatKind::Lines {
                                start_line,
                                step_lines,
                            },
                            done: 0,
                            count,
                            interval_ms,
                            cooldown_ms: 0,
                        };
                    }
                    SimOp::PixelGlide {
                        frames,
                        min_px,
                        peak_px,
                        dir,
                    } => {
                        player.motion = ActiveMotion::PixelGlide {
                            frame: 0,
                            total_frames: frames,
                            min_px,
                            peak_px,
                            dir,
                            current_y_px,
                        };
                    }
                    SimOp::FlywheelToLine {
                        target_line,
                        frames,
                    } => {
                        let target_y_px = (target_line as i32)
                            .saturating_mul(player.line_height_px)
                            .max(0);
                        player.motion = ActiveMotion::Flywheel {
                            frame: 0,
                            total_frames: frames,
                            start_y_px: current_y_px,
                            target_y_px,
                        };
                    }
                    SimOp::TypeStr { text, char_ms } => {
                        player.motion = ActiveMotion::TypeStr {
                            text,
                            byte_idx: 0,
                            char_ms,
                            cooldown_ms: 0,
                        };
                    }
                    SimOp::JumpToLine(line) => {
                        commands.code_editor(editor, CodeEditorCommand::JumpToLine(line));
                        advance_step = true;
                    }
                    SimOp::ToggleComment => {
                        commands.code_editor(editor, CodeEditorCommand::ToggleLineComment);
                        advance_step = true;
                    }
                    SimOp::MoveLinesUp { count, interval_ms } => {
                        player.motion = ActiveMotion::Repeat {
                            kind: RepeatKind::MoveUp,
                            done: 0,
                            count,
                            interval_ms,
                            cooldown_ms: 0,
                        };
                    }
                    SimOp::MoveLinesDown { count, interval_ms } => {
                        player.motion = ActiveMotion::Repeat {
                            kind: RepeatKind::MoveDown,
                            done: 0,
                            count,
                            interval_ms,
                            cooldown_ms: 0,
                        };
                    }
                    SimOp::SelectNextOccurrence => {
                        commands.code_editor(editor, CodeEditorCommand::SelectNextOccurrence);
                        advance_step = true;
                    }
                    SimOp::CollapseCursors => {
                        commands.code_editor(editor, CodeEditorCommand::CollapseCursors);
                        advance_step = true;
                    }
                    SimOp::Search(query) => {
                        hud.set_search_active(true);
                        commands.code_editor(
                            editor,
                            CodeEditorCommand::SetSearch(SearchQuery::new(query)),
                        );
                        advance_step = true;
                    }
                    SimOp::FindNext => {
                        commands.code_editor(editor, CodeEditorCommand::FindNext);
                        advance_step = true;
                    }
                    SimOp::ClearSearch => {
                        hud.set_search_active(false);
                        commands.code_editor(
                            editor,
                            CodeEditorCommand::SetSearch(SearchQuery::default()),
                        );
                        advance_step = true;
                    }
                    SimOp::LineNumbers(mode) => {
                        hud.set_line_numbers(mode);
                        commands.code_editor(editor, CodeEditorCommand::SetLineNumbers(mode));
                        advance_step = true;
                    }
                    SimOp::Undo { count, interval_ms } => {
                        player.motion = ActiveMotion::Repeat {
                            kind: RepeatKind::Undo,
                            done: 0,
                            count,
                            interval_ms,
                            cooldown_ms: 0,
                        };
                    }
                    SimOp::Redo { count, interval_ms } => {
                        player.motion = ActiveMotion::Repeat {
                            kind: RepeatKind::Redo,
                            done: 0,
                            count,
                            interval_ms,
                            cooldown_ms: 0,
                        };
                    }
                    SimOp::Reset => {
                        reset_document(
                            doc,
                            hud,
                            &player.base,
                            editor,
                            player.with_diagnostics,
                            &mut commands,
                        );
                        hud.set_phase("RESET", PhaseTone::Primary, false);
                        advance_step = true;
                    }
                }
            }
        }
        ActiveMotion::Repeat {
            kind,
            done,
            count,
            interval_ms,
            cooldown_ms,
        } => {
            *cooldown_ms = cooldown_ms.saturating_sub(dt_ms);
            if *cooldown_ms == 0 {
                match *kind {
                    RepeatKind::Lines {
                        start_line,
                        step_lines,
                    } => {
                        let line = (start_line + i32::from(*done) * step_lines)
                            .clamp(0, (INITIAL_LINE_COUNT - 1) as i32)
                            as u32;
                        commands.code_editor(editor, CodeEditorCommand::JumpToLine(line));
                    }
                    RepeatKind::MoveUp => {
                        commands.code_editor(editor, CodeEditorCommand::MoveLinesUp);
                    }
                    RepeatKind::MoveDown => {
                        commands.code_editor(editor, CodeEditorCommand::MoveLinesDown);
                    }
                    RepeatKind::Undo => {
                        commands.code_editor(editor, CodeEditorCommand::Undo);
                    }
                    RepeatKind::Redo => {
                        commands.code_editor(editor, CodeEditorCommand::Redo);
                    }
                }
                *done += 1;
                if *done >= *count {
                    advance_step = true;
                } else {
                    *cooldown_ms = u32::from(*interval_ms);
                }
            }
        }
        ActiveMotion::TypeStr {
            text,
            byte_idx,
            char_ms,
            cooldown_ms,
        } => {
            *cooldown_ms = cooldown_ms.saturating_sub(dt_ms);
            if *cooldown_ms == 0 {
                if let Some(ch) = text[*byte_idx..].chars().next() {
                    let mut buf = [0u8; 4];
                    let piece = ch.encode_utf8(&mut buf);
                    commands
                        .code_editor(editor, CodeEditorCommand::InsertText(String::from(piece)));
                    *byte_idx += ch.len_utf8();
                }
                if *byte_idx >= text.len() {
                    advance_step = true;
                } else {
                    *cooldown_ms = u32::from(*char_ms);
                }
            }
        }
        ActiveMotion::PixelGlide {
            frame,
            total_frames,
            min_px,
            peak_px,
            dir,
            current_y_px: glide_y,
        } => {
            let delta_px = bell_curve_px(*frame, *total_frames, *min_px, *peak_px);
            let max_y_px = (INITIAL_LINE_COUNT as i32).saturating_mul(line_height_px);
            *glide_y = (*glide_y + delta_px * *dir).clamp(0, max_y_px);
            commands.scroll_to(
                editor,
                ScrollOffset {
                    x: Fixed::ZERO,
                    y: Fixed::from_int(*glide_y),
                },
            );
            *frame += 1;
            if *frame >= *total_frames {
                advance_step = true;
            }
        }
        ActiveMotion::Flywheel {
            frame,
            total_frames,
            start_y_px,
            target_y_px,
        } => {
            *frame += 1;
            let weight_q16 = smootherstep_q16(*frame, *total_frames);
            let span = i64::from(*target_y_px) - i64::from(*start_y_px);
            let next_y = i64::from(*start_y_px) + ((span * weight_q16) >> 16);
            let next_y_px = next_y.clamp(0, i64::from(i32::MAX / 512)) as i32;
            commands.scroll_to(
                editor,
                ScrollOffset {
                    x: Fixed::ZERO,
                    y: Fixed::from_int(next_y_px),
                },
            );
            if *frame >= *total_frames {
                advance_step = true;
            }
        }
    }

    if advance_step {
        player.step_idx += 1;
        if player.step_idx >= SCRIPT.len() {
            player.step_idx = 0;
            player.completed_cycles = player.completed_cycles.saturating_add(1);
        }
        player.motion = ActiveMotion::Idle {
            wait_ms: SCRIPT[player.step_idx].pause_before_ms,
        };
    }
}
