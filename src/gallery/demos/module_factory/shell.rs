use super::input::{factory_tick_system, keyboard, surface_tap};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{LineDamage, line_damage, modal_render, surface_render, tile_left, tile_top};
use super::state::{FactoryModalSurface, FactorySurface};
use super::style::{
    ACCENT, BACKGROUND, CELL, DIM, GRID_LEFT, INK, MUTED, PRIMARY_TOP, SIDE_LEFT, SIDE_WIDTH,
    TILE_HEIGHT, TILE_WIDTH, TOOL_TOP, TOOLS_TOP,
};
use super::text::{
    HELP_CONTROLS, HELP_FLOW, HELP_KEYS, ModalTitle, ModuleDetail, ModuleName, NextLabel,
    OrderGoal, OrderLedger, OrderMeta, OrderNumber, OrderSpecs, OrderTitle, ResultLine,
    ResultTitle, RunLabel, SPEC_NAMES, StarRow, StatusText, TITLE, ToolLabel, modal_button_label,
    modal_subtitle,
};
use super::workshop::{Face, WorkshopKey, key_render, lettering, option_active, option_number};
use crate::core::i18n::{Locale, locale};
use crate::gallery::play::art::{Backdrop, CLEAR, Keycap, PanelArt, Tiles, cap_render};
use crate::gallery::play::factory::{FactoryModal, FactoryModel, FactoryPage, GRID_WIDTH};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::ComputedRect;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};

fn control_text_color(enabled: bool) -> Color {
    if enabled { INK } else { MUTED }
}

/// Order tiles keep their number and name at the left edge.
const TILE_PADDING: Padding = Padding {
    top: Dimension::px(0),
    right: Dimension::px(7),
    bottom: Dimension::px(0),
    left: Dimension::px(47),
};

const COLUMN_NAMES: [&str; GRID_WIDTH] = ["C1", "C2", "C3", "C4", "C5", "C6", "C7", "C8", "C9"];

fn modal_button_visible(modal: FactoryModal, index: usize) -> bool {
    match modal {
        FactoryModal::Tools => true,
        FactoryModal::Confirm { .. } => index >= 4,
        FactoryModal::Help | FactoryModal::None | FactoryModal::Result => false,
    }
}

#[compose]
fn compose_header(model: model!(FactoryModel)) -> Entity {
    ui! {
        Text (
            TITLE,
            font: TITLE_FACE,
            left: 8,
            top: 4,
            frame: (88, 18),
            font_size: if locale() == Locale::ZhCn { 14 } else { 10 },
            text_color: INK,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Button (
            tr!(en : "Line", zh : "产线"),
            id: "factory_tab_line",
            left: 98,
            top: 1,
            frame: (42, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ lettering(model.page() == FactoryPage::Line) }
        ) [
            WorkshopKey {
                model: model.clone(),
                face: Face::Tab(FactoryPage::Line),
            },
        ] on Tap { model.set_page(FactoryPage::Line); }
    };
    ui! {
        Button (
            tr!(en : "Orders", zh : "订单"),
            id: "factory_tab_orders",
            left: 142,
            top: 1,
            frame: (42, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ lettering(model.page() == FactoryPage::Orders) }
        ) [
            WorkshopKey {
                model: model.clone(),
                face: Face::Tab(FactoryPage::Orders),
            },
        ] on Tap { model.set_page(FactoryPage::Orders); }
    };
    ui! {
        Button (
            tr!(en : "Stats", zh : "遥测"),
            id: "factory_tab_telemetry",
            left: 186,
            top: 1,
            frame: (42, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ lettering(model.page() == FactoryPage::Telemetry) }
        ) [
            WorkshopKey {
                model: model.clone(),
                face: Face::Tab(FactoryPage::Telemetry),
            },
        ] on Tap { model.set_page(FactoryPage::Telemetry); }
    };
    ui! {
        Text (
            text: ${ OrderMeta(model.mission_index()) },
            capacity: 40,
            id: "factory_order_meta",
            left: 234,
            top: 6,
            frame: (116, 14),
            font_size: 10,
            text_color: DIM,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${ format_args!("T+{:03}/{}", model.tick(), model.mission().limit) },
            capacity: 16,
            id: "factory_tick_meta",
            left: 352,
            top: 7,
            frame: (64, 14),
            font_size: 10,
            text_color: DIM,
            paragraph: ParagraphStyle::label_end()
        )
    };
    ui! {
        Button (
            text: ${ if model.fast() { "×4" } else { "×1" } },
            capacity: 4,
            id: "factory_speed",
            left: 420,
            top: 1,
            frame: (30, 24),
            size: ButtonSize::Compact,
            font_size: 12,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ lettering(model.fast()) }
        ) [
            WorkshopKey {
                model: model.clone(),
                face: Face::Speed,
            },
        ] on Tap { model.toggle_speed(); }
    };
    ui! {
        Button (
            "?",
            id: "factory_help",
            left: 452,
            top: 1,
            frame: 24,
            size: ButtonSize::Compact,
            font_size: 14,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: BACKGROUND
        ) [
            Keycap(15),
        ] on Tap { model.open_modal(FactoryModal::Help); }
    }
}

