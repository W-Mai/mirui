//! Item tree of a dynamic module: every item gets a [`DefId`], `mod` files are
//! loaded into one tree, `use` trees are flattened, derives are expanded into
//! ordinary `impl` items, and `macro_rules!` invocations are expanded.
//!
//! Bodies stay as `syn` syntax; [`crate::infer`] turns them into typed THIR.

pub mod animate;
pub mod blocks;
pub mod cfg;
pub mod compose;
pub mod derive;
mod impl_trait;
pub mod include;
pub mod install;
pub mod macros;
pub mod prelude;
pub mod system;
pub mod view;
pub mod watch;

use std::collections::{BTreeMap, BTreeSet};
use syn::ext::IdentExt;

use syn::spanned::Spanned;
use syn::{Attribute, Item, UseTree};

use crate::diag::{Diagnostic, Diagnostics, FileId, SourceMap, Span, codes};

/// Identifier of one item in the [`Crate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefKind {
    Mod,
    Struct,
    Enum,
    Variant,
    Fn,
    Const,
    Static,
    Trait,
    Impl,
    TypeAlias,
    /// An associated type of a trait (bounds, optional default) or of an
    /// impl (its value).
    AssocTy,
    Macro,
    /// A `ui!(compose Name ..)` declaration (resolvable in type namespace).
    Niche,
    /// A role function (`#[compose]`, `#[system]`, ...) compiled by the DSL path.
    RoleFn,
}

/// One flattened `use` entry.
#[derive(Clone, Debug)]
pub struct UseDecl {
    pub path: Vec<String>,
    /// `None` for a glob import.
    pub alias: Option<String>,
    pub glob: bool,
    pub public: bool,
    pub span: Span,
}

/// Item-specific payload.
#[derive(Clone)]
pub enum ItemNode {
    Mod {
        items: Vec<DefId>,
        uses: Vec<UseDecl>,
    },
    Struct(Box<syn::ItemStruct>),
    Enum {
        item: Box<syn::ItemEnum>,
        variants: Vec<DefId>,
    },
    Variant {
        index: u32,
    },
    Fn {
        sig: Box<syn::Signature>,
        body: Option<Box<syn::Block>>,
    },
    Const {
        ty: Box<syn::Type>,
        expr: Option<Box<syn::Expr>>,
    },
    Static {
        ty: Box<syn::Type>,
        expr: Box<syn::Expr>,
    },
    Trait {
        items: Vec<DefId>,
        /// `trait Foo<T>` parameters and `where` clauses.
        generics: Box<syn::Generics>,
        /// `trait Foo: Bar + Baz`.
        supertraits: Vec<syn::TypeParamBound>,
    },
    AssocTy {
        bounds: Vec<syn::TypeParamBound>,
        ty: Option<Box<syn::Type>>,
    },
    Impl {
        self_ty: Box<syn::Type>,
        trait_path: Option<syn::Path>,
        items: Vec<DefId>,
        /// `impl<T, const N: usize>` parameters.
        generics: Box<syn::Generics>,
    },
    TypeAlias(Box<syn::Type>),
    Macro(Box<syn::ItemMacro>),
    Niche,
    RoleFn,
}

/// Attributes the front end cares about.
#[derive(Clone, Debug, Default)]
pub struct DefAttrs {
    /// `#[model]` on a struct or impl.
    pub model: bool,
    /// `#[intrinsic]`: the function body is provided by the code generator.
    pub intrinsic: bool,
    /// `#[lang = ".."]`: a prelude item the type checker refers to by name.
    pub lang: Option<String>,
    pub is_const_fn: bool,
    /// A `#[system]`, `#[timer]`, `#[event]` or `#[install]` the typed
    /// pipeline compiles (see [`system::typed`], [`install::desugar`]).
    pub system: bool,
    /// `#[component]` on a struct.
    pub component: bool,
    /// `#[event]` on a struct: an event the module declares.
    pub event: bool,
    /// A `#[compose]` the typed pipeline compiles (see [`compose::typed`]).
    pub compose: bool,
    /// A compose entry that may supply its own initial model values.
    pub preview: bool,
    /// A `#[view]` the typed pipeline compiles into Section 20.
    pub view: bool,
}

#[derive(Clone)]
pub struct Def {
    pub kind: DefKind,
    pub name: String,
    /// Enclosing item (module, enum, impl or trait). `None` only for roots.
    pub parent: Option<DefId>,
    /// Nearest enclosing module.
    pub module: DefId,
    pub file: FileId,
    pub span: Span,
    pub public: bool,
    pub attrs: DefAttrs,
    pub node: ItemNode,
}

/// Loads the file for `mod name;` declared in `parent_file`.
pub trait SourceLoader {
    /// Returns `(path, text)`.
    fn load_submodule(&mut self, parent_file: &str, name: &str) -> Option<(String, String)>;

    /// The bytes of `rel`, relative to the file `from_file`
    /// (`include_str!` / `include_bytes!`).
    fn load_file(&mut self, from_file: &str, rel: &str) -> Option<Vec<u8>> {
        let _ = (from_file, rel);
        None
    }
}

/// Loader for in-memory files keyed by `name.rs` or `name/mod.rs`.
pub struct VirtualLoader<'a>(pub &'a BTreeMap<String, String>);

fn module_dir_of_file(file_path: &str) -> std::path::PathBuf {
    use std::path::Path;
    let path = Path::new(file_path);
    let dir = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if matches!(stem, "mod" | "lib" | "main" | "") {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    }
}

fn loader_parent_for_dir(mod_dir: &std::path::Path) -> String {
    if mod_dir.as_os_str().is_empty() {
        "mod.rs".to_string()
    } else {
        mod_dir.join("mod.rs").display().to_string()
    }
}

impl SourceLoader for VirtualLoader<'_> {
    fn load_file(&mut self, _from_file: &str, rel: &str) -> Option<Vec<u8>> {
        let key = rel.strip_prefix("./").unwrap_or(rel);
        self.0.get(key).map(|t| t.as_bytes().to_vec())
    }

    fn load_submodule(&mut self, parent: &str, name: &str) -> Option<(String, String)> {
        let base = module_dir_of_file(parent);
        let candidates = if base.as_os_str().is_empty() {
            [format!("{name}.rs"), format!("{name}/mod.rs")]
        } else {
            let prefix = base.to_string_lossy().replace('\\', "/");
            [
                format!("{prefix}/{name}.rs"),
                format!("{prefix}/{name}/mod.rs"),
            ]
        };
        for key in candidates {
            if let Some(text) = self.0.get(&key) {
                return Some((key, text.clone()));
            }
        }
        None
    }
}

/// Loader reading `mod` files from disk next to the parent file.
pub struct FsLoader;

impl SourceLoader for FsLoader {
    fn load_file(&mut self, from_file: &str, rel: &str) -> Option<Vec<u8>> {
        let path = std::path::Path::new(from_file);
        let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        std::fs::read(dir.join(rel)).ok()
    }

    fn load_submodule(&mut self, parent: &str, name: &str) -> Option<(String, String)> {
        use std::path::Path;
        let path = Path::new(parent);
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let sibling = if matches!(stem, "mod" | "lib" | "main") {
            dir.to_path_buf()
        } else {
            dir.join(stem)
        };
        let candidates = [
            sibling.join(format!("{name}.rs")),
            sibling.join(name).join("mod.rs"),
            dir.join(format!("{name}.rs")),
            dir.join(name).join("mod.rs"),
        ];
        let found = candidates.into_iter().find(|p| p.exists())?;
        let text = std::fs::read_to_string(&found).ok()?;
        Some((found.display().to_string(), text))
    }
}

