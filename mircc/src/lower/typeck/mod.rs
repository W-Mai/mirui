//! Rejects expressions that `rustc` would reject for their types.
//!
//! Types come from the declarations of the module. Everything the module does
//! not declare, such as host models, resources and event payloads, has an
//! unknown type that matches anything, so only certain errors are reported.

mod expr;
mod ty;
mod ui;

use std::collections::{BTreeMap, BTreeSet};

use miril::compose::{ComposeParamIr, ComposeParamKind, QueryIr, QueryItemIr};
use syn::spanned::Spanned;
use syn::{Block, FnArg, ReturnType, Type};

use self::ty::{Ty, Vars};
use crate::error::CompileError;
use crate::graph::ProgramIr;

/// Declarations looked up by their unqualified name.
#[derive(Default)]
struct Items {
    consts: BTreeMap<String, Ty>,
    enums: BTreeMap<String, BTreeMap<String, Option<Ty>>>,
    /// Traits named in `#[derive(..)]` on each enum and struct.
    derives: BTreeMap<String, BTreeSet<String>>,
    structs: BTreeMap<String, Vec<(String, Ty)>>,
    models: BTreeMap<String, Model>,
    functions: BTreeMap<String, (Vec<Ty>, Ty)>,
    /// Installation parameters of systems, events and timers.
    factories: BTreeMap<String, Vec<Ty>>,
    /// Parameters of compositions; `None` where a role supplies the value.
    composes: BTreeMap<String, Vec<Option<Ty>>>,
}

#[derive(Default)]
struct Model {
    fields: BTreeMap<String, Ty>,
    methods: BTreeMap<String, (Vec<Ty>, Ty)>,
}

impl Items {
    /// Whether a declared type derives `name`; types the module does not declare do.
    fn derives(&self, ty: &str, name: &str) -> bool {
        self.derives
            .get(ty)
            .is_none_or(|derives| derives.contains(name))
    }

    fn is_unit_enum(&self, name: &str) -> bool {
        self.enums
            .get(name)
            .is_some_and(|variants| variants.values().all(Option::is_none))
    }

    fn struct_field(&self, owner: &str, field: &str) -> Option<Ty> {
        let fields = self.structs.get(owner)?;
        let (_, ty) = fields.iter().find(|(name, _)| name == field)?;
        Some(ty.clone())
    }

    fn model_field(&self, model: &str, field: &str) -> Option<Ty> {
        self.models.get(model)?.fields.get(field).cloned()
    }

    fn method(&self, model: &str, method: &str) -> Option<(Vec<Ty>, Ty)> {
        self.models.get(model)?.methods.get(method).cloned()
    }
}

/// Keep a declaration only while every module that uses the name agrees on it.
struct Unique<T>(BTreeMap<String, Option<T>>);

impl<T: PartialEq> Unique<T> {
    fn new() -> Self {
        Self(BTreeMap::new())
    }

    fn insert(&mut self, name: String, value: T) {
        match self.0.get_mut(&name) {
            Some(existing) => {
                if existing.as_ref() != Some(&value) {
                    *existing = None;
                }
            }
            None => {
                self.0.insert(name, Some(value));
            }
        }
    }

    fn finish(self) -> BTreeMap<String, T> {
        self.0
            .into_iter()
            .filter_map(|(name, value)| Some((name, value?)))
            .collect()
    }
}

struct Checker<'a> {
    items: &'a Items,
    vars: Vars,
    locals: Vec<(String, Ty)>,
    module: String,
    /// Return type of the function or closure being checked.
    result: Ty,
    /// Values whose meaning depends on types only known once the body is checked.
    pending: Vec<expr::Pending>,
    /// Checking a `ui!` attribute value, where the macro converts float literals.
    attribute_value: bool,
    /// Checking the argument of `Fixed::from_f32`.
    float_argument: bool,
}

impl<'a> Checker<'a> {
    fn new(items: &'a Items, module: &str) -> Self {
        Self {
            items,
            vars: Vars::default(),
            locals: Vec::new(),
            module: module.into(),
            result: Ty::Unit,
            pending: Vec::new(),
            attribute_value: false,
            float_argument: false,
        }
    }

    fn scope(&self) -> usize {
        self.locals.len()
    }

    fn close(&mut self, scope: usize) {
        self.locals.truncate(scope);
    }

    fn bind(&mut self, name: String, ty: Ty) {
        self.locals.push((name, ty));
    }

    fn local(&self, name: &str) -> Option<Ty> {
        self.locals
            .iter()
            .rev()
            .find(|(local, _)| local == name)
            .map(|(_, ty)| ty.clone())
    }

    fn written(&self, ty: &Type) -> Ty {
        written(self.items, ty)
    }

    fn body(&mut self, block: &Block, result: Ty) -> Result<(), CompileError> {
        self.result = result.clone();
        let found = self.block(block, Some(&result))?;
        let span = block
            .stmts
            .last()
            .map_or_else(|| block.span(), Spanned::span);
        self.coerce(&result, &found, span)?;
        Ok(())
    }

