//! Declarative `ui!` compositions for the responsive desktop and `128×128` compact `CodeEditor` demos.

use alloc::format;
use alloc::vec::Vec;

use crate::prelude::*;
use crate::render::font::FontToken;
use crate::ui::IgnoreHitTest;
use crate::ui::layout::{AlignItems, JustifyContent};
use crate::ui::widgets::code_editor::{
    Changed as CodeEditorChanged, CodeDiagnostic, CodeEditorCommand, CursorMoved, GutterConfig,
    IndentStyle, LineNumberMode, SearchQuery, SyntaxLanguage, SyntaxTheme,
};
use crate::ui::widgets::text::{ParagraphStyle, TabSize, TextStyle};
use crate::ui::widgets::{ButtonSize, CodeWrap, Scrollbar, TextDocument};

use super::script::{CODE_EDITOR_ID, ShowcasePlayer, initial_gutter_marks, reset_document};
use super::state::{EditorHud, PhaseTone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolbarAction {
    Top,
    Jump50k,
    Jump100k,
    MultiCursor,
    Find,
    LineNumbers,
    Wrap,
    Reset,
}

impl ToolbarAction {
    const ALL: [Self; 8] = [
        Self::Top,
        Self::Jump50k,
        Self::Jump100k,
        Self::MultiCursor,
        Self::Find,
        Self::LineNumbers,
        Self::Wrap,
        Self::Reset,
    ];

    const fn id(self) -> &'static str {
        match self {
            Self::Top => "code_editor_top",
            Self::Jump50k => "code_editor_50k",
            Self::Jump100k => "code_editor_100k",
            Self::MultiCursor => "code_editor_2x",
            Self::Find => "code_editor_find",
            Self::LineNumbers => "code_editor_lines",
            Self::Wrap => "code_editor_wrap",
            Self::Reset => "code_editor_reset",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Jump50k => "50K",
            Self::Jump100k => "100K",
            Self::MultiCursor => "2x",
            Self::Find => "Find",
            Self::LineNumbers => "Hyb#",
            Self::Wrap => "Wrap",
            Self::Reset => "Reset",
        }
    }

    fn is_active(self, hud: &<EditorHud as crate::core::model::BindType>::Shared) -> bool {
        match self {
            Self::MultiCursor => hud.cursors() > 1,
            Self::Find => hud.search_active(),
            Self::LineNumbers => hud.line_numbers() != LineNumberMode::Absolute,
            Self::Wrap => hud.wrap_enabled(),
            Self::Top | Self::Jump50k | Self::Jump100k | Self::Reset => false,
        }
    }
}

fn pixel_syntax_theme() -> SyntaxTheme {
    SyntaxTheme::themed().with_kind(
        crate::ui::widgets::code_editor::HighlightKind::Comment,
        ColorToken::OnSurfaceVariant,
        TextStyle::PLAIN,
    )
}

#[event]
fn on_editor_changed(
    hud: model!(EditorHud),
    doc: model!(TextDocument),
    ev: event!(CodeEditorChanged),
) {
    hud.on_changed(ev.line_count, !doc.is_clean());
}

#[event]
fn on_editor_cursor(hud: model!(EditorHud), ev: event!(CursorMoved)) {
    hud.on_cursor(ev.line, ev.column, ev.cursors);
}

