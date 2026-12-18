//! Declarative Playground-Studio Model Inspector sidebar container, inline
//! `TextInput` editor card, and model/section/item headers.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::core::model::ModelHandle;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::types::{Dimension, Fixed};
use mirui::ui::icons::{ICON_CHEVRON_DOWN, ICON_CHEVRON_RIGHT, ICON_PLUS};
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding};
use mirui::ui::widgets::TextEditing;

use super::super::controls::{StudioButton, StudioButtonTone};
use super::super::icons::{ICON_CHECK_MINI, ICON_CLOSE_MINI, ICON_MODELS};
use super::super::state::{HudAction, SharedHostState};
use super::super::style::*;
use super::value_row::{compose_remove_button, compose_value_row, push_model_action};
use super::{ModelInspectorHud, ModelRowItem, ModelUiAction, RowKindTag};

type HostRef = Rc<RefCell<SharedHostState>>;

fn push_hud_action(state: &HostRef, action: HudAction) {
    state.borrow_mut().pending_actions.push(action);
}

#[mirui::compose]
fn compose_inline_editor(models: model!(ModelInspectorHud), state: HostRef) -> Entity {
    let act_apply = Rc::clone(&state);
    let act_cancel = Rc::clone(&state);
    let act_chg = Rc::clone(&state);
    let act_sub = Rc::clone(&state);
    let doc = models.editor_doc();
    ui! {
        Column (
            width: Dimension::FULL,
            padding: Padding::hv_px(9, 7),
            gap: 5,
            bg_color: PANEL,
            align: AlignItems::Stretch,
            shrink: Fixed::ZERO
        ) {
            Row (
                width: Dimension::FULL,
                gap: 4,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Text (
                    ${ models.editing_title().clone() },
                    text_color: PRIMARY_SOFT,
                    font_size: 9,
                    grow: Fixed::ONE,
                    paragraph: label()
                )
                Row (gap: 3, align: AlignItems::Center, shrink: Fixed::ZERO) {
                    StudioButton (
                        style: MODEL_STEP_BUTTON_STYLE,
                        tone: StudioButtonTone::Accent,
                        hint_label: "Apply Value",
                        hint_key: "Enter",
                        justify: JustifyContent::Center
                    ) {
                        Icon (path: ICON_CHECK_MINI, color: ON_PRIMARY, size: Dimension::px(10))
                    } on Tap { push_model_action(&act_apply, ModelUiAction::CommitInlineEdit); }
                    StudioButton (
                        style: MODEL_STEP_BUTTON_STYLE,
                        tone: StudioButtonTone::Control,
                        hint_label: "Cancel Edit",
                        hint_key: "Esc",
                        justify: JustifyContent::Center
                    ) {
                        Icon (path: ICON_CLOSE_MINI, color: MUTED, size: Dimension::px(9))
                    } on Tap { push_model_action(&act_cancel, ModelUiAction::CancelInlineEdit); }
                }
            }
            TextInput (
                id: "studio_model_editor_input",
                width: Dimension::FULL,
                height: 24,
                padding: Padding::hv_px(7, 4),
                font_size: 11,
                text_color: INK,
                cursor_color: PRIMARY,
                focus_border_color: PRIMARY,
                placeholder_color: MUTED,
                bg_color: CHROME,
                border: (PRIMARY_BORDER, 1),
                border_radius: 5
            ) [
                TextEditing::new(doc),
            ]
                on TextEditing::Changed { push_model_action(&act_chg, ModelUiAction::InlineTextChanged); }
                on TextEditing::Submitted { push_model_action(&act_sub, ModelUiAction::CommitInlineEdit); }
            if ${ !models.editing_error().is_empty() } {
                Text (
                    ${ models.editing_error().clone() },
                    text_color: ERR,
                    font_size: 9,
                    paragraph: label()
                )
            }
            Row (width: Dimension::FULL, height: 1, bg_color: PRIMARY_BORDER)
        }
    }
}

