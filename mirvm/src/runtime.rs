//! Instance-isolated [`VmRuntime`], zero-AST-alloc blueprint mounter, Copy-only
//! closures, atomic hot-reload (`ModelSlotId`), and co-packaged asset scoping.

use alloc::borrow::Cow;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::__macro_support::{
    LayoutBinding, NodeContext, install_entity_event, with_world, with_world_scope,
};
use mirui::app::{App, RendererFactory};
use mirui::core::i18n::{I18n, Locale, TranslationLayerId};
use mirui::core::reactive::effect_with_widget;
use mirui::ecs::{Entity, World};
use mirui::input::event::contract::Event;
use mirui::input::event::gesture::Tap;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::surface::Surface;
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::{FlexDirection, Padding};
use mirui::ui::widgets::{
    Button, Checkbox, LazyList, ProgressBar, Slider, Switch, Text, TextInput,
};
use mirui::ui::{
    Children, HitTarget, IgnoreHitTest, LayoutAxis, LayoutDependency, NamedId, Parent, Style,
    Widget, despawn_subtree,
};
use mirui_schema::event::EventId;
use mirui_schema::prop::PropId;
use mirui_schema::widget::{DefaultDirection, WidgetId, widget_by_id};

use crate::error::VmError;
use crate::exec::{DEFAULT_FUEL, ExecContext, apply_val_to_prop, exec_function, resolve_str_val};
use crate::format::{BlueprintOp, BundleAssetKind, ModuleView, VerifyLimits, verify_module};
use crate::linker::ModuleRegistry;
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
}

impl ScopedAssets {
    fn new() -> Self {
        Self {
            i18n_layers: Vec::new(),
            font_tokens: Vec::new(),
        }
    }

    fn unload(&mut self, world: &mut World) {
        if let Some(i18n) = world.resource_mut::<I18n>() {
            for layer in self.i18n_layers.drain(..) {
                i18n.unregister_layer(layer);
            }
        }
        self.font_tokens.clear();
    }
}

pub(crate) struct LoadedModule {
    pub(crate) id: ModuleId,
    pub(crate) mrvm_bytes: Rc<[u8]>,
    pub(crate) model_slots: Vec<ModelSlotId>,
    assets: ScopedAssets,
}

impl LoadedModule {
    pub(crate) fn view(&self) -> ModuleView<'_> {
        crate::format::verify_module_unchecked_slice(&self.mrvm_bytes)
    }
}

#[derive(Clone, Copy)]
enum PendingEffectKind {
    Prop { prop: PropId, fn_id: FnId },
    Text { fn_id: FnId },
}

