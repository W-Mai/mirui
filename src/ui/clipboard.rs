//! Component selection snapshots and acknowledged platform clipboard operations.

use alloc::{boxed::Box, collections::VecDeque};
use core::any::Any;

use crate::ecs::{CommandCapacity, Entity, World, commands::DeferredCommands, world::WorldId};
use crate::input::event::{
    contract::{EntityNotification, EntityRequest, EntitySource, Event, RequestError},
    emission, request, runtime,
};
use crate::ui::retained::InputLease;

pub(crate) mod data;
#[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
mod deferred;
#[cfg(any(
    all(test, any(target_os = "macos", target_os = "linux")),
    all(
        any(target_os = "windows", target_os = "linux"),
        any(feature = "sdl", feature = "wgpu", feature = "softbuffer")
    )
))]
pub(crate) use data::validate_mime;
pub use data::{ClipboardData, ClipboardFormat, ClipboardItem};

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardError {
    Unsupported,
    PermissionDenied,
    InvalidData,
    Capacity,
    Unavailable,
    Platform,
    Request(RequestError),
}
#[mirui::native]
impl From<RequestError> for ClipboardError {
    fn from(error: RequestError) -> Self {
        Self::Request(error)
    }
}

trait Context: Any {
    fn as_any(&self) -> &dyn Any;
    fn same(&self, other: &dyn Context) -> bool;
}
impl<T: Eq + 'static> Context for T {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn Context) -> bool {
        other
            .as_any()
            .downcast_ref::<T>()
            .is_some_and(|other| self == other)
    }
}

/// Selection availability and an owned, equality-comparable context snapshot.
#[mirui::native(opaque(owned))]
pub struct SelectionState {
    selected: bool,
    context: Box<dyn Context>,
}
#[mirui::native]
impl SelectionState {
    /// Capture source identity and revisions by value, not a live lookup closure.
    #[native(skip)]
    pub fn new(selected: bool, context: impl Eq + 'static) -> Self {
        Self {
            selected,
            context: Box::new(context),
        }
    }
    pub fn has_selection(&self) -> bool {
        self.selected
    }
}
impl PartialEq for SelectionState {
    fn eq(&self, other: &Self) -> bool {
        self.selected == other.selected && self.context.same(&*other.context)
    }
}
impl Eq for SelectionState {}

/// Erased native description for [`SelectionState::new`], storing any plain
/// module context value in [`crate::api::DynValue<0>`] (`Eq + 'static`).
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_impl_SelectionState_new(());

impl __native_impl_SelectionState_new {
    fn call_new<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use crate::api::{ApiType, ApiValue, DynValue};
        let bool_slots = <bool as ApiType>::SLOTS;
        let ctx_slots = <DynValue<0> as ApiType>::SLOTS;
        crate::api::__check_slots!(
            A,
            args => bool_slots + ctx_slots,
            out => <SelectionState as ApiType>::SLOTS,
        );
        let selected = <bool as ApiValue>::read::<A>(cx, &args[..bool_slots], 0)?;
        let context = <DynValue<0> as ApiValue>::read::<A>(cx, &args[bool_slots..], bool_slots)?;
        SelectionState::new(selected, context).write::<A>(cx, out)
    }
}

impl crate::api::NativeFragment for __native_impl_SelectionState_new {
    type Desc = crate::api::ImplDesc;
    const DESC: crate::api::ImplDesc = crate::api::ImplDesc {
        self_ty: <SelectionState as crate::api::ApiType>::TY,
        trait_name: None,
        consts: &[],
        fns: &[crate::api::FnDesc {
            name: "new",
            receiver: crate::api::Receiver::None,
            params: &[
                crate::api::ParamDesc {
                    name: "selected",
                    ty: crate::api::TyRef::Bool,
                },
                crate::api::ParamDesc {
                    name: "context",
                    ty: crate::api::TyRef::Param(0),
                },
            ],
            ret: <SelectionState as crate::api::ApiType>::TY,
            caps: crate::api::Caps::PURE,
            is_const: false,
            erased: &[crate::api::TypeParamDesc {
                name: "T",
                kind: crate::api::ParamKind::Value {
                    eq: true,
                    ord: false,
                },
            }],
        }],
    };
}

impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
    for __native_impl_SelectionState_new
{
    const THUNKS: &'static [crate::api::Thunk<A>] = &[Self::call_new::<A> as crate::api::Thunk<A>];
}

