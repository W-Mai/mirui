//! Single native `HOST_SINGLETON` reflection, editing, and zero-snapshot-alloc
//! streaming mirror engine for `VmRuntime`.
//!
//! Automatically populated by [`crate::ModuleRegistry::register_native`] for
//! any [`mirui::api::NativeApi`] declaring `HOST_SINGLETON` models (zero work
//! and zero allocations for APIs without host singletons). Reuses
//! `mirvm::inspect::edit::scalar::encode_single_slot_scalar`, `ScalarInput`,
//! `parse_hex_color`, and `format_ty_name` with zero parallel codec paths.

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;

use mirui::api::Caps;
use mirui::ecs::World;
use mirui_schema::api::{
    ApiDescription, CallableRef, FieldDesc, FieldFlags, ModelDesc, Receiver, TyRef, VariantDesc,
};

use super::edit::scalar::encode_single_slot_scalar;
use super::host::{
    ActiveNativeImports, HOST_MODEL_INSTANCE_MASK, HostEditError, HostFieldEdit, HostFieldValue,
    MAX_HOST_MODEL_DEPTH, format_ty_name, host_model_slot_id, is_host_model_slot,
    string_field_fingerprint, ty_compatible_for_setter, unit_enum_variants, view_imports_model,
};
use super::types::{
    FieldPathSeg, FloatWidth, InspectedChild, InspectedEnumVariant, InspectedField, InspectedValue,
    IntWidth, ModelEditOp, ModelEditTarget, ModelNodeSnapshot, ScalarInput, parse_hex_color,
};
use crate::WorldAccess;
use crate::format::ModuleView;
use crate::model::ModelSlotId;
use crate::native::{NativeCx, NativeHandles, NativeStrings, NativeThunk, Trap};
use crate::reflect::{ReflectType, ReflectVariantStyle};
use crate::val::{HandleKind, Val, ValTag};

const MAX_SETTER_RET_SLOTS: usize = 8;
const ENUM_FINGERPRINT_SALT: u64 = 0x454e_554d_5441_4700;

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

pub(crate) struct NativeHostApi {
    desc: &'static ApiDescription,
    roots: Vec<NativeHostRoot>,
    instances: Vec<NativeHostInstance>,
}

/// Fixed stack-backed handle arena sized for `MAX_HOST_MODEL_DEPTH`.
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

    fn idx(slot: Val) -> Result<usize, Trap> {
        if slot.tag == ValTag::Handle as u8 && slot.aux == HandleKind::Opaque as u8 {
            Ok(slot.data as usize)
        } else {
            Err(Trap::InvalidHandle)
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
        self.slots
            .get(Self::idx(slot)?)
            .and_then(|item| item.as_deref())
            .ok_or(Trap::InvalidHandle)
    }

    fn get_mut(&mut self, slot: Val) -> Result<&mut dyn Any, Trap> {
        self.slots
            .get_mut(Self::idx(slot)?)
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
        self.slots
            .get(Self::idx(slot)?)
            .and_then(Option::clone)
            .ok_or(Trap::InvalidHandle)
    }

    fn take(&mut self, slot: Val) -> Result<Rc<dyn Any>, Trap> {
        let entry = self
            .slots
            .get_mut(Self::idx(slot)?)
            .ok_or(Trap::InvalidHandle)?;
        match entry {
            Some(value) if Rc::strong_count(value) == 1 => entry.take().ok_or(Trap::InvalidHandle),
            _ => Err(Trap::InvalidHandle),
        }
    }
}

/// Borrowed single-slot string arena avoiding steady-state arena reallocations.
struct BorrowedHostStrings<'a>(&'a mut String);

impl NativeStrings for BorrowedHostStrings<'_> {
    fn read(&self, slot: Val) -> Result<&str, Trap> {
        if slot.tag == ValTag::Handle as u8
            && slot.aux == HandleKind::StringSlot as u8
            && slot.data == 0
        {
            Ok(self.0.as_str())
        } else {
            Err(Trap::InvalidHandle)
        }
    }

    fn alloc(&mut self, text: &str) -> Result<Val, Trap> {
        self.0.clear();
        self.0.push_str(text);
        Ok(Val::handle(HandleKind::StringSlot, 0))
    }
}

