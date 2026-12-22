use alloc::rc::Rc;
use core::any::{Any, TypeId};
use core::cell::Cell;

use crate::ecs::world::WorldId;
use crate::ecs::{Component, Entity, World};
use crate::ui::lifecycle::ViewInputGuard;
use crate::ui::retained::InputLease;
use crate::ui::view::ViewRegistry;

use super::callback::{CallbackContext, EventCallback, PreparedEvent};
use super::contract::{EntityEventSource, EntityRequest, Event, EventRoute, RequestError};
use super::runtime::{RuntimeInstallError, prepare_shared_callback};
use super::view_input::InputState;

type Decision<E> = <<E as Event>::Route as EventRoute>::Decision;

trait Invoke<E: Event> {
    fn invoke(
        &self,
        world: &mut World,
        target: Entity,
        payload: &E,
    ) -> Result<Decision<E>, RequestError>;
}

struct Installed<E: Event, C: CallbackContext<E>> {
    callback: PreparedEvent<E, C>,
    active: Cell<bool>,
}

struct Active<'a>(&'a Cell<bool>);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl<E, C> Invoke<E> for Installed<E, C>
where
    E: Event,
    C: CallbackContext<E, Target = Entity>,
    E::Source: EntityEventSource,
{
    fn invoke(
        &self,
        world: &mut World,
        target: Entity,
        payload: &E,
    ) -> Result<Decision<E>, RequestError> {
        if self.active.replace(true) {
            return Err(RequestError::Busy);
        }
        let _active = Active(&self.active);
        let result = self
            .callback
            .invoke(world, payload, target)
            .map_err(RequestError::Command)?;
        result.ok_or(RequestError::Unavailable)
    }
}

pub(crate) struct Provider<E: Event>(Rc<dyn Invoke<E>>);
impl<E: Event> Component for Provider<E> {}
impl<E: Event> Clone for Provider<E> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

pub(crate) struct RequestHook {
    pub(crate) kind: TypeId,
    callback: Rc<dyn Any>,
}

impl RequestHook {
    pub(crate) fn prepare<E, C>(
        world: &mut World,
        callback: EventCallback<E, C>,
    ) -> Result<Self, RuntimeInstallError>
    where
        E: Event,
        C: CallbackContext<E, Target = Entity>,
        E::Source: EntityEventSource,
    {
        Ok(Self {
            kind: TypeId::of::<E>(),
            callback: Rc::new(prepare(world, callback)?),
        })
    }
}

fn prepare<E, C>(
    world: &mut World,
    callback: EventCallback<E, C>,
) -> Result<Provider<E>, RuntimeInstallError>
where
    E: Event,
    C: CallbackContext<E, Target = Entity>,
    E::Source: EntityEventSource,
{
    let callback = prepare_shared_callback(world, callback)?;
    if let Some(kind) = E::Source::component_kind() {
        world.watch_component_lifetime(kind);
    }
    Ok(Provider(Rc::new(Installed {
        callback,
        active: Cell::new(false),
    })))
}

pub(crate) fn install<E, C>(
    world: &mut World,
    target: Entity,
    callback: EventCallback<E, C>,
) -> Result<(), RuntimeInstallError>
where
    E: Event,
    C: CallbackContext<E, Target = Entity>,
    E::Source: EntityEventSource,
{
    if !world.is_alive(target) || !E::Source::present(world, target) {
        return Err(super::listeners::ListenerError::MissingSource { entity: target }.into());
    }
    if world.has::<Provider<E>>(target) {
        return Err(RuntimeInstallError::DuplicateRequest {
            event: core::any::type_name::<E>(),
        });
    }
    let provider = prepare(world, callback)?;
    world.insert(target, provider);
    Ok(())
}

pub(crate) fn invoke<E, D>(
    world: &mut World,
    target: Entity,
    payload: &E,
) -> Result<D, RequestError>
where
    D: 'static,
    E: Event<Route = EntityRequest<D>>,
    E::Source: EntityEventSource,
{
    resolve(world, target)?.invoke(world, payload)
}

enum Origin {
    Explicit,
    View(ViewInputGuard),
}

pub(crate) struct ResolvedRequest<E: Event> {
    owner: WorldId,
    target: Entity,
    provider: Provider<E>,
    origin: Origin,
    source_generation: Option<u64>,
    retained: Option<InputLease>,
}

