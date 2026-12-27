//! Declarative `ui!` composition for the `tui_agent` shell and `AppLayer::Top` slash popover.

use alloc::borrow::Cow;

use crate::ecs::Entity;
use crate::input::event::focus::{Focusable, PointerFocus};
use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::text_input::TextInputCaret;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::{ButtonSize, Placeholder, TabKey, TextDocument, TextEditing};

use super::data::{
    ComposerInputMarker, ENTRY_HEADER_IDS, EntryKind, LABEL_BOLD_START, LABEL_CENTER, LABEL_END,
    LABEL_START, MAX_ENTRIES, MAX_SLASH_COMMANDS, MAX_TOOL_LINES, PROSE_WRAP, SLASH_ITEM_IDS,
    SlashAction, TranscriptScrollMarker,
};
use super::events::{
    on_composer_changed, on_composer_key, on_composer_submit, on_open_slash_button,
    on_quick_slash_action, on_slash_row_tap,
};
use super::state::AgentState;

#[crate::compose]
fn quick_command_button(
    btn_id: &'static str,
    label: &'static str,
    action: SlashAction,
    state: model!(AgentState),
) -> Entity {
    crate::ui! {
        Button (
            id: btn_id,
            size: ButtonSize::Custom,
            height: 1,
            padding: Padding::horizontal(1),
            normal_color: ColorToken::SurfaceVariant,
            pressed_color: ColorToken::Primary,
            style: StylePreset::CENTER
        ) [
            Focusable,
            PointerFocus::Preserve,
        ] {
            Text (
                label,
                paragraph: LABEL_CENTER,
                text_color: ColorToken::OnSurface
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_quick_slash_action::callback(action, state.clone()))
    }
}

#[crate::compose]
fn transcript_entry(idx: usize, state: model!(AgentState)) -> Entity {
    let header_id = ENTRY_HEADER_IDS[idx];
    crate::ui! {
        Column (gap: 0) {
            if ${
                let _ = state.transcript_rev();
                state.entry_kind(idx) == Some(EntryKind::User)
            } {
                Row (
                    padding: Padding::horizontal(1),
                    gap: 1,
                    bg_color: ColorToken::SurfaceVariant
                ) {
                    Text (
                        ">",
                        width: 1,
                        paragraph: LABEL_BOLD_START,
                        text_color: ColorToken::Primary
                    )
                    Text (
                        ${
                            let _ = state.transcript_rev();
                            state.entry_title(idx)
                        },
                        grow: Fixed::ONE,
                        paragraph: PROSE_WRAP,
                        text_color: ColorToken::OnSurface
                    )
                }
            }
            if ${
                let _ = state.transcript_rev();
                state.entry_kind(idx) == Some(EntryKind::Tool)
            } {
                Column (gap: 0) {
                    Button (
                        id: header_id,
                        size: ButtonSize::Custom,
                        direction: FlexDirection::Row,
                        height: 1,
                        padding: Padding::ZERO,
                        gap: 1,
                        align: AlignItems::Center,
                        justify: JustifyContent::FlexStart,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::SurfaceVariant
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                if state.entry_expanded(idx) { Cow::Borrowed("▾") } else { Cow::Borrowed("▸") }
                            },
                            width: 1,
                            paragraph: LABEL_START,
                            text_color: ColorToken::Primary
                        ) [
                            IgnoreHitTest,
                        ]
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                state.entry_badge(idx)
                            },
                            paragraph: LABEL_BOLD_START,
                            text_color: ${
                                let _ = state.transcript_rev();
                                state.entry_badge_color(idx)
                            }
                        ) [
                            IgnoreHitTest,
                        ]
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                state.entry_title(idx)
                            },
                            grow: Fixed::ONE,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurface
                        ) [
                            IgnoreHitTest,
                        ]
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                state.entry_status(idx)
                            },
                            paragraph: LABEL_END,
                            text_color: ${
                                let _ = state.transcript_rev();
                                state.entry_status_color(idx)
                            }
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap { state.toggle_entry_expanded(idx); }
                    if ${
                        let _ = state.transcript_rev();
                        state.entry_expanded(idx) && state.entry_detail_count(idx) > 0
                    } {
                        Column (
                            padding: Padding {
                                top: Dimension::ZERO,
                                right: Dimension::ZERO,
                                bottom: Dimension::ZERO,
                                left: Dimension::px(2),
                            },
                            gap: 0,
                            bg_color: ColorToken::Surface
                        ) {
                            walk 0..MAX_TOOL_LINES with line_idx {
                                if ${
                                    let _ = state.transcript_rev();
                                    line_idx < state.entry_detail_count(idx)
                                } {
                                    Text (
                                        ${
                                            let _ = state.transcript_rev();
                                            state.entry_detail_text(idx, line_idx)
                                        },
                                        paragraph: LABEL_START,
                                        text_color: ${
                                            let _ = state.transcript_rev();
                                            state.entry_detail_color(idx, line_idx)
                                        }
                                    )
                                }
                            }
                        }
                    }
                }
            }
            if ${
                let _ = state.transcript_rev();
                state.entry_kind(idx) == Some(EntryKind::Assistant)
            } {
                Column (gap: 0) {
                    Row (height: 1, gap: 1, align: AlignItems::Center) {
                        Text (
                            "◆",
                            width: 1,
                            paragraph: LABEL_START,
                            text_color: ColorToken::Primary
                        )
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                state.entry_badge(idx)
                            },
                            paragraph: LABEL_BOLD_START,
                            text_color: ColorToken::Primary
                        )
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                state.entry_status(idx)
                            },
                            grow: Fixed::ONE,
                            paragraph: LABEL_START,
                            text_color: ${
                                let _ = state.transcript_rev();
                                state.entry_status_color(idx)
                            }
                        )
                    }
                    Row (
                        padding: Padding {
                            top: Dimension::ZERO,
                            right: Dimension::ZERO,
                            bottom: Dimension::ZERO,
                            left: Dimension::px(2),
                        }
                    ) {
                        Text (
                            ${
                                let _ = state.transcript_rev();
                                state.entry_body(idx)
                            },
                            grow: Fixed::ONE,
                            paragraph: PROSE_WRAP,
                            text_color: ColorToken::OnSurface
                        )
                    }
                }
            }
        }
    }
}

