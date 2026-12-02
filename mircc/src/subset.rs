//! V1 Rust subset denylist checker.
//!
//! Rejects constructs that cannot execute inside the `mirvm` sandbox (`unsafe`,
//! raw pointers, FFI, custom traits, `async`/`await`, `macro_rules!`, `static`,
//! `union`, `dyn`/`impl Trait`, bare `fn` pointers, generics, direct `ecs::World`
//! access, custom `#[view]` renderers) with actionable diagnostics pointing to
//! `#[model(export)]` / `#[resource(export)]`.

use syn::visit::{self, Visit};
use syn::{
    Attribute, ExprAsync, ExprAwait, ExprClosure, ExprUnsafe, File, Generics, ItemForeignMod,
    ItemImpl, ItemMacro, ItemStatic, ItemTrait, ItemUnion, ItemUse, Path, Signature, TypeBareFn,
    TypeImplTrait, TypePtr, TypeTraitObject, UseTree,
};

use crate::error::CompileError;

pub fn check_file_subset(file_name: &str, file: &File) -> Result<(), CompileError> {
    let mut visitor = SubsetVisitor {
        file_name,
        error: None,
    };
    visitor.visit_file(file);
    match visitor.error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

struct SubsetVisitor<'a> {
    file_name: &'a str,
    error: Option<CompileError>,
}

impl<'a> SubsetVisitor<'a> {
    fn deny(&mut self, feature: &'static str, guidance: &'static str) {
        if self.error.is_none() {
            self.error = Some(CompileError::Denylist {
                file: self.file_name.to_string(),
                feature,
                guidance,
            });
        }
    }