#[inline(never)]
fn validate_meta(
    world: &World,
    owner: WorldId,
    target: Entity,
    origin: &Origin,
    source_kind: Option<TypeId>,
    source_generation: Option<u64>,
    retained: Option<InputLease>,
) -> Result<(), RequestError> {
    if owner != world.id()
        || retained.is_some_and(|lease| !lease.valid(world))
        || source_kind.and_then(|kind| world.component_generation(target, kind))
            != source_generation
        || matches!(origin, Origin::View(guard) if !guard.valid(world, target))
    {
        return Err(RequestError::Unavailable);
    }
    Ok(())
}

#[inline(never)]
fn resolve_preflight(
    world: &World,
    target: Entity,
    source_present: fn(&World, Entity) -> bool,
    source_kind: Option<TypeId>,
) -> Result<(Option<u64>, Option<InputLease>), RequestError> {
    if !super::listeners::InputBranch::scan(world, target)
        .map_err(|_| RequestError::Unavailable)?
        .allowed()
        || !source_present(world, target)
        || !crate::ui::retained::enabled(world, target)
    {
        return Err(RequestError::Unavailable);
    }
    let source_generation = match source_kind {
        Some(kind) => Some(
            world
                .component_generation(target, kind)
                .ok_or(RequestError::Unavailable)?,
        ),
        None => None,
    };
    Ok((source_generation, InputLease::capture(world, target)))
}

#[inline(never)]
fn find_view_request_hook(
    world: &World,
    target: Entity,
    kind: TypeId,
) -> Result<(Rc<dyn Any>, ViewInputGuard), RequestError> {
    let mut selected: Option<(Rc<dyn Any>, ViewInputGuard)> = None;
    if let Some(registry) = world.resource::<ViewRegistry>() {
        for view in registry.iter() {
            let Some(inputs) = view.inputs() else {
                continue;
            };
            let Some(guard) =
                crate::ui::lifecycle::view_input_guard(world, target, view.registration_id())
            else {
                continue;
            };
            let state = inputs.try_borrow().map_err(|_| RequestError::Busy)?;
            let InputState::Ready(inputs) = &*state else {
                continue;
            };
            for hook in &inputs.requests {
                if hook.kind != kind {
                    continue;
                }
                if selected.is_some() {
                    return Err(RequestError::Ambiguous);
                }
                selected = Some((Rc::clone(&hook.callback), guard));
                break;
            }
        }
    }
    selected.ok_or(RequestError::Unsupported)
}

impl<E, D> ResolvedRequest<E>
where
    D: 'static,
    E: Event<Route = EntityRequest<D>>,
    E::Source: EntityEventSource,
{
    pub(crate) fn invoke(&self, world: &mut World, payload: &E) -> Result<D, RequestError> {
        self.validate(world)?;
        let result = self.provider.0.invoke(world, self.target, payload)?;
        self.validate(world)?;
        Ok(result)
    }

    pub(crate) fn validate(&self, world: &World) -> Result<(), RequestError> {
        validate_meta(
            world,
            self.owner,
            self.target,
            &self.origin,
            E::Source::component_kind(),
            self.source_generation,
            self.retained,
        )?;
        let current = resolve::<E, D>(world, self.target)?;
        if !Rc::ptr_eq(&self.provider.0, &current.provider.0) {
            return Err(RequestError::Unavailable);
        }
        Ok(())
    }
}

pub(crate) fn resolve<E, D>(
    world: &World,
    target: Entity,
) -> Result<ResolvedRequest<E>, RequestError>
where
    D: 'static,
    E: Event<Route = EntityRequest<D>>,
    E::Source: EntityEventSource,
{
    let (source_generation, retained) = resolve_preflight(
        world,
        target,
        E::Source::present,
        E::Source::component_kind(),
    )?;
    if let Some(provider) = world.get::<Provider<E>>(target).cloned() {
        return Ok(ResolvedRequest {
            owner: world.id(),
            target,
            provider,
            origin: Origin::Explicit,
            source_generation,
            retained,
        });
    }
    let (callback, guard) = find_view_request_hook(world, target, TypeId::of::<E>())?;
    let provider = callback
        .downcast_ref::<Provider<E>>()
        .expect("request hook preserves payload identity")
        .clone();
    Ok(ResolvedRequest {
        owner: world.id(),
        target,
        provider,
        origin: Origin::View(guard),
        source_generation,
        retained,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/request/tests.rs"]
mod tests;
