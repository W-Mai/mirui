//! Declarative `ui!` compositions for the Ops Workbench Studio and its overlay layers.

use alloc::borrow::Cow;

use crate::ecs::Entity;
use crate::gallery::brand::MiruiMark;
use crate::input::event::focus::{FocusScope, Focusable, InitialFocus, PointerFocus};
use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::icons::{ICON_CHECK, ICON_CROSS};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::widgets::lazy_list::CreateCell;
use crate::ui::widgets::{ButtonSize, ListItem, Placeholder, TextDocument, TextEditing};

use super::data::{
    HealthFilter, LABEL_CENTER, LABEL_END, LABEL_START, MAX_TOASTS, NoteInputMarker,
    PALETTE_COMMAND_COUNT, PaletteInputMarker, PaletteListMarker, Region, RowContextMenuMarker,
    SERVICE_COLUMNS_GUI, SERVICE_COLUMNS_TUI, ServiceTableMarker, TreeExplorerMarker,
};
use super::events::{
    on_batch_clear, on_batch_mute, on_batch_restart, on_clear_filters, on_close_palette,
    on_ctx_mute, on_ctx_restart, on_emit_toast, on_inspector_ctx_tap, on_log_note, on_open_palette,
    on_palette_activated, on_palette_input_key, on_palette_query_changed, on_palette_row_tap,
    on_palette_submit, on_row_ctx_button_tap, on_set_health_filter, on_set_region_filter,
    on_table_activated, on_table_sort, on_toggle_stream, on_tree_activated, on_tree_collapse,
    on_tree_expand, on_tree_row_tap,
};
use super::state::WorkbenchDemoState;

#[crate::compose]
fn tree_row_cell(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let row_h = if cell_native { 1 } else { 26 };
    let pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::horizontal(6)
    };
    let gap = if cell_native { 0 } else { 4 };
    crate::ui! {
        Row (
            height: row_h,
            padding: pad,
            gap: gap,
            align: AlignItems::Center,
            bg_color: ${
                if state.active_tree_row() == item.index() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
                }
            }
        ) {
            TreeGuides (
                indent: if cell_native { 0 } else { 14 },
                depth: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.depth
                    }
                },
                has_children: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.has_children
                    }
                },
                expanded: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.expanded
                    }
                },
                is_last: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.is_last
                    }
                },
                guides_mask: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).0.guides_mask
                    }
                },
                color: ${
                    if state.active_tree_row() == item.index() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurfaceVariant
                    }
                }
            )
            if !cell_native {
                View (
                    frame: 6,
                    border_radius: 3,
                    visible: ${
                        let _ = state.tree_rev();
                        let _ = state.service_rev();
                        state.tree_row_health_color(item.index()).is_some()
                    },
                    bg_color: ${
                        let _ = state.tree_rev();
                        let _ = state.service_rev();
                        state.tree_row_health_color(item.index()).unwrap_or(ColorToken::OnSurfaceVariant)
                    }
                )
            }
            Text (
                ${
                    let _ = state.tree_rev();
                    state.tree_row_data(item.index()).1
                },
                grow: Fixed::ONE,
                font_size: 11,
                paragraph: LABEL_START,
                text_color: ${
                    if state.active_tree_row() == item.index() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            )
        } on Tap(on_tree_row_tap::callback(item.clone(), state.clone()))
    }
}

#[crate::event]
fn make_tree_row(
    state: model!(WorkbenchDemoState),
    cell_native: bool,
    event: event!(CreateCell),
) -> Entity {
    crate::ui! {
        tree_row_cell (event.item.clone(), state.clone(), cell_native)
    }
}

