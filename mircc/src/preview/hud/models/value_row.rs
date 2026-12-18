//! Type-aware interactive value row (`compose_value_row`) decomposed into
//! focused, idiomatic `#[mirui::compose]` micro-components.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::anim::SNAPPY;
use mirui::core::model::ModelHandle;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::icons::{
    ICON_CHEVRON_DOWN, ICON_CHEVRON_LEFT, ICON_CHEVRON_RIGHT, ICON_MINUS, ICON_PLUS,
};
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent, Padding};
use mirui::ui::theme::ThemedColor;

use super::super::controls::{StudioButton, StudioButtonTone};
use super::super::icons::ICON_CLOSE_MINI;
use super::super::state::SharedHostState;
use super::super::style::*;
use super::{ModelRowItem, ModelUiAction, RowKindTag};

type HostRef = Rc<RefCell<SharedHostState>>;

pub(super) fn push_model_action(state: &HostRef, action: ModelUiAction) {
    state.borrow_mut().pending_model_actions.push(action);
}

#[mirui::compose]
pub(super) fn compose_remove_button(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_del = row.clone();
    ui! {
        StudioButton (
            style: MODEL_STEP_BUTTON_STYLE,
            width: 16,
            height: 16,
            border_radius: 3,
            tone: StudioButtonTone::DangerGhost,
            hint_label: "Remove Entry",
            hint_key: "",
            justify: JustifyContent::Center
        ) {
            Icon (path: ICON_CLOSE_MINI, color: MUTED, size: Dimension::px(8))
        } on Tap {
            let op = row_del.read(|r| r.remove_op.clone());
            push_model_action(&state, ModelUiAction::RowOp(op));
        }
    }
}

#[mirui::compose]
fn compose_row_label(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_caret = row.clone();
    ui! {
        Row (grow: Fixed::ONE, align: AlignItems::Center) {
            if ${ row.has_caret() } {
                StudioButton (
                    tone: StudioButtonTone::RowGhost,
                    hint_label: "Expand / Collapse",
                    hint_key: "",
                    grow: Fixed::ONE,
                    height: 20,
                    padding: Padding::hv_px(4, 0),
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
                        text_color: INK,
                        font_size: 10,
                        paragraph: label()
                    )
                    if ${ !row.type_badge().is_empty() } {
                        Text (
                            ${ row.type_badge().clone() },
                            text_color: MUTED,
                            font_size: 8,
                            grow: Fixed::ONE,
                            paragraph: label()
                        )
                    }
                } on Tap {
                    let op = row_caret.read(|r| r.primary_op.clone());
                    push_model_action(&state, ModelUiAction::RowOp(op));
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
                        text_color: INK,
                        font_size: 10,
                        paragraph: label()
                    )
                    if ${ !row.type_badge().is_empty() } {
                        Text (
                            ${ row.type_badge().clone() },
                            text_color: MUTED,
                            font_size: 8,
                            grow: Fixed::ONE,
                            paragraph: label()
                        )
                    }
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_bool_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_tap = row.clone();
    ui! {
        StudioButton (
            width: 32,
            height: 17,
            padding: Padding::hv_px(2, 0),
            border_radius: 9,
            tone: ${
                if row.bool_on() {
                    StudioButtonTone::PrimaryActive
                } else {
                    StudioButtonTone::Control
                }
            },
            hint_label: "Toggle Bool",
            hint_key: "",
            direction: FlexDirection::Row,
            align: AlignItems::Center,
            shrink: Fixed::ZERO
        ) {
            View (
                width: ${ if row.bool_on() { 15 } else { 0 } },
                height: 1,
                shrink: Fixed::ZERO,
                animate: (width = SNAPPY)
            )
            View (
                width: 11,
                height: 11,
                border_radius: 6,
                bg_color: ${ if row.bool_on() { PRIMARY_SOFT } else { MUTED } },
                shrink: Fixed::ZERO
            )
        } on Tap {
            let op = row_tap.read(|r| r.primary_op.clone());
            push_model_action(&state, ModelUiAction::RowOp(op));
        }
    }
}

#[mirui::compose]
fn compose_toggle2_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_l = row.clone();
    let row_r = row.clone();
    let st_l = Rc::clone(&state);
    ui! {
        Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
            StudioButton (
                style: MODEL_PILL_BUTTON_STYLE,
                tone: ${
                    if !row.bool_on() {
                        if row.warn_left() {
                            StudioButtonTone::ErrorActive
                        } else {
                            StudioButtonTone::PrimaryActive
                        }
                    } else {
                        StudioButtonTone::Control
                    }
                },
                hint_label: "Switch Variant",
                hint_key: ""
            ) {
                Text (
                    ${ row.left_label() },
                    text_color: ${ if !row.bool_on() { INK } else { MUTED } },
                    font_size: 9,
                    paragraph: label()
                )
            } on Tap {
                let op = row_l.read(|r| r.dec_op.clone());
                push_model_action(&st_l, ModelUiAction::RowOp(op));
            }
            StudioButton (
                style: MODEL_PILL_BUTTON_STYLE,
                tone: ${
                    if row.bool_on() {
                        StudioButtonTone::PrimaryActive
                    } else {
                        StudioButtonTone::Control
                    }
                },
                hint_label: "Switch Variant",
                hint_key: ""
            ) {
                Text (
                    ${ row.right_label() },
                    text_color: ${ if row.bool_on() { PRIMARY_SOFT } else { MUTED } },
                    font_size: 9,
                    paragraph: label()
                )
            } on Tap {
                let op = row_r.read(|r| r.inc_op.clone());
                push_model_action(&state, ModelUiAction::RowOp(op));
            }
        }
    }
}

