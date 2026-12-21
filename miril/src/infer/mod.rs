//! Type inference: one pass over every body producing typed THIR.
//!
//! * Unknown types are errors (no "any" type).
//! * Literals take their type from the expected type (`let x: u8 = 255`).
//! * Framework and extension types come only from the [`ApiCatalog`].
//! * Bodies are normalized while they are lowered (see [`crate::thir`]).
//!
//! Errors are collected; an expression whose checking failed gets
//! [`Ty::Error`], which unifies with everything so follow-on errors are not
//! reported.

// Desugarings build syntax trees with many token-stream pieces in flight.
#![allow(
    clippy::cloned_ref_to_slice_refs,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

mod borrows;
mod builtin;
mod bytes;
mod closure;
mod consteval;
mod exhaust;
mod expr;
mod extern_from;
mod format;
mod inline;
mod iter;
mod iter_shape;
mod iter_values;
mod method;
mod mono;
mod moves;
mod opaque;
mod pat;
mod requirements;
mod system;
mod traits;
mod ui;
mod unify;
mod view;
mod widget_ids;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use syn::ext::IdentExt;

use mirui_schema::api::{ApiCatalog, TyRef, TypeDesc};

pub use consteval::ConstEvalError;

use crate::diag::{Diagnostic, Diagnostics, FileId, Span, codes};
use crate::hir::{Crate, DefId, DefKind, ItemNode};
use crate::resolve_names::{ExternRes, Lang, Ns, Res, Resolver, path_segments};
use crate::thir::ty::{ExternTy, ModelTy};
use crate::thir::{
    AdtDef, AdtKind, ConstDef, ConstValue, FieldDef, FnDef, FnId, Program, Ty, VariantDef, ViewDef,
};
use unify::Vars;

/// How a method takes `self`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecvKind {
    Value,
    Ref,
    RefMut,
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub receiver: Option<RecvKind>,
    /// All parameters including the receiver.
    pub params: Vec<Ty>,
    pub ret: Ty,
}

#[derive(Clone, Debug)]
struct ImplInfo {
    def: DefId,
    self_ty: Ty,
    trait_def: Option<DefId>,
}

/// Component-row calling convention for one parameter of a specialized
/// helper function: the caller passes the `Entity` slot and the callee
/// binds the parameter name as a [`system::RowAlias`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RowParam {
    pub(crate) comp: crate::thir::CompRef,
    pub(crate) mutable: bool,
}

/// A function instance: the item, `Self` for trait default methods, the
/// types of its generic parameters, and per-parameter component-row
/// specializations (empty when every parameter is passed as a plain value).
type InstanceKey = (DefId, Option<Ty>, Vec<Ty>, Vec<Option<RowParam>>);

enum ConstState {
    InProgress,
    Done(Option<(Ty, ConstValue)>),
    /// A `const` whose initializer calls framework functions: it is
    /// substituted at each use, as Rust substitutes every `const`, with
    /// its locals.
    Inline(crate::thir::Body),
}

/// Result of running the front end over one module tree.
pub struct FrontendOutput {
    /// Typed IR; `None` when any error was reported.
    pub program: Option<Program>,
    /// Structural module metadata extracted during the single HIR parse pass.
    pub meta: crate::module::ProgramMeta,
    pub diagnostics: Diagnostics,
    pub sources: crate::diag::SourceMap,
}

/// Parse, resolve and type-check the module rooted at `root_path`.
pub fn check_source(
    root_path: &str,
    root_text: &str,
    loader: &mut dyn crate::hir::SourceLoader,
    catalog: &dyn ApiCatalog,
) -> FrontendOutput {
    match check_source_with_file_check(root_path, root_text, loader, catalog, |_, _| {
        Ok::<(), std::convert::Infallible>(())
    }) {
        Ok(out) => out,
        Err(never) => match never {},
    }
}

/// Parse, resolve and type-check the module rooted at `root_path`, running
/// `check_file` once per parsed source file (after `#[cfg(test)]` stripping)
/// before HIR lowering proceeds.
pub fn check_source_with_file_check<E>(
    root_path: &str,
    root_text: &str,
    loader: &mut dyn crate::hir::SourceLoader,
    catalog: &dyn ApiCatalog,
    check_file: impl FnMut(&str, &syn::File) -> Result<(), E>,
) -> Result<FrontendOutput, E> {
    check_source_with_options(root_path, root_text, loader, catalog, false, check_file)
}

/// Same as [`check_source_with_file_check`], optionally stripping `#[preview]` functions
/// before HIR lowering and type checking.
pub fn check_source_with_options<E>(
    root_path: &str,
    root_text: &str,
    loader: &mut dyn crate::hir::SourceLoader,
    catalog: &dyn ApiCatalog,
    strip_previews: bool,
    mut check_file: impl FnMut(&str, &syn::File) -> Result<(), E>,
) -> Result<FrontendOutput, E> {
    let mut diagnostics = Diagnostics::default();
    let described = cached_described(catalog);
    let krate = Crate::build_with_options(
        root_path,
        root_text,
        loader,
        &described,
        &mut diagnostics,
        strip_previews,
        &mut check_file,
    )?;
    let program = check_crate_with_file_check(&krate, catalog, &mut diagnostics, &mut check_file)?;
    Ok(FrontendOutput {
        program,
        meta: krate.meta,
        diagnostics,
        sources: krate.sources,
    })
}

fn cached_described(catalog: &dyn ApiCatalog) -> std::sync::Arc<crate::hir::system::Described> {
    use std::sync::{Arc, Mutex, OnceLock};
    type Entry = (Vec<usize>, Arc<crate::hir::system::Described>);
    static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
    let descs = catalog.descriptions();
    let key: Vec<usize> = descs.iter().map(|&d| (d as *const _) as usize).collect();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(guard) = cache.lock()
        && let Some((_, existing)) = guard.iter().find(|(k, _)| *k == key)
    {
        return Arc::clone(existing);
    }
    let built = Arc::new(build_described(catalog));
    if let Ok(mut guard) = cache.lock()
        && !guard.iter().any(|(k, _)| *k == key)
    {
        guard.push((key, Arc::clone(&built)));
    }
    built
}

fn build_described(catalog: &dyn ApiCatalog) -> crate::hir::system::Described {
    crate::hir::system::Described {
        resources: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.resources)
            .filter_map(|r| match &r.ty {
                mirui_schema::api::TyRef::Named(p) => Some(p.name.to_string()),
                _ => None,
            })
            .collect(),
        events: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.events)
            .map(|e| e.name.to_string())
            .collect(),
        bindable_events: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.events)
            .filter(|e| {
                use mirui_schema::api::{EventSourceDesc, RouteKind};
                !matches!(e.source, EventSourceDesc::App)
                    && (matches!(e.route, RouteKind::Bubble)
                        || (matches!(e.route, RouteKind::Notification | RouteKind::InputFallback)
                            && e.options.is_empty()))
            })
            .map(|e| e.name.to_string())
            .collect(),
        components: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.components)
            .map(|c| c.name.to_string())
            .collect(),
        models: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.models)
            .map(|m| m.name.to_string())
            .collect(),
        commands: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.commands)
            .map(|c| c.name.to_string())
            .collect(),
        widgets: described_widgets(catalog),
        traits: catalog
            .descriptions()
            .iter()
            .flat_map(|d| d.traits.iter().map(move |t| (d.namespace, t)))
            .collect(),
        type_paths: catalog
            .descriptions()
            .iter()
            .flat_map(|d| {
                let root = if d.mount.is_empty() {
                    d.namespace
                } else {
                    d.mount
                };
                d.types
                    .iter()
                    .map(move |t| (t.name, format!("{root}::{}", t.name)))
            })
            .collect(),
    }
}

/// The widgets of `catalog` by name (the first namespace that describes a
/// name wins, as in [`ui`]) with their props.
fn described_widgets(
    catalog: &dyn ApiCatalog,
) -> BTreeMap<String, crate::hir::compose::WidgetShape> {
    let framework_common = catalog
        .description("mirui")
        .map_or(&[][..], |d| d.common_props);
    let mut out = BTreeMap::new();
    for d in catalog.descriptions() {
        for w in d.widgets {
            out.entry(w.name.to_string())
                .or_insert_with(|| crate::hir::compose::WidgetShape {
                    props: w
                        .props
                        .iter()
                        .chain(d.common_props)
                        .chain(framework_common)
                        .map(|p| p.name.to_string())
                        .collect(),
                });
        }
    }
    out
}

/// Front-end entry: check a crate and produce THIR.
///
/// Returns `None` when any error was reported.
pub fn check_crate(
    krate: &Crate,
    catalog: &dyn ApiCatalog,
    diags: &mut Diagnostics,
) -> Option<Program> {
    match check_crate_with_file_check(krate, catalog, diags, &mut |_, _| {
        Ok::<(), std::convert::Infallible>(())
    }) {
        Ok(program) => program,
        Err(never) => match never {},
    }
}

/// Front-end entry: check a crate and produce THIR, invoking `check_file` on
/// any expression-level `macro_rules!` expansion before lowering it.
pub fn check_crate_with_file_check<E>(
    krate: &Crate,
    catalog: &dyn ApiCatalog,
    diags: &mut Diagnostics,
    check_file: &mut dyn FnMut(&str, &syn::File) -> Result<(), E>,
) -> Result<Option<Program>, E> {
    let resolver = Resolver::new(krate, catalog, diags);
    let mut check_err: Option<E> = None;
    let mut file_check = |path: &str, file: &syn::File| -> bool {
        if check_err.is_some() {
            return false;
        }
        match check_file(path, file) {
            Ok(()) => true,
            Err(err) => {
                check_err = Some(err);
                false
            }
        }
    };
    let program = {
        let mut cx = Cx {
            krate,
            res: resolver,
            catalog,
            diags: std::mem::take(diags),
            impls: Vec::new(),
            adts: BTreeMap::new(),
            adts_in_progress: BTreeSet::new(),
            instances: HashMap::new(),
            instance_keys: Vec::new(),
            generic_scopes: Vec::new(),
            mono: mono::MonoState::default(),
            fns: Vec::new(),
            queue: VecDeque::new(),
            deferred_row_fns: Vec::new(),
            consts: HashMap::new(),
            const_defs: Vec::new(),
            views: Vec::new(),
            next_promoted: krate.def_count() as u32,
            macros: krate.macro_scopes.clone(),
            macro_budget: krate.macro_budget.clone(),
            file_check: Some(&mut file_check),
            opaque: Default::default(),
            erased_args: Vec::new(),
            dynamic_models: BTreeSet::new(),
            requirements: BTreeMap::new(),
            component_styles: BTreeMap::new(),
            constraints: BTreeMap::new(),
        };
        cx.collect_impls();
        cx.collect_component_rules();
        cx.collect_dynamic_models();
        cx.check_items();
        while let Some(id) = cx.queue.pop_front() {
            cx.lower_fn_instance(id);
        }
        cx.check_uninstantiated_row_helpers();
        while let Some(id) = cx.queue.pop_front() {
            cx.lower_fn_instance(id);
        }
        cx.check_moves();
        *diags = std::mem::take(&mut cx.diags);
        if diags.has_errors() {
            None
        } else {
            let mut adts: Vec<AdtDef> = cx.adts.values().flatten().cloned().collect();
            adts.sort_by_key(|a| a.def);
            let mut program = Program {
                adts,
                fns: std::mem::take(&mut cx.fns)
                    .into_iter()
                    .map(|f| f.expect("lowered"))
                    .collect(),
                consts: std::mem::take(&mut cx.const_defs),
                views: std::mem::take(&mut cx.views),
            };
            cx.finish_generics(&mut program);
            widget_ids::check(&program, &krate.sources, diags);
            (!diags.has_errors()).then_some(program)
        }
    };
    if let Some(err) = check_err {
        return Err(err);
    }
    Ok(program)
}