/// Inspect a component's selection without changing it.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug)]
pub struct InspectSelection;
/// Export an immutable snapshot of the selected content.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug)]
pub struct CopySelection;
/// Delete the selected content after an acknowledged clipboard write.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug)]
pub struct CutSelection;
/// Import clipboard data into the receiving component's current selection.
#[mirui::native(opaque, event(no_emit))]
#[derive(Clone, Debug)]
pub struct PasteSelection {
    data: ClipboardData,
}
#[mirui::native]
impl PasteSelection {
    pub fn data(&self) -> &ClipboardData {
        &self.data
    }
}
macro_rules! request_event {
    ($event:ty, $result:ty) => {
        impl Event for $event {
            type Route = EntityRequest<Result<$result, ClipboardError>>;
            type Source = EntitySource;
            type Options = ();
        }
    };
}
request_event!(InspectSelection, SelectionState);
request_event!(CopySelection, ClipboardData);
request_event!(CutSelection, ());
request_event!(PasteSelection, ());

/// Identity of one clipboard operation issued by an App.
#[mirui::native(opaque)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardOperationId {
    owner: WorldId,
    serial: u64,
}

/// A completed clipboard operation. Empty selections complete without a platform write.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardFinished {
    pub operation: ClipboardOperationId,
    pub result: Result<ClipboardOutcome, ClipboardError>,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardOutcome {
    Copied,
    Cut,
    Pasted,
    CopiedWithoutCut,
    EmptySelection,
}
impl Event for ClipboardFinished {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// A platform write owns the snapshot for the entire transfer.
pub struct ClipboardWrite {
    operation: ClipboardOperationId,
    data: ClipboardData,
}
impl ClipboardWrite {
    pub fn data(&self) -> &ClipboardData {
        &self.data
    }
    pub fn complete(self, result: Result<(), ClipboardError>) -> ClipboardResponse {
        self.complete_with(|_| result)
    }

    pub(crate) fn complete_with(
        self,
        write: impl FnOnce(ClipboardData) -> Result<(), ClipboardError>,
    ) -> ClipboardResponse {
        ClipboardResponse {
            operation: self.operation,
            result: write(self.data).map(|()| Response::Written),
        }
    }
}

/// A platform acknowledgment, matched to its issuing App and operation.
#[derive(Clone, Debug)]
pub struct ClipboardResponse {
    operation: ClipboardOperationId,
    result: Result<Response, ClipboardError>,
}
impl ClipboardResponse {
    #[cfg(any(
        all(test, any(target_os = "macos", target_os = "linux")),
        all(
            target_os = "linux",
            any(feature = "sdl", feature = "wgpu", feature = "softbuffer")
        )
    ))]
    pub(crate) fn reject(mut self, error: ClipboardError) -> Self {
        self.result = Err(error);
        self
    }
}
#[derive(Clone, Debug)]
enum Response {
    Written,
    Read(PasteSelection),
}

/// An owned request for a platform clipboard snapshot.
pub struct ClipboardRead {
    operation: ClipboardOperationId,
}
impl ClipboardRead {
    pub fn complete(self, result: Result<ClipboardData, ClipboardError>) -> ClipboardResponse {
        ClipboardResponse {
            operation: self.operation,
            result: result.map(|data| Response::Read(PasteSelection { data })),
        }
    }
}

pub(crate) enum ClipboardRequest {
    Write(ClipboardWrite),
    Read(ClipboardRead),
    #[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
    DeferredRead(ClipboardRead, deferred::ReadSource),
}
impl ClipboardRequest {
    fn operation(&self) -> ClipboardOperationId {
        match self {
            Self::Write(request) => request.operation,
            Self::Read(request) => request.operation,
            #[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
            Self::DeferredRead(request, _) => request.operation,
        }
    }
}

pub enum ClipboardDispatch {
    Complete(ClipboardResponse),
    Pending,
}

/// A host clipboard action without a physical key, such as a native menu command.
#[derive(Clone, Debug)]
pub struct ClipboardInput(ClipboardIntent);

#[derive(Clone, Debug)]
enum ClipboardIntent {
    Copy,
    Cut,
    PasteRequested,
    SelectAll,
    Paste(Result<PasteSelection, ClipboardError>),
    #[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
    DeferredPaste(deferred::DeferredRead),
}

impl ClipboardInput {
    pub fn copy() -> Self {
        Self(ClipboardIntent::Copy)
    }

