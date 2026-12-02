//! Instance-isolated [`VmRuntime`], zero-AST-alloc blueprint mounter, Copy-only
//! closures, atomic hot-reload (`ModelSlotId`), and co-packaged asset scoping.

use alloc::borrow::Cow;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use mirui::__macro_support::{LayoutBinding, with_world, with_world_scope};
use mirui::app::{App, RendererFactory};
use mirui::core::cache::MaxSize;
use mirui::core::i18n::{I18n, Locale, Localized, TranslationLayerId};
use mirui::core::reactive::{Signal, effect_with_widget};
use mirui::core::resource::ResourceManager;
use mirui::ecs::{Entity, World};
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::path::{Path, PathId, PathStore};
use mirui::render::scene::{SceneOp, codec::decode_scene};
use mirui::render::texture::{ColorFormat, MirxTextureOptions, Texture};
use mirui::surface::Surface;
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::Padding;
use mirui::ui::property::{apply_to_world, prop};
use mirui::ui::widgets::{Icon, ImageSource, Text};
use mirui::ui::{Children, LayoutAxis, LayoutDependency, NamedId, Style, despawn_subtree};
use mirui_schema::event::EventId;
use mirui_schema::prop::PropId;

use crate::error::VmError;
use crate::exec::{DEFAULT_FUEL, ExecContext, apply_val_to_prop, exec_function, resolve_str_val};
use crate::format::{BlueprintOp, BundleAssetKind, ModuleView, VerifyLimits, verify_module};
use crate::linker::{
    EventBindTarget, EventBinderFn, ModuleRegistry, PropApplierFn, WidgetSpawnerFn,
};
use crate::model::{DynamicModelSlot, ModelSlotId};
use crate::val::{ScratchBuf, TempArena, Val};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModuleId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FnId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MountId(pub u32);

struct ActiveMount {
    id: MountId,
    module_id: ModuleId,
    parent: Entity,
    compose_name: String,
    args: Vec<Val>,
    roots: Vec<Entity>,
}

struct ScopedAssets {
    i18n_layers: Vec<TranslationLayerId>,
    font_tokens: Vec<String>,
    image_tokens: Vec<String>,
    vector_assets: Vec<(String, Option<PathId>, Path)>,
}

impl ScopedAssets {
    fn new() -> Self {
        Self {
            i18n_layers: Vec::new(),
            font_tokens: Vec::new(),
            image_tokens: Vec::new(),
            vector_assets: Vec::new(),
        }
    }

    fn unload(&mut self, world: &mut World) {
        self.unload_except(world, None);
    }

    fn unload_except(&mut self, world: &mut World, keep: Option<&ScopedAssets>) {
        if let Some(i18n) = world.resource_mut::<I18n>() {
            for layer in self.i18n_layers.drain(..) {
                i18n.unregister_layer(layer);
            }
        } else {
            self.i18n_layers.clear();
        }
        if let Some(fonts) = world.resource::<FontManager>() {
            for token in self.font_tokens.drain(..) {
                let retained = keep.is_some_and(|k| k.font_tokens.iter().any(|t| t == &token));
                if !retained {
                    fonts.remove_token(&token);
                }
            }
        } else {
            self.font_tokens.clear();
        }
        if let Some(images) = world.resource::<ResourceManager<Texture<'static>>>() {
            for token in self.image_tokens.drain(..) {
                let retained = keep.is_some_and(|k| k.image_tokens.iter().any(|t| t == &token));
                if !retained {
                    images.remove_token(&token);
                }
            }
        } else {
            self.image_tokens.clear();
        }
        if let Some(paths) = world.resource_mut::<PathStore>() {
            for (_, path_id, _) in self.vector_assets.drain(..) {
                if let Some(id) = path_id {
                    let _ = paths.remove(id);
                }
            }
        } else {
            self.vector_assets.clear();
        }
    }
}

pub(crate) struct LoadedModule {
    pub(crate) id: ModuleId,
    pub(crate) namespace: String,
    pub(crate) mrvm_bytes: Rc<[u8]>,
    pub(crate) model_slots: Vec<ModelSlotId>,
    timer_entities: Vec<Entity>,
    assets: ScopedAssets,
}

impl LoadedModule {
    pub(crate) fn view(&self) -> ModuleView<'_> {
        crate::format::verify_module_unchecked_slice(&self.mrvm_bytes)
    }
}

struct DynamicSignalSlot {
    value: Val,
    signal: Signal<u32>,
    owner_module: ModuleId,
}

pub(crate) const MAX_STRING_SLOT_BYTES: usize = 256;
const DEFAULT_STRING_SLOT_CAP: usize = 64;

pub(crate) struct DynamicStringSlot {
    pub(crate) buf: String,
    owner_module: ModuleId,
}

#[derive(Clone, Copy)]
enum PendingEffectKind {
    Prop {
        prop_id: u16,
        fn_id: FnId,
    },
    Text {
        fn_id: FnId,
    },
    Walk {
        count_fn_id: FnId,
        item_bp_idx: u16,
        var_arg_idx: u8,
    },
    MirrorSource {
        const_idx: u16,
    },
}

#[derive(Clone, Copy)]
struct PendingEffect {
    entity: Entity,
    module_id: ModuleId,
    default_model_slot: Option<ModelSlotId>,
    compose_args: [Val; 8],
    kind: PendingEffectKind,
}

/// Per-`App` VM runtime stored as a [`World`] resource. Zero global static state.
pub struct VmRuntime {
    pub registry: ModuleRegistry,
    pub limits: VerifyLimits,
    pub fuel_budget: u32,
    pub(crate) scratch: ScratchBuf,
    pub(crate) arena: TempArena,
    modules: Vec<LoadedModule>,
    model_slots: Vec<DynamicModelSlot>,
    signal_slots: Vec<Option<DynamicSignalSlot>>,
    free_signal_slots: Vec<u32>,
    pub(crate) string_slots: Vec<Option<DynamicStringSlot>>,
    free_string_slots: Vec<u32>,
    mounts: Vec<ActiveMount>,
    pending_effects: Vec<PendingEffect>,
    next_module_id: u32,
    next_mount_id: u32,
}

impl Default for VmRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl VmRuntime {
    /// Create a widget-agnostic runtime with an empty [`ModuleRegistry`].
    ///
    /// Register only the widgets, events, and extension properties needed via
    /// `rt.registry.register_widget(...)` / `register_event_binder(...)`, or
    /// call [`crate::builtins::register_defaults`] to install mirui's catalog.
    pub fn empty() -> Self {
        Self {
            registry: ModuleRegistry::new(),
            limits: VerifyLimits::default(),
            fuel_budget: DEFAULT_FUEL,
            scratch: ScratchBuf::with_capacity(512),
            arena: TempArena::new(),
            modules: Vec::new(),
            model_slots: Vec::new(),
            signal_slots: Vec::new(),
            free_signal_slots: Vec::new(),
            string_slots: Vec::new(),
            free_string_slots: Vec::new(),
            mounts: Vec::new(),
            pending_effects: Vec::new(),
            next_module_id: 1,
            next_mount_id: 1,
        }
    }

    pub(crate) fn alloc_signal(&mut self, owner_module: ModuleId, initial: Val) -> u32 {
        let slot = DynamicSignalSlot {
            value: initial,
            signal: Signal::new(0),
            owner_module,
        };
        if let Some(id) = self.free_signal_slots.pop() {
            self.signal_slots[id as usize] = Some(slot);
            id
        } else {
            let id = self.signal_slots.len() as u32;
            self.signal_slots.push(Some(slot));
            id
        }
    }

