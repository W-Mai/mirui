//! Built-in native host-singleton reflection, path-addressed editing, and
//! zero-snapshot-alloc streaming mirror engine for `VmRuntime`.
//!
//! Automatically populated by [`crate::ModuleRegistry::register_native`] for
//! any [`mirui::api::NativeApi`] declaring `HOST_SINGLETON` models (zero work
//! and zero heap allocations for APIs without host singletons). Powers:
//! - [`crate::VmRuntime::inspect_models_with_world`] & [`crate::VmRuntime::edit_model`]
//!   for native desktop/TUI/Studio inspectors;
//! - [`crate::VmRuntime::visit_host_model_fields`],
//!   [`crate::VmRuntime::read_host_model_field`], and
//!   [`crate::VmRuntime::edit_host_model_field`] for zero-snapshot-alloc wire
//!   mirroring (such as `mirui-live`).

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;

use mirui::api::Caps;
use mirui::ecs::World;
use mirui::types::{Color, Fixed};
use mirui_schema::api::{
    ApiDescription, CallableRef, FieldDesc, FieldFlags, ModelDesc, Receiver, TyRef, VariantDesc,
};

use super::host::{
    ActiveNativeImports, HOST_MODEL_INSTANCE_MASK, HostEditError, HostFieldInput, HostFieldValue,
    MAX_HOST_MODEL_DEPTH, host_model_slot_id, is_host_model_slot, ty_compatible_for_setter,
    unit_enum_variants, view_imports_model,
};
use super::types::{
    FieldPathSeg, FloatWidth, InspectedChild, InspectedEnumVariant, InspectedField, InspectedValue,
    IntWidth, ModelEditOp, ModelEditTarget, ModelNodeSnapshot, ScalarInput, parse_hex_color,
};
use crate::WorldAccess;
use crate::format::ModuleView;
use crate::model::ModelSlotId;
use crate::native::{NativeCx, NativeHandles, NativeStrings, NativeThunk, Trap};
use crate::reflect::ReflectVariantStyle;
use crate::val::{HandleKind, Val, ValTag};

const MAX_SETTER_RET_SLOTS: usize = 8;
const ENUM_FINGERPRINT_SALT: u64 = 0x454e_554d_5441_4700;
const STRING_FINGERPRINT_SALT: u64 = 0x5354_525f_534c_4f54;

#[derive(Clone, Copy)]
enum NativeHostSetter {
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
struct NativeHostField {
    field_idx: u16,
    desc: &'static FieldDesc,
    getter: NativeThunk,
    setter: Option<NativeHostSetter>,
    enum_variants: Option<&'static [VariantDesc]>,
}

struct NativeHostInstance {
    slot: ModelSlotId,
    model_idx: u16,
    model: &'static ModelDesc,
    root_idx: u16,
    parent: Option<(u16, NativeThunk)>,
    fields: Vec<NativeHostField>,
    children: Vec<(NativeThunk, &'static str, u16)>,
}

struct NativeHostRoot {
    model_name: &'static str,
    root_instance: u16,
    singleton_thunk: NativeThunk,
}

/// Precomputed reflection and live-mirroring plan for one native API's
/// `HOST_SINGLETON` models and their recursive `OWNED_CHILD` trees.
pub(crate) struct NativeHostApi {
    desc: &'static ApiDescription,
    roots: Vec<NativeHostRoot>,
    instances: Vec<NativeHostInstance>,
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

/// Borrowed single-slot string arena avoiding steady-state heap allocations.
struct BorrowedHostStrings<'a> {
    buf: &'a mut String,
}

impl<'a> BorrowedHostStrings<'a> {
    fn new(buf: &'a mut String) -> Self {
        Self { buf }
    }

    fn clear(&mut self) {
        self.buf.clear();
    }

