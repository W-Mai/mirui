//! Events a module declares (`#[event] struct Ping { .. }`, or the struct
//! with `impl Event for Ping { .. }` as native code writes it) and described
//! events of native APIs, in `on Event` bindings, `event!(Event)` payloads
//! and `commands.emit(entity, Event { .. })`.
//!
//! Both kinds go where native code can take user events: the entity
//! notification route without options. A module event is a section entry
//! with a runtime key; `BindEvent` names it by index and `CmdEmit` stages it.
//! A described event goes through its callables: `EventBind` installs the
//! handler, `EventPayload` reads the payload, `EventEmit` stages it.

use mirui_schema::api::{ApiCatalog, EventDesc, RouteKind, SliceCatalog, TyRef, TypeKind};
use mirvm::format::{Inst, ModuleEventSchema, Op};
use syn::{Expr, Type};

use super::types::{ExprTy, path_to_string, type_short_name};
use super::{FnCompiler, Lowerer};
use crate::error::CompileError;

fn invalid(detail: impl Into<String>) -> CompileError {
    CompileError::Unsupported {
        detail: detail.into(),
    }
}

/// A module event: section index and payload fields in declaration order,
/// one slot each.
#[derive(Clone, Debug)]
pub(super) struct ModuleEventMeta {
    pub index: u16,
    pub fields: Vec<(String, ExprTy)>,
}

/// Where a handler reads the payload of the event it is bound to.
#[derive(Clone, Debug)]
pub(super) enum EventPayloadSource {
    /// `LoadEventSlot` of the field's slot.
    Module(Vec<(String, ExprTy)>),
    /// The described payload callable, imported at `import`, returns
    /// `slots` slots; each field is `(name, first slot, type)`.
    Described {
        import: u16,
        slots: u16,
        fields: Vec<(String, u16, ExprTy)>,
    },
}

/// A described event a module binds or emits.
struct DescribedEvent {
    namespace: &'static str,
    payload_id: u16,
    desc: &'static EventDesc,
    slots: u16,
    fields: Vec<(String, u16, ExprTy)>,
}

fn has_event_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "event")
    })
}

impl Lowerer {
    /// Register the `#[event]` structs of the program as module events.
    pub(super) fn register_module_events(
        &mut self,
        structs: &[(String, syn::ItemStruct)],
        event_impls: &[(String, String)],
    ) -> Result<(), CompileError> {
        for (prefix, name) in event_impls {
            let declared = structs
                .iter()
                .find(|(p, s)| p == prefix && s.ident == name)
                .ok_or_else(|| {
                    invalid(format!(
                        "`impl Event for {name}` needs a struct `{name}` beside it"
                    ))
                })?;
            if has_event_attr(&declared.1.attrs) {
                return Err(invalid(format!(
                    "event `{name}` has both `#[event]` and `impl Event`"
                )));
            }
        }
        let declared = structs.iter().filter(|(prefix, s)| {
            has_event_attr(&s.attrs)
                || event_impls
                    .iter()
                    .any(|(p, name)| p == prefix && s.ident == name)
        });
        for (_, item) in declared {
            let name = item.ident.to_string();
            let fail = |detail: &str| invalid(format!("event `{name}` {detail}"));
            if self.module_events.contains_key(&name) {
                return Err(fail("is declared more than once"));
            }
            if !item.generics.params.is_empty() {
                return Err(fail("cannot be generic"));
            }
            let mut fields = Vec::new();
            for (index, field) in item.fields.iter().enumerate() {
                let field_name = field
                    .ident
                    .as_ref()
                    .map_or_else(|| index.to_string(), ToString::to_string);
                let ty = match &field.ty {
                    Type::Path(path) => {
                        let tail = type_short_name(&field.ty);
                        match tail.as_str() {
                            "bool" | "i32" | "u32" | "Fixed" | "Color" | "Entity" => {
                                self.resolve_expr_ty(&tail)
                            }
                            _ => self
                                .enums
                                .get(&path_to_string(&path.path))
                                .filter(|meta| !meta.has_payloads)
                                .map_or(ExprTy::Unknown, |meta| ExprTy::Enum(meta.type_id)),
                        }
                    }
                    _ => ExprTy::Unknown,
                };
                if ty == ExprTy::Unknown {
                    return Err(fail(&format!(
                        "has an unsupported field type on `{field_name}`; help: event \
                         payloads hold `bool`, `i32`, `u32`, `Fixed`, `Color`, `Entity` and \
                         field-less enums"
                    )));
                }
                fields.push((field_name, ty));
            }
            let payload_slots =
                u8::try_from(fields.len()).map_err(|_| fail("has more than 255 payload fields"))?;
            let name_str_idx = self.builder.add_str(&name);
            let index = self.builder.add_module_event(ModuleEventSchema {
                name_str_idx,
                route: RouteKind::Notification,
                payload_slots,
            });
            if usize::from(ModuleEventSchema::BIND_BASE) + usize::from(index)
                >= usize::from(mirui_schema::extension::EXTENSION_ID_BASE)
            {
                return Err(fail("exceeds the number of events a module declares"));
            }
            self.module_events
                .insert(name, ModuleEventMeta { index, fields });
        }
        Ok(())
    }