#[mirui::compose]
fn compose_model_header_row(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_tap = row.clone();
    ui! {
        StudioButton (
            tone: StudioButtonTone::Card,
            hint_label: "Toggle Model",
            hint_key: "",
            grow: Fixed::ONE,
            height: 28,
            padding: Padding::hv_px(8, 0),
            gap: 6,
            border_radius: 8,
            direction: FlexDirection::Row,
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween
        ) {
            Row (gap: 5, align: AlignItems::Center, grow: Fixed::ONE) {
                Icon (
                    path: ${ if row.expanded() { ICON_CHEVRON_DOWN } else { ICON_CHEVRON_RIGHT } },
                    color: MUTED,
                    size: Dimension::px(10)
                )
                Text (
                    ${ row.name().clone() },
                    text_color: INK,
                    font_size: 11,
                    grow: Fixed::ONE,
                    paragraph: label()
                )
            }
            Row (gap: 4, align: AlignItems::Center, shrink: Fixed::ZERO) {
                if ${ !row.type_badge().is_empty() } {
                    Row (
                        padding: Padding::hv_px(5, 1),
                        border_radius: 4,
                        bg_color: PRIMARY_BG,
                        border: (PRIMARY_BORDER, 1),
                        align: AlignItems::Center
                    ) {
                        Text (
                            ${ row.type_badge().clone() },
                            text_color: PRIMARY_SOFT,
                            font_size: 8,
                            paragraph: label()
                        )
                    }
                }
                Row (
                    padding: Padding::hv_px(6, 1),
                    border_radius: 5,
                    bg_color: CHROME,
                    border: (BORDER, 1),
                    align: AlignItems::Center
                ) {
                    Text (
                        ${ row.aux_badge().clone() },
                        text_color: PRIMARY_SOFT,
                        font_size: 9,
                        paragraph: label()
                    )
                }
            }
        } on Tap {
            let op = row_tap.read(|r| r.primary_op.clone());
            push_model_action(&state, ModelUiAction::RowOp(op));
        }
    }
}

