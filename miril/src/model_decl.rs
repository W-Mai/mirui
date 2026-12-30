//! `#[model]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{
    Field, FnArg, ImplItemFn, ItemImpl, ItemStruct, LitStr, Meta, ReturnType, Type, TypePath,
    parse_quote,
};

mod keyword {
    syn::custom_keyword!(owned);
}

/// Arguments of `#[model]` on a struct.
pub struct ModelOptions {
    pub change: Option<syn::Type>,
    pub watches: Vec<(syn::Ident, syn::Expr)>,
    pub persistence: Option<PersistenceOptions>,
    pub export: bool,
    pub singleton: bool,
    pub inspect: bool,
    pub namespace: Option<String>,
}

pub fn parse_model_options(attr: TokenStream) -> syn::Result<ModelOptions> {
    let mut options = ModelOptions {
        change: None,
        watches: Vec::new(),
        persistence: None,
        export: false,
        singleton: false,
        inspect: false,
        namespace: None,
    };
    let metas = Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated.parse2(attr)?;
    for meta in metas {
        match meta {
            syn::Meta::Path(path) if path.is_ident("export") => {
                options.export = true;
            }
            meta if meta.path().is_ident("export") => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "`#[model(export)]` does not take arguments",
                ));
            }
            syn::Meta::Path(path) if path.is_ident("singleton") => {
                options.singleton = true;
            }
            meta if meta.path().is_ident("singleton") => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "`#[model(singleton)]` does not take arguments",
                ));
            }
            syn::Meta::Path(path) if path.is_ident("inspect") => {
                options.inspect = true;
            }
            meta if meta.path().is_ident("inspect") => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "`#[model(inspect)]` does not take arguments",
                ));
            }
            syn::Meta::NameValue(value) if value.path.is_ident("namespace") => {
                if options.namespace.is_some() {
                    return Err(syn::Error::new_spanned(
                        value,
                        "duplicate namespace declaration",
                    ));
                }
                let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(ns),
                    ..
                }) = value.value
                else {
                    return Err(syn::Error::new_spanned(
                        value.value,
                        "namespace expects a string literal",
                    ));
                };
                options.namespace = Some(ns.value());
            }
            meta if meta.path().is_ident("persistence") => {
                if options.persistence.is_some() {
                    return Err(syn::Error::new_spanned(
                        meta,
                        "duplicate persistence declaration",
                    ));
                }
                options.persistence = Some(PersistenceOptions::parse(meta)?);
            }
            syn::Meta::NameValue(value) if value.path.is_ident("change") => {
                if options.change.is_some() {
                    return Err(syn::Error::new_spanned(value, "duplicate change type"));
                }
                let syn::Expr::Path(path) = value.value else {
                    return Err(syn::Error::new_spanned(
                        value.value,
                        "change expects a type path",
                    ));
                };
                options.change = Some(parse_quote!(#path));
            }
            syn::Meta::List(list) if list.path.is_ident("watch") => {
                let entries = list
                    .parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)?;
                for entry in entries {
                    let syn::Meta::NameValue(value) = entry else {
                        return Err(syn::Error::new_spanned(
                            entry,
                            "watch expects name = mask entries",
                        ));
                    };
                    let Some(name) = value.path.get_ident() else {
                        return Err(syn::Error::new_spanned(
                            value.path,
                            "watch name must be an identifier",
                        ));
                    };
                    if options.watches.iter().any(|(existing, _)| existing == name) {
                        return Err(syn::Error::new_spanned(name, "duplicate watch name"));
                    }
                    options.watches.push((name.clone(), value.value));
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "expected change, watch, persistence, export, singleton, or inspect",
                ));
            }
        }
    }
    if options.change.is_none() && !options.watches.is_empty() {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "watch requires change = Type",
        ));
    }
    Ok(options)
}

pub struct PersistenceOptions {
    pub key: Option<LitStr>,
}

