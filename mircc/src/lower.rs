//! Lowering pass from `miril` [`ProgramIr`] to verified `MRVM` bytecode and
//! `BlueprintOp` streams via [`mirvm::format::ModuleBuilder`].

use std::collections::BTreeMap;

use miril::compose::{ComposeFnIr, ComposeParamKind};
use miril::layout::{Axis, Dependency, Source};
use miril::module::{TimerFnIr, TimerScheduleIr};
use miril::style::{StyleEntryIr, StyleIr, parse_style};
use miril::ui::{EventHandlerIr, UiNodeIr, UiTreeIr, WidgetAttrIr, WidgetNodeIr, parse_ui};
use mirui::types::{Color, Fixed};
use mirui_schema::color::{ColorTokenId, color_token_by_name};
use mirui_schema::event::EventId;
use mirui_schema::extension::{
    EXTENSION_ID_BASE, ExtensionEventDesc, ExtensionPropDesc, ExtensionSchema, ExtensionWidgetDesc,
};
use mirui_schema::prop::{PropId, PropValueKind};
use mirui_schema::schema_abi_fingerprint;
use mirui_schema::widget::WidgetId;
use mirvm::format::{
    BlueprintOp, CapabilityMask, ExportKind, FormatPart, FunctionFlags, ImportKind, Inst,
    ModelFieldSchema, ModuleBuilder, Op, TIMER_MODE_AFTER, TIMER_MODE_EVERY, TIMER_MODE_REPEAT,
    TIMER_MODE_UNTIL, VerifyLimits, pack_timer_schedule, verify_module,
};
use mirvm::val::Val;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    BinOp, Block, Expr, ExprAssign, ExprBinary, ExprCall, ExprClosure, ExprIf, ExprLit, ExprMacro,
    ExprMatch, ExprMethodCall, ExprPath, ExprUnary, FieldValue, FnArg, Lit, Local, Pat, ReturnType,
    Stmt, Token, Type, UnOp,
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
}

#[derive(Clone, Debug)]
pub struct CompiledSummary {
    pub module_name: String,
    pub schema_abi_fingerprint: u64,
    pub capabilities: CapabilityMask,
    pub source_files: Vec<String>,
    pub models: Vec<CompiledModelInfo>,
    pub composes: Vec<CompiledComposeInfo>,
    pub function_count: usize,
    pub blueprint_count: usize,
    pub mrvm_bytes_len: usize,
}

pub struct LowerResult {
    pub mrvm_bytes: Vec<u8>,
    pub summary: CompiledSummary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExprTy {
    Unit,
    Bool,
    I32,
    U32,
    Fixed,
    Color,
    ColorToken,
    Dimension,
    Enum(u16),
    Str,
    Entity,
    Option,
    Result,
    Signal,
    Unknown,
}

#[derive(Clone)]
struct EnumMeta {
    type_id: u16,
    has_payloads: bool,
    variants: BTreeMap<String, (u32, Option<ExprTy>)>,
}

#[derive(Clone)]
enum ConstValue {
    Scalar(Val, ExprTy),
    Str(String),
    Array(Vec<ConstValue>),
    StylePreset(Box<StyleIr>),
}

struct ModelMeta {
    slot_index: u8,
    fields: BTreeMap<String, (u16, ExprTy)>,
    methods: BTreeMap<String, (u16, bool, ExprTy)>, // (fn_idx, mut_self, ret_ty)
}

#[derive(Clone, Copy)]
struct FnMeta {
    fn_idx: u16,
    ret_ty: ExprTy,
}

struct Lowerer {
    builder: ModuleBuilder,
    capabilities: CapabilityMask,
    extensions: Vec<&'static ExtensionSchema>,
    consts: BTreeMap<String, ConstValue>,
    enums: BTreeMap<String, EnumMeta>,
    models: BTreeMap<String, ModelMeta>,
    host_model_imports: BTreeMap<String, u16>,
    host_compose_imports: BTreeMap<String, u16>,
    module_compose_imports: BTreeMap<(String, String), u16>,
    use_compose_aliases: BTreeMap<String, (String, String)>,
    fns: BTreeMap<String, FnMeta>,
    composes_by_name: BTreeMap<String, ComposeFnIr>,
    compiled_models: Vec<CompiledModelInfo>,
    compiled_composes: Vec<CompiledComposeInfo>,
    synth_counter: u32,
    bp_count: usize,
    fn_count: usize,
}

impl Lowerer {
    fn new(extensions: &[&'static ExtensionSchema]) -> Self {
        Self {
            builder: ModuleBuilder::new(),
            capabilities: CapabilityMask::NONE,
            extensions: extensions.to_vec(),
            consts: BTreeMap::new(),
            enums: BTreeMap::new(),
            models: BTreeMap::new(),
            host_model_imports: BTreeMap::new(),
            host_compose_imports: BTreeMap::new(),
            module_compose_imports: BTreeMap::new(),
            use_compose_aliases: BTreeMap::new(),
            fns: BTreeMap::new(),
            composes_by_name: BTreeMap::new(),
            compiled_models: Vec::new(),
            compiled_composes: Vec::new(),
            synth_counter: 0,
            bp_count: 0,
            fn_count: 0,
        }
    }

    fn find_ext_widget(&self, name: &str) -> Option<(u16, &'static ExtensionWidgetDesc)> {
        for ext in &self.extensions {
            if let Some(w) = ext.widgets.iter().find(|w| w.name == name) {
                return Some((EXTENSION_ID_BASE.wrapping_add(w.local_id), w));
            }
        }
        None
    }

    fn find_ext_prop(
        widget: &'static ExtensionWidgetDesc,
        attr_name: &str,
    ) -> Option<(u16, &'static ExtensionPropDesc)> {
        widget
            .props
            .iter()
            .find(|p| p.attr_name == attr_name)
            .map(|p| (EXTENSION_ID_BASE.wrapping_add(p.local_id), p))
    }

    fn find_ext_event(
        widget: &'static ExtensionWidgetDesc,
        ev_name: &str,
    ) -> Option<(u16, &'static ExtensionEventDesc)> {
        widget
            .events
            .iter()
            .find(|e| e.name == ev_name)
            .map(|e| (EXTENSION_ID_BASE.wrapping_add(e.local_id), e))
    }

    fn next_synth_name(&mut self, prefix: &str) -> String {
        let id = self.synth_counter;
        self.synth_counter += 1;
        format!("__mirvm_{prefix}_{id}")
    }

    fn lower_program(mut self, program: &ProgramIr) -> Result<LowerResult, CompileError> {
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

        // 2. Evaluate consts (including `style! { ... }` presets & const arrays)
        for (prefix, item_const) in &program.consts {
            if let Ok(val) = self.eval_const_expr(&item_const.expr) {
                let name = item_const.ident.to_string();
                if !prefix.is_empty() {
                    self.consts.insert(format!("{prefix}::{name}"), val.clone());
                }
                self.consts.insert(name, val);
            }
        }

        // 3. Register local #[model] structs & extract defaults from `fn new()` if present
        let mut new_defaults: BTreeMap<String, BTreeMap<String, Val>> = BTreeMap::new();
        for imp in &program.model_impls {
            let model_name = type_short_name(&imp.self_ty);
            for method in &imp.methods {
                if method.name == "new"
                    && let Some(map) = self.extract_struct_lit_defaults(&method.body)
                {
                    new_defaults.insert(model_name.clone(), map);
                }
            }
        }

        for (slot_idx, model) in program.models.iter().enumerate() {
            self.capabilities = self.capabilities.union(CapabilityMask::MODELS);
            let mname = model.name.to_string();
            let defaults_override = new_defaults.get(&mname);
            let mut schema_fields: Vec<(&str, u16, Val)> = Vec::new();
            let mut field_names_owned: Vec<String> = Vec::new();
            let mut field_map = BTreeMap::new();
            let mut field_infos = Vec::new();

            for (fidx, field) in model.fields.iter().enumerate() {
                let fname = field.name.to_string();
                let ty_name = type_short_name(&field.ty);
                let expr_ty = self.resolve_expr_ty(&ty_name);
                if expr_ty == ExprTy::Unknown {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "unsupported model field `{mname}.{fname}: {ty_name}` (use bool/i32/u32/Fixed/Color/ColorToken/Dimension/Enum/Option/Signal, or format_args! with bounded Text)"
                        ),
                    });
                }
                field_map.insert(fname.clone(), (fidx as u16, expr_ty));
                field_infos.push(CompiledModelFieldInfo {
                    name: fname.clone(),
                    ty_name,
                    observed: field.observed,
                    export_skipped: field.export_skipped,
                });
                field_names_owned.push(fname);
            }
            for (i, field) in model.fields.iter().enumerate() {
                let mut flags = 0u16;
                if field.observed {
                    flags |= ModelFieldSchema::FLAG_OBSERVED;
                }
                if field.export_skipped {
                    flags |= ModelFieldSchema::FLAG_EXPORT_SKIPPED;
                }
                let fname = &field_names_owned[i];
                let expr_ty = field_map[fname].1;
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
                schema_fields.push((fname.as_str(), flags, default_val));
            }
            let model_idx = self
                .builder
                .add_model(&mname, model.exported, &schema_fields);
            if model.exported {
                self.builder.add_export(
                    ExportKind::Model,
                    &mname,
                    model_idx,
                    fnv1a64(mname.as_bytes()),
                );
            }
            self.models.insert(
                mname.clone(),
                ModelMeta {
                    slot_index: slot_idx as u8,
                    fields: field_map,
                    methods: BTreeMap::new(),
                },
            );
            self.compiled_models.push(CompiledModelInfo {
                name: mname,
                exported: model.exported,
                fields: field_infos,
                methods: Vec::new(),
            });
        }

        // 4. Pre-register helper function slots so forward/cross-file calls resolve cleanly
        // First collect helper fn indices (we'll compile in two passes: register then emit).
        let mut pending_helpers: Vec<(String, String, syn::ItemFn)> = Vec::new();
        for (prefix, func) in &program.helper_fns {
            let short = func.sig.ident.to_string();
            let full = if prefix.is_empty() {
                short.clone()
            } else {
                format!("{prefix}::{short}")
            };
            pending_helpers.push((short, full, func.clone()));
        }

        // Compile helper functions
        for (short, full, func) in pending_helpers {
            let ret_ty = self.resolve_return_ty(&func.sig.output);
            let fn_idx = self.compile_plain_fn(&full, &func, ret_ty)?;
            self.fns.insert(full.clone(), FnMeta { fn_idx, ret_ty });
            self.fns.entry(short).or_insert(FnMeta { fn_idx, ret_ty });
        }

        // 5. Compile #[model] impl methods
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
                let fn_idx =
                    self.compile_model_method(&mname, slot_index, &full_name, method, ret_ty)?;
                if let Some(meta) = self.models.get_mut(&mname) {
                    meta.methods
                        .insert(method_name.clone(), (fn_idx, method.mut_self, ret_ty));
                }
                if let Some(info) = self.compiled_models.iter_mut().find(|m| m.name == mname) {
                    info.methods.push(CompiledMethodInfo {
                        name: method_name.clone(),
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

        // 6. Store compose IRs for local inlining, then compile each #[compose]
        for (prefix, compose) in &program.composes {
            let short = compose.name.to_string();
            if !prefix.is_empty() {
                self.composes_by_name
                    .insert(format!("{prefix}::{short}"), compose.clone());
            }
            self.composes_by_name.insert(short, compose.clone());
        }

        for (prefix, compose) in &program.composes {
            self.capabilities = self.capabilities.union(CapabilityMask::UI_TREE);
            let name = compose.name.to_string();
            let export_name = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}::{name}")
            };
            let fn_idx = self.compile_compose_fn(&export_name, compose)?;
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

        // 7. Lower `#[timer(...)]` functions and export their packed schedules
        for (prefix, timer) in &program.timers {
            let short = timer.name.to_string();
            let export_name = if prefix.is_empty() {
                short
            } else {
                format!("{prefix}::{short}")
            };
            let (fn_idx, packed_schedule) = self.lower_timer_fn(&export_name, timer)?;
            self.builder
                .add_export(ExportKind::Timer, &export_name, fn_idx, packed_schedule);
        }

        self.builder.set_capabilities(self.capabilities);
        let mrvm_bytes = self.builder.encode();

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
            function_count: self.fn_count,
            blueprint_count: self.bp_count,
            mrvm_bytes_len: mrvm_bytes.len(),
        };

        Ok(LowerResult {
            mrvm_bytes,
            summary,
        })
    }

