//! `#[cfg(..)]` on items, as rustc evaluates it for a build without
//! `--test`: an item whose predicate is false is removed before anything
//! else sees it. Only `test` has a known value (false); any other
//! predicate (`feature = ..`, `target_os = ..`) is unknown, and an item is
//! kept unless its predicate is false whatever the unknowns are.

use syn::punctuated::Punctuated;
use syn::visit_mut::{self, VisitMut};
use syn::{Attribute, Expr, Fields, ImplItem, Item, Meta, Stmt, TraitItem};

/// Remove the items, impl items, trait items, fields, variants, match arms
/// and statements of `file` that a build without `--test` does not compile.
pub fn strip(file: &mut syn::File) {
    Strip.visit_file_mut(file);
}

/// Remove all `#[preview(...)]` functions from `file` (used for `--strip-previews` production builds).
pub fn strip_previews(file: &mut syn::File) {
    StripPreviews.visit_file_mut(file);
}

struct StripPreviews;

impl VisitMut for StripPreviews {
    fn visit_file_mut(&mut self, file: &mut syn::File) {
        file.items.retain(|item| !is_preview_fn(item));
        visit_mut::visit_file_mut(self, file);
    }

    fn visit_item_mod_mut(&mut self, module: &mut syn::ItemMod) {
        if let Some((_, items)) = &mut module.content {
            items.retain(|item| !is_preview_fn(item));
        }
        visit_mut::visit_item_mod_mut(self, module);
    }
}

fn is_preview_fn(item: &Item) -> bool {
    matches!(
        item,
        Item::Fn(func) if func.attrs.iter().any(crate::preview_decl::is_preview_attr)
    )
}

struct Strip;

fn retain_punctuated<T, P: Default>(list: &mut Punctuated<T, P>, mut keep: impl FnMut(&T) -> bool) {
    let items: Vec<T> = core::mem::take(list)
        .into_iter()
        .filter(|item| keep(item))
        .collect();
    for item in items {
        list.push(item);
    }
}

fn strip_fields(fields: &mut Fields) {
    match fields {
        Fields::Named(named) => retain_punctuated(&mut named.named, |f| enabled(&f.attrs)),
        Fields::Unnamed(unnamed) => retain_punctuated(&mut unnamed.unnamed, |f| enabled(&f.attrs)),
        Fields::Unit => {}
    }
}

impl VisitMut for Strip {
    fn visit_file_mut(&mut self, file: &mut syn::File) {
        if !enabled(&file.attrs) {
            file.items.clear();
            return;
        }
        file.items.retain(|item| enabled(item_attrs(item)));
        visit_mut::visit_file_mut(self, file);
    }

    fn visit_item_mod_mut(&mut self, module: &mut syn::ItemMod) {
        if let Some((_, items)) = &mut module.content {
            items.retain(|item| enabled(item_attrs(item)));
        }
        visit_mut::visit_item_mod_mut(self, module);
    }

    fn visit_item_impl_mut(&mut self, item: &mut syn::ItemImpl) {
        item.items.retain(|item| enabled(impl_item_attrs(item)));
        visit_mut::visit_item_impl_mut(self, item);
    }

    fn visit_item_trait_mut(&mut self, item: &mut syn::ItemTrait) {
        item.items.retain(|item| enabled(trait_item_attrs(item)));
        visit_mut::visit_item_trait_mut(self, item);
    }

    fn visit_item_struct_mut(&mut self, item: &mut syn::ItemStruct) {
        strip_fields(&mut item.fields);
        visit_mut::visit_item_struct_mut(self, item);
    }

    fn visit_item_enum_mut(&mut self, item: &mut syn::ItemEnum) {
        retain_punctuated(&mut item.variants, |v| enabled(&v.attrs));
        for variant in &mut item.variants {
            strip_fields(&mut variant.fields);
        }
        visit_mut::visit_item_enum_mut(self, item);
    }

    fn visit_expr_match_mut(&mut self, expr: &mut syn::ExprMatch) {
        expr.arms.retain(|arm| enabled(&arm.attrs));
        visit_mut::visit_expr_match_mut(self, expr);
    }

    fn visit_block_mut(&mut self, block: &mut syn::Block) {
        block.stmts.retain(|stmt| match stmt {
            Stmt::Item(item) => enabled(item_attrs(item)),
            Stmt::Local(local) => enabled(&local.attrs),
            Stmt::Macro(mac) => enabled(&mac.attrs),
            Stmt::Expr(expr, _) => enabled(expr_attrs(expr)),
        });
        visit_mut::visit_block_mut(self, block);
    }
}

/// Whether every `#[cfg(..)]` of `attrs` may hold.
fn enabled(attrs: &[Attribute]) -> bool {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("cfg"))
        .all(|attr| match &attr.meta {
            Meta::List(list) => list
                .parse_args::<Meta>()
                .map_or(true, |meta| eval(&meta) != Some(false)),
            _ => true,
        })
}

