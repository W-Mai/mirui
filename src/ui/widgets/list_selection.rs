use alloc::vec::Vec;

use crate::core::model::ModelItemId;
use crate::ecs::{Entity, World};
use crate::input::event::contract::Event;
use crate::input::event::focus::Focusable;
use crate::input::event::gesture::Tap;
use crate::input::event::input::{
    KEY_END, KEY_HOME, KEY_LEFT, KEY_RETURN, KEY_RIGHT, Key, PhysicalKey,
};
use crate::input::event::scroll::{
    ScrollAxis, ScrollBounds, ScrollConfig, ScrollOffset, ScrollTarget,
};
use crate::types::Fixed;
use crate::ui::widgets::lazy_list::{CellItem, CellPool, LazyList, ListItems};
use crate::ui::widgets::table::Table;
use crate::ui::{ComputedRect, Parent, Style};

const DOUBLE_TAP_WINDOW_MS: u32 = 350;

/// Stable row identity used by [`ListSelection`].
///
/// Uses [`ModelItemId`] for `ModelList` / `ModelMap` sources so inserting or
/// deleting rows above the cursor never shifts selection onto another item, and
/// falls back to [`Self::Index`] for generated `Count` lists.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListKey {
    Index(u32),
    Item(ModelItemId),
}

/// Single-row or multi-row selection mode for [`ListSelection`].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    #[default]
    Single,
    Multi,
}

#[mirui::native(event, name = "ListActiveChanged")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveChanged {
    pub key: Option<ListKey>,
    pub index: Option<u32>,
}

impl Event for ActiveChanged {
    type Route = crate::input::event::contract::EntityNotification;
    type Source = crate::input::event::contract::EntitySource;
    type Options = ();
}

#[mirui::native(event, name = "ListSelectionChanged")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionChanged {
    pub count: usize,
}

impl Event for SelectionChanged {
    type Route = crate::input::event::contract::EntityNotification;
    type Source = crate::input::event::contract::EntitySource;
    type Options = ();
}

#[mirui::native(event, name = "ListActivated")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activated {
    pub key: ListKey,
    pub index: u32,
}

impl Event for Activated {
    type Route = crate::input::event::contract::EntityNotification;
    type Source = crate::input::event::contract::EntitySource;
    type Options = ();
}

impl crate::api::ApiEventHost for ListSelection {
    const NAME: &'static str = "ListSelection";
}

impl ListSelection {
    #[allow(non_upper_case_globals)]
    pub const ActiveChanged: crate::input::event::contract::EventKey<ActiveChanged> =
        ActiveChanged::EVENT;
    #[allow(non_upper_case_globals)]
    pub const SelectionChanged: crate::input::event::contract::EventKey<SelectionChanged> =
        SelectionChanged::EVENT;
    #[allow(non_upper_case_globals)]
    pub const Activated: crate::input::event::contract::EventKey<Activated> = Activated::EVENT;
}

/// Event selectors allowing `on ListActiveChanged` / `on ListSelectionChanged` /
/// `on ListActivated` (and short `on ActiveChanged` / `on Activated`) directly on
/// any [`LazyList`] or [`Table`] with an attached [`ListSelection`].
#[allow(non_upper_case_globals)]
pub trait ListSelectionSelectors: crate::ecs::Component {
    const ListActiveChanged: crate::input::event::contract::EventKey<ActiveChanged> =
        ActiveChanged::EVENT;
    const ListSelectionChanged: crate::input::event::contract::EventKey<SelectionChanged> =
        SelectionChanged::EVENT;
    const ListActivated: crate::input::event::contract::EventKey<Activated> = Activated::EVENT;
    const ActiveChanged: crate::input::event::contract::EventKey<ActiveChanged> =
        ActiveChanged::EVENT;
    const Activated: crate::input::event::contract::EventKey<Activated> = Activated::EVENT;
}

impl<T: crate::ecs::Component> ListSelectionSelectors for T {}

/// Attached keyboard and pointer selection capability for [`LazyList`] and [`Table`].
///
/// Mount directly on any virtualized list or table:
/// `LazyList (...) [Focusable, ListSelection::single(), Scrollbar::vertical()]`.
///
/// Selection state propagates to recycled cells via O(1) targeted slot updates on
/// [`ListItem::is_active`](super::ListItem::is_active) and
/// [`ListItem::is_selected`](super::ListItem::is_selected) without recreating cells.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListSelection {
    pub mode: SelectionMode,
    pub active: Option<ListKey>,
    pub anchor: Option<ListKey>,
    pub wrap: bool,
    pub pointer_select: bool,
    /// Lazily allocated only when `mode == SelectionMode::Multi` has selected keys.
    selected: Option<Vec<ListKey>>,
    last_tap: Option<(ListKey, u32)>,
}