    pub(crate) fn signal_get(&self, slot_id: u32) -> Result<Val, VmError> {
        let slot = self
            .signal_slots
            .get(slot_id as usize)
            .and_then(|s| s.as_ref())
            .ok_or(VmError::ModelSlotNotFound)?;
        let _ = slot.signal.get();
        Ok(slot.value)
    }

    pub(crate) fn signal_set(&mut self, slot_id: u32, value: Val) -> Result<(), VmError> {
        let slot = self
            .signal_slots
            .get_mut(slot_id as usize)
            .and_then(|s| s.as_mut())
            .ok_or(VmError::ModelSlotNotFound)?;
        if slot.value != value {
            slot.value = value;
            let rev = slot.signal.get_untracked().wrapping_add(1);
            slot.signal.set(rev);
        }
        Ok(())
    }

    fn release_module_signals(&mut self, module_id: ModuleId) {
        for (idx, slot) in self.signal_slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|s| s.owner_module == module_id) {
                *slot = None;
                self.free_signal_slots.push(idx as u32);
            }
        }
    }

    pub(crate) fn alloc_string_slot(&mut self, owner_module: ModuleId, initial: &str) -> u32 {
        let cap = initial
            .len()
            .clamp(DEFAULT_STRING_SLOT_CAP, MAX_STRING_SLOT_BYTES);
        let mut buf = String::with_capacity(cap);
        let take = clamp_utf8_len(initial, MAX_STRING_SLOT_BYTES);
        buf.push_str(&initial[..take]);
        let entry = DynamicStringSlot { buf, owner_module };
        if let Some(id) = self.free_string_slots.pop() {
            self.string_slots[id as usize] = Some(entry);
            id
        } else {
            let id = self.string_slots.len() as u32;
            self.string_slots.push(Some(entry));
            id
        }
    }

    pub(crate) fn string_get(&self, slot_id: u32) -> Result<&str, VmError> {
        self.string_slots
            .get(slot_id as usize)
            .and_then(|s| s.as_ref())
            .map(|s| s.buf.as_str())
            .ok_or(VmError::TypeMismatch)
    }

    pub(crate) fn string_assign_in_place(
        &mut self,
        slot_id: u32,
        src: &str,
    ) -> Result<bool, VmError> {
        let slot = self
            .string_slots
            .get_mut(slot_id as usize)
            .and_then(|s| s.as_mut())
            .ok_or(VmError::TypeMismatch)?;
        let take = clamp_utf8_len(src, MAX_STRING_SLOT_BYTES);
        let slice = &src[..take];
        if slot.buf.as_str() == slice {
            return Ok(false);
        }
        slot.buf.clear();
        slot.buf.push_str(slice);
        Ok(true)
    }

    pub(crate) fn string_push_in_place(
        &mut self,
        slot_id: u32,
        suffix: &str,
    ) -> Result<bool, VmError> {
        let slot = self
            .string_slots
            .get_mut(slot_id as usize)
            .and_then(|s| s.as_mut())
            .ok_or(VmError::TypeMismatch)?;
        let remaining = MAX_STRING_SLOT_BYTES.saturating_sub(slot.buf.len());
        let take = clamp_utf8_len(suffix, remaining);
        if take == 0 {
            return Ok(false);
        }
        slot.buf.push_str(&suffix[..take]);
        Ok(true)
    }

    pub(crate) fn string_clear_in_place(&mut self, slot_id: u32) -> Result<bool, VmError> {
        let slot = self
            .string_slots
            .get_mut(slot_id as usize)
            .and_then(|s| s.as_mut())
            .ok_or(VmError::TypeMismatch)?;
        if slot.buf.is_empty() {
            return Ok(false);
        }
        slot.buf.clear();
        Ok(true)
    }

    fn release_module_strings(&mut self, module_id: ModuleId) {
        for (idx, slot) in self.string_slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|s| s.owner_module == module_id) {
                *slot = None;
                self.free_string_slots.push(idx as u32);
            }
        }
    }

    /// Read a module's pooled dynamic string slot (for host inspection & tests).
    pub fn read_string_slot(&self, slot_id: u32) -> Option<&str> {
        self.string_get(slot_id).ok()
    }

    /// Create a runtime pre-populated with mirui's default widget and event registrations
    /// when the `builtins` feature is enabled (empty otherwise).
    pub fn new() -> Self {
        #[allow(unused_mut)]
        let mut rt = Self::empty();
        #[cfg(feature = "builtins")]
        crate::builtins::register_defaults(&mut rt.registry);
        rt
    }

    pub fn find_vector_asset(&self, name: &str) -> Option<&Path> {
        for module in &self.modules {
            if let Some((_, _, path)) = module
                .assets
                .vector_assets
                .iter()
                .find(|(n, _, _)| n == name)
            {
                return Some(path);
            }
        }
        None
    }

    pub(crate) fn apply_prop_by_id(
        &self,
        world: &mut World,
        entity: Entity,
        prop_id: u16,
        val: Val,
        view: ModuleView<'_>,
        arena: &TempArena,
    ) -> Result<(), VmError> {
        if let Some(applier) = self.registry.find_prop_applier(prop_id) {
            return applier(world, entity, val, view, arena, &self.scratch);
        }
        let prop = PropId::from_u16(prop_id).ok_or(VmError::TypeMismatch)?;
        if prop == PropId::ImageSource {
            let name = resolve_str_val(val, view, &self.scratch, &self.string_slots)?;
            if let Some(path) = self.find_vector_asset(name) {
                if let Some(icon) = world.get_mut::<Icon>(entity) {
                    icon.path = path.clone();
                    world.invalidate_visual(entity);
                } else {
                    apply_to_world::<prop::ImageSource>(
                        world,
                        entity,
                        ImageSource::Vector(path.clone()),
                    );
                }
                return Ok(());
            }
        }
        if prop == PropId::TextColor
            && (world.has::<mirui::ui::widgets::Image>(entity) || world.has::<Icon>(entity))
        {
            let color = val.as_themed_color_with(|idx| view.get_str(idx))?;
            if let Some(img) = world.get_mut::<mirui::ui::widgets::Image>(entity) {
                img.color = color;
            }
            if let Some(icon) = world.get_mut::<Icon>(entity) {
                icon.color = color;
            }
            world.invalidate_visual(entity);
            return Ok(());
        }
        apply_val_to_prop(
            world,
            entity,
            prop,
            val,
            view,
            arena,
            &self.scratch,
            &self.string_slots,
        )
    }

    pub fn with_fuel(mut self, fuel: u32) -> Self {
        self.fuel_budget = fuel;
        self
    }

    pub fn with_verify_limits(mut self, limits: VerifyLimits) -> Self {
        self.limits = limits;
        self
    }

    pub(crate) fn get_module(&self, id: ModuleId) -> Option<&LoadedModule> {
        self.modules.iter().find(|m| m.id == id)
    }

    pub fn get_model_slot(&self, id: ModelSlotId) -> Option<&DynamicModelSlot> {
        self.model_slots.get(id.0 as usize)
    }

    pub fn get_model_slot_mut(&mut self, id: ModelSlotId) -> Option<&mut DynamicModelSlot> {
        self.model_slots.get_mut(id.0 as usize)
    }

    pub fn module_model_slots(&self, id: ModuleId) -> Option<&[ModelSlotId]> {
        self.get_module(id).map(|m| m.model_slots.as_slice())
    }

    pub fn module_namespace(&self, id: ModuleId) -> Option<&str> {
        self.get_module(id).map(|m| m.namespace.as_str())
    }

    pub fn active_mount_count(&self) -> usize {
        self.mounts.len()
    }

    /// Ensure a [`VmRuntime`] resource exists on `world`.
    pub fn ensure_installed(world: &mut World) {
        if world.resource::<VmRuntime>().is_none() {
            world.insert_resource(VmRuntime::new());
        }
    }

    /// Instantiate a validated [`crate::resources::MirxModule`] into `world`'s
    /// isolated [`VmRuntime`]. Does not assume the module contains UI.
    pub fn instantiate_module(
        world: &mut World,
        module: &crate::resources::MirxModule,
    ) -> Result<ModuleId, VmError> {
        Self::instantiate_module_with_namespace(world, module, None)
    }

    /// Instantiate a validated [`crate::resources::MirxModule`] with an optional
    /// explicit namespace override (used by `ModuleResourcesPlugin` token binding).
    pub fn instantiate_module_with_namespace(
        world: &mut World,
        module: &crate::resources::MirxModule,
        namespace_override: Option<&str>,
    ) -> Result<ModuleId, VmError> {
        if module.is_empty() {
            return Err(VmError::MissingModuleChunk);
        }
        Self::ensure_installed(world);
        let mrvm_bytes = module.mrvm_rc();
        let mirx_container = module.mirx_container_rc();
        world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.load_mrvm_inner(world, mrvm_bytes, mirx_container, namespace_override)
            })
            .expect("VmRuntime installed")
    }

    /// Load raw verified `MRVM` bytecode directly (without MIRX container wrapper).
    pub fn load_mrvm(world: &mut World, mrvm_bytes: Rc<[u8]>) -> Result<ModuleId, VmError> {
        Self::ensure_installed(world);
        world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.load_mrvm_inner(world, mrvm_bytes, None, None)
            })
            .expect("VmRuntime installed")
    }

    /// Resolve a loaded module by optional namespace + exported compose name.
    pub fn resolve_compose_module(
        world: &World,
        namespace: Option<&str>,
        export_name: &str,
    ) -> Result<Option<ModuleId>, VmError> {
        let Some(rt) = world.resource::<VmRuntime>() else {
            return Ok(None);
        };
        rt.registry.resolve_module_compose(namespace, export_name)
    }

    /// Mount an exported compose function under `parent`, returning a [`MountId`].
    pub fn mount(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError> {
        Self::mount_module_at(world, parent, module_id, compose_name, args, None)
    }

    /// Mount an exported compose under `parent`, optionally inserting right before
    /// `next_sibling`, returning `(MountId, first_root_entity)`.
    pub(crate) fn mount_module_returning_root(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        next_sibling: Option<Entity>,
    ) -> Result<(MountId, Entity), VmError> {
        let res = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.mount_inner(world, parent, module_id, compose_name, args, next_sibling)
            })
            .ok_or(VmError::ModuleNotFound)?;
        if res.is_ok() {
            install_pending_effects(world);
        }
        res
    }

    pub(crate) fn mount_module_at(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        next_sibling: Option<Entity>,
    ) -> Result<MountId, VmError> {
        Self::mount_module_returning_root(
            world,
            parent,
            module_id,
            compose_name,
            args,
            next_sibling,
        )
        .map(|(id, _)| id)
    }

    /// Invoke any function inside a loaded module (zero heap allocation on hot path).
    pub fn call(
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
    ) -> Result<Val, VmError> {
        let res = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                let default_model_slot = rt
                    .get_module(module_id)
                    .and_then(|m| m.model_slots.first().copied());
                let ctx = ExecContext {
                    default_model_slot,
                    ..ExecContext::default()
                };
                rt.call_inner(world, module_id, fn_id, args, ctx)
            })
            .ok_or(VmError::ModuleNotFound)?;
        install_pending_effects(world);
        res
    }

    /// Atomically hot-reload a loaded module from a validated [`crate::resources::MirxModule`].
    ///
    /// Pre-verifies the new package BEFORE touching any mounted UI or model state:
    /// if verification fails, the existing UI and state remain untouched. On success,
    /// preserves every [`ModelSlotId`] in place, remounts active roots at their original
    /// sibling indices inside each live parent, prunes dead-parent mounts, and releases
    /// obsolete co-packaged assets.
    pub fn reload_module(
        world: &mut World,
        module_id: ModuleId,
        new_module: &crate::resources::MirxModule,
    ) -> Result<(), VmError> {
        Self::reload_module_with_namespace(world, module_id, new_module, None)
    }

    pub fn reload_module_with_namespace(
        world: &mut World,
        module_id: ModuleId,
        new_module: &crate::resources::MirxModule,
        namespace_override: Option<&str>,
    ) -> Result<(), VmError> {
        if new_module.is_empty() {
            return Err(VmError::MissingModuleChunk);
        }
        let mrvm_rc = new_module.mrvm_rc();
        let mirx_container = new_module.mirx_container_rc();
        let res = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.reload_module_inner(
                    world,
                    module_id,
                    mrvm_rc,
                    mirx_container,
                    namespace_override,
                )
            })
            .ok_or(VmError::ModuleNotFound)?;
        if res.is_ok() {
            install_pending_effects(world);
        }
        res
    }

    /// Unmount one mounted subtree and retire its widgets and effects.
    pub fn unmount(world: &mut World, mount_id: MountId) -> bool {
        world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.unmount_inner(world, mount_id)
            })
            .unwrap_or(false)
    }

    /// Unload a module, retiring all of its mounts and releasing co-packaged assets.
    pub fn unload(world: &mut World, module_id: ModuleId) -> bool {
        world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.unload_inner(world, module_id)
            })
            .unwrap_or(false)
    }

    fn load_mrvm_inner(
        &mut self,
        world: &mut World,
        mrvm_bytes: Rc<[u8]>,
        mirx_container: Option<Rc<[u8]>>,
        namespace_override: Option<&str>,
    ) -> Result<ModuleId, VmError> {
        let view = verify_module(&mrvm_bytes, &self.limits)?;
        let id = ModuleId(self.next_module_id);
        self.next_module_id = self.next_module_id.saturating_add(1);
        let namespace = String::from(
            namespace_override
                .filter(|s| !s.is_empty())
                .or_else(|| view.module_name())
                .unwrap_or(""),
        );

        let mut model_slots = Vec::new();
        for model_opt in view.iter_models() {
            let model = model_opt.expect("verified model");
            let name = view.get_str(model.name_str_idx).expect("verified str");
            let mut fields = Vec::with_capacity(usize::from(model.field_count));
            for fidx in 0..model.field_count {
                let field = model.get_field(fidx).expect("verified field");
                let fname = view.get_str(field.name_str_idx).expect("verified str");
                fields.push((fname, field.default_val, field.is_observed()));
            }
            let slot_id = ModelSlotId(self.model_slots.len() as u32);
            self.model_slots.push(DynamicModelSlot::new(name, &fields));
            model_slots.push(slot_id);
        }

        let mut assets = ScopedAssets::new();
        if let Some(container) = mirx_container {
            mount_bundle_assets(world, view, container, &mut assets)?;
        }

        for i in 0..view.export_count() {
            if let Some(exp) = view.get_export(i)
                && exp.kind == crate::format::ExportKind::Compose
                && let Some(ename) = view.get_str(exp.name_str_idx)
            {
                self.registry.register_module_compose(&namespace, ename, id);
            }
        }

        let default_model_slot = model_slots.first().copied();
        let timer_entities = install_module_timers(world, view, id, default_model_slot);

        self.modules.push(LoadedModule {
            id,
            namespace,
            mrvm_bytes,
            model_slots,
            timer_entities,
            assets,
        });
        Ok(id)
    }

    fn reload_module_inner(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        new_mrvm_rc: Rc<[u8]>,
        new_mirx_container: Option<Rc<[u8]>>,
        namespace_override: Option<&str>,
    ) -> Result<(), VmError> {
        // 1. Atomic pre-verification BEFORE touching any live state or UI.
        let new_view = verify_module(&new_mrvm_rc, &self.limits)?;

        let mod_pos = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .ok_or(VmError::ModuleNotFound)?;

        // 2. Load new bundle assets first; fail atomically if asset loading fails.
        let mut new_assets = ScopedAssets::new();
        if let Some(container) = new_mirx_container {
            mount_bundle_assets(world, new_view, container, &mut new_assets)?;
        }

        // 3. Migrate ModelSlotIds in place so host/Bevy handles stay connected!
        let existing_slots = self.modules[mod_pos].model_slots.clone();
        let mut updated_slots = Vec::new();
        for (idx, model_opt) in new_view.iter_models().enumerate() {
            let model = model_opt.expect("verified model");
            let name = new_view.get_str(model.name_str_idx).expect("verified str");
            let mut new_fields = Vec::with_capacity(usize::from(model.field_count));
            for fidx in 0..model.field_count {
                let field = model.get_field(fidx).expect("verified field");
                let fname = new_view.get_str(field.name_str_idx).expect("verified str");
                new_fields.push((fname, field.default_val, field.is_observed()));
            }
            if let Some(&slot_id) = existing_slots
                .iter()
                .find(|&&sid| self.model_slots[sid.0 as usize].name == name)
                .or_else(|| existing_slots.get(idx))
            {
                self.model_slots[slot_id.0 as usize].migrate_schema(&new_fields);
                updated_slots.push(slot_id);
            } else {
                let slot_id = ModelSlotId(self.model_slots.len() as u32);
                self.model_slots
                    .push(DynamicModelSlot::new(name, &new_fields));
                updated_slots.push(slot_id);
            }
        }

        // 4. Prune dead-parent mounts, snapshot surviving next-sibling anchors
        //    so in-place remounting preserves exact child ordering even for
        //    mid-container mounts, and retire old subtrees.
        self.mounts.retain(|m| world.is_alive(m.parent));
        let mut all_retiring_roots: Vec<Entity> = Vec::new();
        for mount in &self.mounts {
            if mount.module_id == module_id {
                all_retiring_roots.extend_from_slice(&mount.roots);
            }
        }

        struct PendingRemount {
            id: MountId,
            parent: Entity,
            next_sibling: Option<Entity>,
            compose_name: String,
            args: Vec<Val>,
        }
        let mut remounts: Vec<PendingRemount> = Vec::new();
        for mount in &mut self.mounts {
            if mount.module_id == module_id {
                let next_sibling = mount.roots.last().and_then(|last_root| {
                    world.get::<Children>(mount.parent).and_then(|children| {
                        let pos = children.0.iter().position(|e| e == last_root)?;
                        children.0[pos + 1..]
                            .iter()
                            .copied()
                            .find(|e| !all_retiring_roots.contains(e))
                    })
                });
                for root in mount.roots.drain(..) {
                    if world.is_alive(root) {
                        despawn_subtree(world, root);
                    }
                }
                remounts.push(PendingRemount {
                    id: mount.id,
                    parent: mount.parent,
                    next_sibling,
                    compose_name: mount.compose_name.clone(),
                    args: mount.args.clone(),
                });
            }
        }
        self.release_module_signals(module_id);

        // 5. Refresh exported compose table (preserving module namespace), swap bytecode & assets.
        let new_namespace = String::from(
            namespace_override
                .filter(|s| !s.is_empty())
                .or_else(|| new_view.module_name())
                .or_else(|| {
                    let prev = self.modules[mod_pos].namespace.as_str();
                    (!prev.is_empty()).then_some(prev)
                })
                .unwrap_or(""),
        );
        self.registry.unregister_module_exports(module_id);
        for i in 0..new_view.export_count() {
            if let Some(exp) = new_view.get_export(i)
                && exp.kind == crate::format::ExportKind::Compose
                && let Some(ename) = new_view.get_str(exp.name_str_idx)
            {
                self.registry
                    .register_module_compose(&new_namespace, ename, module_id);
            }
        }
        let old_timers = core::mem::take(&mut self.modules[mod_pos].timer_entities);
        for timer_e in old_timers {
            if world.is_alive(timer_e) {
                world.despawn(timer_e);
            }
        }
        let default_model_slot = updated_slots.first().copied();
        let new_timers = install_module_timers(world, new_view, module_id, default_model_slot);
        let old_assets = core::mem::replace(&mut self.modules[mod_pos].assets, new_assets);
        self.modules[mod_pos].namespace = new_namespace;
        self.modules[mod_pos].mrvm_bytes = new_mrvm_rc;
        self.modules[mod_pos].model_slots = updated_slots;
        self.modules[mod_pos].timer_entities = new_timers;
        let mut old_assets = old_assets;
        old_assets.unload_except(world, Some(&self.modules[mod_pos].assets));

        // 6. Remount active mounts in place (preserving original sibling position).
        for PendingRemount {
            id: mount_id,
            parent,
            next_sibling,
            compose_name,
            args,
        } in remounts
        {
            if !world.is_alive(parent) {
                continue;
            }
            let before = world.get::<Children>(parent).map_or(0, |c| c.0.len());
            self.run_compose_into(world, parent, module_id, &compose_name, &args)?;
            let spawned: Vec<Entity> = world
                .get::<Children>(parent)
                .map(|c| c.0[before..].to_vec())
                .unwrap_or_default();
            reposition_spawned_before(world, parent, before, next_sibling);
            if let Some(m) = self.mounts.iter_mut().find(|m| m.id == mount_id) {
                m.roots = spawned;
            }
        }

        Ok(())
    }

    fn mount_inner(
        &mut self,
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        next_sibling: Option<Entity>,
    ) -> Result<(MountId, Entity), VmError> {
        let before = world.get::<Children>(parent).map_or(0, |c| c.0.len());
        self.run_compose_into(world, parent, module_id, compose_name, args)?;
        let roots: Vec<Entity> = world
            .get::<Children>(parent)
            .map(|c| c.0[before..].to_vec())
            .unwrap_or_default();
        reposition_spawned_before(world, parent, before, next_sibling);
        let first_root = roots.first().copied().unwrap_or(parent);
        let mount_id = MountId(self.next_mount_id);
        self.next_mount_id = self.next_mount_id.saturating_add(1);
        self.mounts.push(ActiveMount {
            id: mount_id,
            module_id,
            parent,
            compose_name: String::from(compose_name),
            args: args.to_vec(),
            roots,
        });
        Ok((mount_id, first_root))
    }

    fn run_compose_into(
        &mut self,
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError> {
        let fn_idx = {
            let loaded = self.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
            loaded
                .view()
                .find_function(compose_name)
                .ok_or(VmError::FunctionNotFound)?
        };
        let default_model_slot = self
            .get_module(module_id)
            .and_then(|m| m.model_slots.first().copied());
        let ctx = ExecContext {
            layout_values: [Fixed::ZERO; 4],
            event_fields: [Val::UNIT; 4],
            compose_args: [Val::UNIT; 8],
            self_entity: Some(parent),
            default_model_slot,
        };
        let mut call_args = Vec::with_capacity(args.len() + 1);
        call_args.push(Val::entity(parent.id, parent.generation as u16));
        call_args.extend_from_slice(args);
        self.call_inner(world, module_id, FnId(fn_idx), &call_args, ctx)
    }

    pub(crate) fn call_inner(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        ctx: ExecContext,
    ) -> Result<Val, VmError> {
        self.scratch.clear();
        self.arena.reset();
        let mut fuel = self.fuel_budget;
        exec_function(self, world, module_id, fn_id.0, args, ctx, &mut fuel, 0)
    }

    fn unmount_inner(&mut self, world: &mut World, mount_id: MountId) -> bool {
        let Some(pos) = self.mounts.iter().position(|m| m.id == mount_id) else {
            return false;
        };
        let mount = self.mounts.remove(pos);
        for root in mount.roots {
            if world.is_alive(root) {
                despawn_subtree(world, root);
            }
        }
        true
    }

    fn unload_inner(&mut self, world: &mut World, module_id: ModuleId) -> bool {
        let Some(pos) = self.modules.iter().position(|m| m.id == module_id) else {
            return false;
        };
        let mount_ids: Vec<MountId> = self
            .mounts
            .iter()
            .filter(|m| m.module_id == module_id)
            .map(|m| m.id)
            .collect();
        for mid in mount_ids {
            self.unmount_inner(world, mid);
        }
        let mut loaded = self.modules.remove(pos);
        for timer_e in loaded.timer_entities.drain(..) {
            if world.is_alive(timer_e) {
                world.despawn(timer_e);
            }
        }
        for slot_id in &loaded.model_slots {
            if let Some(slot) = self.model_slots.get_mut(slot_id.0 as usize) {
                slot.release();
            }
        }
        self.release_module_signals(module_id);
        self.release_module_strings(module_id);
        loaded.assets.unload(world);
        self.registry.unregister_module_exports(module_id);
        true
    }

    /// Mount a compiled UI blueprint directly from `&[u8]` without allocating an AST.
    pub(crate) fn mount_blueprint(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        parent: Entity,
        bp_idx: u16,
        compose_args: [Val; 8],
    ) -> Result<Entity, VmError> {
        let mrvm_rc = Rc::clone(
            &self
                .get_module(module_id)
                .ok_or(VmError::ModuleNotFound)?
                .mrvm_bytes,
        );
        let default_model_slot = self
            .get_module(module_id)
            .and_then(|m| m.model_slots.first().copied());
        let view = crate::format::verify_module_unchecked_slice(&mrvm_rc);
        let iter = view
            .blueprint_stream(bp_idx)
            .ok_or(VmError::FunctionNotFound)?;

        let mut parent_stack: [Entity; 32] = [parent; 32];
        let mut depth: usize = 1;
        let mut first_spawned: Option<Entity> = None;
        let empty_arena = TempArena::new();

        for item in iter {
            let op = item?;
            let current = parent_stack[depth - 1];
            match op {
                BlueprintOp::SpawnWidget { widget_id } => {
                    if depth >= parent_stack.len() {
                        return Err(VmError::StackOverflow);
                    }
                    let spawner = self
                        .registry
                        .find_widget_spawner(widget_id)
                        .ok_or(VmError::UnsupportedWidget { widget_id })?;
                    let entity = spawner(world, current)?;
                    if first_spawned.is_none() {
                        first_spawned = Some(entity);
                    }
                    parent_stack[depth] = entity;
                    depth += 1;
                }
                BlueprintOp::PopWidget => {
                    if depth <= 1 {
                        return Err(VmError::StackUnderflow);
                    }
                    depth -= 1;
                }
                BlueprintOp::SetConstProp { prop_id, const_idx } => {
                    let val = view.get_const(const_idx).ok_or(VmError::TypeMismatch)?;
                    self.apply_prop_by_id(world, current, prop_id, val, view, &empty_arena)?;
                    if prop_id == PropId::MirrorSource as u16 {
                        self.pending_effects.push(PendingEffect {
                            entity: current,
                            module_id,
                            default_model_slot,
                            compose_args,
                            kind: PendingEffectKind::MirrorSource { const_idx },
                        });
                    }
                }
                BlueprintOp::SetStaticText { str_idx, capacity } => {
                    let text = view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                    if let Some(editing) =
                        world.get_mut::<mirui::ui::widgets::text_editing::TextEditing>(current)
                    {
                        let _ = editing.set_text(text);
                    } else {
                        let existing_paragraph =
                            world.get::<Text>(current).map(|t| t.paragraph().clone());
                        let mut widget = if capacity > 0 {
                            let mut bounded = Text::new_bounded(usize::from(capacity))
                                .map_err(|_| VmError::ScratchBufferOverflow)?;
                            let _ = bounded.try_set_str(text);
                            bounded
                        } else {
                            Text::new(String::from(text))
                        };
                        if let Some(paragraph) = existing_paragraph {
                            widget = widget.with_paragraph(paragraph);
                        }
                        world.insert(current, widget);
                    }
                }
                BlueprintOp::SetNamedId { str_idx } => {
                    let name = view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                    world.insert(current, NamedId::new(String::from(name)));
                    if let Some(id_map) = world.resource_mut::<mirui::ui::IdMap>() {
                        id_map.insert(Cow::Owned(String::from(name)), current);
                    } else {
                        let mut id_map = mirui::ui::IdMap::new();
                        id_map.insert(Cow::Owned(String::from(name)), current);
                        world.insert_resource(id_map);
                    }
                }
                BlueprintOp::SetPaddingPx { all_px } => {
                    if let Some(style) = world.get_mut::<Style>(current) {
                        style.layout.padding = Padding::px(i32::from(all_px));
                    }
                }
                BlueprintOp::SetPaddingHvPx { h_px, v_px } => {
                    if let Some(style) = world.get_mut::<Style>(current) {
                        style.layout.padding = Padding::hv_px(i32::from(h_px), i32::from(v_px));
                    }
                }
                BlueprintOp::SetGapPx { gap_px } => {
                    if let Some(style) = world.get_mut::<Style>(current) {
                        let d = Dimension::px(i32::from(gap_px));
                        style.layout.row_gap = d;
                        style.layout.column_gap = d;
                    }
                }
                BlueprintOp::SetGrow { fixed_raw } => {
                    if let Some(style) = world.get_mut::<Style>(current) {
                        style.layout.grow = Fixed::from_bits(fixed_raw);
                    }
                }
                BlueprintOp::BindReactiveProp { prop_id, fn_idx } => {
                    self.pending_effects.push(PendingEffect {
                        entity: current,
                        module_id,
                        default_model_slot,
                        compose_args,
                        kind: PendingEffectKind::Prop {
                            prop_id,
                            fn_id: FnId(fn_idx),
                        },
                    });
                }
                BlueprintOp::BindReactiveText { fn_idx, capacity } => {
                    if capacity > 0
                        && !world.has::<mirui::ui::widgets::text_editing::TextEditing>(current)
                        && world.get::<Text>(current).and_then(Text::capacity)
                            != Some(usize::from(capacity))
                    {
                        let existing_paragraph =
                            world.get::<Text>(current).map(|t| t.paragraph().clone());
                        let mut widget = Text::new_bounded(usize::from(capacity))
                            .map_err(|_| VmError::ScratchBufferOverflow)?;
                        if let Some(paragraph) = existing_paragraph {
                            widget = widget.with_paragraph(paragraph);
                        }
                        world.insert(current, widget);
                    }
                    self.pending_effects.push(PendingEffect {
                        entity: current,
                        module_id,
                        default_model_slot,
                        compose_args,
                        kind: PendingEffectKind::Text {
                            fn_id: FnId(fn_idx),
                        },
                    });
                }
                BlueprintOp::BindResponsiveProp {
                    prop_id,
                    fn_idx,
                    dep_count,
                    dep_axes,
                    dep_named_strs,
                } => {
                    let count = usize::from(dep_count.min(4));
                    let mut deps = Vec::with_capacity(count);
                    for i in 0..count {
                        let axis = if dep_axes[i] == 0 {
                            LayoutAxis::Width
                        } else {
                            LayoutAxis::Height
                        };
                        let dep = if dep_named_strs[i] == u16::MAX {
                            LayoutDependency::container(axis)
                        } else {
                            let name = view
                                .get_str(dep_named_strs[i])
                                .ok_or(VmError::TypeMismatch)?;
                            LayoutDependency::named_dynamic(String::from(name), axis)
                        };
                        deps.push(dep);
                    }
                    let fn_id = FnId(fn_idx);
                    // Dynamic LayoutBinding closure captures ONLY Copy IDs!
                    let binding =
                        LayoutBinding::dynamic(&deps[..], move |world, entity, values| {
                            let mut changed = false;
                            let _ =
                                world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    let mut layout_values = [Fixed::ZERO; 4];
                                    for (i, slot) in
                                        layout_values.iter_mut().take(count).enumerate()
                                    {
                                        *slot = values.get(i);
                                    }
                                    let ctx = ExecContext {
                                        layout_values,
                                        event_fields: [Val::UNIT; 4],
                                        compose_args,
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    if let Ok(val) =
                                        rt.call_inner(world, module_id, fn_id, &[], ctx)
                                        && let Some(loaded) = rt.get_module(module_id)
                                    {
                                        let view = loaded.view();
                                        if rt
                                            .apply_prop_by_id(
                                                world, entity, prop_id, val, view, &rt.arena,
                                            )
                                            .is_ok()
                                        {
                                            changed = true;
                                        }
                                    }
                                });
                            changed
                        });
                    world.insert(current, binding);
                }
                BlueprintOp::BindEvent { event_id, fn_idx } => {
                    let binder = self
                        .registry
                        .find_event_binder(event_id)
                        .ok_or(VmError::TypeMismatch)?;
                    binder(
                        world,
                        current,
                        EventBindTarget {
                            module_id,
                            fn_id: FnId(fn_idx),
                            default_model_slot,
                            compose_args,
                        },
                    )?;
                }
                BlueprintOp::BindCreateCell { fn_idx } => {
                    let binder = self
                        .registry
                        .find_event_binder(EventId::CreateCell as u16)
                        .ok_or(VmError::TypeMismatch)?;
                    binder(
                        world,
                        current,
                        EventBindTarget {
                            module_id,
                            fn_id: FnId(fn_idx),
                            default_model_slot,
                            compose_args,
                        },
                    )?;
                }
                BlueprintOp::MountHostCompose {
                    import_idx,
                    arg_count,
                    arg_fns,
                } => {
                    let imp = view
                        .get_import(import_idx)
                        .ok_or(VmError::ImportNotLinked { index: import_idx })?;
                    let namespace = view.get_str(imp.namespace_str_idx);
                    let name = view
                        .get_str(imp.name_str_idx)
                        .ok_or(VmError::ImportNotLinked { index: import_idx })?;
                    let count = usize::from(arg_count.min(4));
                    let mut eval_args = [Val::UNIT; 4];
                    for (i, slot) in eval_args.iter_mut().take(count).enumerate() {
                        let ctx = ExecContext {
                            layout_values: [Fixed::ZERO; 4],
                            event_fields: [Val::UNIT; 4],
                            compose_args,
                            self_entity: Some(current),
                            default_model_slot,
                        };
                        *slot = self.call_inner(world, module_id, FnId(arg_fns[i]), &[], ctx)?;
                    }
                    let explicit_ns = namespace.filter(|s| !s.is_empty() && *s != "host");
                    let entity = if imp.kind == crate::format::ImportKind::ModuleCompose {
                        let Some(provider_mod) =
                            self.registry.resolve_module_compose(explicit_ns, name)?
                        else {
                            return Err(VmError::ImportNotLinked { index: import_idx });
                        };
                        let name_owned = String::from(name);
                        let val = self.run_compose_into(
                            world,
                            current,
                            provider_mod,
                            &name_owned,
                            &eval_args[..count],
                        )?;
                        if val.tag == crate::val::ValTag::Entity as u8 {
                            Entity {
                                id: val.data,
                                generation: u32::from(val.flags),
                            }
                        } else {
                            current
                        }
                    } else if let Some(host_bridge) = self.registry.find_host_compose(name) {
                        host_bridge.mount(world, current, &eval_args[..count])?
                    } else if let Some(provider_mod) =
                        self.registry.resolve_module_compose(explicit_ns, name)?
                    {
                        let name_owned = String::from(name);
                        let val = self.run_compose_into(
                            world,
                            current,
                            provider_mod,
                            &name_owned,
                            &eval_args[..count],
                        )?;
                        if val.tag == crate::val::ValTag::Entity as u8 {
                            Entity {
                                id: val.data,
                                generation: u32::from(val.flags),
                            }
                        } else {
                            current
                        }
                    } else {
                        return Err(VmError::ImportNotLinked { index: import_idx });
                    };
                    if first_spawned.is_none() {
                        first_spawned = Some(entity);
                    }
                }
                BlueprintOp::SetLocalizedText { str_idx } => {
                    let key = view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                    let existing_paragraph =
                        world.get::<Text>(current).map(|t| t.paragraph().clone());
                    let mut widget = Text::from(Localized::dynamic(String::from(key)));
                    if let Some(paragraph) = existing_paragraph {
                        widget = widget.with_paragraph(paragraph);
                    }
                    world.insert(current, widget);
                }
                BlueprintOp::BindReactiveWalk {
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                } => {
                    self.pending_effects.push(PendingEffect {
                        entity: current,
                        module_id,
                        default_model_slot,
                        compose_args,
                        kind: PendingEffectKind::Walk {
                            count_fn_id: FnId(count_fn_idx),
                            item_bp_idx,
                            var_arg_idx,
                        },
                    });
                }
                BlueprintOp::End => break,
            }
        }

        Ok(first_spawned.unwrap_or(parent))
    }
}