    fn add_function_checked(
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

    fn add_blueprint_checked(&mut self, ops: Vec<BlueprintOp>) -> u16 {
        self.bp_count += 1;
        self.builder.add_blueprint(ops)
    }

    fn resolve_expr_ty(&self, ty_name: &str) -> ExprTy {
        match ty_name {
            "()" | "" => ExprTy::Unit,
            "bool" => ExprTy::Bool,
            "i8" | "i16" | "i32" | "isize" => ExprTy::I32,
            "u8" | "u16" | "u32" | "usize" => ExprTy::U32,
            "Fixed" => ExprTy::Fixed,
            "Color" => ExprTy::Color,
            "ColorToken" => ExprTy::ColorToken,
            "Dimension" => ExprTy::Dimension,
            "str" | "&str" | "String" => ExprTy::Str,
            "Entity" => ExprTy::Entity,
            "Option" => ExprTy::Option,
            "Result" => ExprTy::Result,
            "Signal" => ExprTy::Signal,
            other => {
                if let Some(meta) = self.enums.get(other) {
                    ExprTy::Enum(meta.type_id)
                } else {
                    ExprTy::Unknown
                }
            }
        }
    }

    fn resolve_return_ty(&self, ret: &ReturnType) -> ExprTy {
        self.resolve_expr_ty(&return_type_short_name(ret))
    }

    fn extract_struct_lit_defaults(&mut self, block: &Block) -> Option<BTreeMap<String, Val>> {
        let last = block.stmts.last()?;
        let expr = match last {
            Stmt::Expr(e, _) => e,
            _ => return None,
        };
        let Expr::Struct(struct_expr) = expr else {
            return None;
        };
        let mut map = BTreeMap::new();
        for FieldValue { member, expr, .. } in &struct_expr.fields {
            let syn::Member::Named(ident) = member else {
                continue;
            };
            if let Some(val) = self.eval_model_default_val(expr) {
                map.insert(ident.to_string(), val);
            }
        }
        Some(map)
    }

    fn eval_model_default_val(&mut self, expr: &Expr) -> Option<Val> {
        let e = unwrap_expr_wrappers(expr);
        if let Ok(c) = self.eval_const_expr(e) {
            return match c {
                ConstValue::Scalar(val, _) => Some(val),
                ConstValue::Str(s) => {
                    let sidx = self.builder.add_str(&s);
                    Some(Val::const_str(sidx))
                }
                _ => None,
            };
        }
        // Handle `String::new()`, `String::from("...")`, `"..." .to_string()` / `.into()` / `.to_owned()`,
        // `Some(...)`, `Ok(...)`, `Err(...)`, and payload enum `MyEnum::Var(...)` in `Model::new()`!
        match e {
            Expr::Call(call) => {
                let Expr::Path(p) = call.func.as_ref() else {
                    return None;
                };
                let name = path_to_string(&p.path);
                if (name == "String::new" || name.ends_with("::String::new"))
                    && call.args.is_empty()
                {
                    let sidx = self.builder.add_str("");
                    return Some(Val::const_str(sidx));
                }
                if (name == "String::from" || name.ends_with("::String::from"))
                    && call.args.len() == 1
                {
                    return self.eval_model_default_val(&call.args[0]);
                }
                if (name == "Some"
                    || name == "Option::Some"
                    || name == "Ok"
                    || name == "Result::Ok")
                    && call.args.len() == 1
                {
                    return self.eval_model_default_val(&call.args[0]);
                }
                if (name == "Err" || name == "Result::Err") && call.args.len() == 1 {
                    return self
                        .eval_model_default_val(&call.args[0])
                        .map(Val::wrap_err);
                }
                if let Some((ty, var)) = name.rsplit_once("::")
                    && let Some(&(disc, Some(_))) =
                        self.enums.get(ty).and_then(|m| m.variants.get(var))
                    && call.args.len() == 1
                {
                    let inner = self.eval_model_default_val(&call.args[0])?;
                    return Val::enum_payload(disc as u16, inner).ok();
                }
                None
            }
            Expr::MethodCall(mc)
                if mc.args.is_empty()
                    && matches!(
                        mc.method.to_string().as_str(),
                        "to_string" | "to_owned" | "into"
                    ) =>
            {
                self.eval_model_default_val(&mc.receiver)
            }
            _ => None,
        }
    }

    fn eval_const_expr(&self, expr: &Expr) -> Result<ConstValue, CompileError> {
        match expr {
            Expr::Lit(ExprLit { lit, .. }) => match lit {
                Lit::Int(i) => {
                    let v = i
                        .base10_parse::<i32>()
                        .map_err(|e| CompileError::Unsupported {
                            detail: e.to_string(),
                        })?;
                    Ok(ConstValue::Scalar(Val::i32(v), ExprTy::I32))
                }
                Lit::Float(f) => {
                    let v = f
                        .base10_parse::<f32>()
                        .map_err(|e| CompileError::Unsupported {
                            detail: e.to_string(),
                        })?;
                    Ok(ConstValue::Scalar(
                        Val::fixed(Fixed::from_f32(v)),
                        ExprTy::Fixed,
                    ))
                }
                Lit::Bool(b) => Ok(ConstValue::Scalar(Val::bool(b.value), ExprTy::Bool)),
                Lit::Str(s) => Ok(ConstValue::Str(s.value())),
                _ => Err(CompileError::Unsupported {
                    detail: "unsupported literal in const".into(),
                }),
            },
            Expr::Unary(ExprUnary {
                op: UnOp::Neg(_),
                expr,
                ..
            }) => match self.eval_const_expr(expr)? {
                ConstValue::Scalar(v, ExprTy::I32) => {
                    let n = v.as_i32().unwrap_or(0);
                    Ok(ConstValue::Scalar(Val::i32(-n), ExprTy::I32))
                }
                ConstValue::Scalar(v, ExprTy::Fixed) => {
                    let n = v.as_fixed().unwrap_or(Fixed::ZERO);
                    Ok(ConstValue::Scalar(Val::fixed(-n), ExprTy::Fixed))
                }
                _ => Err(CompileError::Unsupported {
                    detail: "unsupported unary negation in const".into(),
                }),
            },
            Expr::Path(p) => self.eval_const_path(p),
            Expr::Call(call) => self.eval_const_call(call),
            Expr::Array(arr) => {
                let mut items = Vec::with_capacity(arr.elems.len());
                for elem in &arr.elems {
                    items.push(self.eval_const_expr(elem)?);
                }
                Ok(ConstValue::Array(items))
            }
            Expr::Macro(ExprMacro { mac, .. }) => {
                if mac.path.is_ident("style") {
                    let ir = parse_style(mac.tokens.clone()).map_err(|e| CompileError::Parse {
                        file: "style!".into(),
                        message: e.to_string(),
                    })?;
                    Ok(ConstValue::StylePreset(Box::new(ir)))
                } else {
                    Err(CompileError::Unsupported {
                        detail: "unsupported macro in const".into(),
                    })
                }
            }
            Expr::Paren(p) => self.eval_const_expr(&p.expr),
            Expr::Group(g) => self.eval_const_expr(&g.expr),
            _ => Err(CompileError::Unsupported {
                detail: "non-constant expression".into(),
            }),
        }
    }

    fn eval_const_path(&self, path: &ExprPath) -> Result<ConstValue, CompileError> {
        let joined = path_to_string(&path.path);
        if joined == "None" || joined == "Option::None" || joined.ends_with("::Option::None") {
            return Ok(ConstValue::Scalar(Val::NONE, ExprTy::Option));
        }
        if let Some(c) = self.consts.get(&joined) {
            return Ok(c.clone());
        }
        if let Some((ty, var)) = joined.rsplit_once("::") {
            if ty.ends_with("ColorToken")
                && let Some(tok) = color_token_by_name(var)
            {
                return Ok(ConstValue::Scalar(
                    Val::builtin_color_token(tok),
                    ExprTy::ColorToken,
                ));
            }
            if ty.ends_with("Fixed") {
                match var {
                    "ZERO" => {
                        return Ok(ConstValue::Scalar(Val::fixed(Fixed::ZERO), ExprTy::Fixed));
                    }
                    "ONE" => return Ok(ConstValue::Scalar(Val::fixed(Fixed::ONE), ExprTy::Fixed)),
                    _ => {}
                }
            }
            if ty.ends_with("Dimension") {
                match var {
                    "AUTO" => {
                        return Ok(ConstValue::Scalar(Val::dimension_auto(), ExprTy::Dimension));
                    }
                    "ZERO" => {
                        return Ok(ConstValue::Scalar(
                            Val::dimension_px_fixed(Fixed::ZERO),
                            ExprTy::Dimension,
                        ));
                    }
                    _ => {}
                }
            }
            if let Some(meta) = self.enums.get(ty)
                && let Some(&(disc, None)) = meta.variants.get(var)
            {
                let val = if meta.has_payloads {
                    Val::enum_payload(disc as u16, Val::UNIT).expect("unit payload")
                } else {
                    Val::enum_val(meta.type_id, disc)
                };
                return Ok(ConstValue::Scalar(val, ExprTy::Enum(meta.type_id)));
            }
        }
        Err(CompileError::UndefinedSymbol { name: joined })
    }

    fn eval_const_call(&self, call: &ExprCall) -> Result<ConstValue, CompileError> {
        let Expr::Path(func_path) = call.func.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "non-path call in const".into(),
            });
        };
        let name = path_to_string(&func_path.path);
        let args: Vec<ConstValue> = call
            .args
            .iter()
            .map(|a| self.eval_const_expr(a))
            .collect::<Result<_, _>>()?;
        let as_i32 = |c: &ConstValue| -> Result<i32, CompileError> {
            match c {
                ConstValue::Scalar(v, ExprTy::I32) => {
                    v.as_i32().map_err(|_| CompileError::TypeMismatch {
                        detail: "expected i32".into(),
                    })
                }
                ConstValue::Scalar(v, ExprTy::U32) => Ok(v.as_u32().unwrap_or(0) as i32),
                _ => Err(CompileError::TypeMismatch {
                    detail: "expected integer".into(),
                }),
            }
        };
        let as_fixed = |c: &ConstValue| -> Result<Fixed, CompileError> {
            match c {
                ConstValue::Scalar(v, ExprTy::Fixed) => Ok(v.as_fixed().unwrap_or(Fixed::ZERO)),
                ConstValue::Scalar(v, ExprTy::I32) => Ok(Fixed::from_int(v.as_i32().unwrap_or(0))),
                _ => Err(CompileError::TypeMismatch {
                    detail: "expected Fixed".into(),
                }),
            }
        };

        if name.ends_with("Fixed::from_int") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(Fixed::from_int(as_i32(&args[0])?)),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Fixed::from_f32") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::fixed(as_fixed(&args[0])?),
                ExprTy::Fixed,
            ));
        }
        if name.ends_with("Dimension::px") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::dimension_px_fixed(as_fixed(&args[0])?),
                ExprTy::Dimension,
            ));
        }
        if name.ends_with("Dimension::percent") && args.len() == 1 {
            return Ok(ConstValue::Scalar(
                Val::dimension_percent(as_fixed(&args[0])?),
                ExprTy::Dimension,
            ));
        }
        if name.ends_with("Color::rgba") && args.len() == 4 {
            let c = Color::rgba(
                as_i32(&args[0])? as u8,
                as_i32(&args[1])? as u8,
                as_i32(&args[2])? as u8,
                as_i32(&args[3])? as u8,
            );
            return Ok(ConstValue::Scalar(Val::color(c), ExprTy::Color));
        }
        if name.ends_with("Color::rgb") && args.len() == 3 {
            let c = Color::rgb(
                as_i32(&args[0])? as u8,
                as_i32(&args[1])? as u8,
                as_i32(&args[2])? as u8,
            );
            return Ok(ConstValue::Scalar(Val::color(c), ExprTy::Color));
        }
        if name.ends_with("Color::hex") && args.len() == 1 {
            let h = as_i32(&args[0])? as u32;
            let c = Color::rgb(
                ((h >> 16) & 0xff) as u8,
                ((h >> 8) & 0xff) as u8,
                (h & 0xff) as u8,
            );
            return Ok(ConstValue::Scalar(Val::color(c), ExprTy::Color));
        }
        Err(CompileError::Unsupported {
            detail: format!("unsupported const call `{name}`"),
        })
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

    fn ensure_host_compose_import(&mut self, compose_name: &str) -> u16 {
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

    fn ensure_module_compose_import(&mut self, namespace: &str, compose_name: &str) -> u16 {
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
            let ty_name = type_short_name(&pt.ty);
            let ty = fc.lowerer.resolve_expr_ty(&ty_name);
            fc.alloc_local(pi.ident.to_string(), ty)?;
            arity += 1;
        }
        fc.compile_block_value(&func.block)?;
        if ret_ty == ExprTy::Unit {
            fc.emit(Inst::op(Op::Return));
        } else {
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(full_name, FunctionFlags::NONE, arity, locals, 32, code))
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
        fc.compile_block_value(&method.body)?;
        if method.mut_self {
            fc.emit(Inst::new(Op::ModelCommit, slot_index, 0));
        }
        if ret_ty == ExprTy::Unit {
            fc.emit(Inst::op(Op::Return));
        } else {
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

    fn compile_compose_fn(
        &mut self,
        export_name: &str,
        compose: &ComposeFnIr,
    ) -> Result<u16, CompileError> {
        // Bind parameter names -> model/host/plain env
        let mut env = ComposeEnv::default();
        for param in &compose.params {
            let pname = param.name.to_string();
            match &param.kind {
                ComposeParamKind::ModelRead(ty) | ComposeParamKind::ModelMut(ty) => {
                    let mname = type_short_name(ty);
                    if self.models.contains_key(&mname) {
                        env.model_params.insert(pname, ModelBinding::Local(mname));
                    } else {
                        let imp_idx = self.ensure_host_model_import(&mname);
                        env.model_params
                            .insert(pname, ModelBinding::Host(mname, imp_idx));
                    }
                }
                ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty) => {
                    let ty_name = type_short_name(ty);
                    env.plain_params
                        .push((pname, self.resolve_expr_ty(&ty_name)));
                }
                _ => {}
            }
        }

        // Collect optional prologue `let name = expr;` bindings (e.g. `let count = Signal::new(0);`)
        // written before `ui! { ... }` inside the compose body.
        let arity = (1 + env.plain_params.len()) as u8;
        let mut prologue_stmts: Vec<(String, Expr)> = Vec::new();
        for stmt in &compose.body.stmts {
            match stmt {
                Stmt::Local(local) => {
                    let Some(init) = &local.init else {
                        return Err(CompileError::Unsupported {
                            detail: "`let` binding in `#[compose]` requires an initializer".into(),
                        });
                    };
                    let ident_name = match &local.pat {
                        Pat::Ident(pi) => pi.ident.to_string(),
                        Pat::Type(pt) => match pt.pat.as_ref() {
                            Pat::Ident(pi) => pi.ident.to_string(),
                            _ => {
                                return Err(CompileError::Unsupported {
                                    detail: "unsupported `let` pattern in `#[compose]` prologue"
                                        .into(),
                                });
                            }
                        },
                        _ => {
                            return Err(CompileError::Unsupported {
                                detail: "unsupported `let` pattern in `#[compose]` prologue".into(),
                            });
                        }
                    };
                    prologue_stmts.push((ident_name, (*init.expr).clone()));
                }
                Stmt::Macro(m) if m.mac.path.is_ident("ui") => break,
                _ => {}
            }
        }

        // Compile compose prologue in entry function:
        // local 0 = parent Entity, locals 1..arity = plain params, locals arity.. = prologue locals.
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Entity);
        fc.compose_env = Some(env.clone());
        fc.alloc_local("__parent".into(), ExprTy::Entity)?;
        for (pname, pty) in &env.plain_params {
            fc.alloc_local(pname.clone(), *pty)?;
        }
        let mut new_plain_params = env.plain_params.clone();
        for (lname, init_expr) in &prologue_stmts {
            if new_plain_params.len() >= 8 {
                return Err(CompileError::Unsupported {
                    detail: "`#[compose]` supports at most 8 combined plain parameters and prologue bindings".into(),
                });
            }
            let init_ty = fc.compile_expr(init_expr)?;
            let slot = fc.alloc_local(lname.clone(), init_ty)?;
            fc.emit(Inst::new(Op::StoreLocal, slot, 0));
            new_plain_params.push((lname.clone(), init_ty));
        }
        let fwd_count = new_plain_params.len() as u8;
        let prologue_locals = fc.local_count();
        let mut code = fc.finish();
        env.plain_params = new_plain_params;

        // Find `ui! { ... }` inside compose body
        let ui_tree =
            find_ui_macro_in_block(&compose.body)?.ok_or_else(|| CompileError::Unsupported {
                detail: format!(
                    "`#[compose] fn {export_name}` must contain a `ui! {{ ... }}` block"
                ),
            })?;

        let mut ops = Vec::new();
        self.lower_ui_nodes(&ui_tree.nodes, &env, &mut ops)?;
        ops.push(BlueprintOp::End);
        let bp_idx = self.add_blueprint_checked(ops);

        code.push(Inst::new(Op::LoadLocal, 0, 0));
        code.push(Inst::new(Op::MountBlueprint, fwd_count, bp_idx));
        code.push(Inst::op(Op::ReturnVal));
        Ok(self.add_function_checked(
            export_name,
            FunctionFlags::COMPOSE,
            arity,
            prologue_locals.max(arity),
            16,
            code,
        ))
    }

    fn lower_timer_fn(
        &mut self,
        export_name: &str,
        timer: &TimerFnIr,
    ) -> Result<(u16, u64), CompileError> {
        let eval_u32 = |expr: &Expr| -> Result<u32, CompileError> {
            match self.eval_const_expr(expr)? {
                ConstValue::Scalar(v, _) => Ok(v.as_i32().unwrap_or(0).max(0) as u32),
                _ => Err(CompileError::Unsupported {
                    detail: "`#[timer]` schedule argument must be a constant integer".into(),
                }),
            }
        };
        let packed = match &timer.schedule {
            TimerScheduleIr::After(ms) => pack_timer_schedule(TIMER_MODE_AFTER, 0, eval_u32(ms)?),
            TimerScheduleIr::Every(ms) => pack_timer_schedule(TIMER_MODE_EVERY, 0, eval_u32(ms)?),
            TimerScheduleIr::Repeat { count, period } => {
                pack_timer_schedule(TIMER_MODE_REPEAT, eval_u32(count)?, eval_u32(period)?)
            }
            TimerScheduleIr::Until { deadline, period } => {
                pack_timer_schedule(TIMER_MODE_UNTIL, eval_u32(deadline)?, eval_u32(period)?)
            }
        };

        let mut env = ComposeEnv::default();
        for param in &timer.params {
            let pname = param.name.to_string();
            match &param.kind {
                ComposeParamKind::ModelRead(ty) | ComposeParamKind::ModelMut(ty) => {
                    let mname = type_short_name(ty);
                    if self.models.contains_key(&mname) {
                        env.model_params.insert(pname, ModelBinding::Local(mname));
                    } else {
                        let imp_idx = self.ensure_host_model_import(&mname);
                        env.model_params
                            .insert(pname, ModelBinding::Host(mname, imp_idx));
                    }
                }
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "unsupported parameter `{pname}` on `#[timer]` function `{export_name}` (only `model!(...)` parameters are supported)"
                        ),
                    });
                }
            }
        }

        let mut fc = FnCompiler::new(self, None, false, ExprTy::Unit);
        fc.compose_env = Some(env);
        fc.compile_block_value(&timer.body)?;
        fc.emit(Inst::op(Op::Return));
        let locals = fc.local_count();
        let code = fc.finish();
        let fn_idx =
            self.add_function_checked(export_name, FunctionFlags::NONE, 0, locals, 32, code);
        Ok((fn_idx, packed))
    }

    fn lower_ui_nodes(
        &mut self,
        nodes: &[UiNodeIr],
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        for node in nodes {
            match node {
                UiNodeIr::Widget(w) => self.lower_widget_node(w, env, ops)?,
                UiNodeIr::Compose(call) => {
                    let fname = call.function.to_string();
                    if let Some(target_compose) = self.composes_by_name.get(&fname).cloned() {
                        // Inline local compose blueprint with bound model/const env
                        let mut sub_env = env.clone();
                        for (param, arg_expr) in target_compose.params.iter().zip(call.args.iter())
                        {
                            let pname = param.name.to_string();
                            if let Expr::Path(p) = arg_expr {
                                let arg_name = path_to_string(&p.path);
                                if let Some(binding) = env.model_params.get(&arg_name).cloned() {
                                    sub_env.model_params.insert(pname, binding);
                                    continue;
                                }
                            }
                            if let Ok(val) = self.eval_const_expr(arg_expr) {
                                sub_env.const_overrides.insert(pname, val);
                            }
                        }
                        for child in &call.children {
                            if let UiNodeIr::Niche(n) = child
                                && !n.is_declaration
                            {
                                sub_env
                                    .niche_overrides
                                    .insert(n.name.to_string(), n.body.clone());
                            }
                        }
                        if let Some(sub_tree) = find_ui_macro_in_block(&target_compose.body)? {
                            self.lower_ui_nodes(&sub_tree.nodes, &sub_env, ops)?;
                        }
                    } else {
                        if !call.children.is_empty() {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "cross-module compose `{fname}` does not support slot/child blocks"
                                ),
                            });
                        }
                        if call.args.len() > 4 {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "cross-module compose `{fname}` supports at most 4 arguments"
                                ),
                            });
                        }
                        let imp_idx = if let Some((ns, export_name)) =
                            self.use_compose_aliases.get(&fname).cloned()
                        {
                            self.ensure_module_compose_import(&ns, &export_name)
                        } else {
                            self.ensure_host_compose_import(&fname)
                        };
                        let mut arg_fns = [0u16; 4];
                        for (i, arg_expr) in call.args.iter().enumerate() {
                            arg_fns[i] = self.compile_expr_fn(
                                &format!("{fname}_arg_{i}"),
                                arg_expr,
                                env,
                                ExprTy::Unknown,
                                None,
                            )?;
                        }
                        ops.push(BlueprintOp::MountHostCompose {
                            import_idx: imp_idx,
                            arg_count: call.args.len() as u8,
                            arg_fns,
                        });
                    }
                }
                UiNodeIr::Walk(walk) => {
                    let var_name = walk.variable.to_string();
                    if !walk.reactive
                        && let Ok(items) = self.eval_walk_iterable(&walk.iterable)
                    {
                        for item in items {
                            let mut sub_env = env.clone();
                            sub_env.const_overrides.insert(var_name.clone(), item);
                            self.lower_ui_nodes(&walk.body, &sub_env, ops)?;
                        }
                    } else {
                        self.lower_reactive_walk(walk, env, ops)?;
                    }
                }
                UiNodeIr::If(if_node) => {
                    self.lower_if_node(if_node, env, ops)?;
                }
                UiNodeIr::Match(m) => {
                    self.lower_match_node(m, env, ops)?;
                }
                UiNodeIr::Niche(n) => {
                    let slot_name = n.name.to_string();
                    if n.is_declaration {
                        if let Some(override_body) = env.niche_overrides.get(&slot_name).cloned() {
                            self.lower_ui_nodes(&override_body, env, ops)?;
                        } else {
                            self.lower_ui_nodes(&n.body, env, ops)?;
                        }
                    } else {
                        self.lower_ui_nodes(&n.body, env, ops)?;
                    }
                }
                UiNodeIr::CodeBlock(_) => {
                    return Err(CompileError::Unsupported {
                        detail: "raw code blocks inside `ui!` are not supported in dynamic modules"
                            .into(),
                    });
                }
            }
        }
        Ok(())
    }

    fn lower_reactive_walk(
        &mut self,
        walk: &miril::ui::WalkNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let Expr::Range(range) = unwrap_expr_wrappers(&walk.iterable) else {
            return Err(CompileError::Unsupported {
                detail: "reactive `walk` requires an integer range `0..count` or `0..=last`".into(),
            });
        };
        if let Some(start) = &range.start {
            let start_val = self
                .eval_const_expr(start)
                .ok()
                .and_then(|c| match c {
                    ConstValue::Scalar(v, _) => v.as_i32().ok(),
                    _ => None,
                })
                .unwrap_or(-1);
            if start_val != 0 {
                return Err(CompileError::Unsupported {
                    detail: "reactive `walk` range must start at `0`".into(),
                });
            }
        }
        let end_expr = range
            .end
            .as_ref()
            .ok_or_else(|| CompileError::Unsupported {
                detail: "reactive `walk` range requires an upper bound".into(),
            })?;
        let count_expr: Expr = match range.limits {
            syn::RangeLimits::HalfOpen(_) => *end_expr.clone(),
            syn::RangeLimits::Closed(_) => syn::parse_quote!((#end_expr) + 1),
        };
        let count_fn_idx =
            self.compile_expr_fn("walk_count", &count_expr, env, ExprTy::I32, None)?;
        let var_arg_idx = env.plain_params.len();
        if var_arg_idx >= 8 {
            return Err(CompileError::Unsupported {
                detail: "reactive `walk` exceeds 8 compose argument slots".into(),
            });
        }
        let mut item_env = env.clone();
        item_env
            .plain_params
            .push((walk.variable.to_string(), ExprTy::I32));
        let mut item_ops = Vec::new();
        self.lower_ui_nodes(&walk.body, &item_env, &mut item_ops)?;
        item_ops.push(BlueprintOp::End);
        let item_bp_idx = self.add_blueprint_checked(item_ops);
        ops.push(BlueprintOp::BindReactiveWalk {
            count_fn_idx,
            item_bp_idx,
            var_arg_idx: var_arg_idx as u8,
        });
        Ok(())
    }

    fn lower_if_node(
        &mut self,
        if_node: &miril::ui::IfNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        // Static constant folding when the branch is not marked reactive and every
        // tested condition up to the matching branch is a compile-time constant.
        if !if_node.reactive {
            let mut all_const = true;
            let mut chosen: Option<&[UiNodeIr]> = None;
            for branch in &if_node.branches {
                match &branch.condition {
                    None => {
                        chosen = Some(&branch.body);
                        break;
                    }
                    Some(cond) => {
                        if let Ok(ConstValue::Scalar(v, ExprTy::Bool)) = self.eval_const_expr(cond)
                        {
                            if v.as_bool().unwrap_or(false) {
                                chosen = Some(&branch.body);
                                break;
                            }
                        } else {
                            all_const = false;
                            break;
                        }
                    }
                }
            }
            if all_const {
                if let Some(body) = chosen {
                    self.lower_ui_nodes(body, env, ops)?;
                }
                return Ok(());
            }
        }

        // Dynamic / reactive `if` chain: lower every branch gated by `PropId::Visible`.
        for (idx, branch) in if_node.branches.iter().enumerate() {
            if branch.body.is_empty() {
                continue;
            }
            let vis_fn = self.compile_if_branch_visible_fn(&if_node.branches, idx, env)?;
            self.lower_conditional_branch(&branch.body, vis_fn, env, ops)?;
        }
        Ok(())
    }

    fn lower_match_node(
        &mut self,
        m: &miril::ui::MatchNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        for (idx, arm) in m.arms.iter().enumerate() {
            if arm.body.is_empty() {
                continue;
            }
            let vis_fn = self.compile_match_arm_visible_fn(m, idx, env)?;
            self.lower_conditional_branch(&arm.body, vis_fn, env, ops)?;
        }
        Ok(())
    }

    fn lower_conditional_branch(
        &mut self,
        body: &[UiNodeIr],
        vis_fn_idx: u16,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if body.len() == 1
            && let UiNodeIr::Widget(w) = &body[0]
        {
            self.lower_widget_node(w, env, ops)?;
            // Attach `Visible` directly to the single root widget before its `PopWidget`
            // so no extra wrapper node perturbs flex layout.
            if matches!(ops.last(), Some(BlueprintOp::PopWidget)) {
                ops.pop();
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: PropId::Visible as u16,
                    fn_idx: vis_fn_idx,
                });
                ops.push(BlueprintOp::PopWidget);
                return Ok(());
            }
        }
        ops.push(BlueprintOp::SpawnWidget {
            widget_id: WidgetId::Column as u16,
        });
        ops.push(BlueprintOp::BindReactiveProp {
            prop_id: PropId::Visible as u16,
            fn_idx: vis_fn_idx,
        });
        self.lower_ui_nodes(body, env, ops)?;
        ops.push(BlueprintOp::PopWidget);
        Ok(())
    }

    fn compile_if_branch_visible_fn(
        &mut self,
        branches: &[miril::ui::BranchIr],
        target_idx: usize,
        env: &ComposeEnv,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(&format!("if_vis_{target_idx}"));
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Bool);
        fc.compose_env = Some(env.clone());
        let mut false_jumps = Vec::new();
        for prev in &branches[..target_idx] {
            if let Some(prev_cond) = &prev.condition {
                fc.compile_expr(prev_cond)?;
                false_jumps.push(fc.emit(Inst::new(Op::JumpIfTrue, 0, 0)));
            } else {
                // An earlier unconditional `else` shadows all later branches.
                false_jumps.push(fc.emit(Inst::new(Op::Jump, 0, 0)));
            }
        }
        if let Some(cond) = &branches[target_idx].condition {
            fc.compile_expr(cond)?;
            fc.emit(Inst::op(Op::ReturnVal));
        } else {
            fc.emit(Inst::op(Op::PushTrue));
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let false_pc = fc.code.len();
        for j in false_jumps {
            fc.patch_jump(j, false_pc);
        }
        fc.emit(Inst::op(Op::PushFalse));
        fc.emit(Inst::op(Op::ReturnVal));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    fn compile_match_arm_visible_fn(
        &mut self,
        m: &miril::ui::MatchNodeIr,
        target_idx: usize,
        env: &ComposeEnv,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(&format!("match_vis_{target_idx}"));
        let mut fc = FnCompiler::new(self, None, false, ExprTy::Bool);
        fc.compose_env = Some(env.clone());
        let scrut_ty = fc.compile_expr(&m.scrutinee)?;
        let scrut_slot = fc.alloc_local("__match_vis_scrut".into(), scrut_ty)?;
        fc.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));

        let mut ret_false_jumps = Vec::new();
        for (j, arm) in m.arms.iter().enumerate().take(target_idx + 1) {
            let mut fail_jumps = Vec::new();
            let is_wildcard = fc.emit_pat_check(scrut_slot, scrut_ty, &arm.pat, &mut fail_jumps)?;
            if j < target_idx {
                // Earlier arm matched -> target arm must be hidden.
                ret_false_jumps.push(fc.emit(Inst::new(Op::Jump, 0, 0)));
                let next_pc = fc.code.len();
                for fj in fail_jumps {
                    fc.patch_jump(fj, next_pc);
                }
                if is_wildcard {
                    break;
                }
            } else {
                // Target arm matched -> visible!
                fc.emit(Inst::op(Op::PushTrue));
                fc.emit(Inst::op(Op::ReturnVal));
                for fj in fail_jumps {
                    ret_false_jumps.push(fj);
                }
            }
        }

        let false_pc = fc.code.len();
        for j in ret_false_jumps {
            fc.patch_jump(j, false_pc);
        }
        fc.emit(Inst::op(Op::PushFalse));
        fc.emit(Inst::op(Op::ReturnVal));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    fn eval_walk_iterable(&self, expr: &Expr) -> Result<Vec<ConstValue>, CompileError> {
        match unwrap_expr_wrappers(expr) {
            Expr::Range(range) => {
                let start = range
                    .start
                    .as_ref()
                    .map(|e| self.eval_const_expr(e))
                    .transpose()?
                    .and_then(|c| match c {
                        ConstValue::Scalar(v, _) => v.as_i32().ok(),
                        _ => None,
                    })
                    .unwrap_or(0);
                let end = range
                    .end
                    .as_ref()
                    .map(|e| self.eval_const_expr(e))
                    .transpose()?
                    .and_then(|c| match c {
                        ConstValue::Scalar(v, _) => v.as_i32().ok(),
                        _ => None,
                    })
                    .ok_or_else(|| CompileError::Unsupported {
                        detail: "walk range requires constant upper bound".into(),
                    })?;
                let iter_end = match range.limits {
                    syn::RangeLimits::Closed(_) => end + 1,
                    syn::RangeLimits::HalfOpen(_) => end,
                };
                Ok((start..iter_end)
                    .map(|i| ConstValue::Scalar(Val::i32(i), ExprTy::I32))
                    .collect())
            }
            _ => match self.eval_const_expr(expr)? {
                ConstValue::Array(items) => Ok(items),
                _ => Err(CompileError::Unsupported {
                    detail: "walk iterable must be a constant range or const array".into(),
                }),
            },
        }
    }

    fn lower_widget_node(
        &mut self,
        node: &WidgetNodeIr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let node_name = node.name.to_string();
        if node.widget_id.is_none()
            && let Some(target_compose) = self.composes_by_name.get(&node_name).cloned()
        {
            let mut sub_env = env.clone();
            for child in &node.children {
                if let UiNodeIr::Niche(n) = child
                    && !n.is_declaration
                {
                    sub_env
                        .niche_overrides
                        .insert(n.name.to_string(), n.body.clone());
                }
            }
            if let Some(sub_tree) = find_ui_macro_in_block(&target_compose.body)? {
                self.lower_ui_nodes(&sub_tree.nodes, &sub_env, ops)?;
            }
            return Ok(());
        }
        let (widget_id_raw, builtin_wid, ext_widget) = if let Some(wid) = node.widget_id {
            (wid as u16, Some(wid), None)
        } else if let Some((ext_id, desc)) = self.find_ext_widget(&node_name) {
            (ext_id, None, Some(desc))
        } else {
            return Err(CompileError::Unsupported {
                detail: format!("unknown widget `{}` in ui! blueprint", node.name),
            });
        };
        ops.push(BlueprintOp::SpawnWidget {
            widget_id: widget_id_raw,
        });

        // 1. Named ID (`id: "name"` or `id: id(name)`)
        if let Some(id_expr) = &node.id
            && let Some(id_str) = extract_str_or_ident(id_expr)
        {
            let str_idx = self.builder.add_str(&id_str);
            ops.push(BlueprintOp::SetNamedId { str_idx });
        }

        // 2. Style preset expansion (`style: CARD`)
        if let Some(preset_attr) = &node.style_preset
            && let Expr::Path(p) = &preset_attr.expr
            && let Some(ConstValue::StylePreset(style_ir)) =
                self.consts.get(&path_to_string(&p.path)).cloned()
        {
            self.lower_style_ir(&style_ir, ops)?;
        }

        // 2b. Style classes (`class: "btn primary"`, `class: ["a", "b"]`, or `class: ${ ... }`)
        if let Some(classes_attr) = &node.classes {
            if classes_attr.reactive {
                let fn_idx =
                    self.compile_expr_fn("class", &classes_attr.expr, env, ExprTy::Str, None)?;
                ops.push(BlueprintOp::BindReactiveProp {
                    prop_id: PropId::Class as u16,
                    fn_idx,
                });
            } else if let Some(raw) = self.eval_class_list_str(&classes_attr.expr, env) {
                let sidx = self.builder.add_str(&raw);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::Class as u16,
                    const_idx: c,
                });
            }
        }

        // 3. Scan explicit `capacity: N` first for bounded text
        let mut text_capacity: u16 = 0;
        for attr in &node.attrs {
            if let WidgetAttrIr::Capacity(cap_expr) = attr
                && let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(cap_expr)
            {
                text_capacity = v.as_i32().unwrap_or(0).clamp(0, u16::MAX as i32) as u16;
            }
        }

        // 4. Widget attributes
        for attr in &node.attrs {
            match attr {
                WidgetAttrIr::Capacity(_) | WidgetAttrIr::PreeditCapacity(_) => {}
                WidgetAttrIr::PrimaryText { expr, reactive } => {
                    if !*reactive && let Some(i18n_key) = extract_localized_key(expr) {
                        let str_idx = self.builder.add_str(&i18n_key);
                        ops.push(BlueprintOp::SetLocalizedText { str_idx });
                    } else if !*reactive && let Some(s) = self.try_eval_str(expr, env) {
                        let str_idx = self.builder.add_str(&s);
                        ops.push(BlueprintOp::SetStaticText {
                            str_idx,
                            capacity: text_capacity,
                        });
                    } else {
                        let fn_idx = self.compile_expr_fn("text", expr, env, ExprTy::Str, None)?;
                        let cap = if text_capacity > 0 { text_capacity } else { 64 };
                        ops.push(BlueprintOp::BindReactiveText {
                            fn_idx,
                            capacity: cap,
                        });
                    }
                }
                WidgetAttrIr::Gap(expr) => {
                    if let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(expr) {
                        let px = v
                            .as_i32()
                            .unwrap_or(0)
                            .clamp(i16::MIN as i32, i16::MAX as i32)
                            as i16;
                        ops.push(BlueprintOp::SetGapPx { gap_px: px });
                    }
                }
                WidgetAttrIr::FrameSingle(expr) => {
                    let val = self.eval_dimension_val(expr)?;
                    let c = self.builder.add_const(val);
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Width as u16,
                        const_idx: c,
                    });
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Height as u16,
                        const_idx: c,
                    });
                }
                WidgetAttrIr::FramePair(w_expr, h_expr) => {
                    let w = self.eval_dimension_val(w_expr)?;
                    let h = self.eval_dimension_val(h_expr)?;
                    let cw = self.builder.add_const(w);
                    let ch = self.builder.add_const(h);
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Width as u16,
                        const_idx: cw,
                    });
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Height as u16,
                        const_idx: ch,
                    });
                }
                WidgetAttrIr::Border(color_expr, width_expr) => {
                    if let Ok(ConstValue::Scalar(cval, _)) = self.eval_const_expr(color_expr) {
                        let cc = self.builder.add_const(cval);
                        ops.push(BlueprintOp::SetConstProp {
                            prop_id: PropId::BorderColor as u16,
                            const_idx: cc,
                        });
                    }
                    if let Ok(ConstValue::Scalar(wval, _)) = self.eval_const_expr(width_expr) {
                        let fixed = match wval.as_fixed() {
                            Ok(f) => f,
                            Err(_) => Fixed::from_int(wval.as_i32().unwrap_or(1)),
                        };
                        let wc = self.builder.add_const(Val::fixed(fixed));
                        ops.push(BlueprintOp::SetConstProp {
                            prop_id: PropId::BorderWidth as u16,
                            const_idx: wc,
                        });
                    }
                }
                WidgetAttrIr::StyleField {
                    attr_name, expr, ..
                } => {
                    self.lower_static_style_attr(attr_name, expr, env, ops)?;
                }
                WidgetAttrIr::ComponentField {
                    name,
                    expr,
                    reactive,
                } => {
                    let prop_id = match (builtin_wid, name.as_str()) {
                        (Some(WidgetId::Image | WidgetId::Icon), "src") => {
                            Some(PropId::ImageSource)
                        }
                        (Some(WidgetId::Image | WidgetId::Icon), "color") => {
                            Some(PropId::TextColor)
                        }
                        (Some(WidgetId::Slider), "value") => Some(PropId::SliderValue),
                        (Some(WidgetId::ProgressBar), "value") => Some(PropId::ProgressValue),
                        (Some(WidgetId::Switch), "checked" | "on") => Some(PropId::SwitchOn),
                        (Some(WidgetId::Checkbox), "checked") => Some(PropId::CheckboxChecked),
                        (Some(WidgetId::LazyList), "items") => Some(PropId::LazyListItems),
                        (Some(WidgetId::LazyList), "item_extent" | "extent") => {
                            Some(PropId::LazyListExtent)
                        }
                        (Some(WidgetId::PageView), "page") => Some(PropId::Page),
                        (Some(WidgetId::PageView | WidgetId::NavigationStack), "transition") => {
                            Some(PropId::PageTransition)
                        }
                        (Some(WidgetId::Text | WidgetId::Button), "paragraph") => {
                            Some(PropId::Paragraph)
                        }
                        (Some(WidgetId::MirrorOf), "source" | "target") => {
                            Some(PropId::MirrorSource)
                        }
                        (Some(WidgetId::MirrorOf), "fade") => Some(PropId::MirrorFade),
                        (Some(WidgetId::TextInput), "text" | "value") => Some(PropId::TextContent),
                        _ => None,
                    };
                    if let Some(pid) = prop_id {
                        if *reactive {
                            let expected = expected_ty_for_prop(pid);
                            let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                            ops.push(BlueprintOp::BindReactiveProp {
                                prop_id: pid as u16,
                                fn_idx,
                            });
                        } else if pid == PropId::Paragraph {
                            let token = if let Some(s) = self.try_eval_str(expr, env) {
                                s
                            } else if let Some(spec) = self.extract_paragraph_style_spec(expr)? {
                                spec
                            } else {
                                return Err(CompileError::Unsupported {
                                    detail: "unsupported `paragraph` expression in dynamic module"
                                        .into(),
                                });
                            };
                            let sidx = self.builder.add_str(&token);
                            let c = self.builder.add_const(Val::const_str(sidx));
                            ops.push(BlueprintOp::SetConstProp {
                                prop_id: pid as u16,
                                const_idx: c,
                            });
                        } else if pid == PropId::PageTransition {
                            let token = if let Some(s) = self.try_eval_str(expr, env) {
                                s
                            } else if let Some(spec) = self.extract_page_transition_spec(expr)? {
                                spec
                            } else {
                                return Err(CompileError::Unsupported {
                                    detail: "unsupported `transition` expression in dynamic module"
                                        .into(),
                                });
                            };
                            let sidx = self.builder.add_str(&token);
                            let c = self.builder.add_const(Val::const_str(sidx));
                            ops.push(BlueprintOp::SetConstProp {
                                prop_id: pid as u16,
                                const_idx: c,
                            });
                        } else if (pid == PropId::ImageSource
                            || pid == PropId::MirrorSource
                            || pid == PropId::TextContent)
                            && let Some(token) = self.try_eval_str(expr, env)
                        {
                            let sidx = self.builder.add_str(&token);
                            let c = self.builder.add_const(Val::const_str(sidx));
                            ops.push(BlueprintOp::SetConstProp {
                                prop_id: pid as u16,
                                const_idx: c,
                            });
                        } else if let Ok(ConstValue::Scalar(val, _)) = self.eval_const_expr(expr) {
                            let val = coerce_const_for_prop(pid, val);
                            let c = self.builder.add_const(val);
                            ops.push(BlueprintOp::SetConstProp {
                                prop_id: pid as u16,
                                const_idx: c,
                            });
                        } else {
                            let expected = expected_ty_for_prop(pid);
                            let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                            ops.push(BlueprintOp::BindReactiveProp {
                                prop_id: pid as u16,
                                fn_idx,
                            });
                        }
                    } else if let Some(ext) = ext_widget
                        && let Some((ext_prop_id, pdesc)) = Self::find_ext_prop(ext, name)
                    {
                        if *reactive {
                            let expected = expected_ty_for_value_kind(pdesc.value_kind);
                            let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                            ops.push(BlueprintOp::BindReactiveProp {
                                prop_id: ext_prop_id,
                                fn_idx,
                            });
                        } else if pdesc.value_kind == PropValueKind::Str
                            && let Some(s) = self.try_eval_str(expr, env)
                        {
                            let sidx = self.builder.add_str(&s);
                            let c = self.builder.add_const(Val::const_str(sidx));
                            ops.push(BlueprintOp::SetConstProp {
                                prop_id: ext_prop_id,
                                const_idx: c,
                            });
                        } else if let Ok(ConstValue::Scalar(val, _)) =
                            self.eval_const_with_env(expr, env)
                        {
                            let val = coerce_const_for_value_kind(pdesc.value_kind, val);
                            let c = self.builder.add_const(val);
                            ops.push(BlueprintOp::SetConstProp {
                                prop_id: ext_prop_id,
                                const_idx: c,
                            });
                        } else {
                            let expected = expected_ty_for_value_kind(pdesc.value_kind);
                            let fn_idx = self.compile_expr_fn(name, expr, env, expected, None)?;
                            ops.push(BlueprintOp::BindReactiveProp {
                                prop_id: ext_prop_id,
                                fn_idx,
                            });
                        }
                    } else {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "unsupported widget attribute `{name}` on `{}`",
                                node.name
                            ),
                        });
                    }
                }
                WidgetAttrIr::ReactiveProp {
                    attr_name,
                    prop_id,
                    expr,
                    ..
                } => {
                    if let Some(pid) = prop_id {
                        if *pid == PropId::TextContent {
                            let fn_idx =
                                self.compile_expr_fn(attr_name, expr, env, ExprTy::Str, None)?;
                            let cap = if text_capacity > 0 { text_capacity } else { 64 };
                            ops.push(BlueprintOp::BindReactiveText {
                                fn_idx,
                                capacity: cap,
                            });
                        } else {
                            let expected = expected_ty_for_prop(*pid);
                            let fn_idx =
                                self.compile_expr_fn(attr_name, expr, env, expected, None)?;
                            ops.push(BlueprintOp::BindReactiveProp {
                                prop_id: *pid as u16,
                                fn_idx,
                            });
                        }
                    }
                }
                WidgetAttrIr::ResponsiveProp {
                    attr_name,
                    prop_id,
                    value,
                    ..
                } => {
                    if let Some(pid) = prop_id
                        && !value.dependencies.is_empty()
                    {
                        let dep_count = value.dependencies.len().min(4);
                        let mut dep_axes = [0u8; 4];
                        let mut dep_named_strs = [u16::MAX; 4];
                        for (i, dep) in value.dependencies.iter().take(dep_count).enumerate() {
                            let (axis, named_str) = encode_layout_dep(&mut self.builder, dep);
                            dep_axes[i] = axis;
                            dep_named_strs[i] = named_str;
                        }
                        let expected = expected_ty_for_prop(*pid);
                        let fn_idx = self.compile_responsive_fn(attr_name, value, env, expected)?;
                        ops.push(BlueprintOp::BindResponsiveProp {
                            prop_id: *pid as u16,
                            fn_idx,
                            dep_count: dep_count as u8,
                            dep_axes,
                            dep_named_strs,
                        });
                    }
                }
            }
        }

        // 5. Enchants (`[IgnoreHitTest]`, `[HitTarget]`, etc.) — support built-in markers, fail-fast on others
        for enchant in &node.enchants {
            match path_tail(enchant).as_deref() {
                Some("IgnoreHitTest") => {
                    let c = self.builder.add_const(Val::bool(false));
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Interactive as u16,
                        const_idx: c,
                    });
                }
                Some("HitTarget") => {
                    let c = self.builder.add_const(Val::bool(true));
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Interactive as u16,
                        const_idx: c,
                    });
                }
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "unsupported component enchant on `{}` in dynamic module",
                            node.name
                        ),
                    });
                }
            }
        }

        // 6. Events (`on Tap`, `on DoubleTap`, `on Pinch`, `on Submitted`, `on ScrollChanged`, etc.)
        for ev in &node.events {
            self.lower_event_handler(ev, ext_widget, env, ops)?;
        }

        // 7. Children
        self.lower_ui_nodes(&node.children, env, ops)?;

        ops.push(BlueprintOp::PopWidget);
        Ok(())
    }

    fn lower_style_ir(
        &mut self,
        style_ir: &StyleIr,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        let empty_env = ComposeEnv::default();
        for entry in &style_ir.common {
            match entry {
                StyleEntryIr::Field {
                    attr_name, value, ..
                } => {
                    self.lower_static_style_attr(attr_name, value, &empty_env, ops)?;
                }
                StyleEntryIr::Gap { value } => {
                    if let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(value) {
                        let px = v
                            .as_i32()
                            .unwrap_or(0)
                            .clamp(i16::MIN as i32, i16::MAX as i32)
                            as i16;
                        ops.push(BlueprintOp::SetGapPx { gap_px: px });
                    }
                }
                StyleEntryIr::FrameSingle { value } => {
                    let val = self.eval_dimension_val(value)?;
                    let c = self.builder.add_const(val);
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Width as u16,
                        const_idx: c,
                    });
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Height as u16,
                        const_idx: c,
                    });
                }
                StyleEntryIr::FramePair { width, height } => {
                    let cw = self.builder.add_const(self.eval_dimension_val(width)?);
                    let ch = self.builder.add_const(self.eval_dimension_val(height)?);
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Width as u16,
                        const_idx: cw,
                    });
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::Height as u16,
                        const_idx: ch,
                    });
                }
                StyleEntryIr::Border { color, width } => {
                    if let Ok(ConstValue::Scalar(cval, _)) = self.eval_const_expr(color) {
                        let cc = self.builder.add_const(cval);
                        ops.push(BlueprintOp::SetConstProp {
                            prop_id: PropId::BorderColor as u16,
                            const_idx: cc,
                        });
                    }
                    if let Ok(ConstValue::Scalar(wval, _)) = self.eval_const_expr(width) {
                        let fixed = wval
                            .as_fixed()
                            .unwrap_or_else(|_| Fixed::from_int(wval.as_i32().unwrap_or(1)));
                        let wc = self.builder.add_const(Val::fixed(fixed));
                        ops.push(BlueprintOp::SetConstProp {
                            prop_id: PropId::BorderWidth as u16,
                            const_idx: wc,
                        });
                    }
                }
            }
        }
        for (_, attr_name, value) in &style_ir.button {
            self.lower_static_style_attr(attr_name, value, &empty_env, ops)?;
        }
        Ok(())
    }

    fn lower_static_style_attr(
        &mut self,
        attr_name: &str,
        expr: &Expr,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        match attr_name {
            "padding" | "pad" => {
                if let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(expr) {
                    let px =
                        v.as_i32()
                            .unwrap_or(0)
                            .clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                    ops.push(BlueprintOp::SetPaddingPx { all_px: px });
                } else if let Expr::Call(call) = expr
                    && let Expr::Path(p) = call.func.as_ref()
                {
                    let name = path_to_string(&p.path);
                    if (name.ends_with("Padding::hv") || name.ends_with("Padding::hv_px"))
                        && call.args.len() == 2
                    {
                        let h = self.eval_i16(&call.args[0])?;
                        let v = self.eval_i16(&call.args[1])?;
                        ops.push(BlueprintOp::SetPaddingHvPx { h_px: h, v_px: v });
                    } else if (name.ends_with("Padding::all") || name.ends_with("Padding::px"))
                        && call.args.len() == 1
                    {
                        let px = self.eval_i16(&call.args[0])?;
                        ops.push(BlueprintOp::SetPaddingPx { all_px: px });
                    }
                }
                return Ok(());
            }
            "grow" => {
                if let Ok(ConstValue::Scalar(v, ty)) = self.eval_const_expr(expr) {
                    let fixed = match ty {
                        ExprTy::Fixed => v.as_fixed().unwrap_or(Fixed::ZERO),
                        _ => Fixed::from_int(v.as_i32().unwrap_or(0)),
                    };
                    ops.push(BlueprintOp::SetGrow {
                        fixed_raw: fixed.to_bits(),
                    });
                }
                return Ok(());
            }
            "font" | "font_family" => {
                if let Some(token) = self
                    .try_eval_str(expr, env)
                    .or_else(|| extract_font_token_name(expr))
                {
                    let sidx = self.builder.add_str(&token);
                    let c = self.builder.add_const(Val::const_str(sidx));
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::FontFamily as u16,
                        const_idx: c,
                    });
                }
                return Ok(());
            }
            "paragraph" => {
                let token = if let Some(s) = self.try_eval_str(expr, env) {
                    s
                } else if let Some(spec) = self.extract_paragraph_style_spec(expr)? {
                    spec
                } else {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `paragraph` expression in dynamic module".into(),
                    });
                };
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::Paragraph as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            "transition" => {
                let token = if let Some(s) = self.try_eval_str(expr, env) {
                    s
                } else if let Some(spec) = self.extract_page_transition_spec(expr)? {
                    spec
                } else {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `transition` expression in dynamic module".into(),
                    });
                };
                let sidx = self.builder.add_str(&token);
                let c = self.builder.add_const(Val::const_str(sidx));
                ops.push(BlueprintOp::SetConstProp {
                    prop_id: PropId::PageTransition as u16,
                    const_idx: c,
                });
                return Ok(());
            }
            "align" => {
                let code = match path_tail(expr).as_deref() {
                    Some("FlexStart" | "Start") => Some(0u32),
                    Some("FlexEnd" | "End") => Some(1u32),
                    Some("Center") => Some(2u32),
                    Some("Stretch") => Some(3u32),
                    _ => None,
                };
                if let Some(code) = code {
                    let c = self.builder.add_const(Val::u32(code));
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::AlignItems as u16,
                        const_idx: c,
                    });
                }
                return Ok(());
            }
            "justify" => {
                let code = match path_tail(expr).as_deref() {
                    Some("FlexStart" | "Start") => Some(0u32),
                    Some("FlexEnd" | "End") => Some(1u32),
                    Some("Center") => Some(2u32),
                    Some("SpaceBetween") => Some(3u32),
                    Some("SpaceAround") => Some(4u32),
                    Some("SpaceEvenly") => Some(5u32),
                    _ => None,
                };
                if let Some(code) = code {
                    let c = self.builder.add_const(Val::u32(code));
                    ops.push(BlueprintOp::SetConstProp {
                        prop_id: PropId::JustifyContent as u16,
                        const_idx: c,
                    });
                }
                return Ok(());
            }
            _ => {}
        }

        let prop_id = match attr_name {
            "bg" | "bg_color" | "background" => Some(PropId::BackgroundColor),
            "color" | "text_color" => Some(PropId::TextColor),
            "border_color" => Some(PropId::BorderColor),
            "border_width" => Some(PropId::BorderWidth),
            "border_radius" | "radius" => Some(PropId::BorderRadius),
            "normal_color" => Some(PropId::ButtonNormalColor),
            "pressed_color" => Some(PropId::ButtonPressedColor),
            "font_size" => Some(PropId::FontSize),
            "width" | "w" => Some(PropId::Width),
            "height" | "h" => Some(PropId::Height),
            "min_width" => Some(PropId::MinWidth),
            "min_height" => Some(PropId::MinHeight),
            "max_width" => Some(PropId::MaxWidth),
            "max_height" => Some(PropId::MaxHeight),
            "left" => Some(PropId::Left),
            "top" => Some(PropId::Top),
            "row_gap" => Some(PropId::RowGap),
            "column_gap" => Some(PropId::ColumnGap),
            _ => None,
        };
        if let Some(pid) = prop_id {
            let val = match pid {
                PropId::Width
                | PropId::Height
                | PropId::MinWidth
                | PropId::MinHeight
                | PropId::MaxWidth
                | PropId::MaxHeight
                | PropId::Left
                | PropId::Top
                | PropId::RowGap
                | PropId::ColumnGap => self.eval_dimension_val(expr)?,
                _ => match self.eval_const_with_env(expr, env) {
                    Ok(ConstValue::Scalar(v, _)) => coerce_const_for_prop(pid, v),
                    _ => return Ok(()),
                },
            };
            let c = self.builder.add_const(val);
            ops.push(BlueprintOp::SetConstProp {
                prop_id: pid as u16,
                const_idx: c,
            });
        }
        Ok(())
    }

    fn eval_const_with_env(
        &self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<ConstValue, CompileError> {
        if let Expr::Path(p) = expr
            && let Some(val) = env.const_overrides.get(&path_to_string(&p.path))
        {
            return Ok(val.clone());
        }
        self.eval_const_expr(expr)
    }

    fn eval_dimension_val(&self, expr: &Expr) -> Result<Val, CompileError> {
        match self.eval_const_expr(expr)? {
            ConstValue::Scalar(v, ExprTy::Dimension) => Ok(v),
            ConstValue::Scalar(v, ExprTy::Fixed) => {
                Ok(Val::dimension_px_fixed(v.as_fixed().unwrap_or(Fixed::ZERO)))
            }
            ConstValue::Scalar(v, ExprTy::I32) => Ok(Val::dimension_px_fixed(Fixed::from_int(
                v.as_i32().unwrap_or(0),
            ))),
            _ => Err(CompileError::TypeMismatch {
                detail: "expected Dimension or numeric pixel value".into(),
            }),
        }
    }

    fn eval_i16(&self, expr: &Expr) -> Result<i16, CompileError> {
        match self.eval_const_expr(expr)? {
            ConstValue::Scalar(v, ExprTy::I32) => {
                Ok(v.as_i32()
                    .unwrap_or(0)
                    .clamp(i16::MIN as i32, i16::MAX as i32) as i16)
            }
            ConstValue::Scalar(v, ExprTy::Fixed) => {
                Ok(v.as_fixed()
                    .unwrap_or(Fixed::ZERO)
                    .to_int()
                    .clamp(i16::MIN as i32, i16::MAX as i32) as i16)
            }
            _ => Err(CompileError::TypeMismatch {
                detail: "expected integer".into(),
            }),
        }
    }

    fn try_eval_str(&self, expr: &Expr, env: &ComposeEnv) -> Option<String> {
        match self.eval_const_with_env(expr, env) {
            Ok(ConstValue::Str(s)) => Some(s),
            _ => None,
        }
    }

    fn compile_expr_fn(
        &mut self,
        prefix: &str,
        expr: &Expr,
        env: &ComposeEnv,
        expected_ty: ExprTy,
        event_param: Option<String>,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(prefix);
        let mut fc = FnCompiler::new(self, None, false, expected_ty);
        fc.compose_env = Some(env.clone());
        fc.event_param = event_param;
        let ty = fc.compile_expr(expr)?;
        if expected_ty == ExprTy::Dimension && ty == ExprTy::Fixed {
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else if expected_ty == ExprTy::Dimension && ty == ExprTy::I32 {
            fc.emit(Inst::op(Op::FixedFromInt));
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else if expected_ty == ExprTy::Fixed && ty == ExprTy::I32 {
            fc.emit(Inst::op(Op::FixedFromInt));
        }
        if expected_ty == ExprTy::Unit {
            fc.emit(Inst::op(Op::Return));
        } else {
            fc.emit(Inst::op(Op::ReturnVal));
        }
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    fn compile_responsive_fn(
        &mut self,
        prefix: &str,
        value: &miril::layout::LayoutValue,
        env: &ComposeEnv,
        expected_ty: ExprTy,
    ) -> Result<u16, CompileError> {
        let name = self.next_synth_name(prefix);
        let mut rewritten = value.clone();
        let mut replacements = Vec::with_capacity(value.dependencies.len());
        let mut dep_keys = Vec::with_capacity(value.dependencies.len());
        for (idx, dep) in value.dependencies.iter().enumerate() {
            let ident_name = format!("__mirui_layout_dep_{idx}");
            let ident = syn::Ident::new(&ident_name, dep.span);
            replacements.push((dep.binding_key(), ident));
            dep_keys.push((ident_name, idx as u8));
        }
        rewritten
            .rewrite_body(&replacements)
            .map_err(|e| CompileError::Unsupported {
                detail: e.to_string(),
            })?;
        let mut fc = FnCompiler::new(self, None, false, expected_ty);
        fc.compose_env = Some(env.clone());
        fc.layout_dep_keys = dep_keys;
        let ty = fc.compile_block_value(&rewritten.body)?;
        if expected_ty == ExprTy::Dimension && ty == ExprTy::Fixed {
            fc.emit(Inst::op(Op::MakeDimensionPx));
        } else if expected_ty == ExprTy::Dimension && ty == ExprTy::I32 {
            fc.emit(Inst::op(Op::FixedFromInt));
            fc.emit(Inst::op(Op::MakeDimensionPx));
        }
        fc.emit(Inst::op(Op::ReturnVal));
        let locals = fc.local_count();
        let code = fc.finish();
        Ok(self.add_function_checked(&name, FunctionFlags::EFFECT, 0, locals, 32, code))
    }

    fn eval_class_list_str(&self, expr: &Expr, env: &ComposeEnv) -> Option<String> {
        if let Some(s) = self.try_eval_str(expr, env) {
            return Some(s);
        }
        if let Expr::Array(arr) = expr {
            let mut parts = Vec::with_capacity(arr.elems.len());
            for elem in &arr.elems {
                if let Some(s) = self.try_eval_str(elem, env) {
                    parts.push(s);
                }
            }
            if !parts.is_empty() {
                return Some(parts.join(" "));
            }
        }
        None
    }

    fn extract_paragraph_style_spec(&self, expr: &Expr) -> Result<Option<String>, CompileError> {
        let mut chain: Vec<(&str, Vec<&Expr>)> = Vec::new();
        let mut cur = unwrap_expr_wrappers(expr);
        loop {
            match cur {
                Expr::MethodCall(mc) => {
                    let mname = mc.method.to_string();
                    let static_mname = match mname.as_str() {
                        "with_wrap" => "with_wrap",
                        "with_align" => "with_align",
                        "with_vertical_align" => "with_vertical_align",
                        "with_overflow" => "with_overflow",
                        "with_max_lines" => "with_max_lines",
                        "with_line_height" => "with_line_height",
                        "with_direction" => "with_direction",
                        other => {
                            return Err(CompileError::Unsupported {
                                detail: format!(
                                    "unsupported `ParagraphStyle::{other}` modifier in dynamic module"
                                ),
                            });
                        }
                    };
                    chain.push((static_mname, mc.args.iter().collect()));
                    cur = unwrap_expr_wrappers(&mc.receiver);
                }
                Expr::Call(call) => {
                    let Expr::Path(p) = call.func.as_ref() else {
                        return Ok(None);
                    };
                    let name = path_to_string(&p.path);
                    let base = if name.ends_with("ParagraphStyle::label") {
                        "label"
                    } else if name.ends_with("ParagraphStyle::label_start") {
                        "label_start"
                    } else if name.ends_with("ParagraphStyle::label_end") {
                        "label_end"
                    } else if name.ends_with("ParagraphStyle::default")
                        || name.ends_with("ParagraphStyle::new")
                    {
                        "default"
                    } else {
                        return Ok(None);
                    };
                    let mut spec = String::from(base);
                    for (method, args) in chain.into_iter().rev() {
                        let Some(arg0) = args.first().copied() else {
                            return Err(CompileError::Unsupported {
                                detail: format!("`ParagraphStyle::{method}` requires 1 argument"),
                            });
                        };
                        match method {
                            "with_wrap" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("NoWrap") => "nowrap",
                                    Some("Word") => "word",
                                    Some("Grapheme") => "grapheme",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextWrap` variant in `with_wrap`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";wrap=");
                                spec.push_str(v);
                            }
                            "with_align" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Start") => "start",
                                    Some("Center") => "center",
                                    Some("End") => "end",
                                    Some("Justify") => "justify",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail:
                                                "unsupported `TextAlign` variant in `with_align`"
                                                    .into(),
                                        });
                                    }
                                };
                                spec.push_str(";align=");
                                spec.push_str(v);
                            }
                            "with_vertical_align" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Start") => "start",
                                    Some("Center") => "center",
                                    Some("End") => "end",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextVerticalAlign` variant in `with_vertical_align`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";valign=");
                                spec.push_str(v);
                            }
                            "with_overflow" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Clip") => "clip",
                                    Some("Ellipsis") => "ellipsis",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextOverflow` variant in `with_overflow`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";overflow=");
                                spec.push_str(v);
                            }
                            "with_max_lines" => {
                                let Ok(ConstValue::Scalar(val, _)) = self.eval_const_expr(arg0)
                                else {
                                    return Err(CompileError::Unsupported {
                                        detail: "`with_max_lines` requires a constant integer"
                                            .into(),
                                    });
                                };
                                let lines = val.as_i32().unwrap_or(0).clamp(0, u16::MAX as i32);
                                spec.push_str(&format!(";max_lines={lines}"));
                            }
                            "with_line_height" => {
                                let Ok(ConstValue::Scalar(val, ty)) = self.eval_const_expr(arg0)
                                else {
                                    return Err(CompileError::Unsupported {
                                        detail: "`with_line_height` requires a constant number"
                                            .into(),
                                    });
                                };
                                let fixed = match ty {
                                    ExprTy::Fixed => val.as_fixed().unwrap_or(Fixed::ZERO),
                                    _ => Fixed::from_int(val.as_i32().unwrap_or(0)),
                                };
                                spec.push_str(&format!(";line_height={}", fixed.to_bits()));
                            }
                            "with_direction" => {
                                let v = match path_tail(arg0).as_deref() {
                                    Some("Auto") => "auto",
                                    Some("LeftToRight") => "ltr",
                                    Some("RightToLeft") => "rtl",
                                    _ => {
                                        return Err(CompileError::Unsupported {
                                            detail: "unsupported `TextDirection` variant in `with_direction`"
                                                .into(),
                                        });
                                    }
                                };
                                spec.push_str(";dir=");
                                spec.push_str(v);
                            }
                            _ => {}
                        }
                    }
                    return Ok(Some(spec));
                }
                _ => return Ok(None),
            }
        }
    }

    fn extract_page_transition_spec(&self, expr: &Expr) -> Result<Option<String>, CompileError> {
        let mut dir_override: Option<&str> = None;
        let mut cur = unwrap_expr_wrappers(expr);
        if let Expr::MethodCall(mc) = cur
            && mc.method == "with_direction"
            && let Some(arg0) = mc.args.first()
        {
            dir_override = Some(match path_tail(arg0).as_deref() {
                Some("Forward") => "forward",
                Some("Backward") => "backward",
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported `PageDirection` variant in `with_direction`".into(),
                    });
                }
            });
            cur = unwrap_expr_wrappers(&mc.receiver);
        }
        match cur {
            Expr::Path(p) if path_to_string(&p.path).ends_with("PageTransition::None") => {
                Ok(Some(String::from("none")))
            }
            Expr::Call(call) => {
                let Expr::Path(p) = call.func.as_ref() else {
                    return Ok(None);
                };
                let name = path_to_string(&p.path);
                let kind = if name.ends_with("PageTransition::slide") {
                    "slide"
                } else if name.ends_with("PageTransition::fade") {
                    "fade"
                } else {
                    return Ok(None);
                };
                let (ms, ease) = if let Some(arg0) = call.args.first() {
                    self.extract_tween_ms_and_ease(arg0)?
                } else {
                    (200, "out_cubic")
                };
                let mut spec = format!("{kind}:{ms}:{ease}");
                if let Some(dir) = dir_override {
                    spec.push(':');
                    spec.push_str(dir);
                }
                Ok(Some(spec))
            }
            _ => Ok(None),
        }
    }

    fn extract_tween_ms_and_ease(&self, expr: &Expr) -> Result<(u16, &'static str), CompileError> {
        let e = unwrap_expr_wrappers(expr);
        if let Expr::Call(call) = e
            && let Expr::Path(p) = call.func.as_ref()
            && path_to_string(&p.path).ends_with("TweenConfig::new")
            && call.args.len() == 2
        {
            let ms = match self.eval_const_expr(&call.args[0]) {
                Ok(ConstValue::Scalar(v, _)) => {
                    v.as_i32().unwrap_or(200).clamp(0, u16::MAX as i32) as u16
                }
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: "`TweenConfig::new` duration must be a constant integer".into(),
                    });
                }
            };
            let ease_expr = match unwrap_expr_wrappers(&call.args[1]) {
                Expr::Reference(r) => &r.expr,
                other => other,
            };
            let ease = match path_tail(ease_expr).as_deref() {
                Some("LINEAR") => "linear",
                Some("IN_QUAD") => "in_quad",
                Some("OUT_QUAD") => "out_quad",
                Some("IN_OUT_QUAD") => "in_out_quad",
                Some("IN_CUBIC") => "in_cubic",
                Some("OUT_CUBIC") => "out_cubic",
                Some("IN_OUT_CUBIC") => "in_out_cubic",
                _ => {
                    return Err(CompileError::Unsupported {
                        detail: "unsupported easing constant in `TweenConfig::new`".into(),
                    });
                }
            };
            return Ok((ms, ease));
        }
        if let Ok(ConstValue::Scalar(v, _)) = self.eval_const_expr(e) {
            return Ok((
                v.as_i32().unwrap_or(200).clamp(0, u16::MAX as i32) as u16,
                "out_cubic",
            ));
        }
        Err(CompileError::Unsupported {
            detail: "unsupported transition argument; expected `TweenConfig::new(ms, &ease::...)`"
                .into(),
        })
    }

    fn lower_event_handler(
        &mut self,
        ev: &EventHandlerIr,
        ext_widget: Option<&'static ExtensionWidgetDesc>,
        env: &ComposeEnv,
        ops: &mut Vec<BlueprintOp>,
    ) -> Result<(), CompileError> {
        if let Some(qual) = &ev.qualifier {
            let q = qual.to_string();
            let allowed = matches!(
                q.as_str(),
                "TextEditing"
                    | "PageView"
                    | "NavigationStack"
                    | "LazyList"
                    | "Slider"
                    | "Switch"
                    | "Checkbox"
                    | "Button"
                    | "Scroll"
                    | "App"
            );
            if !allowed {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "unsupported event qualifier `{q}::{}` in dynamic modules",
                        ev.name
                    ),
                });
            }
        }
        let event_id_raw = if let Some(eid) = ev.event_id {
            if matches!(eid, EventId::Swipe | EventId::PageChanged) {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "event `{}` is not yet supported in dynamic modules",
                        ev.name
                    ),
                });
            }
            if eid == EventId::CreateCell {
                if !ev.options.is_empty() {
                    return Err(CompileError::Unsupported {
                        detail: "`CreateCell` does not accept event options".into(),
                    });
                }
                let fn_idx = self.compile_construction_handler("create_cell", &ev.callback, env)?;
                ops.push(BlueprintOp::BindCreateCell { fn_idx });
                return Ok(());
            }
            if eid == EventId::CreatePage {
                if !ev.options.is_empty() {
                    return Err(CompileError::Unsupported {
                        detail: "`CreatePage` does not accept event options".into(),
                    });
                }
                let fn_idx = self.compile_construction_handler("create_page", &ev.callback, env)?;
                ops.push(BlueprintOp::BindEvent {
                    event_id: EventId::CreatePage as u16,
                    fn_idx,
                });
                return Ok(());
            }
            if !ev.options.is_empty() {
                if eid == EventId::Tap && ev.options.len() == 1 {
                    let count = self
                        .eval_const_expr(&ev.options[0])
                        .ok()
                        .and_then(|c| match c {
                            ConstValue::Scalar(v, _) => v.as_i32().ok(),
                            _ => None,
                        });
                    match count {
                        Some(1) => EventId::Tap as u16,
                        Some(2) => EventId::DoubleTap as u16,
                        _ => {
                            return Err(CompileError::Unsupported {
                                detail: "only `Tap(1)` and `Tap(2)` options are supported in dynamic modules".into(),
                            });
                        }
                    }
                } else {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "event options on `{}` are not supported in dynamic modules",
                            ev.name
                        ),
                    });
                }
            } else {
                eid as u16
            }
        } else if let Some(ext) = ext_widget
            && let Some((ext_ev_id, _)) = Self::find_ext_event(ext, &ev.name.to_string())
        {
            if !ev.options.is_empty() {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "event options on extension event `{}` are not supported",
                        ev.name
                    ),
                });
            }
            ext_ev_id
        } else {
            return Err(CompileError::Unsupported {
                detail: format!("unknown event `{}`", ev.name),
            });
        };
        let (event_param, body_expr) = match &ev.callback {
            Expr::Closure(ExprClosure { inputs, body, .. }) => {
                let param = inputs.first().and_then(|pat| match pat {
                    Pat::Ident(pi) => Some(pi.ident.to_string()),
                    _ => None,
                });
                (param, body.as_ref())
            }
            other => (None, other),
        };
        let fn_idx = self.compile_expr_fn(
            &ev.name.to_string(),
            body_expr,
            env,
            ExprTy::Unit,
            event_param,
        )?;
        ops.push(BlueprintOp::BindEvent {
            event_id: event_id_raw,
            fn_idx,
        });
        Ok(())
    }

    fn compile_construction_handler(
        &mut self,
        prefix: &str,
        callback: &Expr,
        env: &ComposeEnv,
    ) -> Result<u16, CompileError> {
        let (event_param, body_expr) = match callback {
            Expr::Closure(ExprClosure { inputs, body, .. }) => {
                let param = inputs.first().and_then(|pat| match pat {
                    Pat::Ident(pi) => Some(pi.ident.to_string()),
                    _ => None,
                });
                (param, body.as_ref())
            }
            other => (None, other),
        };
        let ui_tree =
            find_ui_macro_in_expr(body_expr)?.ok_or_else(|| CompileError::Unsupported {
                detail: format!("`on {prefix}` handler must contain a `ui! {{ ... }}` block"),
            })?;
        let mut sub_env = env.clone();
        let mut code = Vec::new();
        let mut fwd_count = env.plain_params.len();
        let mut locals: u8 = 1;
        // Preserve existing compose_args in locals 1..=fwd_count if we also forward an event arg
        if let Some(ev_name) = event_param {
            if fwd_count >= 8 {
                return Err(CompileError::Unsupported {
                    detail: "construction handler exceeds 8 compose argument slots".into(),
                });
            }
            for i in 0..fwd_count {
                code.push(Inst::new(Op::LoadComposeArg, i as u8, 0));
                code.push(Inst::new(Op::StoreLocal, (1 + i) as u8, 0));
            }
            let ev_local = (1 + fwd_count) as u8;
            code.push(Inst::new(Op::LoadEventField, 0, 0));
            code.push(Inst::new(Op::StoreLocal, ev_local, 0));
            sub_env.plain_params.push((ev_name, ExprTy::U32));
            fwd_count += 1;
            locals = (1 + fwd_count) as u8;
        }
        let mut cell_ops = Vec::new();
        self.lower_ui_nodes(&ui_tree.nodes, &sub_env, &mut cell_ops)?;
        cell_ops.push(BlueprintOp::End);
        let bp_idx = self.add_blueprint_checked(cell_ops);
        let name = self.next_synth_name(prefix);
        let mount_aux = if locals > 1 { fwd_count as u8 } else { 0 };
        code.push(Inst::new(Op::LoadLocal, 0, 0));
        code.push(Inst::new(Op::MountBlueprint, mount_aux, bp_idx));
        code.push(Inst::op(Op::ReturnVal));
        Ok(self.add_function_checked(&name, FunctionFlags::NONE, 1, locals, 8, code))
    }
}

#[derive(Clone)]
enum ModelBinding {
    Local(String),
    Host(String, u16),
}

#[derive(Clone, Default)]
struct ComposeEnv {
    model_params: BTreeMap<String, ModelBinding>,
    plain_params: Vec<(String, ExprTy)>,
    const_overrides: BTreeMap<String, ConstValue>,
    niche_overrides: BTreeMap<String, Vec<UiNodeIr>>,
}

struct LoopTarget {
    continue_pc: Option<usize>,
    continue_jumps: Vec<usize>,
    break_jumps: Vec<usize>,
}

struct FnCompiler<'a> {
    lowerer: &'a mut Lowerer,
    self_model: Option<(String, u8)>,
    mut_self: bool,
    compose_env: Option<ComposeEnv>,
    event_param: Option<String>,
    layout_dep_keys: Vec<(String, u8)>,
    locals: BTreeMap<String, (u8, ExprTy)>,
    next_local: u8,
    code: Vec<Inst>,
    loops: Vec<LoopTarget>,
}

impl<'a> FnCompiler<'a> {
    fn new(
        lowerer: &'a mut Lowerer,
        self_model: Option<(String, u8)>,
        mut_self: bool,
        _ret_ty: ExprTy,
    ) -> Self {
        Self {
            lowerer,
            self_model,
            mut_self,
            compose_env: None,
            event_param: None,
            layout_dep_keys: Vec::new(),
            locals: BTreeMap::new(),
            next_local: 0,
            code: Vec::new(),
            loops: Vec::new(),
        }
    }

    fn alloc_local(&mut self, name: String, ty: ExprTy) -> Result<u8, CompileError> {
        let idx = self.next_local;
        if usize::from(idx) >= mirvm::format::MAX_LOCALS {
            return Err(CompileError::Unsupported {
                detail: "function exceeds 32 local variable slots".into(),
            });
        }
        self.next_local += 1;
        self.locals.insert(name, (idx, ty));
        Ok(idx)
    }

    fn local_count(&self) -> u8 {
        self.next_local
    }

    fn emit(&mut self, inst: Inst) -> usize {
        let pc = self.code.len();
        self.code.push(inst);
        pc
    }

    fn patch_jump(&mut self, jump_pc: usize, target_pc: usize) {
        self.code[jump_pc].imm = target_pc as u16;
    }

    fn finish(self) -> Vec<Inst> {
        self.code
    }

    fn compile_block_value(&mut self, block: &Block) -> Result<ExprTy, CompileError> {
        let len = block.stmts.len();
        let mut last_ty = ExprTy::Unit;
        for (i, stmt) in block.stmts.iter().enumerate() {
            let is_last = i + 1 == len;
            match stmt {
                Stmt::Local(local) => {
                    self.compile_local(local)?;
                    last_ty = ExprTy::Unit;
                }
                Stmt::Expr(expr, semi) => {
                    let ty = self.compile_expr(expr)?;
                    if semi.is_some() || !is_last {
                        if ty != ExprTy::Unit {
                            self.emit(Inst::op(Op::Pop));
                        }
                        last_ty = ExprTy::Unit;
                    } else {
                        last_ty = ty;
                    }
                }
                Stmt::Macro(m) => {
                    let expr = Expr::Macro(ExprMacro {
                        attrs: m.attrs.clone(),
                        mac: m.mac.clone(),
                    });
                    let ty = self.compile_expr(&expr)?;
                    if (m.semi_token.is_some() || !is_last) && ty != ExprTy::Unit {
                        self.emit(Inst::op(Op::Pop));
                        last_ty = ExprTy::Unit;
                    } else {
                        last_ty = ty;
                    }
                }
                Stmt::Item(_) => {}
            }
        }
        Ok(last_ty)
    }

    fn compile_local(&mut self, local: &Local) -> Result<(), CompileError> {
        let Some(init) = &local.init else {
            return Err(CompileError::Unsupported {
                detail: "uninitialized `let` binding".into(),
            });
        };
        let (pat, annotated_ty) = match &local.pat {
            Pat::Type(pt) => (pt.pat.as_ref(), Some(type_short_name(&pt.ty))),
            other => (other, None),
        };
        match pat {
            Pat::Wild(_) => {
                // Skip synthetic `let _ = event;` emitted by block-form `on Event { ... }` handlers.
                if let Expr::Path(p) = init.expr.as_ref()
                    && self.event_param.as_deref() == Some(path_to_string(&p.path).as_str())
                {
                    return Ok(());
                }
                let ty = self.compile_expr(&init.expr)?;
                if ty != ExprTy::Unit {
                    self.emit(Inst::op(Op::Pop));
                }
                Ok(())
            }
            Pat::Ident(pi) => {
                let expr_ty = self.compile_expr(&init.expr)?;
                let ty = annotated_ty
                    .as_deref()
                    .map(|t| self.lowerer.resolve_expr_ty(t))
                    .unwrap_or(expr_ty);
                let slot = self.alloc_local(pi.ident.to_string(), ty)?;
                self.emit(Inst::new(Op::StoreLocal, slot, 0));
                Ok(())
            }
            Pat::Tuple(pat_tuple) => {
                let Expr::Tuple(expr_tuple) = init.expr.as_ref() else {
                    return Err(CompileError::Unsupported {
                        detail: "tuple destructuring requires a tuple literal initializer".into(),
                    });
                };
                for (p, e) in pat_tuple.elems.iter().zip(expr_tuple.elems.iter()) {
                    if let Pat::Ident(pi) = p {
                        let ty = self.compile_expr(e)?;
                        let slot = self.alloc_local(pi.ident.to_string(), ty)?;
                        self.emit(Inst::new(Op::StoreLocal, slot, 0));
                    }
                }
                Ok(())
            }
            _ => Err(CompileError::Unsupported {
                detail: "unsupported `let` pattern".into(),
            }),
        }
    }

    fn compile_expr(&mut self, expr: &Expr) -> Result<ExprTy, CompileError> {
        match expr {
            Expr::Lit(lit) => self.compile_lit(lit),
            Expr::Path(p) => self.compile_path(p),
            Expr::Field(f) => self.compile_field_access(f),
            Expr::Binary(b) => self.compile_binary(b),
            Expr::Unary(u) => self.compile_unary(u),
            Expr::Assign(a) => self.compile_assign(a),
            Expr::Call(c) => self.compile_call(c),
            Expr::MethodCall(mc) => self.compile_method_call(mc),
            Expr::Block(b) => self.compile_block_value(&b.block),
            Expr::If(i) => self.compile_if(i),
            Expr::Match(m) => self.compile_match(m),
            Expr::While(w) => self.compile_while(w),
            Expr::ForLoop(fl) => self.compile_for_loop(fl),
            Expr::Break(_) => {
                let jmp = self.emit(Inst::new(Op::Jump, 0, 0));
                if let Some(loop_ctx) = self.loops.last_mut() {
                    loop_ctx.break_jumps.push(jmp);
                }
                Ok(ExprTy::Unit)
            }
            Expr::Continue(_) => {
                if let Some(continue_pc) = self.loops.last().map(|l| l.continue_pc) {
                    if let Some(target) = continue_pc {
                        self.emit(Inst::new(Op::Jump, 0, target as u16));
                    } else {
                        let jmp = self.emit(Inst::new(Op::Jump, 0, 0));
                        if let Some(loop_ctx) = self.loops.last_mut() {
                            loop_ctx.continue_jumps.push(jmp);
                        }
                    }
                }
                Ok(ExprTy::Unit)
            }
            Expr::Return(ret) => {
                let self_slot = self.self_model.as_ref().map_or(0xff, |&(_, slot)| slot);
                if let Some(val_expr) = &ret.expr {
                    self.compile_expr(val_expr)?;
                    if self.mut_self {
                        self.emit(Inst::new(Op::ModelCommit, self_slot, 0));
                    }
                    self.emit(Inst::op(Op::ReturnVal));
                } else {
                    if self.mut_self {
                        self.emit(Inst::new(Op::ModelCommit, self_slot, 0));
                    }
                    self.emit(Inst::op(Op::Return));
                }
                Ok(ExprTy::Unit)
            }
            Expr::Macro(m) => self.compile_macro(m),
            Expr::Cast(c) => {
                let src = self.compile_expr(&c.expr)?;
                let dst = self.lowerer.resolve_expr_ty(&type_short_name(&c.ty));
                if src == ExprTy::Fixed && matches!(dst, ExprTy::I32 | ExprTy::U32) {
                    self.emit(Inst::op(Op::FixedToInt));
                } else if matches!(src, ExprTy::I32 | ExprTy::U32) && dst == ExprTy::Fixed {
                    self.emit(Inst::op(Op::FixedFromInt));
                }
                Ok(dst)
            }
            Expr::Paren(p) => self.compile_expr(&p.expr),
            Expr::Group(g) => self.compile_expr(&g.expr),
            Expr::Reference(r) => self.compile_expr(&r.expr),
            Expr::Tuple(t) if t.elems.is_empty() => Ok(ExprTy::Unit),
            Expr::Index(idx) => self.compile_const_array_index(&idx.expr, &idx.index),
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported expression `{}`", quote::quote!(#expr)),
            }),
        }
    }

    fn compile_lit(&mut self, lit: &ExprLit) -> Result<ExprTy, CompileError> {
        match &lit.lit {
            Lit::Bool(b) => {
                self.emit(Inst::op(if b.value { Op::PushTrue } else { Op::PushFalse }));
                Ok(ExprTy::Bool)
            }
            Lit::Int(i) => {
                let v = i
                    .base10_parse::<i32>()
                    .map_err(|e| CompileError::Unsupported {
                        detail: e.to_string(),
                    })?;
                if let Ok(small) = i16::try_from(v) {
                    self.emit(Inst::new(Op::PushSmallI32, 0, small as u16));
                } else {
                    let c = self.lowerer.builder.add_const(Val::i32(v));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                }
                Ok(ExprTy::I32)
            }
            Lit::Float(f) => {
                let v = f
                    .base10_parse::<f32>()
                    .map_err(|e| CompileError::Unsupported {
                        detail: e.to_string(),
                    })?;
                let c = self
                    .lowerer
                    .builder
                    .add_const(Val::fixed(Fixed::from_f32(v)));
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(ExprTy::Fixed)
            }
            Lit::Str(s) => {
                let sidx = self.lowerer.builder.add_str(&s.value());
                let c = self.lowerer.builder.add_const(Val::const_str(sidx));
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(ExprTy::Str)
            }
            _ => Err(CompileError::Unsupported {
                detail: "unsupported literal".into(),
            }),
        }
    }

    fn compile_path(&mut self, path: &ExprPath) -> Result<ExprTy, CompileError> {
        let name = path_to_string(&path.path);

        // 1. Check layout dependency placeholder (rewritten from `@(width)` / `@(id(x).width)`)
        if let Some(&(_, dep_idx)) = self.layout_dep_keys.iter().find(|(k, _)| k == &name) {
            self.emit(Inst::new(Op::LoadLayoutValue, dep_idx, 0));
            return Ok(ExprTy::Fixed);
        }

        // 2. Check compose const overrides (walk loop variable / inlined props)
        if let Some(val) = self
            .compose_env
            .as_ref()
            .and_then(|e| e.const_overrides.get(&name))
            .cloned()
        {
            return self.emit_const_value(&val);
        }

        // 3. Local variables (takes precedence over captured compose args for prologue & shadowing)
        if let Some(&(slot, ty)) = self.locals.get(&name) {
            self.emit(Inst::new(Op::LoadLocal, slot, 0));
            return Ok(ty);
        }

        // 3b. Check runtime compose plain parameters & prologue bindings (up to 8 slots)
        if let Some((arg_idx, ty)) = self.compose_env.as_ref().and_then(|e| {
            e.plain_params
                .iter()
                .enumerate()
                .find(|(_, (p, _))| p == &name)
                .map(|(idx, (_, ty))| (idx, *ty))
        }) && arg_idx < 8
        {
            self.emit(Inst::new(Op::LoadComposeArg, arg_idx as u8, 0));
            return Ok(ty);
        }

        // 4. Module consts / enums / builtins
        if let Ok(c) = self.lowerer.eval_const_path(path) {
            return self.emit_const_value(&c);
        }

        Err(CompileError::UndefinedSymbol { name })
    }

    fn emit_const_value(&mut self, val: &ConstValue) -> Result<ExprTy, CompileError> {
        match val {
            ConstValue::Scalar(v, ty) => {
                let c = self.lowerer.builder.add_const(*v);
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(*ty)
            }
            ConstValue::Str(s) => {
                let sidx = self.lowerer.builder.add_str(s);
                let c = self.lowerer.builder.add_const(Val::const_str(sidx));
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(ExprTy::Str)
            }
            _ => Err(CompileError::Unsupported {
                detail: "non-scalar const cannot be pushed directly".into(),
            }),
        }
    }

    fn compile_field_access(&mut self, f: &syn::ExprField) -> Result<ExprTy, CompileError> {
        let syn::Member::Named(field_ident) = &f.member else {
            return Err(CompileError::Unsupported {
                detail: "tuple index access not yet supported".into(),
            });
        };
        let fname = field_ident.to_string();

        // Nested scroll event fields: `ev.new.x`, `ev.new.y`, `ev.old.x`, `ev.old.y`, `ev.offset.x`, `ev.offset.y`
        if let Expr::Field(inner) = f.base.as_ref()
            && let Expr::Path(p) = inner.base.as_ref()
            && self.event_param.as_deref() == Some(path_to_string(&p.path).as_str())
            && let syn::Member::Named(mid_ident) = &inner.member
        {
            let mid = mid_ident.to_string();
            let ev_idx = match (mid.as_str(), fname.as_str()) {
                ("new" | "offset", "x") => Some(0u8),
                ("new" | "offset", "y") => Some(1u8),
                ("old", "x") => Some(2u8),
                ("old", "y") => Some(3u8),
                _ => None,
            };
            if let Some(ev_idx) = ev_idx {
                self.emit(Inst::new(Op::LoadEventField, ev_idx, 0));
                return Ok(ExprTy::Fixed);
            }
        }

        // `self.field` inside #[model] impl
        if let Expr::Path(p) = f.base.as_ref() {
            let base = path_to_string(&p.path);
            if base == "self"
                && let Some((ref mname, slot_idx)) = self.self_model
            {
                let (fidx, fty) = self
                    .lowerer
                    .models
                    .get(mname)
                    .and_then(|m| m.fields.get(&fname).copied())
                    .ok_or_else(|| CompileError::UndefinedSymbol {
                        name: format!("{mname}.{fname}"),
                    })?;
                let op = if self.mut_self {
                    Op::ModelLoadFieldUntracked
                } else {
                    Op::ModelLoadField
                };
                self.emit(Inst::new(op, slot_idx, fidx));
                return Ok(fty);
            }

            // Event payload fields: `event.x`, `event.y`, `event.dx`, `event.dy`,
            // `event.vx`, `event.vy`, `event.scale_delta`, `event.angle`,
            // `event.new`, `event.old`, `event.now`, `event.reason`
            if self.event_param.as_deref() == Some(base.as_str()) {
                let (ev_idx, ev_ty) = match fname.as_str() {
                    "x" | "new" => (0u8, ExprTy::Fixed),
                    "y" | "old" => (1u8, ExprTy::Fixed),
                    "dx" | "vx" | "scale_delta" | "scale" | "angle" => (2u8, ExprTy::Fixed),
                    "dy" | "vy" => (3u8, ExprTy::Fixed),
                    "now" => (0u8, ExprTy::Bool),
                    "text" => (0u8, ExprTy::Str),
                    "len" => (1u8, ExprTy::U32),
                    "reason" => (2u8, ExprTy::Enum(0)),
                    _ => {
                        return Err(CompileError::UndefinedSymbol {
                            name: format!("event.{fname}"),
                        });
                    }
                };
                self.emit(Inst::new(Op::LoadEventField, ev_idx, 0));
                return Ok(ev_ty);
            }

            // `model_param.field` inside #[compose]
            if let Some(binding) = self
                .compose_env
                .as_ref()
                .and_then(|e| e.model_params.get(&base))
                .cloned()
            {
                match binding {
                    ModelBinding::Local(mname) => {
                        let (slot_idx, (fidx, fty)) = self
                            .lowerer
                            .models
                            .get(&mname)
                            .and_then(|m| m.fields.get(&fname).copied().map(|f| (m.slot_index, f)))
                            .ok_or_else(|| CompileError::UndefinedSymbol {
                                name: format!("{mname}.{fname}"),
                            })?;
                        self.emit(Inst::new(Op::ModelLoadField, slot_idx, fidx));
                        return Ok(fty);
                    }
                    ModelBinding::Host(_mname, imp_idx) => {
                        // Host field index resolved by stable field index (0..N) via FNV hash or slot
                        let field_slot = host_field_slot_hint(&fname);
                        self.emit(Inst::new(Op::HostModelGetField, imp_idx as u8, field_slot));
                        return Ok(ExprTy::Unknown);
                    }
                }
            }
        }

        Err(CompileError::Unsupported {
            detail: format!("unsupported field access `{}`", quote::quote!(#f)),
        })
    }

    fn compile_binary(&mut self, bin: &ExprBinary) -> Result<ExprTy, CompileError> {
        // Compound assignment (`+=`, `-=`, `*=`, `/=`)
        if matches!(
            bin.op,
            BinOp::AddAssign(_) | BinOp::SubAssign(_) | BinOp::MulAssign(_) | BinOp::DivAssign(_)
        ) {
            return self.compile_compound_assign(bin);
        }

        // Short-circuit `&&` and `||`
        if matches!(bin.op, BinOp::And(_)) {
            self.compile_expr(&bin.left)?;
            self.emit(Inst::op(Op::Dup));
            let jmp_false = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
            self.emit(Inst::op(Op::Pop));
            self.compile_expr(&bin.right)?;
            let end = self.code.len();
            self.patch_jump(jmp_false, end);
            return Ok(ExprTy::Bool);
        }
        if matches!(bin.op, BinOp::Or(_)) {
            self.compile_expr(&bin.left)?;
            self.emit(Inst::op(Op::Dup));
            let jmp_true = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
            self.emit(Inst::op(Op::Pop));
            self.compile_expr(&bin.right)?;
            let end = self.code.len();
            self.patch_jump(jmp_true, end);
            return Ok(ExprTy::Bool);
        }

        let lt = self.compile_expr(&bin.left)?;
        let rt = self.compile_expr(&bin.right)?;
        let is_fixed = lt == ExprTy::Fixed || rt == ExprTy::Fixed;
        if is_fixed && lt != ExprTy::Fixed && matches!(lt, ExprTy::I32 | ExprTy::U32) {
            // Stack has [left: int, right: Fixed]; spill right, widen left, reload right.
            let tmp_r = self.alloc_local(format!("__fix_r_{}", self.next_local), rt)?;
            self.emit(Inst::new(Op::StoreLocal, tmp_r, 0));
            self.emit(Inst::op(Op::FixedFromInt));
            self.emit(Inst::new(Op::LoadLocal, tmp_r, 0));
        }
        if is_fixed && rt != ExprTy::Fixed && matches!(rt, ExprTy::I32 | ExprTy::U32) {
            self.emit(Inst::op(Op::FixedFromInt));
        }

        let (op, out_ty) = match bin.op {
            BinOp::Add(_) => (
                if is_fixed { Op::FixedAdd } else { Op::Add },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Sub(_) => (
                if is_fixed { Op::FixedSub } else { Op::Sub },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Mul(_) => (
                if is_fixed { Op::FixedMul } else { Op::Mul },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Div(_) => (
                if is_fixed { Op::FixedDiv } else { Op::Div },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Rem(_) => (Op::Mod, lt),
            BinOp::BitAnd(_) => (Op::BitAnd, lt),
            BinOp::BitOr(_) => (Op::BitOr, lt),
            BinOp::BitXor(_) => (Op::BitXor, lt),
            BinOp::Shl(_) => (Op::Shl, lt),
            BinOp::Shr(_) => (Op::Shr, lt),
            BinOp::Eq(_) if lt == ExprTy::Str || rt == ExprTy::Str => {
                self.emit(Inst::op(Op::StrEq));
                return Ok(ExprTy::Bool);
            }
            BinOp::Ne(_) if lt == ExprTy::Str || rt == ExprTy::Str => {
                self.emit(Inst::op(Op::StrEq));
                self.emit(Inst::op(Op::Not));
                return Ok(ExprTy::Bool);
            }
            BinOp::Eq(_) => (Op::Eq, ExprTy::Bool),
            BinOp::Ne(_) => (Op::Ne, ExprTy::Bool),
            BinOp::Lt(_) => (Op::Lt, ExprTy::Bool),
            BinOp::Le(_) => (Op::Le, ExprTy::Bool),
            BinOp::Gt(_) => (Op::Gt, ExprTy::Bool),
            BinOp::Ge(_) => (Op::Ge, ExprTy::Bool),
            _ => {
                return Err(CompileError::Unsupported {
                    detail: "unsupported binary operator".into(),
                });
            }
        };
        self.emit(Inst::op(op));
        Ok(out_ty)
    }

    fn compile_compound_assign(&mut self, bin: &ExprBinary) -> Result<ExprTy, CompileError> {
        let lhs_ty = self.compile_expr(&bin.left)?;
        let rhs_ty = self.compile_expr(&bin.right)?;
        let is_fixed = lhs_ty == ExprTy::Fixed || rhs_ty == ExprTy::Fixed;
        if is_fixed && rhs_ty != ExprTy::Fixed {
            self.emit(Inst::op(Op::FixedFromInt));
        }
        let op = match bin.op {
            BinOp::AddAssign(_) => {
                if is_fixed {
                    Op::FixedAdd
                } else {
                    Op::Add
                }
            }
            BinOp::SubAssign(_) => {
                if is_fixed {
                    Op::FixedSub
                } else {
                    Op::Sub
                }
            }
            BinOp::MulAssign(_) => {
                if is_fixed {
                    Op::FixedMul
                } else {
                    Op::Mul
                }
            }
            BinOp::DivAssign(_) => {
                if is_fixed {
                    Op::FixedDiv
                } else {
                    Op::Div
                }
            }
            _ => unreachable!(),
        };
        self.emit(Inst::op(op));
        self.store_lvalue(&bin.left)?;
        Ok(ExprTy::Unit)
    }

    fn compile_assign(&mut self, assign: &ExprAssign) -> Result<ExprTy, CompileError> {
        self.compile_expr(&assign.right)?;
        self.store_lvalue(&assign.left)?;
        Ok(ExprTy::Unit)
    }

    fn store_lvalue(&mut self, target: &Expr) -> Result<(), CompileError> {
        match target {
            Expr::Path(p) => {
                let name = path_to_string(&p.path);
                let (slot, _) = self
                    .locals
                    .get(&name)
                    .copied()
                    .ok_or(CompileError::UndefinedSymbol { name })?;
                self.emit(Inst::new(Op::StoreLocal, slot, 0));
                Ok(())
            }
            Expr::Field(f) => {
                let syn::Member::Named(field_ident) = &f.member else {
                    return Err(CompileError::Unsupported {
                        detail: "tuple field assignment".into(),
                    });
                };
                let fname = field_ident.to_string();
                if let Expr::Path(p) = f.base.as_ref()
                    && path_to_string(&p.path) == "self"
                    && let Some((ref mname, slot_idx)) = self.self_model
                {
                    let (fidx, _) = self
                        .lowerer
                        .models
                        .get(mname)
                        .and_then(|m| m.fields.get(&fname).copied())
                        .ok_or_else(|| CompileError::UndefinedSymbol {
                            name: format!("{mname}.{fname}"),
                        })?;
                    self.emit(Inst::new(Op::ModelStoreField, slot_idx, fidx));
                    return Ok(());
                }
                Err(CompileError::Unsupported {
                    detail: "can only assign to locals or `self.field`".into(),
                })
            }
            _ => Err(CompileError::Unsupported {
                detail: "unsupported assignment target".into(),
            }),
        }
    }

    fn compile_unary(&mut self, u: &ExprUnary) -> Result<ExprTy, CompileError> {
        let ty = self.compile_expr(&u.expr)?;
        match u.op {
            UnOp::Neg(_) => {
                self.emit(Inst::op(Op::Neg));
                Ok(ty)
            }
            UnOp::Not(_) => {
                self.emit(Inst::op(Op::Not));
                Ok(ExprTy::Bool)
            }
            UnOp::Deref(_) => Ok(ty),
            _ => Err(CompileError::Unsupported {
                detail: "unsupported unary op".into(),
            }),
        }
    }

    fn compile_call(&mut self, call: &ExprCall) -> Result<ExprTy, CompileError> {
        let Expr::Path(p) = call.func.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "indirect function calls not supported".into(),
            });
        };
        let name = path_to_string(&p.path);

        // Builtin constructors (dynamic args supported!)
        if name.ends_with("Fixed::from_int") && call.args.len() == 1 {
            self.compile_expr(&call.args[0])?;
            self.emit(Inst::op(Op::FixedFromInt));
            return Ok(ExprTy::Fixed);
        }
        if name.ends_with("Dimension::px") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            if t != ExprTy::Fixed {
                self.emit(Inst::op(Op::FixedFromInt));
            }
            self.emit(Inst::op(Op::MakeDimensionPx));
            return Ok(ExprTy::Dimension);
        }
        if name.ends_with("Color::rgba") && call.args.len() == 4 {
            for a in &call.args {
                self.compile_expr(a)?;
            }
            self.emit(Inst::op(Op::MakeColorRgba));
            return Ok(ExprTy::Color);
        }
        if name.ends_with("Color::rgb") && call.args.len() == 3 {
            for a in &call.args {
                self.compile_expr(a)?;
            }
            self.emit(Inst::new(Op::PushSmallI32, 0, 255));
            self.emit(Inst::op(Op::MakeColorRgba));
            return Ok(ExprTy::Color);
        }
        if name.ends_with("Transform::translate") && call.args.len() == 2 {
            for a in &call.args {
                let t = self.compile_expr(a)?;
                if t != ExprTy::Fixed {
                    self.emit(Inst::op(Op::FixedFromInt));
                }
            }
            self.emit(Inst::op(Op::MakeTransformTranslate));
            return Ok(ExprTy::Unknown);
        }
        if name.ends_with("Transform::scale") && call.args.len() == 2 {
            for a in &call.args {
                let t = self.compile_expr(a)?;
                if t != ExprTy::Fixed {
                    self.emit(Inst::op(Op::FixedFromInt));
                }
            }
            self.emit(Inst::op(Op::MakeTransformScale));
            return Ok(ExprTy::Unknown);
        }
        if name.ends_with("Padding::all") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            if t != ExprTy::Fixed {
                self.emit(Inst::op(Op::FixedFromInt));
            }
            self.emit(Inst::op(Op::MakePaddingAll));
            return Ok(ExprTy::Unknown);
        }
        if name.ends_with("Padding::hv") && call.args.len() == 2 {
            for a in &call.args {
                let t = self.compile_expr(a)?;
                if t != ExprTy::Fixed {
                    self.emit(Inst::op(Op::FixedFromInt));
                }
            }
            self.emit(Inst::op(Op::MakePaddingHv));
            return Ok(ExprTy::Unknown);
        }
        if (name == "i32::from" || name == "u32::from" || name == "usize::from")
            && call.args.len() == 1
        {
            return self.compile_expr(&call.args[0]);
        }
        if (name == "Some" || name == "Option::Some" || name.ends_with("::Option::Some"))
            && call.args.len() == 1
        {
            self.compile_expr(&call.args[0])?;
            return Ok(ExprTy::Option);
        }
        if (name == "Ok" || name == "Result::Ok" || name.ends_with("::Result::Ok"))
            && call.args.len() == 1
        {
            self.compile_expr(&call.args[0])?;
            return Ok(ExprTy::Result);
        }
        if (name == "Err" || name == "Result::Err" || name.ends_with("::Result::Err"))
            && call.args.len() == 1
        {
            self.compile_expr(&call.args[0])?;
            self.emit(Inst::op(Op::WrapErr));
            return Ok(ExprTy::Result);
        }
        if (name == "String::new" || name.ends_with("::String::new")) && call.args.is_empty() {
            let sidx = self.lowerer.builder.add_str("");
            let c = self.lowerer.builder.add_const(Val::const_str(sidx));
            self.emit(Inst::new(Op::PushConst, 0, c));
            self.emit(Inst::op(Op::StrNew));
            return Ok(ExprTy::Str);
        }
        if (name == "String::from" || name.ends_with("::String::from")) && call.args.len() == 1 {
            self.compile_expr(&call.args[0])?;
            self.emit(Inst::op(Op::StrNew));
            return Ok(ExprTy::Str);
        }
        if (name == "Signal::new" || name.ends_with("::Signal::new")) && call.args.len() == 1 {
            self.compile_expr(&call.args[0])?;
            self.emit(Inst::op(Op::SignalNew));
            return Ok(ExprTy::Signal);
        }
        // Single-scalar payload enum constructor: `MyEnum::Variant(payload_expr)`
        if let Some((ty_name, var_name)) = name.rsplit_once("::")
            && call.args.len() == 1
            && let Some((type_id, disc)) = self
                .lowerer
                .enums
                .get(ty_name)
                .and_then(|m| m.variants.get(var_name).map(|&(d, _)| (m.type_id, d)))
        {
            self.compile_expr(&call.args[0])?;
            self.emit(Inst::new(Op::MakeEnumPayload, 0, disc as u16));
            return Ok(ExprTy::Enum(type_id));
        }

        // Const-evaluable builtin calls
        if let Ok(c) = self.lowerer.eval_const_call(call) {
            return self.emit_const_value(&c);
        }

        // Local or cross-file helper function call
        if let Some(meta) = self.lowerer.fns.get(&name).copied() {
            for a in &call.args {
                self.compile_expr(a)?;
            }
            self.emit(Inst::new(Op::Call, call.args.len() as u8, meta.fn_idx));
            return Ok(meta.ret_ty);
        }

        Err(CompileError::UndefinedSymbol { name })
    }

    fn compile_method_call(&mut self, mc: &ExprMethodCall) -> Result<ExprTy, CompileError> {
        let mname = mc.method.to_string();

        // 1. Model method call (`state.inc()`, `state.add(5)`, `self.helper()`)
        if let Expr::Path(p) = mc.receiver.as_ref() {
            let recv = path_to_string(&p.path);
            let local_model = if recv == "self" {
                self.self_model.as_ref().map(|(m, _)| m.clone())
            } else {
                self.compose_env
                    .as_ref()
                    .and_then(|e| match e.model_params.get(&recv) {
                        Some(ModelBinding::Local(m)) => Some(m.clone()),
                        _ => None,
                    })
            };
            if let Some(model_name) = local_model {
                // Method call OR observed field getter (in mirui, `model.count()` reads observed field `count`!)
                if let Some(&(fn_idx, _mut_self, ret_ty)) = self
                    .lowerer
                    .models
                    .get(&model_name)
                    .and_then(|m| m.methods.get(&mname))
                {
                    for a in &mc.args {
                        self.compile_expr(a)?;
                    }
                    self.emit(Inst::new(Op::Call, mc.args.len() as u8, fn_idx));
                    return Ok(ret_ty);
                }
                if mc.args.is_empty()
                    && let Some((slot_idx, (fidx, fty))) = self
                        .lowerer
                        .models
                        .get(&model_name)
                        .and_then(|m| m.fields.get(&mname).copied().map(|f| (m.slot_index, f)))
                {
                    let op = if self.mut_self {
                        Op::ModelLoadFieldUntracked
                    } else {
                        Op::ModelLoadField
                    };
                    self.emit(Inst::new(op, slot_idx, fidx));
                    return Ok(fty);
                }
            }
            // Host model method call (encodes `(imp_idx: 5b) | (argc: 3b << 5)` in `aux`)
            if let Some(ModelBinding::Host(_, imp_idx)) = self
                .compose_env
                .as_ref()
                .and_then(|e| e.model_params.get(&recv))
                .cloned()
            {
                if imp_idx >= 32 {
                    return Err(CompileError::Unsupported {
                        detail: "module exceeds 32 host model imports".into(),
                    });
                }
                if mc.args.len() > 7 {
                    return Err(CompileError::Unsupported {
                        detail: "host model method supports at most 7 arguments".into(),
                    });
                }
                for a in &mc.args {
                    self.compile_expr(a)?;
                }
                self.lowerer.capabilities =
                    self.lowerer.capabilities.union(CapabilityMask::HOST_WRITE);
                let slot = host_field_slot_hint(&mname);
                let aux = (imp_idx as u8) | ((mc.args.len() as u8) << 5);
                self.emit(Inst::new(Op::HostModelCallMethod, aux, slot));
                return Ok(ExprTy::Unknown);
            }
        }

        // 1b. Event methods (`ev.text()`, `ev.route()`, `ev.index()`)
        if let Expr::Path(p) = mc.receiver.as_ref()
            && self.event_param.as_deref() == Some(path_to_string(&p.path).as_str())
            && mc.args.is_empty()
            && mname == "text"
        {
            self.emit(Inst::new(Op::LoadEventField, 0, 0));
            return Ok(ExprTy::Str);
        }

        // 1c. In-place String field mutations on `self.<field>.clear()` / `self.<field>.push_str(s)`
        if matches!(mname.as_str(), "clear" | "push_str")
            && let Expr::Field(f) = mc.receiver.as_ref()
            && let Expr::Path(p) = f.base.as_ref()
            && path_to_string(&p.path) == "self"
            && let syn::Member::Named(field_ident) = &f.member
            && let Some((ref model_name, slot_idx)) = self.self_model.clone()
            && let Some(&(fidx, ExprTy::Str)) = self
                .lowerer
                .models
                .get(model_name)
                .and_then(|m| m.fields.get(&field_ident.to_string()))
        {
            // Ensure the model field holds a live StringSlot (upgrade ConstStr on first mutation)
            self.emit(Inst::new(Op::ModelLoadFieldUntracked, slot_idx, fidx));
            if mname == "clear" && mc.args.is_empty() {
                let sidx = self.lowerer.builder.add_str("");
                let c = self.lowerer.builder.add_const(Val::const_str(sidx));
                self.emit(Inst::op(Op::Pop));
                self.emit(Inst::new(Op::PushConst, 0, c));
                self.emit(Inst::new(Op::ModelStoreField, slot_idx, fidx));
                return Ok(ExprTy::Unit);
            }
            if mname == "push_str" && mc.args.len() == 1 {
                // Format `format_args!("{}{}", self.field, suffix)` into scratch, then store in-place
                // into the model's pooled StringSlot (reuses slot capacity with 0 steady-state allocs!).
                self.compile_expr(&mc.args[0])?;
                let fmt_idx = self.lowerer.builder.add_format_spec(vec![
                    FormatPart::arg_padded(0, 0),
                    FormatPart::arg_padded(1, 0),
                ]);
                self.emit(Inst::new(Op::FormatToScratch, 2, fmt_idx));
                self.emit(Inst::new(Op::ModelStoreField, slot_idx, fidx));
                return Ok(ExprTy::Unit);
            }
        }

        // 2. Signal, Option, Result, String, construction-event, and builtin scalar methods
        let rty = self.compile_expr(&mc.receiver)?;
        match mname.as_str() {
            "get" | "get_untracked" if rty == ExprTy::Signal && mc.args.is_empty() => {
                self.emit(Inst::op(Op::SignalGet));
                Ok(ExprTy::Unknown)
            }
            "set" if rty == ExprTy::Signal && mc.args.len() == 1 => {
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::op(Op::SignalSet));
                Ok(ExprTy::Unit)
            }
            "update" if rty == ExprTy::Signal && mc.args.len() == 1 => {
                if let Expr::Closure(ExprClosure { inputs, body, .. }) = &mc.args[0] {
                    let param_name = inputs
                        .first()
                        .and_then(|pat| match pat {
                            Pat::Ident(pi) => Some(pi.ident.to_string()),
                            _ => None,
                        })
                        .ok_or_else(|| CompileError::Unsupported {
                            detail: "`Signal::update` closure requires one identifier parameter"
                                .into(),
                        })?;
                    self.emit(Inst::op(Op::Dup));
                    self.emit(Inst::op(Op::SignalGet));
                    let pslot = self.alloc_local(param_name, ExprTy::Unknown)?;
                    self.emit(Inst::new(Op::StoreLocal, pslot, 0));
                    self.compile_expr(body)?;
                    self.emit(Inst::op(Op::SignalSet));
                    Ok(ExprTy::Unit)
                } else {
                    Err(CompileError::Unsupported {
                        detail: "`Signal::update` expects a closure `|v| ...`".into(),
                    })
                }
            }
            "is_none" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsNone));
                Ok(ExprTy::Bool)
            }
            "is_some" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsSome));
                Ok(ExprTy::Bool)
            }
            "is_ok" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsOk));
                Ok(ExprTy::Bool)
            }
            "is_err" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsErr));
                Ok(ExprTy::Bool)
            }
            "unwrap_or" if mc.args.len() == 1 => {
                self.emit(Inst::op(Op::Dup));
                if rty == ExprTy::Result {
                    self.emit(Inst::op(Op::IsErr));
                } else {
                    self.emit(Inst::op(Op::IsNone));
                }
                let jmp_keep = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::op(Op::Pop));
                let def_ty = self.compile_expr(&mc.args[0])?;
                let keep_pc = self.code.len();
                self.patch_jump(jmp_keep, keep_pc);
                Ok(def_ty)
            }
            "as_str" if rty == ExprTy::Str && mc.args.is_empty() => Ok(ExprTy::Str),
            "to_string" | "to_owned" | "into" if rty == ExprTy::Str && mc.args.is_empty() => {
                Ok(ExprTy::Str)
            }
            "len" if rty == ExprTy::Str && mc.args.is_empty() => {
                self.emit(Inst::op(Op::StrLen));
                Ok(ExprTy::U32)
            }
            "is_empty" if rty == ExprTy::Str && mc.args.is_empty() => {
                self.emit(Inst::op(Op::StrLen));
                self.emit(Inst::new(Op::PushSmallI32, 0, 0));
                self.emit(Inst::op(Op::Eq));
                Ok(ExprTy::Bool)
            }
            "clear" if rty == ExprTy::Str && mc.args.is_empty() => {
                self.emit(Inst::op(Op::StrClear));
                Ok(ExprTy::Unit)
            }
            "push_str" if rty == ExprTy::Str && mc.args.len() == 1 => {
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::op(Op::StrPush));
                Ok(ExprTy::Unit)
            }
            "route" | "index" if mc.args.is_empty() => Ok(ExprTy::U32),
            "to_int" if mc.args.is_empty() => {
                if rty == ExprTy::Fixed {
                    self.emit(Inst::op(Op::FixedToInt));
                }
                Ok(ExprTy::I32)
            }
            "wrapping_add" | "saturating_add" if mc.args.len() == 1 => {
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::op(Op::Add));
                Ok(rty)
            }
            "wrapping_sub" | "saturating_sub" if mc.args.len() == 1 => {
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::op(Op::Sub));
                Ok(rty)
            }
            "min" if mc.args.len() == 1 => {
                let tmp_a = self.alloc_local(format!("__min_a_{}", self.next_local), rty)?;
                let tmp_b = self.alloc_local(format!("__min_b_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, tmp_a, 0));
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::new(Op::StoreLocal, tmp_b, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                self.emit(Inst::op(Op::Lt));
                let j_else = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                let else_pc = self.code.len();
                self.patch_jump(j_else, else_pc);
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                let end_pc = self.code.len();
                self.patch_jump(j_end, end_pc);
                Ok(rty)
            }
            "max" if mc.args.len() == 1 => {
                let tmp_a = self.alloc_local(format!("__max_a_{}", self.next_local), rty)?;
                let tmp_b = self.alloc_local(format!("__max_b_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, tmp_a, 0));
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::new(Op::StoreLocal, tmp_b, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                self.emit(Inst::op(Op::Gt));
                let j_else = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                let else_pc = self.code.len();
                self.patch_jump(j_else, else_pc);
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                let end_pc = self.code.len();
                self.patch_jump(j_end, end_pc);
                Ok(rty)
            }
            "clamp" if mc.args.len() == 2 => {
                let v = self.alloc_local(format!("__cl_v_{}", self.next_local), rty)?;
                let lo = self.alloc_local(format!("__cl_lo_{}", self.next_local), rty)?;
                let hi = self.alloc_local(format!("__cl_hi_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, v, 0));
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::new(Op::StoreLocal, lo, 0));
                self.compile_expr(&mc.args[1])?;
                self.emit(Inst::new(Op::StoreLocal, hi, 0));
                // if v < lo { lo } else if v > hi { hi } else { v }
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                self.emit(Inst::new(Op::LoadLocal, lo, 0));
                self.emit(Inst::op(Op::Lt));
                let j1 = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, lo, 0));
                let j_end1 = self.emit(Inst::new(Op::Jump, 0, 0));
                let p1 = self.code.len();
                self.patch_jump(j1, p1);
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                self.emit(Inst::new(Op::LoadLocal, hi, 0));
                self.emit(Inst::op(Op::Gt));
                let j2 = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, hi, 0));
                let j_end2 = self.emit(Inst::new(Op::Jump, 0, 0));
                let p2 = self.code.len();
                self.patch_jump(j2, p2);
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                let end = self.code.len();
                self.patch_jump(j_end1, end);
                self.patch_jump(j_end2, end);
                Ok(rty)
            }
            "abs" if mc.args.is_empty() => {
                let v = self.alloc_local(format!("__abs_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, v, 0));
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                if rty == ExprTy::Fixed {
                    let z = self.lowerer.builder.add_const(Val::fixed(Fixed::ZERO));
                    self.emit(Inst::new(Op::PushConst, 0, z));
                } else {
                    self.emit(Inst::new(Op::PushSmallI32, 0, 0));
                }
                self.emit(Inst::op(Op::Lt));
                let j_pos = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                self.emit(Inst::op(Op::Neg));
                let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                let p_pos = self.code.len();
                self.patch_jump(j_pos, p_pos);
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                let end = self.code.len();
                self.patch_jump(j_end, end);
                Ok(rty)
            }
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported method call `.{mname}(...)`"),
            }),
        }
    }

    fn compile_if(&mut self, expr_if: &ExprIf) -> Result<ExprTy, CompileError> {
        let jmp_else = if let Expr::Let(expr_let) = expr_if.cond.as_ref() {
            let scrut_ty = self.compile_expr(&expr_let.expr)?;
            let scrut_slot = self.alloc_local(format!("__iflet_{}", self.next_local), scrut_ty)?;
            self.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));
            let mut fail_jumps = Vec::new();
            self.emit_pat_check(scrut_slot, scrut_ty, &expr_let.pat, &mut fail_jumps)?;
            fail_jumps
        } else {
            self.compile_expr(&expr_if.cond)?;
            vec![self.emit(Inst::new(Op::JumpIfFalse, 0, 0))]
        };
        let then_ty = self.compile_block_value(&expr_if.then_branch)?;
        if let Some((_, else_expr)) = &expr_if.else_branch {
            let jmp_end = self.emit(Inst::new(Op::Jump, 0, 0));
            let else_pc = self.code.len();
            for j in jmp_else {
                self.patch_jump(j, else_pc);
            }
            let else_ty = self.compile_expr(else_expr)?;
            let end_pc = self.code.len();
            self.patch_jump(jmp_end, end_pc);
            Ok(if then_ty != ExprTy::Unit {
                then_ty
            } else {
                else_ty
            })
        } else {
            let end_pc = self.code.len();
            for j in jmp_else {
                self.patch_jump(j, end_pc);
            }
            Ok(ExprTy::Unit)
        }
    }

    fn compile_match(&mut self, expr_match: &ExprMatch) -> Result<ExprTy, CompileError> {
        let scrut_ty = self.compile_expr(&expr_match.expr)?;
        let scrut_slot = self.alloc_local(format!("__match_{}", self.next_local), scrut_ty)?;
        self.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));

        let mut end_jumps = Vec::new();
        let mut result_ty = ExprTy::Unit;

        for arm in &expr_match.arms {
            let mut fail_jumps = Vec::new();
            let is_wildcard =
                self.emit_pat_check(scrut_slot, scrut_ty, &arm.pat, &mut fail_jumps)?;
            let body_ty = self.compile_expr(&arm.body)?;
            if body_ty != ExprTy::Unit {
                result_ty = body_ty;
            }
            end_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
            let next_arm_pc = self.code.len();
            for j in fail_jumps {
                self.patch_jump(j, next_arm_pc);
            }
            if is_wildcard {
                break;
            }
        }
        let end_pc = self.code.len();
        for j in end_jumps {
            self.patch_jump(j, end_pc);
        }
        Ok(result_ty)
    }

    fn emit_pat_check(
        &mut self,
        scrut_slot: u8,
        scrut_ty: ExprTy,
        pat: &Pat,
        fail_jumps: &mut Vec<usize>,
    ) -> Result<bool, CompileError> {
        match pat {
            Pat::Wild(_) => Ok(true),
            Pat::Ident(pi) if pi.subpat.is_none() => {
                // Check if it's an enum unit variant or const first; otherwise bind local!
                let name = pi.ident.to_string();
                let synth_path = ExprPath {
                    attrs: vec![],
                    qself: None,
                    path: pi.ident.clone().into(),
                };
                if let Ok(c) = self.lowerer.eval_const_path(&synth_path) {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit_const_value(&c)?;
                    self.emit(Inst::op(Op::Eq));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    Ok(false)
                } else {
                    let slot = self.alloc_local(name, scrut_ty)?;
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::new(Op::StoreLocal, slot, 0));
                    Ok(true)
                }
            }
            Pat::Lit(pl) => {
                self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                let lit_ty = self.compile_lit(pl)?;
                let eq_op = if lit_ty == ExprTy::Str || scrut_ty == ExprTy::Str {
                    Op::StrEq
                } else {
                    Op::Eq
                };
                self.emit(Inst::op(eq_op));
                fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                Ok(false)
            }
            Pat::Path(pp) => {
                let pstr = path_to_string(&pp.path);
                if pstr == "None" || pstr == "Option::None" || pstr.ends_with("::Option::None") {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsNone));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    return Ok(false);
                }
                if let Some((ty_name, var_name)) = pstr.rsplit_once("::")
                    && let Some(meta) = self.lowerer.enums.get(ty_name)
                    && let Some(&(disc, None)) = meta.variants.get(var_name)
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::EnumDiscriminant));
                    let c = self.lowerer.builder.add_const(Val::u32(disc));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                    self.emit(Inst::op(Op::Eq));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    return Ok(false);
                }
                let c = self.lowerer.eval_const_path(pp)?;
                self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                self.emit_const_value(&c)?;
                self.emit(Inst::op(Op::Eq));
                fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                Ok(false)
            }
            Pat::TupleStruct(pts) => {
                let pstr = path_to_string(&pts.path);
                if (pstr == "Some" || pstr == "Option::Some" || pstr.ends_with("::Option::Some"))
                    && pts.elems.len() == 1
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsSome));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.alloc_local(pi.ident.to_string(), ExprTy::Unknown)?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => {
                            self.emit_pat_check(scrut_slot, ExprTy::Unknown, other, fail_jumps)
                        }
                    }
                } else if (pstr == "Ok" || pstr == "Result::Ok" || pstr.ends_with("::Result::Ok"))
                    && pts.elems.len() == 1
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsOk));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.alloc_local(pi.ident.to_string(), ExprTy::Unknown)?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => {
                            self.emit_pat_check(scrut_slot, ExprTy::Unknown, other, fail_jumps)
                        }
                    }
                } else if (pstr == "Err"
                    || pstr == "Result::Err"
                    || pstr.ends_with("::Result::Err"))
                    && pts.elems.len() == 1
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsErr));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    let unwrapped_slot = self
                        .alloc_local(format!("__err_val_{}", self.next_local), ExprTy::Unknown)?;
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::UnwrapErr));
                    self.emit(Inst::new(Op::StoreLocal, unwrapped_slot, 0));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.alloc_local(pi.ident.to_string(), ExprTy::Unknown)?;
                            self.emit(Inst::new(Op::LoadLocal, unwrapped_slot, 0));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => {
                            self.emit_pat_check(unwrapped_slot, ExprTy::Unknown, other, fail_jumps)
                        }
                    }
                } else if pts.elems.len() == 1
                    && let Some((ty_name, var_name)) = pstr.rsplit_once("::")
                    && let Some((disc, payload_ty)) = self
                        .lowerer
                        .enums
                        .get(ty_name)
                        .and_then(|m| m.variants.get(var_name).copied())
                {
                    let inner_ty = payload_ty.unwrap_or(ExprTy::Unknown);
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::EnumDiscriminant));
                    let c = self.lowerer.builder.add_const(Val::u32(disc));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                    self.emit(Inst::op(Op::Eq));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.alloc_local(pi.ident.to_string(), inner_ty)?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::op(Op::EnumUnwrapPayload));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => {
                            let unwrapped_slot = self
                                .alloc_local(format!("__enum_val_{}", self.next_local), inner_ty)?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::op(Op::EnumUnwrapPayload));
                            self.emit(Inst::new(Op::StoreLocal, unwrapped_slot, 0));
                            self.emit_pat_check(unwrapped_slot, inner_ty, other, fail_jumps)
                        }
                    }
                } else {
                    Err(CompileError::Unsupported {
                        detail: format!(
                            "unsupported tuple-struct match pattern `{}`",
                            quote::quote!(#pts)
                        ),
                    })
                }
            }
            Pat::Or(por) => {
                let mut match_jumps = Vec::new();
                for case in &por.cases {
                    let mut sub_fails = Vec::new();
                    self.emit_pat_check(scrut_slot, scrut_ty, case, &mut sub_fails)?;
                    match_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
                    let next = self.code.len();
                    for j in sub_fails {
                        self.patch_jump(j, next);
                    }
                }
                fail_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
                let body_pc = self.code.len();
                for j in match_jumps {
                    self.patch_jump(j, body_pc);
                }
                Ok(false)
            }
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported match pattern `{}`", quote::quote!(#pat)),
            }),
        }
    }

    fn compile_while(&mut self, w: &syn::ExprWhile) -> Result<ExprTy, CompileError> {
        let loop_start = self.code.len();
        self.compile_expr(&w.cond)?;
        let jmp_exit = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
        self.loops.push(LoopTarget {
            continue_pc: Some(loop_start),
            continue_jumps: Vec::new(),
            break_jumps: vec![jmp_exit],
        });
        let body_ty = self.compile_block_value(&w.body)?;
        if body_ty != ExprTy::Unit {
            self.emit(Inst::op(Op::Pop));
        }
        self.emit(Inst::new(Op::Jump, 0, loop_start as u16));
        let end_pc = self.code.len();
        let target = self.loops.pop().unwrap();
        for j in target.break_jumps {
            self.patch_jump(j, end_pc);
        }
        Ok(ExprTy::Unit)
    }

    fn compile_for_loop(&mut self, fl: &syn::ExprForLoop) -> Result<ExprTy, CompileError> {
        let Pat::Ident(pi) = fl.pat.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "`for` loop pattern must be a simple identifier".into(),
            });
        };
        let Expr::Range(range) = fl.expr.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "`for` loop iterable must be an integer range `a..b` or `a..=b`".into(),
            });
        };
        let iter_slot = self.alloc_local(pi.ident.to_string(), ExprTy::I32)?;
        let end_slot = self.alloc_local(format!("__end_{}", self.next_local), ExprTy::I32)?;
        if let Some(start) = &range.start {
            self.compile_expr(start)?;
        } else {
            self.emit(Inst::new(Op::PushSmallI32, 0, 0));
        }
        self.emit(Inst::new(Op::StoreLocal, iter_slot, 0));
        let end_expr = range
            .end
            .as_ref()
            .ok_or_else(|| CompileError::Unsupported {
                detail: "`for` range requires an upper bound".into(),
            })?;
        self.compile_expr(end_expr)?;
        self.emit(Inst::new(Op::StoreLocal, end_slot, 0));

        let cond_pc = self.code.len();
        self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
        self.emit(Inst::new(Op::LoadLocal, end_slot, 0));
        let cmp = match range.limits {
            syn::RangeLimits::Closed(_) => Op::Le,
            syn::RangeLimits::HalfOpen(_) => Op::Lt,
        };
        self.emit(Inst::op(cmp));
        let jmp_exit = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
        self.loops.push(LoopTarget {
            continue_pc: None,
            continue_jumps: Vec::new(),
            break_jumps: vec![jmp_exit],
        });
        let body_ty = self.compile_block_value(&fl.body)?;
        if body_ty != ExprTy::Unit {
            self.emit(Inst::op(Op::Pop));
        }
        let inc_pc = self.code.len();
        let continue_jumps = core::mem::take(&mut self.loops.last_mut().unwrap().continue_jumps);
        for j in continue_jumps {
            self.patch_jump(j, inc_pc);
        }
        // i += 1
        self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
        self.emit(Inst::new(Op::PushSmallI32, 0, 1));
        self.emit(Inst::op(Op::Add));
        self.emit(Inst::new(Op::StoreLocal, iter_slot, 0));
        self.emit(Inst::new(Op::Jump, 0, cond_pc as u16));

        let end_pc = self.code.len();
        let target = self.loops.pop().unwrap();
        for j in target.break_jumps {
            self.patch_jump(j, end_pc);
        }
        Ok(ExprTy::Unit)
    }

    fn compile_const_array_index(
        &mut self,
        arr: &Expr,
        idx: &Expr,
    ) -> Result<ExprTy, CompileError> {
        let Expr::Path(p) = arr else {
            return Err(CompileError::Unsupported {
                detail: "only const array indexing is supported".into(),
            });
        };
        let Some(ConstValue::Array(items)) =
            self.lowerer.consts.get(&path_to_string(&p.path)).cloned()
        else {
            return Err(CompileError::UndefinedSymbol {
                name: path_to_string(&p.path),
            });
        };
        // Compile runtime index as a switch over `0..items.len()`
        self.compile_expr(idx)?;
        let idx_slot = self.alloc_local(format!("__idx_{}", self.next_local), ExprTy::I32)?;
        self.emit(Inst::new(Op::StoreLocal, idx_slot, 0));
        let mut end_jumps = Vec::new();
        let mut out_ty = ExprTy::Unknown;
        for (i, item) in items.iter().enumerate() {
            self.emit(Inst::new(Op::LoadLocal, idx_slot, 0));
            self.emit(Inst::new(Op::PushSmallI32, 0, i as u16));
            self.emit(Inst::op(Op::Eq));
            let jf = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
            out_ty = self.emit_const_value(item)?;
            end_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
            let next = self.code.len();
            self.patch_jump(jf, next);
        }
        if let Some(first) = items.first() {
            out_ty = self.emit_const_value(first)?;
        }
        let end = self.code.len();
        for j in end_jumps {
            self.patch_jump(j, end);
        }
        Ok(out_ty)
    }

    fn compile_macro(&mut self, m: &ExprMacro) -> Result<ExprTy, CompileError> {
        let mname = m
            .mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        match mname.as_str() {
            "format" | "format_args" => self.compile_format_macro(&m.mac.tokens),
            "matches" => {
                let args = Punctuated::<Expr, Token![,]>::parse_terminated
                    .parse2(m.mac.tokens.clone())
                    .map_err(|e| CompileError::Parse {
                        file: "matches!".into(),
                        message: e.to_string(),
                    })?;
                if args.len() == 2 {
                    self.compile_expr(&args[0])?;
                    self.compile_expr(&args[1])?;
                    self.emit(Inst::op(Op::Eq));
                    Ok(ExprTy::Bool)
                } else {
                    Err(CompileError::Unsupported {
                        detail: "unsupported matches! form".into(),
                    })
                }
            }
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported macro `{mname}!` in expression"),
            }),
        }
    }

    fn compile_format_macro(
        &mut self,
        tokens: &proc_macro2::TokenStream,
    ) -> Result<ExprTy, CompileError> {
        let args = Punctuated::<Expr, Token![,]>::parse_terminated
            .parse2(tokens.clone())
            .map_err(|e| CompileError::Parse {
                file: "format_args!".into(),
                message: e.to_string(),
            })?;
        let mut iter = args.into_iter();
        let fmt_expr = iter.next().ok_or_else(|| CompileError::Unsupported {
            detail: "format_args! requires a format string literal".into(),
        })?;
        let Expr::Lit(ExprLit {
            lit: Lit::Str(fmt_lit),
            ..
        }) = fmt_expr
        else {
            return Err(CompileError::Unsupported {
                detail: "format_args! first argument must be a string literal".into(),
            });
        };
        let fmt_str = fmt_lit.value();
        let positional_args: Vec<Expr> = iter.collect();
        let mut arg_exprs: Vec<Expr> = Vec::new();
        let mut parts: Vec<FormatPart> = Vec::new();
        let mut next_pos = 0usize;

        let mut cur_lit = String::new();
        let bytes = fmt_str.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    cur_lit.push('{');
                    i += 2;
                    continue;
                }
                if !cur_lit.is_empty() {
                    let sidx = self.lowerer.builder.add_str(&cur_lit);
                    parts.push(FormatPart::Literal { str_idx: sidx });
                    cur_lit.clear();
                }
                let close = fmt_str[i + 1..]
                    .find('}')
                    .ok_or_else(|| CompileError::Parse {
                        file: "format_args!".into(),
                        message: "unclosed `{` in format string".into(),
                    })?;
                let spec = &fmt_str[i + 1..i + 1 + close];
                i += close + 2;

                let (name_part, fmt_part) = spec.split_once(':').unwrap_or((spec, ""));
                let (width, flags) = parse_format_spec_flags(fmt_part)?;
                let arg_idx = arg_exprs.len() as u8;
                if name_part.is_empty() {
                    let expr = positional_args.get(next_pos).cloned().ok_or_else(|| {
                        CompileError::Parse {
                            file: "format_args!".into(),
                            message: "missing positional format argument".into(),
                        }
                    })?;
                    next_pos += 1;
                    arg_exprs.push(expr);
                } else if let Ok(explicit_pos) = name_part.parse::<usize>() {
                    let expr = positional_args.get(explicit_pos).cloned().ok_or_else(|| {
                        CompileError::Parse {
                            file: "format_args!".into(),
                            message: "positional format index out of bounds".into(),
                        }
                    })?;
                    arg_exprs.push(expr);
                } else {
                    // Named interpolation `{var}`
                    let expr: Expr =
                        syn::parse_str(name_part).map_err(|e| CompileError::Parse {
                            file: "format_args!".into(),
                            message: e.to_string(),
                        })?;
                    arg_exprs.push(expr);
                }
                parts.push(FormatPart::Arg {
                    arg_idx,
                    width,
                    flags,
                });
            } else if bytes[i] == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                cur_lit.push('}');
                i += 2;
            } else {
                let ch = fmt_str[i..].chars().next().unwrap();
                cur_lit.push(ch);
                i += ch.len_utf8();
            }
        }
        if !cur_lit.is_empty() {
            let sidx = self.lowerer.builder.add_str(&cur_lit);
            parts.push(FormatPart::Literal { str_idx: sidx });
        }

        let fmt_idx = self.lowerer.builder.add_format_spec(parts);
        let argc = arg_exprs.len() as u8;
        for expr in &arg_exprs {
            self.compile_expr(expr)?;
        }
        self.emit(Inst::new(Op::FormatToScratch, argc, fmt_idx));
        Ok(ExprTy::Str)
    }
}

pub fn lower_program(program: &ProgramIr) -> Result<LowerResult, CompileError> {
    Lowerer::new(&[]).lower_program(program)
}

pub fn lower_program_with_extensions(
    program: &ProgramIr,
    extensions: &[&'static ExtensionSchema],
) -> Result<LowerResult, CompileError> {
    Lowerer::new(extensions).lower_program(program)
}

fn find_ui_macro_in_block(block: &Block) -> Result<Option<UiTreeIr>, CompileError> {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Macro(m) if m.mac.path.is_ident("ui") => {
                let tree = parse_ui(m.mac.tokens.clone()).map_err(|e| CompileError::Parse {
                    file: "ui!".into(),
                    message: e.to_string(),
                })?;
                return Ok(Some(tree));
            }
            Stmt::Expr(expr, _) => {
                if let Some(tree) = find_ui_macro_in_expr(expr)? {
                    return Ok(Some(tree));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

fn find_ui_macro_in_expr(expr: &Expr) -> Result<Option<UiTreeIr>, CompileError> {
    match expr {
        Expr::Macro(m) if m.mac.path.is_ident("ui") => {
            let tree = parse_ui(m.mac.tokens.clone()).map_err(|e| CompileError::Parse {
                file: "ui!".into(),
                message: e.to_string(),
            })?;
            Ok(Some(tree))
        }
        Expr::Block(b) => find_ui_macro_in_block(&b.block),
        _ => Ok(None),
    }
}

fn encode_layout_dep(builder: &mut ModuleBuilder, dep: &Dependency) -> (u8, u16) {
    let axis = match dep.axis {
        Axis::Width => 0u8,
        Axis::Height => 1u8,
    };
    let named_str = match &dep.source {
        Source::Nearest => u16::MAX,
        Source::Named(name) => builder.add_str(name),
    };
    (axis, named_str)
}

fn extract_str_or_ident(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Str(s), ..
        }) => Some(s.value()),
        Expr::Path(p) => Some(path_to_string(&p.path)),
        Expr::Call(call) => {
            if let Some(arg) = call.args.first() {
                extract_str_or_ident(arg)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn path_to_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn type_short_name(ty: &Type) -> String {
    match ty {
        Type::Path(tp) => tp
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default(),
        Type::Tuple(t) if t.elems.is_empty() => "()".into(),
        Type::Reference(r) => format!("&{}", type_short_name(&r.elem)),
        _ => String::new(),
    }
}

fn return_type_short_name(ret: &ReturnType) -> String {
    match ret {
        ReturnType::Default => "()".into(),
        ReturnType::Type(_, ty) => type_short_name(ty),
    }
}

fn default_val_for_ty(ty: ExprTy) -> Val {
    match ty {
        ExprTy::Bool => Val::bool(false),
        ExprTy::I32 => Val::i32(0),
        ExprTy::U32 => Val::u32(0),
        ExprTy::Fixed => Val::fixed(Fixed::ZERO),
        ExprTy::Color => Val::color(Color::rgba(0, 0, 0, 0)),
        ExprTy::ColorToken => Val::builtin_color_token(ColorTokenId::Primary),
        ExprTy::Dimension => Val::dimension_auto(),
        ExprTy::Enum(type_id) => Val::enum_val(type_id, 0),
        ExprTy::Option => Val::NONE,
        _ => Val::UNIT,
    }
}

fn expected_ty_for_prop(prop: PropId) -> ExprTy {
    match prop {
        PropId::Width
        | PropId::Height
        | PropId::MinWidth
        | PropId::MinHeight
        | PropId::MaxWidth
        | PropId::MaxHeight
        | PropId::Left
        | PropId::Top
        | PropId::RowGap
        | PropId::ColumnGap => ExprTy::Dimension,
        PropId::BorderWidth
        | PropId::SliderValue
        | PropId::ProgressValue
        | PropId::LazyListExtent => ExprTy::Fixed,
        PropId::SwitchOn | PropId::CheckboxChecked | PropId::Visible => ExprTy::Bool,
        PropId::LazyListItems | PropId::FontSize | PropId::Page | PropId::MirrorFade => ExprTy::U32,
        PropId::BackgroundColor | PropId::BorderColor | PropId::TextColor => ExprTy::Color,
        PropId::TextContent
        | PropId::ImageSource
        | PropId::Class
        | PropId::FontFamily
        | PropId::Paragraph
        | PropId::PageTransition
        | PropId::MirrorSource => ExprTy::Str,
        _ => ExprTy::Unknown,
    }
}

fn parse_format_spec_flags(fmt_part: &str) -> Result<(u8, u8), CompileError> {
    if fmt_part.is_empty() {
        return Ok((0, 0));
    }
    let mut rest = fmt_part;
    let mut flags: u8 = 0;

    if let Some(after) = rest.strip_prefix('+') {
        flags |= FormatPart::FMT_SIGN_PLUS;
        rest = after;
    }

    if let Some(before) = rest.strip_suffix('x') {
        flags |= FormatPart::FMT_KIND_LOWER_HEX;
        rest = before;
    } else if let Some(before) = rest.strip_suffix('X') {
        flags |= FormatPart::FMT_KIND_UPPER_HEX;
        rest = before;
    } else if let Some(before) = rest.strip_suffix('b') {
        flags |= FormatPart::FMT_KIND_BIN;
        rest = before;
    }

    let (width_part, prec_part) = match rest.split_once('.') {
        Some((w, p)) => (w, Some(p)),
        None => (rest, None),
    };

    if let Some(p_str) = prec_part {
        let prec: u8 = p_str.parse().map_err(|_| CompileError::Unsupported {
            detail: format!("unsupported format precision `:{fmt_part}`"),
        })?;
        if prec > 6 {
            return Err(CompileError::Unsupported {
                detail: format!("format precision `:.{prec}` exceeds maximum of 6 decimal places"),
            });
        }
        flags |= FormatPart::encode_precision(Some(prec));
    }

    let width = if width_part.is_empty() {
        0
    } else if let Some(after_zero) = width_part.strip_prefix('0') {
        flags |= FormatPart::FMT_ZERO_PAD;
        if after_zero.is_empty() {
            0
        } else {
            after_zero
                .parse::<u8>()
                .map_err(|_| CompileError::Unsupported {
                    detail: format!("unsupported format specifier `:{fmt_part}`"),
                })?
        }
    } else {
        width_part
            .parse::<u8>()
            .map_err(|_| CompileError::Unsupported {
                detail: format!("unsupported format specifier `:{fmt_part}`"),
            })?
    };

    Ok((width, flags))
}

fn expected_ty_for_value_kind(kind: PropValueKind) -> ExprTy {
    match kind {
        PropValueKind::Bool => ExprTy::Bool,
        PropValueKind::U16 | PropValueKind::U32 | PropValueKind::U64 => ExprTy::U32,
        PropValueKind::Fixed => ExprTy::Fixed,
        PropValueKind::ThemedColor | PropValueKind::OptionalThemedColor => ExprTy::Color,
        PropValueKind::Dimension => ExprTy::Dimension,
        PropValueKind::FontSize => ExprTy::U32,
        PropValueKind::Str => ExprTy::Str,
        _ => ExprTy::Unknown,
    }
}

fn coerce_const_for_value_kind(kind: PropValueKind, val: Val) -> Val {
    match kind {
        PropValueKind::Fixed => val
            .as_i32()
            .map(|i| Val::fixed(Fixed::from_int(i)))
            .unwrap_or(val),
        PropValueKind::U16 | PropValueKind::U32 | PropValueKind::U64 | PropValueKind::FontSize => {
            val.as_i32()
                .map(|i| Val::u32(i.max(0) as u32))
                .unwrap_or(val)
        }
        _ => val,
    }
}

fn extract_localized_key(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Macro(m) if m.mac.path.is_ident("t") => {
            syn::parse2::<syn::LitStr>(m.mac.tokens.clone())
                .ok()
                .map(|s| s.value())
        }
        Expr::Call(call) => {
            if let Expr::Path(p) = call.func.as_ref() {
                let name = path_to_string(&p.path);
                if (name.ends_with("Localized::new") || name.ends_with("Localized::dynamic"))
                    && let Some(Expr::Lit(ExprLit {
                        lit: Lit::Str(s), ..
                    })) = call.args.first()
                {
                    return Some(s.value());
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_font_token_name(expr: &Expr) -> Option<String> {
    if let Expr::Call(call) = expr
        && let Expr::Path(p) = call.func.as_ref()
        && path_to_string(&p.path).ends_with("FontToken::dynamic")
        && let Some(Expr::Lit(ExprLit {
            lit: Lit::Str(s), ..
        })) = call.args.first()
    {
        return Some(s.value());
    }
    None
}

fn coerce_const_for_prop(prop: PropId, val: Val) -> Val {
    match prop {
        PropId::BorderWidth
        | PropId::BorderRadius
        | PropId::SliderValue
        | PropId::ProgressValue
        | PropId::LazyListExtent => {
            if let Ok(i) = val.as_i32() {
                Val::fixed(Fixed::from_int(i))
            } else {
                val
            }
        }
        PropId::LazyListItems | PropId::FontSize => {
            if let Ok(i) = val.as_i32() {
                Val::u32(i.max(0) as u32)
            } else {
                val
            }
        }
        _ => val,
    }
}

fn host_field_slot_hint(name: &str) -> u16 {
    (fnv1a64(name.as_bytes()) & 0xffff) as u16
}

fn path_tail(expr: &Expr) -> Option<String> {
    if let Expr::Path(p) = unwrap_expr_wrappers(expr) {
        p.path.segments.last().map(|s| s.ident.to_string())
    } else {
        None
    }
}

fn unwrap_expr_wrappers(mut expr: &Expr) -> &Expr {
    loop {
        match expr {
            Expr::Paren(p) => expr = &p.expr,
            Expr::Group(g) => expr = &g.expr,
            Expr::Block(b)
                if b.label.is_none()
                    && b.block.stmts.len() == 1
                    && matches!(b.block.stmts[0], Stmt::Expr(_, None)) =>
            {
                if let Stmt::Expr(inner, None) = &b.block.stmts[0] {
                    expr = inner;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    expr
}

fn collect_use_compose_aliases(
    uses: &[syn::ItemUse],
    out: &mut BTreeMap<String, (String, String)>,
) {
    fn walk(
        tree: &syn::UseTree,
        prefix: &mut Vec<String>,
        out: &mut BTreeMap<String, (String, String)>,
    ) {
        match tree {
            syn::UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                walk(&p.tree, prefix, out);
                prefix.pop();
            }
            syn::UseTree::Name(n) => {
                let item = n.ident.to_string();
                record_alias(prefix, &item, &item, out);
            }
            syn::UseTree::Rename(r) => {
                let item = r.ident.to_string();
                let alias = r.rename.to_string();
                record_alias(prefix, &item, &alias, out);
            }
            syn::UseTree::Group(g) => {
                for item in &g.items {
                    walk(item, prefix, out);
                }
            }
            syn::UseTree::Glob(_) => {}
        }
    }

    fn record_alias(
        prefix: &[String],
        item: &str,
        alias: &str,
        out: &mut BTreeMap<String, (String, String)>,
    ) {
        let Some(first) = prefix.first() else {
            return;
        };
        if matches!(
            first.as_str(),
            "mirui" | "mirvm" | "mirx" | "core" | "alloc" | "std" | "self" | "super" | "crate"
        ) {
            return;
        }
        if !item.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
            return;
        }
        let ns = prefix.join("::");
        out.insert(alias.to_string(), (ns, item.to_string()));
    }

    let mut prefix = Vec::new();
    for item_use in uses {
        walk(&item_use.tree, &mut prefix, out);
    }
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
