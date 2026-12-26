//! Systems, command palette dispatch, and `#[event]` handlers for the Ops Workbench demo.

use alloc::borrow::Cow;
use alloc::string::String;

use crate::app::plugins::{KeymapState, KeymapTriggered};
use crate::ecs::{DeltaTimeMs, MonoClock};
use crate::input::event::gesture::Tap;
use crate::input::event::input::{Key, PhysicalKey};
use crate::prelude::*;
use crate::ui::widgets::{ListItem, TextDocument, TextEditing};

use super::data::{
    HealthFilter, NoteInputMarker, PaletteAction, PaletteInputMarker, PaletteListMarker, Region,
    RowContextMenuMarker, SERVICE_COUNT, ServiceTableMarker, TreeExplorerMarker,
};
use super::state::{WorkbenchClock, WorkbenchDemoState};

fn current_ms(clock: Option<&MonoClock>, fallback: Option<&WorkbenchClock>) -> u32 {
    if let Some(c) = clock {
        let ms = c.now_ms();
        if ms > 0 || fallback.is_none() {
            return ms;
        }
    }
    fallback.map_or(0, |f| f.fallback_ms)
}

#[crate::system(order = PreRender)]
pub(super) fn tick_workbench(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    dt: res!(optional DeltaTimeMs),
    tick: res!(mut WorkbenchClock),
) {
    let dt_ms = u32::from(dt.map_or(16, |d| d.0));
    tick.fallback_ms = tick.fallback_ms.wrapping_add(dt_ms);
    let now_ms = current_ms(clock.as_deref(), Some(&tick));

    if !tick.initialized {
        tick.initialized = true;
        tick.last_telemetry_ms = now_ms;
    }

    state.expire_toasts(now_ms);

    if state.streaming() && now_ms.wrapping_sub(tick.last_telemetry_ms) >= 650 {
        tick.last_telemetry_ms = now_ms;
        state.tick_telemetry();
    }
}

fn execute_palette_action(
    action: PaletteAction,
    state: &<WorkbenchDemoState as crate::core::model::BindType>::Shared,
    now_ms: u32,
    reset_splits: &mut bool,
) {
    match action {
        PaletteAction::ToggleStream => state.toggle_streaming(now_ms),
        PaletteAction::EmitToast => state.emit_demo_toast(now_ms),
        PaletteAction::FilterAlerts => {
            state.set_health_filter(HealthFilter::Alerts);
            state.push_toast(
                ToastTone::Warning,
                Cow::Borrowed("Filtered to WARN / DEG services"),
                now_ms,
            );
        }
        PaletteAction::FilterUsEast => {
            state.set_region_filter(Some(Region::UsEast));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Scoped table to us-east"),
                now_ms,
            );
        }
        PaletteAction::FilterEuWest => {
            state.set_region_filter(Some(Region::EuWest));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Scoped table to eu-west"),
                now_ms,
            );
        }
        PaletteAction::FilterApSouth => {
            state.set_region_filter(Some(Region::ApSouth));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Scoped table to ap-south"),
                now_ms,
            );
        }
        PaletteAction::ClearFilters => state.clear_filters(now_ms),
        PaletteAction::RestartDegraded => state.restart_all_degraded(now_ms),
        PaletteAction::ExpandAllFolders => state.expand_all_tree(now_ms),
        PaletteAction::CollapseFolders => state.collapse_all_tree(now_ms),
        PaletteAction::ResetSplits => {
            *reset_splits = true;
            state.set_outer_ratio(Fixed::from_f32(0.30));
            state.set_inner_ratio(Fixed::from_f32(0.62));
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Split pane ratios reset"),
                now_ms,
            );
        }
        PaletteAction::SortCpuDesc => {
            state.set_sort(3, true);
            state.push_toast(
                ToastTone::Info,
                Cow::Borrowed("Sorted services by CPU descending"),
                now_ms,
            );
        }
    }
}

#[crate::event]
pub(super) fn on_toggle_stream(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.toggle_streaming(now_ms);
}

#[crate::event]
pub(super) fn on_emit_toast(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.emit_demo_toast(now_ms);
}

#[crate::event]
pub(super) fn on_open_palette(
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    palette_editors: query!(mut TextEditing; with PaletteInputMarker;),
) {
    for mut editing in palette_editors {
        let _ = editing.set_text("");
    }
    state.open_palette();
    keymap.set_scope("palette");
}

