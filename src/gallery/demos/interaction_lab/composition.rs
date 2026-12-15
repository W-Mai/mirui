use super::state::InteractionModel;
use super::style::{
    ACCENT, BACKGROUND, BORDER, ERROR, MUTED, PANEL, PANEL_ALT, RAISED, SLATE, TEXT, bounded_text,
    card_width, ellipsis_label, gesture_cell_width, status_text,
};
use crate::gallery::brand::MiruiMark;
use crate::input::event::BubbleControl;
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::ui::UserState;
use crate::ui::widgets::{ParagraphStyle, Placeholder};

#[compose]
fn compose_header(model: model!(InteractionModel)) -> Entity {
    ui! {
        Column (
            id: "interaction_lab_header",
            min_height: @id(interaction_lab_document).width { if interaction_lab_document.width < 400 { 116 } else { 96 } },
            gap: 8
        ) {
            Row (
                height: @id(interaction_lab_document).width { if interaction_lab_document.width < 400 { 74 } else { 54 } },
                align: AlignItems::Center,
                gap: 14
            ) {
                View (frame: 32) [
                    MiruiMark,
                ]
                Column (grow: 1, min_width: 0, gap: 3, align: AlignItems::Stretch) {
                    Text (
                        "Interaction Lab",
                        font_size: 22,
                        text_color: TEXT,
                        paragraph: bounded_text(1)
                    )
                    Text (
                        "Gesture actions and observed model state",
                        min_height: 18,
                        font_size: 13,
                        text_color: MUTED,
                        paragraph: bounded_text(2)
                    )
                }
            }
            Row (height: 30, justify: JustifyContent::SpaceBetween) {
                Text (
                    id: "interaction_scroll_status",
                    text: ${ format_args!("Scroll {}", model.scroll_position()) },
                    capacity: 20,
                    grow: 1,
                    min_width: 0,
                    height: 30,
                    font_size: 12,
                    text_color: ${ if model.scrolling() { ACCENT } else { MUTED } },
                    paragraph: ellipsis_label()
                )
                Text (
                    text: ${ if model.disabled() { "Target locked" } else { "Live timeline" } },
                    capacity: 13,
                    frame: (120, 28),
                    bg_color: PANEL,
                    border: (BORDER, 1),
                    border_radius: 14,
                    font_size: 12,
                    text_color: MUTED,
                    paragraph: ParagraphStyle::label()
                )
            }
        }
    }
}