impl PersistenceOptions {
    pub fn parse(meta: Meta) -> syn::Result<Self> {
        let mut options = Self { key: None };
        match meta {
            Meta::Path(_) => {}
            Meta::List(list) => {
                for entry in
                    list.parse_args_with(Punctuated::<Meta, syn::Token![,]>::parse_terminated)?
                {
                    match entry {
                        Meta::NameValue(value) if value.path.is_ident("key") => {
                            if options.key.is_some() {
                                return Err(syn::Error::new_spanned(
                                    value,
                                    "duplicate persistence key",
                                ));
                            }
                            let syn::Expr::Lit(syn::ExprLit {
                                lit: syn::Lit::Str(key),
                                ..
                            }) = value.value
                            else {
                                return Err(syn::Error::new_spanned(
                                    value,
                                    "persistence key must be a string literal",
                                ));
                            };
                            if key.value().is_empty() {
                                return Err(syn::Error::new_spanned(
                                    key,
                                    "persistence key cannot be empty",
                                ));
                            }
                            options.key = Some(key);
                        }
                        other => {
                            return Err(syn::Error::new_spanned(other, "expected key = \"...\""));
                        }
                    }
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "expected persistence or persistence(key = \"...\")",
                ));
            }
        }
        Ok(options)
    }
}

struct OwnedRole(Type);

impl Parse for OwnedRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        input.parse::<keyword::owned>()?;
        Ok(Self(input.parse()?))
    }
}

/// The child type of a `model!(owned T)` field. Any other `model!` field role
/// is an error.
pub fn parse_owned_field(field: &Field) -> syn::Result<Option<Type>> {
    let Type::Macro(role) = &field.ty else {
        return Ok(None);
    };
    if !role
        .mac
        .path
        .segments
        .last()
        .is_some_and(|segment| segment.ident == "model")
    {
        return Ok(None);
    }
    let OwnedRole(ty) = syn::parse2(role.mac.tokens.clone())?;
    if field.ident.is_none() {
        return Err(syn::Error::new_spanned(
            field,
            "owned model fields require a name",
        ));
    }
    if field
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident("observe"))
    {
        return Err(syn::Error::new_spanned(
            field,
            "observe the owned model's values or derived methods",
        ));
    }
    Ok(Some(ty))
}

pub fn parse_persist_marker(field: &Field, persistence: bool) -> syn::Result<bool> {
    let mut found = false;
    for attr in field
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("persist"))
    {
        if !persistence {
            return Err(syn::Error::new_spanned(
                attr,
                "#[persist] requires #[model(persistence)]",
            ));
        }
        if found {
            return Err(syn::Error::new_spanned(attr, "duplicate #[persist] marker"));
        }
        if !matches!(attr.meta, Meta::Path(_)) {
            return Err(syn::Error::new_spanned(
                attr,
                "#[persist] takes no arguments",
            ));
        }
        found = true;
    }
    if found && field.ident.is_none() {
        return Err(syn::Error::new_spanned(
            field,
            "#[persist] requires a named field",
        ));
    }
    Ok(found)
}

/// Whether the field carries `#[export(skip)]`.
pub fn parse_export_marker(field: &Field) -> syn::Result<bool> {
    let mut skipped = false;
    for attr in &field.attrs {
        if !attr.path().is_ident("export") {
            continue;
        }
        match &attr.meta {
            Meta::List(list) if list.tokens.to_string().trim() == "skip" => {
                skipped = true;
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    attr,
                    "field-level `#[export(...)]` only supports `#[export(skip)]`",
                ));
            }
        }
    }
    Ok(skipped)
}

pub fn parse_observe_marker(field: &Field) -> syn::Result<bool> {
    let markers: Vec<_> = field
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("observe"))
        .collect();
    if markers.is_empty() {
        return Ok(false);
    }
    if markers.len() > 1 {
        return Err(syn::Error::new_spanned(
            field,
            "duplicate #[observe] marker",
        ));
    }
    if !matches!(markers[0].meta, Meta::Path(_)) {
        return Err(syn::Error::new_spanned(
            markers[0],
            "#[observe] does not take arguments",
        ));
    }
    if field.ident.is_none() {
        return Err(syn::Error::new_spanned(
            field,
            "#[observe] requires a named field",
        ));
    }
    Ok(true)
}