    pub fn cut() -> Self {
        Self(ClipboardIntent::Cut)
    }

    /// Request a platform read when this input is delivered to the focused component.
    ///
    /// Use this for native actions without a payload. Platforms that already provide a paste snapshot use [`Self::paste`] instead, without reading the clipboard again.
    pub fn paste_requested() -> Self {
        Self(ClipboardIntent::PasteRequested)
    }

    /// Select the focused component's content without accessing the platform clipboard.
    pub fn select_all() -> Self {
        Self(ClipboardIntent::SelectAll)
    }

    /// Own the complete native paste payload before the platform event expires.
    pub fn paste(data: Result<ClipboardData, ClipboardError>) -> Self {
        Self(ClipboardIntent::Paste(
            data.map(|data| PasteSelection { data }),
        ))
    }

    #[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
    pub(crate) fn paste_deferred(
        source: impl FnOnce(ClipboardRead) -> ClipboardDispatch + Send + 'static,
    ) -> Self {
        Self(ClipboardIntent::DeferredPaste(deferred::DeferredRead::new(
            source,
        )))
    }

    pub(crate) fn deliver(&self, world: &mut World, target: Entity) {
        match &self.0 {
            ClipboardIntent::Copy => copy(world, target),
            ClipboardIntent::Cut => cut(world, target),
            ClipboardIntent::PasteRequested => paste(world, target),
            ClipboardIntent::SelectAll => super::selection::select_all(world, target),
            #[cfg(any(test, all(feature = "web-canvas", target_arch = "wasm32")))]
            ClipboardIntent::DeferredPaste(source) => {
                if let Some(source) = source.take() {
                    paste_with(world, target, |request| {
                        ClipboardRequest::DeferredRead(request, source)
                    });
                }
            }
            ClipboardIntent::Paste(data) => {
                let completion_target = CompletionTarget::capture(world, target);
                let operation = match operation(world) {
                    Ok(operation) => operation,
                    Err(error) => {
                        crate::warn!(target: "mirui::clipboard", "clipboard operation skipped: {:?}", error);
                        return;
                    }
                };
                let result = data.as_ref().map_err(|error| *error).and_then(|event| {
                    event.data.validate()?;
                    capture_paste(world, target)?.apply(world, event)
                });
                finish(
                    world,
                    completion_target,
                    operation,
                    result.map(|()| ClipboardOutcome::Pasted),
                );
            }
        }
    }
}

#[doc(hidden)]
pub trait ClipboardSelectors {
    #[allow(non_upper_case_globals)]
    const InspectSelection: crate::input::event::contract::EventKey<InspectSelection> =
        InspectSelection::EVENT;
    #[allow(non_upper_case_globals)]
    const CopySelection: crate::input::event::contract::EventKey<CopySelection> =
        CopySelection::EVENT;
    #[allow(non_upper_case_globals)]
    const CutSelection: crate::input::event::contract::EventKey<CutSelection> = CutSelection::EVENT;
    #[allow(non_upper_case_globals)]
    const PasteSelection: crate::input::event::contract::EventKey<PasteSelection> =
        PasteSelection::EVENT;
    #[allow(non_upper_case_globals)]
    const ClipboardFinished: crate::input::event::contract::EventKey<ClipboardFinished> =
        ClipboardFinished::EVENT;
}
impl<T: crate::ecs::Component> ClipboardSelectors for T {}

pub struct ClipboardCommands<'call, 'queue>(&'call mut DeferredCommands<'queue>);
impl<'queue> DeferredCommands<'queue> {
    pub fn clipboard(&mut self) -> ClipboardCommands<'_, 'queue> {
        ClipboardCommands(self)
    }
}
impl CommandCapacity {
    pub const fn clipboard(self, count: usize) -> Self {
        self.entity_value::<()>(count)
    }
}
#[mirui::native(commands(clipboard))]
impl ClipboardCommands<'_, '_> {
    pub fn copy(&mut self, target: Entity) {
        self.0.apply(target, (), |world, target, ()| {
            copy(world, target);
            Ok(())
        });
    }
    pub fn cut(&mut self, target: Entity) {
        self.0.apply(target, (), |world, target, ()| {
            cut(world, target);
            Ok(())
        });
    }
    pub fn paste(&mut self, target: Entity) {
        self.0.apply(target, (), |world, target, ()| {
            paste(world, target);
            Ok(())
        });
    }
}