#[compose]
fn compose_gesture_card(model: model!(InteractionModel)) -> Entity {
    ui! {
        Column (
            id: "interaction_gestures",
            grow: 1,
            width: @id(interaction_lab_grid).width { card_width(interaction_lab_grid.width) },
            min_width: 250,
            min_height: @id(interaction_lab_grid).width { if interaction_lab_grid.width < 400 { 340 } else { 304 } },
            padding: 14,
            gap: 11,
            clip_children: true,
            bg_color: PANEL,
            border: (BORDER, 1),
            border_radius: 10,
            align: AlignItems::Stretch
        ) {
            Text (
                "Gestures: tap counts and long press",
                min_height: 28,
                font_size: 14,
                text_color: TEXT,
                paragraph: bounded_text(2)
            )
            Row (
                id: "interaction_gesture_status",
                height: @id(interaction_gestures).width { if interaction_gestures.width < 400 { 52 } else { 28 } },
                wrap: FlexWrap::Wrap,
                row_gap: 4,
                column_gap: 6
            ) {
                Text (
                    id: "interaction_single_status",
                    text: ${ format_args!("single {}", model.single()) },
                    capacity: 14,
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 86,
                    height: 24,
                    font_size: 11,
                    text_color: TEXT,
                    paragraph: status_text()
                )
                Text (
                    id: "interaction_double_status",
                    text: ${ format_args!("double {}", model.double()) },
                    capacity: 14,
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 86,
                    height: 24,
                    font_size: 11,
                    text_color: TEXT,
                    paragraph: status_text()
                )
                Text (
                    id: "interaction_triple_status",
                    text: ${ format_args!("triple {}", model.triple()) },
                    capacity: 14,
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 86,
                    height: 24,
                    font_size: 11,
                    text_color: TEXT,
                    paragraph: status_text()
                )
                Text (
                    id: "interaction_long_status",
                    text: ${ format_args!("long {}", model.long()) },
                    capacity: 12,
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 76,
                    height: 24,
                    font_size: 11,
                    text_color: TEXT,
                    paragraph: status_text()
                )
            }
            Row (
                id: "interaction_gesture_targets",
                height: @id(interaction_gestures).width { if interaction_gestures.width < 400 { 144 } else { 68 } },
                wrap: FlexWrap::Wrap,
                align: AlignItems::Center,
                row_gap: 8,
                column_gap: 8
            ) {
                Button (
                    "1 tap",
                    id: "interaction_single",
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 70,
                    height: 68,
                    normal_color: PANEL_ALT,
                    pressed_color: RAISED,
                    border: (BORDER, 1),
                    border_radius: 8,
                    font_size: 12,
                    text_color: TEXT
                ) on Tap { model.record_single(); }
                Button (
                    "2 taps",
                    id: "interaction_double",
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 70,
                    height: 68,
                    normal_color: PANEL_ALT,
                    pressed_color: RAISED,
                    border: (BORDER, 1),
                    border_radius: 8,
                    font_size: 12,
                    text_color: TEXT
                ) on Tap(2) { model.record_double(); }
                Button (
                    "3 taps",
                    id: "interaction_triple",
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 70,
                    height: 68,
                    normal_color: PANEL_ALT,
                    pressed_color: RAISED,
                    border: (BORDER, 1),
                    border_radius: 8,
                    font_size: 12,
                    text_color: TEXT
                ) on Tap(3) { model.record_triple(); }
                Button (
                    "Hold",
                    id: "interaction_long",
                    width: @id(interaction_gestures).width { gesture_cell_width(interaction_gestures.width) },
                    min_width: 70,
                    height: 68,
                    normal_color: PANEL_ALT,
                    pressed_color: RAISED,
                    border: (BORDER, 1),
                    border_radius: 8,
                    font_size: 12,
                    text_color: TEXT
                ) on LongPress { model.record_long_press(); }
            }
            Text (
                id: "interaction_gesture_caption",
                "Each callback updates model state; observed counters refresh automatically.",
                min_height: 48,
                font_size: 12,
                text_color: MUTED,
                paragraph: bounded_text(3)
            )
        }
    }
}

#[compose]
fn compose_state_card(model: model!(InteractionModel)) -> Entity {
    ui! {
        Column (
            id: "interaction_states",
            grow: 1,
            width: @id(interaction_lab_grid).width { card_width(interaction_lab_grid.width) },
            min_width: 250,
            min_height: 278,
            padding: 14,
            gap: 10,
            clip_children: true,
            bg_color: PANEL_ALT,
            border: (BORDER, 1),
            border_radius: 10
        ) {
            Text (
                "States: hover, press, error and disabled",
                width: Dimension::FULL,
                min_height: 28,
                font_size: 14,
                text_color: TEXT,
                paragraph: bounded_text(2)
            )
            Row (height: 80, wrap: FlexWrap::Wrap, row_gap: 7, column_gap: 7) {
                Button (
                    "Hover",
                    id: "interaction_hover_target",
                    grow: 1,
                    min_width: 70,
                    height: 36,
                    normal_color: ACCENT,
                    pressed_color: ACCENT,
                    border_radius: 8,
                    font_size: 12,
                    text_color: ColorToken::OnPrimary
                )
                Button (
                    "Press",
                    id: "interaction_press_target",
                    grow: 1,
                    min_width: 70,
                    height: 36,
                    normal_color: SLATE,
                    pressed_color: SLATE,
                    border_radius: 8,
                    font_size: 12,
                    text_color: ColorToken::OnSecondary
                )
                if ${ model.errored() } {
                    Button (
                        "Error",
                        id: "interaction_error_target",
                        grow: 1,
                        min_width: 70,
                        height: 36,
                        normal_color: PANEL,
                        pressed_color: ERROR,
                        border: (ERROR, 1),
                        border_radius: 8,
                        font_size: 12,
                        text_color: TEXT
                    ) [
                        UserState::Errored,
                    ] on Tap { model.toggle_error(); }
                } else {
                    Button (
                        "Error",
                        id: "interaction_error_clear_target",
                        grow: 1,
                        min_width: 70,
                        height: 36,
                        normal_color: PANEL,
                        pressed_color: ERROR,
                        border: (ERROR, 1),
                        border_radius: 8,
                        font_size: 12,
                        text_color: TEXT
                    ) on Tap { model.toggle_error(); }
                }
                if ${ model.disabled() } {
                    Button (
                        "Disabled",
                        id: "interaction_disabled_target",
                        grow: 1,
                        min_width: 70,
                        height: 36,
                        normal_color: PANEL,
                        pressed_color: PANEL,
                        border: (MUTED, 1),
                        border_radius: 8,
                        font_size: 12,
                        text_color: TEXT
                    ) [
                        UserState::Disabled,
                    ]
                } else {
                    Button (
                        "Disabled",
                        id: "interaction_enabled_target",
                        grow: 1,
                        min_width: 70,
                        height: 36,
                        normal_color: PANEL,
                        pressed_color: PANEL,
                        border: (MUTED, 1),
                        border_radius: 8,
                        font_size: 12,
                        text_color: TEXT
                    )
                }
            }
            TextInput (
                id: "interaction_focus_target",
                height: 34,
                bg_color: BACKGROUND,
                border: (BORDER, 1),
                border_radius: 8
            ) [
                Placeholder::new("Tap to focus, then type"),
            ]
            Button (
                id: "interaction_toggle_disabled",
                text: ${ if model.disabled() { "Enable target" } else { "Disable target" } },
                height: 34,
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: RAISED,
                border: (BORDER, 1),
                border_radius: 8,
                font_size: 12,
                text_color: TEXT
            ) on Tap { model.toggle_disabled(); }
        }
    }
}

