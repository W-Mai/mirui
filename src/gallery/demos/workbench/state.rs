//! Reactive model state and non-observed frame clock for the Ops Workbench demo.

pub(super) mod session;

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::prelude::*;
use crate::ui::theme::ColorToken;
use crate::ui::widgets::TreeNavAction;

use super::data::{
    FleetCounts, FleetTree, HealthFilter, InspectedTarget, InspectorSubDisplay, MAX_TOASTS,
    MetricDisplay, MetricKind, PALETTE_COMMAND_COUNT, PALETTE_COMMANDS, PaletteAction, Region,
    SERVICE_COUNT, SERVICE_SPECS, ServiceHealth, ServiceLive, ServiceSpec, TREE_NODE_COUNT,
    TREE_NODES, TableTitleDisplay, TreeNodeKind, tree_node_label,
};

/// Lightweight non-observed frame clock tracker avoiding steady-state reactive churn.
#[derive(Default)]
pub(super) struct WorkbenchClock {
    pub(super) fallback_ms: u32,
    last_telemetry_ms: Option<u32>,
}

impl WorkbenchClock {
    pub(super) fn sample_due(&mut self, now_ms: u32, streaming: bool) -> bool {
        let last = self.last_telemetry_ms.get_or_insert(now_ms);
        // Two native views may present a frame in either order. Ignore a
        // slightly older timestamp while still handling the u32 clock wrap.
        if streaming && (650..=i32::MAX as u32).contains(&now_ms.wrapping_sub(*last)) {
            *last = now_ms;
            true
        } else {
            false
        }
    }
}

#[crate::model]
pub(super) struct WorkbenchDemoState {
    #[observe]
    pub(super) streaming: bool,
    #[observe]
    pub(super) filter_open: bool,
    #[observe]
    pub(super) palette_open: bool,
    #[observe]
    pub(super) ctx_menu_open: bool,
    #[observe]
    pub(super) outer_ratio_pct: i32,
    #[observe]
    pub(super) inner_ratio_pct: i32,
    #[observe]
    pub(super) tree_count: u32,
    #[observe]
    pub(super) tree_rev: u32,
    #[observe]
    pub(super) active_tree_row: u32,
    #[observe]
    pub(super) service_count: u32,
    #[observe]
    pub(super) service_rev: u32,
    #[observe]
    pub(super) selected_count: u32,
    #[observe]
    pub(super) sort_col: usize,
    #[observe]
    pub(super) sort_desc: bool,
    #[observe]
    pub(super) region_filter: Option<Region>,
    #[observe]
    pub(super) health_filter: HealthFilter,
    #[observe]
    pub(super) inspected: InspectedTarget,
    #[observe]
    pub(super) inspector_rev: u32,
    #[observe]
    pub(super) palette_count: u32,
    #[observe]
    pub(super) palette_rev: u32,
    #[observe]
    pub(super) palette_active: u32,
    #[observe]
    pub(super) toast_count: u32,
    #[observe]
    pub(super) toast_rev: u32,
    #[observe]
    pub(super) note_count: u32,
    last_note_text: String,
    ctx_menu_point: Point,
    ctx_menu_service: usize,
    last_tap_toggle_ms: u32,
    toast_cycle: u8,
    telemetry_step: u32,
    tree_expanded: [bool; TREE_NODE_COUNT],
    projection: TreeProjection,
    services: [ServiceLive; SERVICE_COUNT],
    service_order: Vec<usize>,
    palette_filter: PickerFilter,
    toasts: ToastQueue,
}

