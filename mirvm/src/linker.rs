//! Unified per-`App` `ModuleRegistry` linker for 3×3 (`host` / `rs` / `mirx`) interop
//! and data-driven widget / event / property dispatch.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::ecs::{Entity, World};
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::FlexDirection;
use mirui::ui::{Children, Parent, Style, Widget};
use mirui_schema::extension::{EXTENSION_ID_BASE, ExtensionEnchantDesc, ExtensionSchema};
use mirui_schema::widget::DefaultDirection;

use crate::error::VmError;
use crate::format::ModuleView;
use crate::model::ModelSlotId;
use crate::runtime::{FnId, ModuleId};
use crate::val::{ScratchBuf, TempArena, Val};

/// Copy-only target descriptor passed to registered event binders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventBindTarget {
    pub deferred: bool,
    pub module_id: ModuleId,
    pub fn_id: FnId,
    pub default_model_slot: Option<ModelSlotId>,
    pub compose_args: [Val; 8],
}

/// Zero-allocation widget factory registered in [`ModuleRegistry`].
pub type WidgetSpawnerFn = fn(&mut World, Entity) -> Result<Entity, VmError>;

/// Zero-allocation event binder registered in [`ModuleRegistry`].
pub type EventBinderFn = fn(&mut World, Entity, EventBindTarget) -> Result<(), VmError>;

/// Zero-allocation property applier registered in [`ModuleRegistry`] for extension
/// or overridden properties.
pub type PropApplierFn =
    fn(&mut World, Entity, Val, ModuleView<'_>, &TempArena, &ScratchBuf) -> Result<(), VmError>;

/// Apply one component enchant with arguments borrowed from the current evaluation.
pub type EnchantApplierFn =
    fn(&mut World, Entity, &[Val], ModuleView<'_>, &TempArena, &ScratchBuf) -> Result<(), VmError>;

/// Canonical widget-entity scaffolding shared by both built-in and plugin widget spawners.
pub fn spawn_widget_entity(
    world: &mut World,
    parent: Entity,
    default_direction: DefaultDirection,
    greedy_viewport: bool,
    clips_children: bool,
    init: impl FnOnce(&mut World, Entity),
) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, Widget);
    world.insert(entity, Children(Vec::new()));
    let mut style = Style::default();
    match default_direction {
        DefaultDirection::Row => style.layout.direction = FlexDirection::Row,
        DefaultDirection::Column => style.layout.direction = FlexDirection::Column,
        DefaultDirection::Stack => style.layout.direction = FlexDirection::Stack,
    }
    if greedy_viewport {
        style.layout.grow = Fixed::ONE;
        style.layout.min_width = Dimension::ZERO;
        style.layout.min_height = Dimension::ZERO;
    }
    if clips_children {
        style.clip_children = true;
    }
    world.insert(entity, style);
    init(world, entity);
    world.insert(entity, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(entity);
    } else {
        world.insert(parent, Children(alloc::vec![entity]));
    }
    mirui::__macro_support::rank_attached_child(world, parent, entity);
    mirui::ui::attach_handlers_for(world, entity);
    entity
}

/// Host-exported `#[model(export)]` bridge invoked from `mirvm` bytecode.
pub trait HostModelBridge: 'static {
    fn schema_name(&self) -> &str;
    fn get_field(&self, world: &World, field_idx: u16) -> Result<Val, VmError>;
    fn call_method(&self, world: &mut World, method_idx: u16, args: &[Val])
    -> Result<Val, VmError>;
}

/// Host-exported `#[compose(export)]` bridge mounted from `mirvm` blueprints.
pub trait HostComposeBridge: 'static {
    fn name(&self) -> &str;
    fn mount(&self, world: &mut World, parent: Entity, args: &[Val]) -> Result<Entity, VmError>;
}

/// Host-exported function callback (`#[resource(export)]` or host utility).
pub trait HostFnBridge: 'static {
    fn name(&self) -> &str;
    fn call(&self, world: &mut World, args: &[Val]) -> Result<Val, VmError>;
}