    fn roles(&mut self, params: &[ComposeParamIr]) {
        for param in params {
            let ty = match &param.kind {
                ComposeParamKind::Plain(ty) => self.written(ty),
                ComposeParamKind::ModelRead(ty) => model(self.items, ty),
                ComposeParamKind::ModelOptional(ty) => Ty::Option(Box::new(model(self.items, ty))),
                ComposeParamKind::Prop(ty) => Ty::Prop(Box::new(self.written(ty))),
                ComposeParamKind::Query(query) => Ty::Query(Box::new(self.row(query))),
                ComposeParamKind::Motion => Ty::Fixed,
                ComposeParamKind::Entity => Ty::Entity,
                ComposeParamKind::Component { ty, .. } => self.written(ty),
                _ => Ty::Any,
            };
            self.bind(param.name.to_string(), ty);
        }
    }

    fn row(&self, query: &QueryIr) -> Ty {
        let mut items: Vec<Ty> = query
            .items
            .iter()
            .map(|item| match item {
                QueryItemIr::Entity(_) => Ty::Entity,
                QueryItemIr::Component { ty, optional, .. } => {
                    let ty = self.written(ty);
                    if *optional {
                        Ty::Option(Box::new(ty))
                    } else {
                        ty
                    }
                }
            })
            .collect();
        match items.len() {
            1 => items.remove(0),
            _ => Ty::Tuple(items),
        }
    }
}

/// Trait names listed in the `#[derive(..)]` attributes.
fn derived(attrs: &[syn::Attribute]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("derive")) {
        let _ = attr.parse_nested_meta(|meta| {
            if let Some(name) = meta.path.segments.last() {
                names.insert(name.ident.to_string());
            }
            Ok(())
        });
    }
    names
}

fn written(items: &Items, ty: &Type) -> Ty {
    ty::from_syn(ty, &|name| {
        if items.enums.contains_key(name) || items.structs.contains_key(name) {
            Some(Ty::User(name.into()))
        } else if items.models.contains_key(name) {
            Some(Ty::Model(name.into()))
        } else {
            None
        }
    })
}

/// The type a `model!` role names; a host model is unknown to the module.
fn model(items: &Items, ty: &Type) -> Ty {
    match written(items, ty) {
        ty @ Ty::Model(_) => ty,
        _ => Ty::Any,
    }
}

fn returned(items: &Items, ty: &ReturnType) -> Ty {
    match ty {
        ReturnType::Default => Ty::Unit,
        ReturnType::Type(_, ty) => written(items, ty),
    }
}

fn collect(program: &ProgramIr) -> Items {
    let mut items = Items::default();
    // Names first, so that declarations can refer to each other.
    for (_, item) in &program.enums {
        items.enums.insert(item.ident.to_string(), BTreeMap::new());
    }
    for (_, item) in &program.plain_structs {
        items.structs.insert(item.ident.to_string(), Vec::new());
    }
    for (_, item) in &program.components {
        items.structs.insert(item.name.to_string(), Vec::new());
    }
    for item in &program.models {
        items.models.insert(item.name.to_string(), Model::default());
    }

    for (_, item) in &program.enums {
        items
            .derives
            .insert(item.ident.to_string(), derived(&item.attrs));
    }
    for (_, item) in &program.plain_structs {
        items
            .derives
            .insert(item.ident.to_string(), derived(&item.attrs));
    }
    for (_, item) in &program.enums {
        let variants = item
            .variants
            .iter()
            .map(|variant| {
                let payload = match &variant.fields {
                    syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                        Some(written(&items, &fields.unnamed[0].ty))
                    }
                    _ => None,
                };
                (variant.ident.to_string(), payload)
            })
            .collect();
        items.enums.insert(item.ident.to_string(), variants);
    }
    let structs = program
        .plain_structs
        .iter()
        .map(|(_, item)| (&item.ident, &item.fields))
        .chain(
            program
                .components
                .iter()
                .map(|(_, item)| (&item.name, &item.fields)),
        );
    for (name, fields) in structs {
        let fields = fields
            .iter()
            .filter_map(|field| {
                let name = field.ident.as_ref()?.to_string();
                Some((name, written(&items, &field.ty)))
            })
            .collect();
        items.structs.insert(name.to_string(), fields);
    }
    for item in &program.models {
        let fields = item
            .fields
            .iter()
            .map(|field| {
                let ty = match &field.owned_child_ty {
                    Some(child) => model(&items, child),
                    None => written(&items, &field.ty),
                };
                (syn::ext::IdentExt::unraw(&field.name).to_string(), ty)
            })
            .collect();
        if let Some(entry) = items.models.get_mut(&item.name.to_string()) {
            entry.fields = fields;
        }
    }
    for block in &program.model_impls {
        let Ty::Model(owner) = written(&items, &block.self_ty) else {
            continue;
        };
        for method in &block.methods {
            let signature = (
                method
                    .params
                    .iter()
                    .map(|param| written(&items, &param.ty))
                    .collect(),
                returned(&items, &method.return_ty),
            );
            if let Some(entry) = items.models.get_mut(&owner) {
                entry.methods.insert(method.name.to_string(), signature);
            }
        }
    }

    let mut consts = Unique::new();
    for (_, item) in &program.consts {
        consts.insert(item.ident.to_string(), written(&items, &item.ty));
    }
    items.consts = consts.finish();

    let mut functions = Unique::new();
    for (_, item) in &program.helper_fns {
        if !item.sig.generics.params.is_empty() {
            continue;
        }
        let params = item
            .sig
            .inputs
            .iter()
            .map(|input| match input {
                FnArg::Typed(typed) => written(&items, &typed.ty),
                FnArg::Receiver(_) => Ty::Any,
            })
            .collect::<Vec<_>>();
        functions.insert(
            item.sig.ident.to_string(),
            (params, returned(&items, &item.sig.output)),
        );
    }
    items.functions = functions.finish();

    let mut factories = Unique::new();
    let roles = program
        .systems
        .iter()
        .map(|(_, f)| (&f.name, &f.params))
        .chain(program.events.iter().map(|(_, f)| (&f.name, &f.params)))
        .chain(program.timers.iter().map(|(_, f)| (&f.name, &f.params)));
    for (name, params) in roles {
        let params = params
            .iter()
            .filter_map(|param| match &param.kind {
                ComposeParamKind::Plain(ty) => Some(written(&items, ty)),
                ComposeParamKind::ModelRead(ty) => Some(model(&items, ty)),
                _ => None,
            })
            .collect::<Vec<_>>();
        factories.insert(name.to_string(), params);
    }
    items.factories = factories.finish();

    let mut composes = Unique::new();
    for (_, item) in &program.composes {
        let params = item
            .params
            .iter()
            .map(|param| match &param.kind {
                ComposeParamKind::Plain(ty) | ComposeParamKind::Prop(ty) => {
                    Some(written(&items, ty))
                }
                ComposeParamKind::ModelRead(ty) => Some(model(&items, ty)),
                _ => None,
            })
            .collect::<Vec<_>>();
        composes.insert(item.name.to_string(), params);
    }
    items.composes = composes.finish();
    items
}

