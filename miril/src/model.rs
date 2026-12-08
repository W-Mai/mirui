//! Normalized IR for `#[model]` structs and inherent `impl` blocks.

use syn::{
    Attribute, Block, Fields, FnArg, Ident, ImplItem, ItemImpl, ItemStruct, Meta, ReturnType, Type,
};

#[derive(Clone)]
pub struct ModelFieldIr {
    pub name: Ident,
    pub ty: Type,
    pub observed: bool,
    pub persisted: bool,
    pub export_skipped: bool,
    pub owned_child_ty: Option<Type>,
    /// For `model!(owned ModelList<Item>)`, the element model type `Item`.
    pub owned_list_item_ty: Option<Type>,
    /// For `model!(owned ModelMap<K, Item>)`, the key and element model types `(K, Item)`.
    pub owned_map_ty: Option<(Type, Type)>,
    /// For `model!(owned ModelSet<K>)`, the key type `K`.
    pub owned_set_key_ty: Option<Type>,
}

#[derive(Clone)]
pub struct ModelStructIr {
    pub name: Ident,
    pub exported: bool,
    /// `#[model(persistence)]` or `persistence(key = "..")`.
    pub persistent: bool,
    /// The storage key; a persistent Model without one is saved only inside
    /// its owner's record.
    pub persistence_key: Option<String>,
    /// `change = C`: the type whose masks `watch(..)` tests.
    pub change: Option<Type>,
    /// `watch(name = MASK, ..)` in declaration order.
    pub watches: Vec<(Ident, syn::Expr)>,
    pub fields: Vec<ModelFieldIr>,
}

#[derive(Clone)]
pub struct ModelMethodParamIr {
    pub name: Ident,
    pub ty: Type,
}

#[derive(Clone)]
pub struct ModelMethodIr {
    pub name: Ident,
    pub mut_self: bool,
    pub is_effects: bool,
    pub params: Vec<ModelMethodParamIr>,
    pub return_ty: ReturnType,
    pub body: Block,
}

#[derive(Clone)]
pub struct ModelImplIr {
    pub self_ty: Type,
    pub methods: Vec<ModelMethodIr>,
}

pub fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs
        .iter()
        .any(|attr| attr.path().segments.last().is_some_and(|s| s.ident == name))
}

/// Whether `path` names the `model!` type macro (`model!`, `crate::model!`,
/// `mirui::model!`, etc.).
pub fn is_model_macro_path(path: &syn::Path) -> bool {
    path.segments.last().is_some_and(|s| s.ident == "model")
}