/// Per-`App` linker registry holding widget factories, event binders, extension
/// property appliers, host bridges, cross-module exports, and extension schemas.
///
/// Strictly scoped to one `VmRuntime` / `World` with zero global static state.
#[derive(Default)]
pub struct ModuleRegistry {
    widgets: Vec<(u16, WidgetSpawnerFn)>,
    enchants: Vec<(u16, EnchantApplierFn)>,
    event_binders: Vec<(u16, EventBinderFn)>,
    prop_appliers: Vec<(u16, PropApplierFn)>,
    host_models: Vec<(String, Box<dyn HostModelBridge>)>,
    host_composes: Vec<(String, Box<dyn HostComposeBridge>)>,
    host_fns: Vec<(String, Box<dyn HostFnBridge>)>,
    /// Exported `.mirx` compose entries indexed by `(module_namespace, export_name, provider)`.
    module_composes: Vec<(String, String, ModuleId)>,
    extensions: Vec<&'static ExtensionSchema>,
    natives: crate::native::NativeRegistry,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_enchant(&mut self, enchant_id: u16, applier: EnchantApplierFn) {
        if let Some(entry) = self.enchants.iter_mut().find(|entry| entry.0 == enchant_id) {
            entry.1 = applier;
        } else {
            self.enchants.push((enchant_id, applier));
        }
    }

    pub fn enchant_applier(&self, enchant_id: u16) -> Option<EnchantApplierFn> {
        self.enchants
            .iter()
            .find(|entry| entry.0 == enchant_id)
            .map(|entry| entry.1)
    }

