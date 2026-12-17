//! Type-aware interactive value row (`compose_value_row`) for the Studio Model Inspector.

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

use super::super::controls::{StudioBtn, StudioBtnTone};
use super::super::icons::ICON_CLOSE_MINI;
use super::super::state::SharedHostState;
use super::super::style::*;
use super::{ModelRowItem, ModelUiAction, RowKindTag};

type HostRef = Rc<RefCell<SharedHostState>>;

pub(super) fn push_model_action(state: &HostRef, action: ModelUiAction) {
    state.borrow_mut().pending_model_actions.push(action);
}

#[mirui::compose]
pub(super) fn compose_remove_btn(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_del = row.clone();
    let st_del = Rc::clone(&state);
    ui! {
        StudioBtn (
            style: MODEL_STEP_BTN_STYLE,
            width: 16,
            height: 16,
            tone: StudioBtnTone::Ghost,
            hint_label: "Remove Entry",
            hint_key: "",
            justify: JustifyContent::Center
        ) {
            Icon (path: ICON_CLOSE_MINI, color: MUTED, size: Dimension::px(8))
        } on Tap {
            let op = row_del.read(|r| r.remove_op.clone());
            push_model_action(&st_del, ModelUiAction::RowOp(op));
        }
    }
}

#[mirui::compose]
pub(super) fn compose_value_row(row: model!(ModelRowItem), state: HostRef) -> Entity {
    let row_caret = row.clone();
    let row_bool = row.clone();
    let row_t_l = row.clone();
    let row_t_r = row.clone();
    let row_n_d = row.clone();
    let row_n_p = row.clone();
    let row_n_i = row.clone();
    let row_txt = row.clone();
    let row_col = row.clone();
    let row_c_d = row.clone();
    let row_c_p = row.clone();
    let row_c_i = row.clone();
    let row_v_a = row.clone();
    let row_v_c = row.clone();

    let st_caret = Rc::clone(&state);
    let st_bool = Rc::clone(&state);
    let st_t_l = Rc::clone(&state);
    let st_t_r = Rc::clone(&state);
    let st_n_d = Rc::clone(&state);
    let st_n_p = Rc::clone(&state);
    let st_n_i = Rc::clone(&state);
    let st_txt = Rc::clone(&state);
    let st_col = Rc::clone(&state);
    let st_c_d = Rc::clone(&state);
    let st_c_p = Rc::clone(&state);
    let st_c_i = Rc::clone(&state);
    let st_v_a = Rc::clone(&state);
    let st_v_c = Rc::clone(&state);

    ui! {
        Row (
            grow: Fixed::ONE,
            height: 22,
            padding: Padding::hv_px(4, 0),
            gap: 4,
            border_radius: 4,
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween
        ) {
            if ${ row.has_caret() } {
                StudioBtn (
                    tone: StudioBtnTone::Ghost,
                    hint_label: "Expand / Collapse",
                    hint_key: "",
                    grow: Fixed::ONE,
                    height: 20,
                    gap: 4,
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
                    push_model_action(&st_caret, ModelUiAction::RowOp(op));
                }
            } else {
                Row (gap: 4, align: AlignItems::Center, grow: Fixed::ONE) {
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
            Row (gap: 3, align: AlignItems::Center, shrink: Fixed::ZERO) {
                if ${ row.kind_tag() == RowKindTag::Bool } {
                    StudioBtn (
                        width: 32,
                        height: 17,
                        padding: Padding::hv_px(2, 0),
                        border_radius: 9,
                        border: (BORDER, 1),
                        tone: ${ if row.bool_on() { StudioBtnTone::PrimaryActive } else { StudioBtnTone::Ghost } },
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
                        let op = row_bool.read(|r| r.primary_op.clone());
                        push_model_action(&st_bool, ModelUiAction::RowOp(op));
                    }
                }
                if ${ row.kind_tag() == RowKindTag::Toggle2 } {
                    Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        StudioBtn (
                            style: MODEL_PILL_BTN_STYLE,
                            tone: ${
                                if !row.bool_on() {
                                    if row.warn_left() {
                                        StudioBtnTone::ErrorActive
                                    } else {
                                        StudioBtnTone::PrimaryActive
                                    }
                                } else {
                                    StudioBtnTone::Ghost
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
                            let op = row_t_l.read(|r| r.dec_op.clone());
                            push_model_action(&st_t_l, ModelUiAction::RowOp(op));
                        }
                        StudioBtn (
                            style: MODEL_PILL_BTN_STYLE,
                            tone: ${ if row.bool_on() { StudioBtnTone::PrimaryActive } else { StudioBtnTone::Ghost } },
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
                            let op = row_t_r.read(|r| r.inc_op.clone());
                            push_model_action(&st_t_r, ModelUiAction::RowOp(op));
                        }
                    }
                }
                if ${ row.kind_tag() == RowKindTag::Numeric } {
                    Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        StudioBtn (
                            style: MODEL_STEP_BTN_STYLE,
                            tone: StudioBtnTone::Ghost,
                            hint_label: "Decrement",
                            hint_key: "",
                            justify: JustifyContent::Center
                        ) {
                            Icon (path: ICON_MINUS, color: MUTED, size: Dimension::px(9))
                        } on Tap {
                            let op = row_n_d.read(|r| r.dec_op.clone());
                            push_model_action(&st_n_d, ModelUiAction::RowOp(op));
                        }
                        StudioBtn (
                            style: MODEL_PILL_BTN_STYLE,
                            min_width: 44,
                            max_width: 82,
                            bg_color: WELL,
                            tone: ${ if row.is_editing() { StudioBtnTone::PrimaryActive } else { StudioBtnTone::Ghost } },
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
                            let op = row_n_p.read(|r| r.primary_op.clone());
                            push_model_action(&st_n_p, ModelUiAction::RowOp(op));
                        }
                        StudioBtn (
                            style: MODEL_STEP_BTN_STYLE,
                            tone: StudioBtnTone::Ghost,
                            hint_label: "Increment",
                            hint_key: "",
                            justify: JustifyContent::Center
                        ) {
                            Icon (path: ICON_PLUS, color: MUTED, size: Dimension::px(9))
                        } on Tap {
                            let op = row_n_i.read(|r| r.inc_op.clone());
                            push_model_action(&st_n_i, ModelUiAction::RowOp(op));
                        }
                    }
                }
                if ${ row.kind_tag() == RowKindTag::Text } {
                    StudioBtn (
                        style: MODEL_PILL_BTN_STYLE,
                        max_width: 124,
                        bg_color: WELL,
                        tone: ${ if row.is_editing() { StudioBtnTone::PrimaryActive } else { StudioBtnTone::Ghost } },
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
                        let op = row_txt.read(|r| r.primary_op.clone());
                        push_model_action(&st_txt, ModelUiAction::RowOp(op));
                    }
                }
                if ${ row.kind_tag() == RowKindTag::Color } {
                    StudioBtn (
                        style: MODEL_PILL_BTN_STYLE,
                        gap: 4,
                        bg_color: WELL,
                        tone: ${ if row.is_editing() { StudioBtnTone::PrimaryActive } else { StudioBtnTone::Ghost } },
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
                        let op = row_col.read(|r| r.primary_op.clone());
                        push_model_action(&st_col, ModelUiAction::RowOp(op));
                    }
                }
                if ${ row.kind_tag() == RowKindTag::Cycle } {
                    Row (gap: 2, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        StudioBtn (
                            style: MODEL_STEP_BTN_STYLE,
                            tone: StudioBtnTone::Ghost,
                            hint_label: "Previous",
                            hint_key: "",
                            justify: JustifyContent::Center
                        ) {
                            Icon (path: ICON_CHEVRON_LEFT, color: MUTED, size: Dimension::px(9))
                        } on Tap {
                            let op = row_c_d.read(|r| r.dec_op.clone());
                            push_model_action(&st_c_d, ModelUiAction::RowOp(op));
                        }
                        StudioBtn (
                            style: MODEL_PILL_BTN_STYLE,
                            min_width: 48,
                            max_width: 84,
                            bg_color: WELL,
                            tone: ${ if row.is_editing() { StudioBtnTone::PrimaryActive } else { StudioBtnTone::Ghost } },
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
                            let op = row_c_p.read(|r| r.primary_op.clone());
                            push_model_action(&st_c_p, ModelUiAction::RowOp(op));
                        }
                        StudioBtn (
                            style: MODEL_STEP_BTN_STYLE,
                            tone: StudioBtnTone::Ghost,
                            hint_label: "Next",
                            hint_key: "",
                            justify: JustifyContent::Center
                        ) {
                            Icon (path: ICON_CHEVRON_RIGHT, color: MUTED, size: Dimension::px(9))
                        } on Tap {
                            let op = row_c_i.read(|r| r.inc_op.clone());
                            push_model_action(&st_c_i, ModelUiAction::RowOp(op));
                        }
                    }
                }
                if ${ row.kind_tag() == RowKindTag::Composite } {
                    Row (gap: 3, align: AlignItems::Center, shrink: Fixed::ZERO) {
                        Text (
                            ${ row.aux_badge().clone() },
                            text_color: MUTED,
                            font_size: 9,
                            paragraph: label()
                        )
                        if ${ row.can_add() } {
                            StudioBtn (
                                style: MODEL_STEP_BTN_STYLE,
                                width: 17,
                                height: 17,
                                tone: StudioBtnTone::Ghost,
                                hint_label: "Push Default",
                                hint_key: "",
                                justify: JustifyContent::Center
                            ) {
                                Icon (
                                    path: ICON_PLUS,
                                    color: PRIMARY_SOFT,
                                    size: Dimension::px(9)
                                )
                            } on Tap {
                                let op = row_v_a.read(|r| r.add_op.clone());
                                push_model_action(&st_v_a, ModelUiAction::RowOp(op));
                            }
                        }
                        if ${ row.can_clear() } {
                            StudioBtn (
                                style: MODEL_PILL_BTN_STYLE,
                                height: 17,
                                padding: Padding::hv_px(4, 0),
                                tone: StudioBtnTone::Ghost,
                                hint_label: "Clear Vec",
                                hint_key: ""
                            ) {
                                Text ("Clr", text_color: MUTED, font_size: 8, paragraph: label())
                            } on Tap {
                                let op = row_v_c.read(|r| r.clear_op.clone());
                                push_model_action(&st_v_c, ModelUiAction::RowOp(op));
                            }
                        }
                    }
                }
                if ${ row.kind_tag() == RowKindTag::ReadOnly } {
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
                if ${ row.has_remove() } {
                    compose_remove_btn (row.clone(), Rc::clone(&state))
                }
            }
        }
    }
}