    fn check_attrs(&mut self, attrs: &[Attribute]) {
        for attr in attrs {
            if attr
                .path()
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "view")
            {
                self.deny(
                    "#[view]",
                    "custom pixel renderers must stay in native Rust and be registered as host widgets",
                );
            }
        }
    }

    fn check_use_tree(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(p) => {
                prefix.push(p.ident.to_string());
                self.check_use_tree(&p.tree, prefix);
                prefix.pop();
            }
            UseTree::Name(n) => {
                let seg = n.ident.to_string();
                if seg == "World" && prefix.iter().any(|p| p == "ecs") {
                    self.deny(
                        "ecs::World",
                        "dynamic modules cannot import or access ecs::World directly; use #[model] and #[compose]",
                    );
                }
            }
            UseTree::Rename(r) => {
                let seg = r.ident.to_string();
                if seg == "World" && prefix.iter().any(|p| p == "ecs") {
                    self.deny(
                        "ecs::World",
                        "dynamic modules cannot import or access ecs::World directly; use #[model] and #[compose]",
                    );
                }
            }
            UseTree::Group(g) => {
                for item in &g.items {
                    self.check_use_tree(item, prefix);
                }
            }
            UseTree::Glob(_) => {
                if prefix.last().is_some_and(|p| p == "ecs") {
                    self.deny(
                        "ecs::*",
                        "dynamic modules cannot glob-import mirui::ecs; use #[model] and #[compose]",
                    );
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for SubsetVisitor<'_> {
    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        self.check_attrs(std::slice::from_ref(attr));
        visit::visit_attribute(self, attr);
    }

    fn visit_expr_unsafe(&mut self, node: &'ast ExprUnsafe) {
        self.deny(
            "unsafe block",
            "move unsafe code into host Rust and expose safe methods via #[model(export)] or #[resource(export)]",
        );
        let _ = node;
    }

    fn visit_type_ptr(&mut self, node: &'ast TypePtr) {
        self.deny(
            "raw pointer",
            "raw pointers are disallowed in dynamic modules; bridge native handles via #[resource(export)]",
        );
        let _ = node;
    }

    fn visit_type_bare_fn(&mut self, node: &'ast TypeBareFn) {
        self.deny(
            "bare fn pointer",
            "function pointers are outside the V1 dynamic subset; use concrete functions or host bridges",
        );
        let _ = node;
    }

    fn visit_type_trait_object(&mut self, node: &'ast TypeTraitObject) {
        self.deny(
            "dyn Trait object",
            "trait objects are outside the V1 dynamic subset; use concrete enums or host bridges",
        );
        let _ = node;
    }

    fn visit_type_impl_trait(&mut self, node: &'ast TypeImplTrait) {
        self.deny(
            "impl Trait type",
            "impl Trait types are outside the V1 dynamic subset; use concrete types",
        );
        let _ = node;
    }

    fn visit_item_foreign_mod(&mut self, node: &'ast ItemForeignMod) {
        self.deny(
            "extern FFI block",
            "FFI declarations must live in native host Rust",
        );
        let _ = node;
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        self.deny(
            "static item",
            "global statics are disallowed in sandboxed modules (breaks multi-App isolation); use `const` or `#[model]`",
        );
        let _ = node;
    }

    fn visit_item_union(&mut self, node: &'ast ItemUnion) {
        self.deny(
            "union item",
            "unions require unsafe field access and are outside the V1 dynamic subset",
        );
        let _ = node;
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        let mut prefix = Vec::new();
        self.check_use_tree(&node.tree, &mut prefix);
        visit::visit_item_use(self, node);
    }

    fn visit_signature(&mut self, sig: &'ast Signature) {
        if sig.unsafety.is_some() {
            self.deny(
                "unsafe fn",
                "move unsafe functions to native host Rust and expose a safe #[resource(export)]",
            );
            return;
        }
        if sig.asyncness.is_some() {
            self.deny(
                "async fn",
                "async execution belongs on the host; push results into a #[model(export)]",
            );
            return;
        }
        if sig.abi.is_some() {
            self.deny(
                "extern ABI function",
                "extern ABI functions must live in native host Rust",
            );
            return;
        }
        visit::visit_signature(self, sig);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if node.asyncness.is_some() {
            self.deny(
                "async closure",
                "async execution belongs on the host; push results into a #[model(export)]",
            );
            return;
        }
        visit::visit_expr_closure(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if node.unsafety.is_some() {
            self.deny("unsafe impl", "unsafe impl blocks must live in host Rust");
            return;
        }
        if node.trait_.is_some() {
            // Allow `impl Default for T` only; reject arbitrary trait impls.
            let is_default = node
                .trait_
                .as_ref()
                .and_then(|(_, path, _)| path.segments.last())
                .is_some_and(|seg| seg.ident == "Default");
            if !is_default {
                self.deny(
                    "trait impl",
                    "custom trait implementations are outside the V1 dynamic subset; keep them on the host",
                );
                return;
            }
        }
        visit::visit_item_impl(self, node);
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        self.deny(
            "trait definition",
            "custom traits are outside the V1 dynamic subset; use concrete structs/enums or host exports",
        );
        let _ = node;
    }

    fn visit_item_macro(&mut self, node: &'ast ItemMacro) {
        if node.mac.path.is_ident("macro_rules") {
            self.deny(
                "macro_rules! definition",
                "custom macro definitions are disallowed inside dynamic modules",
            );
            return;
        }
        visit::visit_item_macro(self, node);
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.deny(
            "async block",
            "async blocks must run on the host and update a #[model(export)]",
        );
        let _ = node;
    }

    fn visit_expr_await(&mut self, node: &'ast ExprAwait) {
        self.deny(
            ".await expression",
            "await expressions must run on the host",
        );
        let _ = node;
    }

    fn visit_generics(&mut self, node: &'ast Generics) {
        if node.lifetimes().next().is_some() {
            self.deny(
                "explicit lifetime parameter",
                "dynamic module types must be self-contained values without borrowed lifetimes",
            );
            return;
        }
        if node.type_params().next().is_some() {
            self.deny(
                "generic type parameter",
                "generic type parameters are outside the V1 dynamic subset; use concrete types",
            );
            return;
        }
        if node.const_params().next().is_some() {
            self.deny(
                "const generic parameter",
                "const generic parameters are outside the V1 dynamic subset",
            );
            return;
        }
        if node.where_clause.is_some() {
            self.deny(
                "where clause",
                "generic where bounds are outside the V1 dynamic subset",
            );
            return;
        }
        visit::visit_generics(self, node);
    }

    fn visit_path(&mut self, node: &'ast Path) {
        let segs: Vec<String> = node.segments.iter().map(|s| s.ident.to_string()).collect();
        if segs.windows(2).any(|w| w[0] == "ecs" && w[1] == "World") {
            self.deny(
                "ecs::World",
                "dynamic modules cannot access ecs::World directly; use #[model] and #[compose]",
            );
            return;
        }
        visit::visit_path(self, node);
    }
}