struct SelectionGuard<E: Event> {
    state: SelectionState,
    inspect: request::ResolvedRequest<InspectSelection>,
    request: request::ResolvedRequest<E>,
}
impl<E: Event<Route = EntityRequest<Result<(), ClipboardError>>, Source = EntitySource>>
    SelectionGuard<E>
{
    fn apply(self, world: &mut World, event: &E) -> Result<(), ClipboardError> {
        self.request.validate(world)?;
        if self.inspect.invoke(world, &InspectSelection)?? != self.state {
            return Err(ClipboardError::Unavailable);
        }
        self.request.invoke(world, event)??;
        Ok(())
    }
}

enum Completion {
    Copy,
    Cut(SelectionGuard<CutSelection>),
    Paste(SelectionGuard<PasteSelection>),
}
#[derive(Clone, Copy)]
enum CompletionTarget {
    Entity(Entity),
    Retained(InputLease),
}
impl CompletionTarget {
    fn capture(world: &World, entity: Entity) -> Self {
        InputLease::capture(world, entity).map_or(Self::Entity(entity), Self::Retained)
    }

    fn entity(self) -> Entity {
        match self {
            Self::Entity(entity) => entity,
            Self::Retained(lease) => lease.target(),
        }
    }

    fn valid(self, world: &World) -> bool {
        match self {
            Self::Entity(entity) => world.is_alive(entity),
            Self::Retained(lease) => lease.valid(world),
        }
    }
}

struct Pending {
    target: CompletionTarget,
    request: ClipboardRequest,
    completion: Completion,
}
struct Running {
    operation: ClipboardOperationId,
    target: CompletionTarget,
    completion: Completion,
}
struct Service {
    pending: VecDeque<Pending>,
    running: Option<Running>,
    limit: usize,
    serial: u64,
}

fn operation(world: &mut World) -> Result<ClipboardOperationId, ClipboardError> {
    if world.resource::<Service>().is_none() {
        let limit = runtime::delivery_limits(world)
            .commands
            .map_or(0, |capacity| capacity.record_count());
        if limit == 0 {
            return Err(ClipboardError::Capacity);
        }
        let mut pending = VecDeque::new();
        pending
            .try_reserve_exact(limit)
            .map_err(|_| ClipboardError::Capacity)?;
        world.insert_resource(Service {
            pending,
            running: None,
            limit,
            serial: 0,
        });
    }
    let owner = world.id();
    let service = world.resource_mut::<Service>().unwrap();
    service.serial = service
        .serial
        .checked_add(1)
        .ok_or(ClipboardError::Unavailable)?;
    Ok(ClipboardOperationId {
        owner,
        serial: service.serial,
    })
}

fn finish(
    world: &mut World,
    target: CompletionTarget,
    operation: ClipboardOperationId,
    result: Result<ClipboardOutcome, ClipboardError>,
) {
    if let Err(error) = result {
        crate::warn!(target: "mirui::clipboard", "clipboard operation failed: {:?}", error);
    }
    if !target.valid(world) {
        return;
    }
    if let Err(error) = emission::submit_if_listened(
        world,
        target.entity(),
        ClipboardFinished { operation, result },
    ) {
        crate::warn!(target: "mirui::clipboard", "clipboard notification skipped: {:?}", error);
    }
}

fn capture(
    world: &mut World,
    target: Entity,
    cut: bool,
) -> Result<Option<(ClipboardData, Completion)>, ClipboardError> {
    let inspect = request::resolve::<InspectSelection, _>(world, target)?;
    let before = inspect.invoke(world, &InspectSelection)??;
    if !before.has_selection() {
        return Ok(None);
    }
    let cut = cut
        .then(|| request::resolve::<CutSelection, _>(world, target))
        .transpose()?;
    let data = request::invoke(world, target, &CopySelection)??;
    let after = inspect.invoke(world, &InspectSelection)??;
    if before != after {
        return Err(ClipboardError::Unavailable);
    }
    data.validate()?;
    let completion = if let Some(cut) = cut {
        cut.validate(world)?;
        Completion::Cut(SelectionGuard {
            state: before,
            inspect,
            request: cut,
        })
    } else {
        Completion::Copy
    };
    Ok(Some((data, completion)))
}

pub(crate) fn copy(world: &mut World, target: Entity) {
    write_selection(world, target, false);
}

pub(crate) fn cut(world: &mut World, target: Entity) {
    write_selection(world, target, true);
}