#[crate::compose]
fn service_table_row(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let act_h = if cell_native { 1 } else { 22 };
    let act_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(6, 0)
    };
    let act_rad = if cell_native { 0 } else { 5 };
    crate::ui! {
        Row (
            align: AlignItems::Center,
            bg_color: ${
                if cell_native {
                    if item.is_selected() || item.is_active() {
                        ColorToken::SurfaceVariant
                    } else {
                        ColorToken::Surface
                    }
                } else if item.is_selected() || item.is_active() {
                    ColorToken::Surface
                } else {
                    ColorToken::SurfaceVariant
                }
            }
        ) {
            Row (
                gap: if cell_native { 1 } else { 8 },
                align: AlignItems::Center
            ) {
                if cell_native {
                    Text (
                        ${ if item.is_selected() { Cow::Borrowed("*") } else { Cow::Borrowed(" ") } },
                        font_size: 10,
                        paragraph: LABEL_CENTER,
                        text_color: ${ if item.is_selected() { ColorToken::Primary } else { ColorToken::OnSurfaceVariant } }
                    )
                } else {
                    Row (
                        frame: 13,
                        border_radius: 3,
                        border_width: 1,
                        border_color: ${ if item.is_selected() { ColorToken::Primary } else { ColorToken::Outline } },
                        bg_color: ${ if item.is_selected() { ColorToken::Primary } else { ColorToken::SurfaceVariant } },
                        style: StylePreset::CENTER
                    ) {
                        Icon (
                            path: ICON_CHECK,
                            color: ThemedColor::Token(ColorToken::OnPrimary),
                            frame: 8,
                            visible: ${ item.is_selected() }
                        ) [
                            IgnoreHitTest,
                        ]
                    }
                }
                Text (
                    ${
                        let _ = state.service_rev();
                        let name = state.service_row_data(item.index()).map_or("", |(spec, _)| spec.name);
                        Cow::Borrowed(name)
                    },
                    grow: Fixed::ONE,
                    font_size: 11,
                    paragraph: LABEL_START,
                    text_color: ${
                        if item.is_selected() || item.is_active() {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurface
                        }
                    }
                )
            }
            Text (
                ${
                    let _ = state.service_rev();
                    let reg = state
                        .service_row_data(item.index())
                        .map_or("", |(spec, _)| spec.region.label());
                    Cow::Borrowed(reg)
                },
                font: FontToken::Mono,
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurfaceVariant
            )
            if cell_native {
                Text (
                    ${
                        let _ = state.service_rev();
                        let st = state
                            .service_row_data(item.index())
                            .map_or("", |(_, live)| live.health.label());
                        Cow::Borrowed(st)
                    },
                    font_size: 10,
                    paragraph: LABEL_START,
                    text_color: ${
                        let _ = state.service_rev();
                        state
                            .service_row_data(item.index())
                            .map_or(ColorToken::OnSurfaceVariant, |(_, live)| live.health.color())
                    }
                )
            } else {
                Row (gap: 5, align: AlignItems::Center) {
                    View (
                        frame: 6,
                        border_radius: 3,
                        bg_color: ${
                            let _ = state.service_rev();
                            state
                                .service_row_data(item.index())
                                .map_or(ColorToken::OnSurfaceVariant, |(_, live)| live.health.color())
                        }
                    )
                    Text (
                        ${
                            let _ = state.service_rev();
                            let st = state
                                .service_row_data(item.index())
                                .map_or("", |(_, live)| live.health.label());
                            Cow::Borrowed(st)
                        },
                        font: FontToken::Mono,
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ${
                            let _ = state.service_rev();
                            state
                                .service_row_data(item.index())
                                .map_or(ColorToken::OnSurfaceVariant, |(_, live)| live.health.color())
                        }
                    )
                }
            }
            Text (
                text: ${
                    let _ = state.service_rev();
                    format_args!("{}%", state.service_cpu(item.index()))
                },
                capacity: 8,
                font: FontToken::Mono,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ${
                    let _ = state.service_rev();
                    state.service_cpu_color(item.index())
                }
            )
            Text (
                text: ${
                    let _ = state.service_rev();
                    format_args!("{}ms", state.service_p99(item.index()))
                },
                capacity: 10,
                font: FontToken::Mono,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurfaceVariant
            )
            Row (align: AlignItems::Center, justify: JustifyContent::Center) {
                Button (
                    size: ButtonSize::Custom,
                    width: if cell_native { Dimension::Auto } else { Dimension::px(24) },
                    height: act_h,
                    padding: act_pad,
                    border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                    border_radius: act_rad,
                    normal_color: if cell_native { ColorToken::SurfaceVariant } else { ColorToken::Surface },
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    PointerFocus::Preserve,
                ] {
                    if cell_native {
                        Text (
                            "...",
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } else {
                        Row (gap: 2, align: AlignItems::Center) [
                            IgnoreHitTest,
                        ] {
                            View (
                                frame: 2,
                                border_radius: 1,
                                bg_color: ColorToken::OnSurfaceVariant
                            )
                            View (
                                frame: 2,
                                border_radius: 1,
                                bg_color: ColorToken::OnSurfaceVariant
                            )
                            View (
                                frame: 2,
                                border_radius: 1,
                                bg_color: ColorToken::OnSurfaceVariant
                            )
                        }
                    }
                } on Tap(on_row_ctx_button_tap::callback(item.clone(), state.clone()))
            }
        }
    }
}

#[crate::event]
fn make_service_row(
    state: model!(WorkbenchDemoState),
    cell_native: bool,
    event: event!(CreateRow),
) -> Entity {
    crate::ui! {
        service_table_row (event.item.clone(), state.clone(), cell_native)
    }
}

