//! A module's views ([`ViewSchema`]) in the World's [`ViewRegistry`].
//!
//! Each is a [`dynamic_view`] over the World key of its component type, so
//! it paints and is invalidated as a native view over a native component
//! is. They share one render function: the view's word names the module and
//! the paint function, which runs through [`VmRuntime::call_paint`].

use alloc::vec::Vec;

use mirui::ecs::{Entity, World};
use mirui::ui::view::{PaintCtx, dynamic_view};
use mirui::ui::{ViewInvalidation, ViewRegistry};

use super::local_components::key_of;
use super::{FnId, ModuleId, VmRuntime};
use crate::format::{ModuleView, ViewSchema};
use crate::val::Val;

/// The name every module view is registered under.
const NAME: &str = "ModuleView";

fn data(module_id: ModuleId, fn_id: FnId) -> u64 {
    (u64::from(module_id.0) << 16) | u64::from(fn_id.0)
}

fn render(world: &World, entity: Entity, ctx: &mut PaintCtx<'_>) {
    let data = ctx.view_data();
    let module_id = ModuleId((data >> 16) as u32);
    let fn_id = FnId(data as u16);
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

/// Register `module_id`'s views; returns their registration ids. Its
/// component types must have their keys.
pub(super) fn register_module_views(
    world: &mut World,
    module_id: ModuleId,
    view: ModuleView<'_>,
) -> Vec<u64> {
    let mut views = Vec::new();
    if view.iter_views().next().is_none() {
        return views;
    }
    let Some(mut registry) = world.take_resource_box::<ViewRegistry>() else {
        return views;
    };
    for schema in view.iter_views() {
        let schema = schema.expect("verified view");
        let key =
            key_of(world, module_id, schema.component).expect("a loaded module's component key");
        let invalidation = if schema.invalidation == ViewSchema::LAYOUT {
            ViewInvalidation::Layout
        } else {
            ViewInvalidation::Visual
        };
        views.push(registry.insert(dynamic_view(
            NAME,
            key,
            schema.priority,
            render,
            data(module_id, FnId(schema.fn_idx)),
            invalidation,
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
