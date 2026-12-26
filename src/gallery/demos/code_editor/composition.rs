//! Declarative `ui!` compositions for the responsive desktop and `128×128` compact `CodeEditor` demos.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::prelude::*;
use crate::render::font::FontToken;
use crate::ui::IgnoreHitTest;
use crate::ui::layout::{AlignItems, JustifyContent};
use crate::ui::widgets::code_editor::{
    Changed as CodeEditorChanged, CodeDiagnostic, CodeEditorCommand, CursorMoved, EditorInputMode,
    GutterConfig, IndentStyle, LineNumberMode, SearchQuery, SyntaxLanguage, SyntaxTheme,
};
use crate::ui::widgets::text::{ParagraphStyle, TabSize, TextOverflow, TextStyle, TextWrap};
use crate::ui::widgets::{
    ButtonSize, CodeWrap, DismissPolicy, DividerOrientation, Placement, Popover, Scrollbar,
    SplitDirection, TextDocument,
};

use super::script::{
    CODE_EDITOR_ID, CODE_EDITOR_POPOVER_ID, CODE_EDITOR_SPLIT_ID, ShowcasePlayer,
    initial_gutter_marks, reset_document,
};
use super::state::{EditorHud, PhaseTone, language_name, language_short};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolbarAction {
    Top,
    Jump50k,
    Jump100k,
    MultiCursor,
    Find,
    LineNumbers,
    Wrap,
    Split,
    Language,
    ReadOnly,
    Info,
    Reset,
}

impl ToolbarAction {
    const ALL: [Self; 12] = [
        Self::Top,
        Self::Jump50k,
        Self::Jump100k,
        Self::MultiCursor,
        Self::Find,
        Self::LineNumbers,
        Self::Wrap,
        Self::Split,
        Self::Language,
        Self::ReadOnly,
        Self::Info,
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
            Self::Split => "code_editor_split",
            Self::Language => "code_editor_lang",
            Self::ReadOnly => "code_editor_ro",
            Self::Info => "code_editor_info",
            Self::Reset => "code_editor_reset",
        }
    }

    fn label(self, hud: &<EditorHud as crate::core::model::BindType>::Shared) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Jump50k => "50K",
            Self::Jump100k => "100K",
            Self::MultiCursor => "2x",
            Self::Find => "Find",
            Self::LineNumbers => "Hyb#",
            Self::Wrap => "Wrap",
            Self::Split => "Split",
            Self::Language => language_short(hud.language()),
            Self::ReadOnly => "RO",
            Self::Info => "Info",
            Self::Reset => "Reset",
        }
    }

    fn is_active(self, hud: &<EditorHud as crate::core::model::BindType>::Shared) -> bool {
        match self {
            Self::MultiCursor => hud.cursors() > 1,
            Self::Find => hud.search_active(),
            Self::LineNumbers => hud.line_numbers() != LineNumberMode::Absolute,
            Self::Wrap => hud.wrap_enabled(),
            Self::Split => hud.split_view(),
            Self::Language => hud.language() != SyntaxLanguage::Rust,
            Self::ReadOnly => hud.read_only(),
            Self::Info => hud.info_open(),
            Self::Top | Self::Jump50k | Self::Jump100k | Self::Reset => false,
        }
    }
}

fn toolbar_height(shell_width: Fixed) -> Fixed {
    const COUNT: i32 = ToolbarAction::ALL.len() as i32;
    const BTN_MIN_W: i32 = 46;
    const BTN_H: i32 = 22;
    const COL_GAP: i32 = 4;
    const ROW_GAP: i32 = 3;
    const PAD_X: i32 = 12;
    const PAD_Y: i32 = 6;

    let available = (shell_width.to_int() - PAD_X).max(BTN_MIN_W);
    let cols = ((available + COL_GAP) / (BTN_MIN_W + COL_GAP)).clamp(1, COUNT);
    let rows = (COUNT + cols - 1) / cols;
    Fixed::from_int(rows * BTN_H + (rows - 1) * ROW_GAP + PAD_Y)
}

