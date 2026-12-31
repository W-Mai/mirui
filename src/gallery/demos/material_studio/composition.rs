//! High-level `ui!` compositions for Material Studio (zero `World` usage).

use alloc::format;
use alloc::string::String;

use crate::core::history::HistoryLimits;
use crate::prelude::*;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, Placeholder, TextDocument, TextEditing};

use super::preview::{MaterialBadge, MaterialStage};
use super::state::{BLEND_OPTIONS, MaterialStudioState, PRESETS, STAGE_MENU_ITEMS, ThemeChoice};

const LABEL_START: ParagraphStyle = ParagraphStyle::label_start();
const LABEL_CENTER: ParagraphStyle = ParagraphStyle::label();

#[crate::event]
fn on_theme_choice(state: model!(MaterialStudioState), choice: ThemeChoice, commands: commands!()) {
    state.set_theme_choice(choice);
    match choice {
        ThemeChoice::System => commands.set_theme(ThemeSource::system()),
        ThemeChoice::Dark => commands.set_theme("dark"),
        ThemeChoice::Light => commands.set_theme("light"),
    }
}

#[crate::event]
fn on_toggle_palette(state: model!(MaterialStudioState)) {
    state.toggle_palette();
}

#[crate::event]
fn on_open_export(state: model!(MaterialStudioState)) {
    state.open_export();
}

#[crate::event]
fn on_reset_material(state: model!(MaterialStudioState)) {
    state.reset();
}

#[crate::event]
fn on_toggle_grid(state: model!(MaterialStudioState)) {
    state.toggle_grid();
}

#[crate::event]
fn on_apply_preset(state: model!(MaterialStudioState), index: usize) {
    state.apply_preset(index);
}

#[crate::event]
fn on_open_stage_menu(state: model!(MaterialStudioState)) {
    state.open_stage_menu_at(Point::new(92, 92));
}

#[crate::event]
fn on_stage_menu_selected(state: model!(MaterialStudioState), ev: event!(ContextMenuSelected)) {
    state.handle_menu_action(ev.id);
}

#[crate::event]
fn on_stage_menu_opened(state: model!(MaterialStudioState), ev: event!(ContextMenuOpened)) {
    state.open_stage_menu_at(ev.point);
}

#[crate::event]
fn on_stage_menu_closed(state: model!(MaterialStudioState)) {
    state.close_stage_menu();
}

#[crate::event]
fn on_blend_changed(state: model!(MaterialStudioState), ev: event!(SelectChanged)) {
    state.set_blend(ev.index as usize);
}

#[crate::event]
fn on_scale_changed(state: model!(MaterialStudioState), ev: event!(NumberInputChanged)) {
    state.set_scale(ev.value);
}

#[crate::event]
fn on_radius_changed(state: model!(MaterialStudioState), ev: event!(NumberInputChanged)) {
    state.set_radius(ev.value);
}

#[crate::event]
fn on_border_changed(state: model!(MaterialStudioState), ev: event!(NumberInputChanged)) {
    state.set_stroke_width(ev.value);
}

#[crate::event]
fn on_alpha_changed(state: model!(MaterialStudioState), ev: event!(NumberInputChanged)) {
    state.set_base_alpha(ev.value);
}

#[crate::event]
fn on_base_color_changed(state: model!(MaterialStudioState), ev: event!(ColorPickerChanged)) {
    state.set_base_color(ev.color);
}

#[crate::event]
fn on_accent_color_changed(state: model!(MaterialStudioState), ev: event!(ColorPickerChanged)) {
    state.set_accent_color(ev.color);
}

#[crate::event]
fn on_surface_toggled(state: model!(MaterialStudioState), ev: event!(DisclosureToggled)) {
    state.set_surface_open(ev.open);
}

#[crate::event]
fn on_color_toggled(state: model!(MaterialStudioState), ev: event!(DisclosureToggled)) {
    state.set_color_open(ev.open);
}

#[crate::event]
fn on_notes_toggled(state: model!(MaterialStudioState), ev: event!(DisclosureToggled)) {
    state.set_notes_open(ev.open);
}

#[crate::event]
fn on_palette_moved(state: model!(MaterialStudioState), ev: event!(FloatingPanelMoved)) {
    state.move_palette(ev.x, ev.y);
}

#[crate::event]
fn on_palette_closed(state: model!(MaterialStudioState)) {
    state.close_palette();
}

#[crate::event]
fn on_export_dismissed(state: model!(MaterialStudioState), ev: event!(DialogDismissed)) {
    state.dismiss_export(ev.reason);
}

