//! Tab 3: Sortable services `Table`, reactive checklist, and scrollable live event log inside `SplitPane`.

use alloc::format;

use alloc::borrow::Cow;

use crate::core::model::ModelHandle;
use crate::input::event::focus::Focusable;
use crate::prelude::*;
use crate::ui::layout::{AlignItems, JustifyContent};
use crate::ui::text_input::TextInputCaret;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::{ListItem, ParagraphStyle, TabKey, TextAlign, TextDocument, TextEditing};

use super::super::data::{DEMO_SERVICES, SERVICE_COLUMNS};
use super::super::events::{TaskInput, add_task_from_input};
use super::super::state::{LogEntry, TaskItem, WorkbenchState};

#[crate::compose]
fn service_grid_row(item: model!(ListItem), state: model!(WorkbenchState)) -> Entity {
    crate::ui! {
        Row (
            height: 1,
            bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
        ) {
            Text (
                ${
                    {
                        let _ = state.service_sort_rev();
                        state.service_row_info(item.index()).0
                    }
                },
                text_color: ${ if item.is_active() { ColorToken::Primary } else { ColorToken::OnSurface } }
            )
            Text (
                ${
                    {
                        let _ = state.service_sort_rev();
                        state.service_row_info(item.index()).1
                    }
                },
                text_color: ${
                    let _ = state.service_sort_rev();
                    match state.service_row_info(item.index()).1.as_ref() {
                        "WARN" => ColorToken::Error,
                        "IDLE" => ColorToken::OnSurfaceVariant,
                        _ => ColorToken::Success,
                    }
                }
            )
            Text (
                ${
                    {
                        let _ = state.service_sort_rev();
                        format!("{}%", state.service_row_info(item.index()).2)
                    }
                },
                paragraph: ParagraphStyle::label().with_align(TextAlign::End),
                text_color: ColorToken::OnSurface
            )
        }
    }
}

#[crate::event]
fn make_service_grid_row(state: model!(WorkbenchState), event: event!(CreateRow)) -> Entity {
    crate::ui! {
        service_grid_row (event.item.clone(), state.clone())
    }
}

#[crate::compose]
fn task_row(item: model!(TaskItem)) -> Entity {
    let title = item.read(|t| t.title.clone());
    crate::ui! {
        Row (gap: 1, align: AlignItems::Center) {
            Checkbox (
                checked: ${ item.done() },
                frame: (3, 1),
                justify: JustifyContent::Center
            ) [
                Focusable,
            ] {
                Text (
                    ${ if item.done() { "✓" } else { " " } },
                    text_color: ColorToken::OnPrimary
                )
            } on Toggled { item.set_done(event.now); }
            Text (
                title,
                grow: Fixed::ONE,
                text_color: ${ if item.done() { ColorToken::OnSurfaceVariant } else { ColorToken::OnSurface } }
            )
        }
    }
}

#[crate::compose]
fn log_row(entry: model!(LogEntry)) -> Entity {
    let (seq, tag, message) = entry.read(|e| (e.seq, e.tag.clone(), e.message.clone()));
    let tag_color = match tag.as_str() {
        "WARN" | "ALERT" => ColorToken::Error,
        "SPIKE" | "TAB" => ColorToken::Primary,
        "TASK" | "BOOT" => ColorToken::Success,
        _ => ColorToken::Secondary,
    };
    crate::ui! {
        Row (gap: 1) {
            Text (format!("#{seq:02}"), width: 3, text_color: ColorToken::OnSurfaceVariant)
            Text (format!("{tag:<6}"), width: 6, text_color: tag_color)
            Text (message, grow: Fixed::ONE, text_color: ColorToken::OnSurface)
        }
    }
}

#[crate::compose]
pub(crate) fn tasks_logs_tab(
    state: model!(WorkbenchState),
    task_doc: model!(TextDocument),
) -> Entity {
    let task_editing = TextEditing::new(task_doc.clone())
        .with_text("Review TUI charts")
        .expect("initial task draft")
        .with_tab_key(TabKey::Focus);

    crate::ui! {
        Column (grow: Fixed::ONE, gap: 1) {
            Row (padding: Padding::horizontal(1), gap: 1, align: AlignItems::Center) {
                Text ("New Task:", text_color: ColorToken::Secondary)
                TextInput (
                    grow: Fixed::ONE,
                    height: 1,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border_width: 0
                ) [
                    TaskInput,
                    task_editing,
                    TextInputCaret::new(),
                ]
                Button ("+ Add") [
                    Focusable,
                ] on Tap(add_task_from_input::callback(state.clone(), task_doc.clone()))
                Button ("Clear Done") [
                    Focusable,
                ] on Tap { state.clear_done_tasks(); }
                Button ("Clear Logs") [
                    Focusable,
                ] on Tap { state.clear_logs(); }
            }
            Divider (label: "SplitPane (drag handle or Left/Right when focused)")
            SplitPane (
                grow: Fixed::ONE,
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::HALF,
                min_first: 24,
                min_second: 24
            ) [
                Focusable,
            ] {
                Column (
                    grow: Fixed::ONE,
                    min_width: 0,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Row (gap: 2) {
                        Text ("Services Table", text_color: ColorToken::Secondary)
                        Spacer ()
                        Text (
                            ${ format!("{}/{} done", state.tasks_done(), state.tasks_total()) },
                            text_color: ColorToken::Success
                        )
                    }
                    Table (
                        height: 6,
                        columns: Cow::Borrowed(SERVICE_COLUMNS),
                        items: DEMO_SERVICES.len() as u32,
                        row_height: 1,
                        header_height: 1
                    ) [
                        Focusable,
                        ListSelection::single().with_active(Some(ListKey::Index(0))),
                        Scrollbar::vertical(),
                    ]
                        on CreateRow(make_service_grid_row::callback(state.clone()))
                        on SortChanged { state.sort_services(event.column, event.descending); }
                        on ListActiveChanged { state.select_service(event.index); }
                    Divider (label: "Checklist")
                    Scroll (grow: Fixed::ONE, gap: 1) [
                        Scrollbar::vertical(),
                    ] {
                        walk ${ state.tasks().entries() } with row by row.0 {
                            task_row (row.1)
                        }
                    }
                }
                Column (
                    grow: Fixed::ONE,
                    min_width: 0,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Text (
                        "Live Event Log (Scroll + Mouse Wheel)",
                        text_color: ColorToken::Secondary
                    )
                    Scroll (grow: Fixed::ONE) [
                        Scrollbar::vertical(),
                    ] {
                        walk ${ state.logs().entries() } with row by row.0 {
                            log_row (row.1)
                        }
                    }
                }
            }
        }
    }
}
