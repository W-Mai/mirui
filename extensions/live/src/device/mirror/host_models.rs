//! Generic bidirectional mirroring for native `#[model(export, singleton)]`
//! extensions registered via [`crate::device::LiveHost::export_api`].
//!
//! Zero extension- or board-specific code lives here: every exported
//! [`ApiDescription`] is walked in the exact same depth-first `OWNED_CHILD`
//! order as `mircc::stub::StubModelStore`, deriving canonical order-independent
//! [`mirvm::inspect::host_model_slot_id`] slots. Reads invoke `ModelSingleton`
//! and `ModelGet` thunks using stack-local handle storage and a reusable string
//! buffer; remote writes invoke matching `set_<field>` (or boolean
//! `toggle_<field>`) `ModelMethod` thunks on `&mut World`.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;

use mirui::api::Caps;
use mirui::ecs::World;
use mirui::types::Fixed;
use mirui_schema::api::{
    ApiDescription, CallableRef, FieldFlags, ModelDesc, Receiver, TyRef, TypeKind, VariantDesc,
};
use mirvm::inspect::{
    HOST_MODEL_INSTANCE_MASK, MAX_HOST_MODEL_DEPTH, host_model_slot_id, is_host_model_slot,
};
use mirvm::native::{NativeCx, NativeHandles, NativeStrings, NativeThunk, Trap};
use mirvm::val::{HandleKind, ValTag};
use mirvm::{ModelSlotId, ModuleId, Val, VmRuntime, WorldAccess};

use super::CachedField;
use super::val::{WireScratch, fnv1a64, parse_hex_color, scalar_val_to_wire};
use crate::device::channel::DeviceTx;
use crate::wire::{LiveLink, ModelDelta, StatusCode, WireVal};

const MAX_SETTER_RET_SLOTS: usize = 8;
const ENUM_FINGERPRINT_SALT: u64 = 0x454e_554d_5441_4700;
const STRING_FINGERPRINT_SALT: u64 = 0x5354_525f_534c_4f54;

#[derive(Clone, Copy)]
enum HostSetter {
    Set {
        thunk: NativeThunk,
        param_ty: TyRef,
        ret_slots: u8,
    },
    Toggle {
        thunk: NativeThunk,
        ret_slots: u8,
    },
}

#[derive(Clone, Copy)]
struct HostFieldPlan {
    field_idx: u16,
    ty: TyRef,
    getter: NativeThunk,
    setter: Option<HostSetter>,
    enum_variants: Option<&'static [VariantDesc]>,
}

struct HostInstancePlan {
    slot: u32,
    root_idx: u16,
    parent: Option<(u16, NativeThunk)>,
    fields: Vec<HostFieldPlan>,
    children: Vec<(NativeThunk, u16)>,
}

struct HostRootPlan {
    model_name: &'static str,
    root_instance: u16,
    singleton_thunk: NativeThunk,
}

struct HostApiPlan {
    desc: &'static ApiDescription,
    roots: Vec<HostRootPlan>,
    instances: Vec<HostInstancePlan>,
}

/// Fixed stack-backed opaque handle arena sized for `MAX_HOST_MODEL_DEPTH`.
struct HostHandles {
    slots: [Option<Rc<dyn Any>>; MAX_HOST_MODEL_DEPTH + 2],
    len: usize,
}

impl HostHandles {
    const fn new() -> Self {
        Self {
            slots: [const { None }; MAX_HOST_MODEL_DEPTH + 2],
            len: 0,
        }
    }

    fn truncate(&mut self, len: usize) {
        while self.len > len {
            self.len -= 1;
            self.slots[self.len] = None;
        }
    }
}

impl NativeHandles for HostHandles {
    fn get(&self, slot: Val) -> Result<&dyn Any, Trap> {
        if slot.tag != ValTag::Handle as u8 || slot.aux != HandleKind::Opaque as u8 {
            return Err(Trap::InvalidHandle);
        }
        self.slots
            .get(slot.data as usize)
            .and_then(|item| item.as_deref())
            .ok_or(Trap::InvalidHandle)
    }