#[mirui::compose]
fn compose_numeric_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_d = row.clone();
    let row_p = row.clone();
    let row_i = row.clone();
    let st_d = Rc::clone(&state);
    let st_p = Rc::clone(&state);
    ui! {
        Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
            StudioButton (
                style: MODEL_STEP_BUTTON_STYLE,
                tone: StudioButtonTone::Control,
                hint_label: "Decrement",
                hint_key: "",
                justify: JustifyContent::Center
            ) {
                Icon (path: ICON_MINUS, color: MUTED, size: Dimension::px(9))
            } on Tap {
                let op = row_d.read(|r| r.dec_op.clone());
                push_model_action(&st_d, ModelUiAction::RowOp(op));
            }
            StudioButton (
                style: MODEL_PILL_BUTTON_STYLE,
                min_width: 44,
                max_width: 82,
                tone: ${
                    if row.is_editing() {
                        StudioButtonTone::PrimaryActive
                    } else {
                        StudioButtonTone::Field
                    }
                },
                hint_label: "Type Exact Value",
                hint_key: "",
                justify: JustifyContent::Center
            ) {
                Text (
                    ${ row.display().clone() },
                    text_color: ${ if row.is_editing() { PRIMARY_SOFT } else { INK } },
                    font_size: 9,
                    paragraph: label()
                )
            } on Tap {
                let op = row_p.read(|r| r.primary_op.clone());
                push_model_action(&st_p, ModelUiAction::RowOp(op));
            }
            StudioButton (
                style: MODEL_STEP_BUTTON_STYLE,
                tone: StudioButtonTone::Control,
                hint_label: "Increment",
                hint_key: "",
                justify: JustifyContent::Center
            ) {
                Icon (path: ICON_PLUS, color: MUTED, size: Dimension::px(9))
            } on Tap {
                let op = row_i.read(|r| r.inc_op.clone());
                push_model_action(&state, ModelUiAction::RowOp(op));
            }
        }
    }
}

#[mirui::compose]
fn compose_text_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_tap = row.clone();
    ui! {
        StudioButton (
            style: MODEL_PILL_BUTTON_STYLE,
            min_width: 36,
            max_width: 124,
            tone: ${
                if row.is_editing() {
                    StudioButtonTone::PrimaryActive
                } else {
                    StudioButtonTone::Field
                }
            },
            hint_label: "Edit Text",
            hint_key: ""
        ) {
            Text (
                ${ row.display().clone() },
                text_color: ${ if row.is_editing() { PRIMARY_SOFT } else { INK_SOFT } },
                font_size: 9,
                paragraph: label()
            )
        } on Tap {
            let op = row_tap.read(|r| r.primary_op.clone());
            push_model_action(&state, ModelUiAction::RowOp(op));
        }
    }
}

#[mirui::compose]
fn compose_color_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_tap = row.clone();
    ui! {
        StudioButton (
            style: MODEL_PILL_BUTTON_STYLE,
            gap: 4,
            tone: ${
                if row.is_editing() {
                    StudioButtonTone::PrimaryActive
                } else {
                    StudioButtonTone::Field
                }
            },
            hint_label: "Edit #RRGGBBAA",
            hint_key: ""
        ) {
            View (
                width: 11,
                height: 11,
                border_radius: 3,
                border: (BORDER, 1),
                shrink: Fixed::ZERO,
                bg_color: ${
                    ThemedColor::Raw(
                        Color::rgba(row.swatch_r(), row.swatch_g(), row.swatch_b(), row.swatch_a()),
                    )
                }
            )
            Text (
                ${ row.display().clone() },
                text_color: ${ if row.is_editing() { PRIMARY_SOFT } else { INK_SOFT } },
                font_size: 9,
                paragraph: label()
            )
        } on Tap {
            let op = row_tap.read(|r| r.primary_op.clone());
            push_model_action(&state, ModelUiAction::RowOp(op));
        }
    }
}