/// The number over column `index`, which the order briefs refer to.
#[compose]
fn compose_column_name(index: usize) -> Entity {
    ui! {
        Text (
            COLUMN_NAMES[index],
            left: GRID_LEFT + index as i32 * CELL,
            top: 51,
            frame: (CELL - 1, 12),
            font_size: 10,
            text_color: BACKGROUND,
            paragraph: ParagraphStyle::label()
        )
    }
}

#[compose]
fn compose_line_page(model: model!(FactoryModel)) -> Entity {
    ui! {
        View (
            id: "factory_line_page",
            visible: ${ model.page() == FactoryPage::Line },
            left: 0,
            top: 0,
            frame: (480, 296)
        ) {
            compose_column_name (0)
            compose_column_name (1)
            compose_column_name (2)
            compose_column_name (3)
            compose_column_name (4)
            compose_column_name (5)
            compose_column_name (6)
            compose_column_name (7)
            compose_column_name (8)
            Text (
                text: ${ model.mission().target.label() },
                capacity: 16,
                id: "factory_target",
                left: SIDE_LEFT + 20,
                top: 35,
                frame: (SIDE_WIDTH - 20, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ format_args!("{} / {}", model.delivered(), model.mission().goal) },
                capacity: 16,
                id: "factory_delivered",
                left: SIDE_LEFT,
                top: 46,
                frame: (SIDE_WIDTH, 28),
                font: TITLE_FACE,
                font_size: 20,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "COST", zh : "信用"),
                left: SIDE_LEFT + 13,
                top: 84,
                frame: (35, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ format_args!("{} / {}", model.cost(), model.mission().budget) },
                capacity: 16,
                id: "factory_cost",
                left: SIDE_LEFT + 48,
                top: 83,
                frame: (SIDE_WIDTH - 48, 14),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                tr!(en : "POWER", zh : "功率"),
                left: SIDE_LEFT + 13,
                top: 105,
                frame: (35, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ format_args!("{} / {}", model.power(), model.mission().power) },
                capacity: 16,
                id: "factory_power",
                left: SIDE_LEFT + 48,
                top: 104,
                frame: (SIDE_WIDTH - 48, 14),
                font_size: 10,
                text_color: ${ if model.power() > model.mission().power { ACCENT } else { INK } },
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ ModuleName(model.selected_cell()) },
                capacity: 24,
                id: "factory_selected",
                left: SIDE_LEFT,
                top: 132,
                frame: (SIDE_WIDTH, 14),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    ModuleDetail {
                        cell: model.selected_cell(),
                        target: model.mission().target,
                        tool: model.tool(),
                    }
                },
                capacity: 48,
                id: "factory_selected_detail",
                left: SIDE_LEFT,
                top: 149,
                frame: (SIDE_WIDTH, 42),
                font_size: 10,
                line_height: 13,
                text_color: MUTED,
                paragraph: ParagraphStyle::default()
            )
        }
    }
}

