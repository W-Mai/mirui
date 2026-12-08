//! `#[model(change = C, watch(name = MASK, ..))]`: the predicate the VM
//! runs on the change a mutating method returns, written in the
//! dynamic-module language like derived impls.

use quote::quote;
use syn::{Attribute, Item, Meta};

use crate::model_decl::{ModelOptions, parse_model_options};

/// Name of the synthesized predicate, an associated function of the model.
pub const PREDICATE: &str = "__mirui_watch";

/// The options of a `#[model(..)]` attribute; `None` without one or when
/// they do not parse (the module lowerer reports that).
fn model_options(attrs: &[Attribute]) -> Option<ModelOptions> {
    let attr = attrs
        .iter()
        .find(|a| a.path().segments.last().is_some_and(|s| s.ident == "model"))?;
    let tokens = match &attr.meta {
        Meta::List(list) => list.tokens.clone(),
        _ => return None,
    };
    parse_model_options(tokens).ok()
}

/// The watch names of a `#[model]` struct, in declaration order.
pub fn watch_names(attrs: &[Attribute]) -> Vec<String> {
    model_options(attrs)
        .map(|o| o.watches.iter().map(|(name, _)| name.to_string()).collect())
        .unwrap_or_default()
}

/// For a struct with `change = C`: `impl S { fn __mirui_watch(change: C)
/// -> u32 }`, whose bit `i` is `change.contains(MASK_i)` for the `i`-th
/// watch.
pub fn expand(s: &syn::ItemStruct) -> Option<Item> {
    let options = model_options(&s.attrs)?;
    let change = options.change?;
    let name = &s.ident;
    let predicate = quote::format_ident!("{}", PREDICATE);
    let bits = options.watches.iter().enumerate().map(|(i, (_, mask))| {
        let i = i as u32;
        quote! {
            if change.contains(#mask) {
                bits |= 1u32 << #i;
            }
        }
    });
    if options.watches.is_empty() {
        return Some(syn::parse_quote! {
            impl #name {
                #[doc(hidden)]
                pub fn #predicate(_change: #change) -> u32 {
                    0
                }
            }
        });
    }
    Some(syn::parse_quote! {
        impl #name {
            #[doc(hidden)]
            pub fn #predicate(change: #change) -> u32 {
                let mut bits: u32 = 0;
                #(#bits)*
                bits
            }
        }
    })
}