/// Install reactive effects queued during blueprint mounting while [`VmRuntime`] is
/// back inside `world`. Fast-paths with zero allocations when no effects are pending.
pub(crate) fn install_pending_effects(world: &mut World) {
    let pending = {
        let Some(rt) = world.resource_mut::<VmRuntime>() else {
            return;
        };
        if rt.pending_effects.is_empty() {
            return;
        }
        core::mem::take(&mut rt.pending_effects)
    };
    with_world_scope(world, || {
        for pe in &pending {
            let entity = pe.entity;
            let module_id = pe.module_id;
            let default_model_slot = pe.default_model_slot;
            let compose_args = pe.compose_args;
            match pe.kind {
                PendingEffectKind::Prop { prop_id, fn_id } => {
                    effect_with_widget(entity, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let _ =
                                world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    let ctx = ExecContext {
                                        layout_values: [Fixed::ZERO; 4],
                                        event_fields: [Val::UNIT; 4],
                                        compose_args,
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    if let Ok(val) =
                                        rt.call_inner(world, module_id, fn_id, &[], ctx)
                                        && let Some(loaded) = rt.get_module(module_id)
                                    {
                                        let view = loaded.view();
                                        let _ = rt.apply_prop_by_id(
                                            world, entity, prop_id, val, view, &rt.arena,
                                        );
                                    }
                                });
                        });
                    });
                }
                PendingEffectKind::Text { fn_id } => {
                    effect_with_widget(entity, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let _ =
                                world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    let ctx = ExecContext {
                                        layout_values: [Fixed::ZERO; 4],
                                        event_fields: [Val::UNIT; 4],
                                        compose_args,
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    if let Ok(val) =
                                        rt.call_inner(world, module_id, fn_id, &[], ctx)
                                        && let Some(loaded) = rt.get_module(module_id)
                                    {
                                        let view = loaded.view();
                                        if let Ok(text) = resolve_str_val(
                                            val,
                                            view,
                                            &rt.scratch,
                                            &rt.string_slots,
                                        ) {
                                            mirui::ui::property::apply_text_str(
                                                world, entity, text,
                                            );
                                        }
                                    }
                                });
                        });
                    });
                }
                PendingEffectKind::Walk {
                    count_fn_id,
                    item_bp_idx,
                    var_arg_idx,
                } => {
                    let mounted_items: RefCell<Vec<Vec<Entity>>> = RefCell::new(Vec::new());
                    effect_with_widget(entity, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let mut spawned_any = false;
                            let _ =
                                world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    let ctx = ExecContext {
                                        layout_values: [Fixed::ZERO; 4],
                                        event_fields: [Val::UNIT; 4],
                                        compose_args,
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    let Ok(val) =
                                        rt.call_inner(world, module_id, count_fn_id, &[], ctx)
                                    else {
                                        return;
                                    };
                                    let target = val.as_i32().unwrap_or(0).clamp(0, 256) as usize;
                                    let mut items = mounted_items.borrow_mut();
                                    while items.len() > target {
                                        if let Some(roots) = items.pop() {
                                            for root in roots {
                                                if world.is_alive(root) {
                                                    despawn_subtree(world, root);
                                                }
                                            }
                                        }
                                    }
                                    while items.len() < target {
                                        let idx = items.len();
                                        let mut item_args = compose_args;
                                        if usize::from(var_arg_idx) < item_args.len() {
                                            item_args[usize::from(var_arg_idx)] =
                                                Val::i32(idx as i32);
                                        }
                                        let before =
                                            world.get::<Children>(entity).map_or(0, |c| c.0.len());
                                        if rt
                                            .mount_blueprint(
                                                world,
                                                module_id,
                                                entity,
                                                item_bp_idx,
                                                item_args,
                                            )
                                            .is_ok()
                                        {
                                            let roots = world
                                                .get::<Children>(entity)
                                                .map(|c| c.0[before..].to_vec())
                                                .unwrap_or_default();
                                            items.push(roots);
                                            spawned_any = true;
                                        } else {
                                            break;
                                        }
                                    }
                                });
                            if spawned_any {
                                install_pending_effects(world);
                            }
                        });
                    });
                }
                PendingEffectKind::MirrorSource { const_idx } => {
                    with_world(|world| {
                        if world.is_alive(entity) {
                            let _ =
                                world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    if let Some(mrvm_rc) =
                                        rt.get_module(module_id).map(|m| Rc::clone(&m.mrvm_bytes))
                                    {
                                        let view =
                                            crate::format::verify_module_unchecked_slice(&mrvm_rc);
                                        if let Some(val) = view.get_const(const_idx) {
                                            let empty_arena = TempArena::new();
                                            let _ = rt.apply_prop_by_id(
                                                world,
                                                entity,
                                                PropId::MirrorSource as u16,
                                                val,
                                                view,
                                                &empty_arena,
                                            );
                                        }
                                    }
                                });
                        }
                    });
                }
            }
        }
    });
    if let Some(rt) = world.resource_mut::<VmRuntime>()
        && rt.pending_effects.is_empty()
    {
        let mut reused = pending;
        reused.clear();
        rt.pending_effects = reused;
    }
}

