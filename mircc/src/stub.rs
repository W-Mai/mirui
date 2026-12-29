//! Stateful reactive `.mrapi` offline stubbing shared by `mircc preview` and
//! the Web Playground (`play-vm`).
//!
//! Each exported `HOST_SINGLETON` model (and its nested `OWNED_CHILD` models)
//! is backed by an owned [`StubValue`] stored in a reactive [`Signal`], never
//! raw VM [`Val`] slots. Reading a field subscribes the active reactive effect
//! and marshals strings fresh via `NativeCx::strings()`. Calling `set_<field>`
//! or `toggle_<field>`, or editing a field from Studio's State drawer via
//! [`HostModelReflector`], notifies subscribers and repaints the preview UI
//! live with zero per-extension frontend code.

use std::path::Path;
use std::rc::Rc;

use mirui::core::reactive::Signal;
use mirui::ecs::World;
use mirui::types::{Color, Fixed};
use mirui_schema::api::{
    ApiDescription, CallableRef, FieldDesc, FieldFlags, ModelDesc, Shape, TyRef, TypeKind, TypePath,
};
use mirvm::Val;
use mirvm::inspect::{
    ActiveNativeImports, FieldPathSeg, FloatWidth, HOST_MODEL_INSTANCE_MASK, HOST_MODEL_SLOT_BIT,
    HostModelReflector, InspectedChild, InspectedEnumVariant, InspectedField, InspectedNamedValue,
    InspectedValue, IntWidth, MAX_HOST_MODEL_DEPTH, ModelEditOp, ModelEditTarget,
    ModelNodeSnapshot, ScalarInput, host_model_slot_id,
};
use mirvm::native::{DynamicNativeHandler, NativeCx, Trap};
use mirvm::reflect::ReflectVariantStyle;

const MAX_STUB_DEPTH: usize = MAX_HOST_MODEL_DEPTH;

/// Owned value stored inside a stubbed model field or resource `Signal`.
#[derive(Clone, Debug, PartialEq)]
pub enum StubValue {
    Unit,
    Bool(bool),
    Char(char),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
    Fixed(Fixed),
    Color(Color),
    Str(String),
    Option(Option<Box<StubValue>>),
    Enum { tag: u32, payload: Vec<StubValue> },
    Struct(Vec<StubValue>),
    Tuple(Vec<StubValue>),
    ChildModel(usize),
    ZeroSlots(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StubHandle(usize);

struct StubField {
    desc: &'static FieldDesc,
    signal: Signal<StubValue>,
    child_instance: Option<usize>,
}

struct StubModelInstance {
    model_idx: u16,
    model: &'static ModelDesc,
    fields: Vec<StubField>,
}

/// Shared reactive store for all stubbed host singleton models of one `.mrapi`.
///
/// Implements [`HostModelReflector`] with strict opt-in visibility: a root
/// singleton model appears in `snapshot_host_models` only when the active
/// compiled module's verified native imports reference it.
pub struct StubModelStore {
    desc: &'static ApiDescription,
    instances: Vec<StubModelInstance>,
    root_indices: Vec<usize>,
}

impl StubModelStore {
    pub fn new(desc: &'static ApiDescription) -> Self {
        let mut instances = Vec::new();
        let mut root_indices = Vec::new();
        for (idx, model) in desc.models.iter().enumerate() {
            if model.is_host_singleton() && instances.len() <= HOST_MODEL_INSTANCE_MASK as usize {
                let root_id = instantiate_model(desc, idx as u16, model, &mut instances, 0);
                root_indices.push(root_id);
            }
        }
        Self {
            desc,
            instances,
            root_indices,
        }
    }

    pub fn description(&self) -> &'static ApiDescription {
        self.desc
    }

    pub fn slot_count(&self) -> u32 {
        self.instances.len() as u32
    }

    fn root_instance_for(&self, model_name: &str) -> Option<usize> {
        self.root_indices
            .iter()
            .copied()
            .find(|&id| self.instances[id].model.name == model_name)
    }

    fn snapshot_instance(&self, instance_id: usize, depth: usize) -> ModelNodeSnapshot {
        let inst = &self.instances[instance_id];
        let mut fields = Vec::new();
        let mut children = Vec::new();
        let mut child_idx = 0u16;
        for (logical_idx, field) in inst.fields.iter().enumerate() {
            if let Some(child_id) = field.child_instance {
                if depth < MAX_STUB_DEPTH {
                    let node = self.snapshot_instance(child_id, depth + 1);
                    children.push(InspectedChild::Model {
                        child_idx,
                        field_name: field.desc.name.to_owned(),
                        node: Box::new(node),
                    });
                    child_idx = child_idx.saturating_add(1);
                }
                continue;
            }
            let current = field.signal.get_untracked();
            let (value, editable) = to_inspected_value(self.desc, &field.desc.ty, &current, 0);
            fields.push(InspectedField {
                index: logical_idx as u16,
                slot_offset: logical_idx as u16,
                slot_count: ty_slots(self.desc, &field.desc.ty, 0) as u16,
                name: field.desc.name.to_owned(),
                type_name: format_ty_name(&field.desc.ty),
                observed: field.desc.flags.contains(FieldFlags::OBSERVED),
                persisted: false,
                editable,
                value,
            });
        }
        ModelNodeSnapshot {
            slot: host_model_slot_id(self.desc.namespace, instance_id as u32),
            generation: 1,
            model_idx: inst.model_idx,
            name: inst.model.name.to_owned(),
            exported: true,
            fields,
            children,
        }
    }
}

impl HostModelReflector for StubModelStore {
    fn snapshot_host_models(
        &self,
        _world: &World,
        active: &ActiveNativeImports,
    ) -> Vec<ModelNodeSnapshot> {
        let mut out = Vec::new();
        for &root_id in &self.root_indices {
            let model = self.instances[root_id].model;
            if !active.imports_model(self.desc, model.name) {
                continue;
            }
            out.push(self.snapshot_instance(root_id, 0));
        }
        out
    }