    /// The described event `name` (in namespace `qualifier`, or the only one
    /// of that name), with its payload layout.
    fn described_event(
        &self,
        qualifier: Option<&str>,
        name: &str,
    ) -> Result<Option<DescribedEvent>, CompileError> {
        let Some((tp, apis)) = &self.typed else {
            return Ok(None);
        };
        let catalog = SliceCatalog(apis);
        let mut found = None;
        for api in apis {
            if qualifier.is_some_and(|q| q != api.namespace) {
                continue;
            }
            if let Some(entry) = catalog.find_event(api.namespace, name) {
                if found.is_some() {
                    return Err(invalid(format!(
                        "event `{name}` is described by more than one API; help: write \
                         `on {}::{name}`",
                        entry.namespace
                    )));
                }
                found = Some(entry);
            }
        }
        let Some(entry) = found else {
            return Ok(None);
        };
        let layout = crate::layout::Layout::new(tp).with_catalog(&catalog);
        let slots = layout
            .tyref_slots(&entry.item.payload)
            .map_err(|detail| invalid(format!("event `{name}`: {detail}")))?;
        let mut fields = Vec::new();
        if let TyRef::Named(path) = entry.item.payload
            && let Some(desc) = catalog.find_type(path.namespace, path.name)
            && let TypeKind::Struct {
                fields: described, ..
            } = desc.kind
        {
            let mut at = 0u16;
            for field in described {
                let width = layout
                    .tyref_slots(&field.ty)
                    .map_err(|detail| invalid(format!("event `{name}`: {detail}")))?;
                if width == 1 {
                    fields.push((field.name.to_string(), at, scalar_ty(&field.ty)));
                }
                at += width;
            }
        }
        Ok(Some(DescribedEvent {
            namespace: entry.namespace,
            payload_id: entry.id.unwrap_or_default(),
            desc: entry.item,
            slots,
            fields,
        }))
    }

    /// Import `local_id` of `namespace` for a native call.
    fn import_native(&mut self, namespace: &str, local_id: u16, params: u16, rets: u16) -> u16 {
        let (version, fingerprint) = self
            .typed
            .as_ref()
            .and_then(|(_, apis)| apis.iter().find(|a| a.namespace == namespace))
            .map_or((0, 0), |d| (d.version, d.fingerprint));
        let dep = self
            .builder
            .add_native_dependency(namespace, version, fingerprint);
        self.builder.add_native_import(dep, local_id, params, rets)
    }