impl NativeHostApi {
    pub(crate) fn build(desc: &'static ApiDescription, thunks: &[NativeThunk]) -> Option<Rc<Self>> {
        if desc.namespace.is_empty()
            || desc.namespace == "lang"
            || !desc.models.iter().any(ModelDesc::is_host_singleton)
        {
            return None;
        }
        let mut roots = Vec::new();
        let mut instances = Vec::new();
        for (model_idx, model) in desc.models.iter().enumerate() {
            if !model.is_host_singleton() || instances.len() > HOST_MODEL_INSTANCE_MASK as usize {
                continue;
            }
            let Some(singleton_thunk) = find_thunk(
                desc,
                thunks,
                |c| matches!(c, CallableRef::ModelSingleton(m) if m.name == model.name),
            ) else {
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
        (!roots.is_empty()).then(|| {
            Rc::new(Self {
                desc,
                roots,
                instances,
            })
        })
    }

    pub(crate) fn namespace(&self) -> &'static str {
        self.desc.namespace
    }

    pub(crate) fn desc(&self) -> &'static ApiDescription {
        self.desc
    }

    pub(crate) fn root_model_name_for(&self, inst_idx: usize) -> Option<&'static str> {
        Some(self.roots[usize::from(self.instances.get(inst_idx)?.root_idx)].model_name)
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
            let Some(h) = call_read_1(world, root.singleton_thunk, &[], &mut handles, &mut str_buf)
            else {
                continue;
            };
            out.push(self.snapshot_instance(
                world,
                root.root_instance,
                h,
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
        let fields = inst
            .fields
            .iter()
            .filter_map(|&field| {
                let (_, val) = read_field_value(world, handle, field, handles, str_buf)?;
                Some(InspectedField {
                    index: field.field_idx,
                    slot_offset: field.field_idx,
                    slot_count: 1,
                    name: String::from(field.desc.name),
                    type_name: format_ty_name(&field.desc.ty),
                    observed: field.desc.flags.contains(FieldFlags::OBSERVED),
                    persisted: false,
                    editable: field.setter.is_some(),
                    value: host_value_to_inspected(field, val),
                })
            })
            .collect();
        let mut children = Vec::with_capacity(inst.children.len());
        for (child_idx, &(getter, field_name, child_inst)) in inst.children.iter().enumerate() {
            let saved = handles.len;
            if let Some(child_h) = call_read_1(world, getter, &[handle], handles, str_buf) {
                children.push(InspectedChild::Model {
                    child_idx: child_idx as u16,
                    field_name: String::from(field_name),
                    node: Box::new(
                        self.snapshot_instance(world, child_inst, child_h, handles, str_buf),
                    ),
                });
            }
            handles.truncate(saved);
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
            if let Some(h) = call_read_1(world, root.singleton_thunk, &[], &mut handles, str_buf) {
                self.visit_instance(world, root.root_instance, h, &mut handles, str_buf, visitor);
            }
        }
    }

    fn visit_instance(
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
            if let Some((fp, val)) = read_field_value(world, handle, field, handles, str_buf) {
                visitor(inst.slot, field.field_idx, fp, val);
            }
        }
        for &(getter, _, child_inst) in &inst.children {
            let saved = handles.len;
            if let Some(child_h) = call_read_1(world, getter, &[handle], handles, str_buf) {
                self.visit_instance(world, child_inst, child_h, handles, str_buf, visitor);
            }
            handles.truncate(saved);
        }
    }