    fn as_str(&self) -> &str {
        self.buf.as_str()
    }
}

impl NativeStrings for BorrowedHostStrings<'_> {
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

impl NativeHostApi {
    /// Build a plan if `desc` declares at least one `HOST_SINGLETON` model.
    pub(crate) fn build(desc: &'static ApiDescription, thunks: &[NativeThunk]) -> Option<Rc<Self>> {
        if desc.namespace.is_empty() || desc.namespace == "lang" {
            return None;
        }
        if !desc.models.iter().any(ModelDesc::is_host_singleton) {
            return None;
        }
        let mut roots = Vec::new();
        let mut instances = Vec::new();
        for (model_idx, model) in desc.models.iter().enumerate() {
            if !model.is_host_singleton() || instances.len() > HOST_MODEL_INSTANCE_MASK as usize {
                continue;
            }
            let Some(singleton_thunk) = find_singleton_thunk(desc, thunks, model.name) else {
                continue;
            };
            let root_idx = roots.len() as u16;
            let root_instance = build_instance(
                desc,
                thunks,
                model_idx as u16,
                model,
                root_idx,
                None,
                &mut instances,
                0,
            );
            roots.push(NativeHostRoot {
                model_name: model.name,
                root_instance,
                singleton_thunk,
            });
        }
        if roots.is_empty() {
            return None;
        }
        Some(Rc::new(Self {
            desc,
            roots,
            instances,
        }))
    }

    pub(crate) fn namespace(&self) -> &'static str {
        self.desc.namespace
    }

    pub(crate) fn find_instance(&self, slot: ModelSlotId) -> Option<usize> {
        if !is_host_model_slot(slot) {
            return None;
        }
        let local_idx = (slot.0 & HOST_MODEL_INSTANCE_MASK) as usize;
        self.instances
            .get(local_idx)
            .is_some_and(|inst| inst.slot == slot)
            .then_some(local_idx)
    }

    /// Build full [`ModelNodeSnapshot`] trees for active imported host singletons.
    pub(crate) fn snapshot_models(
        &self,
        world: &World,
        active: &ActiveNativeImports,
    ) -> Vec<ModelNodeSnapshot> {
        let mut out = Vec::new();
        if !active.imports_namespace(self.desc.namespace) {
            return out;
        }
        let mut handles = HostHandles::new();
        let mut str_buf = String::new();
        for root in &self.roots {
            if !active.imports_model(self.desc, root.model_name) {
                continue;
            }
            handles.truncate(0);
            let mut strings = BorrowedHostStrings::new(&mut str_buf);
            let Some(root_handle) =
                call_singleton(world, root.singleton_thunk, &mut handles, &mut strings)
            else {
                continue;
            };
            out.push(self.snapshot_instance(
                world,
                root.root_instance,
                root_handle,
                &mut handles,
                &mut str_buf,
            ));
        }
        out
    }

    fn snapshot_instance(
        &self,
        world: &World,
        inst_idx: u16,
        handle: Val,
        handles: &mut HostHandles,
        str_buf: &mut String,
    ) -> ModelNodeSnapshot {
        let inst = &self.instances[usize::from(inst_idx)];
        let mut fields = Vec::with_capacity(inst.fields.len());
        for &field in &inst.fields {
            let mut strings = BorrowedHostStrings::new(str_buf);
            if let Some((_, val)) = read_field_value(world, handle, field, handles, &mut strings) {
                let inspected = host_value_to_inspected(field, val);
                fields.push(InspectedField {
                    index: field.field_idx,
                    slot_offset: field.field_idx,
                    slot_count: 1,
                    name: String::from(field.desc.name),
                    type_name: format_field_ty_name(&field.desc.ty),
                    observed: field.desc.flags.contains(FieldFlags::OBSERVED),
                    persisted: false,
                    editable: field.setter.is_some(),
                    value: inspected,
                });
            }
        }
        let mut children = Vec::with_capacity(inst.children.len());
        for (child_idx, &(child_getter, field_name, child_inst)) in inst.children.iter().enumerate()
        {
            let saved_len = handles.len;
            let mut strings = BorrowedHostStrings::new(str_buf);
            if let Some(child_handle) =
                call_child_getter(world, handle, child_getter, handles, &mut strings)
            {
                let node =
                    self.snapshot_instance(world, child_inst, child_handle, handles, str_buf);
                children.push(InspectedChild::Model {
                    child_idx: child_idx as u16,
                    field_name: String::from(field_name),
                    node: Box::new(node),
                });
            }
            handles.truncate(saved_len);
        }
        ModelNodeSnapshot {
            slot: inst.slot,
            generation: 1,
            model_idx: inst.model_idx,
            name: String::from(inst.model.name),
            exported: true,
            fields,
            children,
        }
    }