#[crate::event]
pub(super) fn on_close_palette(state: model!(WorkbenchDemoState), keymap: res!(mut KeymapState)) {
    state.close_palette();
    keymap.set_scope("workbench");
}

#[crate::event]
pub(super) fn on_palette_query_changed(
    state: model!(WorkbenchDemoState),
    doc: model!(TextDocument),
) {
    let query = doc.read_str(|s| String::from(s));
    state.filter_palette(query.trim());
}

#[crate::event]
pub(super) fn on_palette_input_key(
    ev: event!(Key),
    state: model!(WorkbenchDemoState),
    lists: query!(mut ListSelection; with PaletteListMarker;),
) -> bool {
    if !ev.pressed {
        return false;
    }
    let delta = match ev.physical {
        Some(PhysicalKey::ArrowDown) => 1,
        Some(PhysicalKey::ArrowUp) => -1,
        _ => return false,
    };
    state.step_palette_active(delta);
    let next = state.palette_active();
    for mut sel in lists {
        let _ = sel.set_active(Some(ListKey::Index(next)));
    }
    true
}

#[crate::event]
pub(super) fn on_palette_submit(
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    splits: query!(mut SplitPane),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let row = state.palette_active();
    if let Some(action) = state.palette_action_at(row) {
        let mut reset_splits = false;
        execute_palette_action(action, state, now_ms, &mut reset_splits);
        if reset_splits {
            for mut split in splits {
                split.ratio = split.default_ratio;
            }
        }
    }
    state.close_palette();
    keymap.set_scope("workbench");
}

#[crate::event]
pub(super) fn on_palette_row_tap(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    splits: query!(mut SplitPane),
) -> bool {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    if let Some(action) = state.palette_action_at(item.index()) {
        let mut reset_splits = false;
        execute_palette_action(action, state, now_ms, &mut reset_splits);
        if reset_splits {
            for mut split in splits {
                split.ratio = split.default_ratio;
            }
        }
    }
    state.close_palette();
    keymap.set_scope("workbench");
    true
}

#[crate::event]
pub(super) fn on_palette_activated(
    ev: event!(ListActivated),
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    splits: query!(mut SplitPane),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    if let Some(action) = state.palette_action_at(ev.index) {
        let mut reset_splits = false;
        execute_palette_action(action, state, now_ms, &mut reset_splits);
        if reset_splits {
            for mut split in splits {
                split.ratio = split.default_ratio;
            }
        }
    }
    state.close_palette();
    keymap.set_scope("workbench");
}

#[crate::event]
pub(super) fn on_tree_expand(
    ev: event!(TreeExpandRequested),
    state: model!(WorkbenchDemoState),
    trees: query!(mut ListSelection; with TreeExplorerMarker;),
) {
    let before = state.active_tree_row();
    state.handle_tree_nav_right(ev.index);
    let after = state.active_tree_row();
    if after != before {
        for mut sel in trees {
            let _ = sel.set_active(Some(ListKey::Index(after)));
        }
    }
}

#[crate::event]
pub(super) fn on_tree_collapse(
    ev: event!(TreeCollapseRequested),
    state: model!(WorkbenchDemoState),
    trees: query!(mut ListSelection; with TreeExplorerMarker;),
) {
    let before = state.active_tree_row();
    state.handle_tree_nav_left(ev.index);
    let after = state.active_tree_row();
    if after != before {
        for mut sel in trees {
            let _ = sel.set_active(Some(ListKey::Index(after)));
        }
    }
}

#[crate::event]
pub(super) fn on_tree_row_tap(
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) -> bool {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.tap_tree_row(item.index(), now_ms);
    // Return `false` so `ListSelection` also sets active focus on the tapped row.
    false
}

#[crate::event]
pub(super) fn on_tree_activated(
    ev: event!(ListActivated),
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.activate_tree_row(ev.index, now_ms);
}

#[crate::event]
pub(super) fn on_table_sort(
    ev: event!(SortChanged),
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.set_sort(ev.column, ev.descending);
}

#[crate::event]
pub(super) fn on_table_activated(
    ev: event!(ListActivated),
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.activate_table_visible_row(ev.index, now_ms);
}

#[crate::event]
pub(super) fn on_row_ctx_button_tap(
    ev: event!(Tap),
    item: model!(ListItem),
    state: model!(WorkbenchDemoState),
    menus: query!(mut Popover; with RowContextMenuMarker;),
) -> bool {
    let pt = Point::new(ev.x, ev.y);
    state.open_ctx_menu_for_visible_row(item.index(), pt);
    if state.ctx_menu_open() {
        for mut pop in menus {
            pop.anchor = AnchorTarget::Point(pt);
        }
    }
    // Consume tap so clicking the row's action trigger does not toggle multi-selection.
    true
}