/// The tool, rotate, undo, step and run under the line and the charts.
#[compose]
fn compose_controls(model: model!(FactoryModel)) -> Entity {
    ui! {
        View (
            id: "factory_controls",
            visible: ${ model.page() != FactoryPage::Orders },
            left: 0,
            top: 0,
            frame: (480, 296)
        ) {
            Button (
                text: ${ ToolLabel(model.tool()) },
                capacity: 24,
                id: "factory_tool",
                left: SIDE_LEFT,
                top: TOOL_TOP,
                frame: (SIDE_WIDTH, 28),
                size: ButtonSize::Compact,
                font_size: 11,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND
            ) [
                Keycap(15),
            ] on Tap { model.open_modal(FactoryModal::Tools); }
            Button (
                "↻",
                id: "factory_rotate",
                left: SIDE_LEFT,
                top: TOOLS_TOP,
                frame: (30, 28),
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: ${ control_text_color(model.can_rotate()) }
            ) [
                Keycap(14),
            ] on Tap { let _ = model.rotate_active(); }
            Button (
                "↺",
                id: "factory_undo",
                left: SIDE_LEFT + 32,
                top: TOOLS_TOP,
                frame: (30, 28),
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: ${ control_text_color(model.history_len() > 0) }
            ) [
                Keycap(14),
            ] on Tap { model.undo(); }
            Button (
                tr!(en : "Step", zh : "单步"),
                id: "factory_step",
                left: SIDE_LEFT + 64,
                top: TOOLS_TOP,
                frame: (30, 28),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: ${ control_text_color(model.power() <= model.mission().power) }
            ) [
                Keycap(14),
            ] on Tap { let _ = model.step_once(); }
            Button (
                text: ${
                    RunLabel {
                        has_next: model.has_next(),
                        running: model.running(),
                    }
                },
                capacity: 24,
                id: "factory_run",
                left: SIDE_LEFT,
                top: PRIMARY_TOP,
                frame: (SIDE_WIDTH, 28),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND
            ) [
                Keycap(15),
            ] on Tap {
                if model.has_next() {
                    model.next_mission();
                } else {
                    let _ = model.toggle_run();
                }
            }
        }
    }
}

#[compose]
fn compose_order_tile(model: model!(FactoryModel), index: u8) -> Entity {
    ui! {
        Button (
            text: ${ OrderTitle(usize::from(index), model.stars()[usize::from(index)]) },
            capacity: 56,
            left: tile_left(index),
            top: tile_top(index),
            frame: (TILE_WIDTH, TILE_HEIGHT),
            size: ButtonSize::Compact,
            padding: TILE_PADDING,
            paragraph: ParagraphStyle::label_start(),
            font_size: 12,
            line_height: 18,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ lettering(model.browse() == index) }
        ) [
            WorkshopKey {
                model: model.clone(),
                face: Face::Order(index),
            },
        ] on Tap { model.browse_order(index); }
    }
}

#[compose]
fn compose_orders_page(model: model!(FactoryModel)) -> Entity {
    ui! {
        View (
            id: "factory_orders_page",
            visible: ${ model.page() == FactoryPage::Orders },
            left: 0,
            top: 0,
            frame: (480, 296)
        ) {
            compose_order_tile (model, 0)
            compose_order_tile (model, 1)
            compose_order_tile (model, 2)
            compose_order_tile (model, 3)
            compose_order_tile (model, 4)
            compose_order_tile (model, 5)
            compose_order_tile (model, 6)
            compose_order_tile (model, 7)
            Text (
                text: ${ OrderNumber(model.browse()) },
                capacity: 16,
                id: "factory_brief_number",
                left: SIDE_LEFT,
                top: 34,
                frame: (50, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ StarRow(model.stars()[usize::from(model.browse())]) },
                capacity: 12,
                id: "factory_brief_stars",
                visible: ${ model.stars()[usize::from(model.browse())] > 0 },
                left: SIDE_LEFT + 50,
                top: 34,
                frame: (SIDE_WIDTH - 50, 12),
                font_size: 10,
                text_color: ACCENT,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ model.browsed_mission().name },
                capacity: 32,
                id: "factory_brief_name",
                left: SIDE_LEFT,
                top: 49,
                frame: (SIDE_WIDTH, 14),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ model.browsed_mission().description },
                capacity: 96,
                id: "factory_brief_description",
                left: SIDE_LEFT,
                top: 66,
                frame: (SIDE_WIDTH, 78),
                font_size: 10,
                line_height: 13,
                text_color: MUTED,
                paragraph: ParagraphStyle::default()
            )
            Text (
                text: ${ OrderGoal(model.browse()) },
                capacity: 32,
                id: "factory_brief_goal",
                left: SIDE_LEFT,
                top: 152,
                frame: (SIDE_WIDTH, 14),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                SPEC_NAMES,
                left: SIDE_LEFT,
                top: 170,
                frame: (44, 42),
                font_size: 10,
                line_height: 14,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ OrderSpecs(model.browse()) },
                capacity: 48,
                id: "factory_brief_specs",
                left: SIDE_LEFT + 44,
                top: 170,
                frame: (SIDE_WIDTH - 44, 42),
                font_size: 10,
                line_height: 14,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Button (
                text: ${
                    if model.browse() == model.mission_index() {
                        tr!(en : "↺ Retry", zh : "↺ 重来")
                    } else {
                        tr!(en : "Start", zh : "开工")
                    }
                },
                capacity: 16,
                id: "factory_start",
                left: SIDE_LEFT,
                top: PRIMARY_TOP,
                frame: (SIDE_WIDTH, 28),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND
            ) [
                Keycap(15),
            ] on Tap { model.request_browsed(false); }
            Button (
                tr!(en : "Example", zh : "示范布局"),
                id: "factory_reference",
                left: SIDE_LEFT,
                top: 226,
                frame: (SIDE_WIDTH, 30),
                size: ButtonSize::Compact,
                font_size: 11,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK
            ) [
                Keycap(14),
            ] on Tap { model.request_browsed(true); }
        }
    }
}