//~focus-start
#[crate::compose]
pub(super) fn agent_view(state: model!(AgentState), composer_doc: model!(TextDocument)) {
    let composer_editing = TextEditing::new(composer_doc.clone()).with_tab_key(TabKey::Focus);

    crate::ui! {
        Column (
            id: "agent_shell",
            grow: Fixed::ONE,
            bg_color: ColorToken::Surface
        ) {
            // Fixed 1-row Top Status Strip (zero layout shift, active-only Spinner)
            Row (
                id: "agent_header",
                height: 1,
                padding: Padding::horizontal(1),
                gap: 1,
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Stack (width: 1, height: 1) {
                    Spinner (
                        id: "agent_spinner",
                        active: ${ state.streaming() },
                        visible: ${ state.streaming() },
                        color: ColorToken::Primary
                    )
                    Text (
                        ">",
                        width: 1,
                        paragraph: LABEL_BOLD_START,
                        text_color: ColorToken::Success,
                        visible: ${ !state.streaming() }
                    )
                }
                Text (
                    "mirui-agent",
                    paragraph: LABEL_BOLD_START,
                    text_color: ColorToken::Primary
                )
                Text (
                    "/",
                    paragraph: LABEL_START,
                    text_color: ColorToken::Outline
                )
                Text (
                    "W-Mai/mirui",
                    grow: Fixed::ONE,
                    paragraph: LABEL_START,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Button (
                    id: "agent_model_btn",
                    size: ButtonSize::Custom,
                    height: 1,
                    padding: Padding::horizontal(1),
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        ${ state.model_label() },
                        paragraph: LABEL_CENTER,
                        text_color: ColorToken::Secondary
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap { state.cycle_model(); }
                Text (
                    text: ${
                        format_args!(
                            "{}.{}k tok", state.tokens_tenths_k() / 10, state.tokens_tenths_k() % 10
                        )
                    },
                    capacity: 14,
                    id: "agent_tokens",
                    paragraph: LABEL_END,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            Divider (color: ColorToken::Outline)

            // Main Scrollable Bounded Transcript
            Scroll (
                id: "agent_transcript",
                grow: Fixed::ONE,
                padding: Padding::horizontal(1),
                gap: 1,
                bg_color: ColorToken::Surface
            ) [
                TranscriptScrollMarker,
                Focusable,
                Scrollbar::vertical(),
            ] {
                walk 0..MAX_ENTRIES with idx {
                    if ${ state.entry_count() > idx } {
                        transcript_entry (idx, state.clone())
                    }
                }
            }
            Divider (color: ColorToken::Outline)

            // Quick-Prompt Action Strip (height: 1)
            Row (
                id: "agent_quick_bar",
                height: 1,
                padding: Padding::horizontal(1),
                gap: 1,
                align: AlignItems::Center,
                bg_color: ColorToken::Surface
            ) {
                Button (
                    id: "agent_btn_slash",
                    size: ButtonSize::Custom,
                    height: 1,
                    padding: Padding::horizontal(1),
                    normal_color: ${ if state.slash_open() { ColorToken::Primary } else { ColorToken::SurfaceVariant } },
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "/",
                        paragraph: LABEL_CENTER,
                        text_color: ${ if state.slash_open() { ColorToken::OnPrimary } else { ColorToken::Primary } }
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_open_slash_button::callback(state.clone()))
                quick_command_button ("agent_btn_diff", "/diff", SlashAction::Diff, state.clone())
                quick_command_button ("agent_btn_test", "/test", SlashAction::Test, state.clone())
                quick_command_button ("agent_btn_plan", "/plan", SlashAction::Plan, state.clone())
                quick_command_button (
                    "agent_btn_bench",
                    "/bench",
                    SlashAction::Bench,
                    state.clone()
                )
                Spacer ()
                quick_command_button (
                    "agent_btn_clear",
                    "Clear",
                    SlashAction::Clear,
                    state.clone()
                )
            }

            // Auto-Growing Composer Row (`lines: 1`, `max_rows: 4`) + Send Button
            Row (
                padding: Padding::horizontal(1),
                gap: 1,
                align: AlignItems::FlexEnd,
                bg_color: ColorToken::Surface
            ) {
                TextInput (
                    id: "agent_composer",
                    grow: Fixed::ONE,
                    min_width: 0,
                    lines: 1,
                    max_rows: 4,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Outline, 1)
                ) [
                    ComposerInputMarker,
                    composer_editing,
                    TextInputCaret::new(),
                    Placeholder::new("Ask or type / for commands..."),
                ]
                    on Key(on_composer_key::callback(state.clone(), composer_doc.clone()))
                    on TextEditing::Changed(on_composer_changed::callback(state.clone(), composer_doc.clone()))
                    on TextEditing::Submitted(on_composer_submit::callback(state.clone(), composer_doc.clone()))
                Button (
                    id: "agent_send_btn",
                    size: ButtonSize::Custom,
                    height: 3,
                    padding: Padding::horizontal(1),
                    border: (ColorToken::Primary, 1),
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Send",
                        paragraph: LABEL_CENTER,
                        text_color: ColorToken::Primary
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_composer_submit::callback(state.clone(), composer_doc))
            }

            // Fixed 1-row Bottom Keymap HelpBar Footer
            Row (
                id: "agent_footer",
                height: 1,
                padding: Padding::horizontal(1),
                gap: 1,
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                HelpBar (
                    id: "agent_help_bar",
                    grow: Fixed::ONE,
                    max_items: 6,
                    key_color: ColorToken::Primary,
                    label_color: ColorToken::OnSurfaceVariant,
                    separator: "  "
                )
                Text (
                    text: ${ format_args!("{} items", state.entry_count()) },
                    capacity: 12,
                    paragraph: LABEL_END,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
        }
    };
}
//~focus-end

#[crate::compose]
pub(super) fn slash_overlay_layer(state: model!(AgentState)) {
    crate::ui! {
        Stack (grow: Fixed::ONE) {
            if ${ state.slash_open() } {
                Column (
                    id: "agent_slash_popover",
                    width: 44,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Primary, 1)
                ) [
                    Popover::at_entity(id("agent_composer"))
                        .with_placement(Placement::TopStart)
                        .with_offset(1),
                ] {
                    Row (height: 1, gap: 1, align: AlignItems::Center) {
                        Text (
                            "Slash Commands",
                            grow: Fixed::ONE,
                            paragraph: LABEL_BOLD_START,
                            text_color: ColorToken::Primary
                        )
                        Text (
                            text: ${
                                let _ = state.slash_rev();
                                format_args!("{}/{}", state.slash_count(), MAX_SLASH_COMMANDS)
                            },
                            capacity: 8,
                            paragraph: LABEL_END,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                    Divider (color: ColorToken::Outline)
                    walk 0..MAX_SLASH_COMMANDS with idx {
                        if ${
                            let _ = state.slash_rev();
                            idx < state.slash_count()
                        } {
                            Row (
                                id: SLASH_ITEM_IDS[idx],
                                height: 1,
                                gap: 1,
                                align: AlignItems::Center,
                                bg_color: ${
                                    if state.slash_selected() == idx {
                                        ColorToken::Surface
                                    } else {
                                        ColorToken::SurfaceVariant
                                    }
                                }
                            ) {
                                Text (
                                    ${ if state.slash_selected() == idx { Cow::Borrowed("▸") } else { Cow::Borrowed(" ") } },
                                    width: 1,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::Primary
                                ) [
                                    IgnoreHitTest,
                                ]
                                Text (
                                    ${
                                        let _ = state.slash_rev();
                                        state.slash_row_name(idx)
                                    },
                                    width: 8,
                                    paragraph: LABEL_BOLD_START,
                                    text_color: ${
                                        if state.slash_selected() == idx {
                                            ColorToken::Primary
                                        } else {
                                            ColorToken::OnSurface
                                        }
                                    }
                                ) [
                                    IgnoreHitTest,
                                ]
                                Text (
                                    ${
                                        let _ = state.slash_rev();
                                        state.slash_row_desc(idx)
                                    },
                                    grow: Fixed::ONE,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurfaceVariant
                                ) [
                                    IgnoreHitTest,
                                ]
                            } on Tap(on_slash_row_tap::callback(idx, state.clone()))
                        }
                    }
                    if ${
                        let _ = state.slash_rev();
                        state.slash_count() == 0
                    } {
                        Text (
                            "No matching slash command",
                            height: 1,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                    Divider (color: ColorToken::Outline)
                    Text (
                        "↑↓ Pick  Tab Fill  Enter Run  Esc Close",
                        height: 1,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                } on PopoverDismissed { state.close_slash(); }
            }
        }
    };
}