pub(crate) struct Cx<'a> {
    pub krate: &'a Crate,
    pub res: Resolver<'a>,
    pub catalog: &'a dyn ApiCatalog,
    pub diags: Diagnostics,
    impls: Vec<ImplInfo>,
    adts: BTreeMap<DefId, Option<AdtDef>>,
    adts_in_progress: BTreeSet<DefId>,
    instances: HashMap<InstanceKey, FnId>,
    fns: Vec<Option<FnDef>>,
    queue: VecDeque<FnId>,
    /// Non-generic helpers taking a `&C` / `&mut C` component reference:
    /// deferred until callers request Value and/or Row specializations, and
    /// fallback-checked as Value only if uncalled anywhere.
    deferred_row_fns: Vec<DefId>,
    instance_keys: Vec<InstanceKey>,
    /// Generic parameters in scope while lowering a signature or a body:
    /// each name maps to its concrete type (a monomorphized instance) or to
    /// an inference variable (a call site). Only the innermost scope is
    /// visible.
    generic_scopes: Vec<HashMap<String, Ty>>,
    mono: mono::MonoState,
    consts: HashMap<DefId, ConstState>,
    const_defs: Vec<ConstDef>,
    views: Vec<ViewDef>,
    /// The id the next promoted borrow takes as a constant of its own,
    /// past every item of the crate.
    next_promoted: u32,
    pub macros: crate::hir::macros::MacroScopes,
    pub macro_budget: crate::hir::macros::MacroBudget,
    file_check: Option<&'a mut dyn FnMut(&str, &syn::File) -> bool>,
    opaque: opaque::OpaqueReturns,
    /// The types filling the erased type parameters of the native call
    /// being typed (`TyRef::Param(i)`), one inference variable each.
    pub(crate) erased_args: Vec<Ty>,
    /// `#[model]` structs that can have multiple live instances (items of a
    /// `ModelList<M>` or owned children of one).
    dynamic_models: BTreeSet<DefId>,
    /// Direct dependencies in declaration scope, keyed by the source struct.
    component_styles: BTreeMap<DefId, mirui_schema::widget::DefaultStyle>,
    requirements: BTreeMap<DefId, Vec<(crate::thir::CompRef, Span)>>,
    constraints: BTreeMap<DefId, std::rc::Rc<[crate::component::constraint::Member]>>,
}

impl<'a> Cx<'a> {
    pub fn check_expanded_file(&mut self, file: FileId, parsed: &syn::File) -> bool {
        let path = self.krate.sources.path(file).to_string();
        match &mut self.file_check {
            Some(f) => f(&path, parsed),
            None => true,
        }
    }

