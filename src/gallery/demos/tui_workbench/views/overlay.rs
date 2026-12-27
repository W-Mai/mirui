//! `AppLayer::Top` caret-anchored Autocomplete / LSP Hover `Popover` and modal Command Palette.

use alloc::format;

use crate::input::event::focus::{FocusScope, Focusable, InitialFocus};
use crate::prelude::*;
use crate::ui::layout::{AlignItems, JustifyContent};
use crate::ui::theme::ColorToken;
use crate::ui::widgets::{ParagraphStyle, TextDocument};

use super::super::data::MAX_COMPLETIONS;
use super::super::events::{accept_completion_at, modal_cycle_theme, modal_toggle_caret, quit_app};
use super::super::state::WorkbenchState;

#[crate::compose]
pub(crate) fn command_palette_overlay(
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
) {
    crate::ui! {
        Stack (grow: Fixed::ONE) {
            if ${ state.completion_open() } {
                Column (
                    width: 46,
                    padding: (1, 0),
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1)
                ) [
                    Popover::at_caret(id("main_code_editor"))
                        .with_placement(Placement::BottomStart)
                        .with_offset(1),
                ] {
                    Row (gap: 1, height: 1) {
                        Text (
                            ${
                                let _ = state.completion_rev();
                                format!("Autocomplete: {}", state.completion_trigger())
                            },
                            grow: Fixed::ONE,
                            paragraph: ParagraphStyle::label(),
                            text_color: ColorToken::Secondary
                        )
                        Text (
                            ${ format!("{}/{}", state.completion_selected() + 1, state.completion_count().max(1)) },
                            paragraph: ParagraphStyle::label(),
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                    walk 0..MAX_COMPLETIONS with idx {
                        if ${ state.completion_count() > idx } {
                            Row (
                                gap: 1,
                                height: 1,
                                bg_color: ${
                                    if state.completion_selected() == idx {
                                        ColorToken::SurfaceVariant
                                    } else {
                                        ColorToken::Surface
                                    }
                                }
                            ) {
                                Text (
                                    ${ if state.completion_selected() == idx { "▸" } else { " " } },
                                    width: 1,
                                    paragraph: ParagraphStyle::label(),
                                    text_color: ColorToken::Primary
                                )
                                Text (
                                    ${
                                        let _ = state.completion_rev();
                                        state.completion_row_info(idx).0
                                    },
                                    width: 3,
                                    paragraph: ParagraphStyle::label(),
                                    text_color: ${
                                        let _ = state.completion_rev();
                                        match state.completion_row_info(idx).0.trim() {
                                            "fn" => ColorToken::Focus,
                                            "var" | "arg" => ColorToken::Primary,
                                            "api" | "cst" | "typ" => ColorToken::Secondary,
                                            "mac" => ColorToken::Success,
                                            _ => ColorToken::Tertiary,
                                        }
                                    }
                                )
                                Text (
                                    ${
                                        let _ = state.completion_rev();
                                        state.completion_row_info(idx).1
                                    },
                                    paragraph: ParagraphStyle::label(),
                                    text_color: ${
                                        if state.completion_selected() == idx {
                                            ColorToken::Primary
                                        } else {
                                            ColorToken::OnSurface
                                        }
                                    }
                                )
                                Text (
                                    ${
                                        let _ = state.completion_rev();
                                        state.completion_row_info(idx).2
                                    },
                                    grow: Fixed::ONE,
                                    paragraph: ParagraphStyle::label(),
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                            } on Tap(accept_completion_at::callback(state.clone(), source_doc.clone(), idx))
                        }
                    }
                    Text (
                        "↑↓:Pick  Tab/Enter:Accept  Esc:Close",
                        height: 1,
                        paragraph: ParagraphStyle::label(),
                        text_color: ColorToken::OnSurfaceVariant
                    )
                } on PopoverDismissed { state.close_completion(); }
            }
            if ${ state.popover_open() } {
                Column (
                    width: 48,
                    padding: (1, 0),
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1)
                ) [
                    Popover::at_caret(id("main_code_editor"))
                        .with_placement(Placement::BottomStart)
                        .with_offset(1),
                ] {
                    Text (
                        ${ state.hover_line1() },
                        height: 1,
                        paragraph: ParagraphStyle::label(),
                        text_color: ColorToken::Primary
                    )
                    Text (
                        ${ state.hover_line2() },
                        height: 1,
                        paragraph: ParagraphStyle::label(),
                        text_color: ${ if state.hover_has_error() { ColorToken::Error } else { ColorToken::Success } }
                    )
                    Text (
                        ${ state.hover_line3() },
                        height: 1,
                        paragraph: ParagraphStyle::label(),
                        text_color: ColorToken::OnSurfaceVariant
                    )
                } on PopoverDismissed { state.close_popover(); }
            }
            if ${ state.modal_open() } {
                Column (
                    grow: Fixed::ONE,
                    padding: 4,
                    bg_color: ColorToken::Shadow,
                    justify: JustifyContent::Center,
                    align: AlignItems::Center
                ) {
                    Column (
                        frame: (56, 11),
                        padding: (2, 1),
                        bg_color: ColorToken::Surface,
                        border_width: 1,
                        border_color: ColorToken::Focus,
                        gap: 1
                    ) [
                        FocusScope::modal(),
                    ] {
                        Text (
                            "Command Palette (FocusScope::modal)",
                            text_color: ColorToken::Primary
                        )
                        Text (
                            "Tab traps inside modal | Esc or Close exits",
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        Row (gap: 1) {
                            Button ("Telemetry") [
                                Focusable,
                                InitialFocus,
                            ] on Tap {
                                state.select_tab(0);
                                state.close_modal();
                            }
                            Button ("Code & LSP") [
                                Focusable,
                            ] on Tap {
                                state.select_tab(1);
                                state.close_modal();
                            }
                            Button ("Tasks & Logs") [
                                Focusable,
                            ] on Tap {
                                state.select_tab(2);
                                state.close_modal();
                            }
                        }
                        Row (gap: 1) {
                            Button ("Pause/Run") [
                                Focusable,
                            ] on Tap {
                                state.toggle_live_stream();
                                state.close_modal();
                            }
                            Button ("Spike") [
                                Focusable,
                            ] on Tap {
                                state.inject_spike();
                                state.close_modal();
                            }
                            Button ("Caret") [
                                Focusable,
                            ] on Tap(modal_toggle_caret::callback(state.clone()))
                            Button ("Theme") [
                                Focusable,
                            ] on Tap(modal_cycle_theme::callback(state.clone()))
                            Button ("Close") [
                                Focusable,
                            ] on Tap { state.close_modal(); }
                            Button ("Quit") [
                                Focusable,
                            ] on Tap(quit_app::callback(state.clone()))
                        }
                    }
                }
            }
        }
    };
}