/// The name of one count of the run beside the charts.
#[compose]
fn compose_stat_name(words: crate::core::i18n::Phrase, top: i32) -> Entity {
    ui! {
        Text (
            words,
            left: SIDE_LEFT,
            top: top + 10,
            frame: (50, 12),
            font_size: 10,
            text_color: MUTED,
            paragraph: ParagraphStyle::label_start()
        )
    }
}

#[compose]
fn compose_telemetry_page(model: model!(FactoryModel)) -> Entity {
    ui! {
        View (
            id: "factory_telemetry_page",
            visible: ${ model.page() == FactoryPage::Telemetry },
            left: 0,
            top: 0,
            frame: (480, 296)
        ) {
            Text (
                tr!(en : "DELIVERED / LAST 80 TICKS", zh : "交付 / 最近 80 刻"),
                left: 10,
                top: 35,
                frame: (250, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ format_args!("{} / {}", model.delivered(), model.mission().goal) },
                capacity: 16,
                id: "factory_chart_delivered",
                left: 270,
                top: 35,
                frame: (90, 12),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                tr!(en : "BLOCKED CELLS", zh : "堵塞格数"),
                left: 10,
                top: 171,
                frame: (250, 12),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ format_args!("{}", model.blocked()) },
                capacity: 8,
                id: "factory_chart_blocked",
                left: 270,
                top: 171,
                frame: (90, 12),
                font_size: 10,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                tr!(en : "Run the line to see deliveries", zh : "开始试产后显示交付数量"),
                visible: ${ model.telemetry_len() == 0 },
                left: 35,
                top: 94,
                frame: (300, 20),
                font_size: 12,
                text_color: MUTED,
                paragraph: ParagraphStyle::label()
            )
            Text (
                tr!(en : "Blocked cells appear here", zh : "试产时显示堵塞格数"),
                visible: ${ model.telemetry_len() == 0 },
                left: 35,
                top: 228,
                frame: (300, 20),
                font_size: 12,
                text_color: MUTED,
                paragraph: ParagraphStyle::label()
            )
            compose_stat_name (tr!(en : "Fed", zh : "投料"), 34)
            compose_stat_name (tr!(en : "Shipped", zh : "交付"), 74)
            compose_stat_name (tr!(en : "Sent back", zh : "退回"), 114)
            compose_stat_name (tr!(en : "On line", zh : "在制"), 154)
            Text (
                text: ${ format_args!("{}", model.produced()) },
                capacity: 8,
                id: "factory_telemetry_produced",
                left: SIDE_LEFT + 50,
                top: 38,
                frame: (SIDE_WIDTH - 50, 28),
                font: TITLE_FACE,
                font_size: 20,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ format_args!("{}", model.delivered()) },
                capacity: 8,
                id: "factory_telemetry_delivered",
                left: SIDE_LEFT + 50,
                top: 78,
                frame: (SIDE_WIDTH - 50, 28),
                font: TITLE_FACE,
                font_size: 20,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ format_args!("{}", model.rejected()) },
                capacity: 8,
                id: "factory_telemetry_rejected",
                left: SIDE_LEFT + 50,
                top: 118,
                frame: (SIDE_WIDTH - 50, 28),
                font: TITLE_FACE,
                font_size: 20,
                text_color: ${ if model.rejected() > 0 { ACCENT } else { INK } },
                paragraph: ParagraphStyle::label_end()
            )
            Text (
                text: ${ format_args!("{}", model.wip()) },
                capacity: 8,
                id: "factory_telemetry_wip",
                left: SIDE_LEFT + 50,
                top: 158,
                frame: (SIDE_WIDTH - 50, 28),
                font: TITLE_FACE,
                font_size: 20,
                text_color: INK,
                paragraph: ParagraphStyle::label_end()
            )
        }
    }
}