/// Apply every field rule in the order the native macro reports them.
pub fn validate_model_fields(item: &ItemStruct, options: &ModelOptions) -> syn::Result<()> {
    for field in &item.fields {
        parse_owned_field(field)?;
    }
    for field in &item.fields {
        parse_persist_marker(field, options.persistence.is_some())?;
    }
    for field in &item.fields {
        parse_export_marker(field)?;
        parse_observe_marker(field)?;
    }
    Ok(())
}

pub fn reject_model_impl_options(arguments: &TokenStream) -> syn::Result<()> {
    if arguments.is_empty() {
        return Ok(());
    }
    Err(syn::Error::new_spanned(
        arguments,
        "model impl takes no options",
    ))
}

/// The named type an inherent `#[model] impl` targets.
pub fn model_impl_target(item: &ItemImpl) -> syn::Result<&TypePath> {
    if item.trait_.is_some() {
        return Err(syn::Error::new_spanned(
            item,
            "#[model] only supports inherent impl blocks",
        ));
    }
    let Type::Path(self_type) = &*item.self_ty else {
        return Err(syn::Error::new_spanned(
            &item.self_ty,
            "model impl target must be a local named type",
        ));
    };
    if self_type.qself.is_some() || self_type.path.segments.is_empty() {
        return Err(syn::Error::new_spanned(
            &item.self_ty,
            "model impl target must use a named type path",
        ));
    }
    Ok(self_type)
}

/// How a method of a `#[model] impl` participates in the model.
pub enum ModelMethodRole {
    /// `#[model(local)]` and associated functions stay on the data type only.
    Local,
    Forwarded,
    Observed {
        value: Type,
    },
    /// An effect extractor returning `Option<event>` or an array of them.
    Effects {
        event: Type,
        single: bool,
    },
}

pub fn parse_model_method(method: &ImplItemFn) -> syn::Result<ModelMethodRole> {
    let local_markers: Vec<_> = method
        .attrs
        .iter()
        .filter(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|s| s.ident == "model")
        })
        .collect();
    let markers: Vec<_> = method
        .attrs
        .iter()
        .filter(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|s| s.ident == "observe")
        })
        .collect();
    let is_observed = !markers.is_empty();
    let effect_markers: Vec<_> = method
        .attrs
        .iter()
        .filter(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|s| s.ident == "effects")
        })
        .collect();
    let is_effect = !effect_markers.is_empty();
    if local_markers.len() > 1 {
        return Err(syn::Error::new_spanned(
            method,
            "duplicate #[model(local)] marker",
        ));
    }
    let is_local = if let Some(marker) = local_markers.first() {
        let valid = match &marker.meta {
                syn::Meta::List(list) => list
                    .parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
                    .map(|args| {
                        args.len() == 1
                            && matches!(args.first(), Some(syn::Meta::Path(path)) if path.is_ident("local"))
                    })
                    .unwrap_or(false),
                _ => false,
            };
        if !valid {
            return Err(syn::Error::new_spanned(
                marker,
                "model method markers must be written as #[model(local)]",
            ));
        }
        true
    } else {
        false
    };
    if is_local && (is_observed || is_effect) {
        return Err(syn::Error::new_spanned(
            method,
            "#[model(local)] cannot be combined with #[observe] or #[effects]",
        ));
    }
    if is_observed && is_effect {
        return Err(syn::Error::new_spanned(
            method,
            "a model method cannot be both observed and an effect extractor",
        ));
    }
    if effect_markers.len() > 1 {
        return Err(syn::Error::new_spanned(
            method,
            "duplicate #[effects] marker",
        ));
    }
    if is_effect && !matches!(effect_markers[0].meta, syn::Meta::Path(_)) {
        return Err(syn::Error::new_spanned(
            effect_markers[0],
            "#[effects] does not take arguments",
        ));
    }
    if markers.len() > 1 {
        return Err(syn::Error::new_spanned(
            method,
            "duplicate #[observe] marker",
        ));
    }
    if is_observed && !matches!(markers[0].meta, syn::Meta::Path(_)) {
        return Err(syn::Error::new_spanned(
            markers[0],
            "#[observe] does not take arguments",
        ));
    }
    if is_local {
        return Ok(ModelMethodRole::Local);
    }
    let Some(FnArg::Receiver(receiver)) = method.sig.inputs.first() else {
        if is_observed || is_effect {
            return Err(syn::Error::new_spanned(
                &method.sig,
                "observed methods require &self",
            ));
        }
        return Ok(ModelMethodRole::Local);
    };
    if method.sig.asyncness.is_some()
        || method.sig.unsafety.is_some()
        || method.sig.constness.is_some()
        || receiver.reference.is_none()
    {
        return Err(syn::Error::new(
            method.sig.span(),
            "model methods must be synchronous safe methods taking &self or &mut self",
        ));
    }
    if let ReturnType::Type(_, ty) = &method.sig.output
        && returns_reference(ty)
    {
        return Err(syn::Error::new_spanned(
            ty,
            "model methods cannot return references; return an owned value",
        ));
    }
    if is_observed {
        if receiver.mutability.is_some()
            || method.sig.inputs.len() != 1
            || !method.sig.generics.params.is_empty()
        {
            return Err(syn::Error::new_spanned(
                &method.sig,
                "observed methods require &self, no arguments, and no generics",
            ));
        }
        let ReturnType::Type(_, ty) = &method.sig.output else {
            return Err(syn::Error::new_spanned(
                &method.sig,
                "observed methods require a Clone + Eq return value",
            ));
        };
        return Ok(ModelMethodRole::Observed {
            value: (**ty).clone(),
        });
    }
    if is_effect {
        if receiver.mutability.is_none()
            || method.sig.inputs.len() != 1
            || !method.sig.generics.params.is_empty()
        {
            return Err(syn::Error::new_spanned(
                &method.sig,
                "effect extractors require &mut self, no arguments, and no generics",
            ));
        }
        let (event, single) = effect_item_type(&method.sig.output)?;
        return Ok(ModelMethodRole::Effects { event, single });
    }
    Ok(ModelMethodRole::Forwarded)
}

