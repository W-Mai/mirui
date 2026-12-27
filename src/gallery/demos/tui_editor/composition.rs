//! Declarative `ui!` composition for the TUI Code Studio workspace.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::lazy_list::CreateCell;
use crate::ui::widgets::{ButtonSize, ListItem, Placeholder, TextDocument, TextEditing};

use super::data::{
    CodeEditorMarker, ExplorerTreeMarker, FILES, FindInputMarker, INITIAL_FILE, INITIAL_TREE_ROW,
    LABEL_CENTER, LABEL_END, LABEL_START, StudioCaretMarker, analyze_diagnostics,
};
use super::events::{
    on_close_find, on_cycle_lines, on_editor_changed, on_editor_comment, on_editor_cursor_moved,
    on_editor_redo, on_editor_undo, on_find_next, on_find_prev, on_find_query_changed,
    on_select_tab, on_toggle_caret, on_toggle_find, on_toggle_wrap, on_tree_activated,
    on_tree_collapse, on_tree_expand, on_tree_row_tap,
};
use super::state::StudioState;

#[crate::compose]
fn tree_row_cell(
    item: model!(ListItem),
    state: model!(StudioState),
    source_doc: model!(TextDocument),
) -> Entity {
    crate::ui! {
        Row (
            height: 1,
            align: AlignItems::Center,
            bg_color: ${
                let _ = state.tree_rev();
                let is_active_file = state.tree_row_data(item.index()).2
                    == Some(state.active_file());
                if is_active_file || state.active_tree_row() == item.index() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
                }
            }
        ) {
            TreeGuides (
                indent: Fixed::ONE,
                depth: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.depth
                    }
                },
                has_children: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.has_children
                    }
                },
                expanded: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.expanded
                    }
                },
                is_last: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.is_last
                    }
                },
                guides_mask: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.guides_mask
                    }
                },
                color: ${
                    let _ = state.tree_rev();
                    let is_active_file = state.tree_row_data(item.index()).2
                        == Some(state.active_file());
                    if is_active_file || state.active_tree_row() == item.index() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurfaceVariant
                    }
                }
            )
            Text (
                ${
                    let _ = state.tree_rev();
                    state.tree_row_data(item.index()).1
                },
                grow: Fixed::ONE,
                paragraph: LABEL_START,
                text_color: ${
                    let _ = state.tree_rev();
                    let _ = state.tab_rev();
                    let (_, _, file_idx) = state.tree_row_data(item.index());
                    if file_idx == Some(state.active_file()) {
                        ColorToken::Primary
                    } else if file_idx.is_some_and(|i| state.is_file_dirty(i)) {
                        ColorToken::Tertiary
                    } else if state.active_tree_row() == item.index() {
                        ColorToken::OnSurface
                    } else if file_idx.is_none() {
                        ColorToken::Secondary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            )
        } on Tap(on_tree_row_tap::callback(item.clone(), state.clone(), source_doc.clone()))
    }
}

#[crate::event]
fn make_tree_row(
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    event: event!(CreateCell),
) -> Entity {
    crate::ui! {
        tree_row_cell (event.item.clone(), state.clone(), source_doc.clone())
    }
}