#[compose]
fn compose_status(model: model!(FactoryModel)) -> Entity {
    ui! {
        Text (
            text: ${ OrderLedger(model.stars()) },
            capacity: 64,
            id: "factory_ledger",
            visible: ${ model.page() == FactoryPage::Orders },
            left: 10,
            top: 299,
            frame: (460, 18),
            font_size: 11,
            text_color: INK,
            paragraph: ParagraphStyle::label()
        )
    };
    ui! {
        Text (
            text: ${
                StatusText {
                    status: model.status(),
                    notice: model.notice(),
                    brief: model.mission().description,
                    route: model.route(),
                    wip: model.wip(),
                    blocked: model.blocked(),
                    rejected: model.rejected(),
                    delivered: model.delivered(),
                    goal: model.mission().goal,
                    target: model.mission().target,
                    tick: model.tick(),
                    power: model.power(),
                    power_cap: model.mission().power,
                    completed: model.completed(),
                }
            },
            capacity: 128,
            id: "factory_status",
            visible: ${ model.page() != FactoryPage::Orders },
            left: 12,
            top: 299,
            frame: (456, 18),
            font_size: 10,
            text_color: ${ if model.notice().is_some() { ACCENT } else { MUTED } },
            paragraph: ParagraphStyle::label_start()
        )
    }
}

/// A button of the tool picker or of a question, by its place in the 2 x 3 grid.
#[compose]
fn compose_modal_button(model: model!(FactoryModel), index: usize) -> Entity {
    ui! {
        Button (
            text: ${ modal_button_label(model.modal(), option_number(model.modal(), index)) },
            capacity: 56,
            visible: ${ modal_button_visible(model.modal(), index) },
            left: 43 + (index % 2) as i32 * 201,
            top: 123 + (index / 2) as i32 * 46,
            frame: (192, 41),
            size: ButtonSize::Compact,
            font_size: 11,
            line_height: 14,
            padding: TILE_PADDING,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ lettering(option_active(model.modal(), model.tool(), index)) }
        ) [
            WorkshopKey {
                model: model.clone(),
                face: Face::Option(index),
            },
        ] on Tap {
            let action = option_number(model.modal(), index);
            model.select_modal_option(action);
        }
    }
}

/// The card after a finished order: title, stars (painted), the run and the
/// way on.
#[compose]
fn compose_result_card(model: model!(FactoryModel)) -> Entity {
    ui! {
        View (
            id: "factory_result",
            visible: ${ model.modal() == FactoryModal::Result },
            left: 0,
            top: 0,
            frame: (480, 320)
        ) {
            Text (
                text: ${ ResultTitle(model.mission_index()) },
                capacity: 32,
                id: "factory_result_title",
                left: 90,
                top: 83,
                frame: (300, 23),
                font_size: 16,
                text_color: INK,
                paragraph: ParagraphStyle::label()
            )
            Text (
                text: ${
                    ResultLine {
                        tick: model.tick(),
                        cost: model.cost(),
                        par: model.par_cost(),
                    }
                },
                capacity: 48,
                id: "factory_result_line",
                left: 86,
                top: 166,
                frame: (308, 17),
                font_size: 12,
                text_color: MUTED,
                paragraph: ParagraphStyle::label()
            )
            Button (
                tr!(en : "Stay", zh : "留在本单"),
                id: "factory_result_stay",
                left: 93,
                top: 195,
                frame: (116, 35),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: INK
            ) [
                Keycap(14),
            ] on Tap { model.select_modal_option(1); }
            Button (
                text: ${ NextLabel(model.has_next()) },
                capacity: 24,
                id: "factory_result_next",
                left: 218,
                top: 195,
                frame: (164, 35),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND
            ) [
                Keycap(15),
            ] on Tap { model.select_modal_option(0); }
        }
    }
}