fn write_selection(world: &mut World, target: Entity, cut: bool) {
    let completion_target = CompletionTarget::capture(world, target);
    let operation = match operation(world) {
        Ok(operation) => operation,
        Err(error) => {
            crate::warn!(target: "mirui::clipboard", "clipboard operation skipped: {:?}", error);
            return;
        }
    };
    let result = capture(world, target, cut);
    match result {
        Ok(Some((data, completion))) => {
            enqueue(
                world,
                Pending {
                    target: completion_target,
                    request: ClipboardRequest::Write(ClipboardWrite { operation, data }),
                    completion,
                },
            );
        }
        Ok(None) => finish(
            world,
            completion_target,
            operation,
            Ok(ClipboardOutcome::EmptySelection),
        ),
        Err(error) => finish(world, completion_target, operation, Err(error)),
    }
}

fn enqueue(world: &mut World, pending: Pending) {
    let service = world.resource_mut::<Service>().unwrap();
    if service.pending.len() + usize::from(service.running.is_some()) >= service.limit {
        finish(
            world,
            pending.target,
            pending.request.operation(),
            Err(ClipboardError::Capacity),
        );
    } else {
        service.pending.push_back(pending);
    }
}

pub(crate) fn paste(world: &mut World, target: Entity) {
    paste_with(world, target, ClipboardRequest::Read);
}

fn paste_with(
    world: &mut World,
    target: Entity,
    source: impl FnOnce(ClipboardRead) -> ClipboardRequest,
) {
    let completion_target = CompletionTarget::capture(world, target);
    let operation = match operation(world) {
        Ok(operation) => operation,
        Err(error) => {
            crate::warn!(target: "mirui::clipboard", "clipboard operation skipped: {:?}", error);
            return;
        }
    };
    match capture_paste(world, target) {
        Ok(guard) => enqueue(
            world,
            Pending {
                target: completion_target,
                request: source(ClipboardRead { operation }),
                completion: Completion::Paste(guard),
            },
        ),
        Err(error) => finish(world, completion_target, operation, Err(error)),
    }
}

fn capture_paste(
    world: &mut World,
    target: Entity,
) -> Result<SelectionGuard<PasteSelection>, ClipboardError> {
    let request = request::resolve(world, target)?;
    let inspect = request::resolve(world, target)?;
    let state = inspect.invoke(world, &InspectSelection)??;
    request.validate(world)?;
    Ok(SelectionGuard {
        state,
        inspect,
        request,
    })
}

pub(crate) fn has_pending_requests(world: &World) -> bool {
    world
        .resource::<Service>()
        .is_some_and(|service| service.running.is_none() && !service.pending.is_empty())
}

pub(crate) fn take_request(world: &mut World) -> Option<ClipboardRequest> {
    let service = world.resource_mut::<Service>()?;
    if service.running.is_some() {
        return None;
    }
    let pending = service.pending.pop_front()?;
    service.running = Some(Running {
        operation: pending.request.operation(),
        target: pending.target,
        completion: pending.completion,
    });
    Some(pending.request)
}

pub(crate) fn complete(world: &mut World, response: &ClipboardResponse) {
    if response.operation.owner != world.id() {
        return;
    }
    let Some(service) = world.resource_mut::<Service>() else {
        return;
    };
    let Some(running) = &service.running else {
        return;
    };
    if running.operation != response.operation {
        return;
    }
    let Running {
        operation,
        target,
        completion,
    } = service.running.take().unwrap();
    let result = match &response.result {
        Err(error) => Err(*error),
        Ok(Response::Written) => match completion {
            Completion::Copy => Ok(ClipboardOutcome::Copied),
            Completion::Cut(cut) => Ok(match cut.apply(world, &CutSelection) {
                Ok(()) => ClipboardOutcome::Cut,
                Err(error) => {
                    crate::warn!(target: "mirui::clipboard", "clipboard written, cut skipped: {:?}", error);
                    ClipboardOutcome::CopiedWithoutCut
                }
            }),
            Completion::Paste(_) => Err(ClipboardError::InvalidData),
        },
        Ok(Response::Read(event)) => match completion {
            Completion::Paste(paste) => event
                .data
                .validate()
                .and_then(|()| paste.apply(world, event))
                .map(|()| ClipboardOutcome::Pasted),
            _ => Err(ClipboardError::InvalidData),
        },
    };
    finish(world, target, operation, result);
}

#[cfg(test)]
#[path = "../../tests/unit/ui/clipboard/tests/mod.rs"]
pub(crate) mod tests;
