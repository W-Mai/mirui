//! A workbench can have native views in more than one app. The session owns the
//! fleet and its clock. Models, text editors and input focus stay with their app.

use alloc::rc::Rc;
use alloc::string::String;
use core::cell::RefCell;

use super::super::data::{
    HealthFilter, NoteInputMarker, Region, SERVICE_COUNT, ServiceLive, ServiceTableMarker,
    TreeExplorerMarker,
};
use super::super::events::current_ms;
use super::{WorkbenchClock, WorkbenchDemoState};
use crate::ecs::{DeltaTimeMs, MonoClock};
use crate::prelude::*;
use crate::ui::widgets::{TextDocument, TextEditing};

/// One live operations session, shared only by the views mounted through it.
pub struct WorkbenchSession(Rc<RefCell<Workspace>>);

struct Workspace {
    data: WorkbenchDemoState,
    clock: WorkbenchClock,
    table: Selection,
    draft: String,
    draft_version: u64,
}

impl Default for WorkbenchSession {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkbenchSession {
    /// Create an isolated fleet. Only apps mounted on this session share changes.
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(Workspace {
            data: WorkbenchDemoState::new(0),
            clock: WorkbenchClock::default(),
            table: Selection::default(),
            draft: String::new(),
            draft_version: 0,
        })))
    }

    pub(in super::super) fn view(&self) -> SessionView {
        SessionView {
            shared: self.0.clone(),
            last: None,
            services: self.0.borrow().data.services,
            table: Selection::default(),
            draft_revision: None,
            draft_version: 0,
        }
    }
}

// Each view compares against what it last presented, not the other app's
// current values. An idle view must never write a stale selection back.
pub(in super::super) struct SessionView {
    shared: Rc<RefCell<Workspace>>,
    last: Option<Revision>,
    services: [ServiceLive; SERVICE_COUNT],
    table: Selection,
    draft_revision: Option<u64>,
    draft_version: u64,
}

struct Revision {
    tree: u32,
    active: u32,
    inspected: super::InspectedTarget,
    services: u32,
    sort: (usize, bool),
    region: Option<Region>,
    health: HealthFilter,
    streaming: bool,
    notes: u32,
    toasts: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    active: Option<ListKey>,
    anchor: Option<ListKey>,
    rows: u64,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            active: Some(ListKey::Index(0)),
            anchor: Some(ListKey::Index(0)),
            rows: 0,
        }
    }
}

impl Selection {
    fn read(list: &ListSelection) -> Self {
        let mut rows = 0;
        for &key in list.selected_keys() {
            if let ListKey::Index(row) = key
                && row < SERVICE_COUNT as u32
            {
                rows |= 1_u64 << row;
            }
        }
        Self {
            active: list.active(),
            anchor: list.anchor,
            rows,
        }
    }

    // A restart or mute can move a row even though the user didn't change
    // the sort. Follow service IDs across the new order and drop hidden rows.
    fn reorder(&mut self, old: &[usize], new: &[usize]) {
        const _: () = assert!(SERVICE_COUNT <= u64::BITS as usize);
        let mut positions = [None; SERVICE_COUNT];
        for (row, &id) in new.iter().enumerate() {
            positions[id] = Some(ListKey::Index(row as u32));
        }
        let remap = |key| match key {
            ListKey::Index(row) => old.get(row as usize).and_then(|&id| positions[id]),
            _ => None,
        };
        self.active = self.active.and_then(remap);
        self.anchor = self.anchor.and_then(remap);
        let mut selected = 0;
        while self.rows != 0 {
            let row = self.rows.trailing_zeros();
            self.rows &= self.rows - 1;
            if let Some(ListKey::Index(next)) = remap(ListKey::Index(row)) {
                selected |= 1_u64 << next;
            }
        }
        self.rows = selected;
    }

    fn apply(self, list: &mut ListSelection, previous: Self) {
        list.set_active(self.active);
        list.anchor = self.anchor;
        let mut changed = self.rows ^ previous.rows;
        while changed != 0 {
            list.toggle_selected(ListKey::Index(changed.trailing_zeros()));
            changed &= changed - 1;
        }
    }
}

impl Workspace {
    // A frame can arrive after another view has advanced the clock. Apply
    // edits relative to that view's last frame, preserving newer samples.
    fn edit_services(
        &mut self,
        local: &WorkbenchDemoState,
        last: &Revision,
        services: &[ServiceLive; SERVICE_COUNT],
    ) {
        let data = &mut self.data;
        if (local.sort_col, local.sort_desc) != last.sort {
            data.sort_col = local.sort_col;
            data.sort_desc = local.sort_desc;
        }
        if local.region_filter != last.region {
            data.region_filter = local.region_filter;
        }
        if local.health_filter != last.health {
            data.health_filter = local.health_filter;
        }
        for (idx, previous) in services.iter().enumerate() {
            if local.services[idx] != *previous {
                data.services[idx] = local.services[idx];
            }
        }
        let mut previous = [0; SERVICE_COUNT];
        let previous = &mut previous[..data.service_order.len()];
        previous.copy_from_slice(&data.service_order);
        data.rebuild_services();
        self.table.reorder(previous, &data.service_order);
        data.inspector_rev = data.inspector_rev.wrapping_add(1);
    }