impl WorkbenchDemoState {
    pub(super) fn new(now_ms: u32) -> Self {
        let mut expanded = [false; TREE_NODE_COUNT];
        expanded[0] = true; // prod-mesh/
        expanded[1] = true; // us-east/
        expanded[6] = true; // eu-west/
        let mut projection = TreeProjection::with_capacity(TREE_NODE_COUNT);
        projection.rebuild(&FleetTree { expanded });

        let mut services = [ServiceLive {
            health: ServiceHealth::Run,
            prev_health: ServiceHealth::Run,
            cpu: 0,
            p99_ms: 0,
            rps: 0,
        }; SERVICE_COUNT];
        for (idx, spec) in SERVICE_SPECS.iter().enumerate() {
            services[idx] = ServiceLive {
                health: spec.health,
                prev_health: spec.health,
                cpu: spec.cpu,
                p99_ms: spec.p99_ms,
                rps: spec.rps,
            };
        }

        let mut palette_filter = PickerFilter::with_capacity(PALETTE_COMMAND_COUNT);
        palette_filter.filter("", PALETTE_COMMANDS.iter().map(|c| c.title));

        let mut toasts = ToastQueue::new(MAX_TOASTS);
        toasts.push(ToastTone::Success, "Connected to prod-mesh", now_ms, 5500);

        let mut state = Self {
            streaming: true,
            filter_open: false,
            palette_open: false,
            ctx_menu_open: false,
            outer_ratio_pct: 30,
            inner_ratio_pct: 62,
            tree_count: projection.len() as u32,
            tree_rev: 1,
            active_tree_row: 0,
            service_count: SERVICE_COUNT as u32,
            service_rev: 1,
            selected_count: 0,
            sort_col: 0,
            sort_desc: false,
            region_filter: None,
            health_filter: HealthFilter::All,
            inspected: InspectedTarget::Service(0),
            inspector_rev: 1,
            palette_count: palette_filter.len() as u32,
            palette_rev: 1,
            palette_active: 0,
            toast_count: toasts.entries().len() as u32,
            toast_rev: 1,
            note_count: 0,
            last_note_text: String::new(),
            ctx_menu_point: Point::new(240, 120),
            ctx_menu_service: 0,
            last_tap_toggle_ms: now_ms.wrapping_sub(1000),
            toast_cycle: 0,
            telemetry_step: 0,
            tree_expanded: expanded,
            projection,
            services,
            service_order: Vec::with_capacity(SERVICE_COUNT),
            palette_filter,
            toasts,
        };
        state.rebuild_services();
        state
    }

    fn rebuild_tree(&mut self) {
        let tree = FleetTree {
            expanded: self.tree_expanded,
        };
        self.projection.rebuild(&tree);
        self.tree_count = self.projection.len() as u32;
        if self.active_tree_row >= self.tree_count && self.tree_count > 0 {
            self.active_tree_row = self.tree_count - 1;
        }
        self.tree_rev = self.tree_rev.wrapping_add(1);
    }

    fn rebuild_services(&mut self) {
        self.service_order.clear();
        for (idx, (spec, live)) in SERVICE_SPECS.iter().zip(self.services.iter()).enumerate() {
            if let Some(region) = self.region_filter {
                if spec.region != region {
                    continue;
                }
            }
            if !self.health_filter.matches(live.health) {
                continue;
            }
            self.service_order.push(idx);
        }
        let col = self.sort_col;
        let desc = self.sort_desc;
        let services = &self.services;
        self.service_order.sort_by(|&a, &b| {
            let ord = match col {
                1 => SERVICE_SPECS[a]
                    .region
                    .cmp(&SERVICE_SPECS[b].region)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                2 => services[a]
                    .health
                    .cmp(&services[b].health)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                3 => services[a]
                    .cpu
                    .cmp(&services[b].cpu)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                4 => services[a]
                    .p99_ms
                    .cmp(&services[b].p99_ms)
                    .then_with(|| SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name)),
                _ => SERVICE_SPECS[a].name.cmp(SERVICE_SPECS[b].name),
            };
            if desc { ord.reverse() } else { ord }
        });
        self.service_count = self.service_order.len() as u32;
        self.service_rev = self.service_rev.wrapping_add(1);
    }

    fn push_toast_internal(
        &mut self,
        tone: ToastTone,
        msg: impl Into<Cow<'static, str>>,
        now_ms: u32,
    ) {
        self.toasts.push(tone, msg, now_ms, 4500);
        self.toast_count = self.toasts.entries().len() as u32;
        self.toast_rev = self.toast_rev.wrapping_add(1);
    }

    fn restart_service_idx(&mut self, idx: usize) {
        if let Some(live) = self.services.get_mut(idx) {
            let spec = SERVICE_SPECS[idx];
            live.health = ServiceHealth::Run;
            live.prev_health = ServiceHealth::Run;
            live.cpu = spec.cpu.min(38);
            live.p99_ms = spec.p99_ms.min(24);
        }
    }

    fn toggle_mute_service_idx(&mut self, idx: usize) -> bool {
        if let Some(live) = self.services.get_mut(idx) {
            if live.health == ServiceHealth::Muted {
                live.health = live.prev_health;
                return false;
            }
            live.prev_health = live.health;
            live.health = ServiceHealth::Muted;
            return true;
        }
        false
    }
}