    pub(crate) fn read_field<R>(
        &self,
        world: &World,
        inst_idx: usize,
        field_idx: u16,
        str_buf: &mut String,
        reader: impl FnOnce(u64, HostFieldValue<'_>) -> R,
    ) -> Option<R> {
        let inst = self.instances.get(inst_idx)?;
        let &field = inst.fields.iter().find(|f| f.field_idx == field_idx)?;
        let mut handles = HostHandles::new();
        let target = self.resolve_handle(world, inst_idx, &mut handles, str_buf)?;
        let (fp, val) = read_field_value(world, target, field, &mut handles, str_buf)?;
        Some(reader(fp, val))
    }

    pub(crate) fn edit_model_op(
        &self,
        world: &mut World,
        inst_idx: usize,
        imported: bool,
        target: &ModelEditTarget,
        op: &ModelEditOp,
    ) -> bool {
        let Some((first, [])) = target.path.split_first() else {
            return false;
        };
        let field_idx = match *first {
            FieldPathSeg::Field(i) | FieldPathSeg::SlotOffset(i) => i,
            _ => return false,
        };
        let edit = match op {
            ModelEditOp::SetScalar(s) => HostFieldEdit::Scalar(*s),
            ModelEditOp::SetString(s) => HostFieldEdit::Str(s.as_str()),
            ModelEditOp::SetEnumVariant { disc } => HostFieldEdit::Enum(*disc),
            _ => return false,
        };
        self.edit_field(world, inst_idx, imported, field_idx, edit)
            .is_ok()
    }

    pub(crate) fn edit_field(
        &self,
        world: &mut World,
        inst_idx: usize,
        imported: bool,
        field_idx: u16,
        edit: HostFieldEdit<'_>,
    ) -> Result<(), HostEditError> {
        if !imported {
            return Err(HostEditError::NotFound);
        }
        let inst = self
            .instances
            .get(inst_idx)
            .ok_or(HostEditError::NotFound)?;
        let &field = inst
            .fields
            .iter()
            .find(|f| f.field_idx == field_idx)
            .ok_or(HostEditError::InvalidPayload)?;
        let setter = field.setter.ok_or(HostEditError::ReadOnly)?;

        let mut handles = HostHandles::new();
        let mut str_buf = String::new();
        let target = self
            .resolve_handle(world, inst_idx, &mut handles, &mut str_buf)
            .ok_or(HostEditError::VmError)?;

        let mut out = [Val::UNIT; MAX_SETTER_RET_SLOTS];
        match setter {
            NativeHostSetter::Set {
                thunk,
                param_ty,
                ret_slots,
            } => {
                let arg = edit_to_val(edit, &param_ty, field.enum_variants, &mut str_buf)
                    .ok_or(HostEditError::InvalidPayload)?;
                call_write(
                    world,
                    thunk,
                    &[target, arg],
                    &mut out[..usize::from(ret_slots)],
                    &mut handles,
                    &mut str_buf,
                )
            }
            NativeHostSetter::Toggle { thunk, ret_slots } => {
                let desired = edit_to_bool(edit).ok_or(HostEditError::InvalidPayload)?;
                let current =
                    call_read_1(world, field.getter, &[target], &mut handles, &mut str_buf)
                        .and_then(|v| v.as_bool().ok())
                        .ok_or(HostEditError::VmError)?;
                if current == desired {
                    return Ok(());
                }
                call_write(
                    world,
                    thunk,
                    &[target],
                    &mut out[..usize::from(ret_slots)],
                    &mut handles,
                    &mut str_buf,
                )
            }
        }
    }

    fn resolve_handle(
        &self,
        world: &World,
        inst_idx: usize,
        handles: &mut HostHandles,
        str_buf: &mut String,
    ) -> Option<Val> {
        let root = &self.roots[usize::from(self.instances[inst_idx].root_idx)];
        let mut chain = [root.singleton_thunk; MAX_HOST_MODEL_DEPTH];
        let mut len = 0usize;
        let mut cur = inst_idx;
        while let Some((parent_idx, getter)) = self.instances[cur].parent {
            if len >= chain.len() {
                break;
            }
            chain[len] = getter;
            len += 1;
            cur = usize::from(parent_idx);
        }
        chain[..len].reverse();
        let mut h = call_read_1(world, root.singleton_thunk, &[], handles, str_buf)?;
        for &getter in &chain[..len] {
            h = call_read_1(world, getter, &[h], handles, str_buf)?;
        }
        Some(h)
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
    instances.push(NativeHostInstance {
        slot: host_model_slot_id(desc.namespace, u32::from(inst_id)),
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
        let getter = find_thunk(
            desc,
            thunks,
            |c| matches!(c, CallableRef::ModelGet { model: m, field: f } if m.name == model.name && f.name == field.name),
        );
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
            if let Some(child_getter) = getter {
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
        if enum_variants.is_none()
            && ty_to_reflect_scalar(&field.ty).is_none()
            && !matches!(field.ty, TyRef::Str | TyRef::String)
        {
            continue;
        }
        if let Some(getter) = getter {
            fields.push(NativeHostField {
                field_idx: logical_idx as u16,
                desc: field,
                getter,
                setter: find_field_setter(desc, thunks, model.name, field.name, &field.ty),
                enum_variants,
            });
        }
    }

    instances[usize::from(inst_id)].fields = fields;
    instances[usize::from(inst_id)].children = children;
    inst_id
}

fn find_thunk(
    desc: &'static ApiDescription,
    thunks: &[NativeThunk],
    mut pred: impl FnMut(CallableRef) -> bool,
) -> Option<NativeThunk> {
    desc.callables().find_map(|(id, call)| {
        pred(call)
            .then(|| thunks.get(usize::from(id)).copied())
            .flatten()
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

fn ty_to_reflect_scalar(ty: &TyRef) -> Option<ReflectType> {
    Some(match ty {
        TyRef::Bool => ReflectType::Bool,
        TyRef::I8 => ReflectType::I8,
        TyRef::I16 => ReflectType::I16,
        TyRef::I32 => ReflectType::I32,
        TyRef::Isize => ReflectType::Isize,
        TyRef::U8 => ReflectType::U8,
        TyRef::U16 => ReflectType::U16,
        TyRef::U32 => ReflectType::U32,
        TyRef::Usize => ReflectType::Usize,
        TyRef::F32 => ReflectType::F32,
        TyRef::Named(p) if p.namespace == "mirui" && p.name == "Fixed" => ReflectType::Fixed,
        TyRef::Named(p) if p.namespace == "mirui" && p.name == "Color" => ReflectType::Color,
        _ => return None,
    })
}

fn ret_slot_count(desc: &'static ApiDescription, ty: &TyRef) -> Option<u8> {
    if *ty == TyRef::Unit {
        return Some(0);
    }
    let one = ty_to_reflect_scalar(ty).is_some()
        || matches!(ty, TyRef::Char | TyRef::Str | TyRef::String)
        || unit_enum_variants(desc, ty).is_some();
    one.then_some(1)
}

fn call_read_1(
    world: &World,
    thunk: NativeThunk,
    args: &[Val],
    handles: &mut HostHandles,
    str_buf: &mut String,
) -> Option<Val> {
    let mut out = [Val::UNIT; 1];
    let mut strings = BorrowedHostStrings(str_buf);
    let mut cx = NativeCx::with_access(WorldAccess::Read(world), Caps::READ_WORLD)
        .with_handles(handles)
        .with_strings(&mut strings);
    thunk(&mut cx, args, &mut out).ok()?;
    Some(out[0])
}

fn call_write(
    world: &mut World,
    thunk: NativeThunk,
    args: &[Val],
    out: &mut [Val],
    handles: &mut HostHandles,
    str_buf: &mut String,
) -> Result<(), HostEditError> {
    let mut strings = BorrowedHostStrings(str_buf);
    let mut cx = NativeCx::with_access(
        WorldAccess::Write(world),
        Caps::READ_WORLD.union(Caps::WRITE_WORLD),
    )
    .with_handles(handles)
    .with_strings(&mut strings);
    thunk(&mut cx, args, out).map_err(|_| HostEditError::VmError)
}

fn read_field_value<'a>(
    world: &World,
    handle: Val,
    field: NativeHostField,
    handles: &mut HostHandles,
    str_buf: &'a mut String,
) -> Option<(u64, HostFieldValue<'a>)> {
    str_buf.clear();
    let val = call_read_1(world, field.getter, &[handle], handles, str_buf)?;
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
        let text = str_buf.as_str();
        return Some((string_field_fingerprint(text), HostFieldValue::Str(text)));
    }
    Some((val.to_bits(), HostFieldValue::from_scalar_val(val)?))
}

fn edit_to_bool(edit: HostFieldEdit<'_>) -> Option<bool> {
    match edit {
        HostFieldEdit::Scalar(ScalarInput::Bool(b)) => Some(b),
        HostFieldEdit::Scalar(ScalarInput::Signed(0) | ScalarInput::Unsigned(0)) => Some(false),
        HostFieldEdit::Scalar(ScalarInput::Signed(1) | ScalarInput::Unsigned(1)) => Some(true),
        HostFieldEdit::Str(raw) => match raw.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn edit_to_val(
    edit: HostFieldEdit<'_>,
    param_ty: &TyRef,
    enum_variants: Option<&'static [VariantDesc]>,
    str_buf: &mut String,
) -> Option<Val> {
    let ty = match param_ty {
        TyRef::Into(inner) => inner,
        other => other,
    };
    if let Some(variants) = enum_variants {
        let tag = match edit {
            HostFieldEdit::Enum(d) => d,
            HostFieldEdit::Scalar(ScalarInput::Signed(n)) => u32::try_from(n).ok()?,
            HostFieldEdit::Scalar(ScalarInput::Unsigned(n)) => u32::try_from(n).ok()?,
            HostFieldEdit::Str(raw) => {
                let s = raw.trim();
                variants
                    .iter()
                    .position(|v| v.name == s)
                    .map(|i| i as u32)
                    .or_else(|| s.strip_prefix('#').unwrap_or(s).parse::<u32>().ok())?
            }
            _ => return None,
        };
        return ((tag as usize) < variants.len()).then_some(Val::u32(tag));
    }
    if matches!(ty, TyRef::Str | TyRef::String) {
        let HostFieldEdit::Str(text) = edit else {
            return None;
        };
        return BorrowedHostStrings(str_buf).alloc(text).ok();
    }
    let reflect_ty = ty_to_reflect_scalar(ty)?;
    let scalar = match edit {
        HostFieldEdit::Scalar(input) => coerce_scalar_for_target(&reflect_ty, input)?,
        HostFieldEdit::Str(raw) => parse_str_scalar(&reflect_ty, raw.trim())?,
        HostFieldEdit::Enum(_) => return None,
    };
    encode_single_slot_scalar(&reflect_ty, scalar).ok()
}

fn coerce_scalar_for_target(ty: &ReflectType, input: ScalarInput) -> Option<ScalarInput> {
    match (ty, input) {
        (
            ReflectType::U8 | ReflectType::U16 | ReflectType::U32 | ReflectType::Usize,
            ScalarInput::Signed(n),
        ) => u64::try_from(n).ok().map(ScalarInput::Unsigned),
        (
            ReflectType::I8 | ReflectType::I16 | ReflectType::I32 | ReflectType::Isize,
            ScalarInput::Unsigned(n),
        ) => i64::try_from(n).ok().map(ScalarInput::Signed),
        (ReflectType::F32, ScalarInput::Signed(n)) => Some(ScalarInput::Float(n as f64)),
        (ReflectType::F32, ScalarInput::Unsigned(n)) => Some(ScalarInput::Float(n as f64)),
        (ReflectType::F32, ScalarInput::FixedBits(b)) => {
            Some(ScalarInput::Float(f64::from(b) / 256.0))
        }
        (ReflectType::Fixed, ScalarInput::Signed(n)) => Some(ScalarInput::FixedFloat(n as f64)),
        (ReflectType::Fixed, ScalarInput::Unsigned(n)) => Some(ScalarInput::FixedFloat(n as f64)),
        (ReflectType::Bool, ScalarInput::Signed(0) | ScalarInput::Unsigned(0)) => {
            Some(ScalarInput::Bool(false))
        }
        (ReflectType::Bool, ScalarInput::Signed(1) | ScalarInput::Unsigned(1)) => {
            Some(ScalarInput::Bool(true))
        }
        _ => Some(input),
    }
}

fn parse_str_scalar(ty: &ReflectType, s: &str) -> Option<ScalarInput> {
    match ty {
        ReflectType::Bool => match s {
            "true" | "1" => Some(ScalarInput::Bool(true)),
            "false" | "0" => Some(ScalarInput::Bool(false)),
            _ => None,
        },
        ReflectType::I8 | ReflectType::I16 | ReflectType::I32 | ReflectType::Isize => {
            s.parse::<i64>().ok().map(ScalarInput::Signed)
        }
        ReflectType::U8 | ReflectType::U16 | ReflectType::U32 | ReflectType::Usize => {
            s.parse::<u64>().ok().map(ScalarInput::Unsigned)
        }
        ReflectType::F32 => s.parse::<f64>().ok().map(ScalarInput::Float),
        ReflectType::Fixed => s.parse::<f64>().ok().map(ScalarInput::FixedFloat),
        ReflectType::Color => {
            let (r, g, b, a) = parse_hex_color(s)?;
            Some(ScalarInput::Color { r, g, b, a })
        }
        _ => None,
    }
}

fn host_value_to_inspected(field: NativeHostField, val: HostFieldValue<'_>) -> InspectedValue {
    match val {
        HostFieldValue::Bool(b) => InspectedValue::Bool(b),
        HostFieldValue::I32(n) => InspectedValue::Signed {
            width: match field.desc.ty {
                TyRef::I8 => IntWidth::I8,
                TyRef::I16 => IntWidth::I16,
                TyRef::Isize => IntWidth::Isize,
                _ => IntWidth::I32,
            },
            value: i64::from(n),
        },
        HostFieldValue::U32(n) => InspectedValue::Unsigned {
            width: match field.desc.ty {
                TyRef::U8 => IntWidth::U8,
                TyRef::U16 => IntWidth::U16,
                TyRef::Usize => IntWidth::Usize,
                _ => IntWidth::U32,
            },
            value: u64::from(n),
        },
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
            InspectedValue::Enum {
                type_name: format_ty_name(&field.desc.ty),
                disc: tag,
                variant_name: variants
                    .get(tag as usize)
                    .map_or_else(|| format!("#{tag}"), |v| String::from(v.name)),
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