    pub fn def(&self, id: DefId) -> &'a crate::hir::Def {
        self.krate.def(id)
    }

    pub fn is_prelude(&self, id: DefId) -> bool {
        (id.0 as usize) < self.krate.prelude_defs.len()
    }

    pub fn error(&mut self, code: crate::diag::Code, span: Span, message: impl Into<String>) {
        self.diags.error(code, span, message);
    }

    /// Readable type name for messages.
    pub fn ty_name(&self, ty: &Ty) -> String {
        match ty {
            Ty::Adt(id) => self.krate.path_of(*id),
            Ty::Generic(id, args) => self.generic_name(*id, args),
            Ty::Opaque(i) => self.opaque_name(*i),
            Ty::ArrayParam(t, n) => format!("[{}; {}]", self.ty_name(t), self.ty_name(n)),
            Ty::Tuple(ts) => {
                let inner: Vec<String> = ts.iter().map(|t| self.ty_name(t)).collect();
                if ts.len() == 1 {
                    format!("({},)", inner[0])
                } else {
                    format!("({})", inner.join(", "))
                }
            }
            Ty::Array(t, n) => format!("[{}; {n}]", self.ty_name(t)),
            Ty::Slice(t) => format!("[{}]", self.ty_name(t)),
            Ty::Ref(m, t) => format!("&{}{}", if *m { "mut " } else { "" }, self.ty_name(t)),
            Ty::Option(t) => format!("Option<{}>", self.ty_name(t)),
            Ty::Vec(t) => format!("Vec<{}>", self.ty_name(t)),
            Ty::Cow(t) => format!("Cow<'static, [{}]>", self.ty_name(t)),
            Ty::Signal(t) => format!("Signal<{}>", self.ty_name(t)),
            Ty::ModelList(t, true) => format!("ModelListHandle<{}>", self.ty_name(t)),
            Ty::ModelList(t, false) => format!("ModelList<{}>", self.ty_name(t)),
            Ty::ModelMap(k, v, true) => {
                format!("ModelMapHandle<{}, {}>", self.ty_name(k), self.ty_name(v))
            }
            Ty::ModelMap(k, v, false) => {
                format!("ModelMap<{}, {}>", self.ty_name(k), self.ty_name(v))
            }
            Ty::ModelSet(k, true) => format!("ModelSetHandle<{}>", self.ty_name(k)),
            Ty::ModelSet(k, false) => format!("ModelSet<{}>", self.ty_name(k)),
            Ty::Result(a, b) => format!("Result<{}, {}>", self.ty_name(a), self.ty_name(b)),
            other => other.to_string(),
        }
    }

    // ---------------------------------------------------------------- impls

    fn collect_impls(&mut self) {
        static PRELUDE_IMPLS: std::sync::OnceLock<Vec<ImplInfo>> = std::sync::OnceLock::new();
        if let Some(cached) = PRELUDE_IMPLS.get() {
            self.impls.extend_from_slice(cached);
        } else {
            let prelude_len = self.krate.prelude_defs.len() as u32;
            self.collect_impls_in((0..prelude_len).map(DefId));
            let _ = PRELUDE_IMPLS.set(self.impls.clone());
        }
        let user_ids: Vec<DefId> = self.krate.user_ids().collect();
        self.collect_impls_in(user_ids.into_iter());
    }

    fn collect_impls_in(&mut self, ids: impl Iterator<Item = DefId>) {
        for id in ids {
            let def = self.krate.def(id);
            let ItemNode::Impl {
                self_ty,
                trait_path,
                ..
            } = &def.node
            else {
                continue;
            };
            let ty = self.with_param_scope(id, |cx| {
                cx.lower_ty(def.module, None, self_ty, def.file, None)
            });
            let trait_def = match trait_path {
                Some(path) => {
                    let segs = path_segments(path);
                    match self.res.resolve_segments(def.module, &segs, Ns::Type) {
                        Some(pr) if pr.consumed == segs.len() => match pr.res {
                            Res::Def(t) if self.krate.def(t).kind == DefKind::Trait => Some(t),
                            Res::Err => continue,
                            _ => {
                                self.error(
                                    codes::NOT_A_TYPE,
                                    Span::of_node(def.file, path),
                                    format!("`{}` is not a trait", segs.join("::")),
                                );
                                continue;
                            }
                        },
                        _ => {
                            // Traits of the framework (`Display`, operator traits, ...)
                            // are not implementable from dynamic modules.
                            self.error(
                                codes::UNRESOLVED_NAME,
                                Span::of_node(def.file, path),
                                format!("cannot find trait `{}` in this scope", segs.join("::")),
                            );
                            continue;
                        }
                    }
                }
                None => None,
            };
            if ty.is_error() {
                continue;
            }
            self.impls.push(ImplInfo {
                def: id,
                self_ty: ty,
                trait_def,
            });
        }
    }

    pub(crate) fn impl_items(&self, impl_def: DefId) -> &'a [DefId] {
        match &self.krate.def(impl_def).node {
            ItemNode::Impl { items, .. } | ItemNode::Trait { items, .. } => items,
            _ => &[],
        }
    }

    pub(crate) fn impl_self_ty(&self, impl_def: DefId) -> Option<Ty> {
        self.impls
            .iter()
            .find(|i| i.def == impl_def)
            .map(|i| i.self_ty.clone())
    }

    /// Inherent associated item `name` of `ty`.
    pub(crate) fn inherent_item(&self, ty: &Ty, name: &str) -> Option<DefId> {
        self.impls
            .iter()
            .filter(|i| i.trait_def.is_none() && mono::impl_matches(&i.self_ty, ty))
            .flat_map(|i| self.impl_items(i.def).iter().copied())
            .find(|&item| self.krate.def(item).name == name)
    }

    /// Trait-provided item `name` for `ty`: (item def, trait def). The item is
    /// the impl's own item or the trait's default.
    pub(crate) fn trait_item(&self, ty: &Ty, name: &str) -> Option<(DefId, DefId)> {
        self.trait_item_in(ty, None, name)
    }

    /// [`Self::trait_item`] among the impls of trait `only`, when given
    /// (`Debug::fmt` and `Display::fmt` share a name).
    pub(crate) fn trait_item_in(
        &self,
        ty: &Ty,
        only: Option<DefId>,
        name: &str,
    ) -> Option<(DefId, DefId)> {
        if let Some(found) = self.trait_item_by_bounds(ty, only, name) {
            return found;
        }
        for info in self
            .impls
            .iter()
            .filter(|i| mono::impl_matches(&i.self_ty, ty))
        {
            let Some(tr) = info.trait_def else { continue };
            if only.is_some_and(|o| o != tr) {
                continue;
            }
            if let Some(&item) = self
                .impl_items(info.def)
                .iter()
                .find(|&&item| self.krate.def(item).name == name)
            {
                return Some((item, tr));
            }
            if let Some(&item) = self
                .impl_items(tr)
                .iter()
                .find(|&&item| self.krate.def(item).name == name)
            {
                return Some((item, tr));
            }
        }
        None
    }

    /// `true` when `ty` implements trait `tr` (by impl or built in).
    pub(crate) fn implements(&self, ty: &Ty, lang: &str) -> bool {
        if matches!(ty, Ty::Opaque(_)) {
            return self.bound_implements(ty, lang);
        }
        let Some(tr) = self.lang_trait(lang) else {
            return false;
        };
        self.impls
            .iter()
            .any(|i| i.trait_def == Some(tr) && mono::impl_matches(&i.self_ty, ty))
    }

    pub(crate) fn lang_trait(&self, lang: &str) -> Option<DefId> {
        self.impl_items(self.krate.prelude)
            .iter()
            .copied()
            .chain(self.prelude_items())
            .find(|&d| {
                let def = self.krate.def(d);
                def.kind == DefKind::Trait && def.attrs.lang.as_deref() == Some(lang)
            })
    }

    /// A `core` type the API describes by name (`NonZeroU16`), as the
    /// prelude defines it.
    fn core_type(&self, name: &str) -> Option<DefId> {
        self.prelude_items().into_iter().find(|&d| {
            let def = self.krate.def(d);
            def.kind == crate::hir::DefKind::Struct && def.name == name
        })
    }

    fn prelude_items(&self) -> Vec<DefId> {
        match &self.krate.def(self.krate.prelude).node {
            ItemNode::Mod { items, .. } => items.clone(),
            _ => Vec::new(),
        }
    }

    /// Copy types: primitives, refs, fn pointers, extern types marked `Copy`,
    /// and ADTs deriving `Copy`.
    /// Whether `ty` is a module `#[model]` struct: `&Name` is a handle to
    /// its registered instance.
    pub(crate) fn is_model_ty(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Adt(a) if self.krate.def(*a).attrs.model)
    }

    /// Whether `id` is a `#[model]` struct that can have multiple live
    /// instances (an item of a `ModelList<M>` or an owned child of one).
    pub(crate) fn is_dynamic_model(&self, id: DefId) -> bool {
        self.dynamic_models.contains(&id)
    }

    /// Build every `#[model]` struct's `AdtDef` and mark every model reachable
    /// under a `ModelList<M>` as dynamic.
    fn collect_dynamic_models(&mut self) {
        let model_ids: Vec<DefId> = self
            .krate
            .ids()
            .filter(|&id| {
                let d = self.krate.def(id);
                d.kind == DefKind::Struct && d.attrs.model
            })
            .collect();
        for &id in &model_ids {
            self.adt(id);
        }
        let mut queue = VecDeque::new();
        for &id in &model_ids {
            let Some(adt) = self.adts.get(&id).and_then(Option::as_ref) else {
                continue;
            };
            for field in adt.variants.iter().flat_map(|v| &v.fields) {
                match &field.ty {
                    Ty::ModelList(item, _) | Ty::ModelMap(_, item, _) => {
                        if let Ty::Adt(item_id) = **item
                            && self.dynamic_models.insert(item_id)
                        {
                            queue.push_back(item_id);
                        }
                    }
                    _ => {}
                }
            }
        }
        while let Some(id) = queue.pop_front() {
            let children: Vec<DefId> = self
                .adts
                .get(&id)
                .and_then(Option::as_ref)
                .into_iter()
                .flat_map(|adt| adt.variants.iter().flat_map(|v| &v.fields))
                .filter_map(|f| match &f.ty {
                    Ty::Adt(child) if self.krate.def(*child).attrs.model => Some(*child),
                    Ty::ModelList(item, _) | Ty::ModelMap(_, item, _) => match **item {
                        Ty::Adt(child) if self.krate.def(child).attrs.model => Some(child),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            for child in children {
                if self.dynamic_models.insert(child) {
                    queue.push_back(child);
                }
            }
        }
        for &id in &self.dynamic_models {
            if let Some(Some(adt)) = self.adts.get_mut(&id) {
                adt.is_dynamic_model = true;
            }
        }
    }

    pub(crate) fn is_copy(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Unit
            | Ty::Bool
            | Ty::Char
            | Ty::Int(_)
            | Ty::Float(_)
            | Ty::Never
            | Ty::FnPtr(..)
            | Ty::Error => true,
            Ty::Ref(m, _) => !*m,
            Ty::Tuple(ts) => ts.iter().all(|t| self.is_copy(t)),
            Ty::Array(t, _) | Ty::Option(t) => self.is_copy(t),
            Ty::Result(a, b) => self.is_copy(a) && self.is_copy(b),
            Ty::Extern(e) => e.desc.derives.contains(mirui_schema::api::Derives::COPY),
            // A handle names a registered instance; a prepared local owns one.
            Ty::Model(m) => !m.prepared,
            Ty::ModelList(_, handle) | Ty::ModelMap(_, _, handle) | Ty::ModelSet(_, handle) => {
                *handle
            }
            Ty::Adt(_) | Ty::Generic(..) => self.implements(ty, "Copy"),
            Ty::Opaque(_) => self.bound_implements(ty, "Copy"),
            _ => false,
        }
    }

    /// Whether values of `ty` are plain bits throughout, so that a native
    /// may copy, compare and drop them without looking inside: no string,
    /// vector, reference, closure, model handle or native object anywhere.
    pub(crate) fn is_plain(&mut self, ty: &Ty, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        match ty {
            Ty::Unit | Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) | Ty::Never | Ty::Error => {
                true
            }
            Ty::Tuple(ts) => ts.iter().all(|t| self.is_plain(t, depth + 1)),
            Ty::Array(t, _) | Ty::Option(t) | Ty::Range(t, _) => self.is_plain(t, depth + 1),
            Ty::Result(a, b) => self.is_plain(a, depth + 1) && self.is_plain(b, depth + 1),
            Ty::Adt(_) | Ty::Generic(..) => match self.adt_of(ty) {
                Some(adt) => adt
                    .variants
                    .iter()
                    .flat_map(|v| v.fields.iter())
                    .all(|f| self.is_plain(&f.ty, depth + 1)),
                None => false,
            },
            _ => false,
        }
    }

    /// Whether `ty` is a valid `Ord` key type for `ModelMap<K, M>` / `ModelSet<K>`.
    /// Emits an actionable diagnostic and returns `false` when unsupported.
    pub(crate) fn validate_collection_key_ty(
        &mut self,
        collection_name: &str,
        ty: &Ty,
        span: Span,
    ) -> bool {
        if matches!(ty, Ty::Error | Ty::Infer(_) | Ty::Param(_) | Ty::Opaque(_)) {
            return true;
        }
        match self.count_collection_key_parts(ty, 0) {
            Ok(0) => {
                let shown = self.ty_name(ty);
                self.diags.push(
                    Diagnostic::error(
                        codes::UNKNOWN_TYPE,
                        span,
                        format!("`{collection_name}` key type `{shown}` has no key components"),
                    )
                    .help(
                        "use a non-empty `Ord` key such as `i32`, `u64`, `String`, `Fixed`, or a fieldless `#[derive(Ord)]` enum",
                    ),
                );
                false
            }
            Ok(n) if n > 16 => {
                let shown = self.ty_name(ty);
                self.diags.push(
                    Diagnostic::error(
                        codes::UNKNOWN_TYPE,
                        span,
                        format!(
                            "`{collection_name}` key type `{shown}` has {n} key components (limit 16)"
                        ),
                    )
                    .help("reduce the number of fields in the composite key to at most 16"),
                );
                false
            }
            Ok(_) => true,
            Err((msg, help)) => {
                self.diags.push(
                    Diagnostic::error(
                        codes::UNKNOWN_TYPE,
                        span,
                        format!("invalid `{collection_name}` key type: {msg}"),
                    )
                    .help(help),
                );
                false
            }
        }
    }

    fn count_collection_key_parts(
        &mut self,
        ty: &Ty,
        depth: u32,
    ) -> Result<usize, (String, String)> {
        if depth > 16 {
            return Err((
                "key type nests too deeply".into(),
                "use a flat scalar, `Fixed`, `String`, fieldless `enum`, or small tuple key".into(),
            ));
        }
        match ty {
            Ty::Error | Ty::Infer(_) | Ty::Param(_) | Ty::Opaque(_) => Ok(1),
            Ty::Bool | Ty::Char | Ty::Int(_) | Ty::String => Ok(1),
            Ty::Extern(x) if x.desc.name == "Fixed" => Ok(1),
            Ty::Float(f) => Err((
                format!(
                    "floating-point type `{}` does not implement `Ord`",
                    f.name()
                ),
                "use an integer, `Fixed`, `String`, or fieldless `#[derive(Ord)]` enum key instead"
                    .into(),
            )),
            Ty::Tuple(ts) => {
                if ts.is_empty() {
                    return Err((
                        "unit `()` is not a valid collection key".into(),
                        "use a non-empty `Ord` key such as `i32`, `u64`, `String`, `Fixed`, or a fieldless `#[derive(Ord)]` enum".into(),
                    ));
                }
                let mut total = 0usize;
                for t in ts {
                    total += self.count_collection_key_parts(t, depth + 1)?;
                }
                Ok(total)
            }
            Ty::Adt(id) => {
                let Some(adt) = self.adt(*id).cloned() else {
                    return Err((
                        format!("unknown type `{}`", self.ty_name(ty)),
                        "define the key type as a fieldless `#[derive(Ord)]` enum or composite struct".into(),
                    ));
                };
                if adt.is_model {
                    return Err((
                        format!("`#[model]` struct `{}` cannot be used as a collection key", adt.name),
                        "use an `Ord` value key (`i32`, `u64`, `String`, `Fixed`, or a fieldless `enum`) instead".into(),
                    ));
                }
                if !self.implements(ty, "Ord") {
                    return Err((
                        format!("type `{}` does not implement `Ord`", adt.name),
                        format!(
                            "add `#[derive(PartialEq, Eq, PartialOrd, Ord)]` to `{}`",
                            adt.name
                        ),
                    ));
                }
                match adt.kind {
                    AdtKind::Enum => {
                        if adt.variants.iter().all(|v| v.fields.is_empty()) {
                            Ok(1)
                        } else {
                            Err((
                                format!("enum `{}` has variants with payload fields", adt.name),
                                "collection enum keys must be fieldless (unit-variant) enums"
                                    .into(),
                            ))
                        }
                    }
                    AdtKind::Struct => {
                        let fields = &adt.variants[0].fields;
                        if fields.is_empty() {
                            return Err((
                                format!("empty struct `{}` has no key components", adt.name),
                                "add at least one `Ord` key field or use a scalar / unit `enum` key".into(),
                            ));
                        }
                        let mut total = 0usize;
                        for f in fields {
                            total += self.count_collection_key_parts(&f.ty, depth + 1)?;
                        }
                        Ok(total)
                    }
                }
            }
            _ => {
                let shown = self.ty_name(ty);
                Err((
                    format!("`{shown}` is not a supported key type"),
                    "supported keys are `bool`, integers (`i8..i64`, `isize`, `u8..u64`, `usize`), `char`, `Fixed`, `String`, fieldless `#[derive(Ord)]` enums, and tuples/structs of up to 16 of those".into(),
                ))
            }
        }
    }

    // ---------------------------------------------------------------- types

    /// Lower a syntactic type. `vars` enables `_` placeholders.
    pub(crate) fn lower_ty(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        ty: &syn::Type,
        file: FileId,
        mut vars: Option<&mut Vars>,
    ) -> Ty {
        let span = Span::of_node(file, ty);
        match ty {
            syn::Type::Paren(p) => self.lower_ty(module, self_ty, &p.elem, file, vars),
            syn::Type::Group(g) => self.lower_ty(module, self_ty, &g.elem, file, vars),
            syn::Type::Tuple(t) => Ty::Tuple(
                t.elems
                    .iter()
                    .map(|e| self.lower_ty(module, self_ty, e, file, vars.as_deref_mut()))
                    .collect::<Vec<_>>(),
            )
            .normalize_unit(),
            syn::Type::Never(_) => Ty::Never,
            syn::Type::Infer(_) => match vars {
                Some(v) => v.general(),
                None => {
                    self.error(
                        codes::TYPE_ANNOTATIONS_NEEDED,
                        span,
                        "the placeholder `_` is not allowed in item signatures",
                    );
                    Ty::Error
                }
            },
            // Lifetimes are annotations: borrows never outlive the callback.
            syn::Type::Reference(r) => {
                let inner = self.lower_ty(module, self_ty, &r.elem, file, vars);
                Ty::Ref(r.mutability.is_some(), Box::new(inner))
            }
            syn::Type::Slice(s) => Ty::Slice(Box::new(
                self.lower_ty(module, self_ty, &s.elem, file, vars),
            )),
            syn::Type::Array(a) => {
                let elem = self.lower_ty(module, self_ty, &a.elem, file, vars);
                match self.generic_len(&a.len) {
                    Some(Ty::ConstArg(n)) => {
                        return match u32::try_from(n) {
                            Ok(n) => Ty::Array(Box::new(elem), n),
                            Err(_) => Ty::Error,
                        };
                    }
                    Some(len) => return Ty::ArrayParam(Box::new(elem), Box::new(len)),
                    None => {}
                }
                match self.eval_usize(module, self_ty, &a.len, file) {
                    Some(n) => Ty::Array(Box::new(elem), n),
                    None => Ty::Error,
                }
            }
            syn::Type::BareFn(f) => {
                let params = f
                    .inputs
                    .iter()
                    .map(|a| self.lower_ty(module, self_ty, &a.ty, file, vars.as_deref_mut()))
                    .collect();
                let ret = match &f.output {
                    syn::ReturnType::Default => Ty::Unit,
                    syn::ReturnType::Type(_, t) => self.lower_ty(module, self_ty, t, file, vars),
                };
                Ty::FnPtr(params, Box::new(ret))
            }
            syn::Type::ImplTrait(_) => {
                self.error(
                    codes::IMPL_TRAIT,
                    span,
                    "`impl Trait` types are not supported in dynamic modules",
                );
                Ty::Error
            }
            syn::Type::TraitObject(_) => {
                self.error(
                    codes::DYN_TRAIT,
                    span,
                    "trait objects (`dyn Trait`) are not supported in dynamic modules",
                );
                Ty::Error
            }
            syn::Type::Ptr(_) => {
                self.error(
                    codes::RAW_POINTER,
                    span,
                    "raw pointers are not supported in dynamic modules",
                );
                Ty::Error
            }
            syn::Type::Path(p) => {
                if let Some(q) = &p.qself {
                    return self.qualified_ty(module, self_ty, q, &p.path, file, span);
                }
                self.lower_path_ty(module, self_ty, &p.path, file, vars)
            }
            syn::Type::Macro(m) if crate::model::is_model_macro_path(&m.mac.path) => {
                // `model!(owned Child)`: the model type itself, which its
                // owner holds; `model!(Name)`: a handle to a registered
                // instance, `&Name`; `model!(optional Name)`: `Option<&Name>`.
                let mut tokens: Vec<proc_macro2::TokenTree> =
                    m.mac.tokens.clone().into_iter().collect();
                let owned = matches!(tokens.first(), Some(proc_macro2::TokenTree::Ident(i)) if i == "owned");
                let optional = !owned
                    && matches!(tokens.first(), Some(proc_macro2::TokenTree::Ident(i)) if i == "optional");
                if owned || optional {
                    tokens.remove(0);
                }
                let stream: proc_macro2::TokenStream = tokens.into_iter().collect();
                match syn::parse2::<syn::Path>(stream) {
                    Ok(path) => {
                        let ty = self.lower_path_ty(module, self_ty, &path, file, vars);
                        if let Ty::Model(m) = ty {
                            let inner = Ty::Model(ModelTy {
                                prepared: false,
                                ..m
                            });
                            return if optional {
                                Ty::Option(Box::new(inner))
                            } else {
                                inner
                            };
                        }
                        if let Ty::ModelList(item, _) = ty {
                            return if owned {
                                Ty::ModelList(item, false)
                            } else if optional {
                                Ty::Option(Box::new(Ty::ModelList(item, true)))
                            } else {
                                Ty::ModelList(item, true)
                            };
                        }
                        if let Ty::ModelMap(key, item, _) = ty {
                            return if owned {
                                Ty::ModelMap(key, item, false)
                            } else if optional {
                                Ty::Option(Box::new(Ty::ModelMap(key, item, true)))
                            } else {
                                Ty::ModelMap(key, item, true)
                            };
                        }
                        if let Ty::ModelSet(key, _) = ty {
                            return if owned {
                                Ty::ModelSet(key, false)
                            } else if optional {
                                Ty::Option(Box::new(Ty::ModelSet(key, true)))
                            } else {
                                Ty::ModelSet(key, true)
                            };
                        }
                        if !matches!(&ty, Ty::Adt(a) if self.krate.def(*a).attrs.model)
                            && ty != Ty::Error
                        {
                            self.error(
                                codes::UNKNOWN_TYPE,
                                span,
                                format!("`model!` names `{ty}`, which is not a `#[model]` struct"),
                            );
                            return Ty::Error;
                        }
                        if owned || ty == Ty::Error {
                            ty
                        } else if optional {
                            Ty::Option(Box::new(Ty::Ref(false, Box::new(ty))))
                        } else {
                            Ty::Ref(false, Box::new(ty))
                        }
                    }
                    Err(_) => {
                        self.error(
                            codes::UNKNOWN_TYPE,
                            span,
                            "expected `model!(Name)` or `model!(optional Name)`",
                        );
                        Ty::Error
                    }
                }
            }
            syn::Type::Macro(m) => {
                self.error(
                    codes::UNKNOWN_TYPE,
                    span,
                    format!(
                        "type macro `{}!` is not supported here",
                        m.mac
                            .path
                            .segments
                            .last()
                            .map(|s| s.ident.unraw().to_string())
                            .unwrap_or_default()
                    ),
                );
                Ty::Error
            }
            _ => {
                self.error(codes::UNKNOWN_TYPE, span, "unsupported type");
                Ty::Error
            }
        }
    }

    fn generic_args(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        seg: &syn::PathSegment,
        file: FileId,
        mut vars: Option<&mut Vars>,
    ) -> Vec<Ty> {
        match &seg.arguments {
            syn::PathArguments::AngleBracketed(a) => a
                .args
                .iter()
                .filter_map(|arg| match arg {
                    syn::GenericArgument::Type(t) => {
                        Some(self.lower_ty(module, self_ty, t, file, vars.as_deref_mut()))
                    }
                    syn::GenericArgument::Lifetime(_) => None,
                    other => {
                        self.error(
                            codes::GENERICS,
                            Span::of_node(file, other),
                            "unsupported generic argument",
                        );
                        Some(Ty::Error)
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    fn lower_path_ty(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        path: &syn::Path,
        file: FileId,
        mut vars: Option<&mut Vars>,
    ) -> Ty {
        let span = Span::of_node(file, path);
        let segs = path_segments(path);
        if segs.len() == 1 && segs[0] == "Self" {
            return match self_ty {
                Some(t) => t.clone(),
                None => {
                    self.error(
                        codes::UNRESOLVED_NAME,
                        span,
                        "`Self` is only available in impls and traits",
                    );
                    Ty::Error
                }
            };
        }
        if segs.len() == 1
            && let Some(t) = self
                .generic_scopes
                .last()
                .and_then(|scope| scope.get(&segs[0]))
        {
            return t.clone();
        }
        if let Some(t) = self.assoc_path_ty(self_ty, &segs, span) {
            return t;
        }
        let last = path.segments.last().expect("non-empty path");
        let Some(pr) = self.res.resolve_segments(module, &segs, Ns::Type) else {
            self.res
                .report_unresolved(&mut self.diags, span, &segs.join("::"), Ns::Type);
            return Ty::Error;
        };
        if let Res::Def(id) = pr.res
            && pr.consumed == segs.len()
            && self.is_generic_adt(id)
        {
            return self.generic_adt_ty(id, last, module, self_ty, file, vars, span);
        }
        let args = self.generic_args(module, self_ty, last, file, vars.as_deref_mut());
        if pr.consumed != segs.len() {
            if pr.res != Res::Err {
                self.error(
                    codes::ASSOC_TYPE,
                    span,
                    format!("cannot find type `{}`", segs.join("::")),
                );
            }
            return Ty::Error;
        }
        let want = |n: usize, cx: &mut Self, args: &[Ty]| -> bool {
            if args.len() != n {
                cx.error(
                    codes::GENERICS,
                    span,
                    format!(
                        "`{}` takes {n} generic argument{}",
                        segs.last().unwrap(),
                        if n == 1 { "" } else { "s" }
                    ),
                );
                false
            } else {
                true
            }
        };
        match pr.res {
            Res::Err => Ty::Error,
            Res::Lang(lang) => match lang {
                Lang::Option => {
                    if want(1, self, &args) {
                        Ty::Option(Box::new(args[0].clone()))
                    } else {
                        Ty::Error
                    }
                }
                Lang::Result => {
                    if want(2, self, &args) {
                        Ty::Result(Box::new(args[0].clone()), Box::new(args[1].clone()))
                    } else {
                        Ty::Error
                    }
                }
                Lang::Vec => {
                    if want(1, self, &args) {
                        Ty::Vec(Box::new(args[0].clone()))
                    } else {
                        Ty::Error
                    }
                }
                Lang::Cow => {
                    if want(1, self, &args) {
                        match &args[0] {
                            Ty::Slice(elem) => Ty::Cow(elem.clone()),
                            Ty::Str => Ty::String,
                            Ty::Error => Ty::Error,
                            other => {
                                let shown = self.ty_name(other);
                                self.error(
                                    codes::UNSUPPORTED_EXPR,
                                    span,
                                    format!(
                                        "`Cow<'static, {shown}>` is not supported in dynamic modules; use `Cow<'static, [T]>` or `Cow<'static, str>`"
                                    ),
                                );
                                Ty::Error
                            }
                        }
                    } else {
                        Ty::Error
                    }
                }
                Lang::ModelList | Lang::ModelListHandle => {
                    if !want(1, self, &args) {
                        return Ty::Error;
                    }
                    let item = args[0].clone();
                    if !matches!(
                        &item,
                        Ty::Adt(a) if self.krate.def(*a).attrs.model
                    ) && !matches!(
                        &item,
                        Ty::Error | Ty::Infer(_) | Ty::Param(_) | Ty::Opaque(_)
                    ) {
                        let shown = self.ty_name(&item);
                        self.error(
                            codes::UNKNOWN_TYPE,
                            span,
                            format!("`ModelList` element type `{shown}` must be a `#[model]` struct of this module"),
                        );
                        return Ty::Error;
                    }
                    Ty::ModelList(Box::new(item), matches!(lang, Lang::ModelListHandle))
                }
                Lang::ModelMap | Lang::ModelMapHandle => {
                    if !want(2, self, &args) {
                        return Ty::Error;
                    }
                    let key = args[0].clone();
                    let item = args[1].clone();
                    if !self.validate_collection_key_ty("ModelMap", &key, span) {
                        return Ty::Error;
                    }
                    if !matches!(
                        &item,
                        Ty::Adt(a) if self.krate.def(*a).attrs.model
                    ) && !matches!(
                        &item,
                        Ty::Error | Ty::Infer(_) | Ty::Param(_) | Ty::Opaque(_)
                    ) {
                        let shown = self.ty_name(&item);
                        self.diags.push(
                            Diagnostic::error(
                                codes::UNKNOWN_TYPE,
                                span,
                                format!("`ModelMap` value type `{shown}` must be a `#[model]` struct of this module"),
                            )
                            .help("annotate the value struct with `#[model]` or store key-only data in a `ModelSet<K>`"),
                        );
                        return Ty::Error;
                    }
                    Ty::ModelMap(
                        Box::new(key),
                        Box::new(item),
                        matches!(lang, Lang::ModelMapHandle),
                    )
                }
                Lang::ModelSet | Lang::ModelSetHandle => {
                    if !want(1, self, &args) {
                        return Ty::Error;
                    }
                    let key = args[0].clone();
                    if !self.validate_collection_key_ty("ModelSet", &key, span) {
                        return Ty::Error;
                    }
                    Ty::ModelSet(Box::new(key), matches!(lang, Lang::ModelSetHandle))
                }
                Lang::Range(inclusive) => {
                    if want(1, self, &args) {
                        Ty::Range(Box::new(args[0].clone()), inclusive)
                    } else {
                        Ty::Error
                    }
                }
                Lang::String => Ty::String,
                Lang::Str => Ty::Str,
                Lang::Bool => Ty::Bool,
                Lang::Char => Ty::Char,
                Lang::Int(i) => {
                    if matches!(i, crate::thir::IntTy::I128 | crate::thir::IntTy::U128) {
                        self.error(
                            codes::I128,
                            span,
                            "128-bit integers are not supported in dynamic modules",
                        );
                        Ty::Error
                    } else {
                        Ty::Int(i)
                    }
                }
                Lang::Float(f) => Ty::Float(f),
                Lang::Indirection(name) => {
                    self.diags.push(indirection_error(name, span));
                    Ty::Error
                }
                Lang::Collection(name) => {
                    self.diags.push(
                        crate::diag::Diagnostic::error(
                            codes::UNKNOWN_TYPE,
                            span,
                            format!("`{name}` is not supported in dynamic modules"),
                        )
                        .help("use `Vec<(K, V)>` with a linear search, or a fixed-size array indexed by a key"),
                    );
                    Ty::Error
                }
                Lang::Some
                | Lang::None
                | Lang::Ok
                | Lang::Err
                | Lang::CowBorrowed
                | Lang::CowOwned => {
                    self.error(codes::NOT_A_TYPE, span, "expected a type, found a value");
                    Ty::Error
                }
            },
            Res::Def(id) => {
                let def = self.krate.def(id);
                match def.kind {
                    DefKind::Struct | DefKind::Enum => {
                        if !args.is_empty() {
                            self.error(codes::GENERICS, span, "unexpected generic arguments");
                        }
                        Ty::Adt(id)
                    }
                    DefKind::TypeAlias => {
                        let ItemNode::TypeAlias(t) = &def.node else {
                            return Ty::Error;
                        };
                        self.lower_ty(def.module, None, t, def.file, None)
                    }
                    DefKind::Trait => {
                        self.error(
                            codes::DYN_TRAIT,
                            span,
                            "trait objects are not supported in dynamic modules",
                        );
                        Ty::Error
                    }
                    _ => {
                        self.error(
                            codes::NOT_A_TYPE,
                            span,
                            format!("`{}` is not a type", segs.join("::")),
                        );
                        Ty::Error
                    }
                }
            }
            Res::Extern(ExternRes::Type(ns, desc)) => {
                if ns == "mirui" && desc.name == "Signal" && args.len() == 1 {
                    match self.described_arg(ns, desc, &args[0], span) {
                        Some(arg) => Ty::Extern(ExternTy {
                            namespace: ns,
                            desc,
                            arg: Some(arg),
                        }),
                        None => Ty::Signal(Box::new(args[0].clone())),
                    }
                } else {
                    Ty::Extern(ExternTy {
                        namespace: ns,
                        desc,
                        arg: args
                            .first()
                            .and_then(|a| self.described_arg(ns, desc, a, span)),
                    })
                }
            }
            Res::Extern(ExternRes::Model(namespace, desc)) => {
                let expected = desc.generics.len();
                let args = if expected == 0 {
                    if !args.is_empty() {
                        want(0, self, &args);
                    }
                    Vec::new()
                } else if args.is_empty() {
                    if let Some(vars) = vars {
                        (0..expected).map(|_| vars.general()).collect()
                    } else {
                        want(expected, self, &args);
                        vec![Ty::Error; expected]
                    }
                } else if want(expected, self, &args) {
                    args
                } else {
                    vec![Ty::Error; expected]
                };
                Ty::Model(ModelTy {
                    namespace,
                    desc,
                    prepared: true,
                    args,
                })
            }
            Res::Extern(_) => {
                self.error(
                    codes::NOT_A_TYPE,
                    span,
                    format!("`{}` is not a type", segs.join("::")),
                );
                Ty::Error
            }
        }
    }

    /// Type of a catalog type reference.
    pub(crate) fn ty_from_ref(&mut self, tr: &TyRef, span: Span) -> Ty {
        use crate::thir::{FloatTy, IntTy};
        match tr {
            TyRef::Unit => Ty::Unit,
            TyRef::Bool => Ty::Bool,
            TyRef::Char => Ty::Char,
            TyRef::I8 => Ty::Int(IntTy::I8),
            TyRef::I16 => Ty::Int(IntTy::I16),
            TyRef::I32 => Ty::Int(IntTy::I32),
            TyRef::I64 => Ty::Int(IntTy::I64),
            TyRef::Isize => Ty::Int(IntTy::Isize),
            TyRef::U8 => Ty::Int(IntTy::U8),
            TyRef::U16 => Ty::Int(IntTy::U16),
            TyRef::U32 => Ty::Int(IntTy::U32),
            TyRef::U64 => Ty::Int(IntTy::U64),
            TyRef::Usize => Ty::Int(IntTy::Usize),
            TyRef::F32 => Ty::Float(FloatTy::F32),
            TyRef::F64 => Ty::Float(FloatTy::F64),
            TyRef::Str => Ty::Ref(false, Box::new(Ty::Str)),
            TyRef::String => Ty::String,
            // The callee receives the target; callers convert into it.
            TyRef::Into(t) => self.ty_from_ref(t, span),
            // The callee receives the elements; callers pass an array or a
            // `Vec` of them.
            TyRef::IntoIter(t) => Ty::Vec(Box::new(self.ty_from_ref(t, span))),
            TyRef::Named(p) if p.namespace == "core" && p.name == "Range" && p.args.len() == 1 => {
                Ty::Range(Box::new(self.ty_from_ref(&p.args[0], span)), false)
            }
            TyRef::Named(p) if p.namespace == "core" => match self.core_type(p.name) {
                Some(d) => Ty::Adt(d),
                None => {
                    self.error(
                        codes::UNKNOWN_EXTERN,
                        span,
                        format!(
                            "type `core::{}` is not available to dynamic modules",
                            p.name
                        ),
                    );
                    Ty::Error
                }
            },
            TyRef::Named(p) => {
                if let Some(desc) = self.catalog.find_type(p.namespace, p.name) {
                    Ty::Extern(ExternTy {
                        namespace: p.namespace,
                        desc,
                        arg: ExternTy::arg_of(p.args),
                    })
                } else if let Some(desc) = self.catalog.find_model(p.namespace, p.name) {
                    // In catalog type references (fields, event payloads,
                    // parameters), a framework model names its handle;
                    // `CallableRef::ModelNew` marks its return `prepared: true`.
                    let args = p.args.iter().map(|a| self.ty_from_ref(a, span)).collect();
                    Ty::Model(ModelTy {
                        namespace: p.namespace,
                        desc,
                        prepared: false,
                        args,
                    })
                } else {
                    self.error(
                        codes::UNKNOWN_EXTERN,
                        span,
                        format!(
                            "type `{}::{}` is missing from the API catalog",
                            p.namespace, p.name
                        ),
                    );
                    Ty::Error
                }
            }
            TyRef::Option(t) => Ty::Option(Box::new(self.ty_from_ref(t, span))),
            TyRef::Result(a, b) => Ty::Result(
                Box::new(self.ty_from_ref(a, span)),
                Box::new(self.ty_from_ref(b, span)),
            ),
            TyRef::Tuple(ts) => {
                Ty::Tuple(ts.iter().map(|t| self.ty_from_ref(t, span)).collect()).normalize_unit()
            }
            TyRef::Array(t, n) => Ty::Array(Box::new(self.ty_from_ref(t, span)), *n),
            // Unsized: a parameter is `Ref(&Slice(T))` or `RefMut(&Slice(T))`.
            TyRef::Slice(t) => Ty::Slice(Box::new(self.ty_from_ref(t, span))),
            TyRef::Ref(t) => Ty::Ref(false, Box::new(self.ty_from_ref(t, span))),
            TyRef::RefMut(t) => Ty::Ref(true, Box::new(self.ty_from_ref(t, span))),
            TyRef::Vec(t) | TyRef::BoundedVec(t, _) => Ty::Vec(Box::new(self.ty_from_ref(t, span))),
            TyRef::FnPtr(ps, r) => Ty::FnPtr(
                ps.iter().map(|t| self.ty_from_ref(t, span)).collect(),
                Box::new(self.ty_from_ref(r, span)),
            ),
            // Filled by the native call being typed (see `infer::closure`).
            TyRef::Param(i) => match self.erased_args.get(usize::from(*i)) {
                Some(t) => t.clone(),
                None => {
                    self.error(
                        codes::UNSUPPORTED_EXPR,
                        span,
                        "an erased type parameter is filled only at a call",
                    );
                    Ty::Error
                }
            },
            // Only a closure literal fits a closure parameter, and only a
            // native call instantiates a generic one (see `infer::closure`).
            TyRef::Closure(..) | TyRef::Generic(_) => {
                self.error(
                    codes::ESCAPING_CLOSURE,
                    span,
                    "a closure parameter takes a closure literal at the call",
                );
                Ty::Error
            }
            TyRef::Cow(t) => Ty::Cow(Box::new(self.ty_from_ref(t, span))),
        }
    }

    /// The described type argument of `ns::desc` that is `arg`: the first
    /// argument of an impl's self type the catalog describes the type at.
    fn described_arg(
        &mut self,
        ns: &'static str,
        desc: &'static TypeDesc,
        arg: &Ty,
        span: Span,
    ) -> Option<&'static TyRef> {
        if matches!(arg, Ty::Unit | Ty::Error) {
            return None;
        }
        let mut seen: Vec<&'static TyRef> = Vec::new();
        for d in self.catalog.descriptions() {
            for (_, c) in d.callables() {
                if let mirui_schema::api::CallableRef::Method { owner, .. } = c
                    && let TyRef::Named(p) = &owner.self_ty
                    && p.namespace == ns
                    && p.name == desc.name
                    && let Some(a) = ExternTy::arg_of(p.args)
                    && !seen.contains(&a)
                {
                    seen.push(a);
                }
            }
        }
        seen.into_iter().find(|a| {
            let mut diags = std::mem::take(&mut self.diags);
            let t = self.ty_from_ref(a, span);
            std::mem::swap(&mut self.diags, &mut diags);
            t == *arg
        })
    }

    /// The described method or associated function `name` of `x`, at the
    /// instantiation of its type argument when the catalog describes
    /// several.
    pub(crate) fn extern_method(
        &self,
        x: &ExternTy,
        name: &str,
    ) -> Option<mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>> {
        let mut first = None;
        for d in self.catalog.descriptions() {
            for (id, c) in d.callables() {
                if let mirui_schema::api::CallableRef::ComponentBuilder { component, item } = c
                    && item.name == name
                    && component.name == x.desc.name
                    && d.namespace == x.namespace
                {
                    return Some(mirui_schema::api::CatalogEntry {
                        namespace: d.namespace,
                        id: Some(id),
                        item: c,
                    });
                }
                let mirui_schema::api::CallableRef::Method { owner, item } = c else {
                    continue;
                };
                let TyRef::Named(p) = &owner.self_ty else {
                    continue;
                };
                if item.name != name || p.namespace != x.namespace || p.name != x.desc.name {
                    continue;
                }
                let entry = mirui_schema::api::CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: c,
                };
                let at = ExternTy::arg_of(p.args);
                if x.arg.is_none() || at == x.arg {
                    if x.arg.is_some() || at.is_none() {
                        return Some(entry);
                    }
                    first.get_or_insert(entry);
                } else if at.is_none() {
                    first.get_or_insert(entry);
                }
            }
        }
        first
    }

    /// The described instantiations of `x`'s associated function `name`,
    /// as `(entry, type argument)`, when the catalog describes it at more
    /// than one.
    pub(crate) fn extern_instantiations(
        &self,
        x: &ExternTy,
        name: &str,
    ) -> Vec<(
        mirui_schema::api::CatalogEntry<mirui_schema::api::CallableRef>,
        &'static TyRef,
    )> {
        let mut out = Vec::new();
        for d in self.catalog.descriptions() {
            for (id, c) in d.callables() {
                let mirui_schema::api::CallableRef::Method { owner, item } = c else {
                    continue;
                };
                let TyRef::Named(p) = &owner.self_ty else {
                    continue;
                };
                if item.name == name
                    && p.namespace == x.namespace
                    && p.name == x.desc.name
                    && let Some(a) = ExternTy::arg_of(p.args)
                {
                    let entry = mirui_schema::api::CatalogEntry {
                        namespace: d.namespace,
                        id: Some(id),
                        item: c,
                    };
                    out.push((entry, a));
                }
            }
        }
        if out.len() < 2 { Vec::new() } else { out }
    }

    pub(crate) fn extern_ty(&self, ns: &'static str, desc: &'static TypeDesc) -> Ty {
        Ty::Extern(ExternTy {
            namespace: ns,
            desc,
            arg: None,
        })
    }

    // ---------------------------------------------------------------- ADTs

    /// Build the definition of every struct or enum `ty` mentions, and of
    /// those their fields mention, so that code generation can lay them out
    /// (a prelude type may appear only in a signature).
    pub(crate) fn note_adts(&mut self, ty: &Ty) {
        match ty {
            Ty::Adt(id) => {
                if self.adts.contains_key(id) || self.adts_in_progress.contains(id) {
                    return;
                }
                let fields: Vec<Ty> = self
                    .adt(*id)
                    .map(|a| {
                        a.variants
                            .iter()
                            .flat_map(|v| v.fields.iter().map(|f| f.ty.clone()))
                            .collect()
                    })
                    .unwrap_or_default();
                for f in &fields {
                    self.note_adts(f);
                }
            }
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.note_adts(t)),
            Ty::FnPtr(ps, r) => {
                ps.iter().for_each(|t| self.note_adts(t));
                self.note_adts(r);
            }
            Ty::Array(t, _)
            | Ty::Slice(t)
            | Ty::Ref(_, t)
            | Ty::Option(t)
            | Ty::Vec(t)
            | Ty::Cow(t)
            | Ty::Signal(t)
            | Ty::ModelList(t, _)
            | Ty::ModelSet(t, _)
            | Ty::Range(t, _) => self.note_adts(t),
            Ty::Result(a, b) | Ty::ModelMap(a, b, _) => {
                self.note_adts(a);
                self.note_adts(b);
            }
            _ => {}
        }
    }

    /// Definition of a struct or enum, built on first use.
    pub(crate) fn adt(&mut self, id: DefId) -> Option<&AdtDef> {
        if !self.adts.contains_key(&id) {
            if !self.adts_in_progress.insert(id) {
                return None;
            }
            let built = self.with_param_scope(id, |cx| cx.build_adt(id));
            self.adts_in_progress.remove(&id);
            self.adts.insert(id, built);
        }
        self.adts.get(&id).and_then(Option::as_ref)
    }

    /// An already built struct or enum definition.
    pub(crate) fn adt_def(&self, id: DefId) -> Option<&AdtDef> {
        self.adts.get(&id).and_then(Option::as_ref)
    }

    fn build_adt(&mut self, id: DefId) -> Option<AdtDef> {
        let def = self.krate.def(id);
        let self_ty = self.template_ty(id);
        let lower_fields = |cx: &mut Self,
                            fields: &syn::Fields,
                            is_model_struct: bool|
         -> Vec<FieldDef> {
            fields
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let ty = cx.lower_ty(def.module, Some(&self_ty), &f.ty, def.file, None);
                    let fspan = Span::of_node(def.file, &f.ty);
                    cx.reject_refs_in_field(&ty, fspan);
                    if matches!(ty, Ty::ModelList(_, false)) {
                        let is_owned_macro = matches!(&f.ty, syn::Type::Macro(m) if crate::model::is_model_macro_path(&m.mac.path));
                        if !is_model_struct || !is_owned_macro {
                            cx.error(
                                codes::UNKNOWN_TYPE,
                                fspan,
                                "`ModelList` fields must be declared as `model!(owned ModelList<Item>)` on a `#[model]` struct",
                            );
                        }
                    }
                    if matches!(ty, Ty::ModelMap(_, _, false)) {
                        let is_owned_macro = matches!(&f.ty, syn::Type::Macro(m) if crate::model::is_model_macro_path(&m.mac.path));
                        if !is_model_struct || !is_owned_macro {
                            cx.error(
                                codes::UNKNOWN_TYPE,
                                fspan,
                                "`ModelMap` fields must be declared as `model!(owned ModelMap<K, Item>)` on a `#[model]` struct",
                            );
                        }
                    }
                    if matches!(ty, Ty::ModelSet(_, false)) {
                        let is_owned_macro = matches!(&f.ty, syn::Type::Macro(m) if crate::model::is_model_macro_path(&m.mac.path));
                        if !is_model_struct || !is_owned_macro {
                            cx.error(
                                codes::UNKNOWN_TYPE,
                                fspan,
                                "`ModelSet` fields must be declared as `model!(owned ModelSet<K>)` on a `#[model]` struct",
                            );
                        }
                    }
                    FieldDef {
                        name: f
                            .ident
                            .as_ref()
                            .map(|i| i.unraw().to_string())
                            .unwrap_or_else(|| i.to_string()),
                        ty,
                    }
                })
                .collect()
        };
        match &def.node {
            ItemNode::Struct(s) => {
                let fields = lower_fields(self, &s.fields, def.attrs.model);
                Some(AdtDef {
                    def: id,
                    name: def.name.clone(),
                    kind: AdtKind::Struct,
                    variants: vec![VariantDef {
                        name: def.name.clone(),
                        fields,
                        discriminant: 0,
                    }],
                    is_model: def.attrs.model,
                    is_dynamic_model: self.dynamic_models.contains(&id),
                    watches: if def.attrs.model {
                        crate::hir::watch::watch_names(&s.attrs)
                    } else {
                        Vec::new()
                    },
                    is_copy: false,
                })
            }
            ItemNode::Enum { item, .. } => {
                let mut variants = Vec::new();
                let mut next: i128 = 0;
                for v in &item.variants {
                    let fields = lower_fields(self, &v.fields, false);
                    let discriminant = match &v.discriminant {
                        Some((_, expr)) => {
                            match self.eval_const_expr(
                                def.module,
                                None,
                                expr,
                                def.file,
                                Some(Ty::Int(crate::thir::IntTy::Isize)),
                            ) {
                                Some(ConstValue::Int(n)) => n,
                                _ => next,
                            }
                        }
                        None => next,
                    };
                    next = discriminant + 1;
                    variants.push(VariantDef {
                        name: v.ident.unraw().to_string(),
                        fields,
                        discriminant,
                    });
                }
                Some(AdtDef {
                    def: id,
                    name: def.name.clone(),
                    kind: AdtKind::Enum,
                    variants,
                    is_model: false,
                    is_dynamic_model: false,
                    watches: Vec::new(),
                    is_copy: false,
                })
            }
            _ => None,
        }
    }

    fn reject_refs_in_field(&mut self, ty: &Ty, span: Span) {
        // `&'static str` / `&'static [T]` fields are allowed: they point into
        // constant data. Any other reference stored in a struct is rejected.
        let bad = match ty {
            Ty::Ref(false, inner) => {
                !matches!(**inner, Ty::Str | Ty::Slice(_)) && !self.is_model_ty(inner)
            }
            Ty::Ref(true, _) => true,
            _ => false,
        };
        if bad {
            self.diags.push(
                Diagnostic::error(
                    codes::REF_IN_STRUCT,
                    span,
                    "references stored in structs are not supported in dynamic modules",
                )
                .help(
                    "store the value itself, or an index or key to find it again; \
                     text that lives as long as the program is `&'static str`, owned text `String`",
                ),
            );
        }
    }

    // ---------------------------------------------------------------- signatures

    /// `Self` type of an associated item (impl self type, or `instance` for trait items).
    pub(crate) fn self_ty_of(&self, item: DefId, instance: Option<&Ty>) -> Option<Ty> {
        let parent = self.krate.def(item).parent?;
        match self.krate.def(parent).kind {
            DefKind::Impl => self
                .impl_self_ty(parent)
                .map(|t| self.impl_self_in_scope(parent, t)),
            DefKind::Trait => instance.cloned(),
            _ => None,
        }
    }

    /// The signature of a non-generic function (generic parameters stay
    /// unbound and are reported).
    pub(crate) fn fn_sig(&mut self, item: DefId, instance: Option<&Ty>) -> FnSig {
        self.fn_sig_with(item, instance, &[])
    }

    fn fn_sig_inner(&mut self, item: DefId, instance: Option<&Ty>) -> FnSig {
        let def = self.krate.def(item);
        let ItemNode::Fn { sig, .. } = &def.node else {
            return FnSig {
                receiver: None,
                params: Vec::new(),
                ret: Ty::Error,
            };
        };
        let self_ty = self.self_ty_of(item, instance);
        if def.attrs.view {
            let paint = self
                .catalog
                .find_type("mirui", "PaintCtx")
                .map_or(Ty::Error, |d| {
                    Ty::Ref(true, Box::new(self.extern_ty("mirui", d)))
                });
            let entity = self
                .catalog
                .find_type("mirui", "Entity")
                .map_or(Ty::Error, |d| self.extern_ty("mirui", d));
            return FnSig {
                receiver: None,
                params: vec![paint, entity],
                ret: Ty::Unit,
            };
        }
        let mut receiver = None;
        let mut params = Vec::new();
        for input in &sig.inputs {
            match input {
                syn::FnArg::Receiver(r) => {
                    let Some(st) = self_ty.clone() else {
                        // In an impl whose trait or type failed, the
                        // error was reported on the impl.
                        let in_impl = def
                            .parent
                            .is_some_and(|p| self.krate.def(p).kind == DefKind::Impl);
                        if !in_impl {
                            self.error(
                                codes::UNRESOLVED_NAME,
                                Span::of_node(def.file, r),
                                "`self` parameter outside an impl",
                            );
                        }
                        params.push(Ty::Error);
                        continue;
                    };
                    let (kind, ty) = if r.colon_token.is_some() {
                        let t = self.lower_ty(def.module, Some(&st), &r.ty, def.file, None);
                        let kind = match &t {
                            Ty::Ref(true, _) => RecvKind::RefMut,
                            Ty::Ref(false, _) => RecvKind::Ref,
                            _ => RecvKind::Value,
                        };
                        (kind, t)
                    } else if r.reference.is_some() {
                        if r.mutability.is_some() {
                            (RecvKind::RefMut, Ty::Ref(true, Box::new(st)))
                        } else {
                            (RecvKind::Ref, Ty::Ref(false, Box::new(st)))
                        }
                    } else {
                        (RecvKind::Value, st)
                    };
                    receiver = Some(kind);
                    params.push(ty);
                }
                // A `#[system]` takes its queries, resources and commands
                // from the scheduler, and a model as the handle the
                // scheduler installs.
                syn::FnArg::Typed(pt) if def.attrs.system || def.attrs.compose => {
                    use crate::compose::{ComposeParamKind, parse_role_type};
                    match parse_role_type(&pt.ty) {
                        Ok(
                            ComposeParamKind::Query(_)
                            | ComposeParamKind::ResourceRead(_)
                            | ComposeParamKind::ResourceOptional(_)
                            | ComposeParamKind::ResourceMut(_)
                            | ComposeParamKind::Commands
                            | ComposeParamKind::Event(_),
                        ) => {
                            if def.attrs.compose {
                                let at = Span::of_node(def.file, &pt.ty);
                                self.error(
                                    codes::UNSUPPORTED_ITEM,
                                    at,
                                    "`#[compose]` accepts only `model!`, `prop!`, or plain value parameters",
                                );
                            }
                        }
                        Ok(ComposeParamKind::Entity) => {
                            if def.attrs.compose {
                                let at = Span::of_node(def.file, &pt.ty);
                                self.error(
                                    codes::UNSUPPORTED_ITEM,
                                    at,
                                    "`#[compose]` accepts only `model!`, `prop!`, or plain value parameters",
                                );
                            }
                            let entity = self.catalog.find_type("mirui", "Entity");
                            params.push(entity.map_or(Ty::Error, |d| self.extern_ty("mirui", d)));
                        }
                        // A compose takes the handle, a system a
                        // reference to the handle it captured.
                        Ok(ComposeParamKind::ModelRead(ty)) => {
                            let t = self.lower_ty(def.module, None, &ty, def.file, None);
                            if let Ty::Adt(adt_id) = t
                                && !self.def(adt_id).attrs.model
                            {
                                let at = Span::of_node(def.file, &ty);
                                let name = &self.def(adt_id).name;
                                self.error(
                                    codes::TYPE_MISMATCH,
                                    at,
                                    format!("`{name}` is not a `#[model]`"),
                                );
                            }
                            let handle = match t {
                                Ty::Model(m) => Ty::Model(ModelTy {
                                    prepared: false,
                                    ..m
                                }),
                                other => Ty::Ref(false, Box::new(other)),
                            };
                            params.push(if def.attrs.system {
                                Ty::Ref(false, Box::new(handle))
                            } else {
                                handle
                            });
                        }
                        Ok(ComposeParamKind::ModelOptional(_)) => {
                            let at = Span::of_node(def.file, &pt.ty);
                            self.error(
                                codes::UNSUPPORTED_ITEM,
                                at,
                                "`model!(optional ..)` is not supported in dynamic modules",
                            );
                            params.push(Ty::Error);
                        }
                        // A `prop!` value typed code holds as given.
                        Ok(ComposeParamKind::Prop(ty)) => {
                            let t = self.lower_ty(def.module, None, &ty, def.file, None);
                            params.push(t);
                        }
                        _ => {
                            let t = self.lower_ty(def.module, None, &pt.ty, def.file, None);
                            params.push(t);
                        }
                    }
                }
                syn::FnArg::Typed(pt) => {
                    let t = self.lower_ty(def.module, self_ty.as_ref(), &pt.ty, def.file, None);
                    params.push(t);
                }
            }
        }
        let ret = match &sig.output {
            syn::ReturnType::Default => Ty::Unit,
            // The entity a `#[compose]` builds.
            syn::ReturnType::Type(..) if def.attrs.compose => {
                let entity = self.catalog.find_type("mirui", "Entity");
                entity.map_or(Ty::Error, |d| self.extern_ty("mirui", d))
            }
            syn::ReturnType::Type(_, t) if opaque::return_impl_trait(t).is_some() => {
                let it = opaque::return_impl_trait(t).expect("checked");
                self.opaque_return(item, instance, receiver, &params, it)
            }
            syn::ReturnType::Type(_, t) => {
                let r = self.lower_ty(def.module, self_ty.as_ref(), t, def.file, None);
                // Only a written reference: a generic `T` may stand for
                // one borrowed from an argument.
                if let Ty::Ref(_, inner) = &r
                    && matches!(t.as_ref(), syn::Type::Reference(_))
                    && !sig.inputs.iter().any(|i| match i {
                        syn::FnArg::Receiver(r) => r.reference.is_some(),
                        syn::FnArg::Typed(p) => matches!(*p.ty, syn::Type::Reference(_)),
                    })
                    && !matches!(t.as_ref(), syn::Type::Reference(r) if r.lifetime.as_ref().is_some_and(|l| l.ident == "static"))
                {
                    let _ = inner;
                    self.error(
                        codes::RETURN_LOCAL_REF,
                        Span::of_node(def.file, t),
                        "a function without reference parameters cannot return a reference",
                    );
                }
                r
            }
        };
        FnSig {
            receiver,
            params,
            ret,
        }
    }

    /// Function instance id, queued for lowering on first request.
    pub(crate) fn instance(&mut self, item: DefId, self_ty: Option<Ty>) -> FnId {
        self.instance_with_rows(item, self_ty, Vec::new(), Vec::new())
    }

    /// [`Self::instance`] of a generic or component-row-specialized function:
    /// each `Some(RowParam)` position receives the row's `Entity` and binds the
    /// parameter name as a [`system::RowAlias`].
    pub(crate) fn instance_with_rows(
        &mut self,
        item: DefId,
        self_ty: Option<Ty>,
        args: Vec<Ty>,
        mut row_params: Vec<Option<RowParam>>,
    ) -> FnId {
        if !row_params.iter().any(Option::is_some) {
            row_params.clear();
        }
        // Only trait default methods are instantiated per `Self`.
        let parent_is_trait = self
            .krate
            .def(item)
            .parent
            .is_some_and(|p| self.krate.def(p).kind == DefKind::Trait);
        let key_ty = if parent_is_trait { self_ty } else { None };
        let key = (item, key_ty, args, row_params);
        if let Some(&id) = self.instances.get(&key) {
            return id;
        }
        let id = FnId(self.fns.len() as u32);
        self.fns.push(None);
        self.instance_keys.push(key.clone());
        self.instances.insert(key, id);
        self.queue.push_back(id);
        id
    }

    /// Names of the type parameters of a function.
    pub(crate) fn generic_params(&self, item: DefId) -> Vec<String> {
        self.params_of(item).into_iter().map(|p| p.name).collect()
    }

    /// The type bound to a generic parameter name in the innermost scope.
    pub(crate) fn generic_param(&self, name: &str) -> Option<Ty> {
        self.generic_scopes.last()?.get(name).cloned()
    }

    /// Run `f` with the generic parameters of `item` bound to `args`.
    pub(crate) fn with_generics<R>(
        &mut self,
        item: DefId,
        args: &[Ty],
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.push_generic_scope(item, args);
        let r = f(self);
        self.pop_generic_scope();
        r
    }

    /// The signature of `item` with its generic parameters bound to `args`.
    pub(crate) fn fn_sig_with(&mut self, item: DefId, instance: Option<&Ty>, args: &[Ty]) -> FnSig {
        self.with_generics(item, args, |cx| cx.fn_sig_inner(item, instance))
    }

    fn lower_fn_instance(&mut self, id: FnId) {
        let (item, self_ty, args, row_params) = self.instance_keys[id.0 as usize].clone();
        self.quietly_if_failed(item, |cx| {
            cx.with_generics(item, &args.clone(), |cx| {
                cx.lower_fn_instance_inner(id, item, self_ty, &args, &row_params)
            })
        });
    }

    fn lower_fn_instance_inner(
        &mut self,
        id: FnId,
        item: DefId,
        self_ty: Option<Ty>,
        args: &[Ty],
        row_params: &[Option<RowParam>],
    ) {
        let mut sig = self.fn_sig_inner(item, self_ty.as_ref());
        let has_rows = row_params.iter().any(Option::is_some);
        if has_rows && let Some(entity_desc) = self.catalog.find_type("mirui", "Entity") {
            let entity_ty = self.extern_ty("mirui", entity_desc);
            for (slot, rp) in sig.params.iter_mut().zip(row_params.iter()) {
                if rp.is_some() {
                    *slot = entity_ty.clone();
                }
            }
        }
        let def = self.krate.def(item);
        let resolved_self = self.self_ty_of(item, self_ty.as_ref());
        let (body, view_meta) = match self.take_opaque_body(item, self_ty.as_ref()) {
            Some(b) => (b, None),
            None => expr::lower_fn_body(self, item, resolved_self.clone(), &sig, row_params),
        };
        if let Some(meta) = view_meta {
            if self.views.iter().any(|v| v.name == meta.name) {
                self.diags.push(
                    Diagnostic::error(
                        codes::UNSUPPORTED_ITEM,
                        def.span,
                        format!("duplicate `#[view]` name `{}`", meta.name),
                    )
                    .help("give each `#[view]` in a module a distinct `name = \"...\"`"),
                );
            } else {
                self.views.push(ViewDef {
                    def: item,
                    func: id,
                    name: meta.name,
                    component: meta.component,
                    priority: meta.priority,
                    layout_invalidation: meta.layout_invalidation,
                    query_deps: meta.query_deps,
                    watches: meta.watches,
                });
            }
        }
        let model = resolved_self.as_ref().and_then(|t| match t {
            Ty::Adt(a) if self.krate.def(*a).attrs.model => Some(*a),
            _ => None,
        });
        let mut name = match &resolved_self {
            Some(t) => format!("{}::{}", self.ty_name(t), def.name),
            None => self.krate.path_of(item),
        };
        if !args.is_empty() {
            let shown: Vec<String> = args.iter().map(|t| self.ty_name(t)).collect();
            name = format!("{name}::<{}>", shown.join(", "));
        }
        if has_rows {
            let tags: Vec<String> = row_params
                .iter()
                .enumerate()
                .filter_map(|(i, rp)| {
                    rp.map(|r| format!("{}{i}", if r.mutable { "m" } else { "r" }))
                })
                .collect();
            name = format!("{name}::__row_{}", tags.join("_"));
        }
        self.fns[id.0 as usize] = Some(FnDef {
            def: item,
            self_ty: resolved_self,
            prelude: self.is_prelude(item),
            name,
            params: sig.params,
            ret: sig.ret,
            body,
            is_const: def.attrs.is_const_fn,
            model,
            public: def.public && !has_rows,
            system: def.attrs.system,
            compose: def.attrs.compose,
        });
    }

    /// Whether `item` is a non-role helper function taking at least one `&C`
    /// or `&mut C` parameter for a local or described component `C`.
    fn has_component_ref_param(&mut self, item: DefId) -> bool {
        let def = self.krate.def(item);
        if def.attrs.system
            || def.attrs.compose
            || def.attrs.view
            || def.attrs.model
            || def.attrs.intrinsic
            || def.parent.is_some_and(|p| self.krate.def(p).attrs.model)
        {
            return false;
        }
        let sig = self.fn_sig_inner(item, None);
        sig.params.iter().any(|p| match p {
            Ty::Ref(_, inner) => match inner.as_ref() {
                Ty::Adt(c) => self.krate.def(*c).attrs.component,
                Ty::Extern(x) => self
                    .catalog
                    .find_component(x.namespace, x.desc.name)
                    .is_some(),
                _ => false,
            },
            _ => false,
        })
    }

    /// Any deferred component-ref helper that was never specialized as a Row
    /// or Value by a caller still gets its Value instance lowered so uncalled
    /// helper bodies are type-checked.
    fn check_uninstantiated_row_helpers(&mut self) {
        let deferred = std::mem::take(&mut self.deferred_row_fns);
        for item in deferred {
            let instantiated = self.instances.keys().any(|k| k.0 == item);
            if !instantiated {
                self.instance(item, None);
            }
        }
    }

    /// The lowered function (only during const evaluation of already-lowered bodies).
    pub(crate) fn lowered_fn(&mut self, id: FnId) -> Option<&FnDef> {
        if self.fns[id.0 as usize].is_none() {
            self.queue.retain(|q| *q != id);
            self.lower_fn_instance(id);
        }
        self.fns[id.0 as usize].as_ref()
    }

    // ---------------------------------------------------------------- items

    fn check_items(&mut self) {
        for id in self.krate.ids() {
            if self.is_prelude(id) {
                continue;
            }
            let def = self.krate.def(id);
            match def.kind {
                DefKind::Struct | DefKind::Enum => {
                    self.adt(id);
                }
                DefKind::Fn => {
                    self.check_definition(id);
                    let parent_kind = def.parent.map(|p| self.krate.def(p).kind);
                    if parent_kind == Some(DefKind::Trait) {
                        continue;
                    }
                    if def.attrs.intrinsic {
                        self.error(
                            codes::UNSUPPORTED_ITEM,
                            def.span,
                            "`#[intrinsic]` is reserved for the language prelude",
                        );
                        continue;
                    }
                    // Generic functions are instantiated where they are used.
                    if self.generic_params(id).is_empty() {
                        if self.has_component_ref_param(id) {
                            self.deferred_row_fns.push(id);
                        } else {
                            self.instance(id, None);
                        }
                    }
                }
                DefKind::Const | DefKind::Static => {
                    let parent_kind = def.parent.map(|p| self.krate.def(p).kind);
                    if parent_kind == Some(DefKind::Trait) {
                        continue;
                    }
                    self.const_value(id);
                }
                DefKind::Impl => self.check_trait_impl(id),
                _ => {}
            }
        }
    }

    fn check_trait_impl(&mut self, impl_def: DefId) {
        let Some(info) = self.impls.iter().find(|i| i.def == impl_def).cloned() else {
            return;
        };
        let Some(tr) = info.trait_def else { return };
        let items = self.impl_items(impl_def);
        for &ti in self.impl_items(tr) {
            let tdef = self.krate.def(ti);
            let has_default = match &tdef.node {
                ItemNode::Fn { body, .. } => body.is_some(),
                ItemNode::Const { expr, .. } => expr.is_some(),
                ItemNode::AssocTy { ty, .. } => ty.is_some(),
                _ => true,
            };
            let provided = items.iter().any(|&i| self.krate.def(i).name == tdef.name);
            if !provided && !has_default {
                self.error(
                    codes::TRAIT_ITEM_MISSING,
                    self.krate.def(impl_def).span,
                    format!(
                        "missing `{}` in implementation of `{}`",
                        tdef.name,
                        self.krate.def(tr).name
                    ),
                );
            }
            if !provided
                && has_default
                && tdef.kind == DefKind::Fn
                && self.generic_params(ti).is_empty()
                && self.params_of_impl(impl_def).is_empty()
            {
                // Instantiate default methods so their bodies are checked.
                self.instance(ti, Some(info.self_ty.clone()));
            }
        }
        for &item in items {
            let name = &self.krate.def(item).name;
            if !self
                .impl_items(tr)
                .iter()
                .any(|&t| &self.krate.def(t).name == name)
            {
                self.error(
                    codes::TRAIT_ITEM_MISSING,
                    self.krate.def(item).span,
                    format!(
                        "`{name}` is not a member of trait `{}`",
                        self.krate.def(tr).name
                    ),
                );
            }
        }
        self.check_impl_against_trait(impl_def);
    }

    // ---------------------------------------------------------------- consts

    /// Evaluated value of a `const` / `static` item.
    pub(crate) fn const_value(&mut self, id: DefId) -> Option<(Ty, ConstValue)> {
        match self.consts.get(&id) {
            Some(ConstState::Done(v)) => return v.clone(),
            Some(ConstState::Inline(..)) => return None,
            Some(ConstState::InProgress) => {
                self.error(
                    codes::CONST_EVAL,
                    self.krate.def(id).span,
                    "cycle while evaluating constant",
                );
                return None;
            }
            None => {}
        }
        self.consts.insert(id, ConstState::InProgress);
        let def = self.krate.def(id);
        let self_ty = self.self_ty_of(id, None);
        let (ty_syn, expr) = match &def.node {
            ItemNode::Const { ty, expr } => (ty.as_ref(), expr.as_deref()),
            ItemNode::Static { ty, expr } => (ty.as_ref(), Some(expr.as_ref())),
            _ => return None,
        };
        let ty = self.lower_ty(def.module, self_ty.as_ref(), ty_syn, def.file, None);
        let is_static = def.kind == DefKind::Static;
        if let Some(e) = expr
            && let Some(inline) =
                self.inline_const(def.module, self_ty.as_ref(), e, def.file, &ty, is_static)
        {
            self.consts.insert(id, ConstState::Inline(inline));
            return None;
        }
        let def = self.krate.def(id);
        let result = match expr {
            Some(e) => self
                .eval_const_expr_in(
                    def.module,
                    self_ty.as_ref(),
                    e,
                    def.file,
                    Some(ty.clone()),
                    is_static,
                )
                .map(|v| (ty.clone(), v)),
            None => None,
        };
        if let Some((ty, value)) = &result {
            self.const_defs.push(ConstDef {
                def: id,
                name: self.krate.path_of(id),
                ty: ty.clone(),
                value: value.clone(),
                is_static: def.kind == DefKind::Static,
            });
        }
        self.consts.insert(id, ConstState::Done(result.clone()));
        result
    }

    /// The initializer of a `const` substituted at its uses, when it calls
    /// framework functions.
    pub(crate) fn const_inline(&mut self, id: DefId) -> Option<crate::thir::Body> {
        if !self.consts.contains_key(&id) {
            self.const_value(id);
        }
        match self.consts.get(&id) {
            Some(ConstState::Inline(body)) => Some(body.clone()),
            _ => None,
        }
    }

    fn inline_const(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        expr: &syn::Expr,
        file: FileId,
        ty: &Ty,
        allow_statics: bool,
    ) -> Option<crate::thir::Body> {
        let mut probe = Diagnostics::default();
        std::mem::swap(&mut probe, &mut self.diags);
        let body =
            expr::lower_const_body(self, module, self_ty.cloned(), file, expr, Some(ty.clone()));
        std::mem::swap(&mut probe, &mut self.diags);
        let body = body?;
        match consteval::eval_body_with_statics(self, &body, Vec::new(), allow_statics) {
            Err(err) if err.message == consteval::NATIVE_CALL => {
                // Re-lower with `in_const = false` so `&[..]` arguments inside
                // inlined runtime framework calls (e.g. `Path::from_static(&[..])`
                // from `path!`) promote to `'static` constant data (`ConstRef`).
                let mut probe2 = Diagnostics::default();
                std::mem::swap(&mut probe2, &mut self.diags);
                let promoted = expr::lower_const_body_with(
                    self,
                    module,
                    self_ty.cloned(),
                    file,
                    expr,
                    Some(ty.clone()),
                    false,
                );
                std::mem::swap(&mut probe2, &mut self.diags);
                promoted.or(Some(body))
            }
            _ => None,
        }
    }

    /// `&expr` of a function body as a constant of its own, as Rust
    /// promotes a borrow of a constant expression to `'static` data: when
    /// `expr`, lowered on its own as a constant of type `ty`, evaluates,
    /// the borrow names that value in the module's constant data instead
    /// of a temporary. `None` when it does not evaluate (it reads a local,
    /// or calls something that cannot run at compile time).
    pub(crate) fn promote_borrow(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        expr: &syn::Expr,
        file: FileId,
        ty: &Ty,
    ) -> Option<(DefId, Ty)> {
        let mut probe = Diagnostics::default();
        std::mem::swap(&mut probe, &mut self.diags);
        let body =
            expr::lower_const_body(self, module, self_ty.cloned(), file, expr, Some(ty.clone()));
        let value = body.and_then(|body| consteval::eval_body(self, &body, Vec::new()).ok());
        std::mem::swap(&mut probe, &mut self.diags);
        let value = ConstValue::Ref(Box::new(value?));
        let id = DefId(self.next_promoted);
        self.next_promoted += 1;
        let ty = Ty::Ref(false, Box::new(ty.clone()));
        self.const_defs.push(ConstDef {
            def: id,
            name: format!("{}::<promoted {}>", self.krate.path_of(module), id.0),
            ty: ty.clone(),
            value: value.clone(),
            is_static: false,
        });
        self.consts
            .insert(id, ConstState::Done(Some((ty.clone(), value))));
        Some((id, ty))
    }

    /// Lower and evaluate a constant expression.
    pub(crate) fn eval_const_expr(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        expr: &syn::Expr,
        file: FileId,
        expected: Option<Ty>,
    ) -> Option<ConstValue> {
        self.eval_const_expr_in(module, self_ty, expr, file, expected, false)
    }

    fn eval_const_expr_in(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        expr: &syn::Expr,
        file: FileId,
        expected: Option<Ty>,
        allow_statics: bool,
    ) -> Option<ConstValue> {
        let body = expr::lower_const_body(self, module, self_ty.cloned(), file, expr, expected)?;
        match consteval::eval_body_with_statics(self, &body, Vec::new(), allow_statics) {
            Ok(v) => Some(v),
            Err(err) if err.message.is_empty() => None,
            Err(err) => {
                let span = err.span.unwrap_or_else(|| Span::of_node(file, expr));
                let help = if err.message.contains("statics cannot be read in constants") {
                    "declare the item as `const` instead of `static`, or read the `static` at run time"
                } else {
                    codes::NOT_CONST.default_help().unwrap_or_default()
                };
                self.diags.push(
                    crate::diag::Diagnostic::error(codes::CONST_EVAL, span, err.message.clone())
                        .help(help),
                );
                None
            }
        }
    }

    fn eval_usize(
        &mut self,
        module: DefId,
        self_ty: Option<&Ty>,
        expr: &syn::Expr,
        file: FileId,
    ) -> Option<u32> {
        match self.eval_const_expr(module, self_ty, expr, file, Some(Ty::usize()))? {
            ConstValue::Int(n) if (0..=u32::MAX as i128).contains(&n) => Some(n as u32),
            _ => None,
        }
    }
}

impl Ty {
    /// `()` written as an empty tuple is the unit type.
    fn normalize_unit(self) -> Ty {
        match self {
            Ty::Tuple(ts) if ts.is_empty() => Ty::Unit,
            other => other,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/infer/tests.rs"]
mod tests;

/// `Box`, `Rc`, `Arc`, `RefCell` or `Cell`, and what dynamic modules use
/// instead.
pub(crate) fn indirection_error(name: &str, span: Span) -> Diagnostic {
    let help = match name {
        "Box" => {
            "store the value directly; a recursive structure keeps its nodes in a `Vec` and links them by index"
        }
        "Rc" | "Arc" => {
            "share state through a `#[model]` (a `model!(Name)` parameter) or a resource (`res!(Name)`); plain values are copied"
        }
        _ => {
            "keep state that changes behind shared access in a `#[model]` field (`model!(Name)`) or a resource (`res!(mut Name)`); a local value changes through `let mut`"
        }
    };
    Diagnostic::error(
        codes::BOX_RC_CELL,
        span,
        format!("`{name}` is not supported in dynamic modules"),
    )
    .help(help)
}
