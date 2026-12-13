//! Rust subset denylist checker.
//!
//! Rejects constructs that cannot execute inside the `mirvm` sandbox (`unsafe`,
//! raw pointers, FFI, `async`/`await`, `static`, `union`, `dyn Trait`, bare
//! `fn` pointers, direct `ecs::World` access, generic `#[model]` structs, and
//! explicit lifetime parameters on data declarations) with actionable
//! diagnostics pointing to `#[model(export)]` / `#[resource(export)]`.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    ExprAsync, ExprAwait, ExprClosure, ExprUnsafe, File, Generics, ItemEnum, ItemForeignMod,
    ItemImpl, ItemStatic, ItemStruct, ItemTrait, ItemType, ItemUnion, ItemUse, Path, Signature,
    TypeBareFn, TypePtr, TypeTraitObject, UseTree,
};

use crate::error::CompileError;

/// Check a parsed module `file` (after `#[cfg(test)]` stripping) against the
/// sandbox subset denylist.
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
    fn deny(&mut self, span: Span, feature: &'static str, guidance: &'static str) {
        if self.error.is_none() {
            let start = span.start();
            self.error = Some(CompileError::Denylist {
                file: self.file_name.to_owned(),
                line: start.line as u32,
                col: start.column as u32 + 1,
                feature,
                guidance,
            });
        }
    }

    fn deny_data_lifetimes(&mut self, generics: &Generics) {
        if generics.lifetimes().next().is_some() {
            self.deny(
                generics.params.span(),
                "explicit lifetime parameter",
                "dynamic module types must be self-contained values without borrowed lifetimes",
            );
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
                        tree.span(),
                        "ecs::World",
                        "dynamic modules cannot import or access ecs::World directly; use #[model] and #[compose]",
                    );
                }
            }
            UseTree::Rename(r) => {
                let seg = r.ident.to_string();
                if seg == "World" && prefix.iter().any(|p| p == "ecs") {
                    self.deny(
                        tree.span(),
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
                        tree.span(),
                        "ecs::*",
                        "dynamic modules cannot glob-import mirui::ecs; use #[model] and #[compose]",
                    );
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for SubsetVisitor<'_> {
    fn visit_expr_unsafe(&mut self, node: &'ast ExprUnsafe) {
        self.deny(
            node.span(),
            "unsafe block",
            "move unsafe code into host Rust and expose safe methods via #[model(export)] or #[resource(export)]",
        );
        let _ = node;
    }

    fn visit_type_ptr(&mut self, node: &'ast TypePtr) {
        self.deny(
            node.span(),
            "raw pointer",
            "raw pointers are disallowed in dynamic modules; bridge native handles via #[resource(export)]",
        );
        let _ = node;
    }

    fn visit_type_bare_fn(&mut self, node: &'ast TypeBareFn) {
        self.deny(
            node.span(),
            "bare fn pointer",
            "function pointers are outside the dynamic subset; use concrete functions or host bridges",
        );
        let _ = node;
    }

    fn visit_type_trait_object(&mut self, node: &'ast TypeTraitObject) {
        self.deny(
            node.span(),
            "dyn Trait object",
            "trait objects are outside the dynamic subset; use concrete enums or host bridges",
        );
        let _ = node;
    }

    fn visit_item_foreign_mod(&mut self, node: &'ast ItemForeignMod) {
        self.deny(
            node.span(),
            "extern FFI block",
            "FFI declarations must live in native host Rust",
        );
        let _ = node;
    }

    fn visit_item_static(&mut self, node: &'ast ItemStatic) {
        self.deny(
            node.span(),
            "static item",
            "global statics are disallowed in sandboxed modules (breaks multi-App isolation); use `const` or `#[model]`",
        );
        let _ = node;
    }

    fn visit_item_union(&mut self, node: &'ast ItemUnion) {
        self.deny(
            node.span(),
            "union item",
            "unions require unsafe field access and are outside the dynamic subset",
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
                sig.fn_token.span(),
                "unsafe fn",
                "move unsafe functions to native host Rust and expose a safe #[resource(export)]",
            );
            return;
        }
        if sig.asyncness.is_some() {
            self.deny(
                sig.fn_token.span(),
                "async fn",
                "async execution belongs on the host; push results into a #[model(export)]",
            );
            return;
        }
        if sig.abi.is_some() {
            self.deny(
                sig.fn_token.span(),
                "extern ABI function",
                "extern ABI functions must live in native host Rust",
            );
            return;
        }
        // Functions may be generic over types, consts, and lifetimes.
        visit::visit_signature(self, sig);
    }

    fn visit_expr_closure(&mut self, node: &'ast ExprClosure) {
        if node.asyncness.is_some() {
            self.deny(
                node.span(),
                "async closure",
                "async execution belongs on the host; push results into a #[model(export)]",
            );
            return;
        }
        visit::visit_expr_closure(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast ItemImpl) {
        if node.unsafety.is_some() {
            self.deny(
                node.span(),
                "unsafe impl",
                "unsafe impl blocks must live in host Rust",
            );
            return;
        }
        // Inherent and trait impls may declare lifetime/type/const parameters.
        visit::visit_item_impl(self, node);
    }

    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        let model = node
            .attrs
            .iter()
            .any(|a| a.path().segments.last().is_some_and(|s| s.ident == "model"));
        if model && !node.generics.params.is_empty() {
            self.deny(
                node.generics.params.span(),
                "generic model",
                "`#[model]` structs cannot be generic; give the model concrete field types",
            );
            return;
        }
        self.deny_data_lifetimes(&node.generics);
        visit::visit_item_struct(self, node);
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        self.deny_data_lifetimes(&node.generics);
        visit::visit_item_enum(self, node);
    }

    fn visit_item_type(&mut self, node: &'ast ItemType) {
        self.deny_data_lifetimes(&node.generics);
        visit::visit_item_type(self, node);
    }

    fn visit_item_trait(&mut self, node: &'ast ItemTrait) {
        if node.unsafety.is_some() {
            self.deny(
                node.span(),
                "unsafe trait",
                "unsafe traits must live in host Rust",
            );
            return;
        }
        visit::visit_item_trait(self, node);
    }

    fn visit_expr_async(&mut self, node: &'ast ExprAsync) {
        self.deny(
            node.span(),
            "async block",
            "async blocks must run on the host and update a #[model(export)]",
        );
        let _ = node;
    }

    fn visit_expr_await(&mut self, node: &'ast ExprAwait) {
        self.deny(
            node.span(),
            ".await expression",
            "await expressions must run on the host",
        );
        let _ = node;
    }

    fn visit_path(&mut self, node: &'ast Path) {
        let segs: Vec<String> = node.segments.iter().map(|s| s.ident.to_string()).collect();
        if segs.windows(2).any(|w| w[0] == "ecs" && w[1] == "World") {
            self.deny(
                node.span(),
                "ecs::World",
                "dynamic modules cannot access ecs::World directly; use #[model] and #[compose]",
            );
            return;
        }
        visit::visit_path(self, node);
    }
}