#[crate::event]
fn on_cancel_export(state: model!(MaterialStudioState)) {
    state.dismiss_export(DialogDismissReason::CloseButton);
}

#[crate::event]
fn on_confirm_export(state: model!(MaterialStudioState)) {
    state.confirm_export();
}

#[crate::compose]
fn theme_button(
    state: model!(MaterialStudioState),
    choice: ThemeChoice,
    label: &'static str,
    tip: &'static str,
) -> Entity {
    crate::ui! {
        Button (
            label,
            size: ButtonSize::Custom,
            height: 24,
            padding: Padding::hv_px(8, 2),
            border_radius: 5,
            font_size: 11,
            normal_color: ${
                if state.theme_choice() == choice {
                    ColorToken::Primary
                } else {
                    ColorToken::Surface
                }
            },
            text_color: ${
                if state.theme_choice() == choice {
                    ColorToken::OnPrimary
                } else {
                    ColorToken::OnSurface
                }
            }
        ) [
            Tooltip::const_new(tip).with_delay_ms(300),
        ] on Tap(on_theme_choice::callback(state.clone(), choice))
    }
}

#[crate::compose]
fn preset_button(state: model!(MaterialStudioState), index: usize) -> Entity {
    let preset = PRESETS[index];
    let short_name = preset.name.split_whitespace().next().unwrap_or(preset.name);
    crate::ui! {
        Button (
            short_name,
            size: ButtonSize::Custom,
            height: 24,
            padding: Padding::hv_px(7, 2),
            border_radius: 5,
            font_size: 10,
            normal_color: preset.base_color,
            text_color: Color::rgb(255, 255, 255)
        ) on Tap(on_apply_preset::callback(state.clone(), index))
    }
}

