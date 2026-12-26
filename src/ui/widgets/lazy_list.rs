use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::ecs::{Entity, World};
use crate::input::event::contract::{Event, EventKey, WidgetConstruction, WidgetSource};
use crate::input::event::runtime::ConstructionProvider;
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::types::{Dimension, Fixed};
use crate::ui::dirty::Dirty;
use crate::ui::{ComputedRect, Hidden, Style};

pub(crate) mod geometry;
pub(crate) mod item;
pub(crate) mod items;
use geometry::ItemGeometry;
pub(crate) use item::CellItem;
pub use item::{ItemHandle, ListItem};
pub use items::ListItems;

/// A virtual list whose cells are created on demand and retained across scrolling.
///
/// `item_extent` is the cell size along `ScrollConfig.direction` (vertical by default). Supply one `on CreateCell` callback and bind cell properties to `event.item.index()`.
#[mirui::native(component)]
#[crate::component(requires(ScrollConfig, CellPool))]
#[derive(Clone)]
pub struct LazyList {
    pub items: ListItems,
    pub item_extent: Fixed,
    /// First data index in the visible interval.
    pub visible_start: u32,
}

#[mirui::native]
impl Default for LazyList {
    fn default() -> Self {
        Self {
            items: ListItems::default(),
            item_extent: Fixed::ZERO,
            visible_start: 0,
        }
    }
}

#[mirui::native]
impl LazyList {
    #[native(skip)]
    #[allow(non_upper_case_globals)]
    pub const CreateCell: EventKey<CreateCell> = CreateCell::EVENT;

    pub fn new(items: impl Into<ListItems>, item_extent: impl Into<Fixed>) -> Self {
        Self {
            items: items.into(),
            item_extent: item_extent.into(),
            visible_start: 0,
        }
    }
}

impl crate::api::ApiEventHost for LazyList {
    const NAME: &'static str = "LazyList";
}

/// Construct one retained cell and return its new root entity.
///
/// Called only when the physical pool grows. Clone `item` into reactive properties and input callbacks; scrolling updates its observed index without repeating construction.
#[mirui::native(event(no_emit))]
#[derive(Clone)]
pub struct CreateCell {
    pub item: ItemHandle,
}

impl Event for CreateCell {
    type Route = WidgetConstruction;
    type Source = WidgetSource<LazyList>;
    type Options = ();
}

#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub(crate) entity: Entity,
    pub(crate) index: Option<u32>,
}
struct ListBinding {
    items: ListItems,
    provider: Option<ConstructionProvider<CreateCell>>,
    _subscription: Option<crate::core::model::ModelSubscription>,
}

pub(crate) struct ScrollItem {
    items: ListItems,
    provider: Option<ConstructionProvider<CreateCell>>,
    table_provider: Option<ConstructionProvider<super::table::CreateRow>>,
    is_table: bool,
    key: ScrollKey,
}

enum ScrollKey {
    Index(u32),
    Item(crate::core::model::ModelItemId),
}

impl ScrollItem {
    pub(crate) fn from_index(world: &World, list: Entity, index: u32) -> Option<Self> {
        if let Some(table) = world.get::<super::table::Table>(list) {
            if index >= table.items.count(world).ok()? {
                return None;
            }
            return Some(Self {
                items: table.items.clone(),
                provider: None,
                table_provider: world
                    .get::<ConstructionProvider<super::table::CreateRow>>(list)
                    .cloned(),
                is_table: true,
                key: table
                    .items
                    .id(index)
                    .map_or(ScrollKey::Index(index), ScrollKey::Item),
            });
        }
        let items = &world.get::<LazyList>(list)?.items;
        if index >= items.count(world).ok()? {
            return None;
        }
        Some(Self {
            items: items.clone(),
            provider: world.get::<ConstructionProvider<CreateCell>>(list).cloned(),
            table_provider: None,
            is_table: false,
            key: items
                .id(index)
                .map_or(ScrollKey::Index(index), ScrollKey::Item),
        })
    }

    pub(crate) fn from_id(
        world: &World,
        list: Entity,
        id: crate::core::model::ModelItemId,
    ) -> Option<Self> {
        if let Some(table) = world.get::<super::table::Table>(list) {
            table.items.count(world).ok()?;
            let index = table.items.index(id)?;
            return Self::from_index(world, list, index);
        }
        let items = &world.get::<LazyList>(list)?.items;
        items.count(world).ok()?;
        let index = items.index(id)?;
        Self::from_index(world, list, index)
    }