#[mirui::compose]
fn compose_cycle_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_d = row.clone();
    let row_p = row.clone();
    let row_i = row.clone();
    let st_d = Rc::clone(&state);
    let st_p = Rc::clone(&state);
    ui! {
        Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
            StudioButton (
                style: MODEL_STEP_BUTTON_STYLE,
                tone: StudioButtonTone::Control,
                hint_label: "Previous",
                hint_key: "",
                justify: JustifyContent::Center
            ) {
                Icon (path: ICON_CHEVRON_LEFT, color: MUTED, size: Dimension::px(9))
            } on Tap {
                let op = row_d.read(|r| r.dec_op.clone());
                push_model_action(&st_d, ModelUiAction::RowOp(op));
            }
            StudioButton (
                style: MODEL_PILL_BUTTON_STYLE,
                min_width: 48,
                max_width: 84,
                tone: ${
                    if row.is_editing() {
                        StudioButtonTone::PrimaryActive
                    } else {
                        StudioButtonTone::Field
                    }
                },
                hint_label: "Cycle / Edit",
                hint_key: "",
                justify: JustifyContent::Center
            ) {
                Text (
                    ${ row.display().clone() },
                    text_color: INK,
                    font_size: 9,
                    paragraph: label()
                )
            } on Tap {
                let op = row_p.read(|r| r.primary_op.clone());
                push_model_action(&st_p, ModelUiAction::RowOp(op));
            }
            StudioButton (
                style: MODEL_STEP_BUTTON_STYLE,
                tone: StudioButtonTone::Control,
                hint_label: "Next",
                hint_key: "",
                justify: JustifyContent::Center
            ) {
                Icon (path: ICON_CHEVRON_RIGHT, color: MUTED, size: Dimension::px(9))
            } on Tap {
                let op = row_i.read(|r| r.inc_op.clone());
                push_model_action(&state, ModelUiAction::RowOp(op));
            }
        }
    }
}

#[mirui::compose]
fn compose_composite_ctrl(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_a = row.clone();
    let row_c = row.clone();
    let st_a = Rc::clone(&state);
    ui! {
        Row (gap: 3, align: AlignItems::Center, shrink: Fixed::ZERO) {
            Text (
                ${ row.aux_badge().clone() },
                text_color: MUTED,
                font_size: 9,
                paragraph: label()
            )
            if ${ row.can_add() } {
                StudioButton (
                    style: MODEL_STEP_BUTTON_STYLE,
                    width: 17,
                    height: 17,
                    tone: StudioButtonTone::Control,
                    hint_label: "Push Default",
                    hint_key: "",
                    justify: JustifyContent::Center
                ) {
                    Icon (path: ICON_PLUS, color: PRIMARY_SOFT, size: Dimension::px(9))
                } on Tap {
                    let op = row_a.read(|r| r.add_op.clone());
                    push_model_action(&st_a, ModelUiAction::RowOp(op));
                }
            }
            if ${ row.can_clear() } {
                StudioButton (
                    style: MODEL_PILL_BUTTON_STYLE,
                    height: 17,
                    padding: Padding::hv_px(4, 0),
                    tone: StudioButtonTone::Control,
                    hint_label: "Clear Vec",
                    hint_key: ""
                ) {
                    Text ("Clr", text_color: MUTED, font_size: 8, paragraph: label())
                } on Tap {
                    let op = row_c.read(|r| r.clear_op.clone());
                    push_model_action(&state, ModelUiAction::RowOp(op));
                }
            }
        }
    }
}

#[mirui::compose]
fn compose_readonly_ctrl(row: model!(ModelRowItem)) -> Entity {
    ui! {
        Row (gap: 4, align: AlignItems::Center, shrink: Fixed::ZERO) {
            if ${ row.bool_on() } {
                View (
                    width: 10,
                    height: 10,
                    border_radius: 2,
                    border: (BORDER, 1),
                    shrink: Fixed::ZERO,
                    bg_color: ${
                        ThemedColor::Raw(
                            Color::rgba(row.swatch_r(), row.swatch_g(), row.swatch_b(), row.swatch_a()),
                        )
                    }
                )
            }
            Text (
                ${ row.display().clone() },
                text_color: MUTED,
                font_size: 9,
                max_width: 112,
                paragraph: label()
            )
        }
    }
}

#[mirui::compose]
pub(super) fn compose_value_row(row: model!(ModelRowItem), state: HostRef) -> Entity {
    ui! {
        Row (
            grow: Fixed::ONE,
            height: 22,
            padding: Padding::hv_px(2, 0),
            gap: 4,
            border_radius: 4,
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween
        ) {
            compose_row_label (row.clone(), Rc::clone(&state))
            Row (gap: 3, align: AlignItems::Center, shrink: Fixed::ZERO) {
                if ${ row.kind_tag() == RowKindTag::Bool } {
                    compose_bool_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::Toggle2 } {
                    compose_toggle2_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::Numeric } {
                    compose_numeric_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::Text } {
                    compose_text_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::Color } {
                    compose_color_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::Cycle } {
                    compose_cycle_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::Composite } {
                    compose_composite_ctrl (row.clone(), Rc::clone(&state))
                }
                if ${ row.kind_tag() == RowKindTag::ReadOnly } {
                    compose_readonly_ctrl (row.clone())
                }
                if ${ row.has_remove() } {
                    compose_remove_button (row.clone(), Rc::clone(&state))
                }
            }
        }
    }
}
