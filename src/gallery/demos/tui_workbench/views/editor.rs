//! Tab 2: Live interactive `CodeEditor` with Rust mini-analyzer, TreeView explorer, and quick `TextInput`.

use alloc::format;

use crate::input::event::focus::Focusable;
use crate::prelude::*;
use crate::ui::layout::AlignItems;
use crate::ui::text_input::TextInputCaret;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::lazy_list::CreateCell;
use crate::ui::widgets::{ListItem, TabKey, TabSize, TextDocument, TextEditing};

use super::super::analyzer::analyze_rust_source;
use super::super::charts::{ChartKind, ChartStage};
use super::super::data::{SAMPLE_RUST_SOURCE, emblem_image_source};
use super::super::events::{
    CodeInput, code_editor_comment, code_editor_cycle_lines, code_editor_redo, code_editor_save,
    code_editor_toggle_wrap, code_editor_undo, editor_completion_key, on_editor_changed,
    on_editor_cursor_moved, toggle_caret, toggle_lsp_hover, toggle_tab_key,
    trigger_manual_completion,
};
use super::super::state::WorkbenchState;

#[crate::compose]
fn tree_explorer_row(item: model!(ListItem), state: model!(WorkbenchState)) -> Entity {
    crate::ui! {
        Row (
            height: 1,
            bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
        ) {
            TreeGuides (
                depth: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.depth
                    }
                },
                has_children: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.has_children
                    }
                },
                expanded: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.expanded
                    }
                },
                is_last: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.is_last
                    }
                },
                guides_mask: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.guides_mask
                    }
                }
            )
            Text (
                ${
                    let _ = state.tree_rev();
                    state.tree_row_info(item.index()).1
                },
                grow: Fixed::ONE,
                text_color: ${ if item.is_active() { ColorToken::Primary } else { ColorToken::OnSurface } }
            )
        }
    }
}

#[crate::event]
fn make_tree_explorer_row(state: model!(WorkbenchState), event: event!(CreateCell)) -> Entity {
    crate::ui! {
        tree_explorer_row (event.item.clone(), state.clone())
    }
}

#[crate::compose]
pub(crate) fn editor_tab(
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    code_doc: model!(TextDocument),
) -> Entity {
    let editing = TextEditing::new(code_doc.clone())
        .with_capacity(256)
        .expect("editor capacity")
        .with_text("hello 你好 👍🏽")
        .expect("initial editor text")
        .with_tab_size(TabSize::spaces(4))
        .with_tab_key(TabKey::Focus);

    let initial_analysis = analyze_rust_source(SAMPLE_RUST_SOURCE);

    crate::ui! {
        Row (grow: Fixed::ONE, gap: 1) {
            Column (
                grow: Fixed::ONE,
                padding: (1, 0),
                border_width: 1,
                border_color: ColorToken::Outline,
                gap: 1
            ) {
                Text (
                    ${
                        let hist = source_doc.history_summary();
                        let dirty_mark = if hist.is_clean { "saved" } else { "modified*" };
                        format!(
                            "Rust+LSP Ln {}:{} | {}E {}W | {}fn {}var | [{dirty_mark}] U:{} R:{}", state
                            .editor_line(), state.editor_col(), state.editor_errors(), state
                            .editor_warnings(), state.editor_fn_count(), state.editor_var_count(), hist
                            .undo_len, hist.redo_len,
                        )
                    },
                    text_color: ColorToken::Secondary
                )
                CodeEditor (
                    id: "main_code_editor",
                    grow: Fixed::ONE,
                    bg_color: ColorToken::Surface,
                    document: source_doc.clone(),
                    syntax: SyntaxLanguage::Rust,
                    soft_wrap: CodeWrap::Viewport,
                    diagnostics: initial_analysis.diagnostics,
                    gutter_marks: initial_analysis.gutter_marks
                ) [
                    Scrollbar::both(),
                ]
                    on Key(editor_completion_key::callback(state.clone(), source_doc.clone()))
                    on CodeEditor::Changed(on_editor_changed::callback(state.clone(), source_doc.clone()))
                    on CodeEditor::CursorMoved(on_editor_cursor_moved::callback(state.clone(), source_doc.clone()))
                Row (gap: 1) {
                    Button ("Wrap") [
                        Focusable,
                    ] on Tap(code_editor_toggle_wrap::callback())
                    Button ("Line#") [
                        Focusable,
                    ] on Tap(code_editor_cycle_lines::callback())
                    Button ("//") [
                        Focusable,
                    ] on Tap(code_editor_comment::callback())
                    Button ("Undo") [
                        Focusable,
                    ] on Tap(code_editor_undo::callback())
                }
                Row (gap: 1) {
                    Button ("Redo") [
                        Focusable,
                    ] on Tap(code_editor_redo::callback())
                    Button ("Save") [
                        Focusable,
                    ] on Tap(code_editor_save::callback())
                    Button ("Complete") [
                        Focusable,
                    ] on Tap(trigger_manual_completion::callback(state.clone(), source_doc.clone()))
                    Button (id: "lsp_inspect_btn", text: "LSP") [
                        Focusable,
                    ] on Tap(toggle_lsp_hover::callback(state.clone(), source_doc.clone()))
                    Button ("Caret") [
                        Focusable,
                    ] on Tap(toggle_caret::callback(state.clone()))
                }
                Text (
                    ${
                        let rev = code_doc.revision();
                        let mode = if state.tab_insert() { "Insert" } else { "Focus" };
                        format!("Quick TextInput (rev={rev}, {}B, TabKey={mode}):", code_doc.len())
                    },
                    text_color: ColorToken::OnSurfaceVariant
                )
                TextInput (
                    lines: 1,
                    max_rows: 2,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border_width: 0
                ) [
                    CodeInput,
                    editing,
                    TextInputCaret::new(),
                ]
            }
            Column (
                width: 30,
                padding: (1, 0),
                border_width: 1,
                border_color: ColorToken::Outline,
                gap: 1
            ) {
                Text ("Vector + RGBA Emblem:", text_color: ColorToken::Secondary)
                Row (gap: 1) {
                    Canvas (
                        frame: (17, 4),
                        bg_color: ColorToken::SurfaceVariant,
                        view_box: (240, 100)
                    ) [
                        ChartStage::new(ChartKind::Emblem),
                    ]
                    Image (
                        src: emblem_image_source(),
                        frame: (8, 4)
                    )
                }
                Divider (label: "TreeView")
                LazyList (
                    grow: Fixed::ONE,
                    items: ${ state.tree_count() },
                    item_extent: 1
                ) [
                    Focusable,
                    ListSelection::single().with_active(Some(ListKey::Index(0))),
                    TreeNavigation,
                    Scrollbar::vertical(),
                ]
                    on CreateCell(make_tree_explorer_row::callback(state.clone()))
                    on TreeExpandRequested { state.expand_tree_row(event.index); }
                    on TreeCollapseRequested { state.collapse_tree_row(event.index); }
                Row (gap: 1, align: AlignItems::Center) {
                    Switch (
                        on: ${ state.tab_insert() },
                        frame: (6, 1)
                    ) [
                        Focusable,
                    ] on Toggled(toggle_tab_key::callback(state.clone()))
                    Text (
                        ${ if state.tab_insert() { "TabKey: Insert" } else { "TabKey: Focus" } },
                        text_color: ColorToken::OnSurface
                    )
                }
            }
        }
    }
}