    pub(crate) fn rect(&self, world: &World, entity: Entity) -> Option<crate::types::Rect> {
        if self.is_table {
            let table = world.get::<super::table::Table>(entity)?;
            if !self.items.same_source(&table.items)
                || !super::table::same_row_provider(
                    self.table_provider.as_ref(),
                    world.get::<ConstructionProvider<super::table::CreateRow>>(entity),
                )
            {
                return None;
            }
            let count = table.items.count(world).ok()?;
            let index = match self.key {
                ScrollKey::Item(id) => table.items.index(id)?,
                ScrollKey::Index(index) if index < count => index,
                ScrollKey::Index(_) => return None,
            };
            let style = world.get::<Style>(entity);
            let bw = style.map_or(Fixed::ZERO, Style::border_inset);
            let lh = style.map_or(Fixed::from_int(16), |s| {
                crate::ui::render_system::resolve_inherited_line_height(world, entity, s)
            });
            let row_h = table.resolved_row_height(lh);
            let geometry = ItemGeometry::new(count, row_h)?;
            let rect = world.get::<ComputedRect>(entity)?.0;
            let viewport =
                crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect, style);
            let offset = *world.get::<ScrollOffset>(entity)?;
            return Some(crate::types::Rect::new(
                bw - offset.x,
                bw + geometry.position(index) - offset.y,
                viewport.w,
                row_h,
            ));
        }
        let list = world.get::<LazyList>(entity)?;
        if !binding_matches(
            world,
            entity,
            &self.items,
            &list.items,
            self.provider.as_ref(),
        ) {
            return None;
        }
        let count = list.items.count(world).ok()?;
        let index = match self.key {
            ScrollKey::Item(id) => list.items.index(id)?,
            ScrollKey::Index(index) if index < count => index,
            ScrollKey::Index(_) => return None,
        };
        let geometry = ItemGeometry::new(count, list.item_extent)?;
        let style = world.get::<Style>(entity);
        let bw = style.map_or(Fixed::ZERO, Style::border_inset);
        let rect = world.get::<ComputedRect>(entity)?.0;
        let viewport =
            crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect, style);
        let offset = *world.get::<ScrollOffset>(entity)?;
        Some(if horizontal(world, entity) {
            crate::types::Rect::new(
                bw + geometry.position(index) - offset.x,
                bw - offset.y,
                list.item_extent,
                viewport.h,
            )
        } else {
            crate::types::Rect::new(
                bw - offset.x,
                bw + geometry.position(index) - offset.y,
                viewport.w,
                list.item_extent,
            )
        })
    }
}
#[derive(Default)]
pub(crate) struct CellPool {
    pub(crate) slots: Vec<Slot>,
    binding: Option<ListBinding>,
}
impl crate::ecs::Component for CellPool {}
#[derive(Clone, Copy)]
struct PlannedSlot {
    slot: Slot,
    next: Option<u32>,
    alive: bool,
}
#[derive(Default)]
struct ListScratch {
    lists: Vec<Entity>,
    slots: Vec<PlannedSlot>,
    targets: Vec<usize>,
}
#[derive(Clone, Default)]
struct ListRuntime(Rc<RefCell<ListScratch>>);

fn horizontal(world: &World, entity: Entity) -> bool {
    world
        .get::<ScrollConfig>(entity)
        .is_some_and(|config| config.direction == ScrollAxis::Horizontal)
}

pub(crate) fn content_extent(world: &World, entity: Entity) -> Option<(bool, Fixed)> {
    let list = world.get::<LazyList>(entity)?;
    let count = list.items.count(world).unwrap_or(0);
    let extent = ItemGeometry::new(count, list.item_extent)
        .map_or(Fixed::ZERO, |geometry| geometry.position(count));
    Some((horizontal(world, entity), extent))
}