    fn edit_host_model(
        &self,
        _world: &mut World,
        target: &ModelEditTarget,
        op: &ModelEditOp,
    ) -> bool {
        if target.slot.0 & HOST_MODEL_SLOT_BIT == 0 {
            return false;
        }
        let local_idx = target.slot.0 & HOST_MODEL_INSTANCE_MASK;
        if target.slot != host_model_slot_id(self.desc.namespace, local_idx) {
            return false;
        }
        let Some(inst) = self.instances.get(local_idx as usize) else {
            return false;
        };
        let Some((first, rest)) = target.path.split_first() else {
            return false;
        };
        let field_idx = match *first {
            FieldPathSeg::Field(i) | FieldPathSeg::SlotOffset(i) => usize::from(i),
            _ => return false,
        };
        let Some(field) = inst.fields.get(field_idx) else {
            return false;
        };
        if field.child_instance.is_some() {
            return false;
        }
        let mut value = field.signal.get_untracked();
        if apply_edit(self.desc, &field.desc.ty, &mut value, rest, op) {
            field.signal.set(value);
            true
        } else {
            false
        }
    }
}

/// Stateful [`DynamicNativeHandler`] backed by [`StubModelStore`].
pub struct StubApiHandler {
    desc: &'static ApiDescription,
    callables: Vec<CallableRef>,
    store: Rc<StubModelStore>,
    resources: Vec<Signal<StubValue>>,
}

impl StubApiHandler {
    pub fn new(desc: &'static ApiDescription, store: Rc<StubModelStore>) -> Self {
        let callables: Vec<CallableRef> = desc.callables().map(|(_, c)| c).collect();
        let resources = desc
            .resources
            .iter()
            .map(|r| Signal::new(default_value_for(desc, &r.ty, 0)))
            .collect();
        Self {
            desc,
            callables,
            store,
            resources,
        }
    }