    /// The `BindEvent` id of a module or described event, if `name` is one.
    pub(super) fn custom_event_bind_id(
        &mut self,
        qualifier: Option<&str>,
        name: &str,
    ) -> Result<Option<u16>, CompileError> {
        if qualifier.is_none()
            && let Some(meta) = self.module_events.get(name)
        {
            return Ok(Some(ModuleEventSchema::BIND_BASE + meta.index));
        }
        let Some(event) = self.described_event(qualifier, name)? else {
            return Ok(None);
        };
        bindable(event.desc)?;
        // The binding callable follows the payload reader and the emitter.
        let bind_id = event.payload_id + 1 + u16::from(event.desc.emittable);
        let import = self.import_native(event.namespace, bind_id, 1, 0);
        self.capabilities = self
            .capabilities
            .union(mirvm::format::CapabilityMask::HOST_READ)
            .union(mirvm::format::CapabilityMask::HOST_WRITE);
        self.described_binds
            .insert(import, (event.namespace, event.desc.name));
        Ok(Some(ModuleEventSchema::NATIVE_BIND_BASE + import))
    }

    /// The event name and payload source of a module or described event's
    /// `BindEvent` id.
    pub(super) fn custom_event_payload(
        &mut self,
        bind_id: u16,
    ) -> Result<Option<(String, EventPayloadSource)>, CompileError> {
        if (ModuleEventSchema::BIND_BASE..mirui_schema::extension::EXTENSION_ID_BASE)
            .contains(&bind_id)
        {
            let index = bind_id - ModuleEventSchema::BIND_BASE;
            return Ok(self
                .module_events
                .iter()
                .find(|(_, meta)| meta.index == index)
                .map(|(name, meta)| {
                    (
                        name.clone(),
                        EventPayloadSource::Module(meta.fields.clone()),
                    )
                }));
        }
        if !(ModuleEventSchema::NATIVE_BIND_BASE..ModuleEventSchema::BIND_BASE).contains(&bind_id) {
            return Ok(None);
        }
        let Some(&(namespace, name)) = self
            .described_binds
            .get(&(bind_id - ModuleEventSchema::NATIVE_BIND_BASE))
        else {
            return Ok(None);
        };
        let event = self
            .described_event(Some(namespace), name)?
            .ok_or_else(|| invalid(format!("event `{name}` is not described")))?;
        let import = self.import_native(namespace, event.payload_id, 0, event.slots);
        Ok(Some((
            name.to_string(),
            EventPayloadSource::Described {
                import,
                slots: event.slots,
                fields: event.fields,
            },
        )))
    }
}

/// Native code installs handlers for user events only on the entity
/// notification route without options.
fn bindable(desc: &EventDesc) -> Result<(), CompileError> {
    if desc.route == RouteKind::Bubble && !desc.gesture {
        return Err(invalid(format!(
            "event `{name}` bubbles but is not a gesture: `on {name}` installs a handler of a \
             bubbling event only for a gesture, as in native code",
            name = desc.name
        )));
    }
    if desc.route != RouteKind::Notification || !desc.options.is_empty() {
        return Err(invalid(format!(
            "event `{}` cannot be handled from a dynamic module: a handler is installed only \
             for notification events without options, as in native code",
            desc.name
        )));
    }
    Ok(())
}

fn scalar_ty(ty: &TyRef) -> ExprTy {
    match ty {
        TyRef::Bool => ExprTy::Bool,
        TyRef::I32 => ExprTy::I32,
        TyRef::U32 => ExprTy::U32,
        TyRef::Named(path) if path.namespace == "mirui" => match path.name {
            "Fixed" => ExprTy::Fixed,
            "Color" => ExprTy::Color,
            "Entity" => ExprTy::Entity,
            _ => ExprTy::Unknown,
        },
        _ => ExprTy::Unknown,
    }
}

