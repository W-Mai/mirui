//! Wire-schema assembly and MRVM module emission for the typed compiler
//! pipeline (`miril::thir::Program` + `crate::codegen`).

mod ecs;
mod enchant;
mod module_events;
mod reflect;
mod types;

use std::collections::{BTreeMap, BTreeSet};

use miril::compose::ComposeParamKind;
use miril::module::ProgramMeta;
use mirui_schema::api::{ApiCatalog, Caps};
use mirui_schema::schema_abi_fingerprint;
use mirvm::format::{
    CapabilityMask, ExportKind, FunctionFlags, Inst, KeyPart, ModelChildKind, ModelFieldSchema,
    ModelPersistSchema, ModuleBuilder, PersistFieldSchema, PersistForm, VerifyLimits, persist_ty,
    verify_module,
};
use mirvm::val::Val;

use self::types::{
    EnumMeta, ExprTy, ModelMeta, OwnedChildMeta, fnv1a64, ident_name, return_type_short_name,
    type_short_name,
};
use crate::error::CompileError;

#[derive(Clone, Debug)]
pub struct CompiledModelFieldInfo {
    pub name: String,
    pub ty_name: String,
    pub observed: bool,
    pub export_skipped: bool,
}

#[derive(Clone, Debug)]
pub struct CompiledMethodInfo {
    pub name: String,
    pub fn_idx: u16,
    pub mut_self: bool,
    pub is_effects: bool,
    pub params: Vec<(String, String)>,
    pub ret_ty_name: String,
}

#[derive(Clone, Debug)]
pub struct CompiledModelInfo {
    pub name: String,
    pub exported: bool,
    pub fields: Vec<CompiledModelFieldInfo>,
    pub methods: Vec<CompiledMethodInfo>,
}

#[derive(Clone, Debug)]
pub struct CompiledComposeInfo {
    pub name: String,
    pub exported: bool,
    pub fn_idx: u16,
    pub plain_params: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledPreviewInfo {
    pub name: String,
    pub fn_name: String,
    pub source_file: String,
    pub fn_idx: u16,
    pub width: u16,
    pub height: u16,
    pub theme: Option<String>,
    pub locale: Option<String>,
    pub install: Option<String>,
    pub scale_q8: u16,
    pub screen_radius: u16,
    pub screen_insets: [u16; 4],
    pub safe_insets: Option<[u16; 4]>,
    pub color_format: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CompiledScheduledInfo {
    pub name: String,
    pub kind: ExportKind,
    pub params: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct CompiledSummary {
    pub module_name: String,
    pub schema_abi_fingerprint: u64,
    pub capabilities: CapabilityMask,
    pub source_files: Vec<String>,
    pub models: Vec<CompiledModelInfo>,
    pub composes: Vec<CompiledComposeInfo>,
    pub previews: Vec<CompiledPreviewInfo>,
    pub scheduled: Vec<CompiledScheduledInfo>,
    pub function_count: usize,
    pub blueprint_count: usize,
    pub mrvm_bytes_len: usize,
}

pub struct LowerResult {
    pub native_uses: Vec<crate::NativeUse>,
    pub mrvm_bytes: Vec<u8>,
    pub summary: CompiledSummary,
}

/// The typed program and native API catalog compiled into an `MRVM` module.
pub struct Typed<'a> {
    /// Collect locations for final imports against this source map.
    pub native_sources: Option<&'a miril::diag::SourceMap>,
    pub program: &'a miril::thir::Program,
    pub apis: &'a [&'static mirui_schema::api::ApiDescription],
    /// When `true`, omit `SectionKind::ModelTypes` reflection metadata.
    pub strip_reflection: bool,
}

struct Lowerer {
    native_uses: Option<Vec<(u16, miril::diag::Span)>>,
    strip_reflection: bool,
    builder: ModuleBuilder,
    typed: (
        miril::thir::Program,
        Vec<&'static mirui_schema::api::ApiDescription>,
    ),
    /// Code generated from `typed`, once the model layouts are known.
    typed_module: Option<crate::codegen::CodegenModule>,
    /// The descriptor indexes typed installers register
    /// ([`Self::expected_scheduled`]).
    typed_scheduled: BTreeMap<String, (u16, bool)>,
    /// Index of the first function of `typed_module`.
    typed_base: u16,
    capabilities: CapabilityMask,
    enums: BTreeMap<String, EnumMeta>,
    models: BTreeMap<String, ModelMeta>,
    components: BTreeMap<String, enchant::LocalComponentMeta>,
    /// `#[event]` structs, by name.
    module_events: BTreeMap<String, module_events::ModuleEventMeta>,
    compiled_models: Vec<CompiledModelInfo>,
    compiled_composes: Vec<CompiledComposeInfo>,
    compiled_previews: Vec<CompiledPreviewInfo>,
    compiled_scheduled: Vec<CompiledScheduledInfo>,
    fn_count: usize,
}

impl Lowerer {
    fn new(typed: Typed<'_>) -> Self {
        Self {
            builder: ModuleBuilder::new(),
            native_uses: typed.native_sources.map(|_| Vec::new()),
            strip_reflection: typed.strip_reflection,
            typed: (typed.program.clone(), typed.apis.to_vec()),
            typed_module: None,
            typed_scheduled: BTreeMap::new(),
            typed_base: 0,
            capabilities: CapabilityMask::NONE,
            enums: BTreeMap::new(),
            models: BTreeMap::new(),
            components: BTreeMap::new(),
            module_events: BTreeMap::new(),
            compiled_models: Vec::new(),
            compiled_composes: Vec::new(),
            compiled_previews: Vec::new(),
            compiled_scheduled: Vec::new(),
            fn_count: 0,
        }
    }

    fn lower_program(
        mut self,
        root_name: &str,
        source_files: &[String],
        program: &ProgramMeta,
        sources: Option<&miril::diag::SourceMap>,
    ) -> Result<LowerResult, CompileError> {
        self.builder.set_module_name(root_name);

        // 1. Register enums (unit enums and single-scalar-payload enums for schema metadata)
        for (idx, (prefix, item_enum)) in program.enums.iter().enumerate() {
            let type_id = idx as u16;
            let enum_name = item_enum.ident.to_string();
            let empty = EnumMeta {
                type_id,
                has_payloads: false,
                variants: BTreeMap::new(),
            };
            if !prefix.is_empty() {
                self.enums
                    .insert(format!("{prefix}::{enum_name}"), empty.clone());
            }
            self.enums.insert(enum_name, empty);
        }
        for (idx, (prefix, item_enum)) in program.enums.iter().enumerate() {
            // Generic enums exist only as typed-pipeline instances.
            if !item_enum.generics.params.is_empty() {
                continue;
            }
            let type_id = idx as u16;
            let enum_name = item_enum.ident.to_string();
            let mut variants = BTreeMap::new();
            let mut has_payloads = false;
            for (disc, variant) in item_enum.variants.iter().enumerate() {
                let payload_ty = match &variant.fields {
                    syn::Fields::Unit => None,
                    syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                        has_payloads = true;
                        let fty_name = type_short_name(&fields.unnamed[0].ty);
                        Some(self.resolve_expr_ty(&fty_name))
                    }
                    _ => {
                        has_payloads = true;
                        Some(ExprTy::Unknown)
                    }
                };
                variants.insert(variant.ident.to_string(), (disc as u32, payload_ty));
            }
            let meta = EnumMeta {
                type_id,
                has_payloads,
                variants,
            };
            if !prefix.is_empty() {
                self.enums
                    .insert(format!("{prefix}::{enum_name}"), meta.clone());
            }
            self.enums.insert(enum_name, meta);
        }

