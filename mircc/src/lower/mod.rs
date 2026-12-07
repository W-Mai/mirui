//! Lowering pass from `miril` [`ProgramIr`] to verified `MRVM` bytecode and
//! `BlueprintOp` streams via [`mirvm::format::ModuleBuilder`].

mod attrs;
mod blueprint;
mod const_eval;
mod ecs;
mod enchant;
mod expr;
mod model_scope;
mod module_events;
mod niche;
mod typeck;
mod types;
mod untracked;

use std::collections::{BTreeMap, BTreeSet};

use miril::compose::{ComposeFnIr, ComposeParamKind};
use mirui::ui::widgets::TextDocument;
use mirui_schema::api::{ApiCatalog, Caps};
use mirui_schema::extension::{
    EXTENSION_ID_BASE, ExtensionEnchantDesc, ExtensionEventDesc, ExtensionPropDesc,
    ExtensionSchema, ExtensionWidgetDesc,
};
use mirui_schema::schema_abi_fingerprint;
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FunctionFlags, ImportKind, Inst, ModelFieldSchema,
    ModelPersistSchema, ModuleBuilder, Op, PersistFieldSchema, PersistForm, VerifyLimits,
    persist_ty, verify_module,
};
use mirvm::val::Val;
use syn::{FnArg, Pat, ReturnType};

use self::expr::FnCompiler;
use self::types::{
    ConstValue, EnumMeta, ExprTy, FnMeta, ModelMeta, SignalElem, collect_use_compose_aliases,
    default_val_for_ty, fnv1a64, ident_name, return_type_short_name, type_short_name,
};
use crate::error::CompileError;
use crate::graph::ProgramIr;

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
    /// Compiled by the role lowering, not by the typed pipeline (always
    /// true without it).
    pub role_lowered: bool,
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
    pub scheduled: Vec<CompiledScheduledInfo>,
    pub function_count: usize,
    pub blueprint_count: usize,
    pub mrvm_bytes_len: usize,
}

pub struct LowerResult {
    pub mrvm_bytes: Vec<u8>,
    pub summary: CompiledSummary,
}

/// The typed program whose plain functions, constants and model methods
/// the lowerer compiles through [`crate::codegen`] into its module, and
/// calls from `ui!` code.
pub struct Typed<'a> {
    pub program: &'a miril::thir::Program,
    pub apis: &'a [&'static mirui_schema::api::ApiDescription],
}

struct Lowerer {
    builder: ModuleBuilder,
    /// Present when the typed pipeline owns plain functions, constants and
    /// model methods.
    typed: Option<(
        miril::thir::Program,
        Vec<&'static mirui_schema::api::ApiDescription>,
    )>,
    /// Code generated from `typed`, once the model layouts are known.
    typed_module: Option<crate::codegen::CodegenModule>,
    /// The descriptor indexes typed installers register
    /// ([`Self::expected_scheduled`]).
    typed_scheduled: BTreeMap<String, (u16, bool)>,
    /// Index of the first function of `typed_module`.
    typed_base: u16,
    capabilities: CapabilityMask,
    extensions: Vec<&'static ExtensionSchema>,
    consts: BTreeMap<String, ConstValue>,
    enums: BTreeMap<String, EnumMeta>,
    models: BTreeMap<String, ModelMeta>,
    components: BTreeMap<String, enchant::LocalComponentMeta>,
    host_model_imports: BTreeMap<String, u16>,
    host_compose_imports: BTreeMap<String, u16>,
    module_compose_imports: BTreeMap<(String, String), u16>,
    use_compose_aliases: BTreeMap<String, (String, String)>,
    fns: BTreeMap<String, FnMeta>,
    /// Declared parameter types of module functions and model methods, by function index.
    fn_params: BTreeMap<u16, Vec<ExprTy>>,
    composes_by_name: BTreeMap<String, ComposeFnIr>,
    niches: BTreeMap<String, niche::NicheMeta>,
    registered_niches: BTreeSet<String>,
    events: BTreeMap<String, (String, miril::module::EventFnIr)>,
    /// `#[event]` structs, by name.
    module_events: BTreeMap<String, module_events::ModuleEventMeta>,
    /// Described events by the import of their binding callable.
    described_binds: BTreeMap<u16, (&'static str, &'static str)>,
    scheduled_functions: BTreeMap<String, (u16, bool, Vec<miril::compose::ComposeParamIr>)>,
    compose_function_names: BTreeMap<String, String>,
    compiled_models: Vec<CompiledModelInfo>,
    compiled_composes: Vec<CompiledComposeInfo>,
    compiled_scheduled: Vec<CompiledScheduledInfo>,
    synth_counter: u32,
    bp_count: usize,
    fn_count: usize,
    untracked: untracked::Untracked,
}