impl FnCompiler<'_> {
    /// `event.field` of the module or described event this handler is bound to.
    pub(super) fn compile_event_payload_field(
        &mut self,
        field: &str,
    ) -> Result<Option<ExprTy>, CompileError> {
        let Some(source) = self.event_payload.clone() else {
            return Ok(None);
        };
        let missing = || CompileError::UndefinedSymbol {
            name: format!("event.{field}"),
        };
        match source {
            EventPayloadSource::Module(fields) => {
                let (index, ty) = fields
                    .iter()
                    .enumerate()
                    .find(|(_, (name, _))| name == field)
                    .map(|(index, (_, ty))| (index, *ty))
                    .ok_or_else(missing)?;
                self.emit(Inst::new(Op::LoadEventSlot, 0, index as u16));
                Ok(Some(ty))
            }
            EventPayloadSource::Described {
                import,
                slots,
                fields,
            } => {
                let (at, ty) = fields
                    .iter()
                    .find(|(name, _, _)| name == field)
                    .map(|(_, at, ty)| (*at, *ty))
                    .ok_or_else(missing)?;
                self.emit(Inst::new(Op::NativeCall, 0, import));
                // Keep slot `at` of the payload and drop the others.
                let above = slots - at - 1;
                if above > 0 {
                    self.emit(Inst::new(Op::PopSlots, above as u8, 0));
                }
                if at > 0 {
                    let tmp = self.reserve_local()?;
                    self.emit(Inst::new(Op::StoreLocal, tmp, 0));
                    self.emit(Inst::new(Op::PopSlots, at as u8, 0));
                    self.emit(Inst::new(Op::LoadLocal, tmp, 0));
                }
                Ok(Some(ty))
            }
        }
    }

    /// `commands.emit(entity, Event { .. })` of a module or described event.
    pub(super) fn compile_emit(
        &mut self,
        entity: &Expr,
        payload: &Expr,
    ) -> Result<(), CompileError> {
        let Expr::Struct(literal) = payload else {
            return Err(invalid(
                "`commands.emit` takes the event as a struct literal, e.g. \
                 `commands.emit(entity, Ping { count: 1 })`",
            ));
        };
        if literal.rest.is_some() {
            return Err(invalid("`commands.emit` needs every payload field"));
        }
        let segments: Vec<String> = literal
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let (qualifier, name) = match segments.as_slice() {
            [name] => (None, name.clone()),
            [qualifier, name] => (Some(qualifier.clone()), name.clone()),
            _ => return Err(invalid("`commands.emit`: unknown event path")),
        };
        let value_of = |field: &str| {
            literal
                .fields
                .iter()
                .find(|f| matches!(&f.member, syn::Member::Named(id) if id == field))
                .map(|f| &f.expr)
        };
        if qualifier.is_none()
            && let Some(meta) = self.lowerer.module_events.get(&name).cloned()
        {
            if literal.fields.len() != meta.fields.len() {
                return Err(invalid(format!(
                    "`{name}` has {} fields",
                    meta.fields.len()
                )));
            }
            self.compile_expr_as_val(entity)?;
            for (field, ty) in &meta.fields {
                let value = value_of(field)
                    .ok_or_else(|| invalid(format!("`{name}` is missing field `{field}`")))?;
                let got = self.compile_expr_as_val(value)?;
                self.coerce_top_to(got, *ty);
            }
            self.emit(Inst::new(Op::CmdEmit, meta.fields.len() as u8, meta.index));
            return Ok(());
        }
        let event = self
            .lowerer
            .described_event(qualifier.as_deref(), &name)?
            .ok_or_else(|| invalid(format!("`commands.emit`: unknown event `{name}`")))?;
        if !event.desc.emittable || event.desc.route != RouteKind::Notification {
            return Err(invalid(format!(
                "event `{name}` cannot be emitted; native code emits only notification events \
                 declared emittable"
            )));
        }
        if event.fields.len() != usize::from(event.slots)
            || literal.fields.len() != event.fields.len()
        {
            return Err(invalid(format!(
                "`commands.emit` of `{name}` needs a payload of one-slot fields, each given"
            )));
        }
        self.compile_expr_as_val(entity)?;
        for (field, _, ty) in &event.fields {
            let value = value_of(field)
                .ok_or_else(|| invalid(format!("`{name}` is missing field `{field}`")))?;
            let got = self.compile_expr_as_val(value)?;
            self.coerce_top_to(got, *ty);
        }
        let import =
            self.lowerer
                .import_native(event.namespace, event.payload_id + 1, 1 + event.slots, 0);
        self.lowerer.capabilities = self
            .lowerer
            .capabilities
            .union(mirvm::format::CapabilityMask::HOST_WRITE);
        self.emit(Inst::new(Op::NativeCall, 0, import));
        Ok(())
    }
}