    fn resource_index(&self, target: &'static mirui_schema::api::ResourceDesc) -> Option<usize> {
        self.desc
            .resources
            .iter()
            .position(|r| core::ptr::eq(r, target))
    }
}

impl DynamicNativeHandler for StubApiHandler {
    fn call(
        &mut self,
        local_id: u16,
        cx: &mut NativeCx<'_>,
        args: &[Val],
        out: &mut [Val],
    ) -> Result<(), Trap> {
        let Some(&callable) = self.callables.get(usize::from(local_id)) else {
            return Err(Trap::Unlinked);
        };
        match callable {
            CallableRef::ModelSingleton(model) => {
                let Some(inst_id) = self.store.root_instance_for(model.name) else {
                    return Err(Trap::MissingResource);
                };
                if let Some(first) = out.first_mut() {
                    *first = cx.handles()?.put(Rc::new(StubHandle(inst_id)))?;
                }
                Ok(())
            }
            CallableRef::ModelGet { field, .. } => {
                let inst_id = read_stub_handle(cx, args)?;
                let inst = self
                    .store
                    .instances
                    .get(inst_id)
                    .ok_or(Trap::InvalidHandle)?;
                let f = inst
                    .fields
                    .iter()
                    .find(|f| f.desc.name == field.name)
                    .ok_or(Trap::InvalidHandle)?;
                if let Some(child_id) = f.child_instance {
                    if let Some(first) = out.first_mut() {
                        *first = cx.handles()?.put(Rc::new(StubHandle(child_id)))?;
                    }
                    return Ok(());
                }
                let val = f.signal.get();
                write_stub_value(self.desc, &field.ty, &val, cx, out)
            }
            CallableRef::ModelMethod { item, .. } => {
                let inst_id = read_stub_handle(cx, args)?;
                let inst = self
                    .store
                    .instances
                    .get(inst_id)
                    .ok_or(Trap::InvalidHandle)?;
                if let Some(field_name) = item.name.strip_prefix("set_")
                    && item.params.len() == 1
                    && let Some(f) = inst.fields.iter().find(|f| {
                        f.child_instance.is_none()
                            && f.desc.name == field_name
                            && ty_compatible_for_setter(&item.params[0].ty, &f.desc.ty)
                    })
                {
                    let new_val = read_stub_value(self.desc, &f.desc.ty, cx, &args[1..])?;
                    f.signal.set(new_val);
                    return write_default(self.desc, &item.ret, cx, out);
                }
                if let Some(field_name) = item.name.strip_prefix("toggle_")
                    && item.params.is_empty()
                    && let Some(f) = inst.fields.iter().find(|f| {
                        f.child_instance.is_none()
                            && f.desc.name == field_name
                            && f.desc.ty == TyRef::Bool
                    })
                {
                    let next = !matches!(f.signal.get_untracked(), StubValue::Bool(true));
                    f.signal.set(StubValue::Bool(next));
                    return write_default(self.desc, &item.ret, cx, out);
                }
                if item.params.is_empty()
                    && let Some(f) = inst.fields.iter().find(|f| f.desc.name == item.name)
                {
                    if let Some(child_id) = f.child_instance {
                        if let Some(first) = out.first_mut() {
                            *first = cx.handles()?.put(Rc::new(StubHandle(child_id)))?;
                        }
                        return Ok(());
                    }
                    let val = f.signal.get();
                    return write_stub_value(self.desc, &f.desc.ty, &val, cx, out);
                }
                write_default(self.desc, &item.ret, cx, out)
            }
            CallableRef::ResourceGet(res) => {
                if let Some(idx) = self.resource_index(res) {
                    let val = self.resources[idx].get();
                    write_stub_value(self.desc, &res.ty, &val, cx, out)
                } else {
                    write_default(self.desc, &res.ty, cx, out)
                }
            }
            CallableRef::ResourceSet(res) => {
                if let Some(idx) = self.resource_index(res) {
                    let new_val = read_stub_value(self.desc, &res.ty, cx, args)?;
                    self.resources[idx].set(new_val);
                }
                Ok(())
            }
            CallableRef::ResourceTryGet(res) => {
                if let Some(idx) = self.resource_index(res) {
                    let val = self.resources[idx].get();
                    if let Some((first, rest)) = out.split_first_mut() {
                        *first = Val::u32(1);
                        write_stub_value(self.desc, &res.ty, &val, cx, rest)?;
                    }
                    Ok(())
                } else {
                    write_none(out);
                    Ok(())
                }
            }
            CallableRef::Const { item, .. } | CallableRef::ModuleConst { item, .. } => {
                write_default(self.desc, &item.ty, cx, out)
            }
            CallableRef::Method { item, .. }
            | CallableRef::Fn { item, .. }
            | CallableRef::Command(item)
            | CallableRef::ComponentBuilder { item, .. }
            | CallableRef::ModelNew { item, .. }
            | CallableRef::ModelPrepared { item, .. } => {
                write_default(self.desc, &item.ret, cx, out)
            }
            CallableRef::EventPayload(ev) => write_default(self.desc, &ev.payload, cx, out),
            CallableRef::WidgetSpawn(_) | CallableRef::ComposeMount(_) => {
                if let Some(first) = out.first_mut() {
                    *first = Val::entity(0, 0);
                }
                Ok(())
            }
            CallableRef::EventEmit(_)
            | CallableRef::EventBind(_)
            | CallableRef::PropApply { .. }
            | CallableRef::CommonPropApply(_)
            | CallableRef::WidgetInsert(_)
            | CallableRef::ComponentInsert(_)
            | CallableRef::ComponentRemove(_)
            | CallableRef::ComponentWrite(_)
            | CallableRef::ComponentAttach(_)
            | CallableRef::ComponentQuery(_)
            | CallableRef::ComponentField { write: true, .. } => {
                for slot in out {
                    *slot = Val::UNIT;
                }
                Ok(())
            }
            CallableRef::ComponentField {
                field,
                write: false,
                ..
            } => write_default(self.desc, &field.ty, cx, out),
            CallableRef::ComponentNew(_)
            | CallableRef::ComponentGet(_)
            | CallableRef::ModelAdopt(_)
            | CallableRef::ComposePropSet { .. } => {
                for slot in out {
                    *slot = Val::i32(0);
                }
                Ok(())
            }
        }
    }
}

/// Decoded extension description ready for stateful dynamic registration.
pub struct StubbedExtension {
    pub namespace: String,
    pub description: &'static ApiDescription,
    pub store: Rc<StubModelStore>,
    pub handler: Box<dyn DynamicNativeHandler>,
}

/// Load a `.mrapi` file safely with [`DecodeLimits::EXTENSION`] and build a
/// stateful reactive stub handler and opt-in host model reflector.
pub fn load_stubbed_extension(path: &Path) -> Result<StubbedExtension, String> {
    let bytes = std::fs::read(path)
        .map_err(|err| format!("failed to read extension `{}`: {err}", path.display()))?;
    let desc = mirui_schema::api::wire::decode_checked(
        &bytes,
        mirui_schema::api::wire::DecodeLimits::EXTENSION,
    )
    .map_err(|err| format!("invalid extension `{}`: {err:?}", path.display()))?;
    Ok(stub_extension_from_description(desc))
}

/// Build a stateful stub handler and opt-in host model reflector from a decoded
/// [`ApiDescription`], deriving canonical order-independent host slot IDs from
/// `desc.namespace`.
pub fn stub_extension_from_description(desc: &'static ApiDescription) -> StubbedExtension {
    let store = Rc::new(StubModelStore::new(desc));
    let handler: Box<dyn DynamicNativeHandler> =
        Box::new(StubApiHandler::new(desc, Rc::clone(&store)));
    StubbedExtension {
        namespace: desc.namespace.to_owned(),
        description: desc,
        store,
        handler,
    }
}

// ---------------------------------------------------------------------------
// instantiation & marshaling helpers
// ---------------------------------------------------------------------------

fn instantiate_model(
    desc: &'static ApiDescription,
    model_idx: u16,
    model: &'static ModelDesc,
    instances: &mut Vec<StubModelInstance>,
    depth: usize,
) -> usize {
    let instance_id = instances.len();
    instances.push(StubModelInstance {
        model_idx,
        model,
        fields: Vec::new(),
    });
    let mut fields = Vec::with_capacity(model.fields.len());
    for field in model.fields {
        if field.flags.contains(FieldFlags::OWNED_CHILD)
            && depth < MAX_STUB_DEPTH
            && instances.len() <= HOST_MODEL_INSTANCE_MASK as usize
            && let TyRef::Named(path) = field.ty
            && (path.namespace.is_empty() || path.namespace == desc.namespace)
            && let Some((cidx, child_model)) = desc
                .models
                .iter()
                .enumerate()
                .find(|(_, m)| m.name == path.name)
        {
            let child_id = instantiate_model(desc, cidx as u16, child_model, instances, depth + 1);
            fields.push(StubField {
                desc: field,
                signal: Signal::new(StubValue::ChildModel(child_id)),
                child_instance: Some(child_id),
            });
            continue;
        }
        let initial = default_value_for(desc, &field.ty, depth + 1);
        fields.push(StubField {
            desc: field,
            signal: Signal::new(initial),
            child_instance: None,
        });
    }
    instances[instance_id].fields = fields;
    instance_id
}

fn read_stub_handle(cx: &mut NativeCx<'_>, args: &[Val]) -> Result<usize, Trap> {
    let slot = *args.first().ok_or(Trap::SlotCount {
        expected: 1,
        got: 0,
    })?;
    cx.handles()?
        .get(slot)?
        .downcast_ref::<StubHandle>()
        .map(|h| h.0)
        .ok_or(Trap::InvalidHandle)
}

fn write_none(out: &mut [Val]) {
    if let Some((first, rest)) = out.split_first_mut() {
        *first = Val::NONE;
        for slot in rest {
            *slot = Val::UNIT;
        }
    }
}

fn ty_compatible_for_setter(param: &TyRef, field: &TyRef) -> bool {
    let p = match param {
        TyRef::Into(inner) => inner,
        other => other,
    };
    if p == field {
        return true;
    }
    matches!(
        (p, field),
        (TyRef::Str, TyRef::String) | (TyRef::String, TyRef::Str)
    )
}

fn ty_slots(desc: &ApiDescription, ty: &TyRef, depth: usize) -> usize {
    if depth > MAX_STUB_DEPTH {
        return 1;
    }
    match ty {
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
        | TyRef::String
        | TyRef::Vec(_)
        | TyRef::Ref(_)
        | TyRef::RefMut(_) => 1,
        TyRef::I64 | TyRef::U64 | TyRef::F64 | TyRef::Slice(_) | TyRef::IntoIter(_) => 2,
        TyRef::Cow(_) => 3,
        TyRef::Option(inner) => 1 + ty_slots(desc, inner, depth + 1),
        TyRef::Result(a, b) => 1 + ty_slots(desc, a, depth + 1).max(ty_slots(desc, b, depth + 1)),
        TyRef::Tuple(items) => items.iter().map(|t| ty_slots(desc, t, depth + 1)).sum(),
        TyRef::Array(inner, n) => ty_slots(desc, inner, depth + 1).saturating_mul(*n as usize),
        TyRef::Into(inner) => ty_slots(desc, inner, depth + 1),
        TyRef::Named(path) => {
            if path.namespace == "mirui"
                && matches!(path.name, "Fixed" | "Color" | "Entity" | "ColorToken")
            {
                return 1;
            }
            if let Some(t) = desc.find_type(path.name) {
                return match t.kind {
                    TypeKind::Opaque { slots } | TypeKind::Packed { slots, .. } => {
                        usize::from(slots)
                    }
                    TypeKind::Struct { fields, .. } => fields
                        .iter()
                        .map(|f| ty_slots(desc, &f.ty, depth + 1))
                        .sum(),
                    TypeKind::Enum { variants } => {
                        let max_payload = variants
                            .iter()
                            .map(|v| {
                                v.fields
                                    .iter()
                                    .map(|f| ty_slots(desc, &f.ty, depth + 1))
                                    .sum::<usize>()
                            })
                            .max()
                            .unwrap_or(0);
                        1 + max_payload
                    }
                };
            }
            1
        }
        _ => 1,
    }
}

fn default_value_for(desc: &ApiDescription, ty: &TyRef, depth: usize) -> StubValue {
    if depth > MAX_STUB_DEPTH {
        return StubValue::ZeroSlots(1);
    }
    match ty {
        TyRef::Unit => StubValue::Unit,
        TyRef::Bool => StubValue::Bool(false),
        TyRef::Char => StubValue::Char('\0'),
        TyRef::I8 => StubValue::I8(0),
        TyRef::I16 => StubValue::I16(0),
        TyRef::I32 | TyRef::Isize => StubValue::I32(0),
        TyRef::I64 => StubValue::I64(0),
        TyRef::U8 => StubValue::U8(0),
        TyRef::U16 => StubValue::U16(0),
        TyRef::U32 | TyRef::Usize => StubValue::U32(0),
        TyRef::U64 => StubValue::U64(0),
        TyRef::F32 => StubValue::F32(0.0),
        TyRef::F64 => StubValue::F64(0.0),
        TyRef::Str | TyRef::String => StubValue::Str(String::new()),
        TyRef::Option(_) => StubValue::Option(None),
        TyRef::Tuple(items) => StubValue::Tuple(
            items
                .iter()
                .map(|t| default_value_for(desc, t, depth + 1))
                .collect(),
        ),
        TyRef::Into(inner) => default_value_for(desc, inner, depth + 1),
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Fixed",
            ..
        }) => StubValue::Fixed(Fixed::ZERO),
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Color",
            ..
        }) => StubValue::Color(Color::rgba(0, 0, 0, 255)),
        TyRef::Named(path) => {
            if let Some(t) = desc.find_type(path.name) {
                match t.kind {
                    TypeKind::Struct { fields, .. } => StubValue::Struct(
                        fields
                            .iter()
                            .map(|f| default_value_for(desc, &f.ty, depth + 1))
                            .collect(),
                    ),
                    TypeKind::Enum { variants } => {
                        let payload = variants
                            .first()
                            .map(|v| {
                                v.fields
                                    .iter()
                                    .map(|f| default_value_for(desc, &f.ty, depth + 1))
                                    .collect()
                            })
                            .unwrap_or_default();
                        StubValue::Enum { tag: 0, payload }
                    }
                    TypeKind::Opaque { slots } | TypeKind::Packed { slots, .. } => {
                        StubValue::ZeroSlots(usize::from(slots))
                    }
                }
            } else {
                StubValue::ZeroSlots(ty_slots(desc, ty, depth))
            }
        }
        _ => StubValue::ZeroSlots(ty_slots(desc, ty, depth)),
    }
}

