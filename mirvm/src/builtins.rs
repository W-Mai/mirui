//! Event callback and construction bridges for `mirvm` dynamic modules.
//!
//! Typed modules bind framework and extension events through their `NativeApi`
//! `EventBind` callables (using [`event_handler`]), module-defined events through
//! [`bind_module_event`], and `PageView` / `NavigationStack` page factories
//! through [`bind_create_page`].

use mirui::__macro_support::{DeferredCommands, NodeContext, install_entity_event};
use mirui::ecs::{CommandCapacity, CommandCommitError, DeferredOperation, Entity, World};
use mirui::input::event::contract::Event;
use mirui::types::Fixed;
use mirui::ui::widgets::navigation::NavigationStack;
use mirui::ui::widgets::page_view::PageView;

use crate::error::VmError;
use crate::exec::ExecContext;
use crate::linker::EventBindTarget;
use crate::runtime::{CaptureRecord, VmRuntime, install_pending_effects};
use crate::val::{Val, ValTag};

/// The route of a module's page widget, held erased.
type Route = mirui::api::DynValue<0>;

/// Run a bound event handler with the binding's optional capture record as its
/// arguments.
#[allow(clippy::too_many_arguments)]
fn invoke_event_fn_with(
    world: &mut World,
    target_entity: Entity,
    bind: EventBindTarget,
    event_fields: [Val; 4],
    event_origin: Option<Entity>,
    commands: Option<DeferredCommands<'_>>,
    event: &dyn core::any::Any,
    record: Option<&CaptureRecord>,
) -> bool {
    let ctx = ExecContext {
        event_fields,
        event_origin,
        compose_args: bind.compose_args,
        self_entity: Some(target_entity),
        default_model_slot: bind.default_model_slot,
        ..ExecContext::default()
    };
    run_event(world, bind, commands, event, |rt, world| match record {
        Some(record) => record.with_args(rt, bind.module_id, ctx, |rt, args, ctx| {
            rt.run_staged(world, bind.module_id, bind.fn_id, args, ctx)
        }),
        None => rt.run_staged(world, bind.module_id, bind.fn_id, &[], ctx),
    })
}

/// Run an event callback and return whether it consumed the event, as a
/// native callback's result decides it (`EventResult`): `()` and `true`
/// consume, `false` lets the event bubble on. A callback that faults
/// consumes it: native code has no faulting callback to compare with.
fn run_event(
    world: &mut World,
    bind: EventBindTarget,
    commands: Option<DeferredCommands<'_>>,
    event: &dyn core::any::Any,
    run: impl FnOnce(&mut VmRuntime, &mut World) -> Result<Val, VmError>,
) -> bool {
    let mut consumed = true;
    let result = VmRuntime::with_runtime_checked(world, |rt, world| {
        // Native calls in the handler read the event; it outlives the run.
        rt.current_event = Some(event as *const dyn core::any::Any);
        let result = run(rt, world);
        rt.current_event = None;
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                rt.discard_staged_commands();
                return Err(error);
            }
        };
        consumed = value.tag != ValTag::Bool as u8 || value.as_bool().unwrap_or(true);
        if commands.is_none() {
            rt.flush_staged_commands_direct(world)?;
            return Ok(false);
        }
        Ok(rt.has_staged_commands())
    });
    if let (Ok(true), Some(mut commands)) = (result.as_ref(), commands) {
        commands.enqueue(CommitEventCommands);
        return consumed;
    }
    if let Err(error) = result {
        mirui::warn!(target: "mirvm::event", "module {} callback {} faulted: {}", bind.module_id.0, bind.fn_id.0, error);
    }
    flush_event_effects(world);
    consumed
}

/// Install the effects a callback created. Signals it changed are left
/// dirty: the dispatcher flushes them after dispatch, as for a native
/// callback, so an effect they rerun (a rebuilt `$ match` arm binding its
/// own handlers) never runs while the listener table is borrowed.
fn flush_event_effects(world: &mut World) {
    install_pending_effects(world);
}

struct CommitEventCommands;

fn event_command_capacity(bind: EventBindTarget) -> Option<CommandCapacity> {
    bind.deferred
        .then(|| CommandCapacity::new().enqueue::<CommitEventCommands>(1))
}

impl DeferredOperation for CommitEventCommands {
    fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
        if let Err(error) = VmRuntime::with_runtime_checked(world, |rt, world| {
            rt.flush_staged_commands_direct(world)
        }) {
            mirui::warn!(target: "mirvm::event", "could not commit callback commands: {}", error);
        }
        flush_event_effects(world);
        Ok(())
    }
}

/// Bind `bind` to the module event with runtime `key` on `entity`: a
/// listener for the shared carrier that runs only for that key.
pub(crate) fn bind_module_event(
    world: &mut World,
    entity: Entity,
    key: u32,
    bind: EventBindTarget,
    record: Option<alloc::rc::Rc<CaptureRecord>>,
) -> Result<(), VmError> {
    let cb = crate::ModuleNotification::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::ModuleEvent",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            if event.key() == key {
                invoke_event_fn_with(
                    world,
                    target,
                    bind,
                    [Val::UNIT; 4],
                    None,
                    commands,
                    event,
                    record.as_deref(),
                );
            }
        },
    );
    install_entity_event(world, entity, crate::ModuleNotification::EVENT, cb);
    Ok(())
}

