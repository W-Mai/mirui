//! Normalize Rust component syntax into schema-ordered enchant arguments.

use miril::module::ComponentStructIr;
use mirui::ecs::Entity;
use mirui::input::event::scroll::ScrollConfig;
use mirui::types::{Fixed, Transform3D};
use mirui::ui::OffscreenRender;
use mirui::ui::theme::ThemedColor;
use mirui::ui::widgets::{
    BackgroundBlur, DropGlow, DropShadow, FollowBounds, MirrorOf, TemporalMix,
};
use mirui_schema::anim::AnimTransitionSpec;
use mirui_schema::color::{BUILTIN_COLOR_TOKENS, ColorTokenId};
use mirui_schema::enchant::{EnchantArgDesc, EnchantId, enchant_by_name};
use mirui_schema::input::{PointerFocus, ScrollAxis, TouchAction};
use mirui_schema::prop::PropValueKind;
use mirui_schema::state::UserState;
use mirvm::format::{
    BlueprintOp, ComponentFieldSchema, FunctionFlags, Inst, OPTIONAL_COMPONENT_FIELD, Op,
};
use mirvm::val::{Val, ValTag};
use quote::format_ident;
use syn::{Expr, Fields, GenericArgument, Member, Path, PathArguments, Type, parse_quote};

use super::types::{
    ComposeEnv, ConstValue, ExprTy, default_val_for_ty, path_tail, path_to_string,
    unwrap_expr_wrappers,
};
use super::{FnCompiler, Lowerer};
use crate::error::CompileError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ComponentShape {
    Unit,
    Tuple,
    Named,
}

#[derive(Clone)]
pub(super) struct LocalField {
    pub(super) name: String,
    pub(super) ty: ExprTy,
    pub(super) optional: bool,
    pub(super) default: Val,
}

#[derive(Clone)]
pub(super) struct LocalComponentMeta {
    pub(super) type_id: u16,
    pub(super) shape: ComponentShape,
    pub(super) fields: Vec<LocalField>,
}

fn local_component_key(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.into()
    } else {
        format!("{module}::{name}")
    }
}