    pub(crate) fn extension_enchant(
        &self,
        enchant_id: u16,
    ) -> Option<&'static ExtensionEnchantDesc> {
        let local_id = enchant_id.checked_sub(EXTENSION_ID_BASE)?;
        self.extensions
            .iter()
            .flat_map(|schema| schema.enchants)
            .find(|desc| desc.local_id == local_id)
    }

    /// Register or override a widget spawner for `widget_id` (built-in or extension).
    pub fn register_widget(&mut self, widget_id: u16, spawner: WidgetSpawnerFn) {
        if let Some(existing) = self.widgets.iter_mut().find(|(id, _)| *id == widget_id) {
            existing.1 = spawner;
        } else {
            self.widgets.push((widget_id, spawner));
        }
    }

    pub fn find_widget_spawner(&self, widget_id: u16) -> Option<WidgetSpawnerFn> {
        self.widgets
            .iter()
            .find(|(id, _)| *id == widget_id)
            .map(|(_, f)| *f)
    }

    /// Register or override an event binder for `event_id` (built-in or extension).
    pub fn register_event_binder(&mut self, event_id: u16, binder: EventBinderFn) {
        if let Some(existing) = self
            .event_binders
            .iter_mut()
            .find(|(id, _)| *id == event_id)
        {
            existing.1 = binder;
        } else {
            self.event_binders.push((event_id, binder));
        }
    }

    pub fn find_event_binder(&self, event_id: u16) -> Option<EventBinderFn> {
        self.event_binders
            .iter()
            .find(|(id, _)| *id == event_id)
            .map(|(_, f)| *f)
    }

    /// Register or override a property applier for `prop_id` (extension or custom override).
    pub fn register_prop_applier(&mut self, prop_id: u16, applier: PropApplierFn) {
        if let Some(existing) = self.prop_appliers.iter_mut().find(|(id, _)| *id == prop_id) {
            existing.1 = applier;
        } else {
            self.prop_appliers.push((prop_id, applier));
        }
    }

    pub fn find_prop_applier(&self, prop_id: u16) -> Option<PropApplierFn> {
        self.prop_appliers
            .iter()
            .find(|(id, _)| *id == prop_id)
            .map(|(_, f)| *f)
    }

    pub fn register_host_model(&mut self, bridge: impl HostModelBridge) {
        let key = String::from(bridge.schema_name());
        if let Some(existing) = self.host_models.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = Box::new(bridge);
        } else {
            self.host_models.push((key, Box::new(bridge)));
        }
    }

    pub fn register_host_compose(&mut self, bridge: impl HostComposeBridge) {
        let key = String::from(bridge.name());
        if let Some(existing) = self.host_composes.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = Box::new(bridge);
        } else {
            self.host_composes.push((key, Box::new(bridge)));
        }
    }

    pub fn register_host_fn(&mut self, bridge: impl HostFnBridge) {
        let key = String::from(bridge.name());
        if let Some(existing) = self.host_fns.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = Box::new(bridge);
        } else {
            self.host_fns.push((key, Box::new(bridge)));
        }
    }

    pub fn register_extension(&mut self, schema: &'static ExtensionSchema) {
        if !self
            .extensions
            .iter()
            .any(|s| s.namespace == schema.namespace && s.version == schema.version)
        {
            self.extensions.push(schema);
        }
    }

    pub fn find_host_model(&self, name: &str) -> Option<&dyn HostModelBridge> {
        self.host_models
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, b)| b.as_ref())
    }

    pub fn find_host_compose(&self, name: &str) -> Option<&dyn HostComposeBridge> {
        self.host_composes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, b)| b.as_ref())
    }

    pub fn find_host_fn(&self, name: &str) -> Option<&dyn HostFnBridge> {
        self.host_fns
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, b)| b.as_ref())
    }

    /// Register an exported `.mirx` compose under `(module_namespace, export_name)`
    /// without ever silently overwriting another module's export.
    pub fn register_module_compose(
        &mut self,
        module_namespace: &str,
        export_name: &str,
        provider: ModuleId,
    ) {
        if !self
            .module_composes
            .iter()
            .any(|(m, e, id)| *id == provider && m == module_namespace && e == export_name)
        {
            self.module_composes.push((
                String::from(module_namespace),
                String::from(export_name),
                provider,
            ));
        }
    }

    pub fn unregister_module_exports(&mut self, provider: ModuleId) {
        self.module_composes.retain(|(_, _, id)| *id != provider);
    }

    /// Resolve a `.mirx` exported compose by optional module namespace + export name.
    ///
    /// - When `namespace` is `Some(ns)`: matches `(m == ns && e == export_name)`.
    /// - When `namespace` is `None`: matches bare `e == export_name` only if unique.
    /// - Returns `Err(VmError::AmbiguousImport)` whenever 2+ loaded modules match.
    pub fn resolve_module_compose(
        &self,
        namespace: Option<&str>,
        export_name: &str,
    ) -> Result<Option<ModuleId>, VmError> {
        let mut found: Option<ModuleId> = None;
        for (m, e, id) in &self.module_composes {
            if e != export_name {
                continue;
            }
            if let Some(ns) = namespace
                && m != ns
            {
                continue;
            }
            if let Some(prev) = found {
                if prev != *id {
                    return Err(VmError::AmbiguousImport);
                }
            } else {
                found = Some(*id);
            }
        }
        Ok(found)
    }

    pub fn extensions(&self) -> &[&'static ExtensionSchema] {
        &self.extensions
    }

    /// Register a crate's `#[mirui::native]` description and thunks.
    pub fn register_native<N: mirui::api::NativeApi>(
        &mut self,
    ) -> Result<(), crate::native::NativeLinkError> {
        self.natives.register::<N>()
    }

    /// Register a description with an explicit thunk table (tests and hosts
    /// that wrap generated thunks).
    #[doc(hidden)]
    pub fn register_native_parts(
        &mut self,
        desc: &'static mirui::api::ApiDescription,
        thunks: alloc::vec::Vec<crate::native::NativeThunk>,
    ) -> Result<(), crate::native::NativeLinkError> {
        self.natives.register_parts(desc, thunks)
    }

    /// Registered native descriptions and thunks; also the compiler-facing
    /// [`mirui::api::ApiCatalog`].
    pub fn natives(&self) -> &crate::native::NativeRegistry {
        &self.natives
    }
}
