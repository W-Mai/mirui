//! Name resolution over the module graph.
//!
//! Every module gets a scope with a type namespace and a value namespace.
//! `use` declarations (single, renamed, grouped and glob, including
//! `use Enum::*`) are resolved to [`Res`] values; paths in bodies are resolved
//! through [`Resolver::resolve_segments`], which stops at the first segment that
//! names an associated item so the type checker can finish it.
//!
//! Framework and extension paths (`mirui::..`, `sprite_stack::..`) resolve
//! against the [`ApiCatalog`]; `std` / `core` / `alloc` resolve into the
//! language prelude.

mod std_imports;

use std::collections::{BTreeMap, BTreeSet};
use syn::ext::IdentExt;

use mirui_schema::api::{ApiCatalog, ModelDesc, TypeDesc};

use crate::diag::{Diagnostic, Diagnostics, Span, codes};
use crate::hir::{Crate, DefId, DefKind, ItemNode, UseDecl};

/// Language items the type checker knows by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Option,
    Some,
    None,
    Result,
    Ok,
    Err,
    Vec,
    Cow,
    CowBorrowed,
    CowOwned,
    String,
    Str,
    Bool,
    Char,
    Int(IntTy),
    Float(FloatTy),
    /// `Box`, `Rc`, `Arc`, `RefCell`, `Cell`: rejected with an alternative.
    Indirection(&'static str),
    /// `HashMap`, `BTreeMap`, ...: rejected.
    Collection(&'static str),
    /// `core::ops::Range` (`false`) and `RangeInclusive` (`true`).
    Range(bool),
    /// `mirui::core::model::ModelList<M>`.
    ModelList,
    /// `mirui::core::model::ModelListHandle<M>`.
    ModelListHandle,
    /// `mirui::core::model::ModelMap<K, M>`.
    ModelMap,
    /// `mirui::core::model::ModelMapHandle<K, M>`.
    ModelMapHandle,
    /// `mirui::core::model::ModelSet<K>`.
    ModelSet,
    /// `mirui::core::model::ModelSetHandle<K>`.
    ModelSetHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IntTy {
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
    /// `i128` / `u128`: recognised only to reject them.
    I128,
    U128,
}

impl IntTy {
    pub fn name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::Isize => "isize",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::Usize => "usize",
            Self::I128 => "i128",
            Self::U128 => "u128",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "i8" => Self::I8,
            "i16" => Self::I16,
            "i32" => Self::I32,
            "i64" => Self::I64,
            "isize" => Self::Isize,
            "u8" => Self::U8,
            "u16" => Self::U16,
            "u32" => Self::U32,
            "u64" => Self::U64,
            "usize" => Self::Usize,
            "i128" => Self::I128,
            "u128" => Self::U128,
            _ => return None,
        })
    }

    pub fn signed(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::Isize | Self::I128
        )
    }

    /// Width in bits (`usize` / `isize` are 32 bits in dynamic modules).
    pub fn bits(self) -> u32 {
        match self {
            Self::I8 | Self::U8 => 8,
            Self::I16 | Self::U16 => 16,
            Self::I32 | Self::U32 | Self::Isize | Self::Usize => 32,
            Self::I64 | Self::U64 => 64,
            Self::I128 | Self::U128 => 128,
        }
    }

    /// Inclusive value range.
    pub fn range(self) -> (i128, i128) {
        let bits = self.bits();
        if bits == 128 {
            return (i128::MIN, i128::MAX);
        }
        if self.signed() {
            (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
        } else {
            (0, (1i128 << bits) - 1)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FloatTy {
    F32,
    F64,
}

impl FloatTy {
    pub fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
}

/// The framework namespace whose names every dynamic module sees.
const FRAMEWORK_NAMESPACE: &str = "mirui";

/// An item of an extension description (or `mirui` itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternRes {
    /// A module inside a namespace (`mirui`, `mirui::anim::ease`); the path
    /// below the namespace is [`Resolver::module_path`] of the index.
    Module(&'static str, u32),
    Type(&'static str, &'static TypeDesc),
    /// A framework model (`TextDocument`).
    Model(&'static str, &'static ModelDesc),
    /// A variant of a described native enum (`use TextAlign::Start`).
    Variant(&'static str, &'static TypeDesc, usize),
    /// Module-level function, `const` or `static`, by catalog id.
    Callable(&'static str, u16),
}

/// What a name resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Res {
    Def(DefId),
    Lang(Lang),
    Extern(ExternRes),
    /// The name failed to resolve and was already reported.
    Err,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ns {
    Type,
    Value,
}

#[derive(Clone, Copy, Debug)]
struct Binding {
    res: Res,
    public: bool,
}

#[derive(Clone, Debug, Default)]
struct Scope {
    types: BTreeMap<String, Binding>,
    values: BTreeMap<String, Binding>,
    globs: Vec<(DefId, bool)>,
    extern_globs: Vec<(&'static str, u32)>,
    extern_enum_globs: Vec<(&'static str, &'static TypeDesc)>,
}

/// Result of resolving a path: the item and how many leading segments it used.
#[derive(Clone, Copy, Debug)]
pub struct PathRes {
    pub res: Res,
    pub consumed: usize,
}

pub struct Resolver<'a> {
    pub krate: &'a Crate,
    pub catalog: &'a dyn ApiCatalog,
    scopes: BTreeMap<DefId, Scope>,
    /// Module paths of [`ExternRes::Module`], interned.
    module_paths: std::cell::RefCell<Vec<String>>,
    /// Imports of foreign items no description provides, by bound name.
    /// They are used by role code (which this front end does not check);
    /// a use from checked code is reported where it occurs.
    foreign_imports: BTreeMap<String, String>,
}

const STD_ROOTS: &[&str] = &["std", "core", "alloc"];

fn lang_by_name(name: &str) -> Option<Lang> {
    Some(match name {
        "Option" => Lang::Option,
        "Some" => Lang::Some,
        "None" => Lang::None,
        "Result" => Lang::Result,
        "Ok" => Lang::Ok,
        "Err" => Lang::Err,
        "Vec" => Lang::Vec,
        "Cow" => Lang::Cow,
        "String" => Lang::String,
        "str" => Lang::Str,
        "bool" => Lang::Bool,
        "char" => Lang::Char,
        "f32" => Lang::Float(FloatTy::F32),
        "f64" => Lang::Float(FloatTy::F64),
        "Box" => Lang::Indirection("Box"),
        "Rc" => Lang::Indirection("Rc"),
        "Arc" => Lang::Indirection("Arc"),
        "RefCell" => Lang::Indirection("RefCell"),
        "Cell" => Lang::Indirection("Cell"),
        "HashMap" => Lang::Collection("HashMap"),
        "HashSet" => Lang::Collection("HashSet"),
        "BTreeMap" => Lang::Collection("BTreeMap"),
        "BTreeSet" => Lang::Collection("BTreeSet"),
        "VecDeque" => Lang::Collection("VecDeque"),
        "Range" => Lang::Range(false),
        "RangeInclusive" => Lang::Range(true),
        other => return IntTy::from_name(other).map(Lang::Int),
    })
}

fn lang_ns(lang: Lang) -> Ns {
    match lang {
        Lang::Some | Lang::None | Lang::Ok | Lang::Err | Lang::CowBorrowed | Lang::CowOwned => {
            Ns::Value
        }
        _ => Ns::Type,
    }
}

fn cached_prelude_scopes(krate: &Crate, catalog: &dyn ApiCatalog) -> BTreeMap<DefId, Scope> {
    static PRELUDE_SCOPES: std::sync::OnceLock<BTreeMap<DefId, Scope>> = std::sync::OnceLock::new();
    if let Some(cached) = PRELUDE_SCOPES.get() {
        return cached.clone();
    }
    let mut diags = Diagnostics::default();
    let mut resolver = Resolver {
        krate,
        catalog,
        scopes: BTreeMap::new(),
        foreign_imports: BTreeMap::new(),
        module_paths: std::cell::RefCell::new(vec![String::new()]),
    };
    let prelude_len = krate.prelude_defs.len() as u32;
    let modules = resolver.collect_items_in((0..prelude_len).map(DefId), &mut diags);
    resolver.resolve_imports_in(&modules, &mut diags);
    let _ = PRELUDE_SCOPES.set(resolver.scopes.clone());
    resolver.scopes
}

impl<'a> Resolver<'a> {
    pub fn new(krate: &'a Crate, catalog: &'a dyn ApiCatalog, diags: &mut Diagnostics) -> Self {
        let scopes = cached_prelude_scopes(krate, catalog);
        let mut resolver = Self {
            krate,
            catalog,
            scopes,
            foreign_imports: BTreeMap::new(),
            module_paths: std::cell::RefCell::new(vec![String::new()]),
        };
        let user_modules = resolver.collect_items_in(krate.user_ids(), diags);
        resolver.resolve_imports_in(&user_modules, diags);
        resolver
    }

    fn collect_items_in(
        &mut self,
        ids: impl Iterator<Item = DefId>,
        diags: &mut Diagnostics,
    ) -> Vec<DefId> {
        let mut modules = Vec::new();
        for id in ids {
            let def = self.krate.def(id);
            if def.kind != DefKind::Mod {
                continue;
            }
            let ItemNode::Mod { items, .. } = &def.node else {
                continue;
            };
            let mut scope = Scope::default();
            for &child in items {
                let cdef = self.krate.def(child);
                let ns: &[Ns] = match cdef.kind {
                    DefKind::Mod
                    | DefKind::Enum
                    | DefKind::Trait
                    | DefKind::TypeAlias
                    | DefKind::Niche => &[Ns::Type],
                    DefKind::Struct => {
                        if let ItemNode::Struct(s) = &cdef.node
                            && !matches!(s.fields, syn::Fields::Named(_))
                        {
                            &[Ns::Type, Ns::Value]
                        } else {
                            &[Ns::Type]
                        }
                    }
                    DefKind::Fn | DefKind::Const | DefKind::Static | DefKind::RoleFn => {
                        &[Ns::Value]
                    }
                    _ => &[],
                };
                for &n in ns {
                    let map = match n {
                        Ns::Type => &mut scope.types,
                        Ns::Value => &mut scope.values,
                    };
                    if map.contains_key(&cdef.name) {
                        diags.error(
                            codes::DUPLICATE_DEFINITION,
                            cdef.span,
                            format!("the name `{}` is defined multiple times", cdef.name),
                        );
                        continue;
                    }
                    map.insert(
                        cdef.name.clone(),
                        Binding {
                            res: Res::Def(child),
                            public: cdef.public,
                        },
                    );
                }
            }
            self.scopes.insert(id, scope);
            modules.push(id);
        }
        modules
    }

    fn uses_of(&self, module: DefId) -> &'a [UseDecl] {
        match &self.krate.def(module).node {
            ItemNode::Mod { uses, .. } => uses,
            _ => &[],
        }
    }

    fn resolve_imports_in(&mut self, modules: &[DefId], diags: &mut Diagnostics) {
        let mut pending: Vec<(DefId, usize)> = modules
            .iter()
            .flat_map(|&m| (0..self.uses_of(m).len()).map(move |i| (m, i)))
            .collect();
        loop {
            let before = pending.len();
            let mut next = Vec::new();
            for (module, index) in pending {
                let decl = &self.uses_of(module)[index];
                if !self.try_import(module, decl) {
                    next.push((module, index));
                }
            }
            pending = next;
            if pending.is_empty() || pending.len() == before {
                break;
            }
        }
        for (module, index) in pending {
            let decl = &self.uses_of(module)[index];
            if self.is_foreign(module, decl) {
                if let Some(name) = decl.alias.clone().or_else(|| decl.path.last().cloned()) {
                    self.foreign_imports.insert(name, decl.path.join("::"));
                }
                continue;
            }
            let path = decl.path.join("::");
            let mut d = Diagnostic::error(
                codes::UNRESOLVED_IMPORT,
                decl.span,
                format!("unresolved import `{path}`"),
            );
            if let Some(help) = host_only_help(&path) {
                d = d.help(help);
            }
            diags.push(d);
            // Bind the name to the error so uses of it do not cascade.
            if let Some(alias) = &decl.alias {
                let scope = self.scopes.get_mut(&module).expect("module scope");
                for map in [&mut scope.types, &mut scope.values] {
                    map.entry(alias.clone()).or_insert(Binding {
                        res: Res::Err,
                        public: decl.public,
                    });
                }
            }
        }
    }

    /// A path root outside this module graph: a framework or extension
    /// namespace, or a crate the module does not know.
    fn is_foreign(&self, module: DefId, decl: &UseDecl) -> bool {
        let segments: Vec<&str> = decl.path.iter().map(String::as_str).collect();
        let prefix = if decl.glob {
            &segments[..]
        } else {
            &segments[..segments.len().saturating_sub(1)]
        };
        match prefix.first() {
            None => false,
            Some(root) if STD_ROOTS.contains(root) => false,
            // The module part names no local module: the native crate
            // around the dynamic module, or a namespace without a description.
            Some(_) => !matches!(self.resolve_module_path(module, prefix), Some(Res::Def(_))),
        }
    }

    /// Returns `true` once the import is bound.
    fn try_import(&mut self, module: DefId, decl: &UseDecl) -> bool {
        let segments: Vec<&str> = decl.path.iter().map(String::as_str).collect();
        if decl.glob {
            let Some(target) = self.resolve_module_path(module, &segments) else {
                return false;
            };
            let scope = self.scopes.get_mut(&module).expect("module scope");
            match target {
                Res::Def(id) => {
                    if !scope.globs.iter().any(|(g, _)| *g == id) {
                        scope.globs.push((id, decl.public));
                    }
                }
                Res::Extern(ExternRes::Module(ns, path)) => {
                    if !scope.extern_globs.contains(&(ns, path)) {
                        scope.extern_globs.push((ns, path));
                    }
                }
                Res::Extern(ExternRes::Type(ns, td))
                    if matches!(td.kind, mirui_schema::api::TypeKind::Enum { .. }) =>
                {
                    if !scope
                        .extern_enum_globs
                        .iter()
                        .any(|&(n, t)| n == ns && std::ptr::eq(t, td))
                    {
                        scope.extern_enum_globs.push((ns, td));
                    }
                }
                _ => return false,
            }
            return true;
        }
        let Some((last, prefix)) = segments.split_last() else {
            return true;
        };
        let alias = decl.alias.clone().unwrap_or_else(|| last.to_string());
        let mut bound = false;
        for ns in [Ns::Type, Ns::Value] {
            let found = if prefix.is_empty() {
                self.lookup_root_segment(module, last, ns)
            } else {
                self.resolve_module_path(module, prefix)
                    .and_then(|parent| self.lookup_in(parent, last, ns, module))
            };
            if let Some(res) = found {
                let scope = self.scopes.get_mut(&module).expect("module scope");
                let map = match ns {
                    Ns::Type => &mut scope.types,
                    Ns::Value => &mut scope.values,
                };
                // Explicit items shadow nothing: a later explicit definition wins.
                map.entry(alias.clone()).or_insert(Binding {
                    res,
                    public: decl.public,
                });
                bound = true;
            }
        }
        bound || self.std_import(module, decl, &alias)
    }

    /// Resolve a path that must end at a module, enum or extern namespace.
    fn resolve_module_path(&self, module: DefId, segments: &[&str]) -> Option<Res> {
        let (first, rest) = segments.split_first()?;
        let mut cur = self.lookup_root_segment(module, first, Ns::Type)?;
        for seg in rest {
            cur = self.lookup_in(cur, seg, Ns::Type, module)?;
        }
        Some(cur)
    }

    fn parent_module(&self, module: DefId) -> Option<DefId> {
        let parent = self.krate.def(module).parent?;
        Some(self.krate.def(parent).module)
    }

    /// First segment of a path: `crate`, `self`, `super`, an in-scope name,
    /// an extern namespace, or a prelude name.
    fn lookup_root_segment(&self, module: DefId, name: &str, ns: Ns) -> Option<Res> {
        let named = self.krate.named_module(module);
        match name {
            "crate" => return Some(Res::Def(self.krate.root)),
            "self" => return Some(Res::Def(named)),
            "super" => return self.parent_module(named).map(Res::Def),
            _ => {}
        }
        // A block's items, then the enclosing blocks' and the module's.
        let mut scope = Some(module);
        while let Some(m) = scope {
            if let Some(res) = self.lookup_scope(m, name, ns, &mut BTreeSet::new()) {
                return Some(res);
            }
            scope = self.krate.lexical_parent(m);
        }
        if ns == Ns::Type {
            if STD_ROOTS.contains(&name) {
                return self.lookup_scope(
                    self.krate.prelude,
                    "std",
                    Ns::Type,
                    &mut BTreeSet::new(),
                );
            }
            if let Some(d) = self.catalog.description(name) {
                return Some(Res::Extern(ExternRes::Module(d.namespace, 0)));
            }
        }
        self.lookup_prelude(name, ns)
    }

    fn lookup_prelude(&self, name: &str, ns: Ns) -> Option<Res> {
        if let Some(lang) = lang_by_name(name)
            && lang_ns(lang) == ns
        {
            return Some(Res::Lang(lang));
        }
        if name == "std" {
            return None;
        }
        if let Some(res) = self.lookup_scope(self.krate.prelude, name, ns, &mut BTreeSet::new()) {
            return Some(res);
        }
        // Dynamic modules see `mirui::prelude::*` and the widget names
        // without importing them, as the native build does.
        let d = self.catalog.description(FRAMEWORK_NAMESPACE)?;
        ["prelude", "ui::widgets"].iter().find_map(|path| {
            let module = self.intern_module(path);
            self.lookup_extern(d.namespace, module, name, ns)
        })
    }

    fn intern_module(&self, path: &str) -> u32 {
        let mut paths = self.module_paths.borrow_mut();
        match paths.iter().position(|p| p == path) {
            Some(i) => i as u32,
            None => {
                paths.push(path.to_string());
                (paths.len() - 1) as u32
            }
        }
    }

    /// Path below the namespace of an interned extern module (`""` for the root).
    pub fn module_path(&self, module: u32) -> String {
        self.module_paths
            .borrow()
            .get(module as usize)
            .cloned()
            .unwrap_or_default()
    }

    /// Lookup inside one module scope: explicit items and imports, then globs.
    fn lookup_scope(
        &self,
        module: DefId,
        name: &str,
        ns: Ns,
        seen: &mut BTreeSet<DefId>,
    ) -> Option<Res> {
        if !seen.insert(module) {
            return None;
        }
        let scope = self.scopes.get(&module)?;
        let map = match ns {
            Ns::Type => &scope.types,
            Ns::Value => &scope.values,
        };
        if let Some(b) = map.get(name) {
            return Some(b.res);
        }
        for &(glob, _) in &scope.globs {
            if let Some(res) = self.lookup_glob(glob, name, ns, seen) {
                return Some(res);
            }
        }
        for &(ext, path) in &scope.extern_globs {
            if let Some(res) = self.lookup_extern(ext, path, name, ns) {
                return Some(res);
            }
        }
        if ns == Ns::Value {
            for &(ext, td) in &scope.extern_enum_globs {
                if let mirui_schema::api::TypeKind::Enum { variants } = td.kind
                    && let Some(idx) = variants.iter().position(|v| v.name == name)
                {
                    return Some(Res::Extern(ExternRes::Variant(ext, td, idx)));
                }
            }
        }
        None
    }

    fn lookup_glob(
        &self,
        target: DefId,
        name: &str,
        ns: Ns,
        seen: &mut BTreeSet<DefId>,
    ) -> Option<Res> {
        let def = self.krate.def(target);
        match def.kind {
            DefKind::Mod => {
                let scope = self.scopes.get(&target)?;
                let map = match ns {
                    Ns::Type => &scope.types,
                    Ns::Value => &scope.values,
                };
                if let Some(b) = map.get(name) {
                    return (b.public || self.is_ancestor_visible(target)).then_some(b.res);
                }
                if !seen.insert(target) {
                    return None;
                }
                for &(glob, public) in &scope.globs {
                    if public && let Some(res) = self.lookup_glob(glob, name, ns, seen) {
                        return Some(res);
                    }
                }
                if let Some(res) = scope
                    .extern_globs
                    .iter()
                    .find_map(|&(ext, path)| self.lookup_extern(ext, path, name, ns))
                {
                    return Some(res);
                }
                if ns == Ns::Value {
                    for &(ext, td) in &scope.extern_enum_globs {
                        if let mirui_schema::api::TypeKind::Enum { variants } = td.kind
                            && let Some(idx) = variants.iter().position(|v| v.name == name)
                        {
                            return Some(Res::Extern(ExternRes::Variant(ext, td, idx)));
                        }
                    }
                }
                None
            }
            DefKind::Enum => (ns == Ns::Value)
                .then(|| self.enum_variant(target, name))
                .flatten()
                .map(Res::Def),
            _ => None,
        }
    }

    /// Items of a module are visible to its own descendants regardless of `pub`.
    fn is_ancestor_visible(&self, _module: DefId) -> bool {
        true
    }

    /// `name` inside the extern module `module` of `ns_name`. Types are
    /// flat (any module path names them); functions and module constants
    /// are looked up at their path.
    fn lookup_extern(&self, ns_name: &'static str, module: u32, name: &str, ns: Ns) -> Option<Res> {
        if let Some(res) = self.lookup_reexport(ns_name, module, name, ns) {
            return Some(res);
        }
        match ns {
            Ns::Type => {
                if ns_name == FRAMEWORK_NAMESPACE && name == "ModelList" {
                    return Some(Res::Lang(Lang::ModelList));
                }
                if ns_name == FRAMEWORK_NAMESPACE && name == "ModelListHandle" {
                    return Some(Res::Lang(Lang::ModelListHandle));
                }
                if ns_name == FRAMEWORK_NAMESPACE && name == "ModelMap" {
                    return Some(Res::Lang(Lang::ModelMap));
                }
                if ns_name == FRAMEWORK_NAMESPACE && name == "ModelMapHandle" {
                    return Some(Res::Lang(Lang::ModelMapHandle));
                }
                if ns_name == FRAMEWORK_NAMESPACE && name == "ModelSet" {
                    return Some(Res::Lang(Lang::ModelSet));
                }
                if ns_name == FRAMEWORK_NAMESPACE && name == "ModelSetHandle" {
                    return Some(Res::Lang(Lang::ModelSetHandle));
                }
                if ns_name == FRAMEWORK_NAMESPACE && name == "__Cow" {
                    return Some(Res::Lang(Lang::Cow));
                }
                self.catalog
                    .find_type(ns_name, name)
                    .map(|t| Res::Extern(ExternRes::Type(ns_name, t)))
                    .or_else(|| {
                        self.catalog
                            .find_model(ns_name, name)
                            .map(|m| Res::Extern(ExternRes::Model(ns_name, m)))
                    })
                    .or_else(|| {
                        self.krate
                            .extern_traits
                            .get(&(ns_name, name))
                            .copied()
                            .map(Res::Def)
                    })
                    .or_else(|| self.widget_event_type(ns_name, module, name))
            }
            Ns::Value => {
                let base = self.module_path(module);
                let full = if base.is_empty() {
                    name.to_string()
                } else {
                    format!("{base}::{name}")
                };
                self.catalog
                    .find_fn(ns_name, &full)
                    .or_else(|| self.catalog.find_module_const(ns_name, &full))
                    .or_else(|| {
                        // The native prelude re-exports the vector icon module.
                        if ns_name == FRAMEWORK_NAMESPACE && base == "prelude" {
                            self.catalog
                                .find_module_const(ns_name, &format!("ui::icons::{name}"))
                        } else {
                            None
                        }
                    })
                    .and_then(|e| Some(Res::Extern(ExternRes::Callable(e.namespace, e.id?))))
                    .or_else(|| {
                        self.catalog.find_compose(ns_name, name).and_then(|e| {
                            Some(Res::Extern(ExternRes::Callable(e.namespace, e.id?)))
                        })
                    })
                    .or_else(|| {
                        let t = self.catalog.find_type(ns_name, name)?;
                        matches!(
                            t.kind,
                            mirui_schema::api::TypeKind::Struct {
                                shape: mirui_schema::api::Shape::Unit
                                    | mirui_schema::api::Shape::Tuple,
                                ..
                            }
                        )
                        .then_some(Res::Extern(ExternRes::Type(ns_name, t)))
                    })
            }
        }
    }

    /// The payload type `name` of a widget's or component's event inside
    /// its module (`progress_bar::ValueChanged`): `widget_events!`
    /// describes it under the owner's name followed by the event's
    /// (`ProgressBarValueChanged`), since two owners may each declare an
    /// event of one name.
    fn widget_event_type(&self, ns_name: &'static str, module: u32, name: &str) -> Option<Res> {
        let base = self.module_path(module);
        let owner = base.rsplit("::").next().filter(|m| !m.is_empty())?;
        let mut owner_pascal = String::new();
        for part in owner.split('_').filter(|p| !p.is_empty()) {
            let mut chars = part.chars();
            owner_pascal.extend(chars.next().map(|c| c.to_ascii_uppercase()));
            owner_pascal.push_str(chars.as_str());
        }
        self.catalog.descriptions().iter().find_map(|d| {
            if d.namespace != ns_name {
                return None;
            }
            let event = d.events.iter().find(|e| {
                e.name
                    .strip_suffix(name)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&owner_pascal))
            })?;
            let mirui_schema::api::TyRef::Named(p) = event.payload else {
                return None;
            };
            self.catalog
                .find_type(p.namespace, p.name)
                .map(|t| Res::Extern(ExternRes::Type(p.namespace, t)))
        })
    }

    /// `name` inside the extern module `module` of `ns_name` when the
    /// description re-exports an item of another namespace there
    /// (`render::scene::MirxColor` is `mirx::types::Color`): the item at
    /// the target path in that namespace, under its own name.
    fn lookup_reexport(
        &self,
        ns_name: &'static str,
        module: u32,
        name: &str,
        ns: Ns,
    ) -> Option<Res> {
        let d = self.catalog.description(ns_name)?;
        let base = self.module_path(module);
        let full = if base.is_empty() {
            name.to_string()
        } else {
            format!("{base}::{name}")
        };
        let alias = d
            .aliases
            .iter()
            .find(|a| a.namespace.is_some() && a.path == full)?;
        let target_ns = alias.namespace?;
        let (target_module, leaf) = match alias.target.rsplit_once("::") {
            Some((m, leaf)) => (m, leaf),
            None => ("", alias.target),
        };
        let module = self.intern_module(target_module);
        self.lookup_extern(target_ns, module, leaf, ns)
    }

    pub fn enum_variant(&self, enum_id: DefId, name: &str) -> Option<DefId> {
        let ItemNode::Enum { variants, .. } = &self.krate.def(enum_id).node else {
            return None;
        };
        variants
            .iter()
            .copied()
            .find(|&v| self.krate.def(v).name == name)
    }

    /// Lookup `name` inside an already-resolved path prefix.
    fn lookup_in(&self, parent: Res, name: &str, ns: Ns, _from: DefId) -> Option<Res> {
        match parent {
            Res::Def(id) => {
                let def = self.krate.def(id);
                match def.kind {
                    DefKind::Mod => {
                        match name {
                            "super" => return self.parent_module(id).map(Res::Def),
                            "self" => return Some(Res::Def(id)),
                            _ => {}
                        }
                        self.lookup_scope(id, name, ns, &mut BTreeSet::new())
                    }
                    DefKind::Enum if ns == Ns::Value => self.enum_variant(id, name).map(Res::Def),
                    _ => None,
                }
            }
            // Extern crates are flat: every type and function of the namespace
            // is reachable under any module path inside it.
            Res::Extern(ExternRes::Module(ext, module)) => {
                if ns == Ns::Type && self.catalog.find_type(ext, name).is_none() {
                    // Treat unknown lower-case segments as nested modules,
                    // hidden ones (`__macro_support`) included, as in Rust.
                    if name
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
                    {
                        let base = self.module_path(module);
                        let path = if base.is_empty() {
                            name.to_string()
                        } else {
                            format!("{base}::{name}")
                        };
                        // A feature namespace mounted here (`mirui::audio`
                        // is `mirui_audio`) continues at the same path, which
                        // its items are described under.
                        let ext = self.catalog.mounted_at(ext, &path).unwrap_or(ext);
                        return Some(Res::Extern(ExternRes::Module(
                            ext,
                            self.intern_module(&path),
                        )));
                    }
                }
                self.lookup_extern(ext, module, name, ns)
            }
            Res::Extern(ExternRes::Type(ext, td)) if ns == Ns::Value => {
                if let mirui_schema::api::TypeKind::Enum { variants } = td.kind
                    && let Some(idx) = variants.iter().position(|v| v.name == name)
                {
                    return Some(Res::Extern(ExternRes::Variant(ext, td, idx)));
                }
                None
            }
            Res::Err => Some(Res::Err),
            _ => None,
        }
    }

    /// Resolve the longest prefix of `segments` that names an item. The
    /// remaining segments (if any) name associated items or enum variants of
    /// an extern type and are finished by the type checker.
    pub fn resolve_segments(&self, module: DefId, segments: &[String], ns: Ns) -> Option<PathRes> {
        let n = segments.len();
        if n == 0 {
            return None;
        }
        if n == 1 {
            return self
                .lookup_root_segment(module, &segments[0], ns)
                .map(|res| PathRes { res, consumed: 1 });
        }
        let mut cur = self.lookup_root_segment(module, &segments[0], Ns::Type)?;
        let mut consumed = 1;
        for (i, seg) in segments.iter().enumerate().skip(1) {
            let want = if i == n - 1 { ns } else { Ns::Type };
            let next = match cur {
                Res::Def(id) if self.krate.def(id).kind == DefKind::Mod => {
                    self.lookup_in(cur, seg, want, module)
                }
                Res::Extern(ExternRes::Module(..)) => self.lookup_in(cur, seg, want, module),
                Res::Def(id) if self.krate.def(id).kind == DefKind::Enum => {
                    self.enum_variant(id, seg).map(Res::Def)
                }
                Res::Err => Some(Res::Err),
                _ => None,
            };
            match next {
                Some(res) => {
                    cur = res;
                    consumed = i + 1;
                }
                None => break,
            }
        }
        Some(PathRes { res: cur, consumed })
    }

    /// The path a `use` of something outside the crate and the API catalog
    /// brings in as `name`.
    pub fn foreign_import(&self, name: &str) -> Option<&str> {
        self.foreign_imports.get(name).map(String::as_str)
    }

    /// Use type resolution for a named widget, retaining all competing glob
    /// imports at the nearest scope. Explicit imports take precedence.
    pub(crate) fn widget_type(&self, module: DefId, name: &str) -> Result<Option<Res>, String> {
        let mut at = Some(module);
        while let Some(id) = at {
            at = self.krate.lexical_parent(id);
            let Some(scope) = self.scopes.get(&id) else {
                continue;
            };
            if let Some(item) = scope.types.get(name) {
                return Ok(Some(item.res));
            }
            let mut chosen = None;
            let locals = scope.globs.iter().filter_map(|&(module, _)| {
                self.lookup_glob(module, name, Ns::Type, &mut BTreeSet::new())
            });
            let external = scope
                .extern_globs
                .iter()
                .filter_map(|&(ns, path)| self.lookup_extern(ns, path, name, Ns::Type));
            for item in locals.chain(external) {
                if let Some(first) = chosen
                    && first != item
                {
                    let label = |item| match item {
                        Res::Extern(ExternRes::Type(ns, t)) => format!("{ns}::{}", t.name),
                        _ => format!("local type `{name}`"),
                    };
                    return Err(format!(
                        "ambiguous widget `{name}`: {} and {}",
                        label(first),
                        label(item)
                    ));
                }
                chosen = Some(item);
            }
            if chosen.is_some() {
                return Ok(chosen);
            }
        }
        Ok(self.lookup_prelude(name, Ns::Type))
    }

    /// Lookup of a single identifier in a module (with prelude fallback).
    pub fn lookup_name(&self, module: DefId, name: &str, ns: Ns) -> Option<Res> {
        self.lookup_root_segment(module, name, ns)
    }

    /// Report an unresolved path.
    pub fn report_unresolved(&self, diags: &mut Diagnostics, span: Span, path: &str, ns: Ns) {
        // A rejected generic parameter was reported where it was declared.
        if self.krate.rejected_generics.contains(path) {
            return;
        }
        let what = match ns {
            Ns::Type => "type",
            Ns::Value => "value",
        };
        let message = format!("cannot find {what} `{path}` in this scope");
        let first = path.split("::").next().unwrap_or(path);
        let mut d = Diagnostic::error(codes::UNRESOLVED_NAME, span, message);
        if let Some(import) = self.foreign_imports.get(first) {
            d = d.note(format!(
                "`{import}` is imported, but no API description provides it"
            ));
        }
        if let Some(help) = host_only_help(path) {
            d = d.help(help);
        }
        diags.push(d);
    }
}

/// Help for a path into a standard library module only the host has.
fn host_only_help(path: &str) -> Option<String> {
    let mut segs = path.split("::");
    let (Some("std" | "core" | "alloc"), Some(module)) = (segs.next(), segs.next()) else {
        return None;
    };
    matches!(
        module,
        "fs" | "env" | "path" | "process" | "net" | "io" | "thread"
    )
    .then(|| {
        format!(
            "`std::{module}` is host-only: dynamic modules have no files, environment or \
             processes; keep the data in a `#[model]` and let the host load and save it \
             through the storage API (`mirui::core::storage`)"
        )
    })
}

/// Segments of a `syn::Path` as strings (generic arguments are ignored here).
pub fn path_segments(path: &syn::Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|s| s.ident.unraw().to_string())
        .collect()
}