#[crate::event]
pub(super) fn on_inspector_ctx_tap(
    ev: event!(Tap),
    state: model!(WorkbenchDemoState),
    menus: query!(mut Popover; with RowContextMenuMarker;),
) -> bool {
    let pt = Point::new(ev.x, ev.y);
    state.open_ctx_menu_for_inspected(pt);
    for mut pop in menus {
        pop.anchor = AnchorTarget::Point(pt);
    }
    true
}

#[crate::event]
pub(super) fn on_ctx_restart(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.restart_ctx_service(now_ms);
}

#[crate::event]
pub(super) fn on_ctx_mute(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    state.toggle_mute_ctx_service(now_ms);
}

#[crate::event]
pub(super) fn on_batch_restart(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let mut mask = 0u64;
    for sel in tables {
        for &key in sel.selected_keys() {
            if let ListKey::Index(i) = key {
                if (i as usize) < SERVICE_COUNT {
                    mask |= 1u64 << i;
                }
            }
        }
    }
    state.batch_restart_mask(mask, now_ms);
}

#[crate::event]
pub(super) fn on_batch_mute(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let mut mask = 0u64;
    for sel in tables {
        for &key in sel.selected_keys() {
            if let ListKey::Index(i) = key {
                if (i as usize) < SERVICE_COUNT {
                    mask |= 1u64 << i;
                }
            }
        }
    }
    state.batch_mute_mask(mask, now_ms);
}

#[crate::event]
pub(super) fn on_batch_clear(
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
}

#[crate::event]
pub(super) fn on_set_region_filter(
    region: Option<Region>,
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.set_region_filter(region);
}

#[crate::event]
pub(super) fn on_set_health_filter(
    filter: HealthFilter,
    state: model!(WorkbenchDemoState),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.set_health_filter(filter);
}

#[crate::event]
pub(super) fn on_clear_filters(
    state: model!(WorkbenchDemoState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    tables: query!(mut ListSelection; with ServiceTableMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    for mut sel in tables {
        let _ = sel.clear_selection();
    }
    state.set_selected_count(0);
    state.clear_filters(now_ms);
}

#[crate::event]
pub(super) fn on_log_note(
    state: model!(WorkbenchDemoState),
    note_doc: model!(TextDocument),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    editors: query!(mut TextEditing; with NoteInputMarker;),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    let text = note_doc.read_str(|s| String::from(s));
    if text.trim().is_empty() {
        return;
    }
    state.log_ops_note(&text, now_ms);
    for mut editing in editors {
        let _ = editing.set_text("");
    }
}

#[crate::event]
pub(super) fn on_workbench_keymap(
    ev: event!(KeymapTriggered),
    state: model!(WorkbenchDemoState),
    keymap: res!(mut KeymapState),
    clock: res!(optional MonoClock),
    tick: res!(optional WorkbenchClock),
    palette_editors: query!(mut TextEditing; with PaletteInputMarker;),
    menus: query!(mut Popover; with RowContextMenuMarker;),
    splits: query!(mut SplitPane),
) {
    let now_ms = current_ms(clock.as_deref(), tick.as_deref());
    match ev.action {
        "workbench.stream" => state.toggle_streaming(now_ms),
        "workbench.toast" => state.emit_demo_toast(now_ms),
        "workbench.filter" => state.toggle_filter_popover(),
        "workbench.ctx" => {
            let pt = Point::new(260, 140);
            state.open_ctx_menu_for_inspected(pt);
            for mut pop in menus {
                pop.anchor = AnchorTarget::Point(pt);
            }
        }
        "workbench.palette" => {
            for mut editing in palette_editors {
                let _ = editing.set_text("");
            }
            state.open_palette();
            keymap.set_scope("palette");
        }
        "palette.close" => {
            state.close_palette();
            keymap.set_scope("workbench");
        }
        "palette.run" => {
            let row = state.palette_active();
            if let Some(action) = state.palette_action_at(row) {
                let mut reset_splits = false;
                execute_palette_action(action, state, now_ms, &mut reset_splits);
                if reset_splits {
                    for mut split in splits {
                        split.ratio = split.default_ratio;
                    }
                }
            }
            state.close_palette();
            keymap.set_scope("workbench");
        }
        _ => {}
    }
}
