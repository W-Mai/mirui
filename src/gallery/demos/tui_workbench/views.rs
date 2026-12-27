//! Top-level workbench chrome (`Header`, `TabBar`, `TabContent` deck, status bar) and tab views.

use alloc::format;

mod editor;
mod overlay;
mod tasks;
mod telemetry;

use crate::input::event::focus::Focusable;
use crate::prelude::*;
use crate::ui::layout::AlignItems;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::{ParagraphStyle, TabContent, TextDocument};

use super::state::WorkbenchState;
use editor::editor_tab;
pub(crate) use overlay::command_palette_overlay;
use tasks::tasks_logs_tab;
use telemetry::telemetry_tab;

#[crate::compose]
pub(crate) fn workbench_main(
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    code_doc: model!(TextDocument),
    task_doc: model!(TextDocument),
) {
    //~focus-start
    crate::ui! {
        Column (grow: Fixed::ONE) {
            // Persistent Top Header Bar.
            Row (
                bg_color: ColorToken::SurfaceVariant,
                padding: Padding::horizontal(1),
                gap: 2,
                align: AlignItems::Center
            ) {
                Row (gap: 1, align: AlignItems::Center) {
                    Spinner (
                        active: ${ state.live_stream() },
                        color: ColorToken::Success
                    )
                    Text ("mirui TUI Workbench", text_color: ColorToken::Primary)
                }
                Text (
                    ${ format!("{:>2}Hz", state.fps_display()) },
                    text_color: ColorToken::Success
                )
                Text (
                    ${
                        format!(
                            "CPU:{:>2}%  MEM:{:>2}%  NET:{:>2}%", state.cpu_pct(), state.mem_pct(), state
                            .net_pct(),
                        )
                    },
                    text_color: ColorToken::OnSurface
                )
                Spacer ()
                Text (
                    "1-3 Tabs | p Palette | t Theme",
                    text_color: ColorToken::OnSurfaceVariant
                )
            }

            // Animated TabBar (`height: 2`: labels on row 0, sliding indicator on row 1).
            TabBar (
                id: "main_tabs",
                height: 2,
                count: 3,
                selected: ${ state.active_tab() },
                indicator_height: Fixed::ONE,
                indicator_color: ColorToken::Primary
            ) [
                Focusable,
            ] {
                Text (
                    "[1] Telemetry & Charts",
                    grow: Fixed::ONE,
                    height: 1,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        if state.active_tab() == 0 {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurfaceVariant
                        }
                    }
                )
                Text (
                    "[2] Code & LSP",
                    grow: Fixed::ONE,
                    height: 1,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        if state.active_tab() == 1 {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurfaceVariant
                        }
                    }
                )
                Text (
                    "[3] Tasks & Logs",
                    grow: Fixed::ONE,
                    height: 1,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        if state.active_tab() == 2 {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurfaceVariant
                        }
                    }
                )
            } on SelectionChanged { state.select_tab(event.new); }

            // Tab Content Deck (all 3 tabs stay alive in memory; TabContent syncs `Hidden`).
            Stack (grow: Fixed::ONE, padding: Padding::vertical(1)) {
                Column (grow: Fixed::ONE) [
                    TabContent {
                        tab_bar: id("main_tabs"),
                        index: 0,
                    },
                ] {
                    telemetry_tab (state.clone())
                }
                Column (grow: Fixed::ONE) [
                    TabContent {
                        tab_bar: id("main_tabs"),
                        index: 1,
                    },
                ] {
                    editor_tab (state.clone(), source_doc, code_doc)
                }
                Column (grow: Fixed::ONE) [
                    TabContent {
                        tab_bar: id("main_tabs"),
                        index: 2,
                    },
                ] {
                    tasks_logs_tab (state.clone(), task_doc)
                }
            }

            // Persistent Bottom Status Bar.
            Row (
                bg_color: ColorToken::SurfaceVariant,
                padding: Padding::horizontal(1),
                gap: 2
            ) {
                Text (
                    ${ state.status() },
                    text_color: ${ if state.live_stream() { ColorToken::Success } else { ColorToken::Error } }
                )
                Text (
                    ${ state.last_log() },
                    grow: Fixed::ONE,
                    text_color: ColorToken::OnSurfaceVariant
                )
                HelpBar (
                    width: 39,
                    max_items: 4
                )
            }
        }
    };
    //~focus-end
}