pub fn has_export_skip(attrs: &[Attribute]) -> bool {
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

fn parse_owned_child_type(ty: &Type) -> Option<Type> {
    let Type::Macro(mac) = ty else {
        return None;
    };
    if !is_model_macro_path(&mac.mac.path) {
        return None;
    }
    let tokens = mac.mac.tokens.clone();
    let mut iter = tokens.into_iter();
    let first = iter.next()?;
    if first.to_string() != "owned" {
        return None;
    }
    let rest: proc_macro2::TokenStream = iter.collect();
    syn::parse2::<Type>(rest).ok()
}

/// Extract `Item` from `ModelList<Item>` (with any module prefix).
pub fn parse_model_list_item_type(ty: &Type) -> Option<Type> {
    let ty = match ty {
        Type::Paren(p) => return parse_model_list_item_type(&p.elem),
        Type::Group(g) => return parse_model_list_item_type(&g.elem),
        other => other,
    };
    let Type::Path(tp) = ty else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let seg = tp.path.segments.last()?;
    if seg.ident != "ModelList" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    if args.args.len() != 1 {
        return None;
    }
    match args.args.first()? {
        syn::GenericArgument::Type(item) => Some(item.clone()),
        _ => None,
    }
}

/// Extract `(K, Item)` from `ModelMap<K, Item>` (with any module prefix).
pub fn parse_model_map_type(ty: &Type) -> Option<(Type, Type)> {
    let ty = match ty {
        Type::Paren(p) => return parse_model_map_type(&p.elem),
        Type::Group(g) => return parse_model_map_type(&g.elem),
        other => other,
    };
    let Type::Path(tp) = ty else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let seg = tp.path.segments.last()?;
    if seg.ident != "ModelMap" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    if args.args.len() != 2 {
        return None;
    }
    match (args.args.first()?, args.args.iter().nth(1)?) {
        (syn::GenericArgument::Type(key), syn::GenericArgument::Type(item)) => {
            Some((key.clone(), item.clone()))
        }
        _ => None,
    }
}

/// Extract `K` from `ModelSet<K>` (with any module prefix).
pub fn parse_model_set_key_type(ty: &Type) -> Option<Type> {
    let ty = match ty {
        Type::Paren(p) => return parse_model_set_key_type(&p.elem),
        Type::Group(g) => return parse_model_set_key_type(&g.elem),
        other => other,
    };
    let Type::Path(tp) = ty else {
        return None;
    };
    if tp.qself.is_some() {
        return None;
    }
    let seg = tp.path.segments.last()?;
    if seg.ident != "ModelSet" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    if args.args.len() != 1 {
        return None;
    }
    match args.args.first()? {
        syn::GenericArgument::Type(key) => Some(key.clone()),
        _ => None,
    }
}

pub fn parse_model_struct(
    item: &ItemStruct,
    options: &crate::model_decl::ModelOptions,
) -> syn::Result<ModelStructIr> {
    let Fields::Named(named) = &item.fields else {
        return Err(syn::Error::new_spanned(
            item,
            "`#[model]` requires a struct with named fields",
        ));
    };
    let mut fields = Vec::with_capacity(named.named.len());
    for field in &named.named {
        let name = field
            .ident
            .clone()
            .ok_or_else(|| syn::Error::new_spanned(field, "expected named field"))?;
        let owned = parse_owned_child_type(&field.ty);
        let (owned_child_ty, owned_list_item_ty, owned_map_ty, owned_set_key_ty) = match owned {
            Some(ty) => {
                if let Some(item) = parse_model_list_item_type(&ty) {
                    (None, Some(item), None, None)
                } else if let Some((key, item)) = parse_model_map_type(&ty) {
                    (None, None, Some((key, item)), None)
                } else if let Some(key) = parse_model_set_key_type(&ty) {
                    (None, None, None, Some(key))
                } else {
                    (Some(ty), None, None, None)
                }
            }
            None => (None, None, None, None),
        };
        fields.push(ModelFieldIr {
            name,
            ty: field.ty.clone(),
            observed: has_attr(&field.attrs, "observe"),
            persisted: has_attr(&field.attrs, "persist"),
            export_skipped: has_export_skip(&field.attrs),
            owned_child_ty,
            owned_list_item_ty,
            owned_map_ty,
            owned_set_key_ty,
        });
    }
    Ok(ModelStructIr {
        name: item.ident.clone(),
        exported: options.export,
        persistent: options.persistence.is_some(),
        persistence_key: options
            .persistence
            .as_ref()
            .and_then(|persistence| persistence.key.as_ref())
            .map(syn::LitStr::value),
        change: options.change.clone(),
        watches: options.watches.clone(),
        fields,
    })
}

pub fn parse_model_impl(item: &ItemImpl) -> syn::Result<ModelImplIr> {
    let mut methods = Vec::new();
    for impl_item in &item.items {
        let ImplItem::Fn(func) = impl_item else {
            continue;
        };
        let is_effects = has_attr(&func.attrs, "effects");
        let mut mut_self = false;
        let mut params = Vec::new();
        for arg in &func.sig.inputs {
            match arg {
                FnArg::Receiver(recv) => {
                    mut_self = recv.mutability.is_some();
                }
                FnArg::Typed(pat_ty) => {
                    let syn::Pat::Ident(pat_ident) = pat_ty.pat.as_ref() else {
                        return Err(syn::Error::new_spanned(
                            &pat_ty.pat,
                            "model method parameters must be simple identifiers",
                        ));
                    };
                    params.push(ModelMethodParamIr {
                        name: pat_ident.ident.clone(),
                        ty: (*pat_ty.ty).clone(),
                    });
                }
            }
        }
        methods.push(ModelMethodIr {
            name: func.sig.ident.clone(),
            mut_self,
            is_effects,
            params,
            return_ty: func.sig.output.clone(),
            body: func.block.clone(),
        });
    }
    Ok(ModelImplIr {
        self_ty: (*item.self_ty).clone(),
        methods,
    })
}