/// Run a `WidgetConstruction` event handler (such as `LazyList::CreateCell`),
/// exposing the event for `CallableRef::EventPayload` and returning the newly
/// constructed child entity.
fn invoke_construction_fn(
    world: &mut World,
    target: Entity,
    bind: EventBindTarget,
    event: &dyn core::any::Any,
    record: Option<&CaptureRecord>,
) -> Option<Entity> {
    let ctx = ExecContext {
        compose_args: bind.compose_args,
        self_entity: Some(target),
        default_model_slot: bind.default_model_slot,
        ..ExecContext::default()
    };
    let parent = Val::from_entity(target);
    let cell = VmRuntime::with_runtime_checked(world, |rt, world| {
        rt.current_event = Some(event as *const dyn core::any::Any);
        let result = match record {
            Some(record) => record.with_args(rt, bind.module_id, ctx, |rt, captured, ctx| {
                rt.call_inner(world, bind.module_id, bind.fn_id, captured, ctx)
            }),
            None => {
                let param_slots = rt
                    .get_module(bind.module_id)
                    .and_then(|loaded| loaded.module.view())
                    .and_then(|view| view.get_function(bind.fn_id.0))
                    .map_or(1, |f| f.param_slots);
                let args: &[Val] = if param_slots == 0 { &[] } else { &[parent] };
                rt.call_inner(world, bind.module_id, bind.fn_id, args, ctx)
            }
        };
        rt.current_event = None;
        match result {
            Ok(val) => Ok(val.as_entity().filter(|&cell| {
                cell != target
                    && world.is_alive(cell)
                    && crate::runtime::is_entity_owned_by_module(world, cell, bind.module_id)
            })),
            Err(error) => {
                rt.discard_staged_commands();
                mirui::warn!(
                    target: "mirvm::event",
                    "module {} construction callback {} faulted: {}",
                    bind.module_id.0,
                    bind.fn_id.0,
                    error
                );
                Ok(None)
            }
        }
    })
    .ok()
    .flatten();
    install_pending_effects(world);
    cell
}

/// The handler a described event's binding callable installs: it runs
/// `bind` like any other event callback, with the capture `record` as its
/// arguments; the payload is read through the event's payload callable.
pub(crate) fn event_handler(
    bind: EventBindTarget,
    record: Option<alloc::rc::Rc<CaptureRecord>>,
) -> mirui::api::EventHandler {
    let construct_record = record.clone();
    mirui::api::EventHandler {
        name: "mirvm::DescribedEvent",
        capacity: event_command_capacity(bind),
        run: alloc::rc::Rc::new(move |world, target, event, commands| {
            invoke_event_fn_with(
                world,
                target,
                bind,
                [Val::UNIT; 4],
                None,
                commands,
                event,
                record.as_deref(),
            )
        }),
        construct: Some(alloc::rc::Rc::new(move |world, target, event| {
            invoke_construction_fn(world, target, bind, event, construct_record.as_deref())
        })),
    }
}

/// Bind a `PageView<Route>::CreatePage` or `NavigationStack<Route>::CreatePage`
/// page-construction callback on `entity`.
pub(crate) fn bind_create_page(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let run_create = move |world: &mut World, route: Route, target: Entity| -> Option<Entity> {
        // The route's slots are the event payload; field 0 repeats the
        // first for a handler that reads a one-slot route as a field.
        let payload = route.raw().map(Val::from_bits);
        let page = VmRuntime::with_runtime_checked(world, |rt, world| {
            let ctx = ExecContext {
                layout_values: [Fixed::ZERO; 4],
                event_fields: [payload[0], Val::UNIT, Val::UNIT, Val::UNIT],
                event_payload: payload,
                event_origin: None,
                compose_args: bind.compose_args,
                self_entity: Some(target),
                default_model_slot: bind.default_model_slot,
                ..ExecContext::default()
            };
            let parent_val = Val::from_entity(target);
            Ok(rt
                .call_inner(world, bind.module_id, bind.fn_id, &[parent_val], ctx)?
                .as_entity()
                .filter(|&page| {
                    page != target
                        && world.is_alive(page)
                        && crate::runtime::is_entity_owned_by_module(world, page, bind.module_id)
                }))
        })
        .inspect_err(|error| {
            mirui::warn!(
                target: "mirvm::event",
                "module {} page callback {} faulted: {}",
                bind.module_id.0,
                bind.fn_id.0,
                error
            );
        })
        .ok()
        .flatten();
        install_pending_effects(world);
        page
    };
    if world.has::<PageView<Route>>(entity) {
        let cb = PageView::<Route>::CreatePage.__bind_world_decision::<NodeContext>(
            "mirvm::PageView::CreatePage",
            move |world, event, target| run_create(world, *event.route(), target),
        );
        install_entity_event(world, entity, PageView::<Route>::CreatePage, cb);
        return Ok(());
    }
    if world.has::<NavigationStack<Route>>(entity) {
        let cb = NavigationStack::<Route>::CreatePage.__bind_world_decision::<NodeContext>(
            "mirvm::NavigationStack::CreatePage",
            move |world, event, target| run_create(world, *event.route(), target),
        );
        install_entity_event(world, entity, NavigationStack::<Route>::CreatePage, cb);
        return Ok(());
    }
    Err(VmError::TypeMismatch)
}