impl Lowerer {
    pub(super) fn new(extensions: &[&'static ExtensionSchema]) -> Self {
        Self {
            builder: ModuleBuilder::new(),
            typed: None,
            typed_module: None,
            typed_scheduled: BTreeMap::new(),
            typed_base: 0,
            capabilities: CapabilityMask::NONE,
            extensions: extensions.to_vec(),
            consts: BTreeMap::new(),
            enums: BTreeMap::new(),
            models: BTreeMap::new(),
            components: BTreeMap::new(),
            host_model_imports: BTreeMap::new(),
            host_compose_imports: BTreeMap::new(),
            module_compose_imports: BTreeMap::new(),
            use_compose_aliases: BTreeMap::new(),
            fns: BTreeMap::new(),
            fn_params: BTreeMap::new(),
            composes_by_name: BTreeMap::new(),
            niches: BTreeMap::new(),
            registered_niches: BTreeSet::new(),
            events: BTreeMap::new(),
            module_events: BTreeMap::new(),
            described_binds: BTreeMap::new(),
            scheduled_functions: BTreeMap::new(),
            compose_function_names: BTreeMap::new(),
            compiled_models: Vec::new(),
            compiled_composes: Vec::new(),
            compiled_scheduled: Vec::new(),
            synth_counter: 0,
            bp_count: 0,
            fn_count: 0,
            untracked: untracked::Untracked::default(),
        }
    }

    fn find_ext_enchant(&self, name: &str) -> Option<(u16, &'static ExtensionEnchantDesc)> {
        self.extensions
            .iter()
            .flat_map(|schema| schema.enchants)
            .find(|desc| desc.name == name)
            .and_then(|desc| Some((EXTENSION_ID_BASE.checked_add(desc.local_id)?, desc)))
    }

    pub(super) fn find_ext_widget(
        &self,
        name: &str,
    ) -> Option<(u16, &'static ExtensionWidgetDesc)> {
        for ext in &self.extensions {
            if let Some(w) = ext.widgets.iter().find(|w| w.name == name) {
                return Some((EXTENSION_ID_BASE.wrapping_add(w.local_id), w));
            }
        }
        None
    }

    pub(super) fn find_ext_prop(
        widget: &'static ExtensionWidgetDesc,
        attr_name: &str,
    ) -> Option<(u16, &'static ExtensionPropDesc)> {
        widget
            .props
            .iter()
            .find(|p| p.attr_name == attr_name)
            .map(|p| (EXTENSION_ID_BASE.wrapping_add(p.local_id), p))
    }

    pub(super) fn find_ext_event(
        widget: &'static ExtensionWidgetDesc,
        ev_name: &str,
    ) -> Option<(u16, &'static ExtensionEventDesc)> {
        widget
            .events
            .iter()
            .find(|e| e.name == ev_name)
            .map(|e| (EXTENSION_ID_BASE.wrapping_add(e.local_id), e))
    }

    pub(super) fn next_synth_name(&mut self, prefix: &str) -> String {
        let id = self.synth_counter;
        self.synth_counter += 1;
        format!("__mirvm_{prefix}_{id}")
    }

    pub(super) fn lower_program(
        mut self,
        program: &ProgramIr,
    ) -> Result<LowerResult, CompileError> {
        self.builder.set_module_name(&program.root_name);
        collect_use_compose_aliases(&program.uses, &mut self.use_compose_aliases);

        // 1. Register enums (unit enums AND single-scalar-payload enums)
        // First pass: register enum type names so self-referential/cross-enum payload types resolve.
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
                if let Some((_, value)) = &variant.discriminant {
                    let explicit = match value {
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Int(int),
                            ..
                        }) => int.base10_parse::<usize>().ok(),
                        _ => None,
                    };
                    if explicit != Some(disc) {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "explicit discriminant on `{enum_name}::{}` is not supported in \
                                 dynamic modules (`as` would give the declaration index); help: \
                                 remove `= {}` and convert with a `match` that returns the number",
                                variant.ident,
                                quote::quote!(#value)
                            ),
                        }
                        .at(variant.ident.span(), prefix));
                    }
                }
                let payload_ty = match &variant.fields {
                    syn::Fields::Unit => None,
                    syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                        has_payloads = true;
                        let fty_name = type_short_name(&fields.unnamed[0].ty);
                        let resolved = self.resolve_expr_ty(&fty_name);
                        if !matches!(
                            resolved,
                            ExprTy::Unit
                                | ExprTy::Bool
                                | ExprTy::I32
                                | ExprTy::U32
                                | ExprTy::Fixed
                                | ExprTy::Str
                                | ExprTy::Enum(_)
                        ) {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "unsupported payload type `{fty_name}` on enum variant `{enum_name}::{}`",
                                    variant.ident
                                ),
                            });
                        }
                        Some(resolved)
                    }
                    _ => {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "enum variant `{enum_name}::{}` supports only unit or single-scalar tuple payloads",
                                variant.ident
                            ),
                        });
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

        // 2. Evaluate consts (including `style! { ... }` presets & const arrays)
        for (prefix, item_const) in &program.consts {
            let is_style_macro = matches!(
                item_const.expr.as_ref(),
                syn::Expr::Macro(m) if m.mac.path.is_ident("style")
            );
            let evaluated = if type_short_name(&item_const.ty) == "Presence" {
                self.eval_presence_expr(&item_const.expr)
                    .map(ConstValue::Presence)?
            } else {
                match self.eval_const_expr(&item_const.expr) {
                    Ok(v) => v,
                    Err(err) if is_style_macro => return Err(err),
                    // The typed pipeline owns this constant; `ui!` code only
                    // needs the ones the old evaluator understands.
                    Err(_) if self.typed.is_some() => continue,
                    // A const that cannot be evaluated would otherwise surface later as an
                    // undefined symbol, or turn into a catch-all binding in a pattern.
                    Err(err) => {
                        return Err(
                            const_error(&item_const.ident, err).at(item_const.ident.span(), prefix)
                        );
                    }
                }
            };
            let name = item_const.ident.to_string();
            if !prefix.is_empty() {
                self.consts
                    .insert(format!("{prefix}::{name}"), evaluated.clone());
            }
            self.consts.insert(name, evaluated);
        }

        // 3. Register local #[model] structs & extract defaults from `fn new()` if present
        let mut owned_fields_by_model: BTreeMap<String, std::collections::BTreeSet<String>> =
            BTreeMap::new();
        for model in &program.models {
            let mname = model.name.to_string();
            let owned: std::collections::BTreeSet<String> = model
                .fields
                .iter()
                .filter(|f| f.owned_child_ty.is_some())
                .map(|f| ident_name(&f.name))
                .collect();
            if !owned.is_empty() {
                owned_fields_by_model.insert(mname, owned);
            }
        }
        let mut new_defaults: BTreeMap<String, BTreeMap<String, Val>> = BTreeMap::new();
        // Typed code runs `new()` as each model's init function instead.
        let typed_fields = self.typed_model_fields();
        for imp in program
            .model_impls
            .iter()
            .filter(|_| typed_fields.is_none())
        {
            let model_name = type_short_name(&imp.self_ty);
            let skip = owned_fields_by_model.get(&model_name);
            let documents: Vec<String> = program
                .models
                .iter()
                .filter(|m| m.name == model_name)
                .flat_map(|m| &m.fields)
                .filter(|f| is_document_field(program, f))
                .map(|f| ident_name(&f.name))
                .collect();
            for method in &imp.methods {
                if method.name != "new" {
                    continue;
                }
                let prepared = self.document_defaults(&method.body, &documents)?;
                let mut map = self.extract_struct_lit_defaults(&method.body, skip)?;
                map.extend(prepared);
                new_defaults.insert(model_name.clone(), map);
            }
        }

        let mut claimed_owned_targets: BTreeMap<String, String> = BTreeMap::new();
        for (slot_idx, model) in program.models.iter().enumerate() {
            self.capabilities = self.capabilities.union(CapabilityMask::MODELS);
            let mname = model.name.to_string();
            let defaults_override = new_defaults.get(&mname);
            let mut schema_fields: Vec<(String, u16, Val)> = Vec::new();
            let mut field_names_owned: Vec<String> = Vec::new();
            let mut scalar_fields: Vec<&miril::model::ModelFieldIr> = Vec::new();
            // Per scalar field, the slots of a field only typed code reads.
            let mut typed_only: Vec<Option<u16>> = Vec::new();
            let mut next_schema: u16 = 0;
            let mut field_map = BTreeMap::new();
            let mut owned_children = BTreeMap::new();
            let mut field_infos = Vec::new();

            for field in &model.fields {
                let fname = ident_name(&field.name);
                // In typed code an owned described framework model
                // (`TextDocument`, `NavigationPath<R>`, ...) is a 1-slot
                // handle, and any field may have any type with a slot layout.
                if let Some(typed) = &typed_fields
                    && (is_framework_model_field(
                        program,
                        self.typed.as_ref().map(|(_, apis)| apis.as_slice()),
                        field,
                    ) || field.owned_child_ty.is_none()
                        && self.resolve_syn_ty(&field.ty) == ExprTy::Unknown)
                {
                    let Some(&slots) = typed.get(&(mname.clone(), fname.clone())) else {
                        return Err(CompileError::Unsupported {
                            detail: format!("model field `{mname}.{fname}` has no slot layout"),
                        }
                        .at(field.name.span(), ""));
                    };
                    field_map.insert(fname.clone(), (next_schema, ExprTy::Unknown));
                    next_schema = next_schema
                        .checked_add(slots)
                        .ok_or("model has too many field slots")
                        .map_err(|detail| CompileError::Unsupported {
                            detail: detail.into(),
                        })?;
                    scalar_fields.push(field);
                    typed_only.push(Some(slots));
                    field_infos.push(CompiledModelFieldInfo {
                        name: fname.clone(),
                        ty_name: type_short_name(&field.ty),
                        observed: field.observed,
                        export_skipped: true,
                    });
                    field_names_owned.push(fname);
                    continue;
                }
                if is_document_field(program, field) {
                    if field.observed || field.persisted {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "`{mname}.{fname}` is an owned `TextDocument`; it takes no field attributes"
                            ),
                        }
                        .at(field.name.span(), ""));
                    }
                    scalar_fields.push(field);
                    typed_only.push(None);
                    field_map.insert(fname.clone(), (next_schema, ExprTy::Document));
                    next_schema += 1;
                    field_infos.push(CompiledModelFieldInfo {
                        name: fname.clone(),
                        ty_name: "TextDocument".into(),
                        observed: false,
                        export_skipped: true,
                    });
                    field_names_owned.push(fname);
                    continue;
                }
                if let Some(child_ty) = &field.owned_child_ty {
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
                    owned_children.insert(fname, child_name);
                    continue;
                }
                let ty_name = type_short_name(&field.ty);
                let expr_ty = self.resolve_syn_ty(&field.ty);
                if expr_ty == ExprTy::Unknown {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "unsupported model field `{mname}.{fname}: {ty_name}` (use bool/i32/u32/Fixed/Color/ColorToken/Dimension/Enum/Option/Signal, or model!(owned Child))"
                        ),
                    });
                }
                scalar_fields.push(field);
                typed_only.push(None);
                field_map.insert(fname.clone(), (next_schema, expr_ty));
                next_schema =
                    next_schema
                        .checked_add(1)
                        .ok_or_else(|| CompileError::Unsupported {
                            detail: "model has too many field slots".into(),
                        })?;
                field_infos.push(CompiledModelFieldInfo {
                    name: fname.clone(),
                    ty_name,
                    observed: field.observed,
                    export_skipped: field.export_skipped,
                });
                field_names_owned.push(fname);
            }
            for (i, field) in scalar_fields.iter().enumerate() {
                let mut flags = 0u16;
                if field.observed {
                    flags |= ModelFieldSchema::FLAG_OBSERVED;
                }
                if field.export_skipped {
                    flags |= ModelFieldSchema::FLAG_EXPORT_SKIPPED;
                }
                let fname = &field_names_owned[i];
                if let Some(slots) = typed_only[i] {
                    // Written by the init function; one schema field per slot.
                    let flags = flags | ModelFieldSchema::FLAG_EXPORT_SKIPPED;
                    // Each slot keeps its value across a hot reload while the
                    // field's declared type stays the same.
                    let ty = quote::ToTokens::to_token_stream(&field.ty).to_string();
                    let vec = slots == 1 && type_short_name(&field.ty) == "Vec";
                    for j in 0..slots {
                        let name = if j == 0 {
                            fname.clone()
                        } else {
                            format!("{fname}#{j}")
                        };
                        // An owned document's slot is its model handle, kept
                        // like any other typed slot.
                        let tag = if vec {
                            mirvm::val::ValTag::Vec as u8
                        } else {
                            ModelFieldSchema::TYPED_SLOT_TAG
                        };
                        let hash = fnv1a64(format!("{ty}#{j}").as_bytes());
                        let hash7 = 1 + (hash % 127) as u8;
                        let flags = ModelFieldSchema::with_type_meta(flags, false, tag, hash7);
                        schema_fields.push((name, flags, Val::UNIT));
                    }
                    continue;
                }
                let expr_ty = field_map[fname].1;
                if expr_ty == ExprTy::Document {
                    let flags = ModelFieldSchema::with_type_meta(
                        ModelFieldSchema::FLAG_EXPORT_SKIPPED,
                        false,
                        ModelFieldSchema::DOCUMENT_TAG,
                        0,
                    );
                    let default_val = defaults_override
                        .and_then(|m| m.get(fname).copied())
                        .unwrap_or_else(|| {
                            let mut empty = Val::const_str(self.builder.add_str(""));
                            empty.data = TextDocument::new().capacity() as u32;
                            empty
                        });
                    schema_fields.push((fname.clone(), flags, default_val));
                    continue;
                }
                let (optional, inner_ty) = self.model_field_inner_ty(&field.ty, expr_ty);
                let inner_tag = expr_ty_wire_tag(inner_ty);
                let enum_hash7 = match inner_ty {
                    ExprTy::Enum(type_id) => {
                        let hash = self.enum_schema_hash(type_id);
                        1 + (hash % 127) as u8
                    }
                    _ => 0,
                };
                flags = ModelFieldSchema::with_type_meta(flags, optional, inner_tag, enum_hash7);
                let default_val = defaults_override
                    .and_then(|m| m.get(fname).copied())
                    .unwrap_or_else(|| {
                        if expr_ty == ExprTy::Str {
                            let empty_idx = self.builder.add_str("");
                            Val::const_str(empty_idx)
                        } else {
                            default_val_for_ty(expr_ty)
                        }
                    });
                schema_fields.push((fname.clone(), flags, default_val));
            }
            if model.change.is_some() && self.typed.is_none() {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "`#[model(change = ..)]` on `{mname}` needs the typed pipeline"
                    ),
                }
                .at(model.name.span(), ""));
            }
            // Each watch revision is a `u64` in two observed fields after the
            // declared ones; `{name}_revision()` reads it.
            let mut revisions = BTreeSet::new();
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
                field_map.insert(name.clone(), (index, ExprTy::U32));
                revisions.insert(name);
            }
            let model_idx = self.builder.add_model(
                &mname,
                model.exported,
                &schema_fields
                    .iter()
                    .map(|(name, flags, val)| (name.as_str(), *flags, *val))
                    .collect::<Vec<_>>(),
            );
            if model.exported {
                self.builder.add_export(
                    ExportKind::Model,
                    &mname,
                    model_idx,
                    fnv1a64(mname.as_bytes()),
                );
            }
            if model.persistent {
                let typed: BTreeSet<&str> = field_names_owned
                    .iter()
                    .zip(&typed_only)
                    .filter(|(_, slots)| slots.is_some())
                    .map(|(name, _)| name.as_str())
                    .collect();
                let schema = self.persist_schema(program, model, model_idx, &field_map, &typed)?;
                self.builder.add_model_persist(schema);
            }
            self.models.insert(
                mname.clone(),
                ModelMeta {
                    slot_index: slot_idx as u8,
                    fields: field_map,
                    owned_children,
                    methods: BTreeMap::new(),
                    revisions,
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
                    for child in meta.owned_children.values() {
                        if path.contains(&child.as_str()) {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "cyclic `model!(owned ...)` ownership involving `{child}`"
                                ),
                            });
                        }
                        let mut next_path = path.clone();
                        next_path.push(child.as_str());
                        stack.push((child.as_str(), next_path));
                    }
                }
            }
        }

        // Each model's schema lists the models it owns, so the runtime builds
        // the same tree of child nodes as native code.
        for meta in self.models.values() {
            let children = meta
                .owned_children
                .values()
                .filter_map(|child| self.models.get(child))
                .map(|child| u16::from(child.slot_index))
                .collect::<Vec<_>>();
            if !children.is_empty() {
                self.builder
                    .set_model_children(u16::from(meta.slot_index), children);
            }
        }

        // 4. Two-pass function & model-method registration so forward and recursive calls resolve!
        let mut pending_helpers: Vec<(u16, String, String, syn::ItemFn, ExprTy)> = Vec::new();
        let mut next_reserved_fn: u16 =
            u16::try_from(self.fn_count).map_err(|_| CompileError::Unsupported {
                detail: "module exceeds maximum function count".into(),
            })?;
        let typed_base = next_reserved_fn;
        if self.typed.is_some() {
            self.emit_typed(program, typed_base)?;
            next_reserved_fn =
                u16::try_from(self.fn_count).map_err(|_| CompileError::Unsupported {
                    detail: "module exceeds maximum function count".into(),
                })?;
        }
        for (prefix, func) in &program.helper_fns {
            let short = func.sig.ident.to_string();
            let full = if prefix.is_empty() {
                short.clone()
            } else {
                format!("{prefix}::{short}")
            };
            if let Some(entry) = self.typed_fn(&full, false, typed_base) {
                // Without an entry role code cannot call it; typed code still can.
                let Some(fn_idx) = entry else { continue };
                let ret_ty = self.resolve_return_ty(&func.sig.output);
                let params = func
                    .sig
                    .inputs
                    .iter()
                    .map(|input| match input {
                        syn::FnArg::Typed(typed) => self.resolve_syn_ty(&typed.ty),
                        syn::FnArg::Receiver(_) => ExprTy::Unknown,
                    })
                    .collect();
                self.fn_params.insert(fn_idx, params);
                self.fns.insert(full.clone(), FnMeta { fn_idx, ret_ty });
                self.fns.entry(short).or_insert(FnMeta { fn_idx, ret_ty });
                continue;
            }
            let ret_ty = self.resolve_return_ty(&func.sig.output);
            let fn_idx = next_reserved_fn;
            next_reserved_fn =
                next_reserved_fn
                    .checked_add(1)
                    .ok_or_else(|| CompileError::Unsupported {
                        detail: "module exceeds maximum function count".into(),
                    })?;
            let params = func
                .sig
                .inputs
                .iter()
                .map(|input| match input {
                    syn::FnArg::Typed(typed) => self.resolve_syn_ty(&typed.ty),
                    syn::FnArg::Receiver(_) => ExprTy::Unknown,
                })
                .collect();
            self.fn_params.insert(fn_idx, params);
            self.fns.insert(full.clone(), FnMeta { fn_idx, ret_ty });
            self.fns
                .entry(short.clone())
                .or_insert(FnMeta { fn_idx, ret_ty });
            pending_helpers.push((fn_idx, short, full, func.clone(), ret_ty));
        }

        struct PendingMethod {
            expected_idx: u16,
            mname: String,
            slot_index: u8,
            method_name: String,
            full_name: String,
            method: miril::model::ModelMethodIr,
            ret_ty: ExprTy,
            ret_ty_name: String,
        }
        let mut pending_methods: Vec<PendingMethod> = Vec::new();
        for imp in &program.model_impls {
            let mname = type_short_name(&imp.self_ty);
            let Some(slot_index) = self.models.get(&mname).map(|m| m.slot_index) else {
                continue;
            };
            for method in &imp.methods {
                let method_name = method.name.to_string();
                if method_name == "new" {
                    continue;
                }
                let ret_ty_name = return_type_short_name(&method.return_ty);
                let ret_ty = self.resolve_expr_ty(&ret_ty_name);
                let full_name = format!("{mname}::{method_name}");
                if let Some(entry) = self.typed_fn(&full_name, true, typed_base) {
                    let Some(fn_idx) = entry else { continue };
                    let params = method
                        .params
                        .iter()
                        .map(|param| self.resolve_syn_ty(&param.ty))
                        .collect();
                    self.fn_params.insert(fn_idx, params);
                    if let Some(meta) = self.models.get_mut(&mname) {
                        meta.methods
                            .insert(method_name.clone(), (fn_idx, method.mut_self, ret_ty));
                    }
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
                    continue;
                }
                let fn_idx = next_reserved_fn;
                next_reserved_fn =
                    next_reserved_fn
                        .checked_add(1)
                        .ok_or_else(|| CompileError::Unsupported {
                            detail: "module exceeds maximum function count".into(),
                        })?;
                let params = method
                    .params
                    .iter()
                    .map(|param| self.resolve_syn_ty(&param.ty))
                    .collect();
                self.fn_params.insert(fn_idx, params);
                if let Some(meta) = self.models.get_mut(&mname) {
                    meta.methods
                        .insert(method_name.clone(), (fn_idx, method.mut_self, ret_ty));
                }
                pending_methods.push(PendingMethod {
                    expected_idx: fn_idx,
                    mname: mname.clone(),
                    slot_index,
                    method_name,
                    full_name,
                    method: method.clone(),
                    ret_ty,
                    ret_ty_name,
                });
            }
        }

        // Pass 2a: Compile helper functions in exact reserved index order.
        for (expected_idx, _short, full, func, ret_ty) in pending_helpers {
            let fn_idx = self
                .compile_plain_fn(&full, &func, ret_ty)
                .map_err(|error| error.at(func.sig.ident.span(), module_of(&full)))?;
            debug_assert_eq!(fn_idx, expected_idx);
        }

        // Pass 2b: Compile #[model] impl methods in exact reserved index order.
        for pm in pending_methods {
            let fn_idx = self
                .compile_model_method(
                    &pm.mname,
                    pm.slot_index,
                    &pm.full_name,
                    &pm.method,
                    pm.ret_ty,
                )
                .map_err(|error| error.at(pm.method.name.span(), ""))?;
            debug_assert_eq!(fn_idx, pm.expected_idx);
            if let Some(info) = self.compiled_models.iter_mut().find(|m| m.name == pm.mname) {
                info.methods.push(CompiledMethodInfo {
                    name: pm.method_name,
                    fn_idx,
                    mut_self: pm.method.mut_self,
                    is_effects: pm.method.is_effects,
                    params: pm
                        .method
                        .params
                        .iter()
                        .map(|p| (p.name.to_string(), type_short_name(&p.ty)))
                        .collect(),
                    ret_ty_name: pm.ret_ty_name,
                });
            }
        }

        let skip_role_niches = self.typed.is_some()
            && !program.composes.is_empty()
            && program.composes.iter().all(|(prefix, compose)| {
                let name = compose.name.to_string();
                let export_name = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}::{name}")
                };
                self.typed_compose(&export_name).is_some()
            });
        if !skip_role_niches {
            for (prefix, niche) in &program.niches {
                self.register_niche(prefix, niche)?;
            }
        }
        for (_, install) in &program.installs {
            self.registered_niches.extend(registered_widgets(install));
        }

        // 6. Store compose IRs for local inlining, then compile each #[compose]
        for (prefix, compose) in &program.composes {
            let short = compose.name.to_string();
            let qualified = if prefix.is_empty() {
                short.clone()
            } else {
                format!("{prefix}::{short}")
            };
            self.compose_function_names
                .insert(short.clone(), qualified.clone());
            self.composes_by_name.insert(qualified, compose.clone());
            self.composes_by_name.insert(short, compose.clone());
        }

        for (prefix, event) in &program.events {
            let name = ecs::qualify_local(prefix, &event.name.to_string());
            self.events.insert(name, (prefix.clone(), event.clone()));
        }

        for (prefix, compose) in &program.composes {
            self.capabilities = self.capabilities.union(CapabilityMask::UI_TREE);
            let name = compose.name.to_string();
            let export_name = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}::{name}")
            };
            let typed = self.typed_compose(&export_name);
            let fn_idx = match typed {
                Some(index) => index,
                None => self
                    .compile_compose_fn(&export_name, compose)
                    .map_err(|error| error.at(compose.name.span(), prefix))?,
            };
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
                role_lowered: typed.is_none(),
            });
        }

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

        // Lowering reports what it cannot express first. Names and types are
        // checked before an ill-formed program reaches bytecode verification.
        model_scope::check_models(program)?;
        typeck::check_program(program, self.typed.is_some())?;

        // Mandatory self-verification gate before returning bytecode!
        let limits = VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        };
        verify_module(&mrvm_bytes, &limits)?;

        let summary = CompiledSummary {
            module_name: program.root_name.clone(),
            schema_abi_fingerprint: schema_abi_fingerprint(),
            capabilities: self.capabilities,
            source_files: program.files.clone(),
            models: self.compiled_models,
            composes: self.compiled_composes,
            scheduled: self.compiled_scheduled,
            function_count: self.fn_count,
            blueprint_count: self.bp_count,
            mrvm_bytes_len: mrvm_bytes.len(),
        };

        Ok(LowerResult {
            mrvm_bytes,
            summary,
        })
    }

    pub(super) fn add_function_checked(
        &mut self,
        name: &str,
        flags: FunctionFlags,
        arity: u8,
        locals: u8,
        max_stack: u8,
        code: Vec<Inst>,
    ) -> u16 {
        let code = if self.untracked.active {
            self.untrack_code(code)
        } else {
            code
        };
        self.add_function_as_is(untracked::FunctionRecord {
            name: name.to_string(),
            flags,
            arity,
            locals,
            max_stack,
            slots: None,
            code,
        })
    }

    /// Add a function without rewriting its code, recording it for untracked copies.
    fn add_function_as_is(&mut self, record: untracked::FunctionRecord) -> u16 {
        self.fn_count += 1;
        let index = match record.slots {
            Some(slots) => self.builder.add_function_slots(
                &record.name,
                record.flags,
                slots,
                record.code.clone(),
            ),
            None => self.builder.add_function(
                &record.name,
                record.flags,
                record.arity,
                record.locals,
                record.max_stack,
                record.code.clone(),
            ),
        };
        self.record_function(index, record);
        index
    }

    pub(super) fn add_blueprint_checked(&mut self, ops: Vec<BlueprintOp>) -> u16 {
        self.bp_count += 1;
        self.builder.add_blueprint(ops)
    }

    fn resolve_expr_ty(&self, ty_name: &str) -> ExprTy {
        match ty_name {
            "()" => ExprTy::Unit,
            "" => ExprTy::Unknown,
            "bool" => ExprTy::Bool,
            "i8" | "i16" | "i32" | "isize" => ExprTy::I32,
            "u8" | "u16" | "u32" | "usize" | "FlexDirection" => ExprTy::U32,
            "Fixed" => ExprTy::Fixed,
            "Transform" => ExprTy::Transform,
            "Transform3D" => ExprTy::Transform3D,
            "Transition" | "SpringConfig" | "TweenConfig" => ExprTy::Transition,
            "Color" => ExprTy::Color,
            "ColorToken" => ExprTy::ColorToken,
            "Dimension" => ExprTy::Dimension,
            "str" | "&str" | "String" | "Str" => ExprTy::Str,
            "Entity" => ExprTy::Entity,
            "Option" => ExprTy::Option,
            "Result" => ExprTy::Result,
            "Signal" => ExprTy::Signal(SignalElem::Unknown),
            other => {
                if let Some(meta) = self.enums.get(other) {
                    ExprTy::Enum(meta.type_id)
                } else {
                    ExprTy::Unknown
                }
            }
        }
    }

    /// Like [`Self::resolve_expr_ty`], keeping the element type of `Signal<T>`.
    fn resolve_syn_ty(&self, ty: &syn::Type) -> ExprTy {
        if let syn::Type::Path(path) = ty
            && let Some(segment) = path.path.segments.last()
            && segment.ident == "Signal"
            && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
            && let Some(syn::GenericArgument::Type(elem)) = args.args.first()
        {
            let elem = self.resolve_expr_ty(&type_short_name(elem));
            return ExprTy::Signal(SignalElem::of(elem));
        }
        self.resolve_expr_ty(&type_short_name(ty))
    }

    fn resolve_return_ty(&self, ret: &ReturnType) -> ExprTy {
        self.resolve_expr_ty(&return_type_short_name(ret))
    }

    fn ensure_host_model_import(&mut self, model_name: &str) -> u16 {
        if let Some(&idx) = self.host_model_imports.get(model_name) {
            return idx;
        }
        self.capabilities = self.capabilities.union(CapabilityMask::HOST_READ);
        let idx = self.builder.add_import(
            ImportKind::HostModel,
            "host",
            model_name,
            fnv1a64(model_name.as_bytes()),
        );
        self.host_model_imports.insert(model_name.to_string(), idx);
        idx
    }

    pub(super) fn ensure_host_compose_import(&mut self, compose_name: &str) -> u16 {
        if let Some(&idx) = self.host_compose_imports.get(compose_name) {
            return idx;
        }
        self.capabilities = self.capabilities.union(CapabilityMask::HOST_READ);
        let idx = self.builder.add_import(
            ImportKind::HostCompose,
            "host",
            compose_name,
            fnv1a64(compose_name.as_bytes()),
        );
        self.host_compose_imports
            .insert(compose_name.to_string(), idx);
        idx
    }

    pub(super) fn ensure_module_compose_import(
        &mut self,
        namespace: &str,
        compose_name: &str,
    ) -> u16 {
        let key = (namespace.to_string(), compose_name.to_string());
        if let Some(&idx) = self.module_compose_imports.get(&key) {
            return idx;
        }
        self.capabilities = self.capabilities.union(CapabilityMask::HOST_READ);
        let sig_input = format!("{namespace}::{compose_name}");
        let idx = self.builder.add_import(
            ImportKind::ModuleCompose,
            namespace,
            compose_name,
            fnv1a64(sig_input.as_bytes()),
        );
        self.module_compose_imports.insert(key, idx);
        idx
    }

    fn compile_plain_fn(
        &mut self,
        full_name: &str,
        func: &syn::ItemFn,
        ret_ty: ExprTy,
    ) -> Result<u16, CompileError> {
        let mut fc = FnCompiler::new(self, None, false, ret_ty);
        fc.module_path = full_name
            .rsplit_once("::")
            .map_or("", |(module, _)| module)
            .into();
        let mut arity = 0u8;
        for arg in &func.sig.inputs {
            let FnArg::Typed(pt) = arg else {
                continue;
            };
            let Pat::Ident(pi) = pt.pat.as_ref() else {
                return Err(CompileError::Unsupported {
                    detail: "complex parameter pattern".into(),
                });
            };
            if matches!(pt.ty.as_ref(), syn::Type::Macro(_)) {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "plain functions take values; `{}` needs a `#[system]` or `#[event]` role",
                        pi.ident
                    ),
                }
                .at(syn::spanned::Spanned::span(pt), &fc.module_path));
            }
            let ty_name = type_short_name(&pt.ty);
            let ty = fc.lowerer.resolve_expr_ty(&ty_name);
            fc.alloc_local(pi.ident.to_string(), ty)?;
            arity += 1;
        }
        let body_ty = fc.compile_block_value(&func.block)?;
        if ret_ty == ExprTy::Unit {
            if body_ty != ExprTy::Unit {
                fc.emit(Inst::op(Op::Pop));
            }
            fc.emit(Inst::op(Op::Return));
        } else {
            if body_ty != ExprTy::Unit {
                fc.coerce_top_to(body_ty, ret_ty);
            }
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(full_name, FunctionFlags::NONE, arity, locals, 64, code))
    }

    fn compile_model_method(
        &mut self,
        model_name: &str,
        slot_index: u8,
        full_name: &str,
        method: &miril::model::ModelMethodIr,
        ret_ty: ExprTy,
    ) -> Result<u16, CompileError> {
        let mut fc = FnCompiler::new(
            self,
            Some((model_name.to_string(), slot_index)),
            method.mut_self,
            ret_ty,
        );
        let mut arity = 0u8;
        for param in &method.params {
            let ty_name = type_short_name(&param.ty);
            let ty = fc.lowerer.resolve_expr_ty(&ty_name);
            fc.alloc_local(param.name.to_string(), ty)?;
            arity += 1;
        }
        let body_ty = fc.compile_block_value(&method.body)?;
        if method.mut_self {
            let imm = fc.commit_imm(body_ty);
            fc.emit(Inst::new(Op::ModelCommit, slot_index, imm));
        }
        if ret_ty == ExprTy::Unit {
            if body_ty != ExprTy::Unit {
                fc.emit(Inst::op(Op::Pop));
            }
            fc.emit(Inst::op(Op::Return));
        } else {
            if body_ty != ExprTy::Unit {
                fc.coerce_top_to(body_ty, ret_ty);
            }
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let locals = fc.local_count();
        let code = fc.finish();
        let flags = if method.is_effects {
            FunctionFlags::EFFECT
        } else {
            FunctionFlags::NONE
        };
        Ok(self.add_function_checked(full_name, flags, arity, locals, 32, code))
    }

    pub(super) fn model_field_inner_ty(&self, ty: &syn::Type, expr_ty: ExprTy) -> (bool, ExprTy) {
        if expr_ty != ExprTy::Option {
            return (false, expr_ty);
        }
        if let syn::Type::Path(tp) = ty
            && let Some(seg) = tp.path.segments.last()
            && seg.ident == "Option"
            && let syn::PathArguments::AngleBracketed(args) = &seg.arguments
            && let Some(syn::GenericArgument::Type(inner_syn)) = args.args.first()
        {
            let inner_name = type_short_name(inner_syn);
            let inner = self.resolve_expr_ty(&inner_name);
            return (true, inner);
        }
        (true, ExprTy::Unknown)
    }

    pub(super) fn enum_schema_hash(&self, type_id: u16) -> u64 {
        use core::fmt::Write;
        let mut sig = String::new();
        if let Some((name, meta)) = self.enums.iter().find(|(_, m)| m.type_id == type_id) {
            let _ = write!(&mut sig, "{name}");
            for (variant, (discriminant, payload_ty)) in &meta.variants {
                let payload_tag = payload_ty.map_or(0, expr_ty_wire_tag);
                let _ = write!(&mut sig, ":{variant}={discriminant}({payload_tag})");
            }
        }
        fnv1a64(sig.as_bytes())
    }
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

/// A `model!(owned TextDocument)` field; a module model of that name wins.
fn is_document_field(program: &ProgramIr, field: &miril::model::ModelFieldIr) -> bool {
    field
        .owned_child_ty
        .as_ref()
        .is_some_and(|ty| type_short_name(ty) == "TextDocument")
        && !program.models.iter().any(|m| m.name == "TextDocument")
}

/// A `model!(owned FrameworkModel)` field (`TextDocument`, `NavigationPath<R>`,
/// ...) in the typed pipeline; a module model of that name wins.
fn is_framework_model_field(
    program: &ProgramIr,
    apis: Option<&[&'static mirui_schema::api::ApiDescription]>,
    field: &miril::model::ModelFieldIr,
) -> bool {
    let Some(ty) = field.owned_child_ty.as_ref() else {
        return false;
    };
    let name = type_short_name(ty);
    if program.models.iter().any(|m| m.name == name) {
        return false;
    }
    name == "TextDocument"
        || apis.is_some_and(|apis| apis.iter().any(|d| d.models.iter().any(|m| m.name == name)))
}

fn const_error(name: &syn::Ident, err: CompileError) -> CompileError {
    let detail = match err {
        CompileError::Unsupported { detail } | CompileError::TypeMismatch { detail } => detail,
        CompileError::UndefinedSymbol { name } => format!("undefined symbol `{name}`"),
        other => return other,
    };
    CompileError::Unsupported {
        detail: format!(
            "const `{name}` cannot be evaluated at compile time: {detail}; help: write the value \
             as a literal, or compute it inside the function that uses it"
        ),
    }
}

impl Lowerer {
    /// The archive record of a `#[model(persistence)]` struct: its key,
    /// whether it is a root, and its `#[persist]` fields by stored name.
    fn persist_schema(
        &mut self,
        program: &ProgramIr,
        model: &miril::model::ModelStructIr,
        model_idx: u16,
        field_map: &BTreeMap<String, (u16, ExprTy)>,
        typed: &BTreeSet<&str>,
    ) -> Result<ModelPersistSchema, CompileError> {
        let owned = program.models.iter().any(|owner| {
            owner.fields.iter().any(|field| {
                field
                    .owned_child_ty
                    .as_ref()
                    .is_some_and(|child| model.name == type_short_name(child))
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
            let (slot, form, ty) = if let Some(child) = &field.owned_child_ty {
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
                let len = match &array.len {
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Int(int),
                        ..
                    }) => int.base10_parse::<u32>().ok(),
                    syn::Expr::Path(path) => path
                        .path
                        .get_ident()
                        .and_then(|ident| self.consts.get(&ident.to_string()))
                        .and_then(|value| match value {
                            ConstValue::Scalar(val, _) => Some(val.data),
                            _ => None,
                        }),
                    _ => None,
                }
                .ok_or_else(name)?;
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
    fn emit_typed(&mut self, program: &ProgramIr, base: u16) -> Result<(), CompileError> {
        let Some((tp, apis)) = &self.typed else {
            return Ok(());
        };
        let mut models = crate::codegen::Models {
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
                        match meta.fields.get(name) {
                            // The role lowering keeps an owned document as
                            // its own value, not a model handle.
                            Some((_, ExprTy::Document)) | None => None,
                            Some((index, _)) => Some(*index),
                        }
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
            models.models.insert(
                adt.name.clone(),
                crate::codegen::ModelSlots {
                    selector: meta.slot_index,
                    fields,
                },
            );
        }
        let mut module = crate::new_pipeline::codegen_with_models(tp, apis, &models)?;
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
            .emit_into(&mut self.builder, base)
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
            if let Some(meta) = self.models.get(name) {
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
        for (n, f) in emitted.into_iter().enumerate() {
            self.fn_count += 1;
            self.record_function(
                base + n as u16,
                untracked::FunctionRecord {
                    name: f.name,
                    flags: FunctionFlags(f.flags),
                    arity: 0,
                    locals: 0,
                    max_stack: 0,
                    slots: Some(f.slots),
                    code: f.code,
                },
            );
        }
        self.typed_module = Some(module);
        self.typed_base = base;
        Ok(())
    }

    /// With the typed pipeline, the schema slots of every field of every
    /// model, by `(model, field)`.
    fn typed_model_fields(&self) -> Option<BTreeMap<(String, String), u16>> {
        let (tp, apis) = self.typed.as_ref()?;
        let catalog = mirui_schema::api::SliceCatalog(apis);
        let layout = crate::layout::Layout::new(tp).with_catalog(&catalog);
        let mut out = BTreeMap::new();
        for adt in tp.adts.iter().filter(|a| a.is_model) {
            for f in adt.variants.iter().flat_map(|v| &v.fields) {
                if let Ok(slots) = layout.slots(&f.ty) {
                    let name = f.name.strip_prefix("r#").unwrap_or(&f.name);
                    out.insert((adt.name.clone(), name.to_owned()), slots);
                }
            }
        }
        Some(out)
    }

    /// The descriptor index each animation (by its motion component),
    /// `#[system]` and `#[timer]` gets, by path, with whether it is a
    /// timer: descriptors are added for the animations, then the systems,
    /// then the timers, in program order.
    pub(super) fn expected_scheduled(&self, program: &ProgramIr) -> BTreeMap<String, (u16, bool)> {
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

    /// The index role code calls for the typed function `name` (a model
    /// method when `method`): `None` when the typed pipeline is not in use,
    /// `Some(None)` when role code cannot call it.
    /// The typed function of the `#[system]` `name`, when the typed
    /// pipeline owns its body.
    pub(super) fn typed_system(&self, name: &str) -> Option<u16> {
        let (tp, _) = self.typed.as_ref()?;
        let module = self.typed_module.as_ref()?;
        let index = tp
            .fns
            .iter()
            .position(|f| !f.prelude && f.model.is_none() && f.name == name)?;
        module
            .role_entry(miril::thir::FnId(index as u32))
            .map(|i| self.typed_base + i)
    }

    /// The entry of the `#[compose]` `name`, when the typed pipeline owns it.
    fn typed_compose(&self, name: &str) -> Option<u16> {
        let (tp, _) = self.typed.as_ref()?;
        let module = self.typed_module.as_ref()?;
        let index = tp.fns.iter().position(|f| f.compose && f.name == name)?;
        module
            .function_index(miril::thir::FnId(index as u32))
            .map(|i| self.typed_base + i)
    }

    fn typed_fn(&self, name: &str, method: bool, base: u16) -> Option<Option<u16>> {
        let (Some((tp, _)), Some(module)) = (&self.typed, &self.typed_module) else {
            return None;
        };
        let index = tp
            .fns
            .iter()
            .position(|f| !f.prelude && f.model.is_some() == method && f.name == name)
            .and_then(|i| module.role_entry(miril::thir::FnId(i as u32)));
        Some(index.map(|i| base + i))
    }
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
        | C::ComposeMount(_) => Caps::READ_WORLD.union(Caps::WRITE_WORLD),
    }
}

fn module_of(qualified: &str) -> &str {
    qualified.rsplit_once("::").map_or("", |(module, _)| module)
}

pub fn lower_program(program: &ProgramIr) -> Result<LowerResult, CompileError> {
    lower_program_with_extensions(program, &[])
}

pub fn lower_program_with_extensions(
    program: &ProgramIr,
    extensions: &[&'static ExtensionSchema],
) -> Result<LowerResult, CompileError> {
    reject_generic_helpers(program)?;
    if let Some(number) = &program.wide_number {
        return Err(number.error());
    }
    if let Some((prefix, item)) = program.traits.first() {
        let start = item.ident.span().start();
        return Err(CompileError::Denylist {
            file: format!(
                "{}:{}:{}",
                source_file(program, prefix),
                start.line,
                start.column + 1
            ),
            feature: "trait definition",
            guidance: "traits are compiled by the typed pipeline (`--new-pipeline`)",
        });
    }
    if let Some((prefix, item)) = program.plain_impls.first() {
        let error = miril::module::unsupported_impl(item);
        return Err(CompileError::Parse {
            file: source_file(program, prefix),
            message: error.to_string(),
        }
        .at(error.span(), ""));
    }
    Lowerer::new(extensions).lower_program(program)
}

fn source_file(program: &ProgramIr, prefix: &str) -> String {
    if prefix.is_empty() {
        program.files.first().cloned().unwrap_or_default()
    } else {
        format!("{}.rs", prefix.replace("::", "/"))
    }
}

/// Generic functions and lifetime parameters need the typed pipeline,
/// which monomorphizes them.
fn reject_generic_helpers(program: &ProgramIr) -> Result<(), CompileError> {
    use syn::spanned::Spanned;
    let fns = program
        .helper_fns
        .iter()
        .map(|(prefix, f)| (prefix, &f.sig.generics));
    let structs = program
        .plain_structs
        .iter()
        .map(|(prefix, s)| (prefix, &s.generics));
    let enums = program
        .enums
        .iter()
        .map(|(prefix, e)| (prefix, &e.generics));
    for (prefix, generics) in fns.chain(structs).chain(enums) {
        if generics.params.is_empty() {
            continue;
        }
        let start = generics.params.span().start();
        let file = source_file(program, prefix);
        return Err(CompileError::Denylist {
            file: format!("{file}:{}:{}", start.line, start.column + 1),
            feature: "generic type parameter",
            guidance: "generic functions and types are compiled by the typed pipeline (`--new-pipeline`)",
        });
    }
    Ok(())
}

/// [`lower_program_with_extensions`] with plain functions and constants
/// taken from the typed pipeline.
pub fn lower_program_typed(
    program: &ProgramIr,
    extensions: &[&'static ExtensionSchema],
    typed: Typed<'_>,
) -> Result<LowerResult, CompileError> {
    let mut lowerer = Lowerer::new(extensions);
    lowerer.typed = Some((typed.program.clone(), typed.apis.to_vec()));
    lowerer.lower_program(program)
}

/// Declarations that an installer registers unconditionally.
fn registered_widgets(install: &miril::module::InstallFnIr) -> impl Iterator<Item = String> + '_ {
    install.body.stmts.iter().filter_map(|stmt| {
        let syn::Stmt::Expr(syn::Expr::MethodCall(call), _) = stmt else {
            return None;
        };
        let receiver = matches!(call.receiver.as_ref(), syn::Expr::Path(path) if path.path.is_ident(&install.setup));
        if !receiver || call.method != "with_widget" {
            return None;
        }
        registered_view(call.args.first()?)
    })
}

/// The name in a `ui!(compose Name)` view expression.
fn registered_view(expr: &syn::Expr) -> Option<String> {
    let syn::Expr::Macro(view) = expr else {
        return None;
    };
    if !view.mac.path.is_ident("ui") {
        return None;
    }
    let tokens = miril::niche::strip_compose_keyword(&view.mac.tokens)?;
    syn::parse2::<syn::Ident>(tokens)
        .ok()
        .map(|name| name.to_string())
}