/// Check every item the role lowering compiles. With `typed`, constants,
/// plain functions and model methods were already checked by the typed
/// front end.
pub(super) fn check_program(program: &ProgramIr, typed: bool) -> Result<(), CompileError> {
    let items = collect(program);
    let (consts, helper_fns, model_impls) = if typed {
        (&[][..], &[][..], &[][..])
    } else {
        (
            &program.consts[..],
            &program.helper_fns[..],
            &program.model_impls[..],
        )
    };
    for (module, item) in consts {
        let mut checker = Checker::new(&items, module);
        let ty = checker.written(&item.ty);
        checker.expect(&item.expr, &ty)?;
        checker.finish()?;
    }
    for (module, item) in helper_fns {
        let mut checker = Checker::new(&items, module);
        for input in &item.sig.inputs {
            if let FnArg::Typed(typed) = input {
                let ty = checker.written(&typed.ty);
                checker.pattern(&typed.pat, &ty)?;
            }
        }
        checker.body(&item.block, returned(&items, &item.sig.output))?;
        checker.finish()?;
    }
    for block in model_impls {
        let owner = written(&items, &block.self_ty);
        for method in &block.methods {
            let mut checker = Checker::new(&items, "");
            checker.bind("self".into(), owner.clone());
            for param in &method.params {
                let ty = checker.written(&param.ty);
                checker.bind(param.name.to_string(), ty);
            }
            checker.body(&method.body, returned(&items, &method.return_ty))?;
            checker.finish()?;
        }
    }
    let scheduled = program
        .systems
        .iter()
        .map(|(m, f)| (m, &f.params, &f.body))
        .chain(program.timers.iter().map(|(m, f)| (m, &f.params, &f.body)))
        // The typed front end checks event handlers, which may return
        // `bool` on a bubbling route.
        .chain(
            program
                .events
                .iter()
                .filter(|_| !typed)
                .map(|(m, f)| (m, &f.params, &f.body)),
        )
        .chain(
            program
                .installs
                .iter()
                .map(|(m, f)| (m, &f.params, &f.body)),
        )
        .chain(
            program
                .animates
                .iter()
                .map(|(m, f)| (m, &f.params, &f.body)),
        );
    for (module, params, body) in scheduled {
        let mut checker = Checker::new(&items, module);
        checker.roles(params);
        checker.body(body, Ty::Unit)?;
        checker.finish()?;
    }
    for (module, item) in &program.composes {
        let mut checker = Checker::new(&items, module);
        checker.roles(&item.params);
        checker.composition(&item.body)?;
        checker.finish()?;
    }
    for (module, item) in &program.niches {
        let mut checker = Checker::new(&items, module);
        let mut props = BTreeSet::new();
        for param in &item.params {
            let mut ty = checker.written(&param.ty);
            if param.prop {
                props.insert(param.name.to_string());
                ty = Ty::Prop(Box::new(ty));
            }
            checker.bind(param.name.to_string(), ty);
        }
        let mut nodes = item.nodes.clone();
        super::niche::read_reactive_props(&mut nodes, &props);
        checker.nodes(&nodes)?;
        checker.finish()?;
    }
    Ok(())
}