#[mirui::compose]
fn compose_child_section_row(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_tap_full = row.clone();
    let row_tap_split = row.clone();
    let row_add = row.clone();
    let row_clr = row.clone();
    let st_tap_full = Rc::clone(&state);
    let st_tap_split = Rc::clone(&state);
    let st_add = Rc::clone(&state);
    let st_clr = Rc::clone(&state);
    ui! {
        Row (grow: Fixed::ONE, align: AlignItems::Center) {
            if ${ !row.can_add() && !row.can_clear() } {
                StudioButton (
                    tone: StudioButtonTone::SubtleCard,
                    hint_label: "Toggle Section",
                    hint_key: "",
                    grow: Fixed::ONE,
                    height: 24,
                    padding: Padding::hv_px(7, 0),
                    gap: 5,
                    border_radius: 5,
                    direction: FlexDirection::Row,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Row (gap: 4, align: AlignItems::Center, grow: Fixed::ONE) {
                        Icon (
                            path: ${ if row.expanded() { ICON_CHEVRON_DOWN } else { ICON_CHEVRON_RIGHT } },
                            color: MUTED,
                            size: Dimension::px(9)
                        )
                        Text (
                            ${ row.name().clone() },
                            text_color: INK,
                            font_size: 10,
                            paragraph: label()
                        )
                        Text (
                            ${ row.type_badge().clone() },
                            text_color: MUTED,
                            font_size: 8,
                            grow: Fixed::ONE,
                            paragraph: label()
                        )
                    }
                    if ${ !row.aux_badge().is_empty() } {
                        Text (
                            ${ row.aux_badge().clone() },
                            text_color: MUTED,
                            font_size: 9,
                            shrink: Fixed::ZERO,
                            paragraph: label()
                        )
                    }
                } on Tap {
                    let op = row_tap_full.read(|r| r.primary_op.clone());
                    push_model_action(&st_tap_full, ModelUiAction::RowOp(op));
                }
            } else {
                Row (
                    grow: Fixed::ONE,
                    height: 24,
                    padding: Padding::hv_px(2, 2),
                    gap: 3,
                    border_radius: 5,
                    border: (BORDER, 1),
                    bg_color: PANEL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    StudioButton (
                        tone: StudioButtonTone::RowGhost,
                        hint_label: "Toggle Section",
                        hint_key: "",
                        grow: Fixed::ONE,
                        height: 18,
                        padding: Padding::hv_px(5, 0),
                        gap: 4,
                        border_radius: 3,
                        direction: FlexDirection::Row,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween
                    ) {
                        Row (gap: 4, align: AlignItems::Center, grow: Fixed::ONE) {
                            Icon (
                                path: ${ if row.expanded() { ICON_CHEVRON_DOWN } else { ICON_CHEVRON_RIGHT } },
                                color: MUTED,
                                size: Dimension::px(9)
                            )
                            Text (
                                ${ row.name().clone() },
                                text_color: INK,
                                font_size: 10,
                                paragraph: label()
                            )
                            Text (
                                ${ row.type_badge().clone() },
                                text_color: MUTED,
                                font_size: 8,
                                grow: Fixed::ONE,
                                paragraph: label()
                            )
                        }
                        if ${ !row.aux_badge().is_empty() } {
                            Text (
                                ${ row.aux_badge().clone() },
                                text_color: MUTED,
                                font_size: 9,
                                shrink: Fixed::ZERO,
                                paragraph: label()
                            )
                        }
                    } on Tap {
                        let op = row_tap_split.read(|r| r.primary_op.clone());
                        push_model_action(&st_tap_split, ModelUiAction::RowOp(op));
                    }
                    Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        if ${ row.can_add() } {
                            StudioButton (
                                style: MODEL_STEP_BUTTON_STYLE,
                                width: 18,
                                height: 18,
                                border_radius: 3,
                                tone: ${
                                    if row.is_editing() {
                                        StudioButtonTone::PrimaryActive
                                    } else {
                                        StudioButtonTone::Control
                                    }
                                },
                                hint_label: "Add Entry",
                                hint_key: "",
                                justify: JustifyContent::Center
                            ) {
                                Icon (
                                    path: ICON_PLUS,
                                    color: PRIMARY_SOFT,
                                    size: Dimension::px(9)
                                )
                            } on Tap {
                                let op = row_add.read(|r| r.add_op.clone());
                                push_model_action(&st_add, ModelUiAction::RowOp(op));
                            }
                        }
                        if ${ row.can_clear() } {
                            StudioButton (
                                style: MODEL_PILL_BUTTON_STYLE,
                                height: 18,
                                padding: Padding::hv_px(5, 0),
                                border_radius: 3,
                                tone: StudioButtonTone::Control,
                                hint_label: "Clear All",
                                hint_key: ""
                            ) {
                                Text ("Clr", text_color: MUTED, font_size: 8, paragraph: label())
                            } on Tap {
                                let op = row_clr.read(|r| r.clear_op.clone());
                                push_model_action(&st_clr, ModelUiAction::RowOp(op));
                            }
                        }
                    }
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_item_header_row(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_tap_full = row.clone();
    let row_tap_split = row.clone();
    let st_tap_full = Rc::clone(&state);
    let st_tap_split = Rc::clone(&state);
    ui! {
        Row (grow: Fixed::ONE, align: AlignItems::Center) {
            if ${ row.has_caret() && !row.has_remove() } {
                StudioButton (
                    tone: StudioButtonTone::SubtleCard,
                    hint_label: "Toggle Item",
                    hint_key: "",
                    grow: Fixed::ONE,
                    height: 22,
                    padding: Padding::hv_px(6, 0),
                    gap: 4,
                    border_radius: 4,
                    direction: FlexDirection::Row,
                    align: AlignItems::Center
                ) {
                    Icon (
                        path: ${ if row.expanded() { ICON_CHEVRON_DOWN } else { ICON_CHEVRON_RIGHT } },
                        color: MUTED,
                        size: Dimension::px(9)
                    )
                    Text (
                        ${ row.name().clone() },
                        text_color: INFO_SOFT,
                        font_size: 9,
                        paragraph: label()
                    )
                    Text (
                        ${ row.type_badge().clone() },
                        text_color: MUTED,
                        font_size: 8,
                        grow: Fixed::ONE,
                        paragraph: label()
                    )
                } on Tap {
                    let op = row_tap_full.read(|r| r.primary_op.clone());
                    push_model_action(&st_tap_full, ModelUiAction::RowOp(op));
                }
            } else {
                Row (
                    grow: Fixed::ONE,
                    height: 22,
                    padding: Padding::hv_px(2, 2),
                    gap: 3,
                    border_radius: 4,
                    border: (BORDER, 1),
                    bg_color: CHROME,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    if ${ row.has_caret() } {
                        StudioButton (
                            tone: StudioButtonTone::RowGhost,
                            hint_label: "Toggle Item",
                            hint_key: "",
                            grow: Fixed::ONE,
                            height: 16,
                            padding: Padding::hv_px(4, 0),
                            gap: 4,
                            border_radius: 2,
                            direction: FlexDirection::Row,
                            align: AlignItems::Center
                        ) {
                            Icon (
                                path: ${ if row.expanded() { ICON_CHEVRON_DOWN } else { ICON_CHEVRON_RIGHT } },
                                color: MUTED,
                                size: Dimension::px(9)
                            )
                            Text (
                                ${ row.name().clone() },
                                text_color: INFO_SOFT,
                                font_size: 9,
                                paragraph: label()
                            )
                            Text (
                                ${ row.type_badge().clone() },
                                text_color: MUTED,
                                font_size: 8,
                                grow: Fixed::ONE,
                                paragraph: label()
                            )
                        } on Tap {
                            let op = row_tap_split.read(|r| r.primary_op.clone());
                            push_model_action(&st_tap_split, ModelUiAction::RowOp(op));
                        }
                    } else {
                        Row (
                            padding: Padding::hv_px(4, 0),
                            gap: 4,
                            align: AlignItems::Center,
                            grow: Fixed::ONE
                        ) {
                            Text (
                                ${ row.name().clone() },
                                text_color: INFO_SOFT,
                                font_size: 9,
                                grow: Fixed::ONE,
                                paragraph: label()
                            )
                        }
                    }
                    if ${ row.has_remove() } {
                        compose_remove_button (row.clone(), Rc::clone(&state))
                    }
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_model_row(row: model!(ModelRowItem), state: HostRef) -> Entity {
    ui! {
        Row (width: Dimension::FULL, align: AlignItems::Center, shrink: Fixed::ZERO) {
            if ${ row.indent_px() > 0 } {
                Row (
                    width: ${ row.indent_px() },
                    height: 22,
                    padding: Padding::hv_px(4, 0),
                    align: AlignItems::Stretch,
                    shrink: Fixed::ZERO
                ) {
                    View (width: 1, height: Dimension::FULL, bg_color: RULE, shrink: Fixed::ZERO)
                }
            }
            if ${ row.kind_tag() == RowKindTag::ModelHeader } {
                compose_model_header_row (row.clone(), Rc::clone(&state))
            }
            if ${ row.kind_tag() == RowKindTag::ChildSection } {
                compose_child_section_row (row.clone(), Rc::clone(&state))
            }
            if ${ row.kind_tag() == RowKindTag::ItemHeader } {
                compose_item_header_row (row.clone(), Rc::clone(&state))
            }
            if ${
                row.kind_tag() != RowKindTag::ModelHeader
                    && row.kind_tag() != RowKindTag::ChildSection
                    && row.kind_tag() != RowKindTag::ItemHeader
            } {
                compose_value_row (row.clone(), Rc::clone(&state))
            }
        }
    }
}

/// Docked right-hand Web-Playground-parity Live State sidebar (36px header
/// flush with the stage's top preview strip).
#[mirui::compose]
pub(crate) fn compose_models_sidebar(models: model!(ModelInspectorHud), state: HostRef) -> Entity {
    let act_close = Rc::clone(&state);
    ui! {
        Row (height: Dimension::FULL, align: AlignItems::Stretch, shrink: Fixed::ZERO) {
            View (width: 1, height: Dimension::FULL, bg_color: BORDER, shrink: Fixed::ZERO)
            Column (
                width: MODELS_PANEL_WIDTH,
                height: Dimension::FULL,
                bg_color: CHROME,
                align: AlignItems::Stretch,
                shrink: Fixed::ZERO
            ) {
                Row (
                    width: Dimension::FULL,
                    height: TOP_STRIP_HEIGHT - 1,
                    padding: Padding::hv_px(10, 0),
                    bg_color: PANEL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween,
                    shrink: Fixed::ZERO
                ) {
                    Row (gap: 6, align: AlignItems::Center) {
                        Row (
                            height: 24,
                            padding: Padding::hv_px(8, 0),
                            gap: 5,
                            border_radius: 6,
                            border: (BORDER, 1),
                            bg_color: CHROME,
                            align: AlignItems::Center,
                            shrink: Fixed::ZERO
                        ) {
                            Icon (path: ICON_MODELS, color: PRIMARY_SOFT, size: Dimension::px(11))
                            Text (
                                "State",
                                text_color: PRIMARY_SOFT,
                                font_size: 11,
                                paragraph: label()
                            )
                            Row (
                                height: 15,
                                padding: Padding::hv_px(5, 0),
                                border_radius: 8,
                                bg_color: PRIMARY_BG,
                                align: AlignItems::Center
                            ) {
                                Text (
                                    ${ models.count_badge().clone() },
                                    text_color: PRIMARY_SOFT,
                                    font_size: 9,
                                    paragraph: label()
                                )
                            }
                        }
                    }
                    StudioButton (
                        width: 22,
                        height: 22,
                        border_radius: 5,
                        tone: StudioButtonTone::Ghost,
                        hint_label: "Close State",
                        hint_key: "S",
                        direction: FlexDirection::Row,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center,
                        shrink: Fixed::ZERO
                    ) {
                        Icon (path: ICON_CLOSE_MINI, color: MUTED, size: Dimension::px(9))
                    } on Tap { push_hud_action(&act_close, HudAction::ToggleModels); }
                }
                Row (width: Dimension::FULL, height: 1, bg_color: BORDER, shrink: Fixed::ZERO)
                if ${ models.editing_active() } {
                    compose_inline_editor (models.clone(), Rc::clone(&state))
                }
                if ${ models.is_empty() } {
                    Column (
                        width: Dimension::FULL,
                        grow: Fixed::ONE,
                        padding: 16,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        Text (
                            "No live #[model] slots in this view.",
                            text_color: MUTED,
                            font_size: 10,
                            paragraph: label()
                        )
                    }
                } else {
                    Scroll (
                        width: Dimension::FULL,
                        grow: Fixed::ONE,
                        clip_children: true,
                        padding: Padding::hv_px(8, 8),
                        gap: 4
                    ) {
                        walk ${ models.rows().entries() } with entry by entry.0 {
                            compose_model_row (entry.1, Rc::clone(&state))
                        }
                    }
                }
            }
        }
    }
}