#[derive(Clone, Copy)]
struct PendingEffect {
    entity: Entity,
    module_id: ModuleId,
    default_model_slot: Option<ModelSlotId>,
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
    pub fn new() -> Self {
        Self {
            registry: ModuleRegistry::new(),
            limits: VerifyLimits::default(),
            fuel_budget: DEFAULT_FUEL,
            scratch: ScratchBuf::with_capacity(512),
            arena: TempArena::new(),
            modules: Vec::new(),
            model_slots: Vec::new(),
            mounts: Vec::new(),
            pending_effects: Vec::new(),
            next_module_id: 1,
            next_mount_id: 1,
        }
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

    /// Ensure a [`VmRuntime`] resource exists on `world`.
    pub fn ensure_installed(world: &mut World) {
        if world.resource::<VmRuntime>().is_none() {
            world.insert_resource(VmRuntime::new());
        }
    }

    /// Load a `.mirx` package (containing a `ChunkType::MODULE` and optional co-packaged
    /// `FONT`/`META` assets) into `world`'s isolated [`VmRuntime`].
    pub fn load_mirx(world: &mut World, mirx_bytes: Rc<[u8]>) -> Result<ModuleId, VmError> {
        Self::ensure_installed(world);
        world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.load_mirx_inner(world, mirx_bytes)
            })
            .expect("VmRuntime installed")
    }

    /// Load raw verified `MRVM` bytecode directly (without MIRX container wrapper).
    pub fn load_mrvm(world: &mut World, mrvm_bytes: Rc<[u8]>) -> Result<ModuleId, VmError> {
        Self::ensure_installed(world);
        world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.load_mrvm_inner(world, mrvm_bytes, None)
            })
            .expect("VmRuntime installed")
    }

    /// Mount an exported compose function under `parent`, returning a [`MountId`].
    pub fn mount(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError> {
        let res = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.mount_inner(world, parent, module_id, compose_name, args)
            })
            .ok_or(VmError::ModuleNotFound)?;
        if res.is_ok() {
            install_pending_effects(world);
        }
        res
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

    /// Atomically hot-reload a loaded module from new `.mirx` bytes.
    ///
    /// Pre-verifies the new package BEFORE touching any mounted UI or model state:
    /// if verification fails, the existing UI and state remain untouched. On success,
    /// preserves every [`ModelSlotId`] in place (migrating matching `(field_name, tag)`
    /// values and `Signal` handles), remounts active roots, and releases old assets.
    pub fn reload_mirx(
        world: &mut World,
        module_id: ModuleId,
        new_mirx_bytes: Rc<[u8]>,
    ) -> Result<(), VmError> {
        let res = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                rt.reload_mirx_inner(world, module_id, new_mirx_bytes)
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

    fn load_mirx_inner(
        &mut self,
        world: &mut World,
        mirx_bytes: Rc<[u8]>,
    ) -> Result<ModuleId, VmError> {
        let mrvm_slice = extract_mrvm_from_mirx(&mirx_bytes)?;
        let mrvm_rc: Rc<[u8]> = Rc::from(mrvm_slice);
        self.load_mrvm_inner(world, mrvm_rc, Some(mirx_bytes))
    }

    fn load_mrvm_inner(
        &mut self,
        world: &mut World,
        mrvm_bytes: Rc<[u8]>,
        mirx_container: Option<Rc<[u8]>>,
    ) -> Result<ModuleId, VmError> {
        let view = verify_module(&mrvm_bytes, &self.limits)?;
        let id = ModuleId(self.next_module_id);
        self.next_module_id = self.next_module_id.saturating_add(1);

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
                self.registry.register_module_compose(ename, id);
            }
        }

        self.modules.push(LoadedModule {
            id,
            mrvm_bytes,
            model_slots,
            assets,
        });
        Ok(id)
    }

    fn reload_mirx_inner(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        new_mirx_bytes: Rc<[u8]>,
    ) -> Result<(), VmError> {
        // 1. Atomic pre-verification BEFORE touching any live state or UI.
        let new_mrvm_slice = extract_mrvm_from_mirx(&new_mirx_bytes)?;
        let new_mrvm_rc: Rc<[u8]> = Rc::from(new_mrvm_slice);
        let new_view = verify_module(&new_mrvm_rc, &self.limits)?;

        let mod_pos = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .ok_or(VmError::ModuleNotFound)?;

        // 2. Load new bundle assets first; fail atomically if asset loading fails.
        let mut new_assets = ScopedAssets::new();
        mount_bundle_assets(world, new_view, new_mirx_bytes, &mut new_assets)?;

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

        // 4. Retire old mounted subtrees for this module.
        let mut remounts: Vec<(MountId, Entity, String, Vec<Val>)> = Vec::new();
        for mount in &mut self.mounts {
            if mount.module_id == module_id {
                for root in mount.roots.drain(..) {
                    if world.is_alive(root) {
                        despawn_subtree(world, root);
                    }
                }
                remounts.push((
                    mount.id,
                    mount.parent,
                    mount.compose_name.clone(),
                    mount.args.clone(),
                ));
            }
        }

        // 5. Swap bytecode & assets (unloading obsolete assets).
        let old_assets = core::mem::replace(&mut self.modules[mod_pos].assets, new_assets);
        self.modules[mod_pos].mrvm_bytes = new_mrvm_rc;
        self.modules[mod_pos].model_slots = updated_slots;
        let mut old_assets = old_assets;
        old_assets.unload(world);

        // 6. Remount active mounts with the new bytecode.
        for (mount_id, parent, compose_name, args) in remounts {
            if !world.is_alive(parent) {
                continue;
            }
            let before = world.get::<Children>(parent).map_or(0, |c| c.0.len());
            self.run_compose_into(world, parent, module_id, &compose_name, &args)?;
            let spawned: Vec<Entity> = world
                .get::<Children>(parent)
                .map(|c| c.0[before..].to_vec())
                .unwrap_or_default();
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
    ) -> Result<MountId, VmError> {
        let before = world.get::<Children>(parent).map_or(0, |c| c.0.len());
        self.run_compose_into(world, parent, module_id, compose_name, args)?;
        let roots: Vec<Entity> = world
            .get::<Children>(parent)
            .map(|c| c.0[before..].to_vec())
            .unwrap_or_default();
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
        Ok(mount_id)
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
                    let entity = spawn_builtin_widget(world, current, widget_id)?;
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
                    let prop = PropId::from_u16(prop_id).ok_or(VmError::TypeMismatch)?;
                    let val = view.get_const(const_idx).ok_or(VmError::TypeMismatch)?;
                    apply_val_to_prop(
                        world,
                        current,
                        prop,
                        val,
                        view,
                        &empty_arena,
                        &self.scratch,
                    )?;
                }
                BlueprintOp::SetStaticText { str_idx, capacity } => {
                    let text = view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                    if capacity > 0 {
                        let mut widget = Text::new_bounded(usize::from(capacity))
                            .map_err(|_| VmError::ScratchBufferOverflow)?;
                        let _ = widget.try_set_str(text);
                        if world.has::<Button>(current) {
                            widget =
                                widget.with_paragraph(mirui::ui::widgets::ParagraphStyle::label());
                        }
                        world.insert(current, widget);
                    } else if world.has::<Button>(current) {
                        world.insert(current, Text::label(String::from(text)));
                    } else {
                        world.insert(current, Text::new(String::from(text)));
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
                    let prop = PropId::from_u16(prop_id).ok_or(VmError::TypeMismatch)?;
                    self.pending_effects.push(PendingEffect {
                        entity: current,
                        module_id,
                        default_model_slot,
                        kind: PendingEffectKind::Prop {
                            prop,
                            fn_id: FnId(fn_idx),
                        },
                    });
                }
                BlueprintOp::BindReactiveText { fn_idx, capacity } => {
                    if capacity > 0
                        && world.get::<Text>(current).and_then(Text::capacity)
                            != Some(usize::from(capacity))
                    {
                        let mut widget = Text::new_bounded(usize::from(capacity))
                            .map_err(|_| VmError::ScratchBufferOverflow)?;
                        if world.has::<Button>(current) {
                            widget =
                                widget.with_paragraph(mirui::ui::widgets::ParagraphStyle::label());
                        }
                        world.insert(current, widget);
                    }
                    self.pending_effects.push(PendingEffect {
                        entity: current,
                        module_id,
                        default_model_slot,
                        kind: PendingEffectKind::Text {
                            fn_id: FnId(fn_idx),
                        },
                    });
                }
                BlueprintOp::BindResponsiveProp {
                    prop_id,
                    fn_idx,
                    dep_axis,
                    dep_named_str,
                } => {
                    let prop = PropId::from_u16(prop_id).ok_or(VmError::TypeMismatch)?;
                    let axis = if dep_axis == 0 {
                        LayoutAxis::Width
                    } else {
                        LayoutAxis::Height
                    };
                    let dep = if dep_named_str == u16::MAX {
                        LayoutDependency::container(axis)
                    } else {
                        let name = view.get_str(dep_named_str).ok_or(VmError::TypeMismatch)?;
                        LayoutDependency::named_dynamic(String::from(name), axis)
                    };
                    let fn_id = FnId(fn_idx);
                    // Dynamic LayoutBinding closure captures ONLY Copy IDs!
                    let binding =
                        LayoutBinding::dynamic(&[dep][..], move |world, entity, values| {
                            let mut changed = false;
                            let _ =
                                world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    let mut layout_values = [Fixed::ZERO; 4];
                                    layout_values[0] = values.get(0);
                                    let ctx = ExecContext {
                                        layout_values,
                                        event_fields: [Val::UNIT; 4],
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    if let Ok(val) =
                                        rt.call_inner(world, module_id, fn_id, &[], ctx)
                                        && let Some(loaded) = rt.get_module(module_id)
                                    {
                                        let view = loaded.view();
                                        if apply_val_to_prop(
                                            world,
                                            entity,
                                            prop,
                                            val,
                                            view,
                                            &rt.arena,
                                            &rt.scratch,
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
                    let fn_id = FnId(fn_idx);
                    bind_notification_event(
                        world,
                        current,
                        event_id,
                        module_id,
                        fn_id,
                        default_model_slot,
                    )?;
                }
                BlueprintOp::BindCreateCell { fn_idx } => {
                    let fn_id = FnId(fn_idx);
                    let cb = LazyList::CreateCell.__bind_world_decision::<NodeContext>(
                        "mirvm::CreateCell",
                        move |world, event, target| {
                            let idx_val = Val::u32(event.item.index());
                            let cell = world
                                .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                                    let ctx = ExecContext {
                                        layout_values: [Fixed::ZERO; 4],
                                        event_fields: [idx_val, Val::UNIT, Val::UNIT, Val::UNIT],
                                        self_entity: Some(target),
                                        default_model_slot,
                                    };
                                    let parent_val =
                                        Val::entity(target.id, target.generation as u16);
                                    rt.call_inner(world, module_id, fn_id, &[parent_val], ctx)
                                        .ok()
                                        .filter(|v| v.tag == crate::val::ValTag::Entity as u8)
                                        .map(|v| Entity {
                                            id: v.data,
                                            generation: u32::from(v.flags),
                                        })
                                })
                                .flatten();
                            install_pending_effects(world);
                            cell
                        },
                    );
                    install_entity_event(world, current, LazyList::CreateCell, cb);
                }
                BlueprintOp::MountHostCompose { import_idx } => {
                    let imp = view
                        .get_import(import_idx)
                        .ok_or(VmError::ImportNotLinked { index: import_idx })?;
                    let name = view
                        .get_str(imp.name_str_idx)
                        .ok_or(VmError::ImportNotLinked { index: import_idx })?;
                    let entity = if let Some(host_bridge) = self.registry.find_host_compose(name) {
                        host_bridge.mount(world, current, &[])?
                    } else if let Some(provider_mod) = self.registry.find_module_compose(name) {
                        let name_owned = String::from(name);
                        let val =
                            self.run_compose_into(world, current, provider_mod, &name_owned, &[])?;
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
                BlueprintOp::End => break,
            }
        }

        Ok(first_spawned.unwrap_or(parent))
    }
}

/// Install reactive effects queued during blueprint mounting while [`VmRuntime`] is
/// back inside `world`. Fast-paths with zero allocations when no effects are pending.
fn install_pending_effects(world: &mut World) {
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
            match pe.kind {
                PendingEffectKind::Prop { prop, fn_id } => {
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
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    if let Ok(val) =
                                        rt.call_inner(world, module_id, fn_id, &[], ctx)
                                        && let Some(loaded) = rt.get_module(module_id)
                                    {
                                        let view = loaded.view();
                                        let _ = apply_val_to_prop(
                                            world,
                                            entity,
                                            prop,
                                            val,
                                            view,
                                            &rt.arena,
                                            &rt.scratch,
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
                                        self_entity: Some(entity),
                                        default_model_slot,
                                    };
                                    if let Ok(val) =
                                        rt.call_inner(world, module_id, fn_id, &[], ctx)
                                        && let Some(loaded) = rt.get_module(module_id)
                                    {
                                        let view = loaded.view();
                                        if let Ok(text) = resolve_str_val(val, view, &rt.scratch) {
                                            mirui::ui::property::apply_text_str(
                                                world, entity, text,
                                            );
                                        }
                                    }
                                });
                        });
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

fn spawn_builtin_widget(
    world: &mut World,
    parent: Entity,
    widget_id: u16,
) -> Result<Entity, VmError> {
    let wid = WidgetId::from_u16(widget_id).ok_or(VmError::UnsupportedWidget { widget_id })?;
    let desc = widget_by_id(wid).ok_or(VmError::UnsupportedWidget { widget_id })?;
    let entity = world.spawn_empty();
    world.insert(entity, Widget);
    world.insert(entity, Children(Vec::new()));
    let mut style = Style::default();
    match desc.default_direction {
        DefaultDirection::Row => style.layout.direction = FlexDirection::Row,
        DefaultDirection::Column => style.layout.direction = FlexDirection::Column,
        DefaultDirection::Stack => style.layout.direction = FlexDirection::Stack,
    }
    if desc.greedy_viewport {
        style.layout.grow = Fixed::ONE;
        style.layout.min_width = Dimension::ZERO;
        style.layout.min_height = Dimension::ZERO;
    }
    if desc.clips_children {
        style.clip_children = true;
    }
    world.insert(entity, style);

    match wid {
        WidgetId::View | WidgetId::Row | WidgetId::Column | WidgetId::Stack => {}
        WidgetId::Scroll => {
            world.insert(entity, mirui::input::event::scroll::ScrollConfig::default());
        }
        WidgetId::Spacer => {
            world.insert(entity, IgnoreHitTest);
        }
        WidgetId::Text => {
            world.insert(entity, Text::new(""));
        }
        WidgetId::Button => {
            world.insert(entity, HitTarget);
            world.insert(entity, Button::default());
        }
        WidgetId::Switch => {
            world.insert(entity, HitTarget);
            world.insert(entity, Switch::default());
        }
        WidgetId::Checkbox => {
            world.insert(entity, HitTarget);
            world.insert(entity, Checkbox::default());
        }
        WidgetId::Slider => {
            world.insert(entity, HitTarget);
            world.insert(entity, Slider::default());
        }
        WidgetId::ProgressBar => {
            world.insert(entity, ProgressBar::default());
        }
        WidgetId::TextInput => {
            world.insert(entity, HitTarget);
            world.insert(entity, TextInput::new());
        }
        WidgetId::LazyList => {
            world.insert(entity, mirui::input::event::scroll::ScrollConfig::default());
            world.insert(entity, LazyList::default());
        }
        _ => return Err(VmError::UnsupportedWidget { widget_id }),
    }

    world.insert(entity, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(entity);
    } else {
        world.insert(parent, Children(alloc::vec![entity]));
    }
    mirui::ui::attach_handlers_for(world, entity);
    Ok(entity)
}

fn bind_notification_event(
    world: &mut World,
    entity: Entity,
    event_id: u16,
    module_id: ModuleId,
    fn_id: FnId,
    default_model_slot: Option<ModelSlotId>,
) -> Result<(), VmError> {
    world.remove::<IgnoreHitTest>(entity);
    world.insert(entity, HitTarget);
    if event_id == EventId::Tap as u16 {
        let cb =
            Tap::EVENT.__bind_world::<NodeContext, _>("mirvm::Tap", move |world, event, target| {
                let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                    let ctx = ExecContext {
                        layout_values: [Fixed::ZERO; 4],
                        event_fields: [
                            Val::fixed(event.x),
                            Val::fixed(event.y),
                            Val::UNIT,
                            Val::UNIT,
                        ],
                        self_entity: Some(target),
                        default_model_slot,
                    };
                    let _ = rt.call_inner(world, module_id, fn_id, &[], ctx);
                });
                install_pending_effects(world);
            });
        install_entity_event(world, entity, Tap::EVENT, cb);
        return Ok(());
    }
    if event_id == EventId::Pressed as u16 {
        let cb = mirui::input::event::press::Pressed::EVENT.__bind_world::<NodeContext, _>(
            "mirvm::Pressed",
            move |world, event, target| {
                let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                    let ctx = ExecContext {
                        layout_values: [Fixed::ZERO; 4],
                        event_fields: [
                            Val::fixed(event.x),
                            Val::fixed(event.y),
                            Val::UNIT,
                            Val::UNIT,
                        ],
                        self_entity: Some(target),
                        default_model_slot,
                    };
                    let _ = rt.call_inner(world, module_id, fn_id, &[], ctx);
                });
                install_pending_effects(world);
            },
        );
        install_entity_event(
            world,
            entity,
            mirui::input::event::press::Pressed::EVENT,
            cb,
        );
        return Ok(());
    }
    if event_id == EventId::ValueChanged as u16 && world.has::<Slider>(entity) {
        let cb = Slider::ValueChanged.__bind_world::<NodeContext, _>(
            "mirvm::Slider::ValueChanged",
            move |world, event, target| {
                let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                    let ctx = ExecContext {
                        layout_values: [Fixed::ZERO; 4],
                        event_fields: [
                            Val::fixed(event.new),
                            Val::fixed(event.old),
                            Val::UNIT,
                            Val::UNIT,
                        ],
                        self_entity: Some(target),
                        default_model_slot,
                    };
                    let _ = rt.call_inner(world, module_id, fn_id, &[], ctx);
                });
                install_pending_effects(world);
            },
        );
        install_entity_event(world, entity, Slider::ValueChanged, cb);
        return Ok(());
    }
    if event_id == EventId::Toggled as u16 {
        if world.has::<Switch>(entity) {
            let cb = Switch::Toggled.__bind_world::<NodeContext, _>(
                "mirvm::Switch::Toggled",
                move |world, event, target| {
                    let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                        let ctx = ExecContext {
                            layout_values: [Fixed::ZERO; 4],
                            event_fields: [Val::bool(event.now), Val::UNIT, Val::UNIT, Val::UNIT],
                            self_entity: Some(target),
                            default_model_slot,
                        };
                        let _ = rt.call_inner(world, module_id, fn_id, &[], ctx);
                    });
                    install_pending_effects(world);
                },
            );
            install_entity_event(world, entity, Switch::Toggled, cb);
            return Ok(());
        }
        if world.has::<Checkbox>(entity) {
            let cb = Checkbox::Toggled.__bind_world::<NodeContext, _>(
                "mirvm::Checkbox::Toggled",
                move |world, event, target| {
                    let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                        let ctx = ExecContext {
                            layout_values: [Fixed::ZERO; 4],
                            event_fields: [Val::bool(event.now), Val::UNIT, Val::UNIT, Val::UNIT],
                            self_entity: Some(target),
                            default_model_slot,
                        };
                        let _ = rt.call_inner(world, module_id, fn_id, &[], ctx);
                    });
                    install_pending_effects(world);
                },
            );
            install_entity_event(world, entity, Checkbox::Toggled, cb);
            return Ok(());
        }
    }
    Err(VmError::TypeMismatch)
}

