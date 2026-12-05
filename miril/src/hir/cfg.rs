//! `#[cfg(..)]` on items, as rustc evaluates it for a build without
//! `--test`: an item whose predicate is false is removed before anything
//! else sees it. Only `test` has a known value (false); any other
//! predicate (`feature = ..`, `target_os = ..`) is unknown, and an item is
//! kept unless its predicate is false whatever the unknowns are.

use syn::visit_mut::{self, VisitMut};
use syn::{Attribute, ImplItem, Item, Meta, Stmt, TraitItem};

/// Remove the items, impl items, trait items and statement items of `file`
/// that a build without `--test` does not compile.
pub(super) fn strip(file: &mut syn::File) {
    Strip.visit_file_mut(file);
}

struct Strip;

impl VisitMut for Strip {
    fn visit_file_mut(&mut self, file: &mut syn::File) {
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

    fn visit_block_mut(&mut self, block: &mut syn::Block) {
        block.stmts.retain(|stmt| match stmt {
            Stmt::Item(item) => enabled(item_attrs(item)),
            Stmt::Local(local) => enabled(&local.attrs),
            _ => true,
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
}