#[event]
fn on_toolbar_action(
    hud: model!(EditorHud),
    doc: model!(TextDocument),
    action: ToolbarAction,
    ids: res!(crate::ui::IdMap),
    player: res!(mut ShowcasePlayer),
    commands: commands!(),
) {
    hud.set_autoplay(false);
    let Some(editor) = ids.get(CODE_EDITOR_ID) else {
        return;
    };
    match action {
        ToolbarAction::Top => {
            hud.set_phase("TOP", PhaseTone::Primary, false);
            commands.code_editor(editor, CodeEditorCommand::JumpToLine(0));
        }
        ToolbarAction::Jump50k => {
            hud.set_phase("50K", PhaseTone::Tertiary, false);
            commands.code_editor(editor, CodeEditorCommand::JumpToLine(49_996));
        }
        ToolbarAction::Jump100k => {
            hud.set_phase("100K", PhaseTone::Error, false);
            commands.code_editor(editor, CodeEditorCommand::JumpToLine(99_995));
        }
        ToolbarAction::MultiCursor => {
            if hud.cursors() > 1 {
                hud.set_phase("1x CUR", PhaseTone::Secondary, false);
                commands.code_editor(editor, CodeEditorCommand::CollapseCursors);
            } else {
                hud.set_phase("2x CUR", PhaseTone::Tertiary, false);
                commands.code_editor(editor, CodeEditorCommand::AddCursorBelow);
            }
        }
        ToolbarAction::Find => {
            let next = !hud.search_active();
            hud.set_search_active(next);
            if next {
                hud.set_phase("FIND let", PhaseTone::Primary, false);
                commands.code_editor(
                    editor,
                    CodeEditorCommand::SetSearch(SearchQuery::new("let")),
                );
                commands.code_editor(editor, CodeEditorCommand::FindNext);
            } else {
                hud.set_phase("MANUAL", PhaseTone::Secondary, false);
                commands.code_editor(editor, CodeEditorCommand::SetSearch(SearchQuery::default()));
            }
        }
        ToolbarAction::LineNumbers => {
            let next = match hud.line_numbers() {
                LineNumberMode::Absolute => LineNumberMode::Hybrid,
                LineNumberMode::Hybrid => LineNumberMode::Relative,
                LineNumberMode::Relative | LineNumberMode::None => LineNumberMode::Absolute,
            };
            hud.set_line_numbers(next);
            let label = match next {
                LineNumberMode::Absolute => "ABS#",
                LineNumberMode::Hybrid => "HYB#",
                LineNumberMode::Relative => "REL#",
                LineNumberMode::None => "NO#",
            };
            hud.set_phase(label, PhaseTone::Tertiary, false);
            commands.code_editor(editor, CodeEditorCommand::SetLineNumbers(next));
        }
        ToolbarAction::Wrap => {
            let next = !hud.wrap_enabled();
            hud.set_wrap(next);
            hud.set_phase(
                if next { "WRAP" } else { "NOWRAP" },
                PhaseTone::Secondary,
                false,
            );
            commands.code_editor(
                editor,
                CodeEditorCommand::SetWrap(if next {
                    CodeWrap::Viewport
                } else {
                    CodeWrap::None
                }),
            );
        }
        ToolbarAction::Reset => {
            player.reset_script();
            reset_document(
                doc,
                hud,
                &player.base,
                editor,
                player.with_diagnostics,
                &mut commands,
            );
            hud.set_phase("RESET", PhaseTone::Success, false);
        }
    }
    commands.focus(editor);
}

#[event]
fn toggle_autoplay_action(hud: model!(EditorHud), player: res!(mut ShowcasePlayer)) {
    hud.toggle_autoplay();
    if hud.autoplay() {
        player.reset_script();
    }
}