#[compose]
fn compose_motion_card(model: model!(InteractionModel)) -> Entity {
    ui! {
        Column (
            id: "interaction_motion",
            grow: 1,
            width: @id(interaction_lab_grid).width { card_width(interaction_lab_grid.width) },
            min_width: 250,
            min_height: 278,
            padding: 14,
            gap: 9,
            clip_children: true,
            bg_color: PANEL_ALT,
            border: (BORDER, 1),
            border_radius: 10,
            align: AlignItems::Stretch
        ) {
            Text (
                "Motion: drag and dynamic bubbling",
                min_height: 28,
                font_size: 14,
                text_color: TEXT,
                paragraph: bounded_text(2)
            )
            View (
                id: "interaction_drag_stage",
                height: 94,
                bg_color: BACKGROUND,
                border_radius: 10,
                clip_children: true
            ) {
                Button (
                    "Drag",
                    id: "interaction_drag_target",
                    left: ${ Fixed::from_int(24) + model.drag_x() },
                    top: ${ Fixed::from_int(27) + model.drag_y() },
                    frame: (92, 40),
                    normal_color: ACCENT,
                    pressed_color: ACCENT,
                    border_radius: 8,
                    font_size: 12,
                    text_color: ColorToken::OnPrimary
                ) [
                    TouchAction::None,
                ]
                    on DragMove { model.set_drag(event.dx, event.dy); }
                    on DragEnd { model.reset_drag(); }
            }
            Row (height: 58, gap: 8) {
                Row (
                    id: "interaction_bubble_parent",
                    grow: 1,
                    padding: 7,
                    bg_color: ColorToken::SurfaceVariant,
                    border: (BORDER, 1),
                    border_radius: 8
                ) {
                    Button (
                        "Child tap",
                        id: "interaction_bubble_child",
                        grow: 1,
                        height: 40,
                        normal_color: SLATE,
                        pressed_color: SLATE,
                        border_radius: 6,
                        font_size: 12,
                        text_color: ColorToken::OnSecondary
                    ) on Tap {
                        let allow = model.allow_bubble();
                        model.record_child_tap();
                        if allow { BubbleControl::Allow } else { BubbleControl::Prevent }
                    }
                } on Tap { model.record_parent_tap(); }
                Button (
                    id: "interaction_bubble_policy",
                    text: ${ if model.allow_bubble() { "Allow" } else { "Block" } },
                    frame: (88, 58),
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: RAISED,
                    border: (BORDER, 1),
                    border_radius: 8,
                    font_size: 12,
                    text_color: TEXT
                ) on Tap { model.toggle_bubble(); }
            }
            Text (
                text: ${
                    format_args!(
                        "child {} / parent {} / {}", model.child_taps(), model.parent_taps(), if model
                        .allow_bubble() { "allow" } else { "blocked" },
                    )
                },
                capacity: 36,
                id: "interaction_bubble_status",
                frame: (Dimension::FULL, 24),
                font_size: 10,
                text_color: MUTED,
                paragraph: bounded_text(1)
            )
        }
    }
}

