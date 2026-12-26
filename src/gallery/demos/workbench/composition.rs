//! Declarative `ui!` compositions for the Ops Workbench Studio and its overlay layers.

use alloc::borrow::Cow;

use crate::ecs::Entity;
use crate::input::event::focus::{FocusScope, Focusable, InitialFocus, PointerFocus};
use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::theme::ColorToken;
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
    let row_h = if cell_native { 1 } else { 22 };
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
    let act_h = if cell_native { 1 } else { 18 };
    let act_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(4, 0)
    };
    let act_rad = if cell_native { 0 } else { 4 };
    crate::ui! {
        Row (
            align: AlignItems::Center,
            bg_color: ${
                if item.is_selected() || item.is_active() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
                }
            }
        ) {
            Row (gap: if cell_native { 1 } else { 5 }, align: AlignItems::Center) {
                Text (
                    ${ if item.is_selected() { Cow::Borrowed("●") } else { Cow::Borrowed("·") } },
                    font_size: 10,
                    paragraph: LABEL_CENTER,
                    text_color: ${ if item.is_selected() { ColorToken::Primary } else { ColorToken::OnSurfaceVariant } }
                )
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
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurfaceVariant
            )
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
            Text (
                text: ${
                    let _ = state.service_rev();
                    format_args!("{}%", state.service_cpu(item.index()))
                },
                capacity: 8,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurface
            )
            Text (
                text: ${
                    let _ = state.service_rev();
                    format_args!("{}ms", state.service_p99(item.index()))
                },
                capacity: 10,
                font_size: 10,
                paragraph: LABEL_END,
                text_color: ColorToken::OnSurfaceVariant
            )
            Button (
                size: ButtonSize::Custom,
                height: act_h,
                padding: act_pad,
                border_radius: act_rad,
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Primary,
                style: StylePreset::CENTER
            ) [
                PointerFocus::Preserve,
            ] {
                Text (
                    "...",
                    font_size: 10,
                    text_color: ColorToken::OnSurface,
                    paragraph: LABEL_CENTER
                ) [
                    IgnoreHitTest,
                ]
            } on Tap(on_row_ctx_button_tap::callback(item.clone(), state.clone()))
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
    let row_h = if cell_native { 1 } else { 24 };
    let pad = if cell_native {
        Padding::horizontal(1)
    } else {
        Padding::horizontal(8)
    };
    crate::ui! {
        Row (
            height: row_h,
            padding: pad,
            gap: if cell_native { 1 } else { 8 },
            align: AlignItems::Center,
            bg_color: ${
                if state.palette_active() == item.index() || item.is_active() {
                    ColorToken::SurfaceVariant
                } else {
                    ColorToken::Surface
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
    let pad = if cell_native {
        Padding::hv(1.em(), 0.em())
    } else {
        Padding::hv(0.5_f32.em(), 0.2_f32.em())
    };
    let radius = if cell_native { 0 } else { 4 };
    crate::ui! {
        Row (
            grow: Fixed::ONE,
            min_width: if cell_native { 7.em() } else { 4.2_f32.em() },
            padding: pad,
            gap: 0.35_f32.em(),
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween,
            bg_color: ColorToken::SurfaceVariant,
            border: (ColorToken::Outline, 1),
            border_radius: radius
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
}

#[crate::compose]
fn filter_chip_region(
    label: &'static str,
    region: Option<Region>,
    state: model!(WorkbenchDemoState),
    cell_native: bool,
) -> Entity {
    let h = if cell_native { 1 } else { 22 };
    let pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let rad = if cell_native { 0 } else { 4 };
    crate::ui! {
        Button (
            size: ButtonSize::Custom,
            grow: Fixed::ONE,
            height: h,
            padding: pad,
            border: (ColorToken::Outline, 1),
            border_radius: rad,
            normal_color: ${
                if state.region_filter() == region {
                    ColorToken::Primary
                } else {
                    ColorToken::SurfaceVariant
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
    let h = if cell_native { 1 } else { 22 };
    let pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let rad = if cell_native { 0 } else { 4 };
    crate::ui! {
        Button (
            size: ButtonSize::Custom,
            grow: Fixed::ONE,
            height: h,
            padding: pad,
            border: (ColorToken::Outline, 1),
            border_radius: rad,
            normal_color: ${
                if state.health_filter() == filter {
                    ColorToken::Primary
                } else {
                    ColorToken::SurfaceVariant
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
    let header_h = if cell_native { 1 } else { 32 };
    let pane_hdr_h = if cell_native { 1 } else { 22 };
    let footer_h = if cell_native { 1 } else { 22 };
    let btn_h = if cell_native { 1 } else { 22 };
    let btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let small_btn_h = if cell_native { 1 } else { 19 };
    let radius = if cell_native { 0 } else { 6 };
    let btn_radius = if cell_native { 0 } else { 5 };
    let outer_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::all(6)
    };
    let hdr_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let pill_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(5, 1)
    };
    let outer_gap = if cell_native { 0 } else { 6 };

    crate::ui! {
        Column (
            id: "wb_shell",
            grow: Fixed::ONE,
            bg_color: ColorToken::Surface
        ) {
            // Top Studio Header Bar
            Row (
                height: header_h,
                padding: hdr_pad,
                gap: if cell_native { 1 } else { 5 },
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant
            ) {
                Spinner (
                    id: "wb_spinner",
                    active: ${ state.streaming() },
                    color: ${ if state.streaming() { ColorToken::Success } else { ColorToken::OnSurfaceVariant } }
                )
                Text (
                    "Workbench",
                    font: FontToken::Heading,
                    font_size: 11,
                    paragraph: LABEL_START,
                    text_color: ColorToken::OnSurface
                )
                Row (
                    padding: pill_pad,
                    border_radius: if cell_native { 0 } else { 8 },
                    border: (ColorToken::Outline, 1),
                    align: AlignItems::Center,
                    bg_color: ${ if state.streaming() { ColorToken::Primary } else { ColorToken::Surface } }
                ) {
                    Text (
                        ${ if state.streaming() { Cow::Borrowed("LIVE") } else { Cow::Borrowed("PAUSED") } },
                        font_size: 9,
                        paragraph: LABEL_CENTER,
                        text_color: ${ if state.streaming() { ColorToken::OnPrimary } else { ColorToken::OnSurfaceVariant } }
                    )
                }
                Divider (
                    orientation: DividerOrientation::Vertical,
                    height: if cell_native { 1 } else { 16 },
                    color: ColorToken::Outline
                )
                Spacer ()
                Button (
                    id: "wb_stream_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
                    border_radius: btn_radius,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        ${ if state.streaming() { Cow::Borrowed("Pause") } else { Cow::Borrowed("Stream") } },
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_toggle_stream::callback(state.clone()))
                Button (
                    id: "wb_palette_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
                    border_radius: btn_radius,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    Focusable,
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Palette",
                        font_size: 10,
                        text_color: ColorToken::Primary,
                        paragraph: LABEL_CENTER
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(on_open_palette::callback(state.clone()))
                Button (
                    id: "wb_toast_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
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
                Button (
                    id: "wb_filter_btn",
                    size: ButtonSize::Custom,
                    height: btn_h,
                    padding: btn_pad,
                    border: (ColorToken::Outline, 1),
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
            }
            Divider (color: ColorToken::Outline)

            // Main Nested SplitPane Workspace
            Column (
                grow: Fixed::ONE,
                padding: outer_pad,
                gap: outer_gap
            ) {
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
                    // Left Pane: Interactive Fleet Topology TreeView
                    Column (
                        grow: Fixed::ONE,
                        bg_color: ColorToken::Surface,
                        border: (ColorToken::Outline, 1),
                        border_radius: radius,
                        clip_children: true
                    ) {
                        Row (
                            height: pane_hdr_h,
                            padding: hdr_pad,
                            gap: 4,
                            align: AlignItems::Center,
                            justify: JustifyContent::SpaceBetween,
                            bg_color: ColorToken::SurfaceVariant
                        ) {
                            Text (
                                "Explorer",
                                grow: Fixed::ONE,
                                font_size: 10,
                                paragraph: LABEL_START,
                                text_color: ColorToken::OnSurface
                            )
                            Text (
                                text: ${ format_args!("{}%", state.outer_ratio_pct()) },
                                capacity: 8,
                                id: "wb_outer_ratio_readout",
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
                            item_extent: if cell_native { 1 } else { 22 }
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

                    // Right Pane: Inner Vertical SplitPane (Table + Inspector)
                    SplitPane (
                        id: "wb_inner_split",
                        grow: Fixed::ONE,
                        orientation: SplitDirection::Vertical,
                        ratio: Fixed::from_f32(0.62),
                        default_ratio: Fixed::from_f32(0.62),
                        min_first: if cell_native { 5 } else { 96 },
                        min_second: if cell_native { 5 } else { 88 }
                    ) [
                        Focusable,
                    ] {
                        // Top: Virtualized Multi-Select Telemetry Table
                        Column (
                            grow: Fixed::ONE,
                            bg_color: ColorToken::Surface,
                            border: (ColorToken::Outline, 1),
                            border_radius: radius,
                            clip_children: true
                        ) {
                            Row (
                                height: pane_hdr_h,
                                padding: hdr_pad,
                                gap: 6,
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
                                    font_size: 10,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::OnSurface
                                )
                                Text (
                                    text: ${ format_args!("{}/{}", state.inner_ratio_pct(), 100 - state.inner_ratio_pct()) },
                                    capacity: 8,
                                    id: "wb_inner_ratio_readout",
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                            }
                            if ${ state.selected_count() > 0 } {
                                Divider (color: ColorToken::Outline)
                                Row (
                                    id: "wb_batch_strip",
                                    height: if cell_native { 1 } else { 24 },
                                    padding: hdr_pad,
                                    gap: if cell_native { 1 } else { 5 },
                                    align: AlignItems::Center,
                                    bg_color: ColorToken::SurfaceVariant
                                ) {
                                    Text (
                                        text: ${ format_args!("{} selected", state.selected_count()) },
                                        capacity: 18,
                                        font_size: 10,
                                        paragraph: LABEL_START,
                                        text_color: ColorToken::Primary
                                    )
                                    Spacer ()
                                    Button (
                                        id: "wb_batch_restart",
                                        size: ButtonSize::Custom,
                                        height: small_btn_h,
                                        padding: btn_pad,
                                        border: (ColorToken::Outline, 1),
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
                                        padding: btn_pad,
                                        border: (ColorToken::Outline, 1),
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
                                        padding: btn_pad,
                                        border: (ColorToken::Outline, 1),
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
                            }
                            Table (
                                id: "wb_table",
                                grow: Fixed::ONE,
                                font_size: 11,
                                column_gap: if cell_native { 1 } else { 6 },
                                columns: Cow::Borrowed(if cell_native { SERVICE_COLUMNS_TUI } else { SERVICE_COLUMNS_GUI }),
                                items: ${ state.service_count() },
                                row_height: Fixed::ZERO,
                                header_height: Fixed::ZERO,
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

                        // Bottom: Live Detail Inspector & Dimension::Em Metrics Strip
                        Column (
                            id: "wb_inspector",
                            grow: Fixed::ONE,
                            padding: if cell_native {
                                Padding::hv(1.em(), 0.em())
                            } else {
                                Padding::hv(0.6_f32.em(), 0.35_f32.em())
                            },
                            gap: if cell_native { 0.em() } else { 0.3_f32.em() },
                            bg_color: ColorToken::Surface,
                            border: (ColorToken::Outline, 1),
                            border_radius: radius,
                            clip_children: true
                        ) {
                            Divider (
                                label: "Inspector",
                                color: ColorToken::Outline,
                                font_size: 10
                            )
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
                                    height: small_btn_h,
                                    padding: btn_pad,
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
                                        "Menu",
                                        font_size: 10,
                                        text_color: ColorToken::OnSurface,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_inspector_ctx_tap::callback(state.clone()))
                            }
                            Row (
                                gap: if cell_native { 1.em() } else { 0.45_f32.em() },
                                align: AlignItems::Center
                            ) {
                                metric_badge (0, state.clone(), cell_native)
                                metric_badge (1, state.clone(), cell_native)
                                metric_badge (2, state.clone(), cell_native)
                            }
                            Row (
                                gap: if cell_native { 1 } else { 6 },
                                align: AlignItems::Center
                            ) {
                                TextInput (
                                    id: "wb_note_input",
                                    grow: Fixed::ONE,
                                    lines: 1,
                                    max_rows: 3,
                                    font_size: 10,
                                    padding: if cell_native { Padding::ZERO } else { Padding::hv_px(6, 3) },
                                    bg_color: ColorToken::SurfaceVariant,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius
                                ) [
                                    NoteInputMarker,
                                    note_editing,
                                    TextInputCaret::new(),
                                    Placeholder::new("Add ops note (auto-grows 1..3 rows)..."),
                                ]
                                Button (
                                    id: "wb_note_log_btn",
                                    size: ButtonSize::Custom,
                                    height: small_btn_h,
                                    padding: btn_pad,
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
                                        "Log",
                                        font_size: 10,
                                        text_color: ColorToken::Primary,
                                        paragraph: LABEL_CENTER
                                    ) [
                                        IgnoreHitTest,
                                    ]
                                } on Tap(on_log_note::callback(state.clone(), note_doc))
                            }
                        }
                    } on SplitPane::RatioChanged { state.set_inner_ratio(event.new); }
                } on SplitPane::RatioChanged { state.set_outer_ratio(event.new); }
            }

            // Bottom Keymap HelpBar Footer
            Divider (color: ColorToken::Outline)
            Row (
                height: footer_h,
                padding: hdr_pad,
                gap: if cell_native { 1 } else { 8 },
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
        Padding::hv_px(8, 5)
    };
    let dismiss_pad = if cell_native {
        Padding::ZERO
    } else {
        Padding::hv_px(4, 0)
    };
    let radius = if cell_native { 0 } else { 6 };
    let dismiss_h = if cell_native { 1 } else { 18 };
    crate::ui! {
        Row (
            padding: pad,
            gap: if cell_native { 1 } else { 6 },
            align: AlignItems::Center,
            bg_color: ColorToken::Surface,
            border_width: 1,
            border_color: ${
                let _ = state.toast_rev();
                state
                    .toast_slot_info(slot)
                    .map_or(ThemedColor::Token(ColorToken::Outline), |(t, _)| t.accent_color())
            },
            border_radius: radius
        ) {
            Text (
                ${
                    let _ = state.toast_rev();
                    let sym = state
                        .toast_slot_info(slot)
                        .map_or(
                            "i",
                            |(tone, _)| {
                                if cell_native {
                                    tone.badge_icon()
                                } else {
                                    match tone {
                                        ToastTone::Info => "i",
                                        ToastTone::Success => "●",
                                        ToastTone::Warning => "!",
                                        ToastTone::Error => "×",
                                    }
                                }
                            },
                        );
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
            Text (
                ${
                    let _ = state.toast_rev();
                    state.toast_slot_info(slot).map_or(Cow::Borrowed(""), |(_, msg)| msg)
                },
                grow: Fixed::ONE,
                font_size: 10,
                paragraph: LABEL_START,
                text_color: ColorToken::OnSurface
            )
            Button (
                size: ButtonSize::Custom,
                height: dismiss_h,
                padding: dismiss_pad,
                border_radius: if cell_native { 0 } else { 4 },
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Primary,
                style: StylePreset::CENTER
            ) [
                PointerFocus::Preserve,
            ] {
                Text (
                    "×",
                    font_size: 10,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: LABEL_CENTER
                ) [
                    IgnoreHitTest,
                ]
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
    let radius = if cell_native { 0 } else { 8 };
    let btn_radius = if cell_native { 0 } else { 5 };
    let btn_h = if cell_native { 1 } else { 22 };
    let btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(8, 0)
    };
    let filter_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::all(8)
    };
    let ctx_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::all(6)
    };
    let modal_outer_pad = if cell_native {
        Padding::all(1)
    } else {
        Padding::all(16)
    };
    let modal_card_pad = if cell_native {
        Padding::all(1)
    } else {
        Padding::all(10)
    };
    let close_btn_pad = if cell_native {
        Padding::hv_px(1, 0)
    } else {
        Padding::hv_px(6, 0)
    };
    let toast_margin = if cell_native {
        Padding {
            top: Dimension::px(2),
            right: Dimension::px(1),
            bottom: Dimension::ZERO,
            left: Dimension::ZERO,
        }
    } else {
        Padding {
            top: Dimension::px(38),
            right: Dimension::px(10),
            bottom: Dimension::ZERO,
            left: Dimension::ZERO,
        }
    };

    crate::ui! {
        Stack (grow: Fixed::ONE) {
            // 1. Floating AppLayer::Top ToastQueue Stack (top-right)
            Column (
                grow: Fixed::ONE,
                padding: toast_margin,
                align: AlignItems::FlexEnd
            ) [
                IgnoreHitTest,
            ] {
                Column (
                    id: "wb_toast_stack",
                    width: if cell_native { 30 } else { 216 },
                    gap: if cell_native { 0 } else { 4 }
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
                    width: if cell_native { 34 } else { 216 },
                    padding: filter_pad,
                    gap: if cell_native { 0 } else { 6 },
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1),
                    border_radius: radius
                ) [
                    Popover::at_entity(id("wb_filter_btn"))
                        .with_placement(Placement::BottomEnd)
                        .with_offset(if cell_native { 1 } else { 4 }),
                ] {
                    Text (
                        "Filter Fleet",
                        font: FontToken::Heading,
                        font_size: 11,
                        paragraph: LABEL_START,
                        text_color: ColorToken::Primary
                    )
                    Divider (color: ColorToken::Outline)
                    Text (
                        "Region",
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_region ("All", None, state.clone(), cell_native)
                        filter_chip_region (
                            "us-east",
                            Some(Region::UsEast),
                            state.clone(),
                            cell_native
                        )
                    }
                    Row (gap: if cell_native { 1 } else { 4 }) {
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
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_health (HealthFilter::All, state.clone(), cell_native)
                        filter_chip_health (HealthFilter::Run, state.clone(), cell_native)
                    }
                    Row (gap: if cell_native { 1 } else { 4 }) {
                        filter_chip_health (HealthFilter::Alerts, state.clone(), cell_native)
                        filter_chip_health (HealthFilter::Idle, state.clone(), cell_native)
                    }
                    Divider (color: ColorToken::Outline)
                    Button (
                        id: "wb_filter_reset",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border: (ColorToken::Outline, 1),
                        border_radius: btn_radius,
                        normal_color: ColorToken::SurfaceVariant,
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
                    width: if cell_native { 22 } else { 154 },
                    padding: ctx_pad,
                    gap: if cell_native { 0 } else { 4 },
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1),
                    border_radius: radius
                ) [
                    RowContextMenuMarker,
                    Popover::at_point(state.ctx_menu_point())
                        .with_placement(Placement::BottomEnd)
                        .with_offset(if cell_native { 0 } else { 2 }),
                ] {
                    Text (
                        ${
                            let _ = state.service_rev();
                            state.ctx_menu_service_name()
                        },
                        font: FontToken::Heading,
                        font_size: 10,
                        paragraph: LABEL_START,
                        text_color: ColorToken::Primary
                    )
                    Divider (color: ColorToken::Outline)
                    Button (
                        id: "wb_ctx_inspect",
                        size: ButtonSize::Custom,
                        height: btn_h,
                        padding: btn_pad,
                        border_radius: btn_radius,
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Inspect",
                            font_size: 10,
                            text_color: ColorToken::OnSurface,
                            paragraph: LABEL_CENTER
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
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            "Restart",
                            font_size: 10,
                            text_color: ColorToken::Success,
                            paragraph: LABEL_CENTER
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
                        normal_color: ColorToken::SurfaceVariant,
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) [
                        Focusable,
                    ] {
                        Text (
                            ${
                                let _ = state.service_rev();
                                if state.ctx_menu_is_muted() {
                                    Cow::Borrowed("Unmute")
                                } else {
                                    Cow::Borrowed("Toggle Mute")
                                }
                            },
                            font_size: 10,
                            text_color: ColorToken::Tertiary,
                            paragraph: LABEL_CENTER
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
                            width: if cell_native { 46 } else { 296 },
                            max_width: Dimension::FULL,
                            padding: modal_card_pad,
                            gap: if cell_native { 1 } else { 6 },
                            bg_color: ColorToken::Surface,
                            border: (ColorToken::Focus, 2),
                            border_radius: radius
                        ) [
                            FocusScope::modal(),
                        ] {
                            Row (align: AlignItems::Center, gap: 6) {
                                Text (
                                    "Command Palette",
                                    grow: Fixed::ONE,
                                    font: FontToken::Heading,
                                    font_size: 11,
                                    paragraph: LABEL_START,
                                    text_color: ColorToken::Primary
                                )
                                Text (
                                    text: ${ format_args!("{}/{}", state.palette_count(), PALETTE_COMMAND_COUNT) },
                                    capacity: 12,
                                    font_size: 10,
                                    paragraph: LABEL_END,
                                    text_color: ColorToken::OnSurfaceVariant
                                )
                                Button (
                                    id: "wb_palette_close",
                                    size: ButtonSize::Custom,
                                    height: if cell_native { 1 } else { 20 },
                                    padding: close_btn_pad,
                                    border: (ColorToken::Outline, 1),
                                    border_radius: btn_radius,
                                    normal_color: ColorToken::SurfaceVariant,
                                    pressed_color: ColorToken::Primary,
                                    style: StylePreset::CENTER
                                ) [
                                    Focusable,
                                ] {
                                    Text (
                                        "Esc",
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
                                padding: if cell_native { Padding::ZERO } else { Padding::hv_px(8, 5) },
                                bg_color: ColorToken::SurfaceVariant,
                                border: (ColorToken::Outline, 1),
                                border_radius: btn_radius
                            ) [
                                PaletteInputMarker,
                                Focusable,
                                InitialFocus,
                                palette_editing,
                                TextInputCaret::new(),
                                Placeholder::new("Filter commands (fuzzy)..."),
                            ]
                                on Key(on_palette_input_key::callback(state.clone()))
                                on TextEditing::Changed(on_palette_query_changed::callback(state.clone(), palette_doc))
                                on TextEditing::Submitted(on_palette_submit::callback(state.clone()))
                            LazyList (
                                id: "wb_palette_list",
                                height: if cell_native { 6 } else { 132 },
                                items: ${ state.palette_count() },
                                item_extent: if cell_native { 1 } else { 24 }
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
