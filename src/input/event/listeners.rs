//! Bounded listener installation and invocation snapshots.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::any::TypeId;
use core::cell::{Cell, RefCell, RefMut};
use core::marker::PhantomData;
use core::mem::size_of;
use core::ptr::NonNull;

use crate::ecs::commands::{CommandCapacity, CommandError};
use crate::ecs::world::WorldId;
use crate::ecs::{Entity, World};
use crate::types::Fixed;
use crate::ui::retained::InputLease;

use super::BubbleControl;
use super::callback::{
    AppContext, CallbackContext, EventCallback, PreparationError, PreparedEvent,
};
use super::contract::{
    AppEventSource, AppRoute, EntityEventSource, EntityRoute, Event, EventKey, EventRoute,
    InputSource,
};
use super::focus::{FocusState, Focusable, PointerFocus};
use super::gesture::GestureEvent;
use super::gesture::event::GesturePayload;
use super::input::{InputEvent, InputPayload};
use super::notification::{NotificationFlushError, NotificationQueue};
use crate::ui::view::ViewRegistry;
use crate::ui::{Parent, UserState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerError {
    Busy,
    Capacity { available: usize },
    SnapshotCapacity { available: usize },
    AllocationFailed,
    SizeOverflow,
    IdentityExhausted,
    ForeignOwner,
    MissingSource { entity: Entity },
    CyclicRoute { entity: Entity },
    Command(CommandError),
    Preparation(PreparationError),
}

impl From<CommandError> for ListenerError {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

impl From<PreparationError> for ListenerError {
    fn from(error: PreparationError) -> Self {
        Self::Preparation(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenerTarget {
    App,
    Entity(Entity),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenerId {
    owner: WorldId,
    serial: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListenerCapacity {
    pub listeners: usize,
    pub snapshot_steps: usize,
}

/// A read-only event window; type erasure does not own or clone the payload.
pub(crate) struct BorrowedEvent<'event> {
    kind: TypeId,
    pointer: *const u8,
    lifetime: PhantomData<&'event ()>,
}

impl<'event> BorrowedEvent<'event> {
    pub(crate) fn new<E: Event>(event: &'event E) -> Self {
        Self {
            kind: TypeId::of::<E>(),
            pointer: core::ptr::from_ref(event).cast(),
            lifetime: PhantomData,
        }
    }

    /// # Safety
    /// `pointer` must retain a live payload of `kind` for `'event`, aligned
    /// for that payload unless it is zero-sized. ZST projections use an
    /// aligned dangling pointer instead of reading storage bytes.
    pub(crate) unsafe fn stored(kind: TypeId, pointer: *const u8) -> Self {
        Self {
            kind,
            pointer,
            lifetime: PhantomData,
        }
    }

    fn payload<E: Event>(&self) -> Option<&E> {
        if self.kind != TypeId::of::<E>() {
            return None;
        }
        let pointer = if size_of::<E>() == 0 {
            NonNull::<E>::dangling().as_ptr()
        } else {
            self.pointer.cast::<E>()
        };
        // SAFETY: constructors retain a live payload, the TypeId matches E,
        // and no owning or mutable reference is created by this projection.
        Some(unsafe { &*pointer })
    }
}

#[doc(hidden)]
pub trait ListenerDecision {
    fn control(self) -> BubbleControl;
}

impl ListenerDecision for () {
    fn control(self) -> BubbleControl {
        BubbleControl::Allow
    }
}

impl ListenerDecision for BubbleControl {
    fn control(self) -> BubbleControl {
        self
    }
}

pub(crate) trait ErasedListener {
    fn kind(&self) -> TypeId;
    fn is_notification(&self) -> bool;
    fn matches(&self, event: &BorrowedEvent<'_>, tap_count: Option<u8>) -> bool;
    fn invoke(
        &self,
        world: &mut World,
        event: &BorrowedEvent<'_>,
        target: ListenerTarget,
    ) -> Result<BubbleControl, CommandError>;
}

pub(super) type SpatialInvoker<'a> = dyn Fn(
        &mut World,
        &dyn ErasedListener,
        ListenerTarget,
        Fixed,
        Fixed,
    ) -> Result<BubbleControl, CommandError>
    + 'a;

pub(crate) struct InstalledListener<E: Event, C: CallbackContext<E>> {
    pub(crate) callback: PreparedEvent<E, C>,
    pub(crate) selector: ListenerSelector<E>,
}

pub struct ListenerSelector<E: Event> {
    key: EventKey<E>,
    matcher: OptionMatcher<E>,
}

enum OptionMatcher<E: Event> {
    Payload(fn(E::Options, &E) -> bool),
    Gesture(fn(E::Options, u8) -> bool),
}

impl<E: Event> ListenerSelector<E> {
    pub fn new(key: EventKey<E>, matches: fn(E::Options, &E) -> bool) -> Self {
        Self {
            key,
            matcher: OptionMatcher::Payload(matches),
        }
    }
}

impl<E: GesturePayload> ListenerSelector<E> {
    pub fn gesture(key: EventKey<E>) -> Self {
        Self::__gesture(key, E::matches_options)
    }
}

impl<E: Event> ListenerSelector<E> {
    /// A gesture selector from the payload's option matcher, for an event
    /// known to be a gesture only through `Event::__GESTURE`.
    #[doc(hidden)]
    pub(crate) fn __gesture(key: EventKey<E>, matches: fn(E::Options, u8) -> bool) -> Self {
        Self {
            key,
            matcher: OptionMatcher::Gesture(matches),
        }
    }
}

impl<E: Event, C: CallbackContext<E>> ErasedListener for InstalledListener<E, C>
where
    <E::Route as EventRoute>::Decision: ListenerDecision,
{
    fn kind(&self) -> TypeId {
        TypeId::of::<E>()
    }

    fn is_notification(&self) -> bool {
        TypeId::of::<E::Route>() == TypeId::of::<super::contract::AppNotification>()
    }

    fn matches(&self, event: &BorrowedEvent<'_>, tap_count: Option<u8>) -> bool {
        event
            .payload::<E>()
            .is_some_and(|payload| match self.selector.matcher {
                OptionMatcher::Payload(matches) => matches(self.selector.key.options(), payload),
                OptionMatcher::Gesture(matches) => {
                    tap_count.is_some_and(|count| matches(self.selector.key.options(), count))
                }
            })
    }

    fn invoke(
        &self,
        world: &mut World,
        event: &BorrowedEvent<'_>,
        target: ListenerTarget,
    ) -> Result<BubbleControl, CommandError> {
        let Some(target) = C::resolve_target(target) else {
            return Ok(BubbleControl::Allow);
        };
        let payload = event
            .payload::<E>()
            .expect("listener snapshot preserves event identity");
        Ok(self
            .callback
            .invoke(world, payload, target)?
            .map_or(BubbleControl::Allow, ListenerDecision::control))
    }
}

struct ListenerEntry {
    id: ListenerId,
    kind: TypeId,
    target: ListenerTarget,
    callback: Rc<dyn ErasedListener>,
}

#[derive(Default)]
struct Entries {
    listeners: Vec<ListenerEntry>,
    limit: usize,
    next: u64,
    raw_pointer_counts: [usize; 4],
}

enum DispatchStep {
    Listener {
        target: ListenerTarget,
        callback: Rc<dyn ErasedListener>,
        view: Option<crate::ui::lifecycle::ViewInputGuard>,
    },
}

/// Excludes a widget and its descendants from input routing.
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct InputBlocked;
impl crate::ecs::Component for InputBlocked {}

pub(crate) struct InputBranch {
    alive: bool,
    hidden: bool,
    disabled: bool,
    focusable: Option<Entity>,
    pointer_focus: Option<PointerFocus>,
}

impl InputBranch {
    pub(crate) fn scan(world: &World, mut entity: Entity) -> Result<Self, ListenerError> {
        let mut branch = Self {
            alive: world.is_alive(entity),
            hidden: false,
            disabled: false,
            focusable: None,
            pointer_focus: None,
        };
        let mut remaining = world.live_entity_count();
        // Visibility and disabled state do not exempt a branch from cycle validation.
        while world.is_alive(entity) {
            if remaining == 0 {
                return Err(ListenerError::CyclicRoute { entity });
            }
            remaining -= 1;
            branch.hidden |= crate::ui::branch::is_effectively_hidden(world, entity)
                || crate::anim::is_exiting(world, entity);
            branch.disabled |= matches!(world.get::<UserState>(entity), Some(UserState::Disabled));
            branch.disabled |= world.has::<InputBlocked>(entity);
            if branch.focusable.is_none() && world.has::<Focusable>(entity) {
                branch.focusable = Some(entity);
            }
            if branch.pointer_focus.is_none() {
                branch.pointer_focus = world.get::<PointerFocus>(entity).copied();
            }
            let Some(parent) = world.get::<Parent>(entity) else {
                break;
            };
            entity = parent.0;
        }
        Ok(branch)
    }

    pub(crate) fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub(crate) fn focus_target(&self) -> Option<Entity> {
        if self.allowed() { self.focusable } else { None }
    }

    pub(crate) fn preserves_pointer_focus(&self) -> bool {
        self.pointer_focus == Some(PointerFocus::Preserve)
    }

    pub(crate) fn allowed(&self) -> bool {
        self.alive && !self.hidden && !self.disabled
    }
}

#[derive(Default)]
struct Scratch {
    steps: Vec<DispatchStep>,
    limit: usize,
}

/// One installation pool shared by typed input and notification listeners.
pub struct EventListeners {
    owner: WorldId,
    entries: RefCell<Entries>,
    scratch: RefCell<Scratch>,
    revision: Cell<u64>,
}

impl EventListeners {
    #[inline]
    pub(crate) fn revision(&self) -> u64 {
        self.revision.get()
    }

    #[inline]
    fn bump_revision(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    pub(crate) fn check_idle(&self) -> Result<(), ListenerError> {
        let _entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        let _scratch = self.scratch.try_borrow().map_err(|_| ListenerError::Busy)?;
        Ok(())
    }
    pub(crate) fn listener_count(&self, world: &World) -> Result<usize, ListenerError> {
        self.check_owner(world)?;
        self.prune_retired_entities(world)?;
        self.entries
            .try_borrow()
            .map(|entries| entries.listeners.len())
            .map_err(|_| ListenerError::Busy)
    }

    #[inline(never)]
    pub(crate) fn has_app_listener_kind(
        &self,
        world: &World,
        kind: TypeId,
    ) -> Result<bool, ListenerError> {
        self.check_owner(world)?;
        self.prune_retired_entities(world)?;
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        Ok(entries
            .listeners
            .iter()
            .any(|entry| entry.target == ListenerTarget::App && entry.kind == kind))
    }

    pub(crate) fn has_app_listener<E: Event>(&self, world: &World) -> Result<bool, ListenerError> {
        self.has_app_listener_kind(world, TypeId::of::<E>())
    }

    #[inline(never)]
    pub(crate) fn has_entity_listener_kind(
        &self,
        world: &World,
        entity: Entity,
        kind: TypeId,
    ) -> Result<bool, ListenerError> {
        self.check_owner(world)?;
        if !world.is_alive(entity) {
            return Ok(false);
        }
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        Ok(entries
            .listeners
            .iter()
            .any(|entry| entry.target == ListenerTarget::Entity(entity) && entry.kind == kind))
    }

    #[inline(never)]
    pub(crate) fn has_entity_any_listener(
        &self,
        world: &World,
        entity: Entity,
        matches_kind: fn(TypeId) -> bool,
    ) -> Result<bool, ListenerError> {
        self.check_owner(world)?;
        if !world.is_alive(entity) {
            return Ok(false);
        }
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        Ok(entries.listeners.iter().any(|entry| {
            entry.target == ListenerTarget::Entity(entity) && matches_kind(entry.kind)
        }))
    }

    pub(crate) fn has_entity_listener<E: Event>(
        &self,
        world: &World,
        entity: Entity,
    ) -> Result<bool, ListenerError> {
        self.has_entity_listener_kind(world, entity, TypeId::of::<E>())
    }

    pub(crate) fn contains(&self, id: ListenerId) -> bool {
        self.entries
            .borrow()
            .listeners
            .iter()
            .any(|entry| entry.id == id)
    }

    #[inline(never)]
    fn snapshot_listener_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        id: ListenerId,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        if let Some(entry) = entries.listeners.iter().find(|entry| entry.id == id)
            && entry.kind == snapshot.event.kind
            && entry.callback.matches(&snapshot.event, None)
        {
            snapshot.push(DispatchStep::Listener {
                target: entry.target,
                callback: Rc::clone(&entry.callback),
                view: None,
            })?;
        }
        Ok(snapshot)
    }

    pub(crate) fn snapshot_listener<'pool, 'event, E: Event>(
        &'pool self,
        world: &World,
        event: &'event E,
        id: ListenerId,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        self.snapshot_listener_borrowed(world, BorrowedEvent::new(event), id)
    }

    pub(crate) fn has_raw_pointer_listener(&self, slot: usize) -> bool {
        self.entries
            .try_borrow()
            .is_ok_and(|entries| entries.raw_pointer_counts[slot] != 0)
    }

    pub(crate) fn has_app_notifications(&self, world: &World) -> Result<bool, ListenerError> {
        self.check_owner(world)?;
        self.prune_retired_entities(world)?;
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        Ok(entries
            .listeners
            .iter()
            .any(|entry| entry.target == ListenerTarget::App && entry.callback.is_notification()))
    }

    pub(crate) fn collect_entity_listeners(
        &self,
        world: &World,
        kind: TypeId,
        out: &mut [Option<Entity>],
    ) -> Result<usize, ListenerError> {
        self.check_owner(world)?;
        self.prune_retired_entities(world)?;
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        let mut count = 0usize;
        for entry in &entries.listeners {
            if entry.kind != kind {
                continue;
            }
            let ListenerTarget::Entity(entity) = entry.target else {
                continue;
            };
            if !world.is_alive(entity) || out[..count].contains(&Some(entity)) {
                continue;
            }
            if count < out.len() {
                out[count] = Some(entity);
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn new(world: &mut World) -> Self {
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
        Self {
            owner: world.id(),
            entries: RefCell::new(Entries::default()),
            scratch: RefCell::new(Scratch::default()),
            revision: Cell::new(0),
        }
    }

    pub fn reserve(&self, capacity: ListenerCapacity) -> Result<(), ListenerError> {
        let mut scratch = self
            .scratch
            .try_borrow_mut()
            .map_err(|_| ListenerError::Busy)?;
        let mut entries = self
            .entries
            .try_borrow_mut()
            .map_err(|_| ListenerError::Busy)?;
        let requested = capacity.listeners.max(entries.limit);
        let steps = capacity.snapshot_steps.max(scratch.limit);
        let additional = requested.saturating_sub(entries.listeners.len());
        entries
            .listeners
            .try_reserve_exact(additional)
            .map_err(|_| ListenerError::AllocationFailed)?;
        scratch
            .steps
            .try_reserve_exact(steps)
            .map_err(|_| ListenerError::AllocationFailed)?;
        entries.limit = requested;
        scratch.limit = steps;
        self.bump_revision();
        Ok(())
    }

    fn check_installation(&self, world: &World) -> Result<(), ListenerError> {
        self.check_owner(world)?;
        self.prune_retired_entities(world)?;
        let entries = self.entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        if entries.listeners.len() == entries.limit {
            return Err(ListenerError::Capacity {
                available: entries.limit,
            });
        }
        entries
            .next
            .checked_add(1)
            .ok_or(ListenerError::IdentityExhausted)?;
        Ok(())
    }

    fn prune_retired_entities(&self, world: &World) -> Result<(), ListenerError> {
        loop {
            let removed = {
                let mut entries = self
                    .entries
                    .try_borrow_mut()
                    .map_err(|_| ListenerError::Busy)?;
                let Some(index) = entries.listeners.iter().position(|entry| {
                    matches!(entry.target, ListenerTarget::Entity(entity) if !world.is_alive(entity))
                }) else {
                    return Ok(());
                };
                let removed = entries.listeners.remove(index);
                if let Some(slot) = super::input::raw_pointer_slot(removed.kind) {
                    entries.raw_pointer_counts[slot] =
                        entries.raw_pointer_counts[slot].saturating_sub(1);
                }
                self.bump_revision();
                removed
            };
            drop(removed);
        }
    }

    fn check_owner(&self, world: &World) -> Result<(), ListenerError> {
        if self.owner != world.id() {
            return Err(ListenerError::ForeignOwner);
        }
        Ok(())
    }

    #[inline(never)]
    fn insert_erased(
        &self,
        kind: TypeId,
        target: ListenerTarget,
        callback: Rc<dyn ErasedListener>,
    ) -> ListenerId {
        let mut entries = self.entries.borrow_mut();
        let serial = entries.next + 1;
        entries.next = serial;
        let id = ListenerId {
            owner: self.owner,
            serial,
        };
        if let Some(slot) = super::input::raw_pointer_slot(kind) {
            entries.raw_pointer_counts[slot] += 1;
        }
        entries.listeners.push(ListenerEntry {
            id,
            kind,
            target,
            callback,
        });
        self.bump_revision();
        id
    }

    fn insert<E: Event>(
        &self,
        target: ListenerTarget,
        listener: impl ErasedListener + 'static,
    ) -> ListenerId {
        self.insert_erased(TypeId::of::<E>(), target, Rc::new(listener))
    }

    pub fn install_entity<E, C>(
        &self,
        world: &mut World,
        entity: Entity,
        selector: ListenerSelector<E>,
        callback: EventCallback<E, C>,
        capacity: CommandCapacity,
    ) -> Result<ListenerId, ListenerError>
    where
        E: Event,
        C: CallbackContext<E, Target = Entity>,
        E::Route: EntityRoute,
        E::Source: EntityEventSource,
        <E::Route as EventRoute>::Decision: ListenerDecision,
    {
        self.check_installation(world)?;
        if !world.is_alive(entity) || !E::Source::present(world, entity) {
            return Err(ListenerError::MissingSource { entity });
        }
        let callback = callback.prepare(world, capacity)?;
        Ok(self.insert::<E>(
            ListenerTarget::Entity(entity),
            InstalledListener { callback, selector },
        ))
    }

    pub fn install_app<E>(
        &self,
        world: &mut World,
        selector: ListenerSelector<E>,
        callback: EventCallback<E, AppContext>,
        capacity: CommandCapacity,
    ) -> Result<ListenerId, ListenerError>
    where
        E: Event,
        E::Route: AppRoute,
        E::Source: AppEventSource,
        <E::Route as EventRoute>::Decision: ListenerDecision,
    {
        self.check_installation(world)?;
        let callback = callback.prepare(world, capacity)?;
        Ok(self.insert::<E>(
            ListenerTarget::App,
            InstalledListener { callback, selector },
        ))
    }

    pub fn remove(&self, id: ListenerId) -> Result<bool, ListenerError> {
        if self.owner != id.owner {
            return Err(ListenerError::ForeignOwner);
        }
        let removed = {
            let mut entries = self
                .entries
                .try_borrow_mut()
                .map_err(|_| ListenerError::Busy)?;
            let Some(index) = entries.listeners.iter().position(|entry| entry.id == id) else {
                return Ok(false);
            };
            let removed = entries.listeners.remove(index);
            if let Some(slot) = super::input::raw_pointer_slot(removed.kind) {
                entries.raw_pointer_counts[slot] =
                    entries.raw_pointer_counts[slot].saturating_sub(1);
            }
            self.bump_revision();
            removed
        };
        drop(removed);
        Ok(true)
    }

    fn empty_snapshot<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        self.check_owner(world)?;
        let scratch = self
            .scratch
            .try_borrow_mut()
            .map_err(|_| ListenerError::Busy)?;
        debug_assert!(scratch.steps.is_empty());
        self.prune_retired_entities(world)?;
        Ok(ListenerSnapshot {
            owner: self.owner,
            scratch,
            event,
            input: None,
        })
    }

    fn snapshot_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        target: ListenerTarget,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        snapshot.select_listeners(&self.entries, target, None)?;
        Ok(snapshot)
    }

    #[inline(never)]
    fn snapshot_gesture_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        origin: Entity,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        let branch = InputBranch::scan(world, origin)?;
        snapshot.input = InputLease::capture(world, origin);
        self.select_gesture(world, origin, &branch, &mut snapshot)?;
        Ok(snapshot)
    }

    pub fn snapshot_gesture<'pool, 'event, E>(
        &'pool self,
        world: &World,
        event: &'event E,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError>
    where
        E: GesturePayload + Copy + Into<GestureEvent>,
    {
        let origin = (*event).into().target();
        self.snapshot_gesture_borrowed(world, BorrowedEvent::new(event), origin)
    }

    #[inline(never)]
    pub(super) fn snapshot_gesture_in_branch_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        origin: Entity,
        branch: &InputBranch,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        snapshot.input = InputLease::capture(world, origin);
        self.select_gesture(world, origin, branch, &mut snapshot)?;
        Ok(snapshot)
    }

    fn select_gesture(
        &self,
        world: &World,
        mut current: Entity,
        branch: &InputBranch,
        snapshot: &mut ListenerSnapshot<'_, '_>,
    ) -> Result<(), ListenerError> {
        if !branch.allowed() {
            return Ok(());
        }
        let tap_count = super::multi_tap::current_count(world, current);
        while world.is_alive(current) {
            snapshot.select_view_inputs(world, current, Some(tap_count), true)?;
            snapshot.select_listeners(
                &self.entries,
                ListenerTarget::Entity(current),
                Some(tap_count),
            )?;
            let Some(parent) = world.get::<Parent>(current) else {
                break;
            };
            current = parent.0;
        }
        Ok(())
    }

    pub fn snapshot_keyboard<'pool, 'event, E>(
        &'pool self,
        world: &World,
        event: &'event E,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError>
    where
        E: InputPayload + Event<Source = InputSource>,
    {
        let focused = world
            .resource::<FocusState>()
            .and_then(|state| state.focused);
        self.snapshot_keyboard_from(world, event, focused)
    }

    #[inline(never)]
    pub(super) fn snapshot_keyboard_from_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        origin: Option<Entity>,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        snapshot.input = origin.and_then(|entity| InputLease::capture(world, entity));
        if let Some(mut current) = origin
            && InputBranch::scan(world, current)?.allowed()
        {
            while world.is_alive(current) {
                snapshot.select_listeners(&self.entries, ListenerTarget::Entity(current), None)?;
                snapshot.select_view_inputs(world, current, None, false)?;
                let Some(parent) = world.get::<Parent>(current) else {
                    break;
                };
                current = parent.0;
            }
        }
        snapshot.select_listeners(&self.entries, ListenerTarget::App, None)?;
        Ok(snapshot)
    }

    pub(crate) fn snapshot_keyboard_from<'pool, 'event, E>(
        &'pool self,
        world: &World,
        event: &'event E,
        origin: Option<Entity>,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError>
    where
        E: InputPayload + Event<Source = InputSource>,
    {
        self.snapshot_keyboard_from_borrowed(world, BorrowedEvent::new(event), origin)
    }

    #[inline(never)]
    pub(super) fn snapshot_input_notice_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        origin: Entity,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        snapshot.input = InputLease::capture(world, origin);
        snapshot.select_view_inputs(world, origin, None, false)?;
        snapshot.select_listeners(&self.entries, ListenerTarget::Entity(origin), None)?;
        Ok(snapshot)
    }

    #[inline(never)]
    pub(super) fn snapshot_spatial_from_borrowed<'pool, 'event>(
        &'pool self,
        world: &World,
        event: BorrowedEvent<'event>,
        origin: Option<Entity>,
        include_app: bool,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, event)?;
        snapshot.input = origin.and_then(|entity| InputLease::capture(world, entity));
        if let Some(mut current) = origin
            && crate::ui::retained::enabled(world, current)
            && InputBranch::scan(world, current)?.allowed()
        {
            while world.is_alive(current) {
                snapshot.select_listeners(&self.entries, ListenerTarget::Entity(current), None)?;
                snapshot.select_view_inputs(world, current, None, false)?;
                let Some(parent) = world.get::<Parent>(current) else {
                    break;
                };
                current = parent.0;
            }
        }
        if include_app {
            snapshot.select_listeners(&self.entries, ListenerTarget::App, None)?;
        }
        Ok(snapshot)
    }

    pub fn snapshot<'pool, 'event, E: Event>(
        &'pool self,
        world: &World,
        event: &'event E,
        target: ListenerTarget,
    ) -> Result<ListenerSnapshot<'pool, 'event>, ListenerError> {
        self.snapshot_borrowed(world, BorrowedEvent::new(event), target)
    }

    pub fn dispatch_scroll<E>(
        &self,
        world: &mut World,
        root: Entity,
        event: &E,
        width: u16,
        height: u16,
    ) -> Result<BubbleControl, ListenerError>
    where
        E: InputPayload + Copy + Into<InputEvent>,
        E::Source: AppEventSource,
    {
        let now_ms = world.resource::<crate::ecs::MonoClock>().map_or_else(
            || (crate::core::time::clock_now_ns() / 1_000_000) as u32,
            crate::ecs::MonoClock::now_ms,
        );
        self.dispatch_scroll_at(world, root, event, width, height, now_ms)
    }

    #[inline(never)]
    fn dispatch_scroll_at_borrowed(
        &self,
        world: &mut World,
        root: Entity,
        borrowed: BorrowedEvent<'_>,
        input: &InputEvent,
        viewport: (u16, u16),
        now_ms: u32,
    ) -> Result<BubbleControl, ListenerError> {
        let mut snapshot = self.empty_snapshot(world, borrowed)?;
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
        if super::scroll::system::dispatch(world, root, input, viewport.0, viewport.1, None, now_ms)
        {
            return Ok(BubbleControl::Prevent);
        }
        snapshot.select_listeners(&self.entries, ListenerTarget::App, None)?;
        snapshot.run(world)
    }

    pub(crate) fn dispatch_scroll_at<E>(
        &self,
        world: &mut World,
        root: Entity,
        event: &E,
        width: u16,
        height: u16,
        now_ms: u32,
    ) -> Result<BubbleControl, ListenerError>
    where
        E: InputPayload + Copy + Into<InputEvent>,
        E::Source: AppEventSource,
    {
        let input = (*event).into();
        self.dispatch_scroll_at_borrowed(
            world,
            root,
            BorrowedEvent::new(event),
            &input,
            (width, height),
            now_ms,
        )
    }

    pub fn flush_notifications(
        &self,
        world: &mut World,
        queue: &NotificationQueue,
        limit: usize,
    ) -> Result<usize, NotificationFlushError<ListenerError>> {
        self.flush_notifications_with(world, queue, limit, |_| Ok(()))
    }

    pub(crate) fn flush_notifications_with(
        &self,
        world: &mut World,
        queue: &NotificationQueue,
        limit: usize,
        before_dispatch: impl FnMut(&mut World) -> Result<(), ListenerError>,
    ) -> Result<usize, NotificationFlushError<ListenerError>> {
        self.check_owner(world)
            .map_err(NotificationFlushError::Listener)?;
        let mut context = (world, before_dispatch);
        queue.flush_with(
            limit,
            &mut context,
            |(world, before_dispatch)| before_dispatch(world),
            |(world, before_dispatch), notification| {
                before_dispatch(world)?;
                let input = notification.input_lease();
                if input.is_some_and(|lease| !lease.valid(world)) {
                    return Ok(());
                }
                let target = notification
                    .entity()
                    .map_or(ListenerTarget::App, ListenerTarget::Entity);
                let mut snapshot =
                    self.snapshot_borrowed(world, notification.borrowed_event(), target)?;
                snapshot.input = input;
                snapshot.run(world)?;
                Ok(())
            },
        )
    }
}

/// A fixed installation-order selection, independent of later entry changes.
pub struct ListenerSnapshot<'pool, 'event> {
    owner: WorldId,
    scratch: RefMut<'pool, Scratch>,
    event: BorrowedEvent<'event>,
    input: Option<InputLease>,
}

impl ListenerSnapshot<'_, '_> {
    fn select_view_inputs(
        &mut self,
        world: &World,
        entity: Entity,
        tap_count: Option<u8>,
        gesture: bool,
    ) -> Result<(), ListenerError> {
        let Some(registry) = world.resource::<ViewRegistry>() else {
            return Ok(());
        };
        for view in registry.iter() {
            if view
                .component_filter()
                .is_some_and(|kind| !world.has_type(entity, kind))
            {
                continue;
            }
            let Some(inputs) = view.inputs() else {
                continue;
            };
            if crate::ui::lifecycle::view_input_guard(world, entity, view.registration_id())
                .is_none()
            {
                continue;
            }
            let inputs = inputs.try_borrow().map_err(|_| ListenerError::Busy)?;
            let super::view_input::InputState::Ready(inputs) = &*inputs else {
                continue;
            };
            for hook in &inputs.hooks {
                if hook.gesture == gesture && hook.callback.matches(&self.event, tap_count) {
                    self.push(DispatchStep::Listener {
                        target: ListenerTarget::Entity(entity),
                        callback: Rc::clone(&hook.callback),
                        view: crate::ui::lifecycle::view_input_guard(
                            world,
                            entity,
                            view.registration_id(),
                        ),
                    })?;
                }
            }
        }
        Ok(())
    }

    fn push(&mut self, step: DispatchStep) -> Result<(), ListenerError> {
        if self.scratch.steps.len() == self.scratch.limit {
            return Err(ListenerError::SnapshotCapacity {
                available: self.scratch.limit,
            });
        }
        self.scratch.steps.push(step);
        Ok(())
    }

    fn select_listeners(
        &mut self,
        entries: &RefCell<Entries>,
        target: ListenerTarget,
        tap_count: Option<u8>,
    ) -> Result<(), ListenerError> {
        let entries = entries.try_borrow().map_err(|_| ListenerError::Busy)?;
        for entry in &entries.listeners {
            if entry.kind == self.event.kind
                && entry.target == target
                && entry.callback.matches(&self.event, tap_count)
            {
                self.push(DispatchStep::Listener {
                    target: entry.target,
                    callback: Rc::clone(&entry.callback),
                    view: None,
                })?;
            }
        }
        Ok(())
    }

    pub fn run(self, world: &mut World) -> Result<BubbleControl, ListenerError> {
        if self.owner != world.id() {
            return Err(ListenerError::ForeignOwner);
        }
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
        for step in &self.scratch.steps {
            if self.input.is_some_and(|lease| !lease.valid(world)) {
                break;
            }
            let result = match step {
                DispatchStep::Listener {
                    target,
                    callback,
                    view,
                } => {
                    if let Some(guard) = view {
                        let ListenerTarget::Entity(entity) = target else {
                            continue;
                        };
                        if !guard.valid(world, *entity) {
                            continue;
                        }
                    }
                    callback.invoke(world, &self.event, *target)?
                }
            };
            if result == BubbleControl::Prevent {
                return Ok(result);
            }
        }
        Ok(BubbleControl::Allow)
    }

    #[inline(never)]
    pub(super) fn run_spatial_with(
        self,
        world: &mut World,
        surface_point: (Fixed, Fixed),
        invoke: &SpatialInvoker<'_>,
    ) -> Result<Option<ListenerTarget>, ListenerError> {
        if self.owner != world.id() {
            return Err(ListenerError::ForeignOwner);
        }
        let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
        let (sx, sy) = surface_point;
        for step in &self.scratch.steps {
            if self.input.is_some_and(|lease| !lease.valid(world)) {
                break;
            }
            let (target, result) = match step {
                DispatchStep::Listener {
                    target,
                    callback,
                    view,
                } => {
                    if let Some(guard) = view {
                        let ListenerTarget::Entity(entity) = target else {
                            continue;
                        };
                        if !guard.valid(world, *entity) {
                            continue;
                        }
                    }
                    let (lx, ly) = match *target {
                        ListenerTarget::Entity(entity) => {
                            super::hit_test::local_point(world, entity, sx, sy)
                        }
                        ListenerTarget::App => (sx, sy),
                    };
                    (*target, invoke(world, callback.as_ref(), *target, lx, ly)?)
                }
            };
            if result == BubbleControl::Prevent {
                return Ok(Some(target));
            }
        }
        Ok(None)
    }
}

impl Drop for ListenerSnapshot<'_, '_> {
    fn drop(&mut self) {
        self.scratch.steps.clear();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/listeners/tests.rs"]
mod tests;