#[mirui::native]
impl Default for ListSelection {
    fn default() -> Self {
        Self::single()
    }
}

impl ListSelection {
    pub const fn single() -> Self {
        Self {
            mode: SelectionMode::Single,
            active: None,
            anchor: None,
            wrap: false,
            pointer_select: true,
            selected: None,
            last_tap: None,
        }
    }

    pub const fn multi() -> Self {
        Self {
            mode: SelectionMode::Multi,
            active: None,
            anchor: None,
            wrap: false,
            pointer_select: true,
            selected: None,
            last_tap: None,
        }
    }

    pub const fn with_mode(mut self, mode: SelectionMode) -> Self {
        self.mode = mode;
        self
    }

    pub const fn with_active(mut self, active: Option<ListKey>) -> Self {
        self.active = active;
        self.anchor = active;
        self
    }

    pub const fn with_wrap(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }

    pub const fn with_pointer_select(mut self, enabled: bool) -> Self {
        self.pointer_select = enabled;
        self
    }

    #[inline]
    pub const fn active(&self) -> Option<ListKey> {
        self.active
    }

    #[inline]
    pub fn is_active(&self, key: ListKey) -> bool {
        self.active == Some(key)
    }

    #[inline]
    pub fn is_selected(&self, key: ListKey) -> bool {
        match self.mode {
            SelectionMode::Single => self.active == Some(key),
            SelectionMode::Multi => self.selected.as_deref().is_some_and(|v| v.contains(&key)),
        }
    }

    #[inline]
    pub fn selected_count(&self) -> usize {
        match self.mode {
            SelectionMode::Single => usize::from(self.active.is_some()),
            SelectionMode::Multi => self.selected.as_deref().map_or(0, <[ListKey]>::len),
        }
    }

    #[inline]
    pub fn selected_keys(&self) -> &[ListKey] {
        match self.mode {
            SelectionMode::Single => self.active.as_slice(),
            SelectionMode::Multi => self.selected.as_deref().unwrap_or(&[]),
        }
    }

    pub fn set_active(&mut self, key: Option<ListKey>) -> bool {
        if self.active == key {
            return false;
        }
        self.active = key;
        if self.anchor.is_none() || self.mode == SelectionMode::Single {
            self.anchor = key;
        }
        true
    }

    pub fn toggle_selected(&mut self, key: ListKey) -> bool {
        match self.mode {
            SelectionMode::Single => {
                if self.active == Some(key) {
                    return false;
                }
                self.active = Some(key);
                self.anchor = Some(key);
                true
            }
            SelectionMode::Multi => {
                let list = self.selected.get_or_insert_with(Vec::new);
                if let Some(pos) = list.iter().position(|&k| k == key) {
                    list.swap_remove(pos);
                } else {
                    list.push(key);
                }
                true
            }
        }
    }

    pub fn select_range(&mut self, keys: impl Iterator<Item = ListKey>) -> bool {
        if self.mode != SelectionMode::Multi {
            return false;
        }
        let list = self.selected.get_or_insert_with(Vec::new);
        let old_len = list.len();
        let mut new_count = 0usize;
        let mut all_present = true;
        // Append deduplicated new keys after the old slice to detect exact set equality
        // without allocating an auxiliary buffer, then rotate into place if changed.
        for key in keys {
            if !list[old_len..].contains(&key) {
                if !list[..old_len].contains(&key) {
                    all_present = false;
                }
                list.push(key);
                new_count += 1;
            }
        }
        let changed = !all_present || new_count != old_len;
        if changed {
            list.drain(..old_len);
        } else {
            list.truncate(old_len);
        }
        changed
    }

    pub fn clear_selection(&mut self) -> bool {
        match self.mode {
            SelectionMode::Single => {
                let changed = self.active.is_some();
                self.active = None;
                self.anchor = None;
                changed
            }
            SelectionMode::Multi => {
                if let Some(list) = self.selected.as_mut() {
                    if !list.is_empty() {
                        list.clear();
                        return true;
                    }
                }
                false
            }
        }
    }
}

#[inline]
pub(crate) fn key_for_slot(index: u32, id: Option<ModelItemId>) -> ListKey {
    id.map_or(ListKey::Index(index), ListKey::Item)
}