fn extract_mrvm_from_mirx(mirx_bytes: &[u8]) -> Result<&[u8], VmError> {
    let reader = mirx::Reader::open(mirx_bytes).map_err(|_| VmError::Container)?;
    for chunk in reader.chunks() {
        if chunk.chunk_type() == mirx::ChunkType::MODULE {
            let module = chunk.module().map_err(|_| VmError::Container)?;
            if let Some(m) = module {
                return Ok(m.bytes());
            }
        }
    }
    Err(VmError::MissingModuleChunk)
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
                    mirx::reader::PayloadLimits::EMBEDDED,
                )
                .map_err(|_| VmError::AssetLoadFailed)?;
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
            BundleAssetKind::Image | BundleAssetKind::Vector => {}
        }
    }
    Ok(())
}

/// High-level [`App`] extension methods for loading, mounting, and hot-reloading
/// `.mirx` dynamic modules without touching `World` directly.
pub trait MirvmAppExt {
    fn load_mirx(&mut self, mirx_bytes: Rc<[u8]>) -> Result<ModuleId, VmError>;
    fn mount_mirx(
        &mut self,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError>;
    fn mount_mirx_into_id(
        &mut self,
        parent_id: &str,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError>;
    fn reload_mirx(&mut self, module_id: ModuleId, new_mirx_bytes: Rc<[u8]>)
    -> Result<(), VmError>;
    fn call_mirx(&mut self, module_id: ModuleId, fn_id: FnId, args: &[Val])
    -> Result<Val, VmError>;
    fn unmount_mirx(&mut self, mount_id: MountId) -> bool;
    fn unload_mirx(&mut self, module_id: ModuleId) -> bool;
}

impl<B: Surface, F: RendererFactory<B>> MirvmAppExt for App<B, F> {
    fn load_mirx(&mut self, mirx_bytes: Rc<[u8]>) -> Result<ModuleId, VmError> {
        VmRuntime::load_mirx(&mut self.world, mirx_bytes)
    }

    fn mount_mirx(
        &mut self,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError> {
        VmRuntime::mount(&mut self.world, parent, module_id, compose_name, args)
    }

    fn mount_mirx_into_id(
        &mut self,
        parent_id: &str,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError> {
        let parent = self
            .world
            .resource::<mirui::ui::IdMap>()
            .and_then(|map| map.get(parent_id))
            .ok_or(VmError::InvalidEntity)?;
        VmRuntime::mount(&mut self.world, parent, module_id, compose_name, args)
    }

    fn reload_mirx(
        &mut self,
        module_id: ModuleId,
        new_mirx_bytes: Rc<[u8]>,
    ) -> Result<(), VmError> {
        VmRuntime::reload_mirx(&mut self.world, module_id, new_mirx_bytes)
    }

    fn call_mirx(
        &mut self,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
    ) -> Result<Val, VmError> {
        VmRuntime::call(&mut self.world, module_id, fn_id, args)
    }

    fn unmount_mirx(&mut self, mount_id: MountId) -> bool {
        VmRuntime::unmount(&mut self.world, mount_id)
    }

    fn unload_mirx(&mut self, module_id: ModuleId) -> bool {
        VmRuntime::unload(&mut self.world, module_id)
    }
}