#[compose]
fn toolbar_button(
    action: ToolbarAction,
    hud: model!(EditorHud),
    doc: model!(TextDocument),
) -> Entity {
    let hud_fill = hud.clone();
    let hud_text = hud.clone();
    ui! {
        Button (
            id: action.id(),
            size: ButtonSize::Custom,
            grow: 1,
            height: 22,
            padding: (2, 0),
            border_radius: 5,
            border: (ColorToken::Outline, 1),
            normal_color: ${
                if action.is_active(&hud_fill) {
                    ColorToken::Primary
                } else {
                    ColorToken::SurfaceVariant
                }
            },
            pressed_color: ColorToken::Primary,
            text_color: ColorToken::OnSurface,
            style: StylePreset::CENTER
        ) [
            PointerFocus::Preserve,
        ] {
            Text (
                action.label(),
                grow: 1,
                height: Dimension::FULL,
                font_size: 10,
                text_color: ${
                    if action.is_active(&hud_text) {
                        ColorToken::OnPrimary
                    } else {
                        ColorToken::OnSurface
                    }
                },
                paragraph: ParagraphStyle::label()
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_toolbar_action::callback(hud, doc, action))
    }
}

//~focus-start
/// Responsive 100,000-line `CodeEditor` workbench for desktop, tablet, and Web viewports.
#[compose]
pub fn build_widgets(
    hud: model!(EditorHud),
    doc: model!(TextDocument),
    diagnostics: Vec<CodeDiagnostic>,
) {
    let h_title = hud.clone();
    let h_dot = hud.clone();
    let h_count = hud.clone();
    let h_auto_fill = hud.clone();
    let h_auto_dot = hud.clone();
    let h_auto_text = hud.clone();
    let h_auto_col = hud.clone();
    let h_phase = hud.clone();
    let h_phase_col = hud.clone();
    let h_meta = hud.clone();
    let h_pos = hud.clone();
    let h_changed = hud.clone();
    let h_cursor = hud.clone();
    let doc_changed = doc.clone();

    ui! {
        Column (
            id: "code_editor_shell",
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: ColorToken::Surface
        ) {
            Row (
                width: Dimension::FULL,
                height: 28,
                padding: (8, 0),
                bg_color: ColorToken::SurfaceVariant,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Row (gap: 6, align: AlignItems::Center) {
                    View (
                        frame: 6,
                        border_radius: 3,
                        bg_color: ${ if h_dot.modified() { ColorToken::Primary } else { ColorToken::Success } }
                    ) [
                        IgnoreHitTest,
                    ]
                    Text (
                        ${ if h_title.modified() { "100k.rs*" } else { "100k.rs" } },
                        font_size: 12,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Text (
                        ${ format!("{} lines", h_count.line_count()) },
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                }
                Button (
                    id: "code_editor_autoplay",
                    size: ButtonSize::Custom,
                    frame: (64, 20),
                    padding: (6, 0),
                    border_radius: 10,
                    border: (ColorToken::Outline, 1),
                    normal_color: ${ if h_auto_fill.autoplay() { ColorToken::Primary } else { ColorToken::Surface } },
                    pressed_color: ColorToken::Primary,
                    text_color: ColorToken::OnSurface,
                    style: StylePreset::CENTER,
                    column_gap: 4
                ) [
                    PointerFocus::Preserve,
                ] {
                    View (
                        frame: 5,
                        border_radius: 2,
                        bg_color: ${
                            if h_auto_dot.autoplay() {
                                ColorToken::OnPrimary
                            } else {
                                ColorToken::OnSurfaceVariant
                            }
                        }
                    ) [
                        IgnoreHitTest,
                    ]
                    Text (
                        ${ if h_auto_text.autoplay() { "Auto" } else { "Manual" } },
                        font_size: 10,
                        text_color: ${ if h_auto_col.autoplay() { ColorToken::OnPrimary } else { ColorToken::OnSurface } },
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(toggle_autoplay_action::callback(hud.clone()))
            }
            View (width: Dimension::FULL, height: 1, bg_color: ColorToken::Outline)
            Row (
                width: Dimension::FULL,
                height: 28,
                padding: (6, 3),
                gap: 4,
                bg_color: ColorToken::Surface,
                align: AlignItems::Center
            ) {
                walk ToolbarAction::ALL with action {
                    toolbar_button (action, hud.clone(), doc.clone())
                }
            }
            View (width: Dimension::FULL, height: 1, bg_color: ColorToken::Outline)
            CodeEditor (
                id: CODE_EDITOR_ID,
                grow: Fixed::ONE,
                width: Dimension::FULL,
                font: FontToken::Mono,
                font_size: 12,
                bg_color: ColorToken::Surface,
                document: doc.clone(),
                syntax: SyntaxLanguage::Rust,
                syntax_theme: pixel_syntax_theme(),
                soft_wrap: CodeWrap::None,
                gutter: GutterConfig {
                    line_numbers: LineNumberMode::Absolute,
                    diagnostics: true,
                    diff_markers: true,
                    min_digits: 6,
                },
                indent: IndentStyle::spaces(2),
                tab_size: TabSize::spaces(2),
                gutter_marks: initial_gutter_marks(),
                diagnostics: diagnostics
            ) [
                Scrollbar::vertical(),
            ]
                on CodeEditor::Changed(on_editor_changed::callback(h_changed, doc_changed))
                on CodeEditor::CursorMoved(on_editor_cursor::callback(h_cursor))
            View (width: Dimension::FULL, height: 1, bg_color: ColorToken::Outline)
            Row (
                width: Dimension::FULL,
                height: 22,
                padding: (8, 0),
                bg_color: ColorToken::SurfaceVariant,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Text (
                        ${ h_phase.phase() },
                        font_size: 11,
                        text_color: ${ h_phase_col.phase_tone().token() },
                        paragraph: ParagraphStyle::label_start()
                    )
                    Text (
                        ${
                            if h_meta.cursors() > 1 {
                                format!("Rust {}x CUR", h_meta.cursors())
                            } else {
                                alloc::string::String::from("Rust PieceTable")
                            }
                        },
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                }
                Text (
                    ${
                        if h_pos.scrolling_mode() {
                            format!("~Ln {}", h_pos.scroll_top_line())
                        } else {
                            format!("Ln {}:{}", h_pos.line(), h_pos.col())
                        }
                    },
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_end()
                )
            }
        }
    };
}
//~focus-end

/// Native `128×128` MCU layout using 1× pixel-aligned `5×8` monospace glyphs.
#[compose]
pub fn build_compact_widgets(hud: model!(EditorHud), doc: model!(TextDocument)) {
    let h_title = hud.clone();
    let h_lines = hud.clone();
    let h_lines_col = hud.clone();
    let h_phase = hud.clone();
    let h_phase_col = hud.clone();
    let h_pos = hud.clone();
    let h_changed = hud.clone();
    let h_cursor = hud.clone();
    let doc_changed = doc.clone();

    ui! {
        Column (
            id: "code_editor_compact_shell",
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: ColorToken::Surface
        ) {
            Row (
                width: Dimension::FULL,
                height: 15,
                padding: (3, 1),
                bg_color: ColorToken::SurfaceVariant,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Text (
                    ${ if h_title.modified() { "100k.rs*" } else { "100k.rs" } },
                    font: FontToken::Mono,
                    font_size: 12,
                    text_color: ColorToken::Primary,
                    paragraph: ParagraphStyle::label_start()
                )
                Button (
                    id: "code_editor_compact_toggle",
                    size: ButtonSize::Custom,
                    height: 13,
                    padding: (1, 0),
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::Success,
                    style: StylePreset::CENTER
                ) [
                    PointerFocus::Preserve,
                ] {
                    Text (
                        ${
                            if h_lines.cursors() > 1 {
                                format!("{}x CUR", h_lines.cursors())
                            } else if !h_lines.autoplay() {
                                alloc::string::String::from("HOLD")
                            } else {
                                format!("{}L", h_lines.line_count())
                            }
                        },
                        font: FontToken::Mono,
                        font_size: 12,
                        text_color: ${
                            if h_lines_col.cursors() > 1 {
                                ColorToken::Tertiary
                            } else if !h_lines_col.autoplay() {
                                ColorToken::OnSurfaceVariant
                            } else {
                                ColorToken::Success
                            }
                        },
                        paragraph: ParagraphStyle::label_end()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(toggle_autoplay_action::callback(hud))
            }
            View (width: Dimension::FULL, height: 1, bg_color: ColorToken::Outline)
            CodeEditor (
                id: CODE_EDITOR_ID,
                grow: Fixed::ONE,
                width: Dimension::FULL,
                font: FontToken::Mono,
                font_size: 12,
                bg_color: ColorToken::Surface,
                document: doc.clone(),
                syntax: SyntaxLanguage::Rust,
                syntax_theme: pixel_syntax_theme(),
                soft_wrap: CodeWrap::None,
                gutter: GutterConfig {
                    line_numbers: LineNumberMode::Absolute,
                    diagnostics: false,
                    diff_markers: true,
                    min_digits: 6,
                },
                indent: IndentStyle::spaces(2),
                tab_size: TabSize::spaces(2),
                gutter_marks: initial_gutter_marks()
            ) [
                Scrollbar::vertical(),
            ]
                on CodeEditor::Changed(on_editor_changed::callback(h_changed, doc_changed))
                on CodeEditor::CursorMoved(on_editor_cursor::callback(h_cursor))
            View (width: Dimension::FULL, height: 1, bg_color: ColorToken::Outline)
            Row (
                width: Dimension::FULL,
                height: 15,
                padding: (3, 1),
                bg_color: ColorToken::SurfaceVariant,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center
            ) {
                Text (
                    ${ h_phase.phase() },
                    font: FontToken::Mono,
                    font_size: 12,
                    text_color: ${ h_phase_col.phase_tone().token() },
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    ${
                        if h_pos.scrolling_mode() {
                            format!("~{}", h_pos.scroll_top_line())
                        } else {
                            format!("{}:{}", h_pos.line(), h_pos.col())
                        }
                    },
                    font: FontToken::Mono,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_end()
                )
            }
        }
    };
}