#[compose]
fn compose_modal(model: model!(FactoryModel)) -> Entity {
    ui! {
        View (
            id: "factory_modal",
            visible: ${ model.modal() != FactoryModal::None },
            left: 0,
            top: 0,
            frame: (480, 320)
        ) [
            FactoryModalSurface {
                model: model.clone(),
            },
        ] {
            Text (
                text: ${
                    ModalTitle {
                        modal: model.modal(),
                        mission: model.mission_index(),
                    }
                },
                capacity: 48,
                id: "factory_modal_title",
                left: 45,
                top: 65,
                frame: (358, 23),
                font_size: 14,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${ modal_subtitle(model.modal()) },
                capacity: 96,
                id: "factory_modal_subtitle",
                left: 45,
                top: 96,
                frame: (385, 19),
                font_size: 11,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            compose_modal_button (model, 0)
            compose_modal_button (model, 1)
            compose_modal_button (model, 2)
            compose_modal_button (model, 3)
            compose_modal_button (model, 4)
            compose_modal_button (model, 5)
            Text (
                tr!(en : "MATERIAL FLOW", zh : "物料流程"),
                visible: ${ model.modal() == FactoryModal::Help },
                left: 43,
                top: 102,
                frame: (150, 14),
                font_size: 11,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                HELP_FLOW,
                visible: ${ model.modal() == FactoryModal::Help },
                left: 68,
                top: 119,
                frame: (123, 109),
                font_size: 10,
                line_height: 15,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(en : "CONTROLS", zh : "操作"),
                visible: ${ model.modal() == FactoryModal::Help },
                left: 205,
                top: 102,
                frame: (150, 14),
                font_size: 11,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                HELP_CONTROLS,
                visible: ${ model.modal() == FactoryModal::Help },
                left: 205,
                top: 118,
                frame: (230, 110),
                font_size: 11,
                line_height: 18,
                text_color: INK,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                HELP_KEYS,
                visible: ${ model.modal() == FactoryModal::Help },
                left: 43,
                top: 241,
                frame: (386, 14),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                "×",
                id: "factory_modal_close",
                visible: ${ model.modal() != FactoryModal::Result },
                left: 407,
                top: 61,
                frame: (31, 30),
                size: ButtonSize::Compact,
                font_size: 15,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: BACKGROUND
            ) [
                Keycap(15),
            ] on Tap { model.close_modal(); }
            compose_result_card (model)
        } on Tap { }
    }
}

#[compose]
pub(super) fn build_widgets(model: model!(FactoryModel)) {
    ui! {
        View (id: "factory_surface", frame: (480, 320), clip_children: true) [
            FactorySurface {
                model: model.clone(),
            },
            TouchAction::None,
            LineDamage::default(),
        ] {
            compose_header (model)
            compose_line_page (model)
            compose_orders_page (model)
            compose_telemetry_page (model)
            compose_controls (model)
            compose_status (model)
            compose_modal (model)
        } on Tap(|event: event!(Tap), rows: query!(FactorySurface, ComputedRect)| {
            let Some((surface, rect)) = rows.get(event.target) else {
                return false;
            };
            let rect = rect.0;
            surface_tap(surface, rect, event.x, event.y)
        })
    };
}

pub(super) fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(PanelArt::open(include_bytes!("../assets/play/enamel.mirx")));
    app.with_widget(key_render::view());
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/alps.mirx")));
    app.add_resource(Tiles::open(include_bytes!("../assets/play/mills.mirx"), 40));
    app.add_resource(super::render::Machinery {
        tracks: Tiles::open(include_bytes!("../assets/play/conveyor.mirx"), 72),
        spindle: Tiles::open(include_bytes!("../assets/play/wheel.mirx"), 22),
        cargo: Tiles::open(include_bytes!("../assets/play/parcels.mirx"), 22),
    });
    app.with_widget(cap_render::view());
    #[cfg(feature = "persistence")]
    install_persistence(app);
    app.with_widget(surface_render::view())
        .with_widget(modal_render::view());
    let model = app.add_model(FactoryModel::default()).finish();
    app.add_system(factory_tick_system::system(model.clone()))
        .add_system(line_damage::system());
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    app.compose(parent, build_widgets(model));
}