#[crate::model]
impl WorkbenchDemoState {
    pub(super) fn synchronize(&mut self, view: &mut session::SessionView, now_ms: u32) {
        view.synchronize(self, now_ms);
    }

    pub(super) fn toggle_streaming(&mut self, now_ms: u32) {
        self.streaming = !self.streaming;
        if self.streaming {
            self.push_toast_internal(ToastTone::Success, "Telemetry stream resumed", now_ms);
        } else {
            self.push_toast_internal(ToastTone::Info, "Telemetry stream paused", now_ms);
        }
    }

    pub(super) fn set_outer_ratio(&mut self, ratio: Fixed) {
        let pct = (ratio * Fixed::from_int(100))
            .round()
            .to_int()
            .clamp(10, 90);
        if self.outer_ratio_pct != pct {
            self.outer_ratio_pct = pct;
        }
    }

    pub(super) fn set_inner_ratio(&mut self, ratio: Fixed) {
        let pct = (ratio * Fixed::from_int(100))
            .round()
            .to_int()
            .clamp(10, 90);
        if self.inner_ratio_pct != pct {
            self.inner_ratio_pct = pct;
        }
    }

    pub(super) fn toggle_filter_popover(&mut self) {
        self.ctx_menu_open = false;
        self.filter_open = !self.filter_open;
    }

    pub(super) fn close_filter_popover(&mut self) {
        self.filter_open = false;
    }

    pub(super) fn open_palette(&mut self) {
        self.filter_open = false;
        self.ctx_menu_open = false;
        self.palette_filter
            .filter("", PALETTE_COMMANDS.iter().map(|c| c.title));
        self.palette_count = self.palette_filter.len() as u32;
        self.palette_active = 0;
        self.palette_rev = self.palette_rev.wrapping_add(1);
        self.palette_open = true;
    }

    pub(super) fn close_palette(&mut self) {
        self.palette_open = false;
    }

    pub(super) fn filter_palette(&mut self, query: &str) {
        self.palette_filter
            .filter(query, PALETTE_COMMANDS.iter().map(|c| c.title));
        self.palette_count = self.palette_filter.len() as u32;
        self.palette_active = 0;
        self.palette_rev = self.palette_rev.wrapping_add(1);
    }

    pub(super) fn set_palette_active(&mut self, idx: Option<u32>) {
        if let Some(i) = idx {
            if i < self.palette_count && self.palette_active != i {
                self.palette_active = i;
                self.palette_rev = self.palette_rev.wrapping_add(1);
            }
        }
    }

    pub(super) fn step_palette_active(&mut self, delta: i32) {
        if self.palette_count == 0 {
            return;
        }
        let max_idx = (self.palette_count - 1) as i32;
        let next = (self.palette_active as i32 + delta).clamp(0, max_idx) as u32;
        if next != self.palette_active {
            self.palette_active = next;
            self.palette_rev = self.palette_rev.wrapping_add(1);
        }
    }

    pub(super) fn palette_row_info(
        &self,
        visible_row: u32,
    ) -> (Cow<'static, str>, Cow<'static, str>) {
        self.palette_filter
            .source_index(visible_row as usize)
            .and_then(|idx| PALETTE_COMMANDS.get(idx))
            .map_or((Cow::Borrowed(""), Cow::Borrowed("")), |cmd| {
                (Cow::Borrowed(cmd.title), Cow::Borrowed(cmd.hint))
            })
    }

    pub(super) fn palette_action_at(&self, visible_row: u32) -> Option<PaletteAction> {
        self.palette_filter
            .source_index(visible_row as usize)
            .and_then(|idx| PALETTE_COMMANDS.get(idx))
            .map(|cmd| cmd.action)
    }