#[derive(Clone, Copy)]
struct MetaLabel {
    lang: &'static str,
    cursors: u16,
    read_only: bool,
    split_view: bool,
}

impl fmt::Display for MetaLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.cursors > 1 {
            write!(f, "{} {}x CUR", self.lang, self.cursors)
        } else if self.read_only {
            write!(f, "{}  ReadOnly", self.lang)
        } else if self.split_view {
            write!(f, "{}  Split", self.lang)
        } else {
            write!(f, "{} PieceTable", self.lang)
        }
    }
}

#[derive(Clone, Copy)]
struct PosLabel {
    scrolling: bool,
    top_line: u32,
    line: u32,
    col: u32,
    verbose: bool,
}

impl fmt::Display for PosLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.scrolling {
            if self.verbose {
                write!(f, "~Ln {}", self.top_line)
            } else {
                write!(f, "~{}", self.top_line)
            }
        } else if self.verbose {
            write!(f, "Ln {}:{}", self.line, self.col)
        } else {
            write!(f, "{}:{}", self.line, self.col)
        }
    }
}

#[derive(Clone, Copy)]
struct CompactBadge {
    cursors: u16,
    autoplay: bool,
    line_count: u32,
}

impl fmt::Display for CompactBadge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.cursors > 1 {
            write!(f, "{}x CUR", self.cursors)
        } else if !self.autoplay {
            f.write_str("HOLD")
        } else {
            write!(f, "{}L", self.line_count)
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

fn caret_info_detail(
    hud: &<EditorHud as crate::core::model::BindType>::Shared,
    doc: &<TextDocument as crate::core::model::BindType>::Shared,
) -> String {
    let line = hud.line();
    let _ = doc.revision();
    match line {
        7 => String::from("WARN: arithmetic assignment may wrap on u8"),
        99_997 => String::from("INFO: tail entry point at 100k lines"),
        _ => {
            let line_idx = line.saturating_sub(1) as usize;
            let preview = doc.read(|slice| {
                slice
                    .line_range(line_idx)
                    .map(|range| {
                        let mut out = String::new();
                        for chunk in slice.slice(range).chunks() {
                            out.push_str(chunk);
                            if out.len() >= 48 {
                                break;
                            }
                        }
                        String::from(out.trim())
                    })
                    .unwrap_or_default()
            });
            if preview.is_empty() {
                format!("PieceTable  {} lines", hud.line_count())
            } else {
                preview
            }
        }
    }
}

fn caret_info_tone(hud: &<EditorHud as crate::core::model::BindType>::Shared) -> ColorToken {
    match hud.line() {
        7 => ColorToken::Error,
        99_997 => ColorToken::Primary,
        _ => ColorToken::OnSurface,
    }
}

fn dispatch_both(
    ids: &crate::ui::IdMap,
    primary: Entity,
    commands: &mut crate::ecs::commands::DeferredCommands<'_>,
    cmd: CodeEditorCommand,
) {
    if let Some(split) = ids.get(CODE_EDITOR_SPLIT_ID) {
        commands.code_editor(split, cmd.clone());
    }
    commands.code_editor(primary, cmd);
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
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetLineNumbers(next),
            );
        }
        ToolbarAction::Wrap => {
            let next = !hud.wrap_enabled();
            hud.set_wrap(next);
            hud.set_phase(
                if next { "WRAP" } else { "NOWRAP" },
                PhaseTone::Secondary,
                false,
            );
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetWrap(if next {
                    CodeWrap::Viewport
                } else {
                    CodeWrap::None
                }),
            );
        }
        ToolbarAction::Split => {
            hud.toggle_split();
            let next = hud.split_view();
            hud.set_phase(
                if next { "SPLIT" } else { "SINGLE" },
                PhaseTone::Primary,
                false,
            );
        }
        ToolbarAction::Language => {
            hud.cycle_language();
            let next = hud.language();
            hud.set_phase(language_short(next), PhaseTone::Tertiary, false);
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetSyntaxLanguage(next),
            );
        }
        ToolbarAction::ReadOnly => {
            hud.toggle_read_only();
            let next = hud.read_only();
            hud.set_phase(
                if next { "RO" } else { "EDIT" },
                if next {
                    PhaseTone::Error
                } else {
                    PhaseTone::Success
                },
                false,
            );
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetInputMode(if next {
                    EditorInputMode::ReadOnly
                } else {
                    EditorInputMode::Standard
                }),
            );
        }
        ToolbarAction::Info => {
            hud.toggle_info();
            let next = hud.info_open();
            hud.set_phase(
                if next { "INFO" } else { "MANUAL" },
                PhaseTone::Primary,
                false,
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
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetWrap(CodeWrap::None),
            );
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetSyntaxLanguage(SyntaxLanguage::Rust),
            );
            dispatch_both(
                &ids,
                editor,
                &mut commands,
                CodeEditorCommand::SetInputMode(EditorInputMode::Standard),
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
    let hud_label = hud.clone();
    let hud_text = hud.clone();
    ui! {
        Button (
            id: action.id(),
            size: ButtonSize::Custom,
            grow: 1,
            min_width: 46,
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
                ${ action.label(&hud_label) },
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
    let h_split = hud.clone();
    let h_split_cfg = hud.clone();
    let h_phase = hud.clone();
    let h_phase_col = hud.clone();
    let h_meta = hud.clone();
    let h_pos = hud.clone();
    let h_changed = hud.clone();
    let h_split_changed = hud.clone();
    let h_cursor = hud.clone();
    let doc_changed = doc.clone();
    let doc_split_changed = doc.clone();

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
                        capacity: 20,
                        ${ format_args!("{} lines", h_count.line_count()) },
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
            Divider (orientation: DividerOrientation::Horizontal)
            Row (
                width: Dimension::FULL,
                height: @id(code_editor_shell).width { toolbar_height(code_editor_shell.width) },
                padding: (6, 3),
                wrap: FlexWrap::Wrap,
                row_gap: 3,
                column_gap: 4,
                bg_color: ColorToken::Surface,
                align: AlignItems::Center
            ) {
                walk ToolbarAction::ALL with action {
                    toolbar_button (action, hud.clone(), doc.clone())
                }
            }
            Divider (orientation: DividerOrientation::Horizontal)
            SplitPane (
                id: "code_editor_split_pane",
                grow: Fixed::ONE,
                width: Dimension::FULL,
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::HALF,
                min_first: 100,
                min_second: 100
            ) {
                CodeEditor (
                    id: CODE_EDITOR_ID,
                    grow: Fixed::ONE,
                    width: Dimension::FULL,
                    height: Dimension::FULL,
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
                    diagnostics: diagnostics.clone()
                ) [
                    Scrollbar::both(),
                ]
                    on CodeEditor::Changed(on_editor_changed::callback(h_changed, doc_changed))
                    on CodeEditor::CursorMoved(on_editor_cursor::callback(h_cursor))
                if ${ h_split.split_view() } {
                    CodeEditor (
                        id: CODE_EDITOR_SPLIT_ID,
                        grow: Fixed::ONE,
                        width: Dimension::FULL,
                        height: Dimension::FULL,
                        font: FontToken::Mono,
                        font_size: 12,
                        bg_color: ColorToken::Surface,
                        document: doc.clone(),
                        syntax: h_split_cfg.language(),
                        syntax_theme: pixel_syntax_theme(),
                        soft_wrap: if h_split_cfg.wrap_enabled() { CodeWrap::Viewport } else { CodeWrap::None },
                        input_mode: if h_split_cfg.read_only() {
                            EditorInputMode::ReadOnly
                        } else {
                            EditorInputMode::Standard
                        },
                        gutter: GutterConfig {
                            line_numbers: h_split_cfg.line_numbers(),
                            diagnostics: true,
                            diff_markers: true,
                            min_digits: 6,
                        },
                        indent: IndentStyle::spaces(2),
                        tab_size: TabSize::spaces(2),
                        gutter_marks: initial_gutter_marks(),
                        diagnostics: diagnostics
                    ) [
                        Scrollbar::both(),
                    ] on CodeEditor::Changed(on_editor_changed::callback(h_split_changed, doc_split_changed))
                }
            }
            Divider (orientation: DividerOrientation::Horizontal)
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
                        capacity: 32,
                        ${
                            MetaLabel {
                                lang: language_name(h_meta.language()),
                                cursors: h_meta.cursors(),
                                read_only: h_meta.read_only(),
                                split_view: h_meta.split_view(),
                            }
                        },
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_start()
                    )
                }
                Text (
                    capacity: 24,
                    ${
                        PosLabel {
                            scrolling: h_pos.scrolling_mode(),
                            top_line: h_pos.scroll_top_line(),
                            line: h_pos.line(),
                            col: h_pos.col(),
                            verbose: true,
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

/// Caret-anchored diagnostic and symbol quick-info popover mounted on `AppLayer::Top`.
#[compose]
pub fn build_caret_popover(hud: model!(EditorHud), doc: model!(TextDocument)) {
    let h_open = hud.clone();
    let h_dismiss = hud.clone();
    let h_header = hud.clone();
    let h_pos = hud.clone();
    let h_detail = hud.clone();
    let h_tone = hud.clone();
    let d_detail = doc.clone();

    ui! {
        if ${ h_open.info_open() } {
            Column (
                id: CODE_EDITOR_POPOVER_ID,
                width: 216,
                padding: 8,
                gap: 4,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Primary, 1),
                border_radius: 8
            ) [
                Popover::at_caret(id("code_editor_view"))
                    .with_placement(Placement::BottomStart)
                    .with_offset(4)
                    .with_dismiss(DismissPolicy::ConsumeOutsideClick),
            ] {
                Row (
                    width: Dimension::FULL,
                    justify: JustifyContent::SpaceBetween,
                    align: AlignItems::Center
                ) {
                    Text (
                        capacity: 28,
                        ${
                            format_args!(
                                "{}  {}", language_name(h_header.language()), if h_header.read_only() {
                                "ReadOnly" } else { "Standard" }
                            )
                        },
                        font_size: 11,
                        text_color: ColorToken::Primary,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Text (
                        capacity: 20,
                        ${ format_args!("Ln {}:{}", h_pos.line(), h_pos.col()) },
                        font_size: 10,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: ParagraphStyle::label_end()
                    )
                }
                Divider (orientation: DividerOrientation::Horizontal)
                Text (
                    ${ caret_info_detail(&h_detail, &d_detail) },
                    width: Dimension::FULL,
                    font: FontToken::Mono,
                    font_size: 12,
                    text_color: ${ caret_info_tone(&h_tone) },
                    paragraph: ParagraphStyle {
                        wrap: TextWrap::Word,
                        max_lines: Some(2),
                        overflow: TextOverflow::Ellipsis,
                        ..ParagraphStyle::default()
                    }
                )
                Text (
                    "Click outside or Esc to close",
                    width: Dimension::FULL,
                    font_size: 10,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
            } on PopoverDismissed { h_dismiss.set_info_open(false); }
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
                        capacity: 16,
                        ${
                            CompactBadge {
                                cursors: h_lines.cursors(),
                                autoplay: h_lines.autoplay(),
                                line_count: h_lines.line_count(),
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
                    capacity: 16,
                    ${
                        PosLabel {
                            scrolling: h_pos.scrolling_mode(),
                            top_line: h_pos.scroll_top_line(),
                            line: h_pos.line(),
                            col: h_pos.col(),
                            verbose: false,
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