fn write_default(
    desc: &ApiDescription,
    ty: &TyRef,
    cx: &mut NativeCx<'_>,
    out: &mut [Val],
) -> Result<(), Trap> {
    let val = default_value_for(desc, ty, 0);
    write_stub_value(desc, ty, &val, cx, out)
}

fn write_stub_value(
    desc: &ApiDescription,
    ty: &TyRef,
    val: &StubValue,
    cx: &mut NativeCx<'_>,
    out: &mut [Val],
) -> Result<(), Trap> {
    for slot in out.iter_mut() {
        *slot = Val::UNIT;
    }
    match (ty, val) {
        (TyRef::Unit, _) | (_, StubValue::Unit) => Ok(()),
        (_, StubValue::Bool(b)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::bool(*b);
            }
            Ok(())
        }
        (_, StubValue::Char(c)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::u32(*c as u32);
            }
            Ok(())
        }
        (_, StubValue::I8(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::i32(i32::from(*v));
            }
            Ok(())
        }
        (_, StubValue::I16(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::i32(i32::from(*v));
            }
            Ok(())
        }
        (_, StubValue::I32(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::i32(*v);
            }
            Ok(())
        }
        (_, StubValue::U8(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::u32(u32::from(*v));
            }
            Ok(())
        }
        (_, StubValue::U16(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::u32(u32::from(*v));
            }
            Ok(())
        }
        (_, StubValue::U32(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::u32(*v);
            }
            Ok(())
        }
        (_, StubValue::I64(v)) => {
            let bits = *v as u64;
            if out.len() >= 2 {
                out[0] = Val::word(bits as u32);
                out[1] = Val::word((bits >> 32) as u32);
            }
            Ok(())
        }
        (_, StubValue::U64(v)) => {
            if out.len() >= 2 {
                out[0] = Val::word(*v as u32);
                out[1] = Val::word((*v >> 32) as u32);
            }
            Ok(())
        }
        (_, StubValue::F32(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::f32(*v);
            }
            Ok(())
        }
        (_, StubValue::F64(v)) => {
            let bits = v.to_bits();
            if out.len() >= 2 {
                out[0] = Val::word(bits as u32);
                out[1] = Val::word((bits >> 32) as u32);
            }
            Ok(())
        }
        (_, StubValue::Fixed(v)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::fixed(*v);
            }
            Ok(())
        }
        (_, StubValue::Color(c)) => {
            if let Some(first) = out.first_mut() {
                *first = Val::color(*c);
            }
            Ok(())
        }
        (_, StubValue::Str(s)) => {
            if let Some(first) = out.first_mut() {
                *first = cx.strings()?.alloc(s)?;
            }
            Ok(())
        }
        (TyRef::Option(inner), StubValue::Option(opt)) => match opt {
            None => {
                write_none(out);
                Ok(())
            }
            Some(inner_val) => {
                if let Some((first, rest)) = out.split_first_mut() {
                    *first = Val::u32(1);
                    write_stub_value(desc, inner, inner_val, cx, rest)?;
                }
                Ok(())
            }
        },
        (TyRef::Tuple(tys), StubValue::Tuple(vals)) => {
            let mut at = 0;
            for (item_ty, item_val) in tys.iter().zip(vals.iter()) {
                let n = ty_slots(desc, item_ty, 0);
                if at + n <= out.len() {
                    write_stub_value(desc, item_ty, item_val, cx, &mut out[at..at + n])?;
                }
                at += n;
            }
            Ok(())
        }
        (TyRef::Named(path), StubValue::Struct(vals)) => {
            if let Some(t) = desc.find_type(path.name)
                && let TypeKind::Struct { fields, .. } = t.kind
            {
                let mut at = 0;
                for (f, v) in fields.iter().zip(vals.iter()) {
                    let n = ty_slots(desc, &f.ty, 0);
                    if at + n <= out.len() {
                        write_stub_value(desc, &f.ty, v, cx, &mut out[at..at + n])?;
                    }
                    at += n;
                }
            }
            Ok(())
        }
        (TyRef::Named(path), StubValue::Enum { tag, payload }) => {
            if let Some(first) = out.first_mut() {
                *first = Val::u32(*tag);
            }
            if let Some(t) = desc.find_type(path.name)
                && let TypeKind::Enum { variants } = t.kind
                && let Some(variant) = variants.get(*tag as usize)
            {
                let mut at = 1;
                for (f, v) in variant.fields.iter().zip(payload.iter()) {
                    let n = ty_slots(desc, &f.ty, 0);
                    if at + n <= out.len() {
                        write_stub_value(desc, &f.ty, v, cx, &mut out[at..at + n])?;
                    }
                    at += n;
                }
            }
            Ok(())
        }
        (_, StubValue::ChildModel(inst_id)) => {
            if let Some(first) = out.first_mut() {
                *first = cx.handles()?.put(Rc::new(StubHandle(*inst_id)))?;
            }
            Ok(())
        }
        _ => {
            for slot in out.iter_mut() {
                *slot = Val::i32(0);
            }
            Ok(())
        }
    }
}