        self.register_local_components(&program.components)?;
        self.register_module_events(&program.plain_structs, &program.event_impls)?;
        self.register_motion_components(&program.animates)?;

        // 2. Register local #[model] structs and persistence/watch/reflection schemas
        let (tp_snapshot, apis_snapshot) = (self.typed.0.clone(), self.typed.1.clone());
        let catalog_snapshot = mirui_schema::api::SliceCatalog(&apis_snapshot);
        let layout_snapshot =
            crate::layout::Layout::new(&tp_snapshot).with_catalog(&catalog_snapshot);
        let enum_ids_snapshot: BTreeMap<String, u16> = self
            .enums
            .iter()
            .map(|(name, meta)| (name.clone(), meta.type_id))
            .collect();
        let mut reflect_builder = (!self.strip_reflection && !program.models.is_empty())
            .then(|| reflect::ReflectBuilder::new(layout_snapshot, &enum_ids_snapshot));
        let mut claimed_owned_targets: BTreeMap<String, String> = BTreeMap::new();
        for (slot_idx, model) in program.models.iter().enumerate() {
            self.capabilities = self.capabilities.union(CapabilityMask::MODELS);
            let mname = model.name.to_string();
            let thir_adt = tp_snapshot
                .adts
                .iter()
                .find(|a| a.is_model && a.name == mname)
                .ok_or_else(|| CompileError::Unsupported {
                    detail: format!("model `{mname}` missing from typed program"),
                })?;
            let thir_fields: BTreeMap<&str, &miril::thir::Ty> = thir_adt
                .variants
                .first()
                .map(|v| {
                    v.fields
                        .iter()
                        .map(|f| (f.name.strip_prefix("r#").unwrap_or(&f.name), &f.ty))
                        .collect()
                })
                .unwrap_or_default();

            let mut schema_fields: Vec<(String, u16, Val)> = Vec::new();
            let mut persist_slots_fields: BTreeSet<String> = BTreeSet::new();
            let mut next_schema: u16 = 0;
            let mut field_map = BTreeMap::new();
            let mut owned_children: Vec<OwnedChildMeta> = Vec::new();
            let mut field_infos = Vec::new();
            let mut logical_fields = Vec::new();
            let mut child_reflects = Vec::new();

            for field in &model.fields {
                let fname = ident_name(&field.name);
                if let Some(item_ty) = &field.owned_list_item_ty {
                    let item_name = type_short_name(item_ty);
                    if !program.models.iter().any(|m| m.name == item_name) {
                        return Err(CompileError::UndefinedSymbol {
                            name: format!("model!(owned ModelList<{item_name}>)"),
                        });
                    }
                    if reflect_builder.is_some() {
                        child_reflects.push(reflect::make_child_reflect(
                            &mut self.builder,
                            &fname,
                            None,
                        ));
                    }
                    owned_children.push(OwnedChildMeta {
                        field_name: fname,
                        model_name: item_name,
                        kind: ModelChildKind::List,
                        key_parts: Vec::new(),
                    });
                    continue;
                }
                if let Some((_key_ty, item_ty)) = &field.owned_map_ty {
                    let item_name = type_short_name(item_ty);
                    if !program.models.iter().any(|m| m.name == item_name) {
                        return Err(CompileError::UndefinedSymbol {
                            name: format!("model!(owned ModelMap<_, {item_name}>)"),
                        });
                    }
                    let key_parts =
                        self.collection_key_parts(&mname, &fname)
                            .map_err(|detail| {
                                CompileError::Unsupported { detail }.at(field.name.span(), "")
                            })?;
                    if let Some(rb) = reflect_builder.as_mut() {
                        let key_ty = match thir_fields.get(fname.as_str()) {
                            Some(miril::thir::Ty::ModelMap(k, ..)) => {
                                rb.intern_key_ty(&mut self.builder, k).map_err(|detail| {
                                    CompileError::Unsupported { detail }.at(field.name.span(), "")
                                })?
                            }
                            _ => {
                                return Err(CompileError::Unsupported {
                                    detail: format!(
                                        "field `{mname}.{fname}` missing ModelMap key type"
                                    ),
                                }
                                .at(field.name.span(), ""));
                            }
                        };
                        child_reflects.push(reflect::make_child_reflect(
                            &mut self.builder,
                            &fname,
                            Some(key_ty),
                        ));
                    }
                    owned_children.push(OwnedChildMeta {
                        field_name: fname,
                        model_name: item_name,
                        kind: ModelChildKind::Map,
                        key_parts,
                    });
                    continue;
                }
                if field.owned_set_key_ty.is_some() {
                    let key_parts =
                        self.collection_key_parts(&mname, &fname)
                            .map_err(|detail| {
                                CompileError::Unsupported { detail }.at(field.name.span(), "")
                            })?;
                    if let Some(rb) = reflect_builder.as_mut() {
                        let key_ty = match thir_fields.get(fname.as_str()) {
                            Some(miril::thir::Ty::ModelSet(k, ..)) => {
                                rb.intern_key_ty(&mut self.builder, k).map_err(|detail| {
                                    CompileError::Unsupported { detail }.at(field.name.span(), "")
                                })?
                            }
                            _ => {
                                return Err(CompileError::Unsupported {
                                    detail: format!(
                                        "field `{mname}.{fname}` missing ModelSet key type"
                                    ),
                                }
                                .at(field.name.span(), ""));
                            }
                        };
                        child_reflects.push(reflect::make_child_reflect(
                            &mut self.builder,
                            &fname,
                            Some(key_ty),
                        ));
                    }
                    owned_children.push(OwnedChildMeta {
                        field_name: fname,
                        model_name: String::new(),
                        kind: ModelChildKind::Set,
                        key_parts,
                    });
                    continue;
                }
                let is_framework = is_framework_model_field(program, &apis_snapshot, field);
                if !is_framework && let Some(child_ty) = &field.owned_child_ty {
                    let child_name = type_short_name(child_ty);
                    if !program.models.iter().any(|m| m.name == child_name) {
                        return Err(CompileError::UndefinedSymbol {
                            name: format!("model!(owned {child_name})"),
                        });
                    }
                    let owner_path = format!("{mname}.{fname}");
                    if let Some(prev) =
                        claimed_owned_targets.insert(child_name.clone(), owner_path.clone())
                    {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "duplicate `model!(owned {child_name})` in `{owner_path}` (already owned by `{prev}`); `mircc` supports at most one owned instance per child model type"
                            ),
                        });
                    }
                    if reflect_builder.is_some() {
                        child_reflects.push(reflect::make_child_reflect(
                            &mut self.builder,
                            &fname,
                            None,
                        ));
                    }
                    owned_children.push(OwnedChildMeta {
                        field_name: fname,
                        model_name: child_name,
                        kind: ModelChildKind::Model,
                        key_parts: Vec::new(),
                    });
                    continue;
                }

