//! `#[mirui::module]` and `#[mirui::resource]` attribute macro expansions.

use mirui_schema::schema_abi_fingerprint;
use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Item, LitStr, Meta};

pub(crate) fn expand_module(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut item_mod: syn::ItemMod = syn::parse2(item).map_err(|_| {
        syn::Error::new(
            proc_macro2::Span::call_site(),
            "`#[mirui::module]` applies to `mod` declarations only",
        )
    })?;
    let name_str = item_mod.ident.to_string();
    let abi_fp = schema_abi_fingerprint();

    // Form B: `#[mirui::module("assets/face.mirx")] pub mod watch_face {}`
    // Uses an empty inline block so stable Rust never hits E0658 (#54727).
    if !attr.is_empty() {
        let path_lit: LitStr = syn::parse2(attr).map_err(|err| {
            syn::Error::new(
                err.span(),
                "`#[mirui::module(...)]` expects a relative `.mirx` path string literal",
            )
        })?;
        if let Some((_, items)) = &item_mod.content
            && !items.is_empty()
        {
            return Err(syn::Error::new_spanned(
                &item_mod,
                "`#[mirui::module(\"path.mirx\")]` requires an empty module body `mod name {}`",
            ));
        }
        let vis = &item_mod.vis;
        let ident = &item_mod.ident;
        let attrs = &item_mod.attrs;
        return Ok(quote! {
            #(#attrs)*
            #vis mod #ident {
                pub const MODULE_NAME: &str = #name_str;
                pub const MIRX_PATH: &str = #path_lit;
                pub const SCHEMA_ABI_FINGERPRINT: u64 = #abi_fp;
                pub const BYTES: &'static [u8] =
                    ::core::include_bytes!(::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/", #path_lit));
            }
        });
    }

    // Form A: `#[mirui::module] mod foo;` or `#[mirui::module] mod foo { ... }`
    // Uses Rust's built-in `file!()` rather than reading disk inside the proc-macro,
    // preserving Cargo incremental compilation.
    if let Some((_, items)) = &mut item_mod.content {
        let meta_items: syn::File = syn::parse_quote! {
            pub const __MIRUI_MODULE_NAME: &str = #name_str;
            pub const __MIRUI_MODULE_SOURCE_FILE: &str = ::core::file!();
            pub const __MIRUI_SCHEMA_ABI: u64 = #abi_fp;
        };
        items.extend(meta_items.items);
        Ok(quote! { #item_mod })
    } else {
        Ok(quote! { #item_mod })
    }
}

pub(crate) fn expand_resource(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut exported = false;
    if !attr.is_empty() {
        let metas = Punctuated::<Meta, syn::Token![,]>::parse_terminated.parse2(attr)?;
        for meta in metas {
            if meta.path().is_ident("export") {
                exported = true;
            } else {
                return Err(syn::Error::new_spanned(
                    meta,
                    "`#[mirui::resource]` only accepts `export`",
                ));
            }
        }
    }

    match syn::parse2::<Item>(item)? {
        Item::Struct(mut item_struct) => {
            let mut exported_fields: Vec<String> = Vec::new();
            for field in &mut item_struct.fields {
                let skipped = has_export_skip(&field.attrs);
                field.attrs.retain(|a| !a.path().is_ident("export"));
                if !skipped && let Some(ident) = &field.ident {
                    exported_fields.push(ident.to_string());
                }
            }
            let ident = &item_struct.ident;
            let name_str = ident.to_string();
            let (impl_generics, ty_generics, where_clause) = item_struct.generics.split_for_impl();
            let field_lits = exported_fields.iter();
            Ok(quote! {
                #item_struct

                impl #impl_generics #ident #ty_generics #where_clause {
                    pub const __MIRUI_EXPORTED_RESOURCE: bool = #exported;
                    pub const __MIRUI_EXPORT_NAME: &'static str = #name_str;
                    pub const __MIRUI_EXPORTED_FIELDS: &'static [&'static str] = &[#(#field_lits),*];
                }
            })
        }
        Item::Impl(mut item_impl) => {
            for impl_item in &mut item_impl.items {
                if let syn::ImplItem::Fn(method) = impl_item {
                    method.attrs.retain(|a| !a.path().is_ident("export"));
                }
            }
            Ok(quote! { #item_impl })
        }
        other => Err(syn::Error::new(
            other.span(),
            "`#[mirui::resource]` requires a struct or inherent impl",
        )),
    }
}

fn has_export_skip(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("export") {
            return false;
        }
        let Meta::List(list) = &attr.meta else {
            return false;
        };
        list.tokens.to_string().trim() == "skip"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirx_embedded_module_accepts_empty_inline_block_on_stable() {
        let out = expand_module(
            quote!("assets/watch_face.mirx"),
            quote!(
                pub mod watch_face {}
            ),
        )
        .expect("expand empty inline module");
        let rendered = out.to_string();
        assert!(rendered.contains("MODULE_NAME"));
        assert!(rendered.contains("\"watch_face\""));
        assert!(rendered.contains("MIRX_PATH"));
        assert!(rendered.contains("\"assets/watch_face.mirx\""));
        assert!(rendered.contains("include_bytes"));
    }

    #[test]
    fn mirx_embedded_module_rejects_non_empty_body() {
        let err = expand_module(
            quote!("assets/watch_face.mirx"),
            quote!(
                pub mod watch_face {
                    pub fn extra() {}
                }
            ),
        )
        .expect_err("non-empty body must be rejected");
        assert!(err.to_string().contains("empty module body"));
    }
}