fn reposition_spawned_before(
    world: &mut World,
    parent: Entity,
    before: usize,
    next_sibling: Option<Entity>,
) {
    let Some(sibling) = next_sibling else {
        return;
    };
    let Some(children) = world.get_mut::<Children>(parent) else {
        return;
    };
    let spawned_len = children.0.len().saturating_sub(before);
    if spawned_len == 0 {
        return;
    }
    if let Some(target_idx) = children.0[..before].iter().position(|e| *e == sibling) {
        children.0[target_idx..].rotate_right(spawned_len);
    }
}

fn mount_bundle_assets(
    world: &mut World,
    view: ModuleView<'_>,
    container: Rc<[u8]>,
    scoped: &mut ScopedAssets,
) -> Result<(), VmError> {
    let count = view.bundle_asset_count();
    if count == 0 {
        return Ok(());
    }
    let reader = mirx::Reader::open(&container).map_err(|_| VmError::Container)?;
    for idx in 0..count {
        let Some(entry) = view.get_bundle_asset(idx) else {
            continue;
        };
        let name = view
            .get_str(entry.name_str_idx)
            .ok_or(VmError::AssetLoadFailed)?;
        let chunk = reader
            .chunks()
            .find(|c| c.index() == usize::from(entry.mirx_chunk_index))
            .ok_or(VmError::AssetLoadFailed)?;
        match entry.kind {
            BundleAssetKind::Font => {
                let size = entry.size_hint.max(8);
                let payload_rc: Rc<[u8]> = Rc::from(chunk.payload());
                let font = Font::from_mirx_payload_owned(
                    String::from(name),
                    size,
                    payload_rc,
                    &mirx::reader::PayloadLimits::EMBEDDED,
                )
                .map_err(|_| VmError::AssetLoadFailed)?;
                if world.resource::<FontManager>().is_none() {
                    world.insert_resource(ResourceManager::new(MaxSize::Unbound, Font::default()));
                }
                if let Some(fonts) = world.resource::<FontManager>() {
                    let token = FontToken::dynamic(String::from(name));
                    fonts.add_static(token, font);
                    scoped.font_tokens.push(String::from(name));
                }
            }
            BundleAssetKind::I18n => {
                // Structured MIRX META payload: keys formatted as `<locale>:<i18n_key>`,
                // values as `MetaValueRef::Text`.
                let meta_view = mirx::meta::MetaView::open_payload(
                    chunk.payload(),
                    &mirx::reader::PayloadLimits::EMBEDDED,
                )
                .map_err(|_| VmError::AssetLoadFailed)?;
                let mut entries = Vec::new();
                for entry in meta_view.entries() {
                    if let mirx::meta::MetaValueRef::Text(val) = entry.value
                        && let Some((loc_tag, key)) = entry.key.split_once(':')
                    {
                        let locale = Locale::from_tag(loc_tag).unwrap_or(Locale::EnUs);
                        entries.push((
                            locale,
                            Cow::Owned(String::from(key)),
                            Cow::Owned(String::from(val)),
                        ));
                    }
                }
                if let Some(i18n) = world.resource_mut::<I18n>() {
                    let layer_id = i18n.register_layer(entries);
                    scoped.i18n_layers.push(layer_id);
                }
            }
            BundleAssetKind::Image => {
                let image = chunk
                    .image()
                    .map_err(|_| VmError::AssetLoadFailed)?
                    .ok_or(VmError::AssetLoadFailed)?;
                let texture = Texture::from_mirx_image_owned(image, MirxTextureOptions::new())
                    .map_err(|_| VmError::AssetLoadFailed)?;
                if world
                    .resource::<ResourceManager<Texture<'static>>>()
                    .is_none()
                {
                    let fallback =
                        Texture::from_vec(alloc::vec![0u8; 4], 1, 1, ColorFormat::RGBA8888)
                            .expect("1x1 transparent fallback");
                    world.insert_resource(ResourceManager::new(MaxSize::Unbound, fallback));
                }
                if let Some(images) = world.resource::<ResourceManager<Texture<'static>>>() {
                    images.add_static(Cow::Owned(String::from(name)), texture);
                    scoped.image_tokens.push(String::from(name));
                }
            }
            BundleAssetKind::Vector => {
                let ops = decode_scene(chunk.payload()).map_err(|_| VmError::AssetLoadFailed)?;
                let mut cmds = Vec::new();
                for op in ops {
                    match op {
                        SceneOp::FillPath { path, .. } | SceneOp::StrokePath { path, .. } => {
                            cmds.extend_from_slice(path.commands());
                        }
                        _ => {}
                    }
                }
                let path = Path::from_owned(cmds);
                let path_id = world
                    .resource_mut::<PathStore>()
                    .and_then(|store| store.insert(path.clone()).ok());
                scoped
                    .vector_assets
                    .push((String::from(name), path_id, path));
            }
        }
    }
    Ok(())
}