fn cell_is_valid(world: &World, cell: Entity) -> bool {
    world.get::<CellItem>(cell).is_some_and(|item| {
        world.get::<LazyList>(item.list).is_some_and(|list| {
            list.items.count(world).is_ok_and(|count| {
                item.handle.index() < count
                    && list.items.id(item.handle.index()) == item.handle.id()
                    && ItemGeometry::new(count, list.item_extent).is_some()
                    && world
                        .get::<CellPool>(item.list)
                        .and_then(|pool| pool.binding.as_ref())
                        .is_some_and(|binding| binding.matches(world, item.list, &list.items))
            })
        })
    })
}

fn same_provider(
    left: Option<&ConstructionProvider<CreateCell>>,
    right: Option<&ConstructionProvider<CreateCell>>,
) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.same_instance(right),
        (None, None) => true,
        _ => false,
    }
}

impl ListBinding {
    fn matches(&self, world: &World, entity: Entity, items: &ListItems) -> bool {
        binding_matches(world, entity, &self.items, items, self.provider.as_ref())
    }
}

fn binding_matches(
    world: &World,
    entity: Entity,
    previous: &ListItems,
    current: &ListItems,
    provider: Option<&ConstructionProvider<CreateCell>>,
) -> bool {
    previous.same_source(current)
        && same_provider(
            provider,
            world.get::<ConstructionProvider<CreateCell>>(entity),
        )
}

struct ListConfig {
    items: ListItems,
    count: u32,
    extent: Fixed,
    horizontal: bool,
    provider: Option<ConstructionProvider<CreateCell>>,
}

impl ListConfig {
    fn read(world: &World, entity: Entity) -> Option<Self> {
        let list = world.get::<LazyList>(entity)?;
        let count = match list.items.count(world) {
            Ok(count) => count,
            Err(error) => {
                crate::warn!("list source rejected: {}", error);
                return None;
            }
        };
        Some(Self {
            items: list.items.clone(),
            count,
            extent: list.item_extent,
            horizontal: horizontal(world, entity),
            provider: world
                .get::<ConstructionProvider<CreateCell>>(entity)
                .cloned(),
        })
    }

    fn matches(&self, world: &World, entity: Entity) -> bool {
        world.get::<LazyList>(entity).is_some_and(|list| {
            list.items == self.items
                && list.items.count(world).ok() == Some(self.count)
                && list.item_extent == self.extent
        }) && horizontal(world, entity) == self.horizontal
            && same_provider(
                self.provider.as_ref(),
                world.get::<ConstructionProvider<CreateCell>>(entity),
            )
    }
}

fn dispose_cells(world: &mut World, entity: Entity) {
    while let Some(slot) = world
        .get_mut::<CellPool>(entity)
        .and_then(|pool| pool.slots.pop())
    {
        crate::input::event::retire_subtree_interaction(world, slot.entity);
        crate::ui::despawn_subtree(world, slot.entity);
    }
    if let Some(pool) = world.get_mut::<CellPool>(entity) {
        pool.binding = None;
    }
}

fn prepare_binding(world: &mut World, entity: Entity, config: &ListConfig) -> bool {
    if world
        .get::<CellPool>(entity)
        .and_then(|pool| pool.binding.as_ref())
        .is_some_and(|binding| binding.matches(world, entity, &config.items))
    {
        return false;
    }
    let changed = world
        .get::<CellPool>(entity)
        .is_some_and(|pool| !pool.slots.is_empty());
    dispose_cells(world, entity);
    if !config.matches(world, entity) {
        return true;
    }
    let binding = ListBinding {
        _subscription: config.items.subscribe(world, entity),
        items: config.items.clone(),
        provider: config.provider.clone(),
    };
    if let Some(pool) = world.get_mut::<CellPool>(entity) {
        pool.binding = Some(binding);
    }
    changed
}