fn returns_reference(ty: &Type) -> bool {
    match ty {
        Type::Reference(_) => true,
        Type::Array(ty) => returns_reference(&ty.elem),
        Type::Group(ty) => returns_reference(&ty.elem),
        Type::Paren(ty) => returns_reference(&ty.elem),
        Type::Slice(ty) => returns_reference(&ty.elem),
        Type::Tuple(ty) => ty.elems.iter().any(returns_reference),
        Type::Path(ty) => ty
            .path
            .segments
            .iter()
            .any(|segment| match &segment.arguments {
                syn::PathArguments::AngleBracketed(args) => args.args.iter().any(|arg| match arg {
                    syn::GenericArgument::Type(ty) => returns_reference(ty),
                    _ => false,
                }),
                _ => false,
            }),
        _ => false,
    }
}

fn effect_item_type(output: &syn::ReturnType) -> syn::Result<(syn::Type, bool)> {
    let syn::ReturnType::Type(_, result) = output else {
        return Err(syn::Error::new_spanned(
            output,
            "#[effects] requires Option<Event> or [Option<Event>; N]",
        ));
    };
    let (element, single) = match &**result {
        syn::Type::Array(array) => (&*array.elem, false),
        element => (element, true),
    };
    let syn::Type::Path(option) = element else {
        return Err(syn::Error::new_spanned(
            element,
            "#[effects] requires Option<Event> or [Option<Event>; N]",
        ));
    };
    let Some(segment) = option.path.segments.last() else {
        return Err(syn::Error::new_spanned(
            option,
            "#[effects] requires Option<Event> or [Option<Event>; N]",
        ));
    };
    if segment.ident != "Option" {
        return Err(syn::Error::new_spanned(
            option,
            "#[effects] requires Option<Event> or [Option<Event>; N]",
        ));
    }
    let syn::PathArguments::AngleBracketed(args) = &segment.arguments else {
        return Err(syn::Error::new_spanned(option, "expected Option<Event>"));
    };
    let Some(syn::GenericArgument::Type(event)) = args.args.first() else {
        return Err(syn::Error::new_spanned(option, "expected Option<Event>"));
    };
    if args.args.len() != 1 {
        return Err(syn::Error::new_spanned(option, "expected Option<Event>"));
    }
    Ok((event.clone(), single))
}