/// High-level [`App`] extension methods for instantiating, mounting, calling,
/// and hot-reloading validated [`crate::resources::MirxModule`] modules without
/// touching `World` directly.
///
/// For declarative `ui!` mounting, use [`crate::compose`] / [`crate::compose_with`]
/// (or `.bind.rs` typed bindings). For managed dynamic loading with caching,
/// probing, and byte providers, install [`crate::ModuleResourcesPlugin`].
pub trait MirvmAppExt {
    fn instantiate_module(
        &mut self,
        module: &crate::resources::MirxModule,
    ) -> Result<ModuleId, VmError>;
    fn mount_module(
        &mut self,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError>;
    fn reload_module(
        &mut self,
        module_id: ModuleId,
        new_module: &crate::resources::MirxModule,
    ) -> Result<(), VmError>;
    fn call_module(
        &mut self,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
    ) -> Result<Val, VmError>;
    fn unmount_module(&mut self, mount_id: MountId) -> bool;
    fn unload_module(&mut self, module_id: ModuleId) -> bool;
    fn module_id_for_token(&mut self, token: &str) -> Option<ModuleId>;
    fn reload_module_token(&mut self, token: &str) -> Result<(), mirui::core::resource::LoadError>;
    fn module_model_slot(&self, module_id: ModuleId, slot_index: usize) -> Option<ModelSlotId>;
    fn read_model_field(&self, slot_id: ModelSlotId, field_index: u16) -> Result<Val, VmError>;
    fn register_mirx_widget(&mut self, widget_id: u16, spawner: WidgetSpawnerFn);
    fn register_mirx_event_binder(&mut self, event_id: u16, binder: EventBinderFn);
    fn register_mirx_prop_applier(&mut self, prop_id: u16, applier: PropApplierFn);
}

impl<B: Surface, F: RendererFactory<B>> MirvmAppExt for App<B, F> {
    fn instantiate_module(
        &mut self,
        module: &crate::resources::MirxModule,
    ) -> Result<ModuleId, VmError> {
        VmRuntime::instantiate_module(&mut self.world, module)
    }