fn update_list(
    world: &mut World,
    entity: Entity,
    slots: &mut Vec<PlannedSlot>,
    targets: &mut Vec<usize>,
) -> bool {
    let Some(config) = ListConfig::read(world, entity) else {
        let changed = world
            .get::<CellPool>(entity)
            .is_some_and(|pool| !pool.slots.is_empty());
        dispose_cells(world, entity);
        return changed;
    };
    let mut changed = prepare_binding(world, entity, &config);
    if !config.matches(world, entity) {
        return true;
    }
    let (count, extent) = (config.count, config.extent);
    let geometry = ItemGeometry::new(count, extent)
        .unwrap_or_else(|| ItemGeometry::new(0, Fixed::ONE).expect("empty geometry"));
    let is_horizontal = config.horizontal;
    let style = world.get::<Style>(entity);
    let viewport_rect = world
        .get::<ComputedRect>(entity)
        .map_or(crate::types::Rect::ZERO, |rect| {
            crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect.0, style)
        });
    let (sb_r, sb_b) = crate::ui::widgets::scrollbar::gutter_insets_for(world, entity, style);
    let viewport = if viewport_rect.w <= Fixed::ZERO || viewport_rect.h <= Fixed::ZERO {
        Fixed::ZERO
    } else if is_horizontal {
        viewport_rect.w
    } else {
        viewport_rect.h
    };
    let offset = world
        .get::<ScrollOffset>(entity)
        .map_or(
            Fixed::ZERO,
            |offset| if is_horizontal { offset.x } else { offset.y },
        );
    let visible = geometry.visible(offset, viewport);
    let first = visible.start;
    let capacity = geometry.capacity(viewport);
    let retained = geometry.retained(visible, capacity);
    let Some(pool) = world.get::<CellPool>(entity) else {
        return false;
    };
    slots.clear();
    slots.extend(pool.slots.iter().map(|&slot| PlannedSlot {
        slot,
        next: None,
        alive: world.is_alive(slot.entity),
    }));
    targets.clear();
    targets.resize((retained.end - retained.start) as usize, usize::MAX);
    for (i, slot) in slots.iter_mut().enumerate() {
        if slot.alive
            && let Some(index) = slot.slot.index.filter(|index| retained.contains(index))
        {
            let target = &mut targets[(index - retained.start) as usize];
            if *target == usize::MAX {
                *target = i;
                slot.next = Some(index);
            }
        }
    }
    let mut free = 0;
    for (offset, target) in targets.iter_mut().enumerate() {
        if *target != usize::MAX {
            continue;
        }
        let index = retained.start + offset as u32;
        while free < slots.len() && (!slots[free].alive || slots[free].next.is_some()) {
            free += 1;
        }
        if free < slots.len() {
            slots[free].next = Some(index);
            *target = free;
            free += 1;
            continue;
        }
        let Some(provider) = &config.provider else {
            break;
        };
        let id = config.items.id(index);
        let (active, selected) = super::list_selection::slot_flags(world, entity, index, id);
        let item = CellItem::new(world, entity, index, id, active, selected);
        let request = CreateCell {
            item: item.handle.clone(),
        };
        let cell = provider.invoke(world, &request, entity);
        if !config.matches(world, entity) || config.items.id(index) != id {
            if let Some(cell) = cell {
                crate::ui::despawn_subtree(world, cell);
            }
            return true;
        }
        let Some(cell) = cell else {
            break;
        };
        world.insert(cell, item);
        world.reserve_component_storage::<Hidden>(
            cell.id,
            world.component_count(core::any::TypeId::of::<CellItem>()),
        );
        let gate = crate::ui::retained::RetainedEffects::new(world, cell_is_valid);
        world.insert(cell, gate);
        let slot = Slot {
            entity: cell,
            index: Some(index),
        };
        let plan = PlannedSlot {
            slot,
            next: Some(index),
            alive: true,
        };
        if let Some(dead) = slots.iter().position(|slot| !slot.alive) {
            world
                .get_mut::<CellPool>(entity)
                .expect("attached pool")
                .slots[dead] = slot;
            slots[dead] = plan;
            *target = dead;
        } else {
            world
                .get_mut::<CellPool>(entity)
                .expect("attached pool")
                .slots
                .push(slot);
            *target = slots.len();
            slots.push(plan);
        }
        free = slots.len();
        changed = true;
    }
    for (i, planned) in slots.iter().enumerate() {
        let cell = planned.slot.entity;
        if !planned.alive {
            continue;
        }
        let id = planned.next.and_then(|index| config.items.id(index));
        let rebound = planned.slot.index != planned.next
            || (planned.next.is_some()
                && world
                    .get::<CellItem>(cell)
                    .is_some_and(|item| item.handle.id() != id));
        if rebound {
            crate::input::event::retire_subtree_interaction(world, cell);
            if !world.is_alive(cell)
                || !config.matches(world, entity)
                || planned.next.and_then(|index| config.items.id(index)) != id
            {
                return true;
            }
            world
                .get_mut::<CellPool>(entity)
                .expect("attached pool")
                .slots[i]
                .index = planned.next;
            changed = true;
        }
        let Some(index) = planned.next else {
            if world
                .get::<crate::ui::retained::RetainedEffects>(cell)
                .is_some_and(|gate| gate.active)
                && let Some(gate) = world.get_mut::<crate::ui::retained::RetainedEffects>(cell)
            {
                gate.active = false;
            }
            if !world.has::<Hidden>(cell) {
                world.insert(cell, Hidden);
                changed = true;
            }
            continue;
        };
        if world.has::<Hidden>(cell) {
            world.remove::<Hidden>(cell);
            changed = true;
        }
        if world
            .get::<crate::ui::retained::RetainedEffects>(cell)
            .is_some_and(|gate| !gate.active)
            && let Some(gate) = world.get_mut::<crate::ui::retained::RetainedEffects>(cell)
        {
            gate.active = true;
            crate::ui::retained::wake(world, cell);
        }
        if let Some(item) = world.get::<CellItem>(cell).map(|item| item.handle.clone()) {
            let (active, selected) = super::list_selection::slot_flags(world, entity, index, id);
            if rebound {
                item.rebind(index, id);
            }
            if item.is_active() != active || item.is_selected() != selected {
                item.set_selection(active, selected);
            }
        }
        let position = geometry.position(index);
        let (x, y, width, height) = if is_horizontal {
            let cross_h = if sb_b > Fixed::ZERO {
                Dimension::Px(viewport_rect.h)
            } else {
                Dimension::percent(100)
            };
            (position, Fixed::ZERO, Dimension::Px(extent), cross_h)
        } else {
            let cross_w = if sb_r > Fixed::ZERO {
                Dimension::Px(viewport_rect.w)
            } else {
                Dimension::percent(100)
            };
            (Fixed::ZERO, position, cross_w, Dimension::Px(extent))
        };
        if world.get::<Style>(cell).is_some_and(|style| {
            use crate::ui::layout::Position;
            let layout = &style.layout;
            layout.position != Position::Absolute
                || layout.left != Dimension::Px(x)
                || layout.top != Dimension::Px(y)
                || layout.width != width
                || layout.height != height
        }) && let Some(style) = world.get_mut::<Style>(cell)
        {
            use crate::ui::layout::Position;
            let layout = &mut style.layout;
            layout.position = Position::Absolute;
            layout.left = Dimension::Px(x);
            layout.top = Dimension::Px(y);
            layout.width = width;
            layout.height = height;
            world.insert(cell, Dirty);
            changed = true;
        }
    }
    if world
        .get::<LazyList>(entity)
        .is_some_and(|list| list.visible_start != first)
        && let Some(list) = world.get_mut::<LazyList>(entity)
    {
        list.visible_start = first;
    }
    changed
}