#[crate::compose]
fn file_tab_button(
    id: &'static str,
    file_idx: usize,
    state: model!(StudioState),
    source_doc: model!(TextDocument),
) -> Entity {
    crate::ui! {
        Button (
            id: id,
            size: ButtonSize::Custom,
            height: 1,
            shrink: 0,
            padding: Padding::ZERO,
            normal_color: ${
                if state.active_file() == file_idx {
                    ColorToken::Surface
                } else {
                    ColorToken::SurfaceVariant
                }
            },
            pressed_color: ColorToken::Primary,
            style: StylePreset::CENTER
        ) [
            Focusable,
            PointerFocus::Preserve,
        ] {
            Text (
                text: ${
                    let _ = state.tab_rev();
                    let _ = state.viewport_cols();
                    format_args!("{}", state.tab_label(file_idx))
                },
                capacity: 16,
                paragraph: LABEL_CENTER,
                text_color: ${
                    let _ = state.tab_rev();
                    if state.active_file() == file_idx {
                        ColorToken::Primary
                    } else if state.is_file_dirty(file_idx) {
                        ColorToken::Tertiary
                    } else {
                        ColorToken::OnSurfaceVariant
                    }
                }
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_select_tab::callback(file_idx, state.clone(), source_doc.clone()))
    }
}

//~focus-start
#[crate::compose]
pub(super) fn studio_view(
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    find_doc: model!(TextDocument),
) {
    let (initial_diagnostics, _, _) = analyze_diagnostics(FILES[INITIAL_FILE].source);
    let initial_gutter_marks = Vec::from(FILES[INITIAL_FILE].gutter_marks);
    let find_editing = TextEditing::new(find_doc.clone())
        .with_capacity(64)
        .expect("find query capacity");

    crate::ui! {
        Column (
            id: "tui_editor_shell",
            grow: Fixed::ONE,
            bg_color: ColorToken::Surface
        ) {
            // 1. Fixed-height Top Workspace Header (`height: 1`)
            Row (
                id: "tui_editor_top_bar",
                height: 1,
                shrink: 0,
                gap: 1,
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Text (
                    "mirui-studio",
                    shrink: 0,
                    paragraph: LABEL_START,
                    text_color: ColorToken::Primary
                )
                Row (
                    grow: Fixed::ONE,
                    shrink: 1,
                    min_width: 0,
                    gap: 1,
                    align: AlignItems::Center,
                    clip_children: true
                ) {
                    file_tab_button ("tui_editor_tab_0", 0, state.clone(), source_doc.clone())
                    file_tab_button ("tui_editor_tab_1", 1, state.clone(), source_doc.clone())
                    file_tab_button ("tui_editor_tab_2", 2, state.clone(), source_doc.clone())
                    file_tab_button ("tui_editor_tab_3", 3, state.clone(), source_doc.clone())
                    file_tab_button ("tui_editor_tab_4", 4, state.clone(), source_doc.clone())
                }
                Row (
                    shrink: 0,
                    gap: 1,
                    align: AlignItems::Center
                ) {
                    Button (
                        id: "tui_editor_btn_wrap",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ${ if state.wrap_enabled() { ColorToken::Primary } else { ColorToken::Surface } },
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Wrap",
                            paragraph: LABEL_CENTER,
                            text_color: ${ if state.wrap_enabled() { ColorToken::OnPrimary } else { ColorToken::OnSurface } }
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_toggle_wrap::callback(state.clone()))
                    Button (
                        id: "tui_editor_btn_lines",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ${
                            if state.line_number_mode() != LineNumberMode::Absolute {
                                ColorToken::Primary
                            } else {
                                ColorToken::Surface
                            }
                        },
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Line#",
                            paragraph: LABEL_CENTER,
                            text_color: ${
                                if state.line_number_mode() != LineNumberMode::Absolute {
                                    ColorToken::OnPrimary
                                } else {
                                    ColorToken::OnSurface
                                }
                            }
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_cycle_lines::callback(state.clone()))
                    Button (
                        id: "tui_editor_btn_caret",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ${ if state.block_cursor() { ColorToken::Primary } else { ColorToken::Surface } },
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Caret",
                            paragraph: LABEL_CENTER,
                            text_color: ${ if state.block_cursor() { ColorToken::OnPrimary } else { ColorToken::OnSurface } }
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_toggle_caret::callback(state.clone()))
                    Button (
                        id: "tui_editor_btn_find",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ${ if state.find_open() { ColorToken::Success } else { ColorToken::Surface } },
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Find",
                            paragraph: LABEL_CENTER,
                            text_color: ${ if state.find_open() { ColorToken::OnPrimary } else { ColorToken::OnSurface } }
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_toggle_find::callback(state.clone(), source_doc.clone()))
                    Button (
                        id: "tui_editor_btn_undo",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Undo",
                            paragraph: LABEL_CENTER,
                            text_color: ColorToken::OnSurface
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_editor_undo::callback())
                    Button (
                        id: "tui_editor_btn_redo",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Redo",
                            paragraph: LABEL_CENTER,
                            text_color: ColorToken::OnSurface
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_editor_redo::callback())
                    Button (
                        id: "tui_editor_btn_comment",
                        size: ButtonSize::Custom,
                        height: 1,
                        shrink: 0,
                        padding: Padding::ZERO,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "//",
                            paragraph: LABEL_CENTER,
                            text_color: ColorToken::Secondary
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_editor_comment::callback())
                }
            }

            // 2. Main SplitPane Workspace (Explorer | Editor)
            SplitPane (
                id: "tui_editor_split",
                grow: Fixed::ONE,
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::from_ratio(24, 100),
                default_ratio: Fixed::from_ratio(24, 100),
                min_first: 18,
                min_second: 40
            ) [
                Focusable,
            ] {
                // Left Pane: Collapsible Project Explorer
                Column (
                    id: "tui_editor_explorer",
                    grow: Fixed::ONE,
                    bg_color: ColorToken::Surface,
                    clip_children: true,
                    visible: ${ state.explorer_open() }
                ) {
                    Row (
                        height: 1,
                        shrink: 0,
                        padding: Padding::horizontal(1),
                        gap: 1,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween,
                        bg_color: ColorToken::Surface
                    ) {
                        Text (
                            "EXPLORER",
                            grow: Fixed::ONE,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        Text (
                            text: ${
                                let _ = state.tab_rev();
                                let dirty = state.dirty_file_count();
                                if dirty > 0 {
                                    alloc::format!("{dirty} mod")
                                } else {
                                    alloc::format!("{} rs", FILES.len())
                                }
                            },
                            shrink: 0,
                            paragraph: LABEL_END,
                            text_color: ${
                                let _ = state.tab_rev();
                                if state.dirty_file_count() > 0 {
                                    ColorToken::Tertiary
                                } else {
                                    ColorToken::OnSurfaceVariant
                                }
                            }
                        )
                    }
                    Divider (color: ColorToken::Outline)
                    LazyList (
                        id: "tui_editor_tree",
                        grow: Fixed::ONE,
                        items: ${ state.tree_count() },
                        item_extent: 1
                    ) [
                        Focusable,
                        ExplorerTreeMarker,
                        ListSelection::single().with_active(Some(ListKey::Index(INITIAL_TREE_ROW))),
                        TreeNavigation,
                        Scrollbar::vertical(),
                    ]
                        on CreateCell(make_tree_row::callback(state.clone(), source_doc.clone()))
                        on ListActiveChanged {
                            if let Some(idx) = event.index {
                                state.set_active_tree_row(idx);
                            }
                        }
                        on TreeExpandRequested(on_tree_expand::callback(state.clone()))
                        on TreeCollapseRequested(on_tree_collapse::callback(state.clone()))
                        on ListActivated(on_tree_activated::callback(state.clone(), source_doc.clone()))
                }

                // Right Pane: Fixed 1-row File Header / Search Slot (0-row shift!) + CodeEditor
                Column (
                    id: "tui_editor_right",
                    grow: Fixed::ONE,
                    bg_color: ColorToken::Surface,
                    clip_children: true
                ) {
                    // Normal File Breadcrumb Header (visible when !find_open)
                    Row (
                        id: "tui_editor_file_bar",
                        height: 1,
                        shrink: 0,
                        padding: Padding::horizontal(1),
                        gap: 1,
                        align: AlignItems::Center,
                        bg_color: ColorToken::Surface,
                        visible: ${ !state.find_open() }
                    ) {
                        Text (
                            ${
                                let _ = state.active_file();
                                state.active_file_path()
                            },
                            id: "tui_editor_path_label",
                            grow: Fixed::ONE,
                            min_width: 0,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurface
                        )
                        Row (shrink: 0, gap: 1, align: AlignItems::Center) {
                            Text (
                                text: ${
                                    let _ = state.diag_errors();
                                    let _ = state.diag_warnings();
                                    format_args!("{}", state.diag_badge())
                                },
                                capacity: 12,
                                id: "tui_editor_diag_badge",
                                paragraph: LABEL_END,
                                text_color: ${
                                    let _ = state.diag_errors();
                                    let _ = state.diag_warnings();
                                    state.diag_color()
                                }
                            )
                            Text (
                                ${ if state.wrap_enabled() { Cow::Borrowed("Wrap") } else { Cow::Borrowed("NoWrap") } },
                                id: "tui_editor_wrap_badge",
                                paragraph: LABEL_END,
                                text_color: ${ if state.wrap_enabled() { ColorToken::Primary } else { ColorToken::OnSurfaceVariant } }
                            )
                            Text (
                                ${ if state.block_cursor() { Cow::Borrowed("BLK") } else { Cow::Borrowed("BAR") } },
                                id: "tui_editor_caret_badge",
                                paragraph: LABEL_END,
                                text_color: ColorToken::Secondary
                            )
                            Text (
                                text: ${
                                    let _ = state.explorer_open();
                                    let _ = state.split_ratio_pct();
                                    format_args!("{}", state.split_ratio_display())
                                },
                                capacity: 8,
                                id: "tui_editor_ratio_badge",
                                paragraph: LABEL_END,
                                text_color: ColorToken::OnSurfaceVariant
                            )
                        }
                    }

                    // In-Place Inline Find Bar (swaps in the exact same height: 1 slot -> 0-row shift!)
                    Row (
                        id: "tui_editor_find_bar",
                        height: 1,
                        shrink: 0,
                        padding: Padding::horizontal(1),
                        gap: 1,
                        align: AlignItems::Center,
                        bg_color: ColorToken::Surface,
                        visible: ${ state.find_open() }
                    ) {
                        Text (
                            "Find:",
                            shrink: 0,
                            paragraph: LABEL_START,
                            text_color: ColorToken::Primary
                        )
                        TextInput (
                            id: "tui_editor_find_input",
                            grow: Fixed::ONE,
                            min_width: 8,
                            lines: 1,
                            padding: Padding::ZERO,
                            bg_color: ColorToken::SurfaceVariant,
                            border_width: 0
                        ) [
                            FindInputMarker,
                            StudioCaretMarker,
                            Focusable,
                            find_editing,
                            TextInputCaret::new().with_blinking(false),
                            Placeholder::new("search..."),
                        ]
                            on TextEditing::Changed(on_find_query_changed::callback(state.clone(), find_doc.clone(), source_doc.clone()))
                            on TextEditing::Submitted(on_find_next::callback(state.clone(), source_doc.clone()))
                        Text (
                            text: ${
                                let _ = state.find_rev();
                                format_args!("{}", state.match_badge())
                            },
                            capacity: 12,
                            id: "tui_editor_match_count",
                            shrink: 0,
                            paragraph: LABEL_END,
                            text_color: ${
                                let _ = state.find_rev();
                                state.match_color()
                            }
                        )
                        Button (
                            id: "tui_editor_find_prev",
                            size: ButtonSize::Custom,
                            height: 1,
                            shrink: 0,
                            padding: Padding::ZERO,
                            normal_color: ColorToken::SurfaceVariant,
                            pressed_color: ColorToken::Primary,
                            style: StylePreset::CENTER
                        ) [
                            Focusable,
                            PointerFocus::Preserve,
                        ] {
                            Text (
                                "Prev",
                                paragraph: LABEL_CENTER,
                                text_color: ColorToken::OnSurface
                            ) [
                                IgnoreHitTest,
                            ]
                        } on Tap(on_find_prev::callback(state.clone(), source_doc.clone()))
                        Button (
                            id: "tui_editor_find_next",
                            size: ButtonSize::Custom,
                            height: 1,
                            shrink: 0,
                            padding: Padding::ZERO,
                            normal_color: ColorToken::SurfaceVariant,
                            pressed_color: ColorToken::Primary,
                            style: StylePreset::CENTER
                        ) [
                            Focusable,
                            PointerFocus::Preserve,
                        ] {
                            Text (
                                "Next",
                                paragraph: LABEL_CENTER,
                                text_color: ColorToken::OnSurface
                            ) [
                                IgnoreHitTest,
                            ]
                        } on Tap(on_find_next::callback(state.clone(), source_doc.clone()))
                        Button (
                            id: "tui_editor_find_close",
                            size: ButtonSize::Custom,
                            height: 1,
                            shrink: 0,
                            padding: Padding::ZERO,
                            normal_color: ColorToken::SurfaceVariant,
                            pressed_color: ColorToken::Primary,
                            style: StylePreset::CENTER
                        ) [
                            Focusable,
                            PointerFocus::Preserve,
                        ] {
                            Text (
                                "Esc",
                                paragraph: LABEL_CENTER,
                                text_color: ColorToken::OnSurfaceVariant
                            ) [
                                IgnoreHitTest,
                            ]
                        } on Tap(on_close_find::callback(state.clone()))
                    }
                    Divider (color: ColorToken::Outline)
                    CodeEditor (
                        id: "tui_editor_code",
                        grow: Fixed::ONE,
                        bg_color: ColorToken::Surface,
                        document: source_doc.clone(),
                        syntax: SyntaxLanguage::Rust,
                        soft_wrap: CodeWrap::None,
                        diagnostics: initial_diagnostics,
                        gutter_marks: initial_gutter_marks
                    ) [
                        CodeEditorMarker,
                        StudioCaretMarker,
                        Focusable,
                        TextInputCaret::new().with_blinking(false),
                        Scrollbar::both(),
                    ]
                        on CodeEditor::Changed(on_editor_changed::callback(state.clone(), source_doc.clone()))
                        on CodeEditor::CursorMoved(on_editor_cursor_moved::callback(state.clone(), source_doc.clone()))
                }
            } on SplitPane::RatioChanged { state.set_split_ratio(event.new); }

            // 3. Fixed-height Bottom Helix-style Statusline (`height: 1`)
            Row (
                id: "tui_editor_statusline",
                height: 1,
                shrink: 0,
                gap: 1,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Row (
                    shrink: 0,
                    gap: 1,
                    align: AlignItems::Center
                ) {
                    Row (
                        padding: Padding::horizontal(1),
                        bg_color: ${ if state.find_open() { ColorToken::Success } else { ColorToken::Primary } }
                    ) {
                        Text (
                            ${ if state.find_open() { Cow::Borrowed("FIND") } else { Cow::Borrowed("EDIT") } },
                            id: "tui_editor_mode_badge",
                            paragraph: LABEL_CENTER,
                            text_color: ColorToken::OnPrimary
                        )
                    }
                    Text (
                        text: ${
                            let _ = state.active_file();
                            let _ = state.tab_rev();
                            format_args!("{} {}", state.active_file_name(), state.active_dirty_label())
                        },
                        capacity: 26,
                        id: "tui_editor_status_file",
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurface
                    )
                    Text (
                        text: ${ format_args!("Ln {}:{}", state.cursor_line(), state.cursor_col()) },
                        capacity: 14,
                        id: "tui_editor_status_pos",
                        paragraph: LABEL_START,
                        text_color: ColorToken::Secondary
                    )
                    Text (
                        "UTF-8",
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Text (
                        "Rust",
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                HelpBar (
                    id: "tui_editor_help_bar",
                    width: ${
                        let _ = state.find_open();
                        let _ = state.viewport_cols();
                        Dimension::px(state.help_bar_width())
                    },
                    height: 1,
                    shrink: 1,
                    min_width: 0,
                    separator: " ",
                    max_items: 4
                )
            }
        } on SizeChanged { state.set_viewport_cols(event.new.width.round().to_int()); }
    };
}
//~focus-end