fn read_stub_value(
    desc: &ApiDescription,
    ty: &TyRef,
    cx: &mut NativeCx<'_>,
    args: &[Val],
) -> Result<StubValue, Trap> {
    let first = |args: &[Val]| -> Result<Val, Trap> {
        args.first().copied().ok_or(Trap::SlotCount {
            expected: 1,
            got: 0,
        })
    };
    let word = |slot: Val| -> u32 { slot.data };
    match ty {
        TyRef::Unit => Ok(StubValue::Unit),
        TyRef::Bool => Ok(StubValue::Bool(
            first(args)?.as_bool().unwrap_or(first(args)?.data != 0),
        )),
        TyRef::Char => Ok(StubValue::Char(
            char::from_u32(word(first(args)?)).unwrap_or('\0'),
        )),
        TyRef::I8 => Ok(StubValue::I8(word(first(args)?) as i32 as i8)),
        TyRef::I16 => Ok(StubValue::I16(word(first(args)?) as i32 as i16)),
        TyRef::I32 | TyRef::Isize => Ok(StubValue::I32(word(first(args)?) as i32)),
        TyRef::U8 => Ok(StubValue::U8(word(first(args)?) as u8)),
        TyRef::U16 => Ok(StubValue::U16(word(first(args)?) as u16)),
        TyRef::U32 | TyRef::Usize => Ok(StubValue::U32(word(first(args)?))),
        TyRef::I64 => {
            if args.len() < 2 {
                return Err(Trap::SlotCount {
                    expected: 2,
                    got: args.len() as u16,
                });
            }
            let bits = u64::from(args[0].data) | (u64::from(args[1].data) << 32);
            Ok(StubValue::I64(bits as i64))
        }
        TyRef::U64 => {
            if args.len() < 2 {
                return Err(Trap::SlotCount {
                    expected: 2,
                    got: args.len() as u16,
                });
            }
            let bits = u64::from(args[0].data) | (u64::from(args[1].data) << 32);
            Ok(StubValue::U64(bits))
        }
        TyRef::F32 => Ok(StubValue::F32(first(args)?.as_f32().unwrap_or(0.0))),
        TyRef::F64 => {
            if args.len() < 2 {
                return Err(Trap::SlotCount {
                    expected: 2,
                    got: args.len() as u16,
                });
            }
            let bits = u64::from(args[0].data) | (u64::from(args[1].data) << 32);
            Ok(StubValue::F64(f64::from_bits(bits)))
        }
        TyRef::Str | TyRef::String => {
            let s = cx.strings()?.read(first(args)?)?.to_owned();
            Ok(StubValue::Str(s))
        }
        TyRef::Into(inner) => read_stub_value(desc, inner, cx, args),
        TyRef::Option(inner) => {
            let tag = first(args)?;
            if tag == Val::NONE || tag.data == 0 {
                Ok(StubValue::Option(None))
            } else {
                let inner_val = read_stub_value(desc, inner, cx, &args[1..])?;
                Ok(StubValue::Option(Some(Box::new(inner_val))))
            }
        }
        TyRef::Tuple(tys) => {
            let mut out = Vec::with_capacity(tys.len());
            let mut at = 0;
            for item_ty in *tys {
                let n = ty_slots(desc, item_ty, 0);
                let slice = args.get(at..at + n).unwrap_or(&[]);
                out.push(read_stub_value(desc, item_ty, cx, slice)?);
                at += n;
            }
            Ok(StubValue::Tuple(out))
        }
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Fixed",
            ..
        }) => Ok(StubValue::Fixed(
            first(args)?.as_fixed().unwrap_or(Fixed::ZERO),
        )),
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Color",
            ..
        }) => Ok(StubValue::Color(
            first(args)?.as_color().unwrap_or(Color::rgba(0, 0, 0, 255)),
        )),
        TyRef::Named(path) => {
            if let Some(t) = desc.find_type(path.name) {
                match t.kind {
                    TypeKind::Struct { fields, .. } => {
                        let mut out = Vec::with_capacity(fields.len());
                        let mut at = 0;
                        for f in fields {
                            let n = ty_slots(desc, &f.ty, 0);
                            let slice = args.get(at..at + n).unwrap_or(&[]);
                            out.push(read_stub_value(desc, &f.ty, cx, slice)?);
                            at += n;
                        }
                        return Ok(StubValue::Struct(out));
                    }
                    TypeKind::Enum { variants } => {
                        let tag = first(args)?.data;
                        let mut payload = Vec::new();
                        if let Some(variant) = variants.get(tag as usize) {
                            let mut at = 1;
                            for f in variant.fields {
                                let n = ty_slots(desc, &f.ty, 0);
                                let slice = args.get(at..at + n).unwrap_or(&[]);
                                payload.push(read_stub_value(desc, &f.ty, cx, slice)?);
                                at += n;
                            }
                        }
                        return Ok(StubValue::Enum { tag, payload });
                    }
                    _ => {}
                }
            }
            Ok(default_value_for(desc, ty, 0))
        }
        _ => Ok(default_value_for(desc, ty, 0)),
    }
}

