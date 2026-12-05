//! `#[derive(..)]` expansion into ordinary `impl` items, written in the
//! dynamic-module language itself so the rest of the pipeline treats derived
//! and hand-written impls the same way.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::{Attribute, Fields, Item};

use crate::diag::{Diagnostics, FileId, Span, codes};

pub enum Target<'a> {
    Struct(&'a syn::ItemStruct),
    Enum(&'a syn::ItemEnum),
}

pub const SUPPORTED: &[&str] = &[
    "Clone",
    "Copy",
    "PartialEq",
    "Eq",
    "PartialOrd",
    "Ord",
    "Default",
    "Debug",
    "Hash",
];

/// Names listed in `#[derive(..)]` attributes, with their spans.
pub fn derive_names(attrs: &[Attribute], file: FileId) -> Vec<(String, Span)> {
    derive_paths(attrs, file)
        .into_iter()
        .map(|(name, span, _)| (name, span))
        .collect()
}

/// [`derive_names`] with the token span of each name.
fn derive_paths(attrs: &[Attribute], file: FileId) -> Vec<(String, Span, proc_macro2::Span)> {
    let mut out = Vec::new();
    for attr in attrs {
        if !attr.path().is_ident("derive") {
            continue;
        }
        let _ = attr.parse_nested_meta(|meta| {
            if let Some(last) = meta.path.segments.last() {
                out.push((
                    last.ident.unraw().to_string(),
                    Span::of_node(file, &meta.path),
                    last.ident.span(),
                ));
            }
            Ok(())
        });
    }
    out
}

pub fn expand(
    attrs: &[Attribute],
    target: Target<'_>,
    file: FileId,
    diags: &mut Diagnostics,
) -> Vec<Item> {
    let generics = match &target {
        Target::Struct(s) => &s.generics,
        Target::Enum(e) => &e.generics,
    };
    let mut items = Vec::new();
    for (name, span, at) in derive_paths(attrs, file) {
        let tokens = match name.as_str() {
            "Clone" => Some(clone(&target)),
            "Copy" => Some(marker(&target, quote!(Copy))),
            "Eq" => Some(marker(&target, quote!(Eq))),
            "Hash" => Some(marker(&target, quote!(Hash))),
            "PartialEq" => Some(partial_eq(&target)),
            "PartialOrd" => Some(ord(&target, true)),
            "Ord" => Some(ord(&target, false)),
            "Default" => default(&target, file, diags),
            "Debug" => Some(debug(&target)),
            other => {
                diags.error(
                    codes::UNSUPPORTED_DERIVE,
                    span,
                    format!("`#[derive({other})]` is not supported in dynamic modules"),
                );
                None
            }
        };
        if let Some(tokens) = tokens {
            // Diagnostics inside the generated impl point at the derive.
            match syn::parse2::<Item>(respan(tokens, at)) {
                Ok(item) => items.push(with_generics(item, generics)),
                Err(err) => diags.error(
                    codes::MACRO_EXPANSION,
                    span,
                    format!("derive expansion failed: {err}"),
                ),
            }
        }
    }
    items
}

/// The derived impl of a generic type is generic over the same parameters:
/// `impl<T: Bound> Trait for Name<T>`.
fn with_generics(item: Item, generics: &syn::Generics) -> Item {
    let Item::Impl(mut imp) = item else {
        return item;
    };
    if generics.params.is_empty() {
        return Item::Impl(imp);
    }
    let mut params = generics.clone();
    // As rustc does: each type parameter must implement the derived trait.
    let bound: Option<syn::TypeParamBound> = imp
        .trait_
        .as_ref()
        .map(|(_, path, _)| syn::TypeParamBound::Trait(syn::parse_quote!(#path)));
    for p in params.params.iter_mut() {
        match p {
            syn::GenericParam::Type(t) => {
                t.eq_token = None;
                t.default = None;
                if let Some(b) = &bound {
                    t.colon_token.get_or_insert_with(Default::default);
                    t.bounds.push(b.clone());
                }
            }
            syn::GenericParam::Const(c) => {
                c.eq_token = None;
                c.default = None;
            }
            syn::GenericParam::Lifetime(_) => {}
        }
    }
    let (_, ty_generics, _) = generics.split_for_impl();
    if let syn::Type::Path(p) = imp.self_ty.as_mut()
        && let Some(last) = p.path.segments.last_mut()
        && let Ok(args) = syn::parse2::<syn::AngleBracketedGenericArguments>(quote!(#ty_generics))
    {
        last.arguments = syn::PathArguments::AngleBracketed(args);
    }
    imp.generics = params;
    Item::Impl(imp)
}

fn respan(tokens: TokenStream, span: proc_macro2::Span) -> TokenStream {
    tokens
        .into_iter()
        .map(|mut tt| {
            if let proc_macro2::TokenTree::Group(g) = &tt {
                let mut inner = proc_macro2::Group::new(g.delimiter(), respan(g.stream(), span));
                inner.set_span(span);
                tt = proc_macro2::TokenTree::Group(inner);
            } else {
                tt.set_span(span);
            }
            tt
        })
        .collect()
}

fn ident(target: &Target<'_>) -> Ident {
    match target {
        Target::Struct(s) => s.ident.clone(),
        Target::Enum(e) => e.ident.clone(),
    }
}

fn marker(target: &Target<'_>, tr: TokenStream) -> TokenStream {
    let name = ident(target);
    quote!(impl #tr for #name {})
}

/// Pattern binding every field of `fields` with names `prefix0`, `prefix1`, ...
fn fields_pattern(fields: &Fields, prefix: &str) -> (TokenStream, Vec<Ident>) {
    match fields {
        Fields::Unit => (quote!(), Vec::new()),
        Fields::Unnamed(u) => {
            let names: Vec<Ident> = (0..u.unnamed.len())
                .map(|i| format_ident!("{}{}", prefix, i))
                .collect();
            (quote!((#(#names),*)), names)
        }
        Fields::Named(n) => {
            let fields: Vec<&Ident> = n.named.iter().filter_map(|f| f.ident.as_ref()).collect();
            let names: Vec<Ident> = (0..fields.len())
                .map(|i| format_ident!("{}{}", prefix, i))
                .collect();
            (quote!({ #(#fields: #names),* }), names)
        }
    }
}

fn field_accessors(fields: &Fields) -> Vec<TokenStream> {
    match fields {
        Fields::Unit => Vec::new(),
        Fields::Unnamed(u) => (0..u.unnamed.len())
            .map(|i| {
                let idx = syn::Index::from(i);
                quote!(#idx)
            })
            .collect(),
        Fields::Named(n) => n
            .named
            .iter()
            .filter_map(|f| f.ident.as_ref())
            .map(|i| quote!(#i))
            .collect(),
    }
}

fn is_fieldless(e: &syn::ItemEnum) -> bool {
    e.variants.iter().all(|v| matches!(v.fields, Fields::Unit))
}

fn clone(target: &Target<'_>) -> TokenStream {
    let name = ident(target);
    let body = match target {
        Target::Struct(s) => {
            let acc = field_accessors(&s.fields);
            match &s.fields {
                Fields::Unit => quote!(#name),
                Fields::Unnamed(_) => quote!(#name(#(Clone::clone(&self.#acc)),*)),
                Fields::Named(_) => quote!(#name { #(#acc: Clone::clone(&self.#acc)),* }),
            }
        }
        Target::Enum(e) if is_fieldless(e) => quote!(*self),
        Target::Enum(e) => {
            let arms = e.variants.iter().map(|v| {
                let vname = &v.ident;
                let (pat, names) = fields_pattern(&v.fields, "a");
                let rebuilt = match &v.fields {
                    Fields::Unit => quote!(#name::#vname),
                    Fields::Unnamed(_) => quote!(#name::#vname(#(Clone::clone(#names)),*)),
                    Fields::Named(n) => {
                        let fields: Vec<&Ident> =
                            n.named.iter().filter_map(|f| f.ident.as_ref()).collect();
                        quote!(#name::#vname { #(#fields: Clone::clone(#names)),* })
                    }
                };
                quote!(#name::#vname #pat => #rebuilt,)
            });
            quote!(match self { #(#arms)* })
        }
    };
    quote!(impl Clone for #name { fn clone(&self) -> Self { #body } })
}

fn partial_eq(target: &Target<'_>) -> TokenStream {
    let name = ident(target);
    let body = match target {
        Target::Struct(s) => {
            let acc = field_accessors(&s.fields);
            if acc.is_empty() {
                quote!(true)
            } else {
                quote!(#(self.#acc == other.#acc)&&*)
            }
        }
        Target::Enum(e) if is_fieldless(e) => {
            quote!(__variant_index(self) == __variant_index(other))
        }
        Target::Enum(e) => {
            let arms = e.variants.iter().map(|v| {
                let vname = &v.ident;
                let (pa, na) = fields_pattern(&v.fields, "a");
                let (pb, nb) = fields_pattern(&v.fields, "b");
                let cmp = if na.is_empty() {
                    quote!(true)
                } else {
                    quote!(#(*#na == *#nb)&&*)
                };
                quote!((#name::#vname #pa, #name::#vname #pb) => #cmp,)
            });
            quote!(match (self, other) { #(#arms)* _ => false })
        }
    };
    quote!(impl PartialEq for #name { fn eq(&self, other: &Self) -> bool { #body } })
}

fn ord(target: &Target<'_>, partial: bool) -> TokenStream {
    let name = ident(target);
    let (method, cmp_method, ret, equal, wrap) = if partial {
        (
            quote!(partial_cmp),
            quote!(partial_cmp),
            quote!(Option<Ordering>),
            quote!(Some(Ordering::Equal)),
            quote!(Some),
        )
    } else {
        (
            quote!(cmp),
            quote!(cmp),
            quote!(Ordering),
            quote!(Ordering::Equal),
            quote!(),
        )
    };
    let chain = |lhs: Vec<TokenStream>, rhs: Vec<TokenStream>| {
        let steps = lhs.iter().zip(rhs.iter()).map(|(l, r)| {
            quote!(
                match #l.#cmp_method(#r) {
                    #equal => {}
                    c => return c,
                }
            )
        });
        quote!({ #(#steps)* #equal })
    };
    let body = match target {
        Target::Struct(s) => {
            let acc = field_accessors(&s.fields);
            chain(
                acc.iter().map(|a| quote!(self.#a)).collect(),
                acc.iter().map(|a| quote!(&other.#a)).collect(),
            )
        }
        Target::Enum(e) => {
            let arms = e.variants.iter().map(|v| {
                let vname = &v.ident;
                let (pa, na) = fields_pattern(&v.fields, "a");
                let (pb, nb) = fields_pattern(&v.fields, "b");
                let inner = chain(
                    na.iter().map(|n| quote!((*#n))).collect(),
                    nb.iter().map(|n| quote!(#n)).collect(),
                );
                quote!((#name::#vname #pa, #name::#vname #pb) => #inner,)
            });
            quote!({
                let l = __variant_index(self);
                let r = __variant_index(other);
                if l != r {
                    return #wrap(l.cmp(&r));
                }
                match (self, other) { #(#arms)* _ => #equal }
            })
        }
    };
    let tr = if partial {
        quote!(PartialOrd)
    } else {
        quote!(Ord)
    };
    quote!(impl #tr for #name { fn #method(&self, other: &Self) -> #ret #body })
}

fn default(target: &Target<'_>, file: FileId, diags: &mut Diagnostics) -> Option<TokenStream> {
    let name = ident(target);
    let build = |path: TokenStream, fields: &Fields| match fields {
        Fields::Unit => path,
        Fields::Unnamed(u) => {
            let d = (0..u.unnamed.len()).map(|_| quote!(Default::default()));
            quote!(#path(#(#d),*))
        }
        Fields::Named(n) => {
            let f = n.named.iter().filter_map(|f| f.ident.as_ref());
            quote!(#path { #(#f: Default::default()),* })
        }
    };
    let body = match target {
        Target::Struct(s) => build(quote!(#name), &s.fields),
        Target::Enum(e) => {
            let Some(v) = e
                .variants
                .iter()
                .find(|v| v.attrs.iter().any(|a| a.path().is_ident("default")))
            else {
                diags.error(
                    codes::MACRO_EXPANSION,
                    Span::of_node(file, &e.ident),
                    "`#[derive(Default)]` on an enum needs one variant marked `#[default]`",
                );
                return None;
            };
            let vname = &v.ident;
            build(quote!(#name::#vname), &v.fields)
        }
    };
    Some(quote!(impl Default for #name { fn default() -> Self { #body } }))
}

fn debug(target: &Target<'_>) -> TokenStream {
    let name = ident(target);
    let write_fields = |label: String, fields: &Fields, values: Vec<TokenStream>| -> TokenStream {
        match fields {
            Fields::Unit => quote!(out.push_str(#label);),
            Fields::Unnamed(_) => {
                let open = format!("{label}(");
                let steps = values.iter().enumerate().map(|(i, v)| {
                    let sep = if i == 0 {
                        quote!()
                    } else {
                        quote!(out.push_str(", ");)
                    };
                    quote!(#sep let _ = write!(out, "{:?}", #v);)
                });
                quote!(out.push_str(#open); #(#steps)* out.push_str(")");)
            }
            Fields::Named(n) => {
                let open = format!("{label} {{ ");
                let steps = n
                    .named
                    .iter()
                    .filter_map(|f| f.ident.as_ref())
                    .zip(values.iter())
                    .enumerate()
                    .map(|(i, (f, v))| {
                        let key = if i == 0 {
                            format!("{f}: ")
                        } else {
                            format!(", {f}: ")
                        };
                        quote!(out.push_str(#key); let _ = write!(out, "{:?}", #v);)
                    });
                quote!(out.push_str(#open); #(#steps)* out.push_str(" }");)
            }
        }
    };
    let body = match target {
        Target::Struct(s) => {
            let values = field_accessors(&s.fields)
                .into_iter()
                .map(|a| quote!(&self.#a))
                .collect();
            write_fields(name.to_string(), &s.fields, values)
        }
        Target::Enum(e) => {
            let arms = e.variants.iter().map(|v| {
                let vname = &v.ident;
                let (pat, names) = fields_pattern(&v.fields, "a");
                let values = names.iter().map(|n| quote!(#n)).collect();
                let w = write_fields(vname.to_string(), &v.fields, values);
                quote!(#name::#vname #pat => { #w })
            });
            quote!(match self { #(#arms)* })
        }
    };
    quote!(impl Debug for #name { fn fmt_debug(&self, out: &mut String) { #body } })
}
