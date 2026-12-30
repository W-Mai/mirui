//! Unified per-`App` [`ModuleRegistry`] linker for cross-module compose exports
//! and [`mirui::api::NativeApi`] descriptions/thunks.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::ecs::{Entity, World};
use mirui_schema::widget::DefaultStyle;

use crate::error::VmError;
use crate::model::ModelSlotId;
use crate::runtime::{FnId, ModuleId};
use crate::val::Val;

/// Copy-only target descriptor passed to event callbacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventBindTarget {
    pub deferred: bool,
    pub module_id: ModuleId,
    pub fn_id: FnId,
    pub default_model_slot: Option<ModelSlotId>,
    pub compose_args: [Val; 8],
}

/// Canonical widget-entity scaffolding used by runtime diagnostic/placeholder
/// frames and native widget helpers.
pub fn spawn_widget_entity(
    world: &mut World,
    parent: Entity,
    rule: DefaultStyle,
    init: impl FnOnce(&mut World, Entity),
) -> Entity {
    let entity = mirui::__macro_support::WidgetBuilder::new(world).id();
    init(world, entity);
    mirui::__macro_support::initialize(world, entity, rule, 0, 0, false);
    mirui::__macro_support::finish_widget_static(world, parent, entity);
    entity
}

/// Per-`App` linker registry holding cross-module compose exports and native APIs.
///
/// Strictly scoped to one `VmRuntime` / `World` with zero global static state.
#[derive(Default)]
pub struct ModuleRegistry {
    /// Exported `.mirx` compose entries indexed by `(module_namespace, export_name, provider)`.
    module_composes: Vec<(String, String, ModuleId)>,
    natives: crate::native::NativeRegistry,
    native_host_models: Vec<Rc<crate::inspect::native::NativeHostApi>>,
    module_assets: Vec<mirui::api::ModuleAssetVtable>,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start with exactly the selected native calls and their asset decoders.
    pub fn from_profile(profile: crate::NativeProfile) -> Self {
        use crate::native::profile::Source;
        let apis = match profile.0 {
            Source::Standard(build) => return build(),
            Source::Selected(apis) => apis,
        };
        let mut registry = Self::new();
        for api in apis {
            api.install(&mut registry.natives);
            for &asset in (api.assets)() {
                registry.register_asset_vtable(asset);
            }
        }
        registry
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

    /// Register a crate's `#[mirui::native]` description, thunks, and declared module assets.
    pub fn register_native<N: mirui::api::NativeApi>(
        &mut self,
    ) -> Result<(), crate::native::NativeLinkError> {
        self.natives.register::<N>()?;
        // Gate host-singleton reflection at compile time so namespaces without
        // `HOST_SINGLETON` models never retain their full `ApiDescription` in `.rodata`.
        if const { N::BINDING.description.has_host_singletons() } {
            self.register_native_host_models(
                N::BINDING.description,
                N::thunks::<crate::native::VmAbi>(),
            );
        }
        for &vtable in N::module_assets() {
            self.register_asset_vtable(vtable);
        }
        Ok(())
    }

    fn register_native_host_models(
        &mut self,
        desc: &'static mirui::api::ApiDescription,
        thunks: &[crate::native::NativeThunk],
    ) {
        let Some(plan) = crate::inspect::native::NativeHostApi::build(desc, thunks) else {
            return;
        };
        if let Some(slot) = self
            .native_host_models
            .iter_mut()
            .find(|existing| existing.namespace() == plan.namespace())
        {
            *slot = plan;
        } else {
            self.native_host_models.push(plan);
        }
    }

    pub(crate) fn native_host_models(&self) -> &[Rc<crate::inspect::native::NativeHostApi>] {
        &self.native_host_models
    }

    /// Register one [`mirui::api::ModuleAsset`] decoder/lifecycle vtable.
    pub fn register_asset<A: mirui::api::ModuleAsset>(&mut self) {
        self.register_asset_vtable(mirui::api::module_asset_vtable::<A>());
    }

    pub fn register_asset_vtable(&mut self, vtable: mirui::api::ModuleAssetVtable) {
        if let Some(slot) = self
            .module_assets
            .iter_mut()
            .find(|entry| entry.kind == vtable.kind)
        {
            *slot = vtable;
        } else {
            self.module_assets.push(vtable);
        }
    }

    pub fn find_asset_vtable(&self, kind: &str) -> Option<mirui::api::ModuleAssetVtable> {
        self.module_assets
            .iter()
            .copied()
            .find(|entry| entry.kind == kind)
    }

    /// Register a description with an explicit thunk table (tests and hosts
    /// that wrap generated thunks).
    #[doc(hidden)]
    pub fn register_native_parts(
        &mut self,
        desc: &'static mirui::api::ApiDescription,
        thunks: alloc::vec::Vec<crate::native::NativeThunk>,
    ) -> Result<(), crate::native::NativeLinkError> {
        let host_plan = crate::inspect::native::NativeHostApi::build(desc, &thunks);
        self.natives.register_parts(desc, thunks)?;
        if let Some(plan) = host_plan {
            if let Some(slot) = self
                .native_host_models
                .iter_mut()
                .find(|existing| existing.namespace() == plan.namespace())
            {
                *slot = plan;
            } else {
                self.native_host_models.push(plan);
            }
        }
        Ok(())
    }

    /// Register a runtime-loaded [`mirui::api::ApiDescription`] backed by a
    /// stateful [`crate::native::DynamicNativeHandler`].
    pub fn register_dynamic_native(
        &mut self,
        desc: &'static mirui::api::ApiDescription,
        handler: alloc::boxed::Box<dyn crate::native::DynamicNativeHandler>,
    ) -> Result<(), crate::native::NativeLinkError> {
        self.natives.register_dynamic_api(desc, handler)
    }

    /// Remove all dynamically registered `.mrapi` handlers while keeping static APIs.
    pub fn clear_dynamic_natives(&mut self) {
        self.natives.clear_dynamic_apis();
    }

    /// Registered dependencies and thunks. With `native-catalog`, this also
    /// implements [`mirui::api::ApiCatalog`] for reflection.
    pub fn natives(&self) -> &crate::native::NativeRegistry {
        &self.natives
    }
}