// ---------------------------------------------------------------------------
// HostModelReflector <-> StubValue conversion and path editing
// ---------------------------------------------------------------------------

fn format_ty_name(ty: &TyRef) -> String {
    match ty {
        TyRef::Unit => "()".into(),
        TyRef::Bool => "bool".into(),
        TyRef::Char => "char".into(),
        TyRef::I8 => "i8".into(),
        TyRef::I16 => "i16".into(),
        TyRef::I32 => "i32".into(),
        TyRef::I64 => "i64".into(),
        TyRef::Isize => "isize".into(),
        TyRef::U8 => "u8".into(),
        TyRef::U16 => "u16".into(),
        TyRef::U32 => "u32".into(),
        TyRef::U64 => "u64".into(),
        TyRef::Usize => "usize".into(),
        TyRef::F32 => "f32".into(),
        TyRef::F64 => "f64".into(),
        TyRef::Str => "&str".into(),
        TyRef::String => "String".into(),
        TyRef::Named(p) => p.name.into(),
        TyRef::Option(t) => format!("Option<{}>", format_ty_name(t)),
        TyRef::Tuple(ts) => {
            let parts: Vec<String> = ts.iter().map(format_ty_name).collect();
            format!("({})", parts.join(", "))
        }
        _ => "Opaque".into(),
    }
}