/// The whole item tree of one dynamic module plus the language prelude.
#[derive(Clone)]
pub struct Crate {
    pub sources: SourceMap,
    /// Shared language prelude definitions at `DefId(0..prelude_defs.len())`.
    pub prelude_defs: std::rc::Rc<[Def]>,
    /// Module and extern-trait definitions at `DefId(prelude_defs.len()..)`.
    pub defs: Vec<Def>,
    pub root: DefId,
    pub prelude: DefId,
    /// Names of generic parameters that were rejected; uses of them are
    /// not reported again as unresolved.
    pub rejected_generics: std::collections::BTreeSet<String>,
    /// Items declared inside function bodies.
    pub blocks: blocks::BlockScopes,
    /// Files read by `include_str!` / `include_bytes!`.
    pub includes: include::Includes,
    /// The `ui!(compose Name ..)` declarations.
    pub niches: Vec<NicheDef>,
    /// Names of `ui!(compose Name)` declarations registered via `with_widget`.
    pub installed_niches: std::collections::BTreeSet<String>,
    /// Parsed `#[view]` declarations keyed by their function [`DefId`].
    pub views: BTreeMap<DefId, view::ParsedView>,
    /// Named `#[event]` `CreatePage<R>` handlers, keyed by their [`DefId`].
    pub page_handlers: BTreeMap<DefId, Box<syn::ItemFn>>,
    /// Described native traits synthesized into [`DefKind::Trait`] items, keyed
    /// by `(namespace, trait_name)`.
    pub extern_traits: BTreeMap<(&'static str, &'static str), DefId>,
    /// Structural module metadata extracted during the single parse pass.
    pub meta: crate::module::ProgramMeta,
    /// Scoped `macro_rules!` tables collected during item macro expansion.
    pub macro_scopes: macros::MacroScopes,
    /// Remaining crate-wide macro expansion budget after item expansion.
    pub macro_budget: macros::MacroBudget,
}

/// A `ui!(compose Name ..)` declaration and the module that wrote it.
#[derive(Clone)]
pub struct NicheDef {
    pub name: String,
    pub module: DefId,
    pub file: FileId,
    pub item: Box<syn::ItemMacro>,
}

impl Crate {
    pub fn def(&self, id: DefId) -> &Def {
        let idx = id.0 as usize;
        if let Some(def) = self.prelude_defs.get(idx) {
            def
        } else {
            &self.defs[idx - self.prelude_defs.len()]
        }
    }

    pub fn def_count(&self) -> usize {
        self.prelude_defs.len() + self.defs.len()
    }

    pub fn ids(&self) -> impl Iterator<Item = DefId> + '_ {
        (0..self.def_count() as u32).map(DefId)
    }

    /// Definition ids belonging to the compiled module and extern traits (excluding prelude).
    pub fn user_ids(&self) -> impl Iterator<Item = DefId> + '_ {
        (self.prelude_defs.len() as u32..self.def_count() as u32).map(DefId)
    }

    /// `a::b::Name` path of an item, for messages.
    pub fn path_of(&self, id: DefId) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(id);
        while let Some(c) = cur {
            let def = self.def(c);
            if def.parent.is_some() && def.kind != DefKind::Impl && !def.name.is_empty() {
                parts.push(def.name.clone());
            }
            cur = def.parent;
        }
        parts.reverse();
        parts.join("::")
    }

    /// Build from a root file and a loader for `mod name;` files.
    pub fn build(
        root_path: &str,
        root_text: &str,
        loader: &mut dyn SourceLoader,
        described: &system::Described,
        diags: &mut Diagnostics,
    ) -> Self {
        match Self::build_with_file_check(
            root_path,
            root_text,
            loader,
            described,
            diags,
            &mut |_, _| Ok::<(), std::convert::Infallible>(()),
        ) {
            Ok(krate) => krate,
            Err(never) => match never {},
        }
    }

    /// Build from a root file and a loader for `mod name;` files, invoking
    /// `check_file` once per parsed source file (after `#[cfg(test)]` stripping)
    /// and once for any macro-expanded item batches. Every source file is read
    /// and parsed with `syn` strictly once.
    pub fn build_with_file_check<E>(
        root_path: &str,
        root_text: &str,
        loader: &mut dyn SourceLoader,
        described: &system::Described,
        diags: &mut Diagnostics,
        check_file: &mut dyn FnMut(&str, &syn::File) -> Result<(), E>,
    ) -> Result<Self, E> {
        Self::build_with_options(
            root_path, root_text, loader, described, diags, false, check_file,
        )
    }

    /// Build from a root file with optional `#[preview]` stripping for production bundles.
    pub fn build_with_options<E>(
        root_path: &str,
        root_text: &str,
        loader: &mut dyn SourceLoader,
        described: &system::Described,
        diags: &mut Diagnostics,
        strip_previews: bool,
        check_file: &mut dyn FnMut(&str, &syn::File) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut sources = SourceMap::default();
        let mut includes = include::Includes::new();
        let mut externals: BTreeMap<String, ExternalMod> = BTreeMap::new();
        let mut visited_paths: BTreeSet<String> = BTreeSet::new();

        let root_file = sources.add(root_path);
        // Reserve FileId(1) for the shared cached language prelude so all
        // prelude Def spans reference a stable FileId across compilations.
        let _prelude_file = sources.add("<prelude>");
        visited_paths.insert(canonical_key(root_path));
        // The crate root's logical module directory is always its containing
        // directory, regardless of whether the file is named `lib.rs`,
        // `main.rs`, or a custom entry filename such as `entry.rs`.
        let root_mod_dir = std::path::Path::new(root_path)
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();

        let mut root_items = match syn::parse_file(root_text) {
            Ok(mut parsed) => {
                cfg::strip(&mut parsed);
                if strip_previews {
                    cfg::strip_previews(&mut parsed);
                }
                check_file(root_path, &parsed)?;
                include::collect(&parsed, root_file, root_path, loader, &mut includes);
                load_external_mods(
                    "",
                    root_file,
                    &root_mod_dir,
                    &parsed.items,
                    &mut sources,
                    loader,
                    &mut includes,
                    &mut externals,
                    &mut visited_paths,
                    strip_previews,
                    check_file,
                    0,
                )?;
                parsed.items
            }
            Err(err) => {
                diags.error(
                    codes::PARSE,
                    Span::of(root_file, err.span()),
                    format!("parse error: {err}"),
                );
                Vec::new()
            }
        };

        let mut root_scope = macros::MacroTable::default();
        let mut macro_scopes = macros::MacroScopes::default();
        let mut macro_budget = macros::MacroBudget::default();
        expand_module_macros(
            "",
            root_file,
            root_path,
            &root_mod_dir,
            &mut root_items,
            &mut sources,
            loader,
            &mut includes,
            &mut externals,
            &mut visited_paths,
            &mut root_scope,
            &mut macro_scopes,
            &mut macro_budget,
            diags,
            strip_previews,
            check_file,
            0,
        )?;
        macro_scopes.insert_module("", root_scope);

        let mut meta = crate::module::ProgramMeta::default();
        collect_meta_recursive("", root_file, &root_items, &externals, &mut meta, diags, 0);

        let mut module_slices: Vec<&[Item]> = Vec::new();
        collect_module_slices("", &root_items, &externals, &mut module_slices, 0);
        let scan = animate::scan(&module_slices, described);

        let prelude_defs = cached_prelude_defs();
        let def_offset = prelude_defs.len() as u32;
        let prelude = DefId(0);

        let mut builder = Builder {
            described,
            sources,
            def_offset,
            defs: Vec::new(),
            externals,
            diags,
            rejected_generics: std::collections::BTreeSet::new(),
            components: Vec::new(),
            includes,
            niches: compose::Niches::default(),
            niche_defs: Vec::new(),
            views: BTreeMap::new(),
            page_handlers: BTreeMap::new(),
            deferred: Vec::new(),
            scan,
        };
        let root = builder.new_def(Def {
            kind: DefKind::Mod,
            name: String::new(),
            parent: None,
            module: DefId(def_offset),
            file: root_file,
            span: Span::default(),
            public: true,
            attrs: DefAttrs::default(),
            node: ItemNode::Mod {
                items: Vec::new(),
                uses: Vec::new(),
            },
        });
        builder.collect_items(root, root_file, "", root_items);
        builder.expand_deferred();

        let mut blocks = blocks::BlockScopes::default();
        builder.collect_block_items(0, &mut blocks);

        let mut extern_traits = BTreeMap::new();
        if !builder.described.traits.is_empty() {
            let ext_file = builder.sources.add("<extern_traits>");
            let ext_mod = builder.new_def(Def {
                kind: DefKind::Mod,
                name: "<extern_traits>".into(),
                parent: None,
                module: DefId(0),
                file: ext_file,
                span: Span::default(),
                public: true,
                attrs: DefAttrs::default(),
                node: ItemNode::Mod {
                    items: Vec::new(),
                    uses: Vec::new(),
                },
            });
            builder.def_mut(ext_mod).module = ext_mod;
            for &(ns, tr) in &builder.described.traits {
                let items = cached_described_trait_items(tr, &builder.described.type_paths);
                let before = builder.defs.len();
                builder.collect_items(ext_mod, ext_file, "<extern_traits>", items);
                if let Some((idx, _)) = builder.defs[before..]
                    .iter()
                    .enumerate()
                    .find(|(_, d)| d.kind == DefKind::Trait && d.name == tr.name)
                {
                    extern_traits.insert(
                        (ns, tr.name),
                        DefId(builder.def_offset + (before + idx) as u32),
                    );
                }
            }
        }

        Ok(Crate {
            sources: builder.sources,
            prelude_defs,
            defs: builder.defs,
            root,
            prelude,
            rejected_generics: builder.rejected_generics,
            blocks,
            includes: builder.includes,
            niches: builder.niche_defs,
            installed_niches: builder.niches.installed,
            views: builder.views,
            page_handlers: builder.page_handlers,
            extern_traits,
            meta,
            macro_scopes,
            macro_budget,
        })
    }
}

