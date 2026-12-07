//! A module's views ([`ViewSchema`]) in the World's [`ViewRegistry`].
//!
//! Each is a [`dynamic_view`] over the World key of its component type, so
//! it paints and is invalidated as a native view over a native component
//! is. They share one render function and one observation hook: the view's
//! word packs `(module_id, view_idx, fn_idx)`, so paint calls run through
//! [`VmRuntime::call_paint`] and model watches subscribe each entity's
//! observed model fields through [`ViewObservationBindings`].

use alloc::vec::Vec;
use core::any::TypeId;

use mirui::__macro_support::ViewObservationBindings;
use mirui::ecs::{ComponentKey, Entity, World};
use mirui::ui::view::{PaintCtx, dynamic_view};
use mirui::ui::{ViewInvalidation, ViewRegistry};
use mirui_schema::ecs::BuiltinCompId;

use super::local_components::{key_of, local_component};
use super::{FnId, ModuleId, VmRuntime};
use crate::format::{ModuleView, ViewModelWatch, ViewSchema};
use crate::model::ModelSlotId;
use crate::val::Val;

/// The name every module view is registered under.
const NAME: &str = "ModuleView";

fn pack_data(module_id: ModuleId, view_idx: u16, fn_idx: FnId) -> u64 {
    (u64::from(module_id.0) << 32) | (u64::from(view_idx) << 16) | u64::from(fn_idx.0)
}

fn unpack_module(data: u64) -> ModuleId {
    ModuleId((data >> 32) as u32)
}

fn unpack_view_idx(data: u64) -> u16 {
    ((data >> 16) & 0xffff) as u16
}

fn unpack_fn_id(data: u64) -> FnId {
    FnId(data as u16)
}

fn render(world: &World, entity: Entity, ctx: &mut PaintCtx<'_>) {
    let data = ctx.view_data();
    let module_id = unpack_module(data);
    let fn_id = unpack_fn_id(data);
    let mut out = [Val::UNIT];
    if let Err(error) = VmRuntime::call_paint(
        world,
        module_id,
        fn_id,
        entity,
        ctx,
        &[Val::from_entity(entity)],
        &mut out,
    ) {
        mirui::warn!(
            target: "mirvm::view",
            "module {} view function {} faulted: {}",
            module_id.0,
            fn_id.0,
            error
        );
    }
}

fn resolve_watched_slot(
    rt: &VmRuntime,
    module_id: ModuleId,
    module_slots: &[ModelSlotId],
    fields: Option<&[Val]>,
    watch: ViewModelWatch,
) -> Option<ModelSlotId> {
    if watch.flags & ViewModelWatch::MODULE_MODEL != 0 {
        return module_slots.get(usize::from(watch.source)).copied();
    }
    let fields = fields?;
    let first = *fields.get(usize::from(watch.source))?;
    if watch.flags & ViewModelWatch::OPTIONAL != 0 {
        if first.is_none() {
            return None;
        }
        if ModelSlotId::of_handle(first).is_some() {
            return crate::lang::model_list::slot_of_handle(rt, module_id, first);
        }
        if first.as_u32() == Ok(1) {
            let handle = *fields.get(usize::from(watch.source) + 1)?;
            return crate::lang::model_list::slot_of_handle(rt, module_id, handle);
        }
        return None;
    }
    crate::lang::model_list::slot_of_handle(rt, module_id, first)
}

fn observe(world: &World, entity: Entity, bindings: &mut ViewObservationBindings) {
    let data = bindings.view_data();
    let module_id = unpack_module(data);
    let view_idx = unpack_view_idx(data);
    let Some(rt) = world.resource::<VmRuntime>() else {
        return;
    };
    let Some(loaded) = rt.get_module(module_id) else {
        return;
    };
    let Some(module_view) = loaded.module.view() else {
        return;
    };
    let Some(entry) = module_view.view_at(view_idx) else {
        return;
    };
    let row = local_component(world, entity, module_id, entry.component);
    let fields = row.map(|instance| instance.fields.as_slice());
    for watch in entry.watches() {
        let signal = resolve_watched_slot(rt, module_id, &loaded.model_slots, fields, watch)
            .and_then(|slot_id| rt.get_model_slot(slot_id))
            .and_then(|slot| slot.fields.get(usize::from(watch.field)))
            .filter(|field| field.observed)
            .map(|field| &field.signal);
        bindings.watch_signal_value(world, entity, signal);
    }
}

fn resolve_query_dep(
    world: &World,
    module_id: ModuleId,
    dep: u16,
    natives: &[Option<TypeId>],
) -> ComponentKey {
    if let Some(builtin) = BuiltinCompId::from_wire(dep) {
        return ComponentKey::Type(crate::ecs_bridge::component_type_id(builtin));
    }
    if let Some(ty) = crate::ecs_bridge::native_component(dep, natives) {
        return ComponentKey::Type(ty);
    }
    ComponentKey::Dynamic(key_of(world, module_id, dep).expect("a loaded module's component key"))
}

/// Register `module_id`'s views; returns their registration ids. Its
/// component types must have their keys and its native component imports
/// must be linked.
pub(super) fn register_module_views(
    world: &mut World,
    module_id: ModuleId,
    view: ModuleView<'_>,
    natives: &[Option<TypeId>],
) -> Vec<u64> {
    let mut views = Vec::new();
    if view.iter_views().next().is_none() {
        return views;
    }
    let Some(mut registry) = world.take_resource_box::<ViewRegistry>() else {
        return views;
    };
    for (view_idx, schema) in view.iter_views().enumerate() {
        let schema = schema.expect("verified view");
        let key =
            key_of(world, module_id, schema.component).expect("a loaded module's component key");
        let invalidation = if schema.invalidation == ViewSchema::LAYOUT {
            ViewInvalidation::Layout
        } else {
            ViewInvalidation::Visual
        };
        let query_deps: Vec<ComponentKey> = schema
            .query_deps()
            .map(|dep| resolve_query_dep(world, module_id, dep, natives))
            .collect();
        let watch_count = schema.watches().len();
        let observation = (watch_count > 0).then_some((observe as _, watch_count));
        views.push(registry.insert(dynamic_view(
            NAME,
            key,
            schema.priority,
            render,
            pack_data(module_id, view_idx as u16, FnId(schema.fn_idx)),
            invalidation,
            query_deps.into_boxed_slice(),
            observation,
        )));
    }
    world.put_resource_box(registry);
    views
}

/// Take out the views registered as `views`.
pub(super) fn remove_module_views(world: &mut World, views: &mut Vec<u64>) {
    for registration in views.drain(..) {
        ViewRegistry::remove(world, registration);
    }
}