#[crate::compose]
fn palette_row_cell(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let row_h = if cell_native { 1 } else { 28 };
    let pad = if cell_native {
        Padding::horizontal(1)
    } else {
        Padding::horizontal(10)
    };
    crate::ui! {
        Row (
            height: row_h,
            padding: pad,
            gap: if cell_native { 1 } else { 8 },
            align: AlignItems::Center,
            border_radius: if cell_native { 0 } else { 6 },
            bg_color: ${
                if state.palette_active() == item.index() || item.is_active() {
                    ColorToken::Surface
                } else {
                    ColorToken::SurfaceVariant
                }
            }
        ) {
            Text (
                ${
                    let _ = state.palette_rev();
                    state.palette_row_info(item.index()).0
                },
                grow: Fixed::ONE,
                font_size: 11,
                paragraph: LABEL_START,
                text_color: ${
                    if state.palette_active() == item.index() || item.is_active() {
                        ColorToken::Primary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            )
            Text (
                ${
                    let _ = state.palette_rev();
                    state.palette_row_info(item.index()).1
                },
                font: FontToken::Mono,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurfaceVariant
            )
        } on Tap(on_palette_row_tap::callback(item.clone(), state.clone()))
    }
}

#[crate::event]
fn make_palette_row(
    state: model!(WorkbenchDemoState),
    cell_native: bool,
    event: event!(CreateCell),
) -> Entity {
    crate::ui! {
        palette_row_cell (event.item.clone(), state.clone(), cell_native)
    }
}

#[crate::compose]
fn metric_badge(label_idx: u8, state: model!(WorkbenchDemoState), cell_native: bool) -> Entity {
    if cell_native {
        crate::ui! {
            Row (
                grow: Fixed::ONE,
                min_width: 7.em(),
                padding: Padding::hv(1.em(), 0.em()),
                gap: 0.35_f32.em(),
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1)
            ) {
                Text (
                    ${
                        let _ = state.inspector_rev();
                        state.metric_label(label_idx)
                    },
                    font_size: 10,
                    paragraph: LABEL_START,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Text (
                    text: ${
                        let _ = state.inspector_rev();
                        format_args!("{}", state.metric_display(label_idx))
                    },
                    capacity: 10,
                    font_size: 10,
                    paragraph: LABEL_END,
                    text_color: ColorToken::OnSurface
                )
            }
        }
    } else {
        crate::ui! {
            Column (
                grow: Fixed::ONE,
                min_width: 4.8_f32.em(),
                padding: Padding::hv(0.75_f32.em(), 0.45_f32.em()),
                gap: 0.18_f32.em(),
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 8
            ) {
                Text (
                    ${
                        let _ = state.inspector_rev();
                        state.metric_label(label_idx)
                    },
                    font_size: 10,
                    paragraph: LABEL_START,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Text (
                    text: ${
                        let _ = state.inspector_rev();
                        format_args!("{}", state.metric_display(label_idx))
                    },
                    capacity: 10,
                    font: FontToken::Heading,
                    font_size: 15,
                    paragraph: LABEL_START,
                    text_color: ${
                        let _ = state.inspector_rev();
                        state.metric_value_color(label_idx)
                    }
                )
            }
        }
    }
}

#[crate::compose]
fn filter_chip_region(
    label: &'static str,
    region: Option<Region>,
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let h = if cell_native { 1 } else { 24 };
    let bw = if cell_native { 0 } else { 1 };
    let pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let rad = if cell_native { 0 } else { 6 };
    crate::ui! {
        Button (
            size: ButtonSize::Custom,
            grow: Fixed::ONE,
            height: h,
            padding: pad,
            border: (ColorToken::Outline, bw),
            border_radius: rad,
            normal_color: ${
                if state.region_filter() == region {
                    ColorToken::Primary
                } else {
                    ColorToken::Surface
                }
            },
            pressed_color: ColorToken::Primary,
            style: StylePreset::CENTER
        ) [
            Focusable,
            PointerFocus::Preserve,
        ] {
            Text (
                label,
                font_size: 10,
                paragraph: LABEL_CENTER,
                text_color: ${
                    if state.region_filter() == region {
                        ColorToken::OnPrimary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_set_region_filter::callback(region, state.clone()))
    }
}

#[crate::compose]
fn filter_chip_health(
    filter: HealthFilter,
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let h = if cell_native { 1 } else { 24 };
    let bw = if cell_native { 0 } else { 1 };
    let pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let rad = if cell_native { 0 } else { 6 };
    crate::ui! {
        Button (
            size: ButtonSize::Custom,
            grow: Fixed::ONE,
            height: h,
            padding: pad,
            border: (ColorToken::Outline, bw),
            border_radius: rad,
            normal_color: ${
                if state.health_filter() == filter {
                    ColorToken::Primary
                } else {
                    ColorToken::Surface
                }
            },
            pressed_color: ColorToken::Primary,
            style: StylePreset::CENTER
        ) [
            Focusable,
            PointerFocus::Preserve,
        ] {
            Text (
                filter.label(),
                font_size: 10,
                paragraph: LABEL_CENTER,
                text_color: ${
                    if state.health_filter() == filter {
                        ColorToken::OnPrimary
                    } else {
                        ColorToken::OnSurface
                    }
                }
            ) [
                IgnoreHitTest,
            ]
        } on Tap(on_set_health_filter::callback(filter, state.clone()))
    }
}

//~focus-start
#[crate::compose]
pub(super) fn workbench_view(
    state: model!(WorkbenchDemoState),
    note_doc: model!(TextDocument),
    cell_native: bool,
) {
    let note_editing = TextEditing::new(note_doc.clone());
    let pane_hdr_h = if cell_native { 1 } else { 32 };
    let footer_h = if cell_native { 1 } else { 30 };
    let btn_h = if cell_native { 1 } else { 26 };
    let btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(9, 0)
    };
    let small_btn_h = if cell_native { 1 } else { 22 };
    let small_btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let btn_radius = if cell_native { 0 } else { 6 };
    let hdr_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(12, 0)
    };

    crate::ui! {
        Column (
            id: "wb_shell",
            grow: Fixed::ONE,
            bg_color: ColorToken::Surface
        ) {
            // Top Studio Header Bar (responsive wrap on narrow mobile, single 40px strip on desktop)
            Row (
                min_height: if cell_native { 1 } else { 40 },
                padding: if cell_native { Padding::hv_px(1, 0) } else { Padding::hv_px(12, 6) },
                wrap: if cell_native { FlexWrap::NoWrap } else { FlexWrap::Wrap },
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center,
                row_gap: if cell_native { 0 } else { 6 },
                column_gap: if cell_native { 1 } else { 10 },
                bg_color: ColorToken::SurfaceVariant
            ) {
                Row (
                    gap: if cell_native { 1 } else { 8 },
                    align: AlignItems::Center
                ) {
                    if !cell_native {
                        View (frame: 18) [
                            MiruiMark,
                        ]
                    }
                    Text (
                        "Workbench",
                        font: FontToken::Heading,
                        font_size: 13,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurface
                    )
                    if !cell_native {
                        Text (
                            "prod-mesh",
                            font: FontToken::Mono,
                            font_size: 10,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                }
                Row (
                    gap: if cell_native { 1 } else { 6 },
                    align: AlignItems::Center
                ) {
                    Button (
                        id: "wb_stream_btn",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        gap: if cell_native { 1 } else { 6 },
                        border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                        border_radius: btn_radius,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        if cell_native {
                            Spinner (
                                id: "wb_spinner",
                                active: ${ state.streaming() },
                                color: ${ if state.streaming() { ColorToken::Success } else { ColorToken::OnSurfaceVariant } }
                            ) [
                                IgnoreHitTest,
                            ]
                        } else {
                            Spinner (
                                id: "wb_spinner",
                                frame: 11,
                                active: ${ state.streaming() },
                                color: ${ if state.streaming() { ColorToken::Success } else { ColorToken::OnSurfaceVariant } }
                            ) [
                                IgnoreHitTest,
                            ]
                        }
                        Text (
                            ${ if state.streaming() { Cow::Borrowed("Syncing") } else { Cow::Borrowed("Paused") } },
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_toggle_stream::callback(state.clone()))
                    Divider (
                        orientation: DividerOrientation::Vertical,
                        height: if cell_native { 1 } else { 16 },
                        color: ColorToken::Outline
                    )
                    Button (
                        id: "wb_filter_btn",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                        border_radius: btn_radius,
                        normal_color: ${
                            if state.has_active_filter() || state.filter_open() {
                                ColorToken::Primary
                            } else {
                                ColorToken::Surface
                            }
                        },
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Filter",
                            font_size: 10,
                            text_color: ${
                                if state.has_active_filter() || state.filter_open() {
                                    ColorToken::OnPrimary
                                } else {
                                    ColorToken::OnSurface
                                }
                            },
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap { state.toggle_filter_popover(); }
                    Button (
                        id: "wb_toast_btn",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                        border_radius: btn_radius,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Toast",
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_emit_toast::callback(state.clone()))
                    Divider (
                        orientation: DividerOrientation::Vertical,
                        height: if cell_native { 1 } else { 16 },
                        color: ColorToken::Outline
                    )
                    Button (
                        id: "wb_palette_btn",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border: (ColorToken::Primary, if cell_native { 0 } else { 1 }),
                        border_radius: btn_radius,
                        normal_color: ColorToken::Primary,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                        PointerFocus::Preserve,
                    ] {
                        Text (
                            "Palette",
                            font_size: 10,
                            text_color: ColorToken::OnPrimary,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_open_palette::callback(state.clone()))
                }
            }
            Divider (color: ColorToken::Outline)

            // Main Edge-to-Edge Studio SplitPane Workspace
            SplitPane (
                id: "wb_outer_split",
                grow: Fixed::ONE,
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::from_f32(0.30),
                default_ratio: Fixed::from_f32(0.30),
                min_first: if cell_native { 16 } else { 96 },
                min_second: if cell_native { 26 } else { 196 }
            ) [
                Focusable,
            ] {
                // Left Sidebar: Recessed Fleet Topology TreeView
                Column (
                    grow: Fixed::ONE,
                    bg_color: ColorToken::Surface,
                    clip_children: true
                ) {
                    Row (
                        height: pane_hdr_h,
                        padding: if cell_native { Padding::hv_px(1, 0) } else { Padding::hv_px(12, 0) },
                        gap: 6,
                        align: AlignItems::Center,
                        justify: JustifyContent::SpaceBetween,
                        bg_color: ColorToken::Surface
                    ) {
                        Text (
                            "Explorer",
                            grow: Fixed::ONE,
                            font: FontToken::Heading,
                            font_size: 11,
                            paragraph: LABEL_START,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        Text (
                            text: ${ format_args!("{}%", state.outer_ratio_pct()) },
                            capacity: 8,
                            id: "wb_outer_ratio_readout",
                            font: FontToken::Mono,
                            font_size: 10,
                            paragraph: LABEL_END,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                    Divider (color: ColorToken::Outline)
                    LazyList (
                        id: "wb_tree",
                        grow: Fixed::ONE,
                        items: ${ state.tree_count() },
                        item_extent: if cell_native { 1 } else { 26 }
                    ) [
                        Focusable,
                        TreeExplorerMarker,
                        ListSelection::single().with_active(Some(ListKey::Index(0))),
                        TreeNavigation,
                        Scrollbar::vertical(),
                    ]
                        on CreateCell(make_tree_row::callback(state.clone(), cell_native))
                        on ListActiveChanged {
                            if let Some(idx) = event.index {
                                state.select_tree_visible_row(idx);
                            }
                        }
                        on TreeExpandRequested(on_tree_expand::callback(state.clone()))
                        on TreeCollapseRequested(on_tree_collapse::callback(state.clone()))
                        on ListActivated(on_tree_activated::callback(state.clone()))
                }

                // Right Workspace: Inner Vertical SplitPane (Services Table + Inspector Drawer)
                SplitPane (
                    id: "wb_inner_split",
                    grow: Fixed::ONE,
                    orientation: SplitDirection::Vertical,
                    ratio: Fixed::from_f32(0.62),
                    default_ratio: Fixed::from_f32(0.62),
                    min_first: if cell_native { 5 } else { 100 },
                    min_second: if cell_native { 5 } else { 118 }
                ) [
                    Focusable,
                ] {
                    // Top: Primary Virtualized Multi-Select Telemetry Table
                    Column (
                        grow: Fixed::ONE,
                        bg_color: if cell_native { ColorToken::Surface } else { ColorToken::SurfaceVariant },
                        clip_children: true
                    ) {
                        if ${ state.selected_count() > 0 } {
                            Row (
                                id: "wb_batch_strip",
                                height: pane_hdr_h,
                                padding: hdr_pad,
                                gap: if cell_native { 1 } else { 6 },
                                align: AlignItems::Center,
                                bg_color: ColorToken::SurfaceVariant
                            ) {
                                Text (
                                    text: ${ format_args!("{} selected", state.selected_count()) },
                                    capacity: 18,
                                    font: FontToken::Heading,
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::Primary
                                )
                                Spacer ()
                                Button (
                                    id: "wb_batch_restart",
                                    size: ButtonSize::Custom,
                                    height: small_btn_h,
                                    padding: small_btn_pad,
                                    border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::Surface,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                    PointerFocus::Preserve,
                                ] {
                                    Text (
                                        "Restart",
                                        font_size: 10,
                                        text_color: ColorToken::Success,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_batch_restart::callback(state.clone()))
                                Button (
                                    id: "wb_batch_mute",
                                    size: ButtonSize::Custom,
                                    height: small_btn_h,
                                    padding: small_btn_pad,
                                    border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::Surface,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                    PointerFocus::Preserve,
                                ] {
                                    Text (
                                        "Mute",
                                        font_size: 10,
                                        text_color: ColorToken::Tertiary,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_batch_mute::callback(state.clone()))
                                Button (
                                    id: "wb_batch_clear",
                                    size: ButtonSize::Custom,
                                    height: small_btn_h,
                                    padding: small_btn_pad,
                                    border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::Surface,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                    PointerFocus::Preserve,
                                ] {
                                    Text (
                                        "Clear",
                                        font_size: 10,
                                        text_color: ColorToken::OnSurfaceVariant,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_batch_clear::callback(state.clone()))
                            }
                        } else {
                            Row (
                                height: pane_hdr_h,
                                padding: hdr_pad,
                                gap: 8,
                                align: AlignItems::Center,
                                bg_color: ColorToken::SurfaceVariant
                            ) {
                                Text (
                                    text: ${
                                        let _ = state.service_rev();
                                        format_args!("{}", state.table_title_display())
                                    },
                                    capacity: 40,
                                    grow: Fixed::ONE,
                                    font: FontToken::Heading,
                                    font_size: 12,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurface
                                )
                                if !cell_native {
                                    Row (gap: 8, align: AlignItems::Center) {
                                        Row (gap: 4, align: AlignItems::Center) {
                                            View (
                                                frame: 6,
                                                border_radius: 3,
                                                bg_color: ColorToken::Success
                                            )
                                            Text (
                                                text: ${
                                                    let _ = state.service_rev();
                                                    format_args!("{}", state.fleet_counts().healthy)
                                                },
                                                capacity: 6,
                                                font: FontToken::Mono,
                                                font_size: 10,
                                                paragraph: LABEL_START,
                                                text_color: ColorToken::OnSurfaceVariant
                                            )
                                        }
                                        Row (gap: 4, align: AlignItems::Center) {
                                            View (
                                                frame: 6,
                                                border_radius: 3,
                                                bg_color: ColorToken::Tertiary
                                            )
                                            Text (
                                                text: ${
                                                    let _ = state.service_rev();
                                                    format_args!("{}", state.fleet_counts().alerts)
                                                },
                                                capacity: 6,
                                                font: FontToken::Mono,
                                                font_size: 10,
                                                paragraph: LABEL_START,
                                                text_color: ColorToken::OnSurfaceVariant
                                            )
                                        }
                                    }
                                }
                                Text (
                                    text: ${ format_args!("{}/{}", state.inner_ratio_pct(), 100 - state.inner_ratio_pct()) },
                                    capacity: 8,
                                    id: "wb_inner_ratio_readout",
                                    font: FontToken::Mono,
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                            }
                        }
                        Divider (color: ColorToken::Outline)
                        Table (
                            id: "wb_table",
                            grow: Fixed::ONE,
                            font_size: 11,
                            column_gap: if cell_native { 1 } else { 10 },
                            header_bg: if cell_native { ColorToken::SurfaceVariant } else { ColorToken::Surface },
                            header_text_color: ColorToken::OnSurfaceVariant,
                            header_border_color: ColorToken::Outline,
                            columns: Cow::Borrowed(if cell_native { SERVICE_COLUMNS_TUI } else { SERVICE_COLUMNS_GUI }),
                            items: ${ state.service_count() },
                            row_height: if cell_native { Fixed::ZERO } else { Fixed::from_int(30) },
                            header_height: if cell_native { Fixed::ZERO } else { Fixed::from_int(28) },
                            sort: ${
                                Some(TableSort {
                                    column: state.sort_col(),
                                    descending: state.sort_desc(),
                                })
                            }
                        ) [
                            Focusable,
                            ServiceTableMarker,
                            ListSelection::multi().with_active(Some(ListKey::Index(0))),
                            Scrollbar::both(),
                        ]
                            on CreateRow(make_service_row::callback(state.clone(), cell_native))
                            on SortChanged(on_table_sort::callback(state.clone()))
                            on ListActiveChanged { state.inspect_table_visible_row(event.index); }
                            on ListSelectionChanged { state.set_selected_count(event.count); }
                            on ListActivated(on_table_activated::callback(state.clone()))
                    }

                    // Bottom: Recessed Detail Inspector & Dimension::Em KPI Cards
                    Column (
                        id: "wb_inspector",
                        grow: Fixed::ONE,
                        bg_color: ColorToken::Surface,
                        clip_children: true
                    ) {
                        if cell_native {
                            Divider (
                                label: "Inspector",
                                color: ColorToken::Outline,
                                font_size: 10
                            )
                        } else {
                            Row (
                                min_height: 32,
                                padding: Padding::hv_px(12, 4),
                                wrap: FlexWrap::Wrap,
                                justify: JustifyContent::SpaceBetween,
                                align: AlignItems::Center,
                                row_gap: 4,
                                column_gap: 8,
                                bg_color: ColorToken::Surface
                            ) {
                                Row (gap: 7, align: AlignItems::Center) {
                                    Row (
                                        padding: Padding::hv_px(6, 2),
                                        border_radius: 4,
                                        border: (ColorToken::Outline, 1),
                                        bg_color: ColorToken::SurfaceVariant
                                    ) {
                                        Text (
                                            "Inspector",
                                            font_size: 10,
                                            paragraph: LABEL_CENTER,
                                            text_color: ColorToken::OnSurfaceVariant
                                        )
                                    }
                                    Text (
                                        ${
                                            let _ = state.inspector_rev();
                                            state.inspector_title()
                                        },
                                        font: FontToken::Heading,
                                        font_size: 12,
                                        paragraph: LABEL_START,
                                        text_color: ColorToken::OnSurface
                                    )
                                }
                                Row (gap: 6, align: AlignItems::Center) {
                                    Text (
                                        text: ${
                                            let _ = state.inspector_rev();
                                            format_args!("{}", state.inspector_subtitle_display())
                                        },
                                        capacity: 24,
                                        font: FontToken::Mono,
                                        font_size: 10,
                                        paragraph: LABEL_END,
                                        text_color: ColorToken::OnSurfaceVariant
                                    )
                                    Row (
                                        padding: Padding::hv_px(7, 2),
                                        gap: 5,
                                        border_radius: 10,
                                        border: (ColorToken::Outline, 1),
                                        align: AlignItems::Center,
                                        bg_color: ColorToken::SurfaceVariant
                                    ) {
                                        View (
                                            frame: 6,
                                            border_radius: 3,
                                            bg_color: ${
                                                let _ = state.inspector_rev();
                                                state.inspector_badge().1
                                            }
                                        )
                                        Text (
                                            ${
                                                let _ = state.inspector_rev();
                                                state.inspector_badge().0
                                            },
                                            font: FontToken::Mono,
                                            font_size: 10,
                                            paragraph: LABEL_CENTER,
                                            text_color: ${
                                                let _ = state.inspector_rev();
                                                state.inspector_badge().1
                                            }
                                        )
                                    }
                                    Button (
                                        id: "wb_inspector_actions",
                                        size: ButtonSize::Custom,
                                        height: small_btn_h,
                                        padding: small_btn_pad,
                                        border: (ColorToken::Outline, 1),
                                        border_radius: btn_radius,
                                        normal_color: ColorToken::SurfaceVariant,
                                        pressed_color: ColorToken::Primary,
                                        style: StylePreset::CENTER
                                    ) [
                                        Focusable,
                                        PointerFocus::Preserve,
                                    ] {
                                        Text (
                                            "Actions",
                                            font_size: 10,
                                            text_color: ColorToken::OnSurface,
                                            paragraph: LABEL_CENTER
                                        ) [
                                            IgnoreHitTest,
                                        ]
                                    } on Tap(on_inspector_ctx_tap::callback(state.clone()))
                                }
                            }
                            Divider (color: ColorToken::Outline)
                        }
                        Column (
                            grow: Fixed::ONE,
                            padding: if cell_native {
                                Padding::hv(1.em(), 0.em())
                            } else {
                                Padding::hv(0.75_f32.em(), 0.5_f32.em())
                            },
                            gap: if cell_native { 0.em() } else { 0.5_f32.em() }
                        ) {
                            if cell_native {
                                Row (
                                    gap: 0.4_f32.em(),
                                    align: AlignItems::Center
                                ) {
                                    Text (
                                        ${
                                            let _ = state.inspector_rev();
                                            state.inspector_title()
                                        },
                                        grow: Fixed::ONE,
                                        font: FontToken::Heading,
                                        font_size: 11,
                                        paragraph: LABEL_START,
                                        text_color: ColorToken::OnSurface
                                    )
                                    Text (
                                        text: ${
                                            let _ = state.inspector_rev();
                                            format_args!("{}", state.inspector_subtitle_display())
                                        },
                                        capacity: 24,
                                        font_size: 10,
                                        paragraph: LABEL_END,
                                        text_color: ColorToken::OnSurfaceVariant
                                    )
                                    Text (
                                        ${
                                            let _ = state.inspector_rev();
                                            state.inspector_badge().0
                                        },
                                        font_size: 10,
                                        paragraph: LABEL_CENTER,
                                        text_color: ${
                                            let _ = state.inspector_rev();
                                            state.inspector_badge().1
                                        }
                                    )
                                    Button (
                                        id: "wb_inspector_actions",
                                        size: ButtonSize::Custom,
                                        height: 1,
                                        padding: Padding::hv_px(1, 0),
                                        border: (ColorToken::Outline, 0),
                                        normal_color: ColorToken::SurfaceVariant,
                                        pressed_color: ColorToken::Primary,
                                        style: StylePreset::CENTER
                                    ) [
                                        Focusable,
                                        PointerFocus::Preserve,
                                    ] {
                                        Text (
                                            "Actions",
                                            font_size: 10,
                                            text_color: ColorToken::OnSurface,
                                            paragraph: LABEL_CENTER
                                        ) [
                                            IgnoreHitTest,
                                        ]
                                    } on Tap(on_inspector_ctx_tap::callback(state.clone()))
                                }
                            }
                            Row (
                                gap: if cell_native { 1.em() } else { 0.6_f32.em() },
                                align: AlignItems::Stretch
                            ) {
                                metric_badge (0, state.clone(), cell_native)
                                metric_badge (1, state.clone(), cell_native)
                                metric_badge (2, state.clone(), cell_native)
                            }
                            Row (
                                gap: if cell_native { 1 } else { 8 },
                                align: AlignItems::Center
                            ) {
                                TextInput (
                                    id: "wb_note_input",
                                    grow: Fixed::ONE,
                                    lines: 1,
                                    max_rows: 3,
                                    font_size: 11,
                                    padding: if cell_native { Padding::ZERO } else { Padding::hv_px(10, 5) },
                                    bg_color: ColorToken::SurfaceVariant,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius
                                ) [
                                    NoteInputMarker,
                                    note_editing,
                                    TextInputCaret::new(),
                                    Placeholder::new("Add incident note or runbook entry..."),
                                ]
                                Button (
                                    id: "wb_note_log_btn",
                                    size: ButtonSize::Custom,
                                    height: if cell_native { 1 } else { 26 },
                                    padding: if cell_native { Padding::hv_px(1, 0) } else { Padding::hv_px(12, 0) },
                                    border: (ColorToken::Primary, if cell_native { 0 } else { 1 }),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::Primary,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                    PointerFocus::Preserve,
                                ] {
                                    Text (
                                        "Log",
                                        font_size: 10,
                                        text_color: ColorToken::OnPrimary,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_log_note::callback(state.clone(), note_doc))
                            }
                            if !cell_native {
                                if ${ state.note_count() > 0 } {
                                    Row (
                                        gap: 6,
                                        align: AlignItems::Center
                                    ) {
                                        Text (
                                            "Latest note:",
                                            font: FontToken::Mono,
                                            font_size: 10,
                                            paragraph: LABEL_START,
                                            text_color: ColorToken::OnSurfaceVariant
                                        )
                                        Text (
                                            ${
                                                let _ = state.note_count();
                                                state.last_note_preview()
                                            },
                                            grow: Fixed::ONE,
                                            font_size: 10,
                                            paragraph: LABEL_START,
                                            text_color: ColorToken::Primary
                                        )
                                    }
                                }
                            }
                        }
                    }
                } on SplitPane::RatioChanged { state.set_inner_ratio(event.new); }
            } on SplitPane::RatioChanged { state.set_outer_ratio(event.new); }

            // Bottom Keymap HelpBar Footer
            Divider (color: ColorToken::Outline)
            Row (
                height: footer_h,
                padding: hdr_pad,
                gap: if cell_native { 1 } else { 10 },
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                HelpBar (
                    id: "wb_help_bar",
                    grow: Fixed::ONE,
                    font_size: 10,
                    max_items: 6
                )
                Text (
                    text: ${ format_args!("{} notes", state.note_count()) },
                    capacity: 14,
                    font: FontToken::Mono,
                    font_size: 10,
                    paragraph: LABEL_END,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
        }
    };
}
//~focus-end

#[crate::compose]
fn toast_card(slot: usize, state: model!(WorkbenchDemoState), cell_native: bool) -> Entity {
    let pad = if cell_native {
        Padding::horizontal(1)
    } else {
        Padding::hv_px(10, 7)
    };
    let dismiss_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(4, 0)
    };
    let radius = if cell_native { 0 } else { 8 };
    let dismiss_h = if cell_native { 1 } else { 20 };
    crate::ui! {
        Row (
            width: if cell_native { Dimension::px(30) } else { Dimension::Content },
            max_width: if cell_native { Dimension::px(30) } else { Dimension::px(280) },
            padding: pad,
            gap: if cell_native { 1 } else { 8 },
            align: AlignItems::Center,
            bg_color: ColorToken::SurfaceVariant,
            border: (ColorToken::Outline, 1),
            border_radius: radius
        ) {
            if cell_native {
                Text (
                    ${
                        let _ = state.toast_rev();
                        let sym = state.toast_slot_info(slot).map_or("i", |(tone, _)| tone.badge_icon());
                        Cow::Borrowed(sym)
                    },
                    font_size: 10,
                    paragraph: LABEL_CENTER,
                    text_color: ${
                        let _ = state.toast_rev();
                        state
                            .toast_slot_info(slot)
                            .map_or(ThemedColor::Token(ColorToken::Primary), |(t, _)| t.accent_color())
                    }
                )
            } else {
                Row (
                    frame: 16,
                    border_radius: 8,
                    style: StylePreset::CENTER,
                    bg_color: ${
                        let _ = state.toast_rev();
                        state
                            .toast_slot_info(slot)
                            .map_or(ThemedColor::Token(ColorToken::Primary), |(t, _)| t.accent_color())
                    }
                ) {
                    Icon (
                        path: ICON_CHECK,
                        color: ThemedColor::Token(ColorToken::OnPrimary),
                        frame: 9,
                        visible: ${
                            let _ = state.toast_rev();
                            matches!(state.toast_slot_info(slot), Some((ToastTone::Success, _)))
                        }
                    ) [
                        IgnoreHitTest,
                    ]
                    Icon (
                        path: ICON_CROSS,
                        color: ThemedColor::Token(ColorToken::OnPrimary),
                        frame: 8,
                        visible: ${
                            let _ = state.toast_rev();
                            matches!(state.toast_slot_info(slot), Some((ToastTone::Error, _)))
                        }
                    ) [
                        IgnoreHitTest,
                    ]
                    Text (
                        ${
                            let _ = state.toast_rev();
                            match state.toast_slot_info(slot) {
                                Some((ToastTone::Warning, _)) => Cow::Borrowed("!"),
                                _ => Cow::Borrowed("i"),
                            }
                        },
                        font: FontToken::Heading,
                        font_size: 9,
                        paragraph: LABEL_CENTER,
                        text_color: ColorToken::OnPrimary,
                        visible: ${
                            let _ = state.toast_rev();
                            matches!(
                                state.toast_slot_info(slot), Some((ToastTone::Info | ToastTone::Warning, _)) |
                                None
                            )
                        }
                    ) [
                        IgnoreHitTest,
                    ]
                }
            }
            Text (
                ${
                    let _ = state.toast_rev();
                    state.toast_slot_info(slot).map_or(Cow::Borrowed(""), |(_, msg)| msg)
                },
                font_size: 11,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurface
            )
            Button (
                size: ButtonSize::Custom,
                height: dismiss_h,
                padding: dismiss_pad,
                border_radius: if cell_native { 0 } else { 4 },
                normal_color: ColorToken::Surface,
                pressed_color: ColorToken::Primary,
                style: StylePreset::CENTER
            ) [
                PointerFocus::Preserve,
            ] {
                if cell_native {
                    Text (
                        "x",
                        font_size: 10,
                        text_color: ColorToken::OnSurfaceVariant,
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } else {
                    Icon (
                        path: ICON_CROSS,
                        color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
                        frame: 9
                    ) [
                        IgnoreHitTest,
                    ]
                }
            } on Tap { state.dismiss_toast_slot(slot); }
        }
    }
}

#[crate::compose]
pub(super) fn overlay_layer(
    state: model!(WorkbenchDemoState),
    palette_doc: model!(TextDocument),
    cell_native: bool,
) {
    let palette_editing = TextEditing::new(palette_doc.clone());
    let radius = if cell_native { 0 } else { 10 };
    let btn_radius = if cell_native { 0 } else { 6 };
    let btn_h = if cell_native { 1 } else { 26 };
    let btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(10, 0)
    };
    let filter_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::all(12)
    };
    let ctx_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::all(8)
    };
    let modal_outer_pad = if cell_native {
        Padding::all(1)
    } else {
        Padding::all(16)
    };
    let modal_card_pad = if cell_native {
        Padding::all(1)
    } else {
        Padding::all(12)
    };
    let close_btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(7, 0)
    };
    let toast_margin = if cell_native {
        Padding {
            top: Dimension::ZERO,
            right: Dimension::ZERO,
            bottom: Dimension::px(2),
            left: Dimension::px(1),
        }
    } else {
        Padding {
            top: Dimension::ZERO,
            right: Dimension::px(12),
            bottom: Dimension::px(38),
            left: Dimension::px(12),
        }
    };

    crate::ui! {
        Stack (grow: Fixed::ONE) {
            // 1. Floating AppLayer::Top ToastQueue Stack (bottom-left above footer)
            Column (
                grow: Fixed::ONE,
                padding: toast_margin,
                justify: JustifyContent::FlexEnd,
                align: AlignItems::FlexStart
            ) [
                IgnoreHitTest,
            ] {
                Column (
                    id: "wb_toast_stack",
                    max_width: if cell_native { Dimension::px(34) } else { Dimension::px(280) },
                    gap: if cell_native { 0 } else { 6 },
                    align: AlignItems::FlexStart
                ) [
                    IgnoreHitTest,
                ] {
                    walk 0..MAX_TOASTS with slot {
                        if ${
                            let _ = state.toast_rev();
                            state.toast_slot_info(slot).is_some()
                        } {
                            toast_card (slot, state.clone(), cell_native)
                        }
                    }
                }
            }

            // 2. Header-Anchored Filter Popover (`Popover::at_entity`)
            if ${ state.filter_open() } {
                Column (
                    id: "wb_filter_popover",
                    width: if cell_native { 34 } else { 236 },
                    padding: filter_pad,
                    gap: if cell_native { 0 } else { 8 },
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Outline, 1),
                    border_radius: radius
                ) [
                    Popover::at_entity(id("wb_filter_btn"))
                        .with_placement(Placement::BottomEnd)
                        .with_offset(if cell_native { 1 } else { 6 }),
                ] {
                    Text (
                        "Filter Fleet",
                        font: FontToken::Heading,
                        font_size: 12,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurface
                    )
                    Divider (color: ColorToken::Outline)
                    Text (
                        "Region",
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Row (gap: if cell_native { 1 } else { 6 }) {
                        filter_chip_region ("All", None, state.clone(), cell_native)
                        filter_chip_region (
                            "us-east",
                            Some(Region::UsEast),
                            state.clone(),
                            cell_native
                        )
                    }
                    Row (gap: if cell_native { 1 } else { 6 }) {
                        filter_chip_region (
                            "eu-west",
                            Some(Region::EuWest),
                            state.clone(),
                            cell_native
                        )
                        filter_chip_region (
                            "ap-south",
                            Some(Region::ApSouth),
                            state.clone(),
                            cell_native
                        )
                    }
                    Text (
                        "Health",
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Row (gap: if cell_native { 1 } else { 6 }) {
                        filter_chip_health (HealthFilter::All, state.clone(), cell_native)
                        filter_chip_health (HealthFilter::Run, state.clone(), cell_native)
                    }
                    Row (gap: if cell_native { 1 } else { 6 }) {
                        filter_chip_health (HealthFilter::Alerts, state.clone(), cell_native)
                        filter_chip_health (HealthFilter::Idle, state.clone(), cell_native)
                    }
                    Divider (color: ColorToken::Outline)
                    Button (
                        id: "wb_filter_reset",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                        border_radius: btn_radius,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Reset Filters",
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_CENTER
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_clear_filters::callback(state.clone()))
                } on PopoverDismissed { state.close_filter_popover(); }
            }

            // 3. Pointer-Anchored Row Context Menu (`Popover::at_point`)
            if ${ state.ctx_menu_open() } {
                Column (
                    id: "wb_ctx_menu",
                    width: if cell_native { 22 } else { 172 },
                    padding: ctx_pad,
                    gap: if cell_native { 0 } else { 4 },
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Outline, 1),
                    border_radius: if cell_native { 0 } else { 8 }
                ) [
                    RowContextMenuMarker,
                    Popover::at_point(state.ctx_menu_point())
                        .with_placement(Placement::BottomEnd)
                        .with_offset(if cell_native { 0 } else { 4 }),
                ] {
                    Text (
                        ${
                            let _ = state.service_rev();
                            state.ctx_menu_service_name()
                        },
                        font: FontToken::Heading,
                        font_size: 11,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurface
                    )
                    Divider (color: ColorToken::Outline)
                    Button (
                        id: "wb_ctx_inspect",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        align: AlignItems::Center
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Inspect Service",
                            grow: Fixed::ONE,
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_START
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap { state.inspect_ctx_service(); }
                    Button (
                        id: "wb_ctx_restart",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        align: AlignItems::Center
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Restart Service",
                            grow: Fixed::ONE,
                            font_size: 10,
                            text_color: ColorToken::Success,
                            paragraph: LABEL_START
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_ctx_restart::callback(state.clone()))
                    Button (
                        id: "wb_ctx_mute",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Primary,
                        align: AlignItems::Center
                    ) [
                        Focusable,
                    ] {
                        Text (
                            ${
                                let _ = state.service_rev();
                                if state.ctx_menu_is_muted() {
                                    Cow::Borrowed("Unmute Alerts")
                                } else {
                                    Cow::Borrowed("Mute Alerts")
                                }
                            },
                            grow: Fixed::ONE,
                            font_size: 10,
                            text_color: ColorToken::Tertiary,
                            paragraph: LABEL_START
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap(on_ctx_mute::callback(state.clone()))
                } on PopoverDismissed { state.close_ctx_menu(); }
            }

            // 4. Modal Command Palette (`FocusScope::modal()` + `PickerFilter`)
            if ${ state.palette_open() } {
                Stack (grow: Fixed::ONE) {
                    View (
                        grow: Fixed::ONE,
                        bg_color: ColorToken::Shadow,
                        opacity: 110
                    ) on Tap(on_close_palette::callback(state.clone()))
                    Column (
                        grow: Fixed::ONE,
                        padding: modal_outer_pad,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) [
                        IgnoreHitTest,
                    ] {
                        Column (
                            id: "wb_palette_modal",
                            width: if cell_native { 46 } else { 360 },
                            max_width: Dimension::FULL,
                            padding: modal_card_pad,
                            gap: if cell_native { 1 } else { 8 },
                            bg_color: ColorToken::SurfaceVariant,
                            border: (ColorToken::Outline, 1),
                            border_radius: radius
                        ) [
                            FocusScope::modal(),
                        ] {
                            Row (align: AlignItems::Center, gap: 8) {
                                Text (
                                    "Command Palette",
                                    grow: Fixed::ONE,
                                    font: FontToken::Heading,
                                    font_size: 12,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurface
                                )
                                Text (
                                    text: ${ format_args!("{}/{}", state.palette_count(), PALETTE_COMMAND_COUNT) },
                                    capacity: 12,
                                    font: FontToken::Mono,
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                Button (
                                    id: "wb_palette_close",
                                    size: ButtonSize::Custom,
                                    height: if cell_native { 1 } else { 22 },
                                    padding: close_btn_pad,
                                    border: (ColorToken::Outline, if cell_native { 0 } else { 1 }),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::Surface,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                ] {
                                    Text (
                                        "Esc",
                                        font: FontToken::Mono,
                                        font_size: 10,
                                        text_color: ColorToken::OnSurfaceVariant,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_close_palette::callback(state.clone()))
                            }
                            TextInput (
                                id: "wb_palette_input",
                                lines: 1,
                                font_size: 11,
                                padding: if cell_native { Padding::ZERO } else { Padding::hv_px(10, 6) },
                                bg_color: ColorToken::Surface,
                                border: (ColorToken::Outline, 1),
                                border_radius: btn_radius
                            ) [
                                PaletteInputMarker,
                                Focusable,
                                InitialFocus,
                                palette_editing,
                                TextInputCaret::new(),
                                Placeholder::new("Type a command to filter..."),
                            ]
                                on Key(on_palette_input_key::callback(state.clone()))
                                on TextEditing::Changed(on_palette_query_changed::callback(state.clone(), palette_doc))
                                on TextEditing::Submitted(on_palette_submit::callback(state.clone()))
                            LazyList (
                                id: "wb_palette_list",
                                height: if cell_native { 6 } else { 156 },
                                items: ${ state.palette_count() },
                                item_extent: if cell_native { 1 } else { 28 }
                            ) [
                                Focusable,
                                PaletteListMarker,
                                ListSelection::single().with_active(Some(ListKey::Index(0))),
                                Scrollbar::vertical(),
                            ]
                                on CreateCell(make_palette_row::callback(state.clone(), cell_native))
                                on ListActiveChanged { state.set_palette_active(event.index); }
                                on ListActivated(on_palette_activated::callback(state.clone()))
                        }
                    }
                }
            }
        }
    };
}
