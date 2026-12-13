//! Unified per-`App` [`ModuleRegistry`] linker for cross-module compose exports
//! and [`mirui::api::NativeApi`] descriptions/thunks.

use alloc::string::String;
use alloc::vec::Vec;

use mirui::ecs::{Entity, World};
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::FlexDirection;
use mirui::ui::{Children, Parent, Style, Widget};
use mirui_schema::widget::DefaultDirection;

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

/// Per-`App` linker registry holding cross-module compose exports and native APIs.
///
/// Strictly scoped to one `VmRuntime` / `World` with zero global static state.
#[derive(Default)]
pub struct ModuleRegistry {
    /// Exported `.mirx` compose entries indexed by `(module_namespace, export_name, provider)`.
    module_composes: Vec<(String, String, ModuleId)>,
    natives: crate::native::NativeRegistry,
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
        for &vtable in N::module_assets() {
            self.register_asset_vtable(vtable);
        }
        Ok(())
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
        self.natives.register_parts(desc, thunks)
    }

    /// Registered dependencies and thunks. With `native-catalog`, this also
    /// implements [`mirui::api::ApiCatalog`] for reflection.
    pub fn natives(&self) -> &crate::native::NativeRegistry {
        &self.natives
    }
}