/// The value of a cfg predicate: `Some` when it is known.
fn eval(meta: &Meta) -> Option<bool> {
    match meta {
        Meta::Path(path) if path.is_ident("test") => Some(false),
        Meta::List(list) => {
            let args = list
                .parse_args_with(
                    syn::punctuated::Punctuated::<Meta, syn::Token![,]>::parse_terminated,
                )
                .ok()?;
            let values: Vec<Option<bool>> = args.iter().map(eval).collect();
            if list.path.is_ident("not") {
                match values.as_slice() {
                    [value] => value.map(|v| !v),
                    _ => None,
                }
            } else if list.path.is_ident("all") {
                if values.contains(&Some(false)) {
                    Some(false)
                } else if values.iter().all(|v| *v == Some(true)) {
                    Some(true)
                } else {
                    None
                }
            } else if list.path.is_ident("any") {
                if values.contains(&Some(true)) {
                    Some(true)
                } else if values.iter().all(|v| *v == Some(false)) {
                    Some(false)
                } else {
                    None
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(i) => &i.attrs,
        ImplItem::Fn(i) => &i.attrs,
        ImplItem::Type(i) => &i.attrs,
        ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(i) => &i.attrs,
        TraitItem::Fn(i) => &i.attrs,
        TraitItem::Type(i) => &i.attrs,
        TraitItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Array(e) => &e.attrs,
        Expr::Assign(e) => &e.attrs,
        Expr::Async(e) => &e.attrs,
        Expr::Await(e) => &e.attrs,
        Expr::Binary(e) => &e.attrs,
        Expr::Block(e) => &e.attrs,
        Expr::Break(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::Cast(e) => &e.attrs,
        Expr::Closure(e) => &e.attrs,
        Expr::Const(e) => &e.attrs,
        Expr::Continue(e) => &e.attrs,
        Expr::Field(e) => &e.attrs,
        Expr::ForLoop(e) => &e.attrs,
        Expr::Group(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Index(e) => &e.attrs,
        Expr::Infer(e) => &e.attrs,
        Expr::Let(e) => &e.attrs,
        Expr::Lit(e) => &e.attrs,
        Expr::Loop(e) => &e.attrs,
        Expr::Macro(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::MethodCall(e) => &e.attrs,
        Expr::Paren(e) => &e.attrs,
        Expr::Path(e) => &e.attrs,
        Expr::Range(e) => &e.attrs,
        Expr::RawAddr(e) => &e.attrs,
        Expr::Reference(e) => &e.attrs,
        Expr::Repeat(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        Expr::Struct(e) => &e.attrs,
        Expr::Try(e) => &e.attrs,
        Expr::TryBlock(e) => &e.attrs,
        Expr::Tuple(e) => &e.attrs,
        Expr::Unary(e) => &e.attrs,
        Expr::Unsafe(e) => &e.attrs,
        Expr::While(e) => &e.attrs,
        Expr::Yield(e) => &e.attrs,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(source: &str) -> String {
        let mut file = syn::parse_file(source).expect("parses");
        strip(&mut file);
        let names: Vec<String> = file
            .items
            .iter()
            .map(|item| match item {
                Item::Fn(f) => f.sig.ident.to_string(),
                Item::Mod(m) => m.ident.to_string(),
                Item::Impl(i) => format!("impl[{}]", i.items.len()),
                _ => "?".into(),
            })
            .collect();
        names.join(" ")
    }

    #[test]
    fn test_only_items_are_removed() {
        assert_eq!(
            kept(
                "fn a() {}
                 #[cfg(test)] mod tests {}
                 #[cfg(not(test))] fn b() {}
                 #[cfg(all(test, feature = \"x\"))] fn c() {}
                 #[cfg(any(test, feature = \"x\"))] fn d() {}
                 #[cfg(feature = \"x\")] fn e() {}
                 impl S { #[cfg(test)] fn t() {} fn u() {} }"
            ),
            "a b d e impl[1]"
        );
    }

    #[test]
    fn nested_and_block_items_are_removed() {
        let mut file =
            syn::parse_file("mod m { #[cfg(test)] fn t() {} fn u() { #[cfg(test)] fn v() {} } }")
                .expect("parses");
        strip(&mut file);
        let text = quote::quote!(#file).to_string();
        assert!(!text.contains("fn t") && !text.contains("fn v"), "{text}");
        assert!(text.contains("fn u"), "{text}");
    }

    #[test]
    fn inner_file_attr_statements_fields_variants_and_arms_are_removed() {
        let mut whole = syn::parse_file("#![cfg(test)]\nfn only_in_tests() {}").expect("parses");
        strip(&mut whole);
        assert!(whole.items.is_empty());

        let mut file = syn::parse_file(
            "struct S { a: i32, #[cfg(test)] b: App }
             enum E { A, #[cfg(test)] B(World) }
             fn f(e: E) -> i32 {
                 #[cfg(test)]
                 assert_eq!(1, 2);
                 #[cfg(test)]
                 { host_only(); }
                 match e {
                     E::A => 1,
                     #[cfg(test)]
                     E::B(_) => 2,
                 }
             }",
        )
        .expect("parses");
        strip(&mut file);
        let text = quote::quote!(#file).to_string();
        assert!(!text.contains("App"), "{text}");
        assert!(!text.contains("World"), "{text}");
        assert!(!text.contains("assert_eq"), "{text}");
        assert!(!text.contains("host_only"), "{text}");
        assert!(!text.contains("E :: B"), "{text}");
        assert!(text.contains("E :: A => 1"), "{text}");
    }
}