fn to_inspected_value(
    desc: &ApiDescription,
    ty: &TyRef,
    val: &StubValue,
    depth: usize,
) -> (InspectedValue, bool) {
    if depth > MAX_STUB_DEPTH {
        return (
            InspectedValue::Opaque {
                type_name: format_ty_name(ty),
                summary: "...".into(),
            },
            false,
        );
    }
    match val {
        StubValue::Unit => (InspectedValue::Unit, false),
        StubValue::Bool(b) => (InspectedValue::Bool(*b), true),
        StubValue::Char(c) => (InspectedValue::Char(*c), true),
        StubValue::I8(v) => (
            InspectedValue::Signed {
                width: IntWidth::I8,
                value: i64::from(*v),
            },
            true,
        ),
        StubValue::I16(v) => (
            InspectedValue::Signed {
                width: IntWidth::I16,
                value: i64::from(*v),
            },
            true,
        ),
        StubValue::I32(v) => (
            InspectedValue::Signed {
                width: IntWidth::I32,
                value: i64::from(*v),
            },
            true,
        ),
        StubValue::I64(v) => (
            InspectedValue::Signed {
                width: IntWidth::I64,
                value: *v,
            },
            true,
        ),
        StubValue::U8(v) => (
            InspectedValue::Unsigned {
                width: IntWidth::U8,
                value: u64::from(*v),
            },
            true,
        ),
        StubValue::U16(v) => (
            InspectedValue::Unsigned {
                width: IntWidth::U16,
                value: u64::from(*v),
            },
            true,
        ),
        StubValue::U32(v) => (
            InspectedValue::Unsigned {
                width: IntWidth::U32,
                value: u64::from(*v),
            },
            true,
        ),
        StubValue::U64(v) => (
            InspectedValue::Unsigned {
                width: IntWidth::U64,
                value: *v,
            },
            true,
        ),
        StubValue::F32(v) => (
            InspectedValue::Float {
                width: FloatWidth::F32,
                bits: f64::from(*v).to_bits(),
                formatted: format!("{v:.3}"),
            },
            true,
        ),
        StubValue::F64(v) => (
            InspectedValue::Float {
                width: FloatWidth::F64,
                bits: v.to_bits(),
                formatted: format!("{v:.4}"),
            },
            true,
        ),
        StubValue::Fixed(v) => (
            InspectedValue::Fixed {
                raw_bits: v.to_bits(),
                formatted: format!("{:.2}", v.to_f32()),
            },
            true,
        ),
        StubValue::Color(c) => (
            InspectedValue::Color {
                r: c.r,
                g: c.g,
                b: c.b,
                a: c.a,
            },
            true,
        ),
        StubValue::Str(s) => (InspectedValue::String(s.clone()), true),
        StubValue::Option(opt) => {
            let inner_ty = match ty {
                TyRef::Option(t) => *t,
                _ => &TyRef::Unit,
            };
            let value = opt
                .as_ref()
                .map(|v| Box::new(to_inspected_value(desc, inner_ty, v, depth + 1).0));
            (
                InspectedValue::Option {
                    is_some: opt.is_some(),
                    inner_type: format_ty_name(inner_ty),
                    value,
                },
                true,
            )
        }
        StubValue::Tuple(items) => {
            let tys = match ty {
                TyRef::Tuple(ts) => *ts,
                _ => &[],
            };
            let elements = items
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let item_ty = tys.get(i).unwrap_or(&TyRef::Unit);
                    let (iv, ed) = to_inspected_value(desc, item_ty, v, depth + 1);
                    InspectedNamedValue {
                        name: i.to_string(),
                        type_name: format_ty_name(item_ty),
                        editable: ed,
                        value: iv,
                    }
                })
                .collect();
            (InspectedValue::Tuple { elements }, false)
        }
        StubValue::Struct(vals) => {
            let type_name = format_ty_name(ty);
            let field_descs = match ty {
                TyRef::Named(p) => desc.find_type(p.name).and_then(|t| match t.kind {
                    TypeKind::Struct { fields, .. } => Some(fields),
                    _ => None,
                }),
                _ => None,
            }
            .unwrap_or(&[]);
            let fields = vals
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let fd = field_descs.get(i);
                    let fty = fd.map_or(&TyRef::Unit, |f| &f.ty);
                    let (iv, ed) = to_inspected_value(desc, fty, v, depth + 1);
                    InspectedNamedValue {
                        name: fd.map_or_else(|| i.to_string(), |f| f.name.to_owned()),
                        type_name: format_ty_name(fty),
                        editable: ed,
                        value: iv,
                    }
                })
                .collect();
            (InspectedValue::Struct { type_name, fields }, false)
        }
        StubValue::Enum { tag, payload } => {
            let type_name = format_ty_name(ty);
            let variant_descs = match ty {
                TyRef::Named(p) => desc.find_type(p.name).and_then(|t| match t.kind {
                    TypeKind::Enum { variants } => Some(variants),
                    _ => None,
                }),
                _ => None,
            }
            .unwrap_or(&[]);
            let variants: Vec<InspectedEnumVariant> = variant_descs
                .iter()
                .enumerate()
                .map(|(i, v)| InspectedEnumVariant {
                    disc: i as u32,
                    name: v.name.to_owned(),
                    has_payload: !v.fields.is_empty(),
                })
                .collect();
            let active = variant_descs.get(*tag as usize);
            let variant_name = active.map_or_else(|| format!("#{tag}"), |v| v.name.to_owned());
            let style = match active.map(|v| v.shape) {
                Some(Shape::Tuple) => ReflectVariantStyle::Tuple,
                Some(Shape::Named) => ReflectVariantStyle::Struct,
                _ => ReflectVariantStyle::Unit,
            };
            let fields = active
                .map(|v| {
                    v.fields
                        .iter()
                        .zip(payload.iter())
                        .map(|(f, pv)| {
                            let (iv, ed) = to_inspected_value(desc, &f.ty, pv, depth + 1);
                            InspectedNamedValue {
                                name: f.name.to_owned(),
                                type_name: format_ty_name(&f.ty),
                                editable: ed,
                                value: iv,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            (
                InspectedValue::Enum {
                    type_name,
                    disc: *tag,
                    variant_name,
                    style,
                    variants,
                    fields,
                },
                true,
            )
        }
        StubValue::ChildModel(_) | StubValue::ZeroSlots(_) => (
            InspectedValue::Opaque {
                type_name: format_ty_name(ty),
                summary: "stub".into(),
            },
            false,
        ),
    }
}

fn apply_edit(
    desc: &ApiDescription,
    ty: &TyRef,
    val: &mut StubValue,
    path: &[FieldPathSeg],
    op: &ModelEditOp,
) -> bool {
    if let Some((seg, rest)) = path.split_first() {
        return match (*seg, val) {
            (FieldPathSeg::StructField(i), StubValue::Struct(fields)) => {
                let fty = match ty {
                    TyRef::Named(p) => desc.find_type(p.name).and_then(|t| match t.kind {
                        TypeKind::Struct { fields, .. } => {
                            fields.get(usize::from(i)).map(|f| &f.ty)
                        }
                        _ => None,
                    }),
                    _ => None,
                };
                match (fty, fields.get_mut(usize::from(i))) {
                    (Some(fty), Some(fv)) => apply_edit(desc, fty, fv, rest, op),
                    _ => false,
                }
            }
            (FieldPathSeg::TupleIndex(i), StubValue::Tuple(items)) => {
                let ity = match ty {
                    TyRef::Tuple(ts) => ts.get(usize::from(i)),
                    _ => None,
                };
                match (ity, items.get_mut(usize::from(i))) {
                    (Some(ity), Some(iv)) => apply_edit(desc, ity, iv, rest, op),
                    _ => false,
                }
            }
            (FieldPathSeg::OptionPayload, StubValue::Option(Some(inner))) => {
                let TyRef::Option(ity) = ty else {
                    return false;
                };
                apply_edit(desc, ity, inner, rest, op)
            }
            (FieldPathSeg::VariantField(i), StubValue::Enum { tag, payload }) => {
                let fty = match ty {
                    TyRef::Named(p) => desc.find_type(p.name).and_then(|t| match t.kind {
                        TypeKind::Enum { variants } => variants
                            .get(*tag as usize)
                            .and_then(|v| v.fields.get(usize::from(i)))
                            .map(|f| &f.ty),
                        _ => None,
                    }),
                    _ => None,
                };
                match (fty, payload.get_mut(usize::from(i))) {
                    (Some(fty), Some(fv)) => apply_edit(desc, fty, fv, rest, op),
                    _ => false,
                }
            }
            _ => false,
        };
    }

    match (op, val) {
        (ModelEditOp::SetScalar(ScalarInput::Bool(b)), StubValue::Bool(cur)) => {
            *cur = *b;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Char(c)), StubValue::Char(cur)) => {
            *cur = *c;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::I8(cur)) => {
            *cur = (*n).clamp(i64::from(i8::MIN), i64::from(i8::MAX)) as i8;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::I16(cur)) => {
            *cur = (*n).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::I32(cur)) => {
            *cur = (*n).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::I64(cur)) => {
            *cur = *n;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Unsigned(n)), StubValue::U8(cur)) => {
            *cur = (*n).min(u64::from(u8::MAX)) as u8;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::U8(cur)) => {
            *cur = (*n).clamp(0, i64::from(u8::MAX)) as u8;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Unsigned(n)), StubValue::U16(cur)) => {
            *cur = (*n).min(u64::from(u16::MAX)) as u16;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::U16(cur)) => {
            *cur = (*n).clamp(0, i64::from(u16::MAX)) as u16;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Unsigned(n)), StubValue::U32(cur)) => {
            *cur = (*n).min(u64::from(u32::MAX)) as u32;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::U32(cur)) => {
            *cur = (*n).clamp(0, i64::from(u32::MAX)) as u32;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Unsigned(n)), StubValue::U64(cur)) => {
            *cur = *n;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Signed(n)), StubValue::U64(cur)) => {
            *cur = (*n).max(0) as u64;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Float(v)), StubValue::F32(cur)) => {
            *cur = *v as f32;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Float(v)), StubValue::F64(cur)) => {
            *cur = *v;
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::FixedBits(bits)), StubValue::Fixed(cur)) => {
            *cur = Fixed::from_bits(*bits);
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::FixedFloat(v)), StubValue::Fixed(cur)) => {
            *cur = Fixed::from_f32(*v as f32);
            true
        }
        (ModelEditOp::SetScalar(ScalarInput::Color { r, g, b, a }), StubValue::Color(cur)) => {
            *cur = Color::rgba(*r, *g, *b, *a);
            true
        }
        (ModelEditOp::SetString(s), StubValue::Str(cur)) => {
            *cur = s.clone();
            true
        }
        (ModelEditOp::SetOptionSome(want_some), StubValue::Option(cur)) => {
            if *want_some {
                if cur.is_none()
                    && let TyRef::Option(inner_ty) = ty
                {
                    *cur = Some(Box::new(default_value_for(desc, inner_ty, 0)));
                }
            } else {
                *cur = None;
            }
            true
        }
        (ModelEditOp::SetEnumVariant { disc }, StubValue::Enum { tag, payload }) => {
            if let TyRef::Named(p) = ty
                && let Some(t) = desc.find_type(p.name)
                && let TypeKind::Enum { variants } = t.kind
                && let Some(variant) = variants.get(*disc as usize)
            {
                *tag = *disc;
                *payload = variant
                    .fields
                    .iter()
                    .map(|f| default_value_for(desc, &f.ty, 0))
                    .collect();
                return true;
            }
            false
        }
        _ => false,
    }
}