impl Lowerer {
    pub(super) fn register_motion_components(
        &mut self,
        animates: &[(String, miril::module::AnimateFnIr)],
    ) -> Result<(), CompileError> {
        for (prefix, animation) in animates {
            let name = local_component_key(prefix, &animation.component_name.to_string());
            if self.typed_animation(prefix, animation) {
                // The typed program declares it as a component holding the
                // `Motion` as a plain value.
                let component = &animation.component_name;
                let item: syn::ItemStruct =
                    syn::parse_quote!(struct #component(::mirui::anim::Motion););
                let ir = miril::module::ComponentStructIr {
                    name: component.clone(),
                    fields: item.fields,
                };
                self.register_local_components(&[(prefix.clone(), ir)])?;
                continue;
            }
            if self.components.contains_key(&name) || self.components.len() >= usize::from(u16::MAX)
            {
                return Err(CompileError::Unsupported {
                    detail: format!("cannot declare motion component '{name}'"),
                });
            }
            let field = ComponentFieldSchema {
                name_str_idx: self.builder.add_str("0"),
                ty_tag: ValTag::Handle as u8,
                enum_hash: 0,
                default_val: Val::NONE,
            };
            let type_id = self.builder.add_component(&name, vec![field]);
            self.components.insert(
                name,
                LocalComponentMeta {
                    type_id,
                    shape: ComponentShape::Tuple,
                    fields: vec![LocalField {
                        name: "0".into(),
                        ty: ExprTy::Motion,
                        optional: false,
                        default: Val::NONE,
                    }],
                },
            );
        }
        Ok(())
    }

    /// Whether the typed program holds the stepping system of `animation`
    /// (see [`miril::hir::animate`]).
    pub(super) fn typed_animation(
        &self,
        prefix: &str,
        animation: &miril::module::AnimateFnIr,
    ) -> bool {
        let Some((tp, _)) = &self.typed else {
            return false;
        };
        let name = super::ecs::qualify_local(
            prefix,
            &miril::hir::animate::system_name(&animation.fn_name.to_string()),
        );
        tp.fns.iter().any(|f| !f.prelude && f.name == name)
    }

    /// The slot count of field `index` of the component `name` when the
    /// typed pipeline holds that field as consecutive plain slots
    /// (`!matches!(repr, Ok(Repr::Direct))`: `Option`, `Result`, user `Adt`,
    /// or any multi-slot value such as `Transition` or `Motion`).
    fn typed_plain_field_slots(&self, name: &str, index: usize) -> Option<u16> {
        let (tp, apis) = self.typed.as_ref()?;
        let adt = tp.adts.iter().find(|a| {
            a.kind == miril::thir::AdtKind::Struct
                && name.rsplit("::").next() == Some(a.name.as_str())
        })?;
        let ty = &adt.variants.first()?.fields.get(index)?.ty;
        let catalog = mirui_schema::api::SliceCatalog(apis);
        let slots = crate::layout::Layout::new(tp)
            .with_catalog(&catalog)
            .slots(ty)
            .ok()
            .filter(|&n| n > 0)?;
        let is_plain = slots != 1
            || matches!(
                ty,
                miril::thir::Ty::Option(_)
                    | miril::thir::Ty::Result(_, _)
                    | miril::thir::Ty::Adt(_)
                    | miril::thir::Ty::Generic(_, _)
                    | miril::thir::Ty::Tuple(_)
                    | miril::thir::Ty::Array(_, _)
                    | miril::thir::Ty::Ref(_, _)
            );
        is_plain.then_some(slots)
    }

    /// One plain schema field per slot of a value the typed pipeline holds.
    fn plain_component_slots(
        &mut self,
        field_name: &str,
        slots: u16,
        wire: &mut Vec<ComponentFieldSchema>,
        fields: &mut Vec<LocalField>,
    ) {
        for k in 0..slots {
            let slot_name = if k == 0 {
                field_name.to_string()
            } else {
                format!("{field_name}#{k}")
            };
            wire.push(ComponentFieldSchema {
                name_str_idx: self.builder.add_str(&slot_name),
                ty_tag: mirvm::format::PLAIN_COMPONENT_FIELD,
                enum_hash: 0,
                default_val: Val::UNIT,
            });
            fields.push(LocalField {
                name: slot_name,
                ty: ExprTy::Unknown,
                optional: false,
                default: Val::UNIT,
            });
        }
    }

    pub(super) fn register_local_components(
        &mut self,
        components: &[(String, ComponentStructIr)],
    ) -> Result<(), CompileError> {
        if components.len() > usize::from(u16::MAX) {
            return Err(CompileError::Unsupported {
                detail: "too many module-local components".into(),
            });
        }
        for (prefix, component) in components {
            let name = local_component_key(prefix, &component.name.to_string());
            let invalid = |detail: &str| CompileError::Unsupported {
                detail: format!("module-local component `{name}` {detail}"),
            };
            if self.components.contains_key(&name) {
                return Err(invalid("is declared more than once"));
            }
            if component.fields.len() > usize::from(u8::MAX) {
                return Err(invalid("has more than 255 fields"));
            }
            let (mut fields, mut wire) = (Vec::new(), Vec::new());
            for (index, field) in component.fields.iter().enumerate() {
                let field_name = field
                    .ident
                    .as_ref()
                    .map_or_else(|| index.to_string(), ToString::to_string);
                if let Some(slots) = self.typed_plain_field_slots(&name, index) {
                    self.plain_component_slots(&field_name, slots, &mut wire, &mut fields);
                    continue;
                }
                let Type::Path(field_path) = &field.ty else {
                    return Err(invalid("requires scalar fields"));
                };
                let optional = field_path
                    .path
                    .segments
                    .last()
                    .is_some_and(|part| part.ident == "Option");
                let mut path = &field_path.path;
                if optional {
                    let segment = &path.segments[path.segments.len() - 1];
                    if let PathArguments::AngleBracketed(args) = &segment.arguments
                        && let Some(GenericArgument::Type(Type::Path(inner))) = args.args.first()
                    {
                        path = &inner.path;
                    }
                }
                let scalar = path_to_string(path);
                let tail = path
                    .segments
                    .last()
                    .map(|segment| segment.ident.to_string())
                    .unwrap_or_default();
                let ty = match tail.as_str() {
                    "bool" | "i32" | "u32" | "Fixed" | "Color" | "ColorToken" | "Dimension"
                    | "Entity" | "Transition" | "Str" | "String" => {
                        if tail == "String" {
                            ExprTy::Str
                        } else {
                            self.resolve_expr_ty(&tail)
                        }
                    }
                    _ => self
                        .enums
                        .get(&local_component_key(prefix, &scalar))
                        .or_else(|| {
                            self.enums
                                .get(scalar.strip_prefix("crate::").unwrap_or(&scalar))
                        })
                        .map_or(ExprTy::Unknown, |meta| ExprTy::Enum(meta.type_id)),
                };
                let wire_tag = match ty {
                    ExprTy::Bool => ValTag::Bool,
                    ExprTy::I32 => ValTag::I32,
                    ExprTy::U32 => ValTag::U32,
                    ExprTy::Fixed => ValTag::Fixed,
                    ExprTy::Color => ValTag::Color,
                    ExprTy::ColorToken => ValTag::BuiltinColorToken,
                    ExprTy::Dimension => ValTag::Dimension,
                    ExprTy::Entity => ValTag::Entity,
                    ExprTy::Transition => ValTag::Transition,
                    ExprTy::Str => ValTag::ConstStr,
                    ExprTy::Enum(_) => ValTag::Enum,
                    _ => {
                        return Err(invalid(&format!(
                            "has unsupported field type `{}` on `{field_name}`",
                            quote::quote!(#path)
                        )));
                    }
                };
                let default = if optional || ty == ExprTy::Entity {
                    Val::NONE
                } else {
                    match ty {
                        ExprTy::Str => Val::const_str(self.builder.add_str("")),
                        ExprTy::Transition => Val::transition(AnimTransitionSpec {
                            kind_or_ease: mirui_schema::ease::EaseId::Linear as u8,
                            pad: 0,
                            duration_ms: 0,
                            param_raw: 0,
                        }),
                        _ => default_val_for_ty(ty),
                    }
                };
                let enum_hash = match ty {
                    ExprTy::Enum(type_id) => 1 + (self.enum_schema_hash(type_id) % 255) as u8,
                    _ => 0,
                };
                wire.push(ComponentFieldSchema {
                    name_str_idx: self.builder.add_str(&field_name),
                    ty_tag: wire_tag as u8
                        | if optional {
                            OPTIONAL_COMPONENT_FIELD
                        } else {
                            0
                        },
                    enum_hash,
                    default_val: default,
                });
                fields.push(LocalField {
                    name: field_name,
                    ty,
                    optional,
                    default,
                });
            }
            let shape = match component.fields {
                Fields::Unit => ComponentShape::Unit,
                Fields::Unnamed(_) => ComponentShape::Tuple,
                Fields::Named(_) => ComponentShape::Named,
            };
            let type_id = self.builder.add_component(&name, wire);
            self.components.insert(
                name,
                LocalComponentMeta {
                    type_id,
                    shape,
                    fields,
                },
            );
        }
        Ok(())
    }

    fn lower_local_component(
        &mut self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<Option<BlueprintOp>, CompileError> {
        let expr = unwrap_expr_wrappers(expr);
        let (path, shape) = match expr {
            Expr::Path(path) => (&path.path, ComponentShape::Unit),
            Expr::Struct(value) => (&value.path, ComponentShape::Named),
            Expr::Call(call) if let Expr::Path(path) = call.func.as_ref() => {
                (&path.path, ComponentShape::Tuple)
            }
            _ => return Ok(None),
        };
        let qualified = qualified_component_name(path, env);
        let Some(component) = self.components.get(&qualified).cloned() else {
            return Ok(None);
        };
        let invalid = |detail: &str| CompileError::Unsupported {
            detail: format!("invalid initializer for component `{qualified}`: {detail}"),
        };
        if shape != component.shape {
            return Err(invalid(
                "use the unit, tuple, or named syntax of the declaration",
            ));
        }
        let mut values = Vec::new();
        match expr {
            Expr::Struct(value) => {
                if value.rest.is_some() {
                    return Err(invalid("struct update syntax is unsupported"));
                }
                for field in &value.fields {
                    let field_name = &field.member;
                    let field_name = quote::quote!(#field_name).to_string();
                    let Some(index) = component.fields.iter().position(|f| f.name == field_name)
                    else {
                        return Err(invalid(&format!("unknown field `{field_name}`")));
                    };
                    if values.iter().any(|&(seen, _)| seen == index) {
                        return Err(invalid(&format!("duplicate field `{field_name}`")));
                    }
                    values.push((index, &field.expr));
                }
            }
            Expr::Call(call) => {
                if !call.args.is_empty() && call.args.len() != component.fields.len() {
                    return Err(invalid("incorrect number of tuple fields"));
                }
                if call.args.is_empty()
                    && component
                        .fields
                        .first()
                        .is_some_and(|field| field.ty == ExprTy::Motion)
                {
                    return Err(invalid("motion components require a Motion initializer"));
                }
                values.extend(call.args.iter().enumerate());
            }
            _ => {}
        }

        let type_id = component.type_id;
        let mut initializers = Vec::new();
        for (index, expr) in values {
            let field = &component.fields[index];
            if field.optional
                && matches!(expr, Expr::Path(_))
                && path_tail(expr).as_deref() == Some("None")
            {
                continue;
            }
            let inner = field.optional.then(|| wrapped_call(expr, "Some")).flatten();
            let value_expr = inner.unwrap_or(expr);
            let constant = match self.eval_const_with_env(value_expr, env) {
                Ok(ConstValue::Scalar(val, ty)) if ty == field.ty => Some(val),
                Ok(ConstValue::Str(value)) if field.ty == ExprTy::Str => {
                    Some(Val::const_str(self.builder.add_str(&value)))
                }
                _ => None,
            };
            if constant != Some(field.default) {
                initializers.push((index, field, value_expr, inner.is_some(), constant));
            }
        }
        let init_fn_idx = if initializers.is_empty() {
            u16::MAX
        } else {
            let name = self.next_synth_name("local_component_init");
            let mut compiler = FnCompiler::new(self, None, false, ExprTy::Unit);
            compiler.compose_env = Some(env.clone());
            // Local 0 is the implicit entity argument. Keep it outside authored names.
            compiler.next_local = 1;
            for (index, field, expr, wrapped, constant) in initializers {
                compiler.emit(Inst::new(Op::LoadLocal, 0, 0));
                let ty = if let Some(value) = constant {
                    let idx = compiler.lowerer.builder.add_const(value);
                    compiler.emit(Inst::new(Op::PushConst, 0, idx));
                    field.ty
                } else {
                    let ty = compiler.compile_expr_as_val(expr)?;
                    if field.ty == ExprTy::Dimension && matches!(ty, ExprTy::Fixed | ExprTy::I32) {
                        compiler.coerce_top_to(ty, ExprTy::Fixed);
                        compiler.emit(Inst::op(Op::MakeDimensionPx));
                        ExprTy::Dimension
                    } else {
                        compiler.coerce_top_to(ty, field.ty)
                    }
                };
                if ty != ExprTy::Unknown
                    && ty != field.ty
                    && !(field.optional && !wrapped && ty == ExprTy::Option)
                {
                    return Err(invalid(&format!(
                        "unexpected type for field `{}`",
                        field.name
                    )));
                }
                compiler.emit(Inst::new(Op::LocalCompStoreField, index as u8, type_id));
            }
            compiler.emit(Inst::op(Op::Return));
            let locals = compiler.local_count();
            let code = compiler.finish();
            self.add_function_checked(&name, FunctionFlags::EFFECT, 1, locals, 64, code)
        };
        Ok(Some(BlueprintOp::AttachLocalComponent {
            type_id,
            init_fn_idx,
        }))
    }

    /// Struct fields take their declared type natively, so a float literal in an
    /// attached component's initializer is a type error.
    fn reject_float_fields(&self, expr: &Expr, env: &ComposeEnv) -> Result<(), CompileError> {
        let fields: Vec<(String, &Expr)> = match unwrap_expr_wrappers(expr) {
            Expr::MethodCall(call) => return self.reject_float_fields(&call.receiver, env),
            Expr::Struct(value) => {
                if let Some(base) = &value.rest {
                    self.reject_float_fields(base, env)?;
                }
                value
                    .fields
                    .iter()
                    .map(|field| {
                        let member = &field.member;
                        (quote::quote!(#member).to_string(), &field.expr)
                    })
                    .collect()
            }
            Expr::Call(call)
                if let Expr::Path(path) = call.func.as_ref()
                    && self
                        .components
                        .get(&qualified_component_name(&path.path, env))
                        .is_some_and(|component| component.shape == ComponentShape::Tuple) =>
            {
                call.args
                    .iter()
                    .enumerate()
                    .map(|(index, value)| (index.to_string(), value))
                    .collect()
            }
            _ => return Ok(()),
        };
        for (name, value) in fields {
            if let Some(span) = float_literal(value) {
                return Err(float_field_error(&name).at(span, &env.module_path));
            }
        }
        Ok(())
    }

    pub(super) fn lower_enchant(
        &mut self,
        expr: &Expr,
        env: &ComposeEnv,
    ) -> Result<(bool, BlueprintOp), CompileError> {
        self.reject_float_fields(expr, env)?;
        if let Some(op) = self.lower_local_component(expr, env)? {
            return Ok((false, op));
        }
        let invalid = || CompileError::Unsupported {
            detail: format!("invalid component enchant `{}`", quote::quote!(#expr)),
        };
        let (path, constructor) = enchant_path(expr).ok_or_else(invalid)?;
        let name = path
            .segments
            .iter()
            .rev()
            .nth(usize::from(constructor))
            .ok_or_else(invalid)?
            .ident
            .to_string();
        if name == "TextEditing" && self.find_ext_enchant(&name).is_none() {
            let Expr::Call(call) = unwrap_expr_wrappers(expr) else {
                return Err(invalid());
            };
            let fn_idx = match (path.segments.last(), call.args.len()) {
                (Some(last), 0) if last.ident == "default" => u16::MAX,
                (Some(last), 1) if last.ident == "new" => {
                    let (index, ty) = self.compile_typed_expr_fn(
                        "document",
                        &call.args[0],
                        env,
                        ExprTy::Document,
                        None,
                    )?;
                    if ty != ExprTy::Document {
                        return Err(CompileError::TypeMismatch {
                            detail: "`TextEditing::new` takes a module `TextDocument`".into(),
                        });
                    }
                    index
                }
                _ => return Err(invalid()),
            };
            return Ok((false, BlueprintOp::BindTextEditing { fn_idx }));
        }
        let (id, schema, id_ref, early) = if let Some(desc) = enchant_by_name(&name) {
            (
                desc.id,
                desc.args,
                desc.supports_id_ref,
                desc.run_before_props,
            )
        } else {
            let (id, desc) = self.find_ext_enchant(&name).ok_or_else(invalid)?;
            (id, desc.args, desc.supports_id_ref, desc.run_before_props)
        };
        if (id_ref && early) || schema.len() > 6 {
            return Err(invalid());
        }

        let mut args = normalize(expr, &name, schema).ok_or_else(invalid)?;
        let mut constants = [None; 6];
        for ((expr, desc), constant) in args.iter_mut().zip(schema).zip(&mut constants) {
            if id_ref
                && desc.kind == PropValueKind::Entity
                && let Some(inner) = wrapped_call(expr, "id")
            {
                *expr = inner.clone();
            }
            if desc.optional
                && let Some(inner) = wrapped_call(expr, "Some")
            {
                *expr = inner.clone();
            }
            if desc.optional && path_tail(expr).as_deref() == Some("None") {
                *constant = Some(Val::NONE);
            } else {
                *constant = self.enchant_const(expr, env, desc.kind);
            }
        }
        if id == EnchantId::OffscreenRender as u16
            && constants[0]
                .and_then(|val| val.as_fixed().ok())
                .is_some_and(|scale| scale <= Fixed::ZERO)
        {
            return Err(invalid());
        }

        let mut indices = [0; 6];
        let arg_count = schema.len() as u8;
        let op = if constants[..schema.len()].iter().all(Option::is_some) {
            for (index, value) in indices.iter_mut().zip(constants).take(schema.len()) {
                *index = self.builder.add_const(value.unwrap());
            }
            BlueprintOp::AttachEnchant {
                enchant_id: id,
                arg_count,
                const_args: indices,
            }
        } else {
            for (((expr, desc), value), index) in
                args.iter().zip(schema).zip(constants).zip(&mut indices)
            {
                *index = if let Some(value) = value {
                    let name = self.next_synth_name("enchant_arg");
                    let pool_index = self.builder.add_const(value);
                    self.add_function_checked(
                        &name,
                        FunctionFlags::EFFECT,
                        0,
                        0,
                        1,
                        vec![
                            Inst::new(Op::PushConst, 0, pool_index),
                            Inst::op(Op::ReturnVal),
                        ],
                    )
                } else {
                    let expected = match desc.kind {
                        PropValueKind::Fixed => ExprTy::Fixed,
                        PropValueKind::Transform3D => ExprTy::Transform3D,
                        _ => ExprTy::Unknown,
                    };
                    self.compile_expr_fn("enchant_arg", expr, env, expected, None)?
                };
            }
            BlueprintOp::AttachEnchantDynamic {
                enchant_id: id,
                arg_count,
                arg_fns: indices,
            }
        };
        Ok((early, op))
    }

    pub(super) fn enchant_const(
        &mut self,
        expr: &Expr,
        env: &ComposeEnv,
        kind: PropValueKind,
    ) -> Option<Val> {
        match kind {
            PropValueKind::Fixed => return self.eval_fixed(expr, env).ok().map(Val::fixed),
            PropValueKind::Transition => return self.eval_transition(expr).ok(),
            PropValueKind::Transform3D => {
                let value = self.eval_transform_3d(expr, env).ok()?;
                return Some(self.builder.add_const_blob(Val::encode_transform_3d(value)));
            }
            PropValueKind::Transform => {
                let value = Transform3D::from_affine(self.eval_enchant_transform(expr, env).ok()?);
                return Some(self.builder.add_const_blob(Val::encode_transform_3d(value)));
            }
            PropValueKind::Enum => {
                if let Some(value) = enchant_enum(expr) {
                    return Some(Val::u32(value));
                }
            }
            _ => {}
        }
        match self.eval_const_with_env(expr, env).ok()? {
            ConstValue::Scalar(val, _) => Some(val),
            ConstValue::Str(text) => Some(Val::const_str(self.builder.add_str(&text))),
            _ => None,
        }
    }
}

pub(super) fn wrapped_call<'a>(expr: &'a Expr, name: &str) -> Option<&'a Expr> {
    if let Expr::Call(call) = unwrap_expr_wrappers(expr)
        && path_tail(&call.func).as_deref() == Some(name)
        && call.args.len() == 1
    {
        return call.args.first();
    }
    None
}

pub(super) fn enchant_path(expr: &Expr) -> Option<(&Path, bool)> {
    match unwrap_expr_wrappers(expr) {
        Expr::MethodCall(call) => enchant_path(&call.receiver),
        Expr::Struct(value) => Some((&value.path, false)),
        Expr::Call(call) if let Expr::Path(path) = call.func.as_ref() => {
            let tail = path.path.segments.last()?.ident.to_string();
            Some((
                &path.path,
                matches!(tail.as_str(), "new" | "default" | "with_scale" | "label"),
            ))
        }
        Expr::Path(path) => {
            let tail = path.path.segments.last()?.ident.to_string();
            let qualifier = path
                .path
                .segments
                .iter()
                .rev()
                .nth(1)
                .map(|seg| seg.ident.to_string());
            let associated = matches!(
                qualifier.as_deref(),
                Some("PointerFocus" | "UserState" | "TouchAction" | "TransformOrigin")
            ) && enchant_by_name(&tail).is_none();
            Some((&path.path, associated))
        }
        _ => None,
    }
}

/// Component table key for a path written inside `env`.
fn qualified_component_name(path: &Path, env: &ComposeEnv) -> String {
    let name = path_to_string(path);
    if let Some(root) = name.strip_prefix("crate::") {
        return root.to_string();
    }
    let mut name = name.strip_prefix("self::").unwrap_or(&name);
    let mut module = env.module_path.as_str();
    while let Some(rest) = name.strip_prefix("super::") {
        module = module.rsplit_once("::").map_or("", |(parent, _)| parent);
        name = rest;
    }
    local_component_key(module, name)
}

/// A float literal that fixes the type of a field value: bare, negated, wrapped in
/// `Some`, or inside a tuple or nested struct literal.
pub(super) fn float_literal(expr: &Expr) -> Option<proc_macro2::Span> {
    match unwrap_expr_wrappers(expr) {
        Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Float(value),
            ..
        }) => Some(value.span()),
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => float_literal(&unary.expr),
        Expr::Tuple(tuple) => tuple.elems.iter().find_map(float_literal),
        Expr::Struct(value) => value
            .fields
            .iter()
            .find_map(|field| float_literal(&field.expr)),
        other => wrapped_call(other, "Some").and_then(float_literal),
    }
}

pub(super) fn float_field_error(field: &str) -> CompileError {
    CompileError::Unsupported {
        detail: format!(
            "mismatched types: field `{field}` does not accept a floating-point literal; \
             write a value of the field type, such as `Fixed::from_ratio(3, 5)`"
        ),
    }
}

fn enchant_enum(expr: &Expr) -> Option<u32> {
    let Expr::Path(path) = unwrap_expr_wrappers(expr) else {
        return None;
    };
    let mut segments = path.path.segments.iter().rev();
    let variant = segments.next()?.ident.to_string();
    let ty = segments.next()?.ident.to_string();
    match ty.as_str() {
        "PointerFocus" => PointerFocus::from_name(&variant).map(|value| value as u32),
        "UserState" => UserState::from_name(&variant).map(|value| value as u32),
        "TouchAction" => TouchAction::from_name(&variant).map(|value| value as u32),
        "ScrollAxis" => ScrollAxis::from_name(&variant).map(|value| value as u32),
        _ => None,
    }
}

/// Argument values a component constructor fills in, in schema order. `None` marks an
/// argument the author has to supply.
fn default_args(name: &str) -> Vec<Option<Expr>> {
    // Stands in for the entity argument, which is never read back.
    let source = Entity {
        id: 0,
        generation: 0,
    };
    let none = || Some(parse_quote!(None));
    match name {
        "OffscreenRender" => {
            let OffscreenRender { scale, opacity, .. } = OffscreenRender::new();
            vec![fixed_arg(scale), int_arg(opacity)]
        }
        "DropShadow" => {
            let DropShadow {
                source: _,
                blur_radius,
                offset: (offset_x, offset_y),
                color,
                opacity,
            } = DropShadow::new(source);
            vec![
                None,
                fixed_arg(blur_radius),
                fixed_arg(offset_x),
                fixed_arg(offset_y),
                color_arg(color),
                int_arg(opacity),
            ]
        }
        "DropGlow" => {
            let DropGlow {
                source: _,
                blur_radius,
                color,
                opacity,
            } = DropGlow::new(source);
            vec![
                None,
                fixed_arg(blur_radius),
                color_arg(color),
                int_arg(opacity),
            ]
        }
        "BackgroundBlur" => {
            let BackgroundBlur { radius: _, spread } = BackgroundBlur::new(Fixed::ZERO);
            vec![None, fixed_arg(spread)]
        }
        "FollowBounds" => {
            let FollowBounds {
                target: _,
                content,
                outset,
                offset,
                transition,
            } = FollowBounds::new(source);
            vec![
                None,
                Some(parse_quote!(#content)),
                fixed_arg(outset),
                fixed_arg(offset.x),
                fixed_arg(offset.y),
                transition.is_none().then(none).flatten(),
            ]
        }
        "MirrorOf" => vec![None, int_arg(MirrorOf::new(source).fade)],
        "TemporalMix" => vec![None, int_arg(TemporalMix::new(source).mix)],
        "ScrollConfig" => {
            let ScrollConfig {
                direction,
                elastic,
                content_height,
                content_width,
                transition,
            } = ScrollConfig::default();
            let axis = format_ident!(
                "{}",
                mirui_schema::input::ScrollAxis::from(direction).name()
            );
            vec![
                Some(parse_quote!(ScrollAxis::#axis)),
                Some(parse_quote!(#elastic)),
                fixed_arg(content_height),
                fixed_arg(content_width),
                transition.is_none().then(none).flatten(),
            ]
        }
        _ => Vec::new(),
    }
}

fn fixed_arg(value: Fixed) -> Option<Expr> {
    let bits = value.to_bits();
    Some(parse_quote!(Fixed::from_bits(#bits)))
}

fn int_arg(value: u8) -> Option<Expr> {
    let value = proc_macro2::Literal::u8_unsuffixed(value);
    Some(parse_quote!(#value))
}

fn color_arg(color: ThemedColor) -> Option<Expr> {
    let ThemedColor::Token(token) = color else {
        return None;
    };
    let id = ColorTokenId::try_from(token).ok()?;
    let variant = format_ident!("{}", BUILTIN_COLOR_TOKENS[id as usize].1);
    Some(parse_quote!(ColorToken::#variant))
}

pub(super) fn normalize(expr: &Expr, name: &str, schema: &[EnchantArgDesc]) -> Option<Vec<Expr>> {
    let fields = normalize_fields(expr, name, schema)?;
    fields
        .into_iter()
        .zip(schema)
        .map(|(value, field)| value.or_else(|| field.optional.then(|| parse_quote!(None))))
        .collect()
}

/// `x` and `y` of a native `offset` field: a pair for `DropShadow`, a `Point` for
/// `FollowBounds`.
fn offset_components(name: &str, expr: &Expr) -> Option<(Expr, Expr)> {
    match unwrap_expr_wrappers(expr) {
        Expr::Tuple(pair) if name == "DropShadow" && pair.elems.len() == 2 => {
            Some((pair.elems[0].clone(), pair.elems[1].clone()))
        }
        Expr::Path(_) if name == "FollowBounds" && path_tail(expr)? == "ZERO" => {
            Some((parse_quote!(0), parse_quote!(0)))
        }
        Expr::Call(call)
            if name == "FollowBounds"
                && path_tail(&call.func)? == "new"
                && call.args.len() == 2 =>
        {
            Some((call.args[0].clone(), call.args[1].clone()))
        }
        Expr::Struct(point)
            if name == "FollowBounds" && point.rest.is_none() && point.fields.len() == 2 =>
        {
            let component = |wanted: &str| {
                point.fields.iter().find_map(|field| match &field.member {
                    Member::Named(ident) if ident == wanted => Some(field.expr.clone()),
                    _ => None,
                })
            };
            Some((component("x")?, component("y")?))
        }
        _ => None,
    }
}

fn normalize_fields(
    expr: &Expr,
    name: &str,
    schema: &[EnchantArgDesc],
) -> Option<Vec<Option<Expr>>> {
    let field_index = |name: &str| schema.iter().position(|desc| desc.name == name);
    let mut fields = default_args(name);
    fields.resize_with(schema.len(), || None);
    match unwrap_expr_wrappers(expr) {
        Expr::MethodCall(call) => {
            fields = normalize_fields(&call.receiver, name, schema)?;
            let method = call.method.to_string();
            match (name, method.as_str(), call.args.len()) {
                ("DropShadow" | "FollowBounds", "with_offset", 2) => {
                    fields[field_index("offset_x")?] = Some(call.args[0].clone());
                    fields[field_index("offset_y")?] = Some(call.args[1].clone());
                }
                (
                    "DropShadow" | "DropGlow",
                    "with_blur_radius" | "with_color" | "with_opacity",
                    1,
                )
                | ("BackgroundBlur", "with_spread", 1)
                | ("FollowBounds", "with_content" | "with_outset" | "with_transition", 1)
                | ("MirrorOf", "with_fade", 1)
                | ("TemporalMix", "with_mix", 1)
                | ("ScrollConfig", "with_transition", 1)
                | ("OffscreenRender", "with_opacity", 1) => {
                    let field = method.strip_prefix("with_")?;
                    fields[field_index(field)?] = Some(call.args[0].clone());
                }
                // Host extensions declare their own builder names.
                (_, _, 1) if enchant_by_name(name).is_none() => {
                    let field = method.strip_prefix("with_")?;
                    fields[field_index(field)?] = Some(call.args[0].clone());
                }
                _ => return None,
            }
        }
        // `Text` has private fields and `OffscreenRender` is non-exhaustive.
        Expr::Struct(value) if !matches!(name, "Text" | "OffscreenRender") => {
            if let Some(base) = &value.rest {
                fields = normalize_fields(base, name, schema)?;
            } else {
                fields.fill(None);
            }
            for field in &value.fields {
                let Member::Named(ident) = &field.member else {
                    return None;
                };
                match (name, ident.to_string().as_str()) {
                    ("DropShadow" | "FollowBounds", "offset") => {
                        let (x, y) = offset_components(name, &field.expr)?;
                        fields[field_index("offset_x")?] = Some(x);
                        fields[field_index("offset_y")?] = Some(y);
                    }
                    // Split wire arguments of the native `offset` field.
                    (_, "offset_x" | "offset_y") => return None,
                    (_, field_name) => fields[field_index(field_name)?] = Some(field.expr.clone()),
                }
            }
        }
        Expr::Call(call) => {
            let method = path_tail(&call.func)?;
            let count = match (name, method.as_str()) {
                ("OffscreenRender", "new" | "default") | ("ScrollConfig", "default") => 0,
                ("OffscreenRender", "with_scale") => 1,
                ("Text", "new" | "label") => {
                    let label = method == "label";
                    fields[1] = Some(parse_quote!(#label));
                    1
                }
                (
                    "DropShadow" | "DropGlow" | "BackgroundBlur" | "FollowBounds" | "MirrorOf"
                    | "TemporalMix" | "Placeholder",
                    "new",
                ) => 1,
                ("TransformOrigin", "new") => 2,
                ("Placeholder", "Placeholder")
                | ("WidgetTransform", "WidgetTransform")
                | ("WidgetTransform3D", "WidgetTransform3D") => 1,
                _ if enchant_by_name(name).is_none() && (method == "new" || method == name) => {
                    schema.len()
                }
                _ => return None,
            };
            if call.args.len() != count {
                return None;
            }
            for (field, value) in fields.iter_mut().zip(&call.args) {
                *field = Some(value.clone());
            }
        }
        Expr::Path(_) if schema.is_empty() => {}
        Expr::Path(_) if matches!(name, "PointerFocus" | "UserState" | "TouchAction") => {
            enchant_enum(expr)?;
            fields[0] = Some(expr.clone());
        }
        Expr::Path(_) if name == "TransformOrigin" => {
            let value: Expr = match path_tail(expr)?.as_str() {
                "CENTRE" => parse_quote!(0.5),
                "TOP_LEFT" => parse_quote!(0),
                _ => return None,
            };
            fields[0] = Some(value.clone());
            fields[1] = Some(value);
        }
        _ => return None,
    }
    Some(fields)
}