    fn mount_module(
        &mut self,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError> {
        VmRuntime::mount(&mut self.world, parent, module_id, compose_name, args)
    }

    fn reload_module(
        &mut self,
        module_id: ModuleId,
        new_module: &crate::resources::MirxModule,
    ) -> Result<(), VmError> {
        VmRuntime::reload_module(&mut self.world, module_id, new_module)
    }

    fn call_module(
        &mut self,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
    ) -> Result<Val, VmError> {
        VmRuntime::call(&mut self.world, module_id, fn_id, args)
    }

    fn unmount_module(&mut self, mount_id: MountId) -> bool {
        VmRuntime::unmount(&mut self.world, mount_id)
    }

    fn unload_module(&mut self, module_id: ModuleId) -> bool {
        VmRuntime::unload(&mut self.world, module_id)
    }

    fn module_id_for_token(&mut self, token: &str) -> Option<ModuleId> {
        crate::resources::ModuleResourcesPlugin::resolve_module_id(&mut self.world, token)
    }

    fn reload_module_token(&mut self, token: &str) -> Result<(), mirui::core::resource::LoadError> {
        let Some(manager) = self
            .world
            .resource::<ResourceManager<crate::resources::MirxModule>>()
        else {
            return Err(mirui::core::resource::LoadError::NotMine);
        };
        manager.clear_failed(token);
        manager.reload(token)
    }

    fn module_model_slot(&self, module_id: ModuleId, slot_index: usize) -> Option<ModelSlotId> {
        self.world
            .resource::<VmRuntime>()?
            .module_model_slots(module_id)?
            .get(slot_index)
            .copied()
    }

    fn read_model_field(&self, slot_id: ModelSlotId, field_index: u16) -> Result<Val, VmError> {
        self.world
            .resource::<VmRuntime>()
            .ok_or(VmError::ModuleNotFound)?
            .get_model_slot(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?
            .load_untracked(field_index)
    }

    fn register_mirx_widget(&mut self, widget_id: u16, spawner: WidgetSpawnerFn) {
        VmRuntime::ensure_installed(&mut self.world);
        if let Some(rt) = self.world.resource_mut::<VmRuntime>() {
            rt.registry.register_widget(widget_id, spawner);
        }
    }

    fn register_mirx_event_binder(&mut self, event_id: u16, binder: EventBinderFn) {
        VmRuntime::ensure_installed(&mut self.world);
        if let Some(rt) = self.world.resource_mut::<VmRuntime>() {
            rt.registry.register_event_binder(event_id, binder);
        }
    }

    fn register_mirx_prop_applier(&mut self, prop_id: u16, applier: PropApplierFn) {
        VmRuntime::ensure_installed(&mut self.world);
        if let Some(rt) = self.world.resource_mut::<VmRuntime>() {
            rt.registry.register_prop_applier(prop_id, applier);
        }
    }
}

fn clamp_utf8_len(s: &str, max_bytes: usize) -> usize {
    if s.len() <= max_bytes {
        return s.len();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

fn install_module_timers(
    world: &mut World,
    view: ModuleView<'_>,
    module_id: ModuleId,
    default_model_slot: Option<ModelSlotId>,
) -> Vec<Entity> {
    use crate::format::{
        ExportKind, TIMER_MODE_AFTER, TIMER_MODE_EVERY, TIMER_MODE_REPEAT, TIMER_MODE_UNTIL,
        unpack_timer_schedule,
    };
    use mirui::__macro_support::{TimerSchedule, install_world_timer};

    let mut installed = Vec::new();
    for i in 0..view.export_count() {
        let Some(exp) = view.get_export(i) else {
            continue;
        };
        if exp.kind != ExportKind::Timer {
            continue;
        }
        let (mode, aux_param, period_ms) = unpack_timer_schedule(exp.sig_hash);
        let schedule = match mode {
            TIMER_MODE_AFTER => TimerSchedule::after(period_ms),
            TIMER_MODE_EVERY => TimerSchedule::every(period_ms),
            TIMER_MODE_REPEAT => TimerSchedule::repeat(aux_param.max(1), period_ms),
            TIMER_MODE_UNTIL => TimerSchedule::until(aux_param, period_ms),
            _ => continue,
        };
        let fn_id = FnId(exp.target_idx);
        let timer_entity = install_world_timer(world, schedule, move |world, timer_e| {
            let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                let ctx = ExecContext {
                    layout_values: [Fixed::ZERO; 4],
                    event_fields: [Val::UNIT; 4],
                    compose_args: [Val::UNIT; 8],
                    self_entity: Some(timer_e),
                    default_model_slot,
                };
                let _ = rt.call_inner(world, module_id, fn_id, &[], ctx);
            });
            mirui::core::reactive::flush_signal_dirty(world);
        });
        installed.push(timer_entity);
    }
    installed
}