    fn get_mut(&mut self, slot: Val) -> Result<&mut dyn Any, Trap> {
        if slot.tag != ValTag::Handle as u8 || slot.aux != HandleKind::Opaque as u8 {
            return Err(Trap::InvalidHandle);
        }
        self.slots
            .get_mut(slot.data as usize)
            .and_then(|item| item.as_mut())
            .and_then(Rc::get_mut)
            .ok_or(Trap::InvalidHandle)
    }

    fn put(&mut self, value: Rc<dyn Any>) -> Result<Val, Trap> {
        if self.len >= self.slots.len() {
            return Err(Trap::OutOfBounds);
        }
        let id = self.len as u32;
        self.slots[self.len] = Some(value);
        self.len += 1;
        Ok(Val::handle(HandleKind::Opaque, id))
    }

    fn share(&self, slot: Val) -> Result<Rc<dyn Any>, Trap> {
        if slot.tag != ValTag::Handle as u8 || slot.aux != HandleKind::Opaque as u8 {
            return Err(Trap::InvalidHandle);
        }
        self.slots
            .get(slot.data as usize)
            .and_then(Option::clone)
            .ok_or(Trap::InvalidHandle)
    }

    fn take(&mut self, slot: Val) -> Result<Rc<dyn Any>, Trap> {
        if slot.tag != ValTag::Handle as u8 || slot.aux != HandleKind::Opaque as u8 {
            return Err(Trap::InvalidHandle);
        }
        let entry = self
            .slots
            .get_mut(slot.data as usize)
            .ok_or(Trap::InvalidHandle)?;
        match entry {
            Some(value) if Rc::strong_count(value) == 1 => entry.take().ok_or(Trap::InvalidHandle),
            _ => Err(Trap::InvalidHandle),
        }
    }
}

/// Single reusable string slot avoiding steady-state heap allocations during scans.
struct HostStrings {
    buf: String,
}

impl HostStrings {
    const fn new() -> Self {
        Self { buf: String::new() }
    }

    fn clear(&mut self) {
        self.buf.clear();
    }

    fn as_str(&self) -> &str {
        self.buf.as_str()
    }
}

impl NativeStrings for HostStrings {
    fn read(&self, slot: Val) -> Result<&str, Trap> {
        if slot.tag == ValTag::Handle as u8
            && slot.aux == HandleKind::StringSlot as u8
            && slot.data == 0
        {
            Ok(self.buf.as_str())
        } else {
            Err(Trap::InvalidHandle)
        }
    }

    fn alloc(&mut self, text: &str) -> Result<Val, Trap> {
        self.buf.clear();
        self.buf.push_str(text);
        Ok(Val::handle(HandleKind::StringSlot, 0))
    }
}

pub(crate) struct HostModelMirror {
    apis: Vec<HostApiPlan>,
    strings: HostStrings,
}