#[inline]
pub(crate) fn key_for_index(items: &ListItems, index: u32) -> ListKey {
    key_for_slot(index, items.id(index))
}

pub(crate) fn resolve_key_index(items: &ListItems, count: u32, key: ListKey) -> Option<u32> {
    match key {
        ListKey::Item(id) => items.index(id).filter(|&i| i < count),
        ListKey::Index(i) if i < count => Some(i),
        ListKey::Index(_) => None,
    }
}

/// Compute `(is_active, is_selected)` for a single list slot.
pub(crate) fn slot_flags(
    world: &World,
    list: Entity,
    index: u32,
    id: Option<ModelItemId>,
) -> (bool, bool) {
    let Some(sel) = world.get::<ListSelection>(list) else {
        return (false, false);
    };
    let key = key_for_slot(index, id);
    (sel.is_active(key), sel.is_selected(key))
}

/// O(1) targeted synchronization of visible physical `CellPool` slots against `ListSelection`.
///
/// Only slots whose `(is_active, is_selected)` actually changed receive a model mutation,
/// leaving all other visible cells completely untouched.
pub(crate) fn sync_visible_slots(world: &World, list: Entity) {
    let Some(pool) = world.get::<CellPool>(list) else {
        return;
    };
    let sel = world.get::<ListSelection>(list);
    for slot in &pool.slots {
        let Some(index) = slot.index else {
            continue;
        };
        let Some(cell_item) = world.get::<CellItem>(slot.entity) else {
            continue;
        };
        let (want_active, want_selected) = match sel {
            Some(sel) => {
                let key = key_for_slot(index, cell_item.handle.id());
                (sel.is_active(key), sel.is_selected(key))
            }
            None => (false, false),
        };
        if cell_item.handle.is_active() != want_active
            || cell_item.handle.is_selected() != want_selected
        {
            cell_item.handle.set_selection(want_active, want_selected);
        }
    }
}

struct ListMeta<'a> {
    items: &'a ListItems,
    extent: Fixed,
    header_height: Fixed,
    horizontal: bool,
}

fn read_list_meta<'a>(
    list: Option<&'a LazyList>,
    table: Option<&'a Table>,
    config: Option<&ScrollConfig>,
    lh: Fixed,
) -> Option<ListMeta<'a>> {
    if let Some(table) = table {
        return Some(ListMeta {
            items: &table.items,
            extent: table.resolved_row_height(lh),
            header_height: table.resolved_header_height(lh),
            horizontal: false,
        });
    }
    let list = list?;
    let horizontal = config.is_some_and(|c| c.direction == ScrollAxis::Horizontal);
    Some(ListMeta {
        items: &list.items,
        extent: list.item_extent,
        header_height: Fixed::ZERO,
        horizontal,
    })
}

fn scroll_target_for(node: Entity, key: ListKey, index: u32) -> ScrollTarget {
    match key {
        ListKey::Item(id) => ScrollTarget::Item { list: node, id },
        ListKey::Index(_) => ScrollTarget::Index { list: node, index },
    }
}

fn schedule_sync(commands: &mut crate::ecs::commands::DeferredCommands<'_>, node: Entity) {
    commands.apply(node, (), |world, entity, ()| {
        sync_visible_slots(world, entity);
        Ok(())
    });
}