//~focus-start
#[crate::compose]
pub(super) fn studio_view(
    state: model!(MaterialStudioState),
    note_doc: model!(TextDocument),
) -> Entity {
    let note_editing = TextEditing::new(note_doc.clone()).with_history(HistoryLimits::default());
    crate::ui! {
        Column (
            frame: Dimension::FULL,
            bg_color: ColorToken::Surface
        ) {
            // Top Studio Toolbar (wraps cleanly on narrow viewports)
            Row (
                width: Dimension::FULL,
                min_height: 38,
                padding: Padding::hv_px(10, 6),
                gap: 8,
                wrap: FlexWrap::Wrap,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Row (align: AlignItems::Center, gap: 8) {
                    MaterialBadge (
                        id: "ms_badge",
                        base_color: ${ state.base_color() },
                        accent_color: ${ state.accent_color() },
                        label: ${ state.preset_name() }
                    ) [
                        Tooltip::const_new("Custom leaf sized via View::with_intrinsic_size"),
                    ]
                    Text (
                        "Material Studio",
                        font_size: 13,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurface
                    )
                }
                Row (align: AlignItems::Center, gap: 6) {
                    theme_button (
                        state.clone(),
                        ThemeChoice::System,
                        "Auto",
                        "Follow system appearance (ThemeSource::system)"
                    )
                    theme_button (
                        state.clone(),
                        ThemeChoice::Dark,
                        "Dark",
                        "Lock Dark theme and window frame"
                    )
                    theme_button (
                        state.clone(),
                        ThemeChoice::Light,
                        "Light",
                        "Lock Light theme and window frame"
                    )
                    Button (
                        id: "ms_palette_btn",
                        "Palette",
                        size: ButtonSize::Custom,
                        height: 24,
                        padding: Padding::hv_px(8, 2),
                        border_radius: 5,
                        font_size: 11,
                        normal_color: ${ if state.palette_open() { ColorToken::Secondary } else { ColorToken::Surface } },
                        text_color: ${ if state.palette_open() { ColorToken::OnSecondary } else { ColorToken::OnSurface } }
                    ) [
                        Tooltip::const_new("Toggle draggable FloatingPanel swatches"),
                    ] on Tap(on_toggle_palette::callback(state.clone()))
                    Button (
                        id: "ms_export_btn",
                        "Export",
                        size: ButtonSize::Custom,
                        height: 24,
                        padding: Padding::hv_px(10, 2),
                        border_radius: 5,
                        font_size: 11,
                        normal_color: ColorToken::Primary,
                        text_color: ColorToken::OnPrimary
                    ) [
                        Tooltip::const_new("Open modal Export Dialog"),
                    ] on Tap(on_open_export::callback(state.clone()))
                }
            }
            Divider (color: ColorToken::Outline)

            // Main Resizable Two-Pane Workspace
            SplitPane (
                id: "ms_split",
                grow: Fixed::ONE,
                width: Dimension::FULL,
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::from_f32(0.54),
                default_ratio: Fixed::from_f32(0.54),
                min_first: 132,
                min_second: 164,
                handle_size: 6
            ) {
                // Left Pane: Interactive Stage with right-click ContextMenu
                ContextMenu (
                    id: "ms_stage_menu",
                    direction: FlexDirection::Column,
                    frame: Dimension::FULL,
                    padding: Padding::all(10),
                    gap: 8,
                    items: STAGE_MENU_ITEMS,
                    open: ${ state.stage_menu_open() },
                    anchor_point: ${ state.stage_menu_anchor() }
                ) {
                    Row (
                        width: Dimension::FULL,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween,
                        gap: 6
                    ) {
                        Text (
                            ${ format!("{} | {}", state.blend_name(), state.base_hex()) },
                            font_size: 11,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        Row (gap: 6, align: AlignItems::Center) {
                            Button (
                                id: "ms_menu_btn",
                                "Menu",
                                size: ButtonSize::Custom,
                                height: 22,
                                padding: Padding::hv_px(8, 2),
                                border_radius: 4,
                                font_size: 11,
                                normal_color: ColorToken::SurfaceVariant,
                                text_color: ColorToken::OnSurface
                            ) [
                                Tooltip::const_new("Open ContextMenu (or right-click stage)"),
                            ] on Tap(on_open_stage_menu::callback(state.clone()))
                            Button (
                                id: "ms_reset_btn",
                                "Reset",
                                size: ButtonSize::Custom,
                                height: 22,
                                padding: Padding::hv_px(8, 2),
                                border_radius: 4,
                                font_size: 11,
                                normal_color: ColorToken::SurfaceVariant,
                                text_color: ColorToken::OnSurface
                            ) [
                                Tooltip::const_new("Restore default Cobalt Glass preset"),
                            ] on Tap(on_reset_material::callback(state.clone()))
                        }
                    }
                    MaterialStage (
                        id: "ms_stage",
                        width: Dimension::FULL,
                        grow: Fixed::ONE,
                        base_color: ${ state.base_color() },
                        accent_color: ${ state.accent_color() },
                        blend_index: ${ state.blend_index() },
                        scale: ${ state.scale() },
                        radius: ${ state.radius() },
                        stroke_width: ${ state.stroke_width() },
                        show_grid: ${ state.show_grid() }
                    )
                    Column (width: Dimension::FULL, gap: 2) {
                        Text (
                            ${
                                let note = note_doc.read_str(|s| String::from(s));
                                if note.is_empty() {
                                    format!("Preset: {}", state.preset_name())
                                } else {
                                    format!("Note: {note}")
                                }
                            },
                            width: Dimension::FULL,
                            font_size: 11,
                            paragraph: LABEL_START,
                            overflow: crate::ui::widgets::TextOverflow::Ellipsis,
                            max_lines: 1,
                            text_color: ColorToken::OnSurface
                        )
                        Text (
                            ${ state.status().into_owned() },
                            width: Dimension::FULL,
                            font_size: 10,
                            paragraph: LABEL_START,
                            overflow: crate::ui::widgets::TextOverflow::Ellipsis,
                            max_lines: 1,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                }
                    on ContextMenuOpened(on_stage_menu_opened::callback(state.clone()))
                    on ContextMenuSelected(on_stage_menu_selected::callback(state.clone()))
                    on ContextMenuClosed(on_stage_menu_closed::callback(state.clone()))

                // Right Pane: Scrollable Inspector with Disclosure Accordions
                Scroll (
                    frame: Dimension::FULL,
                    direction: FlexDirection::Column,
                    padding: Padding::all(8),
                    gap: 8
                ) [
                    Scrollbar::vertical(),
                ] {
                    Disclosure (
                        id: "ms_disc_surface",
                        width: Dimension::FULL,
                        title: "Geometry & Blend",
                        open: ${ state.surface_open() },
                        header_height: 26,
                        indent: 6
                    ) {
                        Column (width: Dimension::FULL, padding: Padding::vertical(6), gap: 6) {
                            Row (
                                width: Dimension::FULL,
                                align: AlignItems::Center,
                                justify: JustifyContent::SpaceBetween,
                                gap: 8
                            ) {
                                Text (
                                    "Blend",
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                Select (
                                    id: "ms_blend_select",
                                    width: 124,
                                    height: 26,
                                    options: BLEND_OPTIONS,
                                    selected: ${ Some(state.blend_index()) }
                                ) on Changed(on_blend_changed::callback(state.clone()))
                            }
                            Row (
                                width: Dimension::FULL,
                                align: AlignItems::Center,
                                justify: JustifyContent::SpaceBetween,
                                gap: 8
                            ) {
                                Text (
                                    "Scale",
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                NumberInput (
                                    id: "ms_scale_input",
                                    width: 124,
                                    height: 26,
                                    min: 0.4,
                                    max: 2.0,
                                    step: 0.05,
                                    precision: 2,
                                    drag_speed: 0.01,
                                    suffix: "x",
                                    value: ${ state.scale().to_f32() }
                                ) on ValueChanged(on_scale_changed::callback(state.clone()))
                            }
                            Row (
                                width: Dimension::FULL,
                                align: AlignItems::Center,
                                justify: JustifyContent::SpaceBetween,
                                gap: 8
                            ) {
                                Text (
                                    "Radius",
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                NumberInput (
                                    id: "ms_radius_input",
                                    width: 124,
                                    height: 26,
                                    min: 0.0,
                                    max: 44.0,
                                    step: 2.0,
                                    precision: 0,
                                    drag_speed: 0.35,
                                    suffix: "px",
                                    value: ${ state.radius().to_f32() }
                                ) on ValueChanged(on_radius_changed::callback(state.clone()))
                            }
                            Row (
                                width: Dimension::FULL,
                                align: AlignItems::Center,
                                justify: JustifyContent::SpaceBetween,
                                gap: 8
                            ) {
                                Text (
                                    "Stroke",
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                NumberInput (
                                    id: "ms_border_input",
                                    width: 124,
                                    height: 26,
                                    min: 0.0,
                                    max: 8.0,
                                    step: 0.5,
                                    precision: 1,
                                    drag_speed: 0.05,
                                    suffix: "px",
                                    value: ${ state.stroke_width().to_f32() }
                                ) on ValueChanged(on_border_changed::callback(state.clone()))
                            }
                        }
                    } on Toggled(on_surface_toggled::callback(state.clone()))
                    Disclosure (
                        id: "ms_disc_color",
                        width: Dimension::FULL,
                        title: "Base Color (Inline)",
                        open: ${ state.color_open() },
                        header_height: 26,
                        indent: 6
                    ) {
                        Column (width: Dimension::FULL, padding: Padding::vertical(6)) {
                            ColorPicker (
                                id: "ms_base_picker",
                                width: Dimension::FULL,
                                height: 168,
                                mode: ColorPickerMode::Inline,
                                show_alpha: true,
                                color: ${ state.base_color() }
                            ) on Changed(on_base_color_changed::callback(state.clone()))
                        }
                    } on Toggled(on_color_toggled::callback(state.clone()))
                    Disclosure (
                        id: "ms_disc_notes",
                        width: Dimension::FULL,
                        title: "Accent & Undo Notes",
                        open: ${ state.notes_open() },
                        header_height: 26,
                        indent: 6
                    ) {
                        Column (width: Dimension::FULL, padding: Padding::vertical(6), gap: 8) {
                            Row (
                                width: Dimension::FULL,
                                align: AlignItems::Center,
                                justify: JustifyContent::SpaceBetween,
                                gap: 8
                            ) {
                                Text (
                                    "Rim Accent",
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                ColorPicker (
                                    id: "ms_accent_picker",
                                    width: 96,
                                    height: 26,
                                    mode: ColorPickerMode::Popover,
                                    show_alpha: false,
                                    placement: Placement::BottomEnd,
                                    color: ${ state.accent_color() }
                                ) on Changed(on_accent_color_changed::callback(state.clone()))
                            }
                            Text (
                                "Label Note (Cmd/Ctrl+Z Undo, Shift+Z Redo)",
                                font_size: 10,
                                paragraph: LABEL_START,
                                text_color: ColorToken::OnSurfaceVariant
                            )
                            TextInput (
                                id: "ms_note_input",
                                width: Dimension::FULL,
                                height: 28,
                                padding: Padding::hv_px(8, 4),
                                border_radius: 5,
                                font_size: 11
                            ) [
                                note_editing,
                                TextInputCaret::new(),
                                Placeholder::new("Type material note..."),
                            ]
                        }
                    } on Toggled(on_notes_toggled::callback(state.clone()))
                }
            }
        }
    }
}

#[crate::compose]
pub(super) fn overlay_layer(
    state: model!(MaterialStudioState),
    note_doc: model!(TextDocument),
) -> Entity {
    crate::ui! {
        Stack (frame: Dimension::FULL) [
            crate::ui::IgnoreHitTest,
        ] {
            // Non-modal draggable FloatingPanel quick swatch palette
            FloatingPanel (
                id: "ms_palette_panel",
                title: "Quick Swatches",
                width: 214,
                height: 184,
                x: ${ state.palette_x() },
                y: ${ state.palette_y() },
                open: ${ state.palette_open() },
                closable: true,
                clamp_to_viewport: true
            ) {
                Column (width: Dimension::FULL, padding: Padding::all(8), gap: 6) {
                    Row (width: Dimension::FULL, gap: 4, wrap: FlexWrap::Wrap) {
                        preset_button (state.clone(), 0)
                        preset_button (state.clone(), 1)
                        preset_button (state.clone(), 2)
                        preset_button (state.clone(), 3)
                        preset_button (state.clone(), 4)
                    }
                    Row (
                        width: Dimension::FULL,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween,
                        gap: 8
                    ) {
                        Text (
                            "Alpha",
                            font_size: 11,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        NumberInput (
                            id: "ms_alpha_input",
                            width: 110,
                            height: 24,
                            min: 0.0,
                            max: 255.0,
                            step: 15.0,
                            precision: 0,
                            drag_speed: 1.0,
                            value: ${ f32::from(state.base_color().a) }
                        ) on ValueChanged(on_alpha_changed::callback(state.clone()))
                    }
                    Button (
                        ${ if state.show_grid() { "Hide Checkerboard" } else { "Show Checkerboard" } },
                        size: ButtonSize::Custom,
                        width: Dimension::FULL,
                        height: 24,
                        border_radius: 5,
                        font_size: 11,
                        normal_color: ColorToken::SurfaceVariant,
                        text_color: ColorToken::OnSurface
                    ) on Tap(on_toggle_grid::callback(state.clone()))
                }
            }
                on Moved(on_palette_moved::callback(state.clone()))
                on Closed(on_palette_closed::callback(state.clone()))

            // Modal Export Dialog with scrim, FocusScope::modal(), and Escape dismissal
            Dialog (
                id: "ms_export_dialog",
                title: ${ state.export_dialog_title() },
                open: ${ state.export_open() },
                card_width: 310,
                scrim: true,
                dismiss_on_escape: true,
                dismiss_on_scrim_click: true,
                show_close_button: true
            ) {
                Column (width: Dimension::FULL, gap: 8) {
                    Text (
                        ${ format!("Preset: {} ({})", state.preset_name(), state.blend_name()) },
                        font_size: 12,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurface
                    )
                    Text (
                        ${ format!("Base: {}  |  Rim: {}", state.base_hex(), state.accent_hex()) },
                        font_size: 11,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Text (
                        ${
                            format!(
                                "Scale: {:.2}x  |  Radius: {:.0}px  |  Stroke: {:.1}px", state.scale().to_f32(),
                                state.radius().to_f32(), state.stroke_width().to_f32()
                            )
                        },
                        font_size: 11,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Text (
                        ${
                            let note = note_doc.read_str(|s| String::from(s));
                            if note.is_empty() { String::from("Note: (none)") } else { format!("Note: {note}") }
                        },
                        font_size: 11,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Divider (color: ColorToken::Outline)
                    Row (
                        width: Dimension::FULL,
                        justify: JustifyContent::FlexEnd,
                        gap: 8
                    ) {
                        Button (
                            id: "ms_export_cancel",
                            "Cancel",
                            size: ButtonSize::Custom,
                            height: 28,
                            padding: Padding::hv_px(12, 4),
                            border_radius: 6,
                            font_size: 11,
                            normal_color: ColorToken::SurfaceVariant,
                            text_color: ColorToken::OnSurface
                        ) on Tap(on_cancel_export::callback(state.clone()))
                        Button (
                            id: "ms_export_confirm",
                            "Confirm Export",
                            size: ButtonSize::Custom,
                            height: 28,
                            padding: Padding::hv_px(14, 4),
                            border_radius: 6,
                            font_size: 11,
                            paragraph: LABEL_CENTER,
                            normal_color: ColorToken::Primary,
                            text_color: ColorToken::OnPrimary
                        ) on Tap(on_confirm_export::callback(state.clone()))
                    }
                }
            } on Dismissed(on_export_dismissed::callback(state.clone()))
        }
    }
}
//~focus-end