/// Build and cache the language prelude `Def` slice once per thread.
/// Prelude always occupies `DefId(0..len)` and `FileId(1)` (`"<prelude>"`).
fn cached_prelude_defs() -> std::rc::Rc<[Def]> {
    thread_local! {
        static PRELUDE_DEFS: std::cell::OnceCell<std::rc::Rc<[Def]>> =
            const { std::cell::OnceCell::new() };
    }
    PRELUDE_DEFS.with(|cell| {
        std::rc::Rc::clone(cell.get_or_init(|| {
            let mut sources = SourceMap::default();
            let _placeholder_root = sources.add("<root>");
            let prelude_file = sources.add("<prelude>");
            let described = system::Described::default();
            let mut diags = Diagnostics::default();
            let mut builder = Builder {
                described: &described,
                sources,
                def_offset: 0,
                defs: Vec::new(),
                externals: BTreeMap::new(),
                diags: &mut diags,
                rejected_generics: std::collections::BTreeSet::new(),
                components: Vec::new(),
                includes: include::Includes::new(),
                niches: compose::Niches::default(),
                niche_defs: Vec::new(),
                views: BTreeMap::new(),
                page_handlers: BTreeMap::new(),
                deferred: Vec::new(),
                scan: animate::Scan::default(),
            };
            let prelude = builder.new_def(Def {
                kind: DefKind::Mod,
                name: "<prelude>".into(),
                parent: None,
                module: DefId(0),
                file: prelude_file,
                span: Span::default(),
                public: true,
                attrs: DefAttrs::default(),
                node: ItemNode::Mod {
                    items: Vec::new(),
                    uses: Vec::new(),
                },
            });
            builder.def_mut(prelude).module = prelude;
            let prelude_items = syn::parse_file(&prelude::source())
                .expect("language prelude parses")
                .items;
            builder.collect_items(prelude, prelude_file, "<prelude>", prelude_items);
            std::rc::Rc::from(builder.defs)
        }))
    })
}

fn cached_described_trait_items(
    tr: &'static mirui_schema::api::TraitDesc,
    type_paths: &BTreeMap<&'static str, String>,
) -> Vec<Item> {
    let src = render_described_trait(tr, type_paths);
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, Vec<Item>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(items) = map.get(&src) {
            return items.clone();
        }
        let items = syn::parse_file(&src)
            .expect("described trait syntax parses")
            .items;
        map.insert(src, items.clone());
        items
    })
}

struct ParsedMod {
    prefix: String,
    file: FileId,
    file_path: String,
    mod_dir: std::path::PathBuf,
    items: Vec<Item>,
}

enum ExternalMod {
    Loaded(ParsedMod),
    ParseError {
        file: FileId,
        span: proc_macro2::Span,
        message: String,
    },
    Missing(Span),
    Skipped,
}

fn join_prefix(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}::{name}")
    }
}

fn canonical_key(path: &str) -> String {
    std::path::Path::new(path)
        .canonicalize()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| path.to_string())
}