    pub(super) fn open_ctx_menu_for_visible_row(&mut self, visible_row: u32, pt: Point) {
        let Some(&svc_idx) = self.service_order.get(visible_row as usize) else {
            return;
        };
        self.filter_open = false;
        self.ctx_menu_service = svc_idx;
        self.ctx_menu_point = pt;
        self.ctx_menu_open = true;
    }

    pub(super) fn open_ctx_menu_for_inspected(&mut self, pt: Point) {
        let svc_idx = match self.inspected {
            InspectedTarget::Service(idx) => idx,
            InspectedTarget::Cluster(_) => self.service_order.first().copied().unwrap_or(0),
        };
        self.filter_open = false;
        self.ctx_menu_service = svc_idx;
        self.ctx_menu_point = pt;
        self.ctx_menu_open = true;
    }

    pub(super) fn close_ctx_menu(&mut self) {
        self.ctx_menu_open = false;
    }

    pub(super) fn ctx_menu_point(&self) -> Point {
        self.ctx_menu_point
    }

    pub(super) fn ctx_menu_service_name(&self) -> Cow<'static, str> {
        Cow::Borrowed(
            SERVICE_SPECS
                .get(self.ctx_menu_service)
                .map_or("service", |s| s.name),
        )
    }

    pub(super) fn ctx_menu_is_muted(&self) -> bool {
        self.services
            .get(self.ctx_menu_service)
            .is_some_and(|s| s.health == ServiceHealth::Muted)
    }

    pub(super) fn inspect_ctx_service(&mut self) {
        self.inspected = InspectedTarget::Service(self.ctx_menu_service);
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        self.ctx_menu_open = false;
    }

    pub(super) fn restart_ctx_service(&mut self, now_ms: u32) {
        let idx = self.ctx_menu_service;
        self.restart_service_idx(idx);
        self.rebuild_services();
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        self.ctx_menu_open = false;
        let msg = alloc::format!("Restarted {}", SERVICE_SPECS[idx].name);
        self.push_toast_internal(ToastTone::Success, msg, now_ms);
    }

    pub(super) fn toggle_mute_ctx_service(&mut self, now_ms: u32) {
        let idx = self.ctx_menu_service;
        let muted = self.toggle_mute_service_idx(idx);
        self.rebuild_services();
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        self.ctx_menu_open = false;
        let msg = if muted {
            alloc::format!("Muted alerts on {}", SERVICE_SPECS[idx].name)
        } else {
            alloc::format!("Unmuted {}", SERVICE_SPECS[idx].name)
        };
        self.push_toast_internal(
            if muted {
                ToastTone::Warning
            } else {
                ToastTone::Info
            },
            msg,
            now_ms,
        );
    }

    pub(super) fn emit_demo_toast(&mut self, now_ms: u32) {
        let (tone, msg) = match self.toast_cycle % 4 {
            0 => (ToastTone::Info, "Snapshot synced across 3 regions"),
            1 => (ToastTone::Success, "Canary probe passed (p99 8ms)"),
            2 => (ToastTone::Warning, "event-broker queue depth elevated"),
            _ => (ToastTone::Error, "fraud-scorer p99 exceeded 120ms SLO"),
        };
        self.toast_cycle = self.toast_cycle.wrapping_add(1);
        self.push_toast_internal(tone, msg, now_ms);
    }

    pub(super) fn push_toast(&mut self, tone: ToastTone, msg: Cow<'static, str>, now_ms: u32) {
        self.push_toast_internal(tone, msg, now_ms);
    }

    pub(super) fn dismiss_toast_slot(&mut self, slot: usize) {
        if let Some(entry) = self.toasts.entries().get(slot) {
            let id = entry.id;
            if self.toasts.dismiss(id) {
                self.toast_count = self.toasts.entries().len() as u32;
                self.toast_rev = self.toast_rev.wrapping_add(1);
            }
        }
    }

    pub(super) fn expire_toasts(&mut self, now_ms: u32) {
        if self.toasts.is_empty() {
            return;
        }
        if self.toasts.expire(now_ms) {
            self.toast_count = self.toasts.entries().len() as u32;
            self.toast_rev = self.toast_rev.wrapping_add(1);
        }
    }

    pub(super) fn toast_slot_info(&self, slot: usize) -> Option<(ToastTone, Cow<'static, str>)> {
        self.toasts
            .entries()
            .get(slot)
            .map(|e| (e.tone, e.message.clone()))
    }

    pub(super) fn tick_telemetry(&mut self) {
        if !self.streaming {
            return;
        }
        self.telemetry_step = self.telemetry_step.wrapping_add(1);
        let step = self.telemetry_step as usize;
        // Deterministically nudge 3 active services per tick (zero heap alloc).
        for offset in 0..3 {
            let idx = (step * 5 + offset * 11) % SERVICE_COUNT;
            let spec = SERVICE_SPECS[idx];
            let live = &mut self.services[idx];
            if matches!(live.health, ServiceHealth::Idle | ServiceHealth::Muted) {
                continue;
            }
            let wave = ((step + idx) % 7) as i16 - 3;
            let next_cpu = (i16::from(spec.cpu) + wave * 2).clamp(4, 98) as u8;
            let next_p99 = (spec.p99_ms as i16 + wave * 3).clamp(2, 240) as u16;
            live.cpu = next_cpu;
            live.p99_ms = next_p99;
        }
        self.service_rev = self.service_rev.wrapping_add(1);
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    pub(super) fn set_sort(&mut self, col: usize, desc: bool) {
        self.sort_col = col;
        self.sort_desc = desc;
        self.rebuild_services();
    }

    pub(super) fn set_region_filter(&mut self, region: Option<Region>) {
        if self.region_filter != region {
            self.region_filter = region;
            self.rebuild_services();
        }
    }

    pub(super) fn set_health_filter(&mut self, filter: HealthFilter) {
        if self.health_filter != filter {
            self.health_filter = filter;
            self.rebuild_services();
        }
    }

    pub(super) fn clear_filters(&mut self, now_ms: u32) {
        self.region_filter = None;
        self.health_filter = HealthFilter::All;
        self.filter_open = false;
        self.rebuild_services();
        self.push_toast_internal(ToastTone::Info, "Cleared service filters", now_ms);
    }

    pub(super) fn set_selected_count(&mut self, count: usize) {
        let c = count as u32;
        if self.selected_count != c {
            self.selected_count = c;
        }
    }

    pub(super) fn batch_restart_mask(&mut self, visible_mask: u64, now_ms: u32) {
        let mut restarted = 0u32;
        for vis in 0..SERVICE_COUNT {
            if (visible_mask & (1u64 << vis)) != 0 {
                if let Some(&svc_idx) = self.service_order.get(vis) {
                    self.restart_service_idx(svc_idx);
                    restarted += 1;
                }
            }
        }
        if restarted > 0 {
            self.rebuild_services();
            self.inspector_rev = self.inspector_rev.wrapping_add(1);
            let msg = alloc::format!("Restarted {restarted} service(s)");
            self.push_toast_internal(ToastTone::Success, msg, now_ms);
        }
    }

    pub(super) fn batch_mute_mask(&mut self, visible_mask: u64, now_ms: u32) {
        let mut changed = 0u32;
        for vis in 0..SERVICE_COUNT {
            if (visible_mask & (1u64 << vis)) != 0 {
                if let Some(&svc_idx) = self.service_order.get(vis) {
                    let _ = self.toggle_mute_service_idx(svc_idx);
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.rebuild_services();
            self.inspector_rev = self.inspector_rev.wrapping_add(1);
            let msg = alloc::format!("Toggled mute on {changed} service(s)");
            self.push_toast_internal(ToastTone::Warning, msg, now_ms);
        }
    }

    pub(super) fn restart_all_degraded(&mut self, now_ms: u32) {
        let mut count = 0u32;
        for idx in 0..SERVICE_COUNT {
            if matches!(
                self.services[idx].health,
                ServiceHealth::Degraded | ServiceHealth::Warn
            ) {
                self.restart_service_idx(idx);
                count += 1;
            }
        }
        self.rebuild_services();
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        let msg = if count > 0 {
            alloc::format!("Recovered {count} degraded/warn service(s)")
        } else {
            String::from("All services already healthy")
        };
        self.push_toast_internal(ToastTone::Success, msg, now_ms);
    }

    pub(super) fn expand_all_tree(&mut self, now_ms: u32) {
        for flag in &mut self.tree_expanded {
            *flag = true;
        }
        self.rebuild_tree();
        self.push_toast_internal(ToastTone::Info, "Expanded topology tree", now_ms);
    }

    pub(super) fn collapse_all_tree(&mut self, now_ms: u32) {
        for flag in &mut self.tree_expanded {
            *flag = false;
        }
        self.tree_expanded[0] = true; // Keep root visible
        self.rebuild_tree();
        self.push_toast_internal(ToastTone::Info, "Collapsed topology branches", now_ms);
    }

    pub(super) fn handle_tree_nav_right(&mut self, visible_idx: u32) {
        match self.projection.nav_right(visible_idx as usize) {
            TreeNavAction::Expand(id) => {
                let idx = id.0 as usize;
                if idx < self.tree_expanded.len() && !self.tree_expanded[idx] {
                    self.tree_expanded[idx] = true;
                    self.rebuild_tree();
                }
            }
            TreeNavAction::FocusRow(child_row) => {
                self.select_tree_visible_row(child_row);
            }
            TreeNavAction::Collapse(_) | TreeNavAction::None => {}
        }
    }

    pub(super) fn handle_tree_nav_left(&mut self, visible_idx: u32) {
        match self.projection.nav_left(visible_idx as usize) {
            TreeNavAction::Collapse(id) => {
                let idx = id.0 as usize;
                if idx < self.tree_expanded.len() && self.tree_expanded[idx] {
                    self.tree_expanded[idx] = false;
                    self.rebuild_tree();
                }
            }
            TreeNavAction::FocusRow(parent_row) => {
                self.select_tree_visible_row(parent_row);
            }
            TreeNavAction::Expand(_) | TreeNavAction::None => {}
        }
    }

    pub(super) fn select_tree_visible_row(&mut self, visible_idx: u32) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        self.active_tree_row = visible_idx;
        match TREE_NODES.get(row.id.0 as usize).copied() {
            Some(TreeNodeKind::Service { service_idx }) => {
                self.inspected = InspectedTarget::Service(service_idx);
            }
            Some(TreeNodeKind::Cluster { .. }) => {
                self.inspected = InspectedTarget::Cluster(row.id);
            }
            None => {}
        }
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    pub(super) fn tap_tree_row(&mut self, visible_idx: u32, now_ms: u32) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        self.active_tree_row = visible_idx;
        if row.has_children {
            let id = row.id.0 as usize;
            self.tree_expanded[id] = !self.tree_expanded[id];
            self.last_tap_toggle_ms = now_ms;
            self.rebuild_tree();
            self.inspected = InspectedTarget::Cluster(row.id);
        } else if let Some(TreeNodeKind::Service { service_idx }) =
            TREE_NODES.get(row.id.0 as usize).copied()
        {
            self.inspected = InspectedTarget::Service(service_idx);
        }
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    pub(super) fn activate_tree_row(&mut self, visible_idx: u32, now_ms: u32) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        if row.has_children {
            // Avoid double-toggling when a mouse double-tap already toggled via `tap_tree_row`.
            if now_ms.wrapping_sub(self.last_tap_toggle_ms) > 360 {
                let id = row.id.0 as usize;
                self.tree_expanded[id] = !self.tree_expanded[id];
                self.rebuild_tree();
            }
            self.inspected = InspectedTarget::Cluster(row.id);
        } else if let Some(TreeNodeKind::Service { service_idx }) =
            TREE_NODES.get(row.id.0 as usize).copied()
        {
            self.inspected = InspectedTarget::Service(service_idx);
            let msg = alloc::format!("Inspecting {}", SERVICE_SPECS[service_idx].name);
            self.push_toast_internal(ToastTone::Info, msg, now_ms);
        }
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
    }

    pub(super) fn inspect_table_visible_row(&mut self, visible_idx: Option<u32>) {
        if let Some(i) = visible_idx {
            if let Some(&svc_idx) = self.service_order.get(i as usize) {
                self.inspected = InspectedTarget::Service(svc_idx);
                self.inspector_rev = self.inspector_rev.wrapping_add(1);
            }
        }
    }

    pub(super) fn activate_table_visible_row(&mut self, visible_idx: u32, now_ms: u32) {
        if let Some(&svc_idx) = self.service_order.get(visible_idx as usize) {
            self.inspected = InspectedTarget::Service(svc_idx);
            self.inspector_rev = self.inspector_rev.wrapping_add(1);
            let spec = SERVICE_SPECS[svc_idx];
            let live = self.services[svc_idx];
            let msg = alloc::format!(
                "{} [{}] {}% {}ms",
                spec.name,
                live.health.label(),
                live.cpu,
                live.p99_ms
            );
            self.push_toast_internal(ToastTone::Info, msg, now_ms);
        }
    }

    pub(super) fn log_ops_note(&mut self, note: &str, now_ms: u32) {
        let trimmed = note.trim();
        if trimmed.is_empty() {
            return;
        }
        self.note_count = self.note_count.wrapping_add(1);
        self.last_note_text.clear();
        self.last_note_text.push_str(trimmed);
        self.inspector_rev = self.inspector_rev.wrapping_add(1);
        let target = self.inspector_title();
        let msg = alloc::format!("Note logged to {target}");
        self.push_toast_internal(ToastTone::Info, msg, now_ms);
    }

    pub(super) fn tree_row_data(&self, visible_idx: u32) -> (TreeRow, Cow<'static, str>) {
        let row = self
            .projection
            .get(visible_idx as usize)
            .unwrap_or(TreeRow {
                id: TreeNodeId(0),
                parent: None,
                depth: 0,
                has_children: false,
                expanded: false,
                is_last: true,
                guides_mask: 0,
            });
        (row, Cow::Borrowed(tree_node_label(row.id)))
    }

    pub(super) fn tree_row_health_color(&self, visible_idx: u32) -> Option<ColorToken> {
        let row = self.projection.get(visible_idx as usize)?;
        match TREE_NODES.get(row.id.0 as usize).copied() {
            Some(TreeNodeKind::Service { service_idx }) => {
                self.services.get(service_idx).map(|s| s.health.color())
            }
            _ => None,
        }
    }

    pub(super) fn service_row_data(&self, visible_idx: u32) -> Option<(ServiceSpec, ServiceLive)> {
        let &idx = self.service_order.get(visible_idx as usize)?;
        Some((SERVICE_SPECS[idx], self.services[idx]))
    }

    pub(super) fn service_cpu(&self, visible_idx: u32) -> u8 {
        self.service_order
            .get(visible_idx as usize)
            .map_or(0, |&idx| self.services[idx].cpu)
    }

    pub(super) fn service_cpu_color(&self, visible_idx: u32) -> ColorToken {
        let cpu = self.service_cpu(visible_idx);
        if cpu >= 90 {
            ColorToken::Error
        } else if cpu >= 80 {
            ColorToken::Tertiary
        } else {
            ColorToken::OnSurface
        }
    }

    pub(super) fn service_p99(&self, visible_idx: u32) -> u16 {
        self.service_order
            .get(visible_idx as usize)
            .map_or(0, |&idx| self.services[idx].p99_ms)
    }

    pub(super) fn metric_value_color(&self, slot: u8) -> ColorToken {
        match (self.inspected, slot) {
            (InspectedTarget::Service(idx), 0) => {
                let cpu = self.services[idx].cpu;
                if cpu >= 90 {
                    ColorToken::Error
                } else if cpu >= 80 {
                    ColorToken::Tertiary
                } else {
                    ColorToken::OnSurface
                }
            }
            (InspectedTarget::Service(idx), 1) => {
                if self.services[idx].p99_ms >= 80 {
                    ColorToken::Error
                } else if self.services[idx].p99_ms >= 40 {
                    ColorToken::Tertiary
                } else {
                    ColorToken::OnSurface
                }
            }
            (InspectedTarget::Cluster(_), 1) => {
                if self.metric_display(1).value > 0 {
                    ColorToken::Tertiary
                } else {
                    ColorToken::Success
                }
            }
            _ => ColorToken::OnSurface,
        }
    }

    pub(super) fn fleet_counts(&self) -> FleetCounts {
        let mut healthy = 0u32;
        let mut alerts = 0u32;
        for live in &self.services {
            match live.health {
                ServiceHealth::Run => healthy += 1,
                ServiceHealth::Warn | ServiceHealth::Degraded => alerts += 1,
                ServiceHealth::Muted | ServiceHealth::Idle => {}
            }
        }
        FleetCounts { healthy, alerts }
    }

    pub(super) fn last_note_preview(&self) -> Cow<'static, str> {
        if self.last_note_text.is_empty() {
            Cow::Borrowed("")
        } else {
            Cow::Owned(self.last_note_text.clone())
        }
    }

    pub(super) fn table_title_display(&self) -> TableTitleDisplay {
        TableTitleDisplay {
            region: self.region_filter,
            health: self.health_filter,
            count: self.service_count,
        }
    }

    pub(super) fn metric_label(&self, slot: u8) -> Cow<'static, str> {
        match (self.inspected, slot) {
            (InspectedTarget::Service(_), 0) => Cow::Borrowed("CPU"),
            (InspectedTarget::Service(_), 1) => Cow::Borrowed("P99"),
            (InspectedTarget::Service(_), _) => Cow::Borrowed("RPS"),
            (InspectedTarget::Cluster(_), 0) => Cow::Borrowed("Nodes"),
            (InspectedTarget::Cluster(_), 1) => Cow::Borrowed("Alerts"),
            (InspectedTarget::Cluster(_), _) => Cow::Borrowed("Avg CPU"),
        }
    }

    pub(super) fn metric_display(&self, slot: u8) -> MetricDisplay {
        match self.inspected {
            InspectedTarget::Service(idx) => {
                let live = self.services[idx];
                match slot {
                    0 => MetricDisplay {
                        value: u32::from(live.cpu),
                        kind: MetricKind::Percent,
                    },
                    1 => MetricDisplay {
                        value: u32::from(live.p99_ms),
                        kind: MetricKind::Millis,
                    },
                    _ => MetricDisplay {
                        value: u32::from(live.rps),
                        kind: MetricKind::Rps,
                    },
                }
            }
            InspectedTarget::Cluster(id) => {
                let region_match = match TREE_NODES.get(id.0 as usize).copied() {
                    Some(TreeNodeKind::Cluster { region, .. }) => region,
                    _ => None,
                };
                let mut total = 0u32;
                let mut alerts = 0u32;
                let mut cpu_sum = 0u32;
                for (spec, live) in SERVICE_SPECS.iter().zip(self.services.iter()) {
                    if region_match.is_some_and(|r| spec.region != r) {
                        continue;
                    }
                    total += 1;
                    cpu_sum += u32::from(live.cpu);
                    if matches!(live.health, ServiceHealth::Warn | ServiceHealth::Degraded) {
                        alerts += 1;
                    }
                }
                let avg_cpu = cpu_sum.checked_div(total).unwrap_or(0);
                match slot {
                    0 => MetricDisplay {
                        value: total,
                        kind: MetricKind::Count,
                    },
                    1 => MetricDisplay {
                        value: alerts,
                        kind: MetricKind::Count,
                    },
                    _ => MetricDisplay {
                        value: avg_cpu,
                        kind: MetricKind::Percent,
                    },
                }
            }
        }
    }

    pub(super) fn inspector_title(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self.inspected {
            InspectedTarget::Service(idx) => SERVICE_SPECS[idx].name,
            InspectedTarget::Cluster(id) => tree_node_label(id),
        })
    }

    pub(super) fn inspector_subtitle_display(&self) -> InspectorSubDisplay {
        InspectorSubDisplay {
            target: self.inspected,
        }
    }

    pub(super) fn inspector_badge(&self) -> (Cow<'static, str>, ColorToken) {
        match self.inspected {
            InspectedTarget::Service(idx) => {
                let h = self.services[idx].health;
                (Cow::Borrowed(h.label()), h.color())
            }
            InspectedTarget::Cluster(_) => (Cow::Borrowed("CLUSTER"), ColorToken::Primary),
        }
    }

    pub(super) fn has_active_filter(&self) -> bool {
        self.region_filter.is_some() || self.health_filter != HealthFilter::All
    }
}