#[compose]
fn compose_controls_card(model: model!(InteractionModel)) -> Entity {
    ui! {
        Column (
            id: "interaction_controls",
            grow: 1,
            width: @id(interaction_lab_grid).width { card_width(interaction_lab_grid.width) },
            min_width: 250,
            min_height: 278,
            padding: 14,
            gap: 12,
            clip_children: true,
            bg_color: PANEL,
            border: (BORDER, 1),
            border_radius: 10
        ) {
            Text (
                "Controls and model state",
                width: Dimension::FULL,
                min_height: 28,
                font_size: 14,
                text_color: TEXT,
                paragraph: bounded_text(2)
            )
            Row (height: 54, align: AlignItems::Center, gap: 14) {
                Switch (
                    id: "interaction_switch",
                    frame: (56, 32),
                    on: ${ model.switch_on() },
                    on_color: ACCENT,
                    off_color: RAISED
                ) on Toggled { model.set_switch(event.now); }
                Text (
                    "Switch publishes its new value",
                    grow: 1,
                    font_size: 11,
                    text_color: TEXT,
                    paragraph: bounded_text(2)
                )
            }
            Row (height: 54, align: AlignItems::Center, gap: 14) {
                Checkbox (
                    id: "interaction_checkbox",
                    frame: 28,
                    checked: ${ model.checkbox_on() },
                    checked_color: ACCENT,
                    unchecked_color: RAISED,
                    border_radius: 6
                ) on Toggled { model.set_checkbox(event.now); }
                Text (
                    "Checkbox shares the same state",
                    grow: 1,
                    font_size: 11,
                    text_color: TEXT,
                    paragraph: bounded_text(2)
                )
            }
            Row (
                id: "interaction_control_status",
                height: @id(interaction_lab_grid).width { if interaction_lab_grid.width < 400 { 52 } else { 28 } },
                wrap: FlexWrap::Wrap,
                row_gap: 4,
                column_gap: 8
            ) {
                Text (
                    id: "interaction_switch_status",
                    text: ${
                        format_args!(
                            "switch {} / {} changes", if model.switch_on() { "ON" } else { "OFF" }, model
                            .switch_changes(),
                        )
                    },
                    capacity: 28,
                    grow: 1,
                    min_width: 150,
                    height: 24,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: status_text()
                )
                Text (
                    id: "interaction_checkbox_status",
                    text: ${
                        format_args!(
                            "check {} / {} changes", if model.checkbox_on() { "ON" } else { "OFF" }, model
                            .checkbox_changes(),
                        )
                    },
                    capacity: 27,
                    grow: 1,
                    min_width: 150,
                    height: 24,
                    font_size: 10,
                    text_color: MUTED,
                    paragraph: status_text()
                )
            }
            Text (
                id: "interaction_feedback_status",
                "Cursor and rotary feedback · live input",
                height: 32,
                padding: 10,
                bg_color: RAISED,
                border_radius: 8,
                font_size: 12,
                text_color: TEXT,
                paragraph: ellipsis_label()
            )
        }
    }
}

#[compose]
pub(super) fn build_widgets(model: model!(InteractionModel)) {
    //~focus-start
    ui! {
        Scroll (
            id: "interaction_lab_shell",
            clip_children: true,
            bg_color: BACKGROUND
        ) {
            Column (
                id: "interaction_lab_document",
                frame: (Dimension::FULL, Dimension::Content),
                min_height: Dimension::FULL,
                padding: 18,
                gap: 12
            ) {
                compose_header (model)
                Row (
                    id: "interaction_lab_grid",
                    frame: (Dimension::FULL, Dimension::Content),
                    wrap: FlexWrap::Wrap,
                    align: AlignItems::FlexStart,
                    row_gap: 12,
                    column_gap: 12
                ) {
                    compose_gesture_card (model)
                    compose_state_card (model)
                    compose_motion_card (model)
                    compose_controls_card (model)
                }
            }
        }
            on ScrollStarted { model.start_scroll(); }
            on ScrollChanged { model.update_scroll(event.new.y); }
            on ScrollEnded { model.end_scroll(); }
    };
    //~focus-end
}