impl HostModelMirror {
    pub(crate) fn new() -> Self {
        Self {
            apis: Vec::new(),
            strings: HostStrings::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.apis.is_empty()
    }

    pub(crate) fn register_api(
        &mut self,
        desc: &'static ApiDescription,
        thunks: &'static [NativeThunk],
    ) {
        if desc.namespace.is_empty() || desc.namespace == "lang" {
            return;
        }
        let Some(plan) = build_api_plan(desc, thunks) else {
            return;
        };
        if let Some(existing) = self
            .apis
            .iter_mut()
            .find(|api| api.desc.namespace == desc.namespace)
        {
            *existing = plan;
        } else {
            self.apis.push(plan);
        }
    }

    pub(crate) fn seed_cache(
        &mut self,
        world: &World,
        rt: &VmRuntime,
        active_module: ModuleId,
        cache: &mut Vec<CachedField>,
    ) {
        if self.apis.is_empty() {
            return;
        }
        let mut handles = HostHandles::new();
        for api in &self.apis {
            for root in &api.roots {
                if !rt.module_imports_model(active_module, api.desc, root.model_name) {
                    continue;
                }
                handles.truncate(0);
                let Some(root_handle) =
                    call_singleton(world, root.singleton_thunk, &mut handles, &mut self.strings)
                else {
                    continue;
                };
                seed_instance_recursive(
                    world,
                    api,
                    root.root_instance,
                    root_handle,
                    &mut handles,
                    &mut self.strings,
                    cache,
                );
            }
        }
    }

    pub(crate) fn sync_deltas<L: LiveLink>(
        &mut self,
        world: &World,
        rt: &VmRuntime,
        active_module: ModuleId,
        tx: &mut DeviceTx<'_, L>,
        cache: &mut Vec<CachedField>,
        force_all: bool,
    ) -> u16 {
        if self.apis.is_empty() {
            return 0;
        }
        let mut sent = 0u16;
        let mut handles = HostHandles::new();
        let mut scratch = WireScratch::new();
        for api in &self.apis {
            for root in &api.roots {
                if !rt.module_imports_model(active_module, api.desc, root.model_name) {
                    continue;
                }
                handles.truncate(0);
                let Some(root_handle) =
                    call_singleton(world, root.singleton_thunk, &mut handles, &mut self.strings)
                else {
                    continue;
                };
                sync_instance_recursive(
                    world,
                    api,
                    root.root_instance,
                    root_handle,
                    &mut handles,
                    &mut self.strings,
                    &mut scratch,
                    tx,
                    cache,
                    force_all,
                    &mut sent,
                );
            }
        }
        sent
    }

    pub(crate) fn apply_edit(
        &mut self,
        world: &mut World,
        active_module: Option<ModuleId>,
        slot: u32,
        field_idx: u16,
        wire_val: WireVal<'_>,
    ) -> StatusCode {
        if !is_host_model_slot(ModelSlotId(slot)) {
            return StatusCode::NotFound;
        }
        let Some(mid) = active_module else {
            return StatusCode::NotFound;
        };
        let Some((api_idx, inst_idx)) = self.find_instance(slot) else {
            return StatusCode::NotFound;
        };
        let (desc, root_model_name, root_thunk, field_plan) = {
            let api = &self.apis[api_idx];
            let inst = &api.instances[inst_idx];
            let root = &api.roots[usize::from(inst.root_idx)];
            let Some(&field_plan) = inst.fields.iter().find(|f| f.field_idx == field_idx) else {
                return StatusCode::InvalidPayload;
            };
            (api.desc, root.model_name, root.singleton_thunk, field_plan)
        };
        let imported = world
            .resource::<VmRuntime>()
            .is_some_and(|rt| rt.module_imports_model(mid, desc, root_model_name));
        if !imported {
            return StatusCode::NotFound;
        }
        let Some(setter) = field_plan.setter else {
            return StatusCode::Unsupported;
        };

        let mut chain = [root_thunk; MAX_HOST_MODEL_DEPTH];
        let chain_len = self.collect_child_chain(api_idx, inst_idx, &mut chain);

        let mut handles = HostHandles::new();
        let Some(target_handle) = resolve_target_handle_write(
            world,
            root_thunk,
            &chain[..chain_len],
            &mut handles,
            &mut self.strings,
        ) else {
            return StatusCode::VmError;
        };

        match setter {
            HostSetter::Set {
                thunk,
                param_ty,
                ret_slots,
            } => {
                let Some(arg_val) = wire_val_to_host_arg(
                    wire_val,
                    &param_ty,
                    field_plan.enum_variants,
                    &mut self.strings,
                ) else {
                    return StatusCode::InvalidPayload;
                };
                let mut out = [Val::UNIT; MAX_SETTER_RET_SLOTS];
                let mut cx = NativeCx::with_access(
                    WorldAccess::Write(world),
                    Caps::READ_WORLD.union(Caps::WRITE_WORLD),
                )
                .with_handles(&mut handles)
                .with_strings(&mut self.strings);
                match thunk(
                    &mut cx,
                    &[target_handle, arg_val],
                    &mut out[..usize::from(ret_slots)],
                ) {
                    Ok(()) => StatusCode::Ok,
                    Err(_) => StatusCode::VmError,
                }
            }
            HostSetter::Toggle { thunk, ret_slots } => {
                let Some(desired) = wire_val_to_bool(wire_val) else {
                    return StatusCode::InvalidPayload;
                };
                let current = {
                    let mut out = [Val::UNIT; 1];
                    let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
                        .with_handles(&mut handles)
                        .with_strings(&mut self.strings);
                    if (field_plan.getter)(&mut cx, &[target_handle], &mut out).is_err() {
                        return StatusCode::VmError;
                    }
                    out[0].as_bool().unwrap_or(false)
                };
                if current == desired {
                    return StatusCode::Ok;
                }
                let mut out = [Val::UNIT; MAX_SETTER_RET_SLOTS];
                let mut cx = NativeCx::with_access(
                    WorldAccess::Write(world),
                    Caps::READ_WORLD.union(Caps::WRITE_WORLD),
                )
                .with_handles(&mut handles)
                .with_strings(&mut self.strings);
                match thunk(
                    &mut cx,
                    &[target_handle],
                    &mut out[..usize::from(ret_slots)],
                ) {
                    Ok(()) => StatusCode::Ok,
                    Err(_) => StatusCode::VmError,
                }
            }
        }
    }

    /// Read back a host model field after a remote edit + tick, updating `cache`
    /// and emitting a corrective `ModelDelta` if the native setter clamped or
    /// reconciled the value.
    pub(crate) fn reconcile_after_edit<L: LiveLink>(
        &mut self,
        world: &World,
        tx: &mut DeviceTx<'_, L>,
        cache: &mut Vec<CachedField>,
        slot: u32,
        field_idx: u16,
        requested: WireVal<'_>,
    ) {
        let Some((api_idx, inst_idx)) = self.find_instance(slot) else {
            return;
        };
        let (root_thunk, field_plan) = {
            let api = &self.apis[api_idx];
            let inst = &api.instances[inst_idx];
            let root = &api.roots[usize::from(inst.root_idx)];
            let Some(&field_plan) = inst.fields.iter().find(|f| f.field_idx == field_idx) else {
                return;
            };
            (root.singleton_thunk, field_plan)
        };
        let mut chain = [root_thunk; MAX_HOST_MODEL_DEPTH];
        let chain_len = self.collect_child_chain(api_idx, inst_idx, &mut chain);
        let mut handles = HostHandles::new();
        let Some(target_handle) = resolve_target_handle_read(
            world,
            root_thunk,
            &chain[..chain_len],
            &mut handles,
            &mut self.strings,
        ) else {
            return;
        };
        let mut scratch = WireScratch::new();
        let Some((val_bits, actual_wire)) = read_field_wire(
            world,
            target_handle,
            field_plan,
            &mut handles,
            &mut self.strings,
            &mut scratch,
        ) else {
            return;
        };
        super::record_cached_field(
            cache,
            CachedField {
                slot,
                field_idx,
                val_bits,
            },
        );
        if !wire_vals_match(requested, actual_wire) {
            tx.send(
                0,
                &ModelDelta {
                    slot,
                    field_idx,
                    value: actual_wire,
                },
            );
        }
    }

    fn find_instance(&self, slot: u32) -> Option<(usize, usize)> {
        let local_idx = (slot & HOST_MODEL_INSTANCE_MASK) as usize;
        for (api_idx, api) in self.apis.iter().enumerate() {
            if api
                .instances
                .get(local_idx)
                .is_some_and(|inst| inst.slot == slot)
            {
                return Some((api_idx, local_idx));
            }
        }
        None
    }

    fn collect_child_chain(
        &self,
        api_idx: usize,
        inst_idx: usize,
        out: &mut [NativeThunk; MAX_HOST_MODEL_DEPTH],
    ) -> usize {
        let api = &self.apis[api_idx];
        let mut len = 0usize;
        let mut cur = inst_idx;
        while let Some((parent_idx, getter)) = api.instances[cur].parent {
            if len >= out.len() {
                break;
            }
            out[len] = getter;
            len += 1;
            cur = usize::from(parent_idx);
        }
        out[..len].reverse();
        len
    }
}

fn build_api_plan(
    desc: &'static ApiDescription,
    thunks: &'static [NativeThunk],
) -> Option<HostApiPlan> {
    let mut roots = Vec::new();
    let mut instances = Vec::new();
    for model in desc.models {
        if !model.is_host_singleton() || instances.len() > HOST_MODEL_INSTANCE_MASK as usize {
            continue;
        }
        let Some(singleton_thunk) = find_singleton_thunk(desc, thunks, model.name) else {
            continue;
        };
        let root_idx = roots.len() as u16;
        let root_instance =
            build_instance_plan(desc, thunks, model, root_idx, None, &mut instances, 0);
        roots.push(HostRootPlan {
            model_name: model.name,
            root_instance,
            singleton_thunk,
        });
    }
    if roots.is_empty() {
        return None;
    }
    Some(HostApiPlan {
        desc,
        roots,
        instances,
    })
}

fn build_instance_plan(
    desc: &'static ApiDescription,
    thunks: &'static [NativeThunk],
    model: &'static ModelDesc,
    root_idx: u16,
    parent: Option<(u16, NativeThunk)>,
    instances: &mut Vec<HostInstancePlan>,
    depth: usize,
) -> u16 {
    let inst_id = instances.len() as u16;
    let slot = host_model_slot_id(desc.namespace, u32::from(inst_id)).0;
    instances.push(HostInstancePlan {
        slot,
        root_idx,
        parent,
        fields: Vec::new(),
        children: Vec::new(),
    });

    let mut fields = Vec::new();
    let mut children = Vec::new();
    for (logical_idx, field) in model.fields.iter().enumerate() {
        if field.flags.contains(FieldFlags::OWNED_CHILD)
            && depth < MAX_HOST_MODEL_DEPTH
            && instances.len() <= HOST_MODEL_INSTANCE_MASK as usize
            && let TyRef::Named(path) = field.ty
            && (path.namespace.is_empty() || path.namespace == desc.namespace)
            && let Some(child_model) = desc.models.iter().find(|m| m.name == path.name)
        {
            if let Some(child_getter) = find_field_getter(desc, thunks, model.name, field.name) {
                let child_id = build_instance_plan(
                    desc,
                    thunks,
                    child_model,
                    root_idx,
                    Some((inst_id, child_getter)),
                    instances,
                    depth + 1,
                );
                children.push((child_getter, child_id));
            }
            continue;
        }

        let enum_variants = unit_enum_variants(desc, &field.ty);
        if !is_mirrorable_field_ty(&field.ty, enum_variants) {
            continue;
        }
        let Some(getter) = find_field_getter(desc, thunks, model.name, field.name) else {
            continue;
        };
        let setter = find_field_setter(desc, thunks, model.name, field.name, &field.ty);
        fields.push(HostFieldPlan {
            field_idx: logical_idx as u16,
            ty: field.ty,
            getter,
            setter,
            enum_variants,
        });
    }

    instances[usize::from(inst_id)].fields = fields;
    instances[usize::from(inst_id)].children = children;
    inst_id
}

fn find_singleton_thunk(
    desc: &'static ApiDescription,
    thunks: &'static [NativeThunk],
    model_name: &str,
) -> Option<NativeThunk> {
    desc.callables().find_map(|(local_id, call)| {
        if let CallableRef::ModelSingleton(m) = call
            && m.name == model_name
        {
            thunks.get(usize::from(local_id)).copied()
        } else {
            None
        }
    })
}

fn find_field_getter(
    desc: &'static ApiDescription,
    thunks: &'static [NativeThunk],
    model_name: &str,
    field_name: &str,
) -> Option<NativeThunk> {
    desc.callables().find_map(|(local_id, call)| {
        if let CallableRef::ModelGet { model, field } = call
            && model.name == model_name
            && field.name == field_name
        {
            thunks.get(usize::from(local_id)).copied()
        } else {
            None
        }
    })
}

fn find_field_setter(
    desc: &'static ApiDescription,
    thunks: &'static [NativeThunk],
    model_name: &str,
    field_name: &str,
    field_ty: &TyRef,
) -> Option<HostSetter> {
    let mut toggle_fallback = None;
    for (local_id, call) in desc.callables() {
        let CallableRef::ModelMethod { model, item } = call else {
            continue;
        };
        if model.name != model_name || item.receiver != Receiver::RefMut || !item.erased.is_empty()
        {
            continue;
        }
        let Some(&thunk) = thunks.get(usize::from(local_id)) else {
            continue;
        };
        let Some(ret_slots) = ret_slot_count(desc, &item.ret) else {
            continue;
        };
        if item.params.len() == 1
            && item.name.strip_prefix("set_") == Some(field_name)
            && ty_compatible_for_setter(&item.params[0].ty, field_ty)
        {
            return Some(HostSetter::Set {
                thunk,
                param_ty: item.params[0].ty,
                ret_slots,
            });
        }
        if toggle_fallback.is_none()
            && *field_ty == TyRef::Bool
            && item.params.is_empty()
            && item.name.strip_prefix("toggle_") == Some(field_name)
        {
            toggle_fallback = Some(HostSetter::Toggle { thunk, ret_slots });
        }
    }
    toggle_fallback
}

fn ty_compatible_for_setter(param: &TyRef, field: &TyRef) -> bool {
    let p = unwrap_into(param);
    if p == field {
        return true;
    }
    matches!(
        (p, field),
        (TyRef::Str, TyRef::String) | (TyRef::String, TyRef::Str)
    )
}

fn unwrap_into(ty: &TyRef) -> &TyRef {
    match ty {
        TyRef::Into(inner) => inner,
        other => other,
    }
}

fn unit_enum_variants(desc: &'static ApiDescription, ty: &TyRef) -> Option<&'static [VariantDesc]> {
    let TyRef::Named(path) = ty else {
        return None;
    };
    if !path.namespace.is_empty() && path.namespace != desc.namespace {
        return None;
    }
    let type_desc = desc.find_type(path.name)?;
    let TypeKind::Enum { variants } = type_desc.kind else {
        return None;
    };
    if variants.is_empty() || variants.iter().any(|v| !v.fields.is_empty()) {
        return None;
    }
    Some(variants)
}

fn is_mirrorable_field_ty(ty: &TyRef, enum_variants: Option<&'static [VariantDesc]>) -> bool {
    if enum_variants.is_some() {
        return true;
    }
    match ty {
        TyRef::Bool
        | TyRef::I8
        | TyRef::I16
        | TyRef::I32
        | TyRef::Isize
        | TyRef::U8
        | TyRef::U16
        | TyRef::U32
        | TyRef::Usize
        | TyRef::F32
        | TyRef::Str
        | TyRef::String => true,
        TyRef::Named(path) => path.namespace == "mirui" && matches!(path.name, "Fixed" | "Color"),
        _ => false,
    }
}

fn ret_slot_count(desc: &'static ApiDescription, ty: &TyRef) -> Option<u8> {
    let slots = match ty {
        TyRef::Unit => 0,
        TyRef::Bool
        | TyRef::Char
        | TyRef::I8
        | TyRef::I16
        | TyRef::I32
        | TyRef::Isize
        | TyRef::U8
        | TyRef::U16
        | TyRef::U32
        | TyRef::Usize
        | TyRef::F32
        | TyRef::Str
        | TyRef::String => 1,
        TyRef::Named(path)
            if path.namespace == "mirui" && matches!(path.name, "Fixed" | "Color") =>
        {
            1
        }
        TyRef::Named(_) if unit_enum_variants(desc, ty).is_some() => 1,
        _ => return None,
    };
    (slots <= MAX_SETTER_RET_SLOTS).then_some(slots as u8)
}

fn call_singleton(
    world: &World,
    thunk: NativeThunk,
    handles: &mut HostHandles,
    strings: &mut HostStrings,
) -> Option<Val> {
    let mut out = [Val::UNIT; 1];
    let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
        .with_handles(handles)
        .with_strings(strings);
    thunk(&mut cx, &[], &mut out).ok()?;
    Some(out[0])
}

fn call_child_getter(
    world: &World,
    parent_handle: Val,
    thunk: NativeThunk,
    handles: &mut HostHandles,
    strings: &mut HostStrings,
) -> Option<Val> {
    let mut out = [Val::UNIT; 1];
    let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
        .with_handles(handles)
        .with_strings(strings);
    thunk(&mut cx, &[parent_handle], &mut out).ok()?;
    Some(out[0])
}

fn resolve_target_handle_read(
    world: &World,
    root_thunk: NativeThunk,
    child_chain: &[NativeThunk],
    handles: &mut HostHandles,
    strings: &mut HostStrings,
) -> Option<Val> {
    let mut current = call_singleton(world, root_thunk, handles, strings)?;
    for &getter in child_chain {
        current = call_child_getter(world, current, getter, handles, strings)?;
    }
    Some(current)
}

fn resolve_target_handle_write(
    world: &mut World,
    root_thunk: NativeThunk,
    child_chain: &[NativeThunk],
    handles: &mut HostHandles,
    strings: &mut HostStrings,
) -> Option<Val> {
    resolve_target_handle_read(world, root_thunk, child_chain, handles, strings)
}

fn read_field_wire<'a>(
    world: &World,
    handle: Val,
    field: HostFieldPlan,
    handles: &mut HostHandles,
    strings: &'a mut HostStrings,
    scratch: &'a mut WireScratch,
) -> Option<(u64, WireVal<'a>)> {
    strings.clear();
    let mut out = [Val::UNIT; 1];
    {
        let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
            .with_handles(handles)
            .with_strings(strings);
        (field.getter)(&mut cx, &[handle], &mut out).ok()?;
    }
    let val = out[0];
    if field.enum_variants.is_some() {
        let tag = val.as_u32().ok()?;
        let fp = u64::from(tag) ^ ENUM_FINGERPRINT_SALT;
        let wire = WireVal::Str(scratch.fmt(format_args!("#{tag}"))?);
        return Some((fp, wire));
    }
    if matches!(field.ty, TyRef::Str | TyRef::String)
        || (val.tag == ValTag::Handle as u8 && val.aux == HandleKind::StringSlot as u8)
    {
        let text = strings.as_str();
        let fp = fnv1a64(text.as_bytes()) ^ STRING_FINGERPRINT_SALT;
        return Some((fp, WireVal::Str(text)));
    }
    let wire = scalar_val_to_wire(val, scratch)?;
    Some((val.to_bits(), wire))
}

fn seed_instance_recursive(
    world: &World,
    api: &HostApiPlan,
    inst_idx: u16,
    handle: Val,
    handles: &mut HostHandles,
    strings: &mut HostStrings,
    cache: &mut Vec<CachedField>,
) {
    let inst = &api.instances[usize::from(inst_idx)];
    let mut scratch = WireScratch::new();
    for &field in &inst.fields {
        if let Some((val_bits, _)) =
            read_field_wire(world, handle, field, handles, strings, &mut scratch)
        {
            super::record_cached_field(
                cache,
                CachedField {
                    slot: inst.slot,
                    field_idx: field.field_idx,
                    val_bits,
                },
            );
        }
    }
    for &(child_getter, child_idx) in &inst.children {
        let saved_len = handles.len;
        if let Some(child_handle) = call_child_getter(world, handle, child_getter, handles, strings)
        {
            seed_instance_recursive(world, api, child_idx, child_handle, handles, strings, cache);
        }
        handles.truncate(saved_len);
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_instance_recursive<L: LiveLink>(
    world: &World,
    api: &HostApiPlan,
    inst_idx: u16,
    handle: Val,
    handles: &mut HostHandles,
    strings: &mut HostStrings,
    scratch: &mut WireScratch,
    tx: &mut DeviceTx<'_, L>,
    cache: &mut Vec<CachedField>,
    force_all: bool,
    sent: &mut u16,
) {
    let inst = &api.instances[usize::from(inst_idx)];
    for &field in &inst.fields {
        let Some((val_bits, value)) =
            read_field_wire(world, handle, field, handles, strings, scratch)
        else {
            continue;
        };
        let cached = CachedField {
            slot: inst.slot,
            field_idx: field.field_idx,
            val_bits,
        };
        if super::record_cached_field(cache, cached) || force_all {
            tx.send(
                0,
                &ModelDelta {
                    slot: inst.slot,
                    field_idx: field.field_idx,
                    value,
                },
            );
            *sent = sent.saturating_add(1);
        }
    }
    for &(child_getter, child_idx) in &inst.children {
        let saved_len = handles.len;
        if let Some(child_handle) = call_child_getter(world, handle, child_getter, handles, strings)
        {
            sync_instance_recursive(
                world,
                api,
                child_idx,
                child_handle,
                handles,
                strings,
                scratch,
                tx,
                cache,
                force_all,
                sent,
            );
        }
        handles.truncate(saved_len);
    }
}

fn wire_val_to_bool(wire_val: WireVal<'_>) -> Option<bool> {
    match wire_val {
        WireVal::Bool(b) => Some(b),
        WireVal::I32(0) => Some(false),
        WireVal::I32(1) => Some(true),
        WireVal::Str(raw) => match raw.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn wire_val_to_i32(wire_val: WireVal<'_>) -> Option<i32> {
    match wire_val {
        WireVal::I32(n) => Some(n),
        WireVal::Str(raw) => raw.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn wire_val_to_u32(wire_val: WireVal<'_>) -> Option<u32> {
    match wire_val {
        WireVal::I32(n) => u32::try_from(n).ok(),
        WireVal::Str(raw) => raw.trim().parse::<u32>().ok(),
        _ => None,
    }
}

fn wire_val_to_host_arg(
    wire_val: WireVal<'_>,
    param_ty: &TyRef,
    enum_variants: Option<&'static [VariantDesc]>,
    strings: &mut HostStrings,
) -> Option<Val> {
    let ty = unwrap_into(param_ty);
    if let Some(variants) = enum_variants {
        let tag = match wire_val {
            WireVal::I32(n) => u32::try_from(n).ok()?,
            WireVal::Str(raw) => {
                let trimmed = raw.trim();
                if let Some(idx) = variants.iter().position(|v| v.name == trimmed) {
                    idx as u32
                } else {
                    trimmed
                        .strip_prefix('#')
                        .unwrap_or(trimmed)
                        .parse::<u32>()
                        .ok()?
                }
            }
            _ => return None,
        };
        return ((tag as usize) < variants.len()).then_some(Val::u32(tag));
    }
    match ty {
        TyRef::Bool => wire_val_to_bool(wire_val).map(Val::bool),
        TyRef::I8 => wire_val_to_i32(wire_val)
            .filter(|&n| i8::try_from(n).is_ok())
            .map(Val::i32),
        TyRef::I16 => wire_val_to_i32(wire_val)
            .filter(|&n| i16::try_from(n).is_ok())
            .map(Val::i32),
        TyRef::I32 | TyRef::Isize => wire_val_to_i32(wire_val).map(Val::i32),
        TyRef::U8 => wire_val_to_u32(wire_val)
            .filter(|&n| u8::try_from(n).is_ok())
            .map(Val::u32),
        TyRef::U16 => wire_val_to_u32(wire_val)
            .filter(|&n| u16::try_from(n).is_ok())
            .map(Val::u32),
        TyRef::U32 | TyRef::Usize => wire_val_to_u32(wire_val).map(Val::u32),
        TyRef::F32 => match wire_val {
            WireVal::I32(n) => Some(Val::f32(n as f32)),
            WireVal::FixedBits(bits) => Some(Val::f32(Fixed::from_bits(bits).to_f32())),
            WireVal::Str(raw) => raw
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(Val::f32),
            WireVal::Bool(_) => None,
        },
        TyRef::Str | TyRef::String => match wire_val {
            WireVal::Str(text) => strings.alloc(text).ok(),
            _ => None,
        },
        TyRef::Named(path) if path.namespace == "mirui" && path.name == "Fixed" => match wire_val {
            WireVal::FixedBits(bits) => Some(Val::fixed(Fixed::from_bits(bits))),
            WireVal::I32(n) => Some(Val::fixed(Fixed::from_int(n))),
            WireVal::Str(raw) => raw
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| Val::fixed(Fixed::from_f32(f))),
            WireVal::Bool(_) => None,
        },
        TyRef::Named(path) if path.namespace == "mirui" && path.name == "Color" => match wire_val {
            WireVal::Str(raw) => parse_hex_color(raw).map(Val::color),
            _ => None,
        },
        _ => None,
    }
}

fn wire_vals_match(requested: WireVal<'_>, actual: WireVal<'_>) -> bool {
    match (requested, actual) {
        (WireVal::Bool(a), WireVal::Bool(b)) => a == b,
        (WireVal::I32(a), WireVal::I32(b)) => a == b,
        (WireVal::FixedBits(a), WireVal::FixedBits(b)) => a == b,
        (WireVal::Str(a), WireVal::Str(b)) => a == b,
        _ => false,
    }
}