                let Some(&fty) = thir_fields.get(fname.as_str()) else {
                    return Err(CompileError::Unsupported {
                        detail: format!("model field `{mname}.{fname}` has no slot layout"),
                    }
                    .at(field.name.span(), ""));
                };
                let enums_ref = &self.enums;
                let lowered = reflect::lower_model_value_field(
                    &mut self.builder,
                    &layout_snapshot,
                    &enum_ids_snapshot,
                    &fname,
                    field.observed,
                    field.export_skipped,
                    is_framework,
                    fty,
                    |type_id| {
                        let hash = enum_schema_hash_from(enums_ref, type_id);
                        1 + (hash % 127) as u8
                    },
                )
                .map_err(|detail| CompileError::Unsupported { detail }.at(field.name.span(), ""))?;

                let slot_offset = next_schema;
                let slot_count = lowered.storage.slot_count();
                next_schema = next_schema.checked_add(slot_count).ok_or_else(|| {
                    CompileError::Unsupported {
                        detail: "model has too many field slots".into(),
                    }
                })?;
                field_map.insert(fname.clone(), (slot_offset, ExprTy::Unknown));
                if lowered.persist_as_slots {
                    persist_slots_fields.insert(fname.clone());
                }
                if let Some(rb) = reflect_builder.as_mut() {
                    let ty_id = rb
                        .intern_field_ty(&mut self.builder, fty, &lowered.storage)
                        .map_err(|detail| {
                            CompileError::Unsupported { detail }.at(field.name.span(), "")
                        })?;
                    logical_fields.push(reflect::make_logical_field(
                        &mut self.builder,
                        &fname,
                        field.observed,
                        field.persisted,
                        false,
                        slot_offset,
                        slot_count,
                        ty_id,
                    ));
                }
                schema_fields.extend(lowered.schema_slots);
                field_infos.push(CompiledModelFieldInfo {
                    name: fname,
                    ty_name: type_short_name(&field.ty),
                    observed: field.observed,
                    export_skipped: lowered.bind_export_skipped,
                });
            }
            // Each watch revision is a `u64` in two observed fields after the
            // declared ones; `{name}_revision()` reads it.
            for (watch, _) in &model.watches {
                let name = format!("{}_revision", ident_name(watch));
                if field_map.contains_key(&name) {
                    return Err(CompileError::Unsupported {
                        detail: format!("`{mname}` declares both a field `{name}` and a watch"),
                    }
                    .at(watch.span(), ""));
                }
                let flags = ModelFieldSchema::FLAG_OBSERVED | ModelFieldSchema::FLAG_EXPORT_SKIPPED;
                let index =
                    u16::try_from(schema_fields.len()).map_err(|_| CompileError::Unsupported {
                        detail: "model has too many field slots".into(),
                    })?;
                schema_fields.push((name.clone(), flags, Val::word(0)));
                schema_fields.push((format!("{name}#1"), flags, Val::word(0)));
                if let Some(rb) = reflect_builder.as_mut() {
                    let u64_ty = miril::thir::Ty::Int(miril::thir::IntTy::U64);
                    let ty_id = rb
                        .intern_key_ty(&mut self.builder, &u64_ty)
                        .map_err(|detail| CompileError::Unsupported { detail })?;
                    logical_fields.push(reflect::make_logical_field(
                        &mut self.builder,
                        &name,
                        true,
                        false,
                        true,
                        index,
                        2,
                        ty_id,
                    ));
                }
                field_map.insert(name, (index, ExprTy::U32));
            }
            let model_idx = self.builder.add_model(
                &mname,
                model.exported,
                &schema_fields
                    .iter()
                    .map(|(name, flags, val)| (name.as_str(), *flags, *val))
                    .collect::<Vec<_>>(),
            );
            if thir_adt.is_dynamic_model {
                self.builder.set_model_item_only(model_idx, true);
            }
            if let Some(rb) = reflect_builder.as_mut() {
                rb.push_model(mirvm::reflect::ModelReflectEntry {
                    fields: logical_fields,
                    children: child_reflects,
                });
            }
            if model.exported {
                self.builder.add_export(
                    ExportKind::Model,
                    &mname,
                    model_idx,
                    fnv1a64(mname.as_bytes()),
                );
            }
            if model.persistent {
                let typed: BTreeSet<&str> =
                    persist_slots_fields.iter().map(String::as_str).collect();
                let schema = self.persist_schema(
                    program,
                    model,
                    model_idx,
                    &field_map,
                    &owned_children,
                    &typed,
                )?;
                self.builder.add_model_persist(schema);
            }
            let schema_field_count =
                u16::try_from(schema_fields.len()).map_err(|_| CompileError::Unsupported {
                    detail: "model has too many field slots".into(),
                })?;
            self.models.insert(
                mname.clone(),
                ModelMeta {
                    slot_index: slot_idx as u8,
                    fields: field_map,
                    owned_children,
                    schema_field_count,
                },
            );
            self.compiled_models.push(CompiledModelInfo {
                name: mname,
                exported: model.exported,
                fields: field_infos,
                methods: Vec::new(),
            });
        }

        // Reject cyclic `model!(owned ...)` graphs (e.g. `A -> A` or `A -> B -> A`).
        for start in self.models.keys() {
            let mut stack: Vec<(&str, Vec<&str>)> = vec![(start.as_str(), vec![start.as_str()])];
            while let Some((cur, path)) = stack.pop() {
                if let Some(meta) = self.models.get(cur) {
                    for child in &meta.owned_children {
                        if child.kind == ModelChildKind::Set {
                            continue;
                        }
                        if path.contains(&child.model_name.as_str()) {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "cyclic `model!(owned ...)` ownership involving `{}`",
                                    child.model_name
                                ),
                            });
                        }
                        let mut next_path = path.clone();
                        next_path.push(child.model_name.as_str());
                        stack.push((child.model_name.as_str(), next_path));
                    }
                }
            }
        }

        // Each model's schema lists the models and owned collections it owns,
        // so the runtime builds the same tree of child nodes as native code.
        for meta in self.models.values() {
            let mut children = Vec::with_capacity(meta.owned_children.len());
            for (child_idx, child) in meta.owned_children.iter().enumerate() {
                let entry = match child.kind {
                    ModelChildKind::Model => {
                        let Some(target) = self.models.get(&child.model_name) else {
                            continue;
                        };
                        u16::from(target.slot_index)
                    }
                    ModelChildKind::List => {
                        let Some(target) = self.models.get(&child.model_name) else {
                            continue;
                        };
                        mirvm::format::ModelSchema::CHILD_LIST | u16::from(target.slot_index)
                    }
                    ModelChildKind::Map => {
                        let Some(target) = self.models.get(&child.model_name) else {
                            continue;
                        };
                        self.builder.set_model_collection_key(
                            u16::from(meta.slot_index),
                            child_idx as u16,
                            child.key_parts.clone(),
                        );
                        mirvm::format::ModelSchema::CHILD_MAP | u16::from(target.slot_index)
                    }
                    ModelChildKind::Set => {
                        self.builder.set_model_collection_key(
                            u16::from(meta.slot_index),
                            child_idx as u16,
                            child.key_parts.clone(),
                        );
                        mirvm::format::ModelSchema::CHILD_SET
                    }
                };
                let name_str_idx = self.builder.add_str(&child.field_name);
                children.push((entry, name_str_idx));
            }
            if !children.is_empty() {
                self.builder
                    .set_model_children_named(u16::from(meta.slot_index), children);
            }
        }
        if let Some(rb) = reflect_builder {
            let schema = rb
                .finish(&mut self.builder)
                .map_err(|detail| CompileError::Unsupported { detail })?;
            self.builder.set_model_types(schema);
        }

        // 3. Emit typed bytecode for all functions, methods, composes, systems, timers, animations, and views.
        let typed_base = 0u16;
        self.emit_typed(program, typed_base)?;

        // Populate CompiledMethodInfo for bindgen.
        for imp in &program.model_impls {
            let mname = type_short_name(&imp.self_ty);
            if !self.models.contains_key(&mname) {
                continue;
            }
            for method in &imp.methods {
                let method_name = method.name.to_string();
                if method_name == "new" {
                    continue;
                }
                let ret_ty_name = return_type_short_name(&method.return_ty);
                let full_name = format!("{mname}::{method_name}");
                let Some(fn_idx) = self.typed_method(&full_name, typed_base) else {
                    continue;
                };
                if let Some(info) = self.compiled_models.iter_mut().find(|m| m.name == mname) {
                    info.methods.push(CompiledMethodInfo {
                        name: method_name,
                        fn_idx,
                        mut_self: method.mut_self,
                        is_effects: method.is_effects,
                        params: method
                            .params
                            .iter()
                            .map(|p| (p.name.to_string(), type_short_name(&p.ty)))
                            .collect(),
                        ret_ty_name,
                    });
                }
            }
        }

        // 4. Register #[compose] exports
        for (prefix, compose) in &program.composes {
            self.capabilities = self.capabilities.union(CapabilityMask::UI_TREE);
            let name = compose.name.to_string();
            let export_name = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}::{name}")
            };
            let fn_idx = self.typed_compose(&export_name).ok_or_else(|| {
                CompileError::Unsupported {
                    detail: format!(
                        "`#[compose]` `{export_name}` was not lowered by the typed pipeline"
                    ),
                }
                .at(compose.name.span(), prefix)
            })?;
            self.builder.add_export(
                ExportKind::Compose,
                &export_name,
                fn_idx,
                fnv1a64(export_name.as_bytes()),
            );
            let plain_params = compose
                .params
                .iter()
                .filter_map(|p| match &p.kind {
                    ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty) => {
                        Some((p.name.to_string(), type_short_name(ty)))
                    }
                    _ => None,
                })
                .collect();
            self.compiled_composes.push(CompiledComposeInfo {
                name: export_name,
                exported: compose.exported,
                fn_idx,
                plain_params,
            });
        }

        // 4b. Register #[preview] exports and variant metadata (all stacked variants share one fn_idx)
        for (prefix, preview) in &program.previews {
            self.capabilities = self.capabilities.union(CapabilityMask::UI_TREE);
            let name = preview.name.to_string();
            let export_name = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}::{name}")
            };
            let fn_idx = self.typed_compose(&export_name).ok_or_else(|| {
                CompileError::Unsupported {
                    detail: format!(
                        "`#[preview]` `{export_name}` was not lowered by the typed pipeline"
                    ),
                }
                .at(preview.name.span(), prefix)
            })?;
            self.builder.add_export(
                ExportKind::Preview,
                &export_name,
                fn_idx,
                fnv1a64(export_name.as_bytes()),
            );
            let source_file = resolve_preview_source_file(prefix, source_files);
            for variant in &preview.variants {
                self.builder.add_preview(
                    &variant.name,
                    &export_name,
                    fn_idx,
                    variant.width,
                    variant.height,
                    variant.theme.as_deref(),
                    variant.locale.as_deref(),
                    variant.install.as_deref(),
                    mirvm::format::PreviewDisplayMeta {
                        scale_q8: variant.scale_q8,
                        screen_radius: variant.screen_radius,
                        screen_insets: variant.screen_insets,
                        safe_insets: variant.safe_insets,
                        color_format: variant.format.map(|f| f as u8),
                    },
                );
                self.compiled_previews.push(CompiledPreviewInfo {
                    name: variant.name.clone(),
                    fn_name: export_name.clone(),
                    source_file: source_file.clone(),
                    fn_idx,
                    width: variant.width,
                    height: variant.height,
                    theme: variant.theme.clone(),
                    locale: variant.locale.clone(),
                    install: variant.install.clone(),
                    scale_q8: variant.scale_q8,
                    screen_radius: variant.screen_radius,
                    screen_insets: variant.screen_insets,
                    safe_insets: variant.safe_insets,
                    color_format: variant.format.map(|f| f.as_str().to_string()),
                });
            }
        }

        // 5. Register animations, systems, timers, and installers
        for (prefix, animation) in &program.animates {
            self.lower_animation(prefix, animation)
                .map_err(|error| error.at(animation.fn_name.span(), prefix))?;
        }
        for (prefix, system) in &program.systems {
            self.lower_scheduled_fn(
                prefix,
                &system.name.to_string(),
                &system.params,
                &system.body,
                mirvm::format::SystemDesc {
                    slot: system.slot as u8,
                    exported: system.exported,
                    ..Default::default()
                },
            )
            .map_err(|error| error.at(system.name.span(), prefix))?;
        }
        for (prefix, timer) in &program.timers {
            self.timer_descriptor(timer)
                .and_then(|desc| {
                    self.lower_scheduled_fn(
                        prefix,
                        &timer.name.to_string(),
                        &timer.params,
                        &timer.body,
                        desc,
                    )
                })
                .map_err(|error| error.at(timer.name.span(), prefix))?;
        }
        for (prefix, install) in &program.installs {
            self.lower_install(prefix, install)
                .map_err(|error| error.at(install.name.span(), prefix))?;
        }

        self.builder.set_capabilities(self.capabilities);
        let mrvm_bytes = self.builder.encode();

        // Mandatory self-verification gate before returning bytecode.
        let limits = VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        };
        let view = verify_module(&mrvm_bytes, &limits)?;
        let mut native_uses = Vec::new();
        if let (Some(sources), Some(mut sites)) = (sources, self.native_uses) {
            sites.sort_unstable_by_key(|&(index, span)| (span, index));
            sites.dedup();
            for (import, span) in sites {
                let file = sources.path(span.file);
                if !source_files.iter().any(|path| path == file) {
                    continue;
                }
                let Some(call) = view.get_native_import(import) else {
                    continue;
                };
                let Some(namespace) = view
                    .get_native_dep(call.dependency)
                    .and_then(|dep| view.get_str(dep.namespace_str_idx))
                else {
                    continue;
                };
                native_uses.push(crate::NativeUse {
                    import,
                    namespace: namespace.into(),
                    local_id: call.local_id,
                    file: file.into(),
                    line: span.line,
                    column: span.col,
                    end_line: span.end_line,
                    end_column: span.end_col,
                });
            }
        }

        let summary = CompiledSummary {
            module_name: root_name.to_string(),
            schema_abi_fingerprint: schema_abi_fingerprint(),
            capabilities: self.capabilities,
            source_files: source_files.to_vec(),
            models: self.compiled_models,
            composes: self.compiled_composes,
            previews: self.compiled_previews,
            scheduled: self.compiled_scheduled,
            function_count: self.fn_count,
            blueprint_count: usize::from(self.builder.next_blueprint()),
            mrvm_bytes_len: mrvm_bytes.len(),
        };

        Ok(LowerResult {
            native_uses,
            mrvm_bytes,
            summary,
        })
    }

    pub(super) fn add_function(
        &mut self,
        name: &str,
        flags: FunctionFlags,
        arity: u8,
        locals: u8,
        max_stack: u8,
        code: Vec<Inst>,
    ) -> u16 {
        self.fn_count += 1;
        self.builder
            .add_function(name, flags, arity, locals, max_stack, code)
    }

    /// Evaluate a nonnegative constant integer expression from literals and
    /// typed-pipeline evaluated constants (for timer schedules and persisted
    /// `[T; N]` array lengths).
    pub(super) fn eval_const_u32(&self, expr: &syn::Expr) -> Option<u32> {
        match expr {
            syn::Expr::Paren(p) => self.eval_const_u32(&p.expr),
            syn::Expr::Group(g) => self.eval_const_u32(&g.expr),
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Int(int),
                ..
            }) => int.base10_parse::<u32>().ok(),
            syn::Expr::Path(path) => {
                let target = types::path_to_string(&path.path);
                let tail = path.path.segments.last()?.ident.to_string();
                self.typed
                    .0
                    .consts
                    .iter()
                    .find(|c| c.name == target || c.name.rsplit("::").next() == Some(tail.as_str()))
                    .and_then(|c| match c.value {
                        miril::thir::ConstValue::Int(n) => u32::try_from(n).ok(),
                        _ => None,
                    })
            }
            syn::Expr::Binary(bin) => {
                let lhs = self.eval_const_u32(&bin.left)?;
                let rhs = self.eval_const_u32(&bin.right)?;
                match bin.op {
                    syn::BinOp::Add(_) => lhs.checked_add(rhs),
                    syn::BinOp::Sub(_) => lhs.checked_sub(rhs),
                    syn::BinOp::Mul(_) => lhs.checked_mul(rhs),
                    syn::BinOp::Div(_) => lhs.checked_div(rhs),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn resolve_expr_ty(&self, ty_name: &str) -> ExprTy {
        match ty_name {
            "()" => ExprTy::Unit,
            "" => ExprTy::Unknown,
            "bool" => ExprTy::Bool,
            "i8" | "i16" | "i32" | "isize" => ExprTy::I32,
            "u8" | "u16" | "u32" | "usize" | "FlexDirection" => ExprTy::U32,
            "Fixed" => ExprTy::Fixed,
            "Transition" | "SpringConfig" | "TweenConfig" => ExprTy::Transition,
            "Color" => ExprTy::Color,
            "ColorToken" => ExprTy::ColorToken,
            "Dimension" => ExprTy::Dimension,
            "str" | "&str" | "String" | "Str" => ExprTy::Str,
            "Entity" => ExprTy::Entity,
            "Option" => ExprTy::Option,
            "Signal" => ExprTy::Signal,
            other => self
                .enums
                .get(other)
                .map_or(ExprTy::Unknown, |meta| ExprTy::Enum(meta.type_id)),
        }
    }

    pub(super) fn enum_schema_hash(&self, type_id: u16) -> u64 {
        enum_schema_hash_from(&self.enums, type_id)
    }

    /// The archive record of a `#[model(persistence)]` struct: its key,
    /// whether it is a root, and its `#[persist]` fields by stored name.
    fn persist_schema(
        &mut self,
        program: &ProgramMeta,
        model: &miril::model::ModelStructIr,
        model_idx: u16,
        field_map: &BTreeMap<String, (u16, ExprTy)>,
        owned_children: &[OwnedChildMeta],
        typed: &BTreeSet<&str>,
    ) -> Result<ModelPersistSchema, CompileError> {
        let owned = program.models.iter().any(|owner| {
            owner.fields.iter().any(|field| {
                field
                    .owned_child_ty
                    .as_ref()
                    .is_some_and(|child| model.name == type_short_name(child))
                    || field
                        .owned_list_item_ty
                        .as_ref()
                        .is_some_and(|item| model.name == type_short_name(item))
                    || field
                        .owned_map_ty
                        .as_ref()
                        .is_some_and(|(_, item)| model.name == type_short_name(item))
            })
        });
        let mut fields = Vec::new();
        for field in model.fields.iter().filter(|field| field.persisted) {
            let fname = ident_name(&field.name);
            let stored = fname.clone();
            let reject = |ty: String| {
                CompileError::Unsupported {
                    detail: format!(
                        "`#[persist]` on `{}.{fname}`: the trait bound `{ty}: PersistValue` is not satisfied",
                        model.name
                    ),
                }
                .at(field.name.span(), "")
            };
            let (slot, form, ty) = if let Some(item) = &field.owned_list_item_ty {
                let name = type_short_name(item);
                let index = program
                    .models
                    .iter()
                    .position(|m| m.name == name)
                    .filter(|&i| program.models[i].persistent)
                    .ok_or_else(|| reject(format!("ModelListOwned<{name}>")))?;
                let child_idx = owned_children
                    .iter()
                    .position(|c| c.kind == ModelChildKind::List && c.field_name == fname)
                    .ok_or_else(|| reject(format!("ModelListOwned<{name}>")))?;
                let mut ty = vec![persist_ty::MODEL_LIST];
                ty.extend_from_slice(&(index as u16).to_le_bytes());
                (child_idx as u16, PersistForm::Value, ty)
            } else if let Some((_key, item)) = &field.owned_map_ty {
                let name = type_short_name(item);
                let index = program
                    .models
                    .iter()
                    .position(|m| m.name == name)
                    .filter(|&i| program.models[i].persistent)
                    .ok_or_else(|| reject(format!("ModelMapOwned<_, {name}>")))?;
                let child_idx = owned_children
                    .iter()
                    .position(|c| c.kind == ModelChildKind::Map && c.field_name == fname)
                    .ok_or_else(|| reject(format!("ModelMapOwned<_, {name}>")))?;
                let child = &owned_children[child_idx];
                let key_tag = (child.key_parts.len() == 1)
                    .then(|| child.key_parts[0].persist_tag())
                    .flatten()
                    .ok_or_else(|| reject(format!("ModelMapOwned<_, {name}>")))?;
                let mut ty = vec![persist_ty::MODEL_MAP];
                ty.extend_from_slice(&(index as u16).to_le_bytes());
                ty.push(key_tag);
                (child_idx as u16, PersistForm::Value, ty)
            } else if field.owned_set_key_ty.is_some() {
                let child_idx = owned_children
                    .iter()
                    .position(|c| c.kind == ModelChildKind::Set && c.field_name == fname)
                    .ok_or_else(|| reject("ModelSetOwned".into()))?;
                let child = &owned_children[child_idx];
                let key_tag = (child.key_parts.len() == 1)
                    .then(|| child.key_parts[0].persist_tag())
                    .flatten()
                    .ok_or_else(|| reject("ModelSetOwned".into()))?;
                let ty = vec![persist_ty::MODEL_SET, key_tag];
                (child_idx as u16, PersistForm::Value, ty)
            } else if let Some(child) = &field.owned_child_ty {
                let name = type_short_name(child);
                let index = program
                    .models
                    .iter()
                    .position(|m| m.name == name)
                    .filter(|&i| program.models[i].persistent)
                    .ok_or_else(|| reject(format!("{name}Owned")))?;
                let mut ty = vec![persist_ty::RECORD];
                ty.extend_from_slice(&(index as u16).to_le_bytes());
                (0, PersistForm::Value, ty)
            } else {
                let mut ty = Vec::new();
                self.persist_type_code(&field.ty, &mut ty).map_err(reject)?;
                let form = if typed.contains(fname.as_str()) {
                    PersistForm::Slots
                } else {
                    PersistForm::Value
                };
                (field_map[&fname].0, form, ty)
            };
            fields.push((stored, slot, form, ty));
        }
        fields.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        let key_str_idx = match &model.persistence_key {
            Some(key) => self.builder.add_str(key),
            None => ModelPersistSchema::NO_KEY,
        };
        Ok(ModelPersistSchema {
            model: model_idx,
            key_str_idx,
            root: !owned,
            fields: fields
                .into_iter()
                .map(|(name, slot, form, ty)| PersistFieldSchema {
                    name_str_idx: self.builder.add_str(&name),
                    slot,
                    form,
                    ty,
                })
                .collect(),
        })
    }

    /// Append the [`persist_ty`] code of `ty`, or name the type that has no
    /// archive codec.
    fn persist_type_code(&self, ty: &syn::Type, out: &mut Vec<u8>) -> Result<(), String> {
        let name = || {
            quote::ToTokens::to_token_stream(ty)
                .to_string()
                .replace(' ', "")
        };
        match ty {
            syn::Type::Paren(inner) => self.persist_type_code(&inner.elem, out),
            syn::Type::Group(inner) => self.persist_type_code(&inner.elem, out),
            syn::Type::Tuple(tuple) if tuple.elems.is_empty() => {
                out.push(0);
                Ok(())
            }
            syn::Type::Array(array) => {
                let len = self.eval_const_u32(&array.len).ok_or_else(name)?;
                out.push(persist_ty::ARRAY);
                out.extend_from_slice(&len.to_le_bytes());
                self.persist_type_code(&array.elem, out)
            }
            syn::Type::Path(path) if path.qself.is_none() => {
                let segment = path.path.segments.last().ok_or_else(name)?;
                let argument = || match &segment.arguments {
                    syn::PathArguments::AngleBracketed(args) if args.args.len() == 1 => {
                        match &args.args[0] {
                            syn::GenericArgument::Type(ty) => Some(ty),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                let code = match segment.ident.to_string().as_str() {
                    "bool" => persist_ty::BOOL,
                    "u8" => persist_ty::U8,
                    "u16" => persist_ty::U16,
                    "u32" => persist_ty::U32,
                    "u64" => persist_ty::U64,
                    "usize" => persist_ty::USIZE,
                    "i8" => persist_ty::I8,
                    "i16" => persist_ty::I16,
                    "i32" => persist_ty::I32,
                    "i64" => persist_ty::I64,
                    "isize" => persist_ty::ISIZE,
                    "f32" => persist_ty::F32,
                    "f64" => persist_ty::F64,
                    "char" => persist_ty::CHAR,
                    "String" => persist_ty::STRING,
                    "Option" | "Vec" => {
                        let item = argument().ok_or_else(name)?;
                        out.push(if segment.ident == "Option" {
                            persist_ty::OPTION
                        } else {
                            persist_ty::SEQUENCE
                        });
                        return self.persist_type_code(item, out);
                    }
                    _ => return Err(name()),
                };
                out.push(code);
                Ok(())
            }
            _ => Err(name()),
        }
    }

    /// Generate the typed program with this module's model layouts and
    /// place its functions at `base`.
    fn emit_typed(&mut self, program: &ProgramMeta, base: u16) -> Result<(), CompileError> {
        let (tp, apis) = &self.typed;
        let mut models = crate::codegen::Models {
            record_native_uses: self.native_uses.is_some(),
            init_fns: true,
            enum_ids: self
                .enums
                .iter()
                .map(|(name, meta)| (name.clone(), meta.type_id))
                .collect(),
            components: self
                .components
                .iter()
                .map(|(name, meta)| (name.clone(), meta.type_id))
                .collect(),
            events: self
                .module_events
                .iter()
                .map(|(name, meta)| (name.clone(), meta.index))
                .collect(),
            scheduled: self.expected_scheduled(program),
            ..Default::default()
        };
        self.typed_scheduled = models.scheduled.clone();
        for adt in tp.adts.iter().filter(|a| a.is_model) {
            let Some(meta) = self.models.get(&adt.name) else {
                continue;
            };
            let fields = adt
                .variants
                .first()
                .map(|v| {
                    let declared = v.fields.iter().map(|f| {
                        let name = f.name.strip_prefix("r#").unwrap_or(&f.name);
                        meta.fields.get(name).map(|(index, _)| *index)
                    });
                    // Then each watch revision, as its first schema field.
                    let revisions = adt.watches.iter().map(|w| {
                        meta.fields
                            .get(&format!("{w}_revision"))
                            .map(|(index, _)| *index)
                    });
                    declared.chain(revisions).collect()
                })
                .unwrap_or_default();
            let children = adt
                .variants
                .first()
                .map(|v| {
                    v.fields
                        .iter()
                        .map(|f| {
                            let name = f.name.strip_prefix("r#").unwrap_or(&f.name);
                            meta.owned_children
                                .iter()
                                .position(|c| c.field_name == name)
                                .map(|i| i as u16)
                        })
                        .collect()
                })
                .unwrap_or_default();
            models.models.insert(
                adt.name.clone(),
                crate::codegen::ModelSlots {
                    selector: meta.slot_index,
                    dynamic: adt.is_dynamic_model,
                    fields,
                    children,
                    schema_field_count: meta.schema_field_count,
                },
            );
        }
        let mut module = crate::frontend::codegen_with_models(tp, apis, &models)?;
        let effects: BTreeSet<String> = program
            .model_impls
            .iter()
            .flat_map(|imp| {
                let mname = type_short_name(&imp.self_ty);
                imp.methods
                    .iter()
                    .filter(|m| m.is_effects)
                    .map(move |m| format!("{mname}::{}", m.name))
            })
            .collect();
        for f in &mut module.functions {
            let name = f.name.strip_suffix("#slots").unwrap_or(&f.name);
            if tp.func(f.source).model.is_some() && effects.contains(name) {
                f.flags |= FunctionFlags::EFFECT.0;
            }
        }
        let emitted = module
            .emit_with_uses(&mut self.builder, base, self.native_uses.as_mut())
            .map_err(|detail| CompileError::Unsupported { detail })?;
        // A typed compose's event handlers read the widget they run on.
        if module
            .blueprints
            .iter()
            .flatten()
            .any(|op| matches!(op, mirvm::format::BlueprintOp::BindEvent { .. }))
        {
            self.capabilities = self.capabilities.union(CapabilityMask::ECS_SYSTEMS);
        }
        if !module.views.is_empty() {
            self.capabilities = self
                .capabilities
                .union(CapabilityMask::UI_TREE)
                .union(CapabilityMask::ECS_SYSTEMS);
        }
        // Native callees get World access within the module's capabilities.
        self.capabilities = self.capabilities.union(module.row_access);
        let catalog = mirui_schema::api::SliceCatalog(apis);
        for import in &module.native_imports {
            let caps = catalog
                .callable(&import.namespace, import.local_id)
                .map_or(Caps::PURE, |c| callable_caps(&c));
            if caps.contains(Caps::READ_WORLD) {
                self.capabilities = self.capabilities.union(CapabilityMask::HOST_READ);
            }
            if caps.contains(Caps::WRITE_WORLD) || caps.contains(Caps::COMMANDS) {
                self.capabilities = self.capabilities.union(CapabilityMask::HOST_WRITE);
            }
        }
        for (name, &index) in &module.model_inits {
            if let Some(meta) = self.models.get(name)
                && !tp
                    .adts
                    .iter()
                    .any(|a| a.is_model && a.name == *name && a.is_dynamic_model)
            {
                self.builder
                    .set_model_init(u16::from(meta.slot_index), base + index);
            }
        }
        // Watched models: the predicate, the revisions, and the functions
        // that commit each mutating method.
        let typed_fn = |name: &str| {
            tp.fns
                .iter()
                .position(|f| !f.prelude && f.model.is_some() && f.name == name)
                .and_then(|i| module.function_index(miril::thir::FnId(i as u32)))
                .map(|i| base + i)
        };
        for model in program.models.iter().filter(|m| !m.watches.is_empty()) {
            let mname = model.name.to_string();
            let Some(meta) = self.models.get(&mname) else {
                continue;
            };
            let missing = |what: String| CompileError::Unsupported {
                detail: format!("`{mname}` watches: {what} was not generated"),
            };
            let predicate_name = format!("{mname}::{}", miril::hir::watch::PREDICATE);
            let predicate =
                typed_fn(&predicate_name).ok_or_else(|| missing(format!("`{predicate_name}`")))?;
            let revisions = model
                .watches
                .iter()
                .map(|(watch, _)| {
                    let name = format!("{}_revision", ident_name(watch));
                    meta.fields
                        .get(&name)
                        .map(|&(index, _)| index)
                        .ok_or_else(|| missing(format!("`{name}`")))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let methods = program
                .model_impls
                .iter()
                .filter(|imp| type_short_name(&imp.self_ty) == mname)
                .flat_map(|imp| &imp.methods)
                .filter(|method| method.mut_self)
                .filter_map(|method| {
                    let function = typed_fn(&format!("{mname}::{}", ident_name(&method.name)))?;
                    let result = return_type_short_name(&method.return_ty) == "Result";
                    Some(mirvm::format::WatchedMethod { function, result })
                })
                .collect();
            self.builder
                .add_model_watch(mirvm::format::ModelWatchSchema {
                    model: u16::from(meta.slot_index),
                    predicate,
                    revisions,
                    methods,
                });
        }
        self.fn_count += emitted.len();
        self.typed_module = Some(module);
        self.typed_base = base;
        Ok(())
    }

    /// Resolve the `KeyPart` sequence for a `ModelMap<K, M>` or `ModelSet<K>`
    /// field declared on model `model_name`.
    fn collection_key_parts(
        &self,
        model_name: &str,
        field_name: &str,
    ) -> Result<Vec<KeyPart>, String> {
        let tp = &self.typed.0;
        let adt = tp
            .adts
            .iter()
            .find(|a| a.is_model && a.name == model_name)
            .ok_or_else(|| format!("model `{model_name}` missing from typed program"))?;
        let field = adt
            .variants
            .iter()
            .flat_map(|v| &v.fields)
            .find(|f| f.name.strip_prefix("r#").unwrap_or(&f.name) == field_name)
            .ok_or_else(|| {
                format!("field `{model_name}.{field_name}` missing from typed program")
            })?;
        let key_ty = match &field.ty {
            miril::thir::Ty::ModelMap(k, _, _) | miril::thir::Ty::ModelSet(k, _) => k.as_ref(),
            other => {
                return Err(format!(
                    "field `{model_name}.{field_name}` has unexpected collection type `{other}`"
                ));
            }
        };
        let mut parts = Vec::new();
        ty_key_parts(tp, key_ty, &mut parts)?;
        if parts.is_empty() || parts.len() > KeyPart::MAX_PARTS {
            return Err(format!(
                "invalid key schema for `{model_name}.{field_name}`: {} parts (must be 1..={})",
                parts.len(),
                KeyPart::MAX_PARTS
            ));
        }
        Ok(parts)
    }

    /// The descriptor index each animation (by its motion component),
    /// `#[system]` and `#[timer]` gets, by path, with whether it is a timer.
    fn expected_scheduled(&self, program: &ProgramMeta) -> BTreeMap<String, (u16, bool)> {
        let mut out = BTreeMap::new();
        let mut next = 0u16;
        for (prefix, animation) in &program.animates {
            let name = ecs::qualify_local(prefix, &animation.component_name.to_string());
            out.insert(name, (next, false));
            next += 1;
        }
        for (prefix, system) in &program.systems {
            out.insert(
                ecs::qualify_local(prefix, &system.name.to_string()),
                (next, false),
            );
            next += 1;
        }
        for (prefix, timer) in &program.timers {
            out.insert(
                ecs::qualify_local(prefix, &timer.name.to_string()),
                (next, true),
            );
            next += 1;
        }
        out
    }

    /// The typed function of a `#[system]`, `#[timer]`, `#[animate]` stepping
    /// system, or `#[install]`.
    pub(super) fn typed_system(&self, name: &str) -> Option<u16> {
        let module = self.typed_module.as_ref()?;
        let index = self
            .typed
            .0
            .fns
            .iter()
            .position(|f| !f.prelude && f.model.is_none() && f.name == name)?;
        module
            .role_entry(miril::thir::FnId(index as u32))
            .map(|i| self.typed_base + i)
    }

    /// The entry of the `#[compose]` `name`.
    fn typed_compose(&self, name: &str) -> Option<u16> {
        let module = self.typed_module.as_ref()?;
        let index = self
            .typed
            .0
            .fns
            .iter()
            .position(|f| f.compose && f.name == name)?;
        module
            .function_index(miril::thir::FnId(index as u32))
            .map(|i| self.typed_base + i)
    }

    /// The role-callable entry of a model method `Model::method`.
    fn typed_method(&self, name: &str, base: u16) -> Option<u16> {
        let module = self.typed_module.as_ref()?;
        let index = self
            .typed
            .0
            .fns
            .iter()
            .position(|f| !f.prelude && f.model.is_some() && f.name == name)
            .and_then(|i| module.role_entry(miril::thir::FnId(i as u32)))?;
        Some(base + index)
    }
}

fn enum_schema_hash_from(enums: &BTreeMap<String, EnumMeta>, type_id: u16) -> u64 {
    use core::fmt::Write;
    let mut sig = String::new();
    if let Some((name, meta)) = enums.iter().find(|(_, m)| m.type_id == type_id) {
        let _ = write!(&mut sig, "{name}");
        for (variant, (discriminant, payload_ty)) in &meta.variants {
            let payload_tag = payload_ty.map_or(0, expr_ty_wire_tag);
            let _ = write!(&mut sig, ":{variant}={discriminant}({payload_tag})");
        }
    }
    fnv1a64(sig.as_bytes())
}

fn expr_ty_wire_tag(ty: ExprTy) -> u8 {
    use mirvm::val::ValTag;
    match ty {
        ExprTy::Bool => ValTag::Bool as u8,
        ExprTy::I32 => ValTag::I32 as u8,
        ExprTy::U32 => ValTag::U32 as u8,
        ExprTy::Fixed => ValTag::Fixed as u8,
        ExprTy::Color => ValTag::Color as u8,
        ExprTy::ColorToken => ValTag::BuiltinColorToken as u8,
        ExprTy::Dimension => ValTag::Dimension as u8,
        ExprTy::Entity => ValTag::Entity as u8,
        ExprTy::Transition => ValTag::Transition as u8,
        ExprTy::Str => ValTag::ConstStr as u8,
        ExprTy::Enum(_) => ValTag::Enum as u8,
        _ => 0,
    }
}

/// A `model!(owned FrameworkModel)` field (`TextDocument`, `NavigationPath<R>`,
/// ...); a module model of that name wins.
fn is_framework_model_field(
    program: &ProgramMeta,
    apis: &[&'static mirui_schema::api::ApiDescription],
    field: &miril::model::ModelFieldIr,
) -> bool {
    let Some(ty) = field.owned_child_ty.as_ref() else {
        return false;
    };
    let name = type_short_name(ty);
    if program.models.iter().any(|m| m.name == name) {
        return false;
    }
    name == "TextDocument" || apis.iter().any(|d| d.models.iter().any(|m| m.name == name))
}

/// The World access a native callable needs.
fn callable_caps(c: &mirui_schema::api::CallableRef) -> Caps {
    use mirui_schema::api::CallableRef as C;
    match c {
        C::Method { item, .. }
        | C::Fn { item, .. }
        | C::Command(item)
        | C::ComponentBuilder { item, .. }
        | C::ModelMethod { item, .. }
        | C::ModelNew { item, .. }
        | C::ModelPrepared { item, .. } => item.caps,
        C::Const { .. } | C::ModuleConst { .. } | C::ComponentNew(_) => Caps::PURE,
        C::ResourceGet(_)
        | C::ResourceTryGet(_)
        | C::EventPayload(_)
        | C::ModelGet { .. }
        | C::ModelSingleton(_)
        | C::ComponentGet(_)
        | C::ComponentQuery(_)
        | C::ComponentField { write: false, .. } => Caps::READ_WORLD,
        C::ResourceSet(_)
        | C::EventEmit(_)
        | C::EventBind(_)
        | C::WidgetSpawn(_)
        | C::WidgetInsert(_)
        | C::PropApply { .. }
        | C::CommonPropApply(_)
        | C::ComponentInsert(_)
        | C::ComponentRemove(_)
        | C::ComponentWrite(_)
        | C::ComponentField { write: true, .. }
        | C::ComponentAttach(_)
        | C::ModelAdopt(_)
        | C::ComposeMount(_)
        | C::ComposePropSet { .. } => Caps::READ_WORLD.union(Caps::WRITE_WORLD),
    }
}

fn resolve_preview_source_file(prefix: &str, source_files: &[String]) -> String {
    if prefix.is_empty() {
        return source_files
            .first()
            .cloned()
            .unwrap_or_else(|| String::from("lib.rs"));
    }
    let rel = prefix.replace("::", "/");
    let rs_suffix = format!("{rel}.rs");
    let mod_suffix = format!("{rel}/mod.rs");
    if let Some(found) = source_files
        .iter()
        .find(|file| *file == &rs_suffix || file.ends_with(&format!("/{rs_suffix}")))
    {
        return found.clone();
    }
    if let Some(found) = source_files
        .iter()
        .find(|file| *file == &mod_suffix || file.ends_with(&format!("/{mod_suffix}")))
    {
        return found.clone();
    }
    rs_suffix
}

/// Assemble and verify an `MRVM` module from a typed `miril` program.
pub fn lower_program_typed(
    root_name: &str,
    source_files: &[String],
    meta: &ProgramMeta,
    typed: Typed<'_>,
) -> Result<LowerResult, CompileError> {
    let sources = typed.native_sources;
    Lowerer::new(typed).lower_program(root_name, source_files, meta, sources)
}

fn ty_key_parts(
    program: &miril::thir::Program,
    ty: &miril::thir::Ty,
    out: &mut Vec<KeyPart>,
) -> Result<(), String> {
    use miril::thir::{AdtKind, IntTy, Ty};
    match ty {
        Ty::Bool => out.push(KeyPart::Bool),
        Ty::Char => out.push(KeyPart::Char),
        Ty::String => out.push(KeyPart::String),
        Ty::Int(i) => out.push(match i {
            IntTy::I8 => KeyPart::I8,
            IntTy::I16 => KeyPart::I16,
            IntTy::I32 => KeyPart::I32,
            IntTy::I64 => KeyPart::I64,
            IntTy::Isize => KeyPart::Isize,
            IntTy::U8 => KeyPart::U8,
            IntTy::U16 => KeyPart::U16,
            IntTy::U32 => KeyPart::U32,
            IntTy::U64 => KeyPart::U64,
            IntTy::Usize => KeyPart::Usize,
            IntTy::I128 | IntTy::U128 => {
                return Err("128-bit integers are not supported as collection keys".into());
            }
        }),
        Ty::Extern(x) if x.desc.name == "Fixed" => out.push(KeyPart::Fixed),
        Ty::Tuple(ts) => {
            for t in ts {
                ty_key_parts(program, t, out)?;
            }
        }
        Ty::Adt(id) => {
            let adt = program
                .adt(*id)
                .ok_or_else(|| format!("unknown key type `{ty}`"))?;
            match adt.kind {
                AdtKind::Enum => {
                    if adt.variants.iter().all(|v| v.fields.is_empty()) {
                        out.push(KeyPart::Enum);
                    } else {
                        return Err(format!(
                            "enum `{}` with payload cannot be a collection key",
                            adt.name
                        ));
                    }
                }
                AdtKind::Struct => {
                    for f in &adt.variants[0].fields {
                        ty_key_parts(program, &f.ty, out)?;
                    }
                }
            }
        }
        other => return Err(format!("unsupported collection key type `{other}`")),
    }
    Ok(())
}