#[allow(clippy::too_many_arguments)]
fn load_external_mods<E>(
    prefix: &str,
    file: FileId,
    mod_dir: &std::path::Path,
    items: &[Item],
    sources: &mut SourceMap,
    loader: &mut dyn SourceLoader,
    includes: &mut include::Includes,
    externals: &mut BTreeMap<String, ExternalMod>,
    visited_paths: &mut BTreeSet<String>,
    strip_previews: bool,
    check_file: &mut dyn FnMut(&str, &syn::File) -> Result<(), E>,
    depth: u32,
) -> Result<(), E> {
    if depth > 32 {
        return Ok(());
    }
    for item in items {
        let Item::Mod(m) = item else { continue };
        let name = m.ident.unraw().to_string();
        let next_prefix = join_prefix(prefix, &name);
        if let Some((_, inner)) = &m.content {
            let next_mod_dir = mod_dir.join(&name);
            load_external_mods(
                &next_prefix,
                file,
                &next_mod_dir,
                inner,
                sources,
                loader,
                includes,
                externals,
                visited_paths,
                strip_previews,
                check_file,
                depth + 1,
            )?;
        } else {
            if externals.contains_key(&next_prefix) {
                continue;
            }
            let loader_parent = loader_parent_for_dir(mod_dir);
            let Some((sub_path, sub_text)) = loader.load_submodule(&loader_parent, &name) else {
                externals.insert(next_prefix, ExternalMod::Missing(Span::of_node(file, m)));
                continue;
            };
            if !visited_paths.insert(canonical_key(&sub_path)) {
                externals.insert(next_prefix, ExternalMod::Skipped);
                continue;
            }
            let sub_file = sources.add(sub_path.clone());
            let sub_mod_dir = module_dir_of_file(&sub_path);
            match syn::parse_file(&sub_text) {
                Ok(mut sub_parsed) => {
                    cfg::strip(&mut sub_parsed);
                    if strip_previews {
                        cfg::strip_previews(&mut sub_parsed);
                    }
                    check_file(&sub_path, &sub_parsed)?;
                    include::collect(&sub_parsed, sub_file, &sub_path, loader, includes);
                    load_external_mods(
                        &next_prefix,
                        sub_file,
                        &sub_mod_dir,
                        &sub_parsed.items,
                        sources,
                        loader,
                        includes,
                        externals,
                        visited_paths,
                        strip_previews,
                        check_file,
                        depth + 1,
                    )?;
                    externals.insert(
                        next_prefix.clone(),
                        ExternalMod::Loaded(ParsedMod {
                            prefix: next_prefix,
                            file: sub_file,
                            file_path: sub_path,
                            mod_dir: sub_mod_dir,
                            items: sub_parsed.items,
                        }),
                    );
                }
                Err(err) => {
                    externals.insert(
                        next_prefix,
                        ExternalMod::ParseError {
                            file: sub_file,
                            span: err.span(),
                            message: err.to_string(),
                        },
                    );
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn expand_module_macros<E>(
    prefix: &str,
    file: FileId,
    file_path: &str,
    mod_dir: &std::path::Path,
    items: &mut Vec<Item>,
    sources: &mut SourceMap,
    loader: &mut dyn SourceLoader,
    includes: &mut include::Includes,
    externals: &mut BTreeMap<String, ExternalMod>,
    visited_paths: &mut BTreeSet<String>,
    scope: &mut macros::MacroTable,
    macro_scopes: &mut macros::MacroScopes,
    budget: &mut macros::MacroBudget,
    diags: &mut Diagnostics,
    strip_previews: bool,
    check_file: &mut dyn FnMut(&str, &syn::File) -> Result<(), E>,
    depth: u32,
) -> Result<(), E> {
    let mut out = Vec::with_capacity(items.len());
    for item in std::mem::take(items) {
        match item {
            Item::Macro(mac) if mac.mac.path.is_ident("macro_rules") => {
                if let Some(ident) = &mac.ident {
                    let name = ident.unraw().to_string();
                    match macros::MacroDef::parse(name, &mac.mac.tokens) {
                        Ok(def) => {
                            if has_attr(&mac.attrs, "macro_export") {
                                macro_scopes.insert_exported(def.clone());
                            }
                            scope.insert(def);
                        }
                        Err(msg) => {
                            diags.error(codes::MACRO_EXPANSION, Span::of_node(file, &mac), msg);
                        }
                    }
                }
                out.push(Item::Macro(mac));
            }
            Item::Macro(m) => {
                let name = m
                    .mac
                    .path
                    .segments
                    .last()
                    .map(|s| s.ident.unraw().to_string())
                    .unwrap_or_default();
                if let Some(def) = macro_scopes
                    .resolve_in_scope(scope, prefix, &m.mac.path)
                    .cloned()
                {
                    let span = Span::of_node(file, &m);
                    if let Err(msg) = budget.enter_depth(depth, &name) {
                        diags.error(codes::MACRO_EXPANSION, span, msg);
                        continue;
                    }
                    match def.expand_items_with_budget(&m.mac.tokens, budget) {
                        Ok(expanded_items) => {
                            let mut temp = syn::File {
                                shebang: None,
                                attrs: Vec::new(),
                                items: expanded_items,
                            };
                            cfg::strip(&mut temp);
                            if strip_previews {
                                cfg::strip_previews(&mut temp);
                            }
                            check_file(file_path, &temp)?;
                            include::collect(&temp, file, file_path, loader, includes);
                            load_external_mods(
                                prefix,
                                file,
                                mod_dir,
                                &temp.items,
                                sources,
                                loader,
                                includes,
                                externals,
                                visited_paths,
                                strip_previews,
                                check_file,
                                depth + 1,
                            )?;
                            expand_module_macros(
                                prefix,
                                file,
                                file_path,
                                mod_dir,
                                &mut temp.items,
                                sources,
                                loader,
                                includes,
                                externals,
                                visited_paths,
                                scope,
                                macro_scopes,
                                budget,
                                diags,
                                strip_previews,
                                check_file,
                                depth + 1,
                            )?;
                            out.extend(temp.items);
                        }
                        Err(msg) => diags.error(codes::MACRO_EXPANSION, span, msg),
                    }
                } else {
                    out.push(Item::Macro(m));
                }
            }
            Item::Mod(mut m) => {
                let name = m.ident.unraw().to_string();
                let next_prefix = join_prefix(prefix, &name);
                let is_macro_use = has_attr(&m.attrs, "macro_use");
                let mut child_scope = scope.clone();
                if let Some((_, inner)) = &mut m.content {
                    let child_mod_dir = mod_dir.join(&name);
                    expand_module_macros(
                        &next_prefix,
                        file,
                        file_path,
                        &child_mod_dir,
                        inner,
                        sources,
                        loader,
                        includes,
                        externals,
                        visited_paths,
                        &mut child_scope,
                        macro_scopes,
                        budget,
                        diags,
                        strip_previews,
                        check_file,
                        depth,
                    )?;
                    if is_macro_use {
                        scope.extend_from(&child_scope);
                    }
                    macro_scopes.insert_module(&next_prefix, child_scope);
                } else if let Some(ExternalMod::Loaded(mut sub)) = externals.remove(&next_prefix) {
                    let res = expand_module_macros(
                        &sub.prefix,
                        sub.file,
                        &sub.file_path,
                        &sub.mod_dir,
                        &mut sub.items,
                        sources,
                        loader,
                        includes,
                        externals,
                        visited_paths,
                        &mut child_scope,
                        macro_scopes,
                        budget,
                        diags,
                        strip_previews,
                        check_file,
                        depth,
                    );
                    if is_macro_use {
                        scope.extend_from(&child_scope);
                    }
                    macro_scopes.insert_module(&next_prefix, child_scope);
                    externals.insert(next_prefix, ExternalMod::Loaded(sub));
                    res?;
                }
                out.push(Item::Mod(m));
            }
            other => out.push(other),
        }
    }
    *items = out;
    Ok(())
}

fn collect_meta_recursive(
    prefix: &str,
    file: FileId,
    items: &[Item],
    externals: &BTreeMap<String, ExternalMod>,
    meta: &mut crate::module::ProgramMeta,
    diags: &mut Diagnostics,
    depth: u32,
) {
    if depth > 32 {
        return;
    }
    meta.absorb_items(prefix, items, file, diags);
    for item in items {
        let Item::Mod(m) = item else { continue };
        let name = m.ident.unraw().to_string();
        let next_prefix = join_prefix(prefix, &name);
        if let Some((_, inner)) = &m.content {
            collect_meta_recursive(&next_prefix, file, inner, externals, meta, diags, depth + 1);
        } else if let Some(ExternalMod::Loaded(sub)) = externals.get(&next_prefix) {
            collect_meta_recursive(
                &sub.prefix,
                sub.file,
                &sub.items,
                externals,
                meta,
                diags,
                depth + 1,
            );
        }
    }
}

fn collect_module_slices<'a>(
    prefix: &str,
    items: &'a [Item],
    externals: &'a BTreeMap<String, ExternalMod>,
    out: &mut Vec<&'a [Item]>,
    depth: u32,
) {
    if depth > 32 {
        return;
    }
    for item in items {
        let Item::Mod(m) = item else { continue };
        let name = m.ident.unraw().to_string();
        let next_prefix = join_prefix(prefix, &name);
        if let Some((_, inner)) = &m.content {
            collect_module_slices(&next_prefix, inner, externals, out, depth + 1);
        } else if let Some(ExternalMod::Loaded(sub)) = externals.get(&next_prefix) {
            collect_module_slices(&sub.prefix, &sub.items, externals, out, depth + 1);
        }
    }
    out.push(items);
}

struct Builder<'a> {
    sources: SourceMap,
    def_offset: u32,
    defs: Vec<Def>,
    externals: BTreeMap<String, ExternalMod>,
    diags: &'a mut Diagnostics,
    rejected_generics: std::collections::BTreeSet<String>,
    /// `#[component]` struct names of the files being collected, innermost
    /// last.
    components: Vec<system::Locals>,
    /// What the API catalog describes for typed systems and handlers.
    described: &'a system::Described,
    includes: include::Includes,
    /// The declarations and registrations of `ui!(compose ..)` seen so far.
    niches: compose::Niches,
    niche_defs: Vec<NicheDef>,
    views: BTreeMap<DefId, view::ParsedView>,
    page_handlers: BTreeMap<DefId, Box<syn::ItemFn>>,
    /// `#[compose]` functions deferred while declarations are still being
    /// collected, with the declarations of their file: resolved once the crate
    /// is collected.
    deferred: Vec<(DefId, syn::ItemFn, system::Locals)>,
    /// The crate's components and the animations typed code compiles.
    scan: animate::Scan,
}

pub(crate) fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    // `#[event]` and `#[mirui::event]` alike.
    attrs
        .iter()
        .any(|a| a.path().segments.last().is_some_and(|s| s.ident == name))
}

fn is_page_handler_fn(f: &syn::ItemFn) -> bool {
    has_attr(&f.attrs, "event")
        && f.sig.inputs.iter().any(|input| {
            let syn::FnArg::Typed(pt) = input else {
                return false;
            };
            let Ok(crate::compose::ComposeParamKind::Event(ty)) =
                crate::compose::parse_role_type(&pt.ty)
            else {
                return false;
            };
            matches!(
                ty,
                syn::Type::Path(p)
                    if p.path
                        .segments
                        .last()
                        .is_some_and(|s| s.ident == "CreatePage")
            )
        })
}

/// The names the native `#[model]` expansion defines next to `Name` that
/// module code uses: `NameHandle`, the type of a `model!(Name)` value,
/// a reference to the model here, and, when a field is observed,
/// `NameObservedSnapshot`, the type the framework compares observations
/// with, which module code only re-exports.
fn model_names(s: &syn::ItemStruct) -> Vec<Item> {
    if !s.generics.params.is_empty() {
        return Vec::new();
    }
    let (vis, name) = (&s.vis, &s.ident);
    let handle = quote::format_ident!("{}Handle", name);
    let mut out = vec![syn::parse_quote!(#vis type #handle = &'static #name;)];
    if s.fields.iter().any(|f| has_attr(&f.attrs, "observe")) {
        let observed = quote::format_ident!("{}ObservedSnapshot", name);
        out.push(syn::parse_quote!(#[doc(hidden)] #vis struct #observed;));
    }
    out
}

/// `NameDerivedSnapshot` of a `#[model] impl Name` with observed methods,
/// as [`model_names`].
fn derived_snapshot(i: &syn::ItemImpl) -> Option<Item> {
    let syn::Type::Path(ty) = i.self_ty.as_ref() else {
        return None;
    };
    let name = &ty.path.segments.last()?.ident;
    let observed = i
        .items
        .iter()
        .any(|item| matches!(item, syn::ImplItem::Fn(f) if has_attr(&f.attrs, "observe")));
    let derived = quote::format_ident!("{}DerivedSnapshot", name);
    (observed && i.generics.params.is_empty())
        .then(|| syn::parse_quote!(#[doc(hidden)] pub struct #derived;))
}

fn is_public(vis: &syn::Visibility) -> bool {
    !matches!(vis, syn::Visibility::Inherited)
}

const ROLE_ATTRS: &[&str] = &[
    "compose",
    "preview",
    "system",
    "event",
    "timer",
    "install",
    "animate",
    "component",
    "view",
];

impl Builder<'_> {
    pub(super) fn def_mut(&mut self, id: DefId) -> &mut Def {
        &mut self.defs[(id.0 - self.def_offset) as usize]
    }

    fn new_def(&mut self, def: Def) -> DefId {
        self.defs.push(def);
        DefId(self.def_offset + (self.defs.len() as u32 - 1))
    }

    fn push_child(&mut self, parent: DefId, child: DefId) {
        match &mut self.def_mut(parent).node {
            ItemNode::Mod { items, .. }
            | ItemNode::Trait { items, .. }
            | ItemNode::Impl { items, .. } => items.push(child),
            ItemNode::Enum { variants, .. } => variants.push(child),
            _ => {}
        }
    }

    fn push_use(&mut self, module: DefId, decl: UseDecl) {
        if let ItemNode::Mod { uses, .. } = &mut self.def_mut(module).node {
            uses.push(decl);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        parent: DefId,
        module: DefId,
        file: FileId,
        kind: DefKind,
        name: String,
        span: Span,
        public: bool,
        attrs: DefAttrs,
        node: ItemNode,
    ) -> DefId {
        let id = self.new_def(Def {
            kind,
            name,
            parent: Some(parent),
            module,
            file,
            span,
            public,
            attrs,
            node,
        });
        self.push_child(parent, id);
        id
    }

    /// Decide again, now that every `ui!(compose ..)` declaration and
    /// registration is known, the `#[compose]` functions left to the role
    /// lowering: one typed code compiles becomes a function.
    fn expand_deferred(&mut self) {
        if self.niches.decls.is_empty() {
            return;
        }
        for (id, f, locals) in std::mem::take(&mut self.deferred) {
            if !compose::typed(&f, &locals, self.described, &self.niches) {
                continue;
            }
            let file = self.def_mut(id).file;
            self.check_fn_sig(file, &f.sig);
            let def = self.def_mut(id);
            def.kind = DefKind::Fn;
            def.attrs = DefAttrs {
                compose: true,
                ..fn_attrs(&f.attrs, &f.sig)
            };
            def.node = ItemNode::Fn {
                sig: Box::new({
                    let mut sig = f.sig;
                    impl_trait::desugar_impl_args(&mut sig);
                    sig
                }),
                body: Some(f.block),
            };
        }
    }

    /// Lifetime parameters are annotations and accepted everywhere; type
    /// and const parameters are monomorphized on functions, structs, enums,
    /// impls and traits (`types`); the rest is rejected.
    fn check_generics(&mut self, file: FileId, generics: &syn::Generics, types: bool) -> bool {
        let mut ok = true;
        for param in &generics.params {
            let span = Span::of_node(file, param);
            match param {
                syn::GenericParam::Lifetime(_) => {}
                syn::GenericParam::Type(_) | syn::GenericParam::Const(_) if types => {}
                syn::GenericParam::Type(t) => {
                    self.rejected_generics.insert(t.ident.unraw().to_string());
                    self.diags.error(
                        codes::GENERICS,
                        span,
                        "generic types are not supported in dynamic modules yet",
                    );
                    ok = false;
                }
                syn::GenericParam::Const(c) => {
                    self.rejected_generics.insert(c.ident.unraw().to_string());
                    self.diags.error(
                        codes::GENERICS,
                        span,
                        "const generic parameters are not supported in dynamic modules yet",
                    );
                    ok = false;
                }
            }
        }
        ok
    }

    fn collect_items(&mut self, module: DefId, file: FileId, prefix: &str, items: Vec<Item>) {
        let items = self.desugar_animations(items);
        let locals = animate::module_locals(&items, &self.scan, self.described);
        self.components.push(locals);
        let mut derived = Vec::new();
        for item in items {
            self.collect_item(module, file, prefix, item, &mut derived);
        }
        for item in derived {
            self.collect_item(module, file, prefix, item, &mut Vec::new());
        }
        self.components.pop();
    }

    /// `items` with each `#[animate]` function replaced by its system and
    /// motion component struct so cross-module imports always resolve the
    /// component type.
    fn desugar_animations(&self, mut items: Vec<Item>) -> Vec<Item> {
        let mut extra = Vec::new();
        for item in &mut items {
            if let Item::Fn(f) = item {
                if let Some(d) = animate::desugar(f) {
                    *item = Item::Fn(d.system);
                    extra.push(Item::Struct(d.component));
                } else if let Some(attr) = f.attrs.iter().find(|a| {
                    a.path()
                        .segments
                        .last()
                        .is_some_and(|s| s.ident == "animate")
                }) && let syn::Meta::List(list) = &attr.meta
                    && let Ok(args) =
                        syn::parse2::<crate::animate::AnimateArgs>(list.tokens.clone())
                {
                    let vis = &f.vis;
                    let motion_component = &args.component;
                    let component: syn::ItemStruct = syn::parse_quote! {
                        #[component]
                        #vis struct #motion_component(#vis ::mirui::anim::Motion);
                    };
                    extra.push(Item::Struct(component));
                }
            }
        }
        items.extend(extra);
        items
    }

    fn collect_item(
        &mut self,
        module: DefId,
        file: FileId,
        prefix: &str,
        item: Item,
        derived: &mut Vec<Item>,
    ) {
        let span = Span::of_node(file, &item);
        match item {
            Item::Mod(m) => {
                let name = m.ident.unraw().to_string();
                let next_prefix = join_prefix(prefix, &name);
                let id = self.add(
                    module,
                    module,
                    file,
                    DefKind::Mod,
                    name.clone(),
                    span,
                    is_public(&m.vis),
                    DefAttrs::default(),
                    ItemNode::Mod {
                        items: Vec::new(),
                        uses: Vec::new(),
                    },
                );
                self.def_mut(id).module = id;
                if let Some((_, items)) = m.content {
                    self.collect_items(id, file, &next_prefix, items);
                } else {
                    match self.externals.remove(&next_prefix) {
                        Some(ExternalMod::Loaded(sub)) => {
                            self.def_mut(id).file = sub.file;
                            self.collect_items(id, sub.file, &sub.prefix, sub.items);
                        }
                        Some(ExternalMod::ParseError {
                            file: sub_file,
                            span: err_span,
                            message,
                        }) => {
                            self.def_mut(id).file = sub_file;
                            self.diags.error(
                                codes::PARSE,
                                Span::of(sub_file, err_span),
                                format!("parse error: {message}"),
                            );
                        }
                        Some(ExternalMod::Missing(mspan)) => {
                            self.diags.error(
                                codes::MODULE_NOT_FOUND,
                                mspan,
                                format!("file for module `{name}` not found"),
                            );
                        }
                        Some(ExternalMod::Skipped) => {}
                        None => {
                            self.diags.error(
                                codes::MODULE_NOT_FOUND,
                                span,
                                format!("file for module `{name}` not found"),
                            );
                        }
                    }
                }
            }
            Item::Use(u) => {
                let mut out = Vec::new();
                flatten_use(&u.tree, &mut Vec::new(), &mut out);
                for (path, alias, glob) in out {
                    self.push_use(
                        module,
                        UseDecl {
                            path,
                            alias,
                            glob,
                            public: is_public(&u.vis),
                            span,
                        },
                    );
                }
            }
            Item::Struct(s) => {
                let model = has_attr(&s.attrs, "model");
                let ok = self.check_generics(file, &s.generics, true);
                derived.extend(derive::expand(
                    &s.attrs,
                    derive::Target::Struct(&s),
                    file,
                    self.diags,
                ));
                if model {
                    derived.extend(watch::expand(&s));
                    derived.extend(model_names(&s));
                }
                let id = self.add(
                    module,
                    module,
                    file,
                    DefKind::Struct,
                    s.ident.unraw().to_string(),
                    span,
                    is_public(&s.vis),
                    DefAttrs {
                        model,
                        component: has_attr(&s.attrs, "component"),
                        event: has_attr(&s.attrs, "event")
                            || self
                                .components
                                .last()
                                .is_some_and(|l| l.is_event(&s.ident.to_string())),
                        lang: lang_attr(&s.attrs),
                        ..Default::default()
                    },
                    ItemNode::Struct(Box::new(s)),
                );
                let _ = (id, ok);
            }
            Item::Enum(e) => {
                self.check_generics(file, &e.generics, true);
                derived.extend(derive::expand(
                    &e.attrs,
                    derive::Target::Enum(&e),
                    file,
                    self.diags,
                ));
                let variants: Vec<(String, Span)> = e
                    .variants
                    .iter()
                    .map(|v| (v.ident.unraw().to_string(), Span::of_node(file, &v.ident)))
                    .collect();
                let id = self.add(
                    module,
                    module,
                    file,
                    DefKind::Enum,
                    e.ident.unraw().to_string(),
                    span,
                    is_public(&e.vis),
                    DefAttrs {
                        lang: lang_attr(&e.attrs),
                        ..Default::default()
                    },
                    ItemNode::Enum {
                        item: Box::new(e),
                        variants: Vec::new(),
                    },
                );
                for (index, (name, vspan)) in variants.into_iter().enumerate() {
                    self.add(
                        id,
                        module,
                        file,
                        DefKind::Variant,
                        name,
                        vspan,
                        true,
                        DefAttrs::default(),
                        ItemNode::Variant {
                            index: index as u32,
                        },
                    );
                }
            }
            Item::Fn(f) => {
                if has_attr(&f.attrs, "view") {
                    let fn_name = f.sig.ident.unraw().to_string();
                    let pub_vis = is_public(&f.vis);
                    // Native `#[view]` emits a companion module `<fn_name>` with
                    // `pub fn view()`, allowing `pub use field_render::view as field_view;`.
                    let companion = self.add(
                        module,
                        module,
                        file,
                        DefKind::Mod,
                        fn_name.clone(),
                        span,
                        pub_vis,
                        DefAttrs::default(),
                        ItemNode::Mod {
                            items: Vec::new(),
                            uses: Vec::new(),
                        },
                    );
                    self.def_mut(companion).module = companion;
                    self.add(
                        companion,
                        companion,
                        file,
                        DefKind::RoleFn,
                        "view".to_string(),
                        span,
                        true,
                        DefAttrs::default(),
                        ItemNode::RoleFn,
                    );
                    if let Some(parsed) = view::parse(&f, file, self.diags) {
                        let attrs = DefAttrs {
                            view: true,
                            ..fn_attrs(&f.attrs, &f.sig)
                        };
                        let id = self.add(
                            module,
                            module,
                            file,
                            DefKind::Fn,
                            fn_name,
                            span,
                            pub_vis,
                            attrs,
                            ItemNode::Fn {
                                sig: Box::new(f.sig),
                                body: Some(f.block),
                            },
                        );
                        self.views.insert(id, parsed);
                    } else {
                        self.add(
                            module,
                            module,
                            file,
                            DefKind::RoleFn,
                            fn_name,
                            span,
                            pub_vis,
                            DefAttrs::default(),
                            ItemNode::RoleFn,
                        );
                    }
                    return;
                }
                if has_attr(&f.attrs, "install") {
                    compose::registered_niches(&f.block, &mut self.niches.installed);
                }
                if is_page_handler_fn(&f) {
                    let id = self.add(
                        module,
                        module,
                        file,
                        DefKind::RoleFn,
                        f.sig.ident.unraw().to_string(),
                        span,
                        is_public(&f.vis),
                        DefAttrs::default(),
                        ItemNode::RoleFn,
                    );
                    self.page_handlers.insert(id, Box::new(f));
                    return;
                }
                let (f, install) = match self
                    .components
                    .last()
                    .and_then(|c| install::desugar(&f, c, self.described))
                {
                    Some(g) => (g, true),
                    None => (f, false),
                };
                let has_catalog = !self.described.widgets.is_empty();
                let is_compose = has_attr(&f.attrs, "compose") || has_attr(&f.attrs, "preview");
                let is_scheduled_role = has_attr(&f.attrs, "system")
                    || has_attr(&f.attrs, "timer")
                    || has_attr(&f.attrs, "event");
                let system = install
                    || (has_catalog && is_scheduled_role)
                    || self
                        .components
                        .last()
                        .is_some_and(|c| system::typed(&f, c, self.described));
                let compose = is_compose;
                if !system && !compose && ROLE_ATTRS.iter().any(|r| has_attr(&f.attrs, r)) {
                    self.add(
                        module,
                        module,
                        file,
                        DefKind::RoleFn,
                        f.sig.ident.unraw().to_string(),
                        span,
                        is_public(&f.vis),
                        DefAttrs::default(),
                        ItemNode::RoleFn,
                    );
                    return;
                }
                self.check_fn_sig(file, &f.sig);
                let attrs = DefAttrs {
                    system: system || install,
                    compose,
                    ..fn_attrs(&f.attrs, &f.sig)
                };
                self.add(
                    module,
                    module,
                    file,
                    DefKind::Fn,
                    f.sig.ident.unraw().to_string(),
                    span,
                    is_public(&f.vis),
                    attrs,
                    ItemNode::Fn {
                        sig: Box::new({
                            let mut sig = f.sig;
                            impl_trait::desugar_impl_args(&mut sig);
                            sig
                        }),
                        body: Some(f.block),
                    },
                );
            }
            Item::Const(c) => {
                self.add(
                    module,
                    module,
                    file,
                    DefKind::Const,
                    c.ident.unraw().to_string(),
                    span,
                    is_public(&c.vis),
                    DefAttrs::default(),
                    ItemNode::Const {
                        ty: c.ty,
                        expr: Some(c.expr),
                    },
                );
            }
            Item::Static(s) => {
                if matches!(s.mutability, syn::StaticMutability::Mut(_)) {
                    self.diags.error(
                        codes::STATIC_MUT,
                        span,
                        "`static mut` is not supported in dynamic modules",
                    );
                }
                self.add(
                    module,
                    module,
                    file,
                    DefKind::Static,
                    s.ident.unraw().to_string(),
                    span,
                    is_public(&s.vis),
                    DefAttrs::default(),
                    ItemNode::Static {
                        ty: s.ty,
                        expr: s.expr,
                    },
                );
            }
            Item::Type(t) => {
                if !self.check_generics(file, &t.generics, false) {
                    // Its uses stay silent: the alias was reported here.
                    self.rejected_generics.insert(t.ident.unraw().to_string());
                    return;
                }
                self.add(
                    module,
                    module,
                    file,
                    DefKind::TypeAlias,
                    t.ident.unraw().to_string(),
                    span,
                    is_public(&t.vis),
                    DefAttrs::default(),
                    ItemNode::TypeAlias(t.ty),
                );
            }
            Item::Trait(t) => {
                self.check_generics(file, &t.generics, true);
                if t.unsafety.is_some() {
                    self.diags
                        .error(codes::UNSAFE, span, "`unsafe trait` is not supported");
                }
                let id = self.add(
                    module,
                    module,
                    file,
                    DefKind::Trait,
                    t.ident.unraw().to_string(),
                    span,
                    is_public(&t.vis),
                    DefAttrs {
                        lang: lang_attr(&t.attrs),
                        ..Default::default()
                    },
                    ItemNode::Trait {
                        items: Vec::new(),
                        generics: Box::new(t.generics),
                        supertraits: t.supertraits.into_iter().collect(),
                    },
                );
                for ti in t.items {
                    let ispan = Span::of_node(file, &ti);
                    match ti {
                        syn::TraitItem::Fn(f) => {
                            self.check_fn_sig(file, &f.sig);
                            let attrs = fn_attrs(&f.attrs, &f.sig);
                            self.add(
                                id,
                                module,
                                file,
                                DefKind::Fn,
                                f.sig.ident.unraw().to_string(),
                                ispan,
                                true,
                                attrs,
                                ItemNode::Fn {
                                    sig: Box::new({
                                        let mut sig = f.sig;
                                        impl_trait::desugar_impl_args(&mut sig);
                                        sig
                                    }),
                                    body: f.default.map(Box::new),
                                },
                            );
                        }
                        syn::TraitItem::Const(c) => {
                            self.add(
                                id,
                                module,
                                file,
                                DefKind::Const,
                                c.ident.unraw().to_string(),
                                ispan,
                                true,
                                DefAttrs::default(),
                                ItemNode::Const {
                                    ty: Box::new(c.ty),
                                    expr: c.default.map(|(_, e)| Box::new(e)),
                                },
                            );
                        }
                        syn::TraitItem::Type(a) => {
                            if !a.generics.params.is_empty() {
                                self.diags.push(gat_error(&a.ident, ispan));
                            }
                            self.add(
                                id,
                                module,
                                file,
                                DefKind::AssocTy,
                                a.ident.to_string(),
                                ispan,
                                true,
                                DefAttrs::default(),
                                ItemNode::AssocTy {
                                    bounds: a.bounds.into_iter().collect(),
                                    ty: a.default.map(|(_, t)| Box::new(t)),
                                },
                            );
                        }
                        other => self.diags.error(
                            codes::UNSUPPORTED_ITEM,
                            Span::of_node(file, &other),
                            "unsupported trait item",
                        ),
                    }
                }
            }
            Item::Impl(i) => {
                // A module event's `impl Event` is registered in `ProgramMeta`;
                // the type itself stays a plain struct here.
                match crate::module::event_impl_target(&i) {
                    Ok(Some(_)) => return,
                    Ok(None) => {}
                    Err(error) => {
                        self.diags
                            .error(codes::UNSUPPORTED_ITEM, span, error.to_string());
                        return;
                    }
                }
                self.check_generics(file, &i.generics, true);
                if i.unsafety.is_some() {
                    self.diags
                        .error(codes::UNSAFE, span, "`unsafe impl` is not supported");
                }
                if has_attr(&i.attrs, "model") {
                    derived.extend(derived_snapshot(&i));
                }
                let model = has_attr(&i.attrs, "model");
                let id = self.add(
                    module,
                    module,
                    file,
                    DefKind::Impl,
                    String::new(),
                    span,
                    true,
                    DefAttrs {
                        model,
                        ..Default::default()
                    },
                    ItemNode::Impl {
                        self_ty: i.self_ty,
                        trait_path: i.trait_.map(|(_, p, _)| p),
                        items: Vec::new(),
                        generics: Box::new(i.generics),
                    },
                );
                for ii in i.items {
                    let ispan = Span::of_node(file, &ii);
                    match ii {
                        syn::ImplItem::Fn(f) => {
                            if ROLE_ATTRS.iter().any(|r| has_attr(&f.attrs, r)) {
                                self.add(
                                    id,
                                    module,
                                    file,
                                    DefKind::RoleFn,
                                    f.sig.ident.unraw().to_string(),
                                    ispan,
                                    is_public(&f.vis),
                                    DefAttrs::default(),
                                    ItemNode::RoleFn,
                                );
                                continue;
                            }
                            self.check_fn_sig(file, &f.sig);
                            let attrs = fn_attrs(&f.attrs, &f.sig);
                            self.add(
                                id,
                                module,
                                file,
                                DefKind::Fn,
                                f.sig.ident.unraw().to_string(),
                                ispan,
                                is_public(&f.vis),
                                attrs,
                                ItemNode::Fn {
                                    sig: Box::new({
                                        let mut sig = f.sig;
                                        impl_trait::desugar_impl_args(&mut sig);
                                        sig
                                    }),
                                    body: Some(Box::new(f.block)),
                                },
                            );
                        }
                        syn::ImplItem::Const(c) => {
                            self.add(
                                id,
                                module,
                                file,
                                DefKind::Const,
                                c.ident.unraw().to_string(),
                                ispan,
                                is_public(&c.vis),
                                DefAttrs::default(),
                                ItemNode::Const {
                                    ty: Box::new(c.ty),
                                    expr: Some(Box::new(c.expr)),
                                },
                            );
                        }
                        syn::ImplItem::Type(a) => {
                            if !a.generics.params.is_empty() {
                                self.diags.push(gat_error(&a.ident, ispan));
                            }
                            self.add(
                                id,
                                module,
                                file,
                                DefKind::AssocTy,
                                a.ident.to_string(),
                                ispan,
                                true,
                                DefAttrs::default(),
                                ItemNode::AssocTy {
                                    bounds: Vec::new(),
                                    ty: Some(Box::new(a.ty)),
                                },
                            );
                        }
                        other => self.diags.error(
                            codes::UNSUPPORTED_ITEM,
                            Span::of_node(file, &other),
                            "unsupported impl item",
                        ),
                    }
                }
            }
            Item::Macro(m) => {
                if m.mac.path.is_ident("macro_rules") {
                    let name = m
                        .ident
                        .as_ref()
                        .map(|i| i.unraw().to_string())
                        .unwrap_or_default();
                    self.add(
                        module,
                        module,
                        file,
                        DefKind::Macro,
                        name,
                        span,
                        false,
                        DefAttrs::default(),
                        ItemNode::Macro(Box::new(m)),
                    );
                    return;
                }
                // User item macros were already expanded before metadata extraction;
                // a `ui!(compose ..)` declaration expands where typed code uses it.
                if m.mac.path.is_ident("ui")
                    && let Some(decl) = compose::niche_declaration(&m)
                {
                    let name = decl.name.to_string();
                    let locals = self.components.last().cloned().unwrap_or_default();
                    self.niches
                        .decls
                        .entry(name.clone())
                        .or_default()
                        .push((decl, locals));
                    self.add(
                        module,
                        module,
                        file,
                        DefKind::Niche,
                        name.clone(),
                        span,
                        true,
                        DefAttrs::default(),
                        ItemNode::Niche,
                    );
                    self.niche_defs.push(NicheDef {
                        name,
                        module,
                        file,
                        item: Box::new(m),
                    });
                }
            }
            Item::Union(_) => self.diags.error(
                codes::UNION,
                span,
                "`union` is not supported in dynamic modules",
            ),
            // The standard library crates are always there (`std`, `core`
            // and `alloc` paths resolve into the prelude).
            Item::ExternCrate(e)
                if e.rename.is_none()
                    && matches!(e.ident.to_string().as_str(), "std" | "core" | "alloc") => {}
            Item::ExternCrate(_) => self.diags.error(
                codes::EXTERN_CRATE,
                span,
                "`extern crate` is not supported in dynamic modules",
            ),
            Item::ForeignMod(_) => self.diags.error(
                codes::UNSAFE,
                span,
                "`extern` blocks are not supported in dynamic modules",
            ),
            other => self.diags.error(
                codes::UNSUPPORTED_ITEM,
                Span::of_node(file, &other),
                "unsupported item",
            ),
        }
    }

    fn check_fn_sig(&mut self, file: FileId, sig: &syn::Signature) {
        let span = Span::of_node(file, &sig.ident);
        self.check_generics(file, &sig.generics, true);
        if sig.asyncness.is_some() {
            self.diags
                .error(codes::ASYNC, span, "`async fn` is not supported");
        }
        if sig.unsafety.is_some() {
            self.diags
                .error(codes::UNSAFE, span, "`unsafe fn` is not supported");
        }
        if sig.variadic.is_some() || sig.abi.is_some() {
            self.diags.error(
                codes::UNSAFE,
                span,
                "foreign function ABIs are not supported",
            );
        }
    }
}

/// `MacroTable` access for expression-level expansion in later phases.
impl Crate {
    /// Collect every `macro_rules!` definition in the tree.
    pub fn macro_table(&self) -> macros::MacroTable {
        let mut table = macros::MacroTable::default();
        for def in &self.defs {
            if let ItemNode::Macro(m) = &def.node
                && let Ok(parsed) = macros::MacroDef::parse(def.name.clone(), &m.mac.tokens)
            {
                table.insert(parsed);
            }
        }
        table
    }
}

fn lang_attr(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|a| {
        if !a.path().is_ident("lang") {
            return None;
        }
        let syn::Meta::NameValue(nv) = &a.meta else {
            return None;
        };
        match &nv.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => Some(s.value()),
            _ => None,
        }
    })
}

fn fn_attrs(attrs: &[Attribute], sig: &syn::Signature) -> DefAttrs {
    DefAttrs {
        model: false,
        preview: has_attr(attrs, "preview"),
        intrinsic: has_attr(attrs, "intrinsic"),
        lang: lang_attr(attrs),
        is_const_fn: sig.constness.is_some(),
        ..Default::default()
    }
}

fn flatten_use(
    tree: &UseTree,
    prefix: &mut Vec<String>,
    out: &mut Vec<(Vec<String>, Option<String>, bool)>,
) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.unraw().to_string());
            flatten_use(&p.tree, prefix, out);
            prefix.pop();
        }
        UseTree::Name(n) => {
            let name = n.ident.unraw().to_string();
            if name == "self" {
                let alias = prefix.last().cloned();
                out.push((prefix.clone(), alias, false));
            } else {
                let mut path = prefix.clone();
                path.push(name.clone());
                out.push((path, Some(name), false));
            }
        }
        UseTree::Rename(r) => {
            let mut path = prefix.clone();
            let name = r.ident.unraw().to_string();
            if name != "self" {
                path.push(name);
            }
            out.push((path, Some(r.rename.to_string()), false));
        }
        UseTree::Glob(_) => out.push((prefix.clone(), None, true)),
        UseTree::Group(g) => {
            for item in &g.items {
                flatten_use(item, prefix, out);
            }
        }
    }
}

/// Span helper used by phases holding a syntax node and its file.
pub fn span_of(file: FileId, node: &impl Spanned) -> Span {
    Span::of_node(file, node)
}

/// A generic associated type (`type Item<T>;`, `type Iter<'a>;`) is outside
/// the dynamic-module subset.
fn gat_error(name: &syn::Ident, span: Span) -> Diagnostic {
    Diagnostic::error(
        codes::GENERICS,
        span,
        format!("generic associated type `{name}` is not supported in dynamic modules"),
    )
    .note("associated types with their own generic or lifetime parameters are not part of the dynamic-module subset")
    .help(format!(
        "declare `type {name};` without parameters, or move the parameter onto the trait (`trait Tr<T> {{ type {name}; }}`)"
    ))
}

fn render_described_trait(
    tr: &mirui_schema::api::TraitDesc,
    type_paths: &BTreeMap<&'static str, String>,
) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(out, "pub trait {} {{", tr.name);
    for assoc in tr.assoc_types {
        let _ = writeln!(out, "    type {assoc};");
    }
    for m in tr.methods {
        let _ = write!(out, "    fn {}(", m.name);
        let mut first = true;
        match m.receiver {
            mirui_schema::api::Receiver::None => {}
            mirui_schema::api::Receiver::Value => {
                out.push_str("self");
                first = false;
            }
            mirui_schema::api::Receiver::Ref => {
                out.push_str("&self");
                first = false;
            }
            mirui_schema::api::Receiver::RefMut => {
                out.push_str("&mut self");
                first = false;
            }
        }
        for param in m.params {
            if !first {
                out.push_str(", ");
            }
            first = false;
            let ty = render_trait_ty(&param.ty, tr.assoc_types, type_paths);
            let _ = write!(out, "{}: {ty}", param.name);
        }
        out.push(')');
        if m.ret != mirui_schema::api::TyRef::Unit {
            let ret = render_trait_ty(&m.ret, tr.assoc_types, type_paths);
            let _ = write!(out, " -> {ret}");
        }
        out.push_str(";\n");
    }
    out.push_str("}\n");
    out
}

fn render_trait_ty(
    ty: &mirui_schema::api::TyRef,
    assoc_types: &[&str],
    type_paths: &BTreeMap<&'static str, String>,
) -> String {
    use mirui_schema::api::TyRef;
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
        TyRef::Named(p) => {
            let base = type_paths
                .get(p.name)
                .cloned()
                .unwrap_or_else(|| format!("{}::{}", p.namespace, p.name));
            if p.args.is_empty() {
                base
            } else {
                let args: Vec<String> = p
                    .args
                    .iter()
                    .map(|a| render_trait_ty(a, assoc_types, type_paths))
                    .collect();
                format!("{base}<{}>", args.join(", "))
            }
        }
        TyRef::Option(t) => format!("Option<{}>", render_trait_ty(t, assoc_types, type_paths)),
        TyRef::Result(a, b) => format!(
            "Result<{}, {}>",
            render_trait_ty(a, assoc_types, type_paths),
            render_trait_ty(b, assoc_types, type_paths)
        ),
        TyRef::Tuple(ts) => {
            if ts.is_empty() {
                "()".into()
            } else if ts.len() == 1 {
                format!("({},)", render_trait_ty(&ts[0], assoc_types, type_paths))
            } else {
                let parts: Vec<String> = ts
                    .iter()
                    .map(|t| render_trait_ty(t, assoc_types, type_paths))
                    .collect();
                format!("({})", parts.join(", "))
            }
        }
        TyRef::Array(t, n) => format!("[{}; {n}]", render_trait_ty(t, assoc_types, type_paths)),
        TyRef::Slice(t) => format!("[{}]", render_trait_ty(t, assoc_types, type_paths)),
        TyRef::Ref(t) => format!("&{}", render_trait_ty(t, assoc_types, type_paths)),
        TyRef::RefMut(t) => format!("&mut {}", render_trait_ty(t, assoc_types, type_paths)),
        TyRef::Vec(t) => format!("Vec<{}>", render_trait_ty(t, assoc_types, type_paths)),
        TyRef::Generic(i) => assoc_types
            .get(usize::from(*i))
            .map(|name| format!("Self::{name}"))
            .unwrap_or_else(|| "()".into()),
        _ => "()".into(),
    }
}