#[crate::event]
fn list_selection_key(
    node: entity!(),
    event: event!(Key),
    targets: query!(
        mut ListSelection,
        optional LazyList,
        optional Table,
        optional ScrollConfig,
        optional ScrollBounds
    ),
    parents: query!(Parent),
    styles: query!(Style),
    fonts: res!(optional crate::render::font::FontManager),
    commands: commands!(),
) -> bool {
    let Some((mut sel, list, table, config, bounds)) = targets.get(node) else {
        return false;
    };
    let lh = if table.is_some() {
        let parent_of = |e| parents.get(e).map(|p| p.0);
        let style_of = |e| styles.get(e);
        super::cell_helpers::resolve_inherited_event_line_height(
            node,
            &parent_of,
            &style_of,
            fonts.as_deref(),
        )
    } else {
        Fixed::from_int(16)
    };
    let Some(meta) = read_list_meta(list, table, config, lh) else {
        return false;
    };
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }

    // Primary-axis arrows belong to ListSelection; perpendicular arrows bubble
    // out so KeyboardFocusPlugin can move spatial focus between sibling panes.
    enum Action {
        Prev,
        Next,
        PagePrev,
        PageNext,
        First,
        Last,
        ToggleSelect,
        Activate,
    }
    let action = if meta.horizontal {
        match (event.physical, event.code) {
            (Some(PhysicalKey::ArrowLeft), _) | (_, KEY_LEFT) => Some(Action::Prev),
            (Some(PhysicalKey::ArrowRight), _) | (_, KEY_RIGHT) => Some(Action::Next),
            (Some(PhysicalKey::PageUp), _) => Some(Action::PagePrev),
            (Some(PhysicalKey::PageDown), _) => Some(Action::PageNext),
            (Some(PhysicalKey::Home), _) | (_, KEY_HOME) => Some(Action::First),
            (Some(PhysicalKey::End), _) | (_, KEY_END) => Some(Action::Last),
            (Some(PhysicalKey::Space), _) | (_, 0x20) => Some(Action::ToggleSelect),
            (Some(PhysicalKey::Enter), _) | (_, KEY_RETURN) => Some(Action::Activate),
            _ => None,
        }
    } else {
        match (event.physical, event.code) {
            (Some(PhysicalKey::ArrowUp), _) => Some(Action::Prev),
            (Some(PhysicalKey::ArrowDown), _) => Some(Action::Next),
            (Some(PhysicalKey::PageUp), _) => Some(Action::PagePrev),
            (Some(PhysicalKey::PageDown), _) => Some(Action::PageNext),
            (Some(PhysicalKey::Home), _) | (_, KEY_HOME) => Some(Action::First),
            (Some(PhysicalKey::End), _) | (_, KEY_END) => Some(Action::Last),
            (Some(PhysicalKey::Space), _) | (_, 0x20) => Some(Action::ToggleSelect),
            (Some(PhysicalKey::Enter), _) | (_, KEY_RETURN) => Some(Action::Activate),
            _ => None,
        }
    };
    let Some(action) = action else {
        return false;
    };
    if !event.pressed {
        return true;
    }

    let count = u32::try_from(meta.items.len()).unwrap_or(u32::MAX);
    if count == 0 {
        return true;
    }
    let current = sel
        .active
        .and_then(|key| resolve_key_index(meta.items, count, key));
    let viewport = bounds.map_or(Fixed::ZERO, |b| {
        if meta.horizontal {
            b.viewport_width
        } else {
            b.viewport_height
        }
    });
    let page = if meta.extent > Fixed::ZERO && viewport > Fixed::ZERO {
        (viewport / meta.extent).floor().to_int().max(1) as u32
    } else {
        1
    };

    match action {
        Action::ToggleSelect => {
            let idx = current.unwrap_or(0);
            let key = key_for_index(meta.items, idx);
            let active_changed = sel.set_active(Some(key));
            let sel_changed = sel.toggle_selected(key);
            if active_changed {
                commands.emit(
                    node,
                    ActiveChanged {
                        key: Some(key),
                        index: Some(idx),
                    },
                );
            }
            if sel_changed || active_changed {
                commands.emit(
                    node,
                    SelectionChanged {
                        count: sel.selected_count(),
                    },
                );
                schedule_sync(&mut commands, node);
            }
            true
        }
        Action::Activate => {
            if let Some(idx) = current {
                let key = key_for_index(meta.items, idx);
                commands.emit(node, Activated { key, index: idx });
            }
            true
        }
        move_action => {
            let last = count - 1;
            let next_idx = match move_action {
                Action::Prev => match current {
                    Some(0) if sel.wrap => last,
                    Some(i) => i.saturating_sub(1),
                    None => last,
                },
                Action::Next => match current {
                    Some(i) if i >= last && sel.wrap => 0,
                    Some(i) => (i + 1).min(last),
                    None => 0,
                },
                Action::PagePrev => current.map_or(0, |i| i.saturating_sub(page)),
                Action::PageNext => current.map_or(0, |i| (i.saturating_add(page)).min(last)),
                Action::First => 0,
                Action::Last => last,
                Action::ToggleSelect | Action::Activate => unreachable!(),
            };
            let next_key = key_for_index(meta.items, next_idx);
            let prev_active = sel.active;
            sel.active = Some(next_key);
            if !mods.shift || sel.anchor.is_none() || sel.mode == SelectionMode::Single {
                sel.anchor = Some(next_key);
            }

            let mut selection_changed = false;
            if sel.mode == SelectionMode::Multi && mods.shift {
                let anchor_idx = sel
                    .anchor
                    .and_then(|k| resolve_key_index(meta.items, count, k))
                    .unwrap_or(next_idx);
                let lo = anchor_idx.min(next_idx);
                let hi = anchor_idx.max(next_idx);
                selection_changed =
                    sel.select_range((lo..=hi).map(|i| key_for_index(meta.items, i)));
            } else if sel.mode == SelectionMode::Single && prev_active != Some(next_key) {
                selection_changed = true;
            }

            if prev_active != Some(next_key) {
                commands.emit(
                    node,
                    ActiveChanged {
                        key: Some(next_key),
                        index: Some(next_idx),
                    },
                );
            }
            if selection_changed {
                commands.emit(
                    node,
                    SelectionChanged {
                        count: sel.selected_count(),
                    },
                );
            }
            if prev_active != Some(next_key) || selection_changed {
                schedule_sync(&mut commands, node);
            }
            commands.scroll_into(scroll_target_for(node, next_key, next_idx));
            true
        }
    }
}