    fn accept(&mut self, local: &WorkbenchDemoState, last: &Revision) {
        let data = &mut self.data;
        if local.streaming != last.streaming {
            data.streaming = local.streaming;
        }
        if local.active_tree_row != last.active {
            data.active_tree_row = local.active_tree_row;
        }
        if local.tree_rev != last.tree {
            data.tree_expanded = local.tree_expanded;
            data.rebuild_tree();
        }
        if local.inspected != last.inspected {
            data.inspected = local.inspected;
            data.inspector_rev = data.inspector_rev.wrapping_add(1);
        }
        if local.note_count != last.notes {
            data.note_count = data
                .note_count
                .wrapping_add(local.note_count.wrapping_sub(last.notes));
            data.last_note_text.clone_from(&local.last_note_text);
            data.inspector_rev = data.inspector_rev.wrapping_add(1);
        }
        if local.toast_rev != last.toasts {
            data.toasts.clone_from(&local.toasts);
            data.toast_count = local.toast_count;
            data.toast_cycle = local.toast_cycle;
            data.toast_rev = data.toast_rev.wrapping_add(1);
        }
    }

    fn advance(&mut self, now_ms: u32) {
        self.data.expire_toasts(now_ms);
        if self.clock.sample_due(now_ms, self.data.streaming) {
            self.data.tick_telemetry();
        }
    }
}

impl SessionView {
    pub(super) fn synchronize(&mut self, local: &mut WorkbenchDemoState, now_ms: u32) {
        let mut session = self.shared.borrow_mut();
        if let Some(last) = &self.last {
            session.accept(local, last);
            if local.service_rev != last.services {
                session.edit_services(local, last, &self.services);
            }
        }
        session.advance(now_ms);
        let data = &session.data;
        local.streaming = data.streaming;
        if local.tree_expanded != data.tree_expanded {
            local.tree_expanded = data.tree_expanded;
            local.rebuild_tree();
        }
        local.active_tree_row = data.active_tree_row;
        local.inspected = data.inspected;
        local.inspector_rev = data.inspector_rev;
        if self
            .last
            .as_ref()
            .is_none_or(|last| last.services != data.service_rev)
        {
            local.sort_col = data.sort_col;
            local.sort_desc = data.sort_desc;
            local.region_filter = data.region_filter;
            local.health_filter = data.health_filter;
            local.services = data.services;
            self.services = data.services;
            local.service_order.clone_from(&data.service_order);
            local.service_count = data.service_count;
            local.service_rev = data.service_rev;
        }
        if local.note_count != data.note_count {
            local.note_count = data.note_count;
            local.last_note_text.clone_from(&data.last_note_text);
        }
        // The terminal's notifications can be behind the canvas in split
        // mode. Copy the bounded queue only on an action or an expiry.
        if local.toast_rev != data.toast_rev {
            local.toasts.clone_from(&data.toasts);
            local.toast_count = data.toast_count;
            local.toast_cycle = data.toast_cycle;
            local.toast_rev = data.toast_rev;
        }
        self.last = Some(Revision {
            tree: local.tree_rev,
            active: local.active_tree_row,
            inspected: local.inspected,
            services: local.service_rev,
            sort: (local.sort_col, local.sort_desc),
            region: local.region_filter,
            health: local.health_filter,
            streaming: local.streaming,
            notes: local.note_count,
            toasts: local.toast_rev,
        });
    }

    fn table(&mut self, list: &mut ListSelection) {
        let local = Selection::read(list);
        let mut shared = self.shared.borrow_mut();
        if local != self.table {
            shared.table = local;
        } else if local != shared.table {
            shared.table.apply(list, local);
        }
        self.table = shared.table;
    }

    fn draft(&mut self, editor: &mut TextEditing, revision: u64) {
        let mut shared = self.shared.borrow_mut();
        if self.draft_revision.is_some_and(|last| last != revision) {
            editor.read_str(|s| {
                shared.draft.clear();
                shared.draft.push_str(s);
            });
            shared.draft_version = shared.draft_version.wrapping_add(1);
        } else if self.draft_version != shared.draft_version {
            let _ = editor.set_text(&shared.draft);
        }
        self.draft_version = shared.draft_version;
    }
}

// Input has already been dispatched. Settle the native list controls before
// the lazy-list system recycles rows for this frame.
#[crate::system(order = SimInput)]
pub(in super::super) fn sync_workbench(
    state: model!(WorkbenchDemoState),
    note: model!(TextDocument),
    view: res!(mut SessionView),
    clock: res!(optional MonoClock),
    dt: res!(optional DeltaTimeMs),
    tick: res!(mut WorkbenchClock),
    lists: query!(mut ListSelection, optional TreeExplorerMarker, optional ServiceTableMarker),
    notes: query!(mut TextEditing; with NoteInputMarker;),
) {
    tick.fallback_ms = tick
        .fallback_ms
        .wrapping_add(u32::from(dt.map_or(16, |d| d.0)));
    let now = current_ms(clock.as_deref(), Some(&tick));
    state.synchronize(&mut view, now);
    for (mut list, tree, table) in lists {
        if tree.is_some() {
            list.set_active(Some(ListKey::Index(state.active_tree_row())));
        } else if table.is_some() {
            view.table(&mut list);
            state.set_selected_count(list.selected_count());
        }
    }
    for mut editor in notes {
        view.draft(&mut editor, note.revision());
        view.draft_revision = Some(note.revision());
    }
}