pub(crate) fn reconcile(world: &mut World) -> bool {
    let runtime = match world.resource::<ListRuntime>() {
        Some(runtime) => runtime.clone(),
        None => {
            if world.query::<LazyList>().iter().next().is_none() {
                return false;
            }
            let runtime = ListRuntime::default();
            world.insert_resource(runtime.clone());
            runtime
        }
    };
    let Ok(mut scratch) = runtime.0.try_borrow_mut() else {
        return false;
    };
    let ListScratch {
        lists,
        slots,
        targets,
    } = &mut *scratch;
    world.query::<LazyList>().collect_into(lists);
    let mut changed = false;
    for &entity in lists.iter() {
        if !crate::ui::retained::enabled(world, entity)
            || crate::ui::branch::is_hidden_in_tree(world, entity)
        {
            continue;
        }
        if update_list(world, entity, slots, targets) {
            if world.is_alive(entity) {
                world.insert(entity, Dirty);
            }
            changed = true;
        }
    }
    changed
}

pub(crate) fn lazy_list_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    reconcile(world);
    Ok(())
}

crate::ecs::system::framework_system!(pub lazy_list_system, LazyList, expect = [LazyList]);
#[crate::view(component = LazyList, name = "LazyList", systems = [lazy_list_system::system()])]
fn lazy_list_view() {}
pub(crate) use lazy_list_view::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    lazy_list_view::view().with_layout_update::<LazyList>(reconcile)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/lazy_list/tests/mod.rs"]
mod tests;