#[crate::event]
fn list_selection_tap(
    node: entity!(),
    input: event!(Tap),
    targets: query!(
        mut ListSelection,
        ComputedRect,
        optional LazyList,
        optional Table,
        optional ScrollConfig,
        optional Focusable
    ),
    parents: query!(Parent),
    styles: query!(Style),
    scrolls: query!(ScrollOffset),
    clock: res!(optional crate::ecs::time::MonoClock),
    fonts: res!(optional crate::render::font::FontManager),
    commands: commands!(),
) -> bool {
    let Some((mut sel, rect, list, table, config, focusable)) = targets.get(node) else {
        return false;
    };
    if !sel.pointer_select {
        return false;
    }
    let parent_of = |e| parents.get(e).map(|p| p.0);
    let style_of = |e| styles.get(e);
    let scroll_of = |e| scrolls.get(e).copied();
    let style = style_of(node);
    let lh = if table.is_some() {
        super::cell_helpers::resolve_inherited_event_line_height(
            node,
            &parent_of,
            &style_of,
            fonts.as_deref(),
        )
    } else {
        Fixed::from_int(16)
    };
    let Some(meta) = read_list_meta(list, table, config, lh) else {
        return false;
    };
    if meta.extent <= Fixed::ZERO {
        return false;
    }
    let count = u32::try_from(meta.items.len()).unwrap_or(u32::MAX);
    if count == 0 {
        return false;
    }
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let offset = scroll_of(node).unwrap_or_default();
    let (raw_local_x, raw_local_y) = super::cell_helpers::tap_local_point(
        node, rect.0, input.x, input.y, &parent_of, &scroll_of,
    );
    let local_x = raw_local_x - bw;
    let local_y = raw_local_y - bw;
    if !meta.horizontal && local_y < meta.header_height {
        return false;
    }
    let axis_pos = if meta.horizontal {
        local_x + offset.x
    } else {
        (local_y - meta.header_height) + offset.y
    };
    if axis_pos < Fixed::ZERO {
        return false;
    }
    let idx = (axis_pos / meta.extent).floor().to_int();
    if idx < 0 || (idx as u32) >= count {
        return false;
    }
    let idx = idx as u32;
    let key = key_for_index(meta.items, idx);
    let now_ms = clock
        .as_deref()
        .map_or(0, crate::ecs::time::MonoClock::now_ms);
    let is_double_tap = sel.last_tap.is_some_and(|(prev_key, prev_ms)| {
        prev_key == key && now_ms.wrapping_sub(prev_ms) <= DOUBLE_TAP_WINDOW_MS
    });
    if is_double_tap {
        sel.last_tap = None;
    } else {
        sel.last_tap = Some((key, now_ms));
    }

    let prev_active = sel.active;
    let active_changed = sel.set_active(Some(key));
    let sel_changed = match sel.mode {
        SelectionMode::Single => prev_active != Some(key),
        SelectionMode::Multi => sel.toggle_selected(key),
    };
    if focusable.is_some() {
        commands.focus(node);
    }
    if active_changed {
        commands.emit(
            node,
            ActiveChanged {
                key: Some(key),
                index: Some(idx),
            },
        );
    }
    if sel_changed {
        commands.emit(
            node,
            SelectionChanged {
                count: sel.selected_count(),
            },
        );
    }
    if is_double_tap {
        commands.emit(node, Activated { key, index: idx });
    }
    if active_changed || sel_changed {
        schedule_sync(&mut commands, node);
    }
    true
}

#[crate::view(
    component = ListSelection,
    name = "ListSelection",
    input = (list_selection_key::callback(), list_selection_tap::callback())
)]
fn list_selection_view() {}

pub(crate) use list_selection_view::declaration as view_declaration;
pub use list_selection_view::view;