    /// Zero-snapshot-alloc streaming scan of every mirrorable field on active
    /// imported host singletons.
    pub(crate) fn visit_fields(
        &self,
        world: &World,
        view: ModuleView<'_>,
        str_buf: &mut String,
        visitor: &mut impl FnMut(ModelSlotId, u16, u64, HostFieldValue<'_>),
    ) {
        let mut handles = HostHandles::new();
        for root in &self.roots {
            if !view_imports_model(view, self.desc, root.model_name) {
                continue;
            }
            handles.truncate(0);
            let mut strings = BorrowedHostStrings::new(str_buf);
            let Some(root_handle) =
                call_singleton(world, root.singleton_thunk, &mut handles, &mut strings)
            else {
                continue;
            };
            self.visit_instance_recursive(
                world,
                root.root_instance,
                root_handle,
                &mut handles,
                str_buf,
                visitor,
            );
        }
    }

    fn visit_instance_recursive(
        &self,
        world: &World,
        inst_idx: u16,
        handle: Val,
        handles: &mut HostHandles,
        str_buf: &mut String,
        visitor: &mut impl FnMut(ModelSlotId, u16, u64, HostFieldValue<'_>),
    ) {
        let inst = &self.instances[usize::from(inst_idx)];
        for &field in &inst.fields {
            let mut strings = BorrowedHostStrings::new(str_buf);
            if let Some((fp, value)) = read_field_value(world, handle, field, handles, &mut strings)
            {
                visitor(inst.slot, field.field_idx, fp, value);
            }
        }
        for &(child_getter, _, child_inst) in &inst.children {
            let saved_len = handles.len;
            let mut strings = BorrowedHostStrings::new(str_buf);
            if let Some(child_handle) =
                call_child_getter(world, handle, child_getter, handles, &mut strings)
            {
                self.visit_instance_recursive(
                    world,
                    child_inst,
                    child_handle,
                    handles,
                    str_buf,
                    visitor,
                );
            }
            handles.truncate(saved_len);
        }
    }

    /// Read a single field on `inst_idx` without allocating snapshots.
    pub(crate) fn read_field<R>(
        &self,
        world: &World,
        inst_idx: usize,
        field_idx: u16,
        str_buf: &mut String,
        reader: impl FnOnce(u64, HostFieldValue<'_>) -> R,
    ) -> Option<R> {
        let inst = self.instances.get(inst_idx)?;
        let root = &self.roots[usize::from(inst.root_idx)];
        let &field = inst.fields.iter().find(|f| f.field_idx == field_idx)?;
        let mut chain = [root.singleton_thunk; MAX_HOST_MODEL_DEPTH];
        let chain_len = self.collect_child_chain(inst_idx, &mut chain);
        let mut handles = HostHandles::new();
        let mut strings = BorrowedHostStrings::new(str_buf);
        let target_handle = resolve_target_handle(
            world,
            root.singleton_thunk,
            &chain[..chain_len],
            &mut handles,
            &mut strings,
        )?;
        let (fp, value) =
            read_field_value(world, target_handle, field, &mut handles, &mut strings)?;
        Some(reader(fp, value))
    }

    /// Apply a path-addressed [`ModelEditOp`] to a real native host singleton.
    pub(crate) fn edit_model_op(
        &self,
        world: &mut World,
        inst_idx: usize,
        imported: bool,
        target: &ModelEditTarget,
        op: &ModelEditOp,
    ) -> bool {
        if !imported {
            return false;
        }
        let Some((first, rest)) = target.path.split_first() else {
            return false;
        };
        if !rest.is_empty() {
            return false;
        }
        let field_idx = match *first {
            FieldPathSeg::Field(i) | FieldPathSeg::SlotOffset(i) => i,
            _ => return false,
        };
        let mut scratch = String::new();
        let Some(input) = model_edit_op_to_input(op, &mut scratch) else {
            return false;
        };
        self.edit_field(world, inst_idx, true, field_idx, input)
            .is_ok()
    }

    /// Invoke the matching `set_<field>` (or boolean `toggle_<field>`) setter on
    /// `inst_idx` directly against `World`.
    pub(crate) fn edit_field(
        &self,
        world: &mut World,
        inst_idx: usize,
        imported: bool,
        field_idx: u16,
        input: HostFieldInput<'_>,
    ) -> Result<(), HostEditError> {
        if !imported {
            return Err(HostEditError::NotFound);
        }
        let inst = self
            .instances
            .get(inst_idx)
            .ok_or(HostEditError::NotFound)?;
        let root = &self.roots[usize::from(inst.root_idx)];
        let &field = inst
            .fields
            .iter()
            .find(|f| f.field_idx == field_idx)
            .ok_or(HostEditError::InvalidPayload)?;
        let setter = field.setter.ok_or(HostEditError::ReadOnly)?;

        let mut chain = [root.singleton_thunk; MAX_HOST_MODEL_DEPTH];
        let chain_len = self.collect_child_chain(inst_idx, &mut chain);
        let mut handles = HostHandles::new();
        let mut str_buf = String::new();
        let mut strings = BorrowedHostStrings::new(&mut str_buf);
        let target_handle = resolve_target_handle(
            world,
            root.singleton_thunk,
            &chain[..chain_len],
            &mut handles,
            &mut strings,
        )
        .ok_or(HostEditError::VmError)?;

        match setter {
            NativeHostSetter::Set {
                thunk,
                param_ty,
                ret_slots,
            } => {
                let arg_val = input_to_val(input, &param_ty, field.enum_variants, &mut strings)
                    .ok_or(HostEditError::InvalidPayload)?;
                let mut out = [Val::UNIT; MAX_SETTER_RET_SLOTS];
                let mut cx = NativeCx::with_access(
                    WorldAccess::Write(world),
                    Caps::READ_WORLD.union(Caps::WRITE_WORLD),
                )
                .with_handles(&mut handles)
                .with_strings(&mut strings);
                thunk(
                    &mut cx,
                    &[target_handle, arg_val],
                    &mut out[..usize::from(ret_slots)],
                )
                .map_err(|_| HostEditError::VmError)
            }
            NativeHostSetter::Toggle { thunk, ret_slots } => {
                let desired = input_to_bool(input).ok_or(HostEditError::InvalidPayload)?;
                let current = {
                    let mut out = [Val::UNIT; 1];
                    let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
                        .with_handles(&mut handles)
                        .with_strings(&mut strings);
                    (field.getter)(&mut cx, &[target_handle], &mut out)
                        .map_err(|_| HostEditError::VmError)?;
                    out[0].as_bool().unwrap_or(false)
                };
                if current == desired {
                    return Ok(());
                }
                let mut out = [Val::UNIT; MAX_SETTER_RET_SLOTS];
                let mut cx = NativeCx::with_access(
                    WorldAccess::Write(world),
                    Caps::READ_WORLD.union(Caps::WRITE_WORLD),
                )
                .with_handles(&mut handles)
                .with_strings(&mut strings);
                thunk(
                    &mut cx,
                    &[target_handle],
                    &mut out[..usize::from(ret_slots)],
                )
                .map_err(|_| HostEditError::VmError)
            }
        }
    }

    pub(crate) fn root_model_name_for(&self, inst_idx: usize) -> Option<&'static str> {
        let inst = self.instances.get(inst_idx)?;
        Some(self.roots[usize::from(inst.root_idx)].model_name)
    }

    pub(crate) fn desc(&self) -> &'static ApiDescription {
        self.desc
    }

    fn collect_child_chain(
        &self,
        inst_idx: usize,
        out: &mut [NativeThunk; MAX_HOST_MODEL_DEPTH],
    ) -> usize {
        let mut len = 0usize;
        let mut cur = inst_idx;
        while let Some((parent_idx, getter)) = self.instances[cur].parent {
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

#[allow(clippy::too_many_arguments)]
fn build_instance(
    desc: &'static ApiDescription,
    thunks: &[NativeThunk],
    model_idx: u16,
    model: &'static ModelDesc,
    root_idx: u16,
    parent: Option<(u16, NativeThunk)>,
    instances: &mut Vec<NativeHostInstance>,
    depth: usize,
) -> u16 {
    let inst_id = instances.len() as u16;
    let slot = host_model_slot_id(desc.namespace, u32::from(inst_id));
    instances.push(NativeHostInstance {
        slot,
        model_idx,
        model,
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
            && let Some((cidx, child_model)) = desc
                .models
                .iter()
                .enumerate()
                .find(|(_, m)| m.name == path.name)
        {
            if let Some(child_getter) = find_field_getter(desc, thunks, model.name, field.name) {
                let child_id = build_instance(
                    desc,
                    thunks,
                    cidx as u16,
                    child_model,
                    root_idx,
                    Some((inst_id, child_getter)),
                    instances,
                    depth + 1,
                );
                children.push((child_getter, field.name, child_id));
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
        fields.push(NativeHostField {
            field_idx: logical_idx as u16,
            desc: field,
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
    thunks: &[NativeThunk],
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
    thunks: &[NativeThunk],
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
    thunks: &[NativeThunk],
    model_name: &str,
    field_name: &str,
    field_ty: &TyRef,
) -> Option<NativeHostSetter> {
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
            return Some(NativeHostSetter::Set {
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
            toggle_fallback = Some(NativeHostSetter::Toggle { thunk, ret_slots });
        }
    }
    toggle_fallback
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
    strings: &mut BorrowedHostStrings<'_>,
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
    strings: &mut BorrowedHostStrings<'_>,
) -> Option<Val> {
    let mut out = [Val::UNIT; 1];
    let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
        .with_handles(handles)
        .with_strings(strings);
    thunk(&mut cx, &[parent_handle], &mut out).ok()?;
    Some(out[0])
}

fn resolve_target_handle(
    world: &World,
    root_thunk: NativeThunk,
    child_chain: &[NativeThunk],
    handles: &mut HostHandles,
    strings: &mut BorrowedHostStrings<'_>,
) -> Option<Val> {
    let mut current = call_singleton(world, root_thunk, handles, strings)?;
    for &getter in child_chain {
        current = call_child_getter(world, current, getter, handles, strings)?;
    }
    Some(current)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn read_field_value<'a>(
    world: &World,
    handle: Val,
    field: NativeHostField,
    handles: &mut HostHandles,
    strings: &'a mut BorrowedHostStrings<'_>,
) -> Option<(u64, HostFieldValue<'a>)> {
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
        return Some((
            u64::from(tag) ^ ENUM_FINGERPRINT_SALT,
            HostFieldValue::Enum(tag),
        ));
    }
    if matches!(field.desc.ty, TyRef::Str | TyRef::String)
        || (val.tag == ValTag::Handle as u8 && val.aux == HandleKind::StringSlot as u8)
    {
        let text = strings.as_str();
        let fp = fnv1a64(text.as_bytes()) ^ STRING_FINGERPRINT_SALT;
        return Some((fp, HostFieldValue::Str(text)));
    }
    let fp = val.to_bits();
    let value = match val.tag_enum()? {
        ValTag::Bool => HostFieldValue::Bool(val.as_bool().ok()?),
        ValTag::I32 => HostFieldValue::I32(val.as_i32().ok()?),
        ValTag::U32 => HostFieldValue::U32(val.as_u32().ok()?),
        ValTag::F32 => HostFieldValue::F32(val.as_f32().ok()?),
        ValTag::Fixed => HostFieldValue::Fixed(val.as_fixed().ok()?),
        ValTag::Color => HostFieldValue::Color(val.as_color().ok()?),
        ValTag::Enum => HostFieldValue::Enum(val.data),
        _ => return None,
    };
    Some((fp, value))
}

fn input_to_bool(input: HostFieldInput<'_>) -> Option<bool> {
    match input {
        HostFieldInput::Bool(b) => Some(b),
        HostFieldInput::I32(0) => Some(false),
        HostFieldInput::I32(1) => Some(true),
        HostFieldInput::Str(raw) => match raw.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        HostFieldInput::I32(_) | HostFieldInput::Fixed(_) => None,
    }
}

fn input_to_i32(input: HostFieldInput<'_>) -> Option<i32> {
    match input {
        HostFieldInput::I32(n) => Some(n),
        HostFieldInput::Str(raw) => raw.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn input_to_u32(input: HostFieldInput<'_>) -> Option<u32> {
    match input {
        HostFieldInput::I32(n) => u32::try_from(n).ok(),
        HostFieldInput::Str(raw) => raw.trim().parse::<u32>().ok(),
        _ => None,
    }
}

fn input_to_val(
    input: HostFieldInput<'_>,
    param_ty: &TyRef,
    enum_variants: Option<&'static [VariantDesc]>,
    strings: &mut BorrowedHostStrings<'_>,
) -> Option<Val> {
    let ty = match param_ty {
        TyRef::Into(inner) => inner,
        other => other,
    };
    if let Some(variants) = enum_variants {
        let tag = match input {
            HostFieldInput::I32(n) => u32::try_from(n).ok()?,
            HostFieldInput::Str(raw) => {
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
        TyRef::Bool => input_to_bool(input).map(Val::bool),
        TyRef::I8 => input_to_i32(input)
            .filter(|&n| i8::try_from(n).is_ok())
            .map(Val::i32),
        TyRef::I16 => input_to_i32(input)
            .filter(|&n| i16::try_from(n).is_ok())
            .map(Val::i32),
        TyRef::I32 | TyRef::Isize => input_to_i32(input).map(Val::i32),
        TyRef::U8 => input_to_u32(input)
            .filter(|&n| u8::try_from(n).is_ok())
            .map(Val::u32),
        TyRef::U16 => input_to_u32(input)
            .filter(|&n| u16::try_from(n).is_ok())
            .map(Val::u32),
        TyRef::U32 | TyRef::Usize => input_to_u32(input).map(Val::u32),
        TyRef::F32 => match input {
            HostFieldInput::I32(n) => Some(Val::f32(n as f32)),
            HostFieldInput::Fixed(fx) => Some(Val::f32(fx.to_f32())),
            HostFieldInput::Str(raw) => raw
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(Val::f32),
            HostFieldInput::Bool(_) => None,
        },
        TyRef::Str | TyRef::String => match input {
            HostFieldInput::Str(text) => strings.alloc(text).ok(),
            _ => None,
        },
        TyRef::Named(path) if path.namespace == "mirui" && path.name == "Fixed" => match input {
            HostFieldInput::Fixed(fx) => Some(Val::fixed(fx)),
            HostFieldInput::I32(n) => Some(Val::fixed(Fixed::from_int(n))),
            HostFieldInput::Str(raw) => raw
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| Val::fixed(Fixed::from_f32(f))),
            HostFieldInput::Bool(_) => None,
        },
        TyRef::Named(path) if path.namespace == "mirui" && path.name == "Color" => match input {
            HostFieldInput::Str(raw) => {
                let (r, g, b, a) = parse_hex_color(raw)?;
                Some(Val::color(Color::rgba(r, g, b, a)))
            }
            _ => None,
        },
        _ => None,
    }
}

fn model_edit_op_to_input<'a>(
    op: &'a ModelEditOp,
    scratch: &'a mut String,
) -> Option<HostFieldInput<'a>> {
    match op {
        ModelEditOp::SetScalar(ScalarInput::Bool(b)) => Some(HostFieldInput::Bool(*b)),
        ModelEditOp::SetScalar(ScalarInput::Signed(v)) => {
            i32::try_from(*v).ok().map(HostFieldInput::I32)
        }
        ModelEditOp::SetScalar(ScalarInput::Unsigned(v)) => {
            if let Ok(i) = i32::try_from(*v) {
                Some(HostFieldInput::I32(i))
            } else {
                *scratch = format!("{v}");
                Some(HostFieldInput::Str(scratch.as_str()))
            }
        }
        ModelEditOp::SetScalar(ScalarInput::Float(v)) => {
            *scratch = format!("{v}");
            Some(HostFieldInput::Str(scratch.as_str()))
        }
        ModelEditOp::SetScalar(ScalarInput::FixedBits(bits)) => {
            Some(HostFieldInput::Fixed(Fixed::from_bits(*bits)))
        }
        ModelEditOp::SetScalar(ScalarInput::FixedFloat(v)) => v
            .is_finite()
            .then(|| HostFieldInput::Fixed(Fixed::from_f32(*v as f32))),
        ModelEditOp::SetScalar(ScalarInput::Color { r, g, b, a }) => {
            *scratch = format!("#{r:02x}{g:02x}{b:02x}{a:02x}");
            Some(HostFieldInput::Str(scratch.as_str()))
        }
        ModelEditOp::SetString(s) => Some(HostFieldInput::Str(s.as_str())),
        ModelEditOp::SetEnumVariant { disc } => {
            *scratch = format!("#{disc}");
            Some(HostFieldInput::Str(scratch.as_str()))
        }
        _ => None,
    }
}

fn host_value_to_inspected(field: NativeHostField, val: HostFieldValue<'_>) -> InspectedValue {
    match val {
        HostFieldValue::Bool(b) => InspectedValue::Bool(b),
        HostFieldValue::I32(n) => {
            let width = match field.desc.ty {
                TyRef::I8 => IntWidth::I8,
                TyRef::I16 => IntWidth::I16,
                TyRef::Isize => IntWidth::Isize,
                _ => IntWidth::I32,
            };
            InspectedValue::Signed {
                width,
                value: i64::from(n),
            }
        }
        HostFieldValue::U32(n) => {
            let width = match field.desc.ty {
                TyRef::U8 => IntWidth::U8,
                TyRef::U16 => IntWidth::U16,
                TyRef::Usize => IntWidth::Usize,
                _ => IntWidth::U32,
            };
            InspectedValue::Unsigned {
                width,
                value: u64::from(n),
            }
        }
        HostFieldValue::F32(f) => InspectedValue::Float {
            width: FloatWidth::F32,
            bits: f64::from(f).to_bits(),
            formatted: format!("{f}"),
        },
        HostFieldValue::Fixed(fx) => InspectedValue::Fixed {
            raw_bits: fx.to_bits(),
            formatted: format!("{fx}"),
        },
        HostFieldValue::Color(c) => InspectedValue::Color {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        },
        HostFieldValue::Str(s) => InspectedValue::String(String::from(s)),
        HostFieldValue::Enum(tag) => {
            let variants = field.enum_variants.unwrap_or(&[]);
            let variant_name = variants
                .get(tag as usize)
                .map(|v| String::from(v.name))
                .unwrap_or_else(|| format!("#{tag}"));
            let type_name = match field.desc.ty {
                TyRef::Named(path) => String::from(path.name),
                _ => String::from("Enum"),
            };
            InspectedValue::Enum {
                type_name,
                disc: tag,
                variant_name,
                style: ReflectVariantStyle::Unit,
                variants: variants
                    .iter()
                    .enumerate()
                    .map(|(idx, v)| InspectedEnumVariant {
                        disc: idx as u32,
                        name: String::from(v.name),
                        has_payload: !v.fields.is_empty(),
                    })
                    .collect(),
                fields: Vec::new(),
            }
        }
    }
}

fn format_field_ty_name(ty: &TyRef) -> String {
    match ty {
        TyRef::Bool => String::from("bool"),
        TyRef::I8 => String::from("i8"),
        TyRef::I16 => String::from("i16"),
        TyRef::I32 => String::from("i32"),
        TyRef::Isize => String::from("isize"),
        TyRef::U8 => String::from("u8"),
        TyRef::U16 => String::from("u16"),
        TyRef::U32 => String::from("u32"),
        TyRef::Usize => String::from("usize"),
        TyRef::F32 => String::from("f32"),
        TyRef::Str => String::from("&str"),
        TyRef::String => String::from("String"),
        TyRef::Named(path) => String::from(path.name),
        _ => String::from("?"),
    }
}
