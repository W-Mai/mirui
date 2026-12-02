//! Normalized IR for `#[compose]` / `#[compose(export)]` functions and role parameters.

use syn::{Block, FnArg, Ident, ItemFn, Pat, ReturnType, Type};

#[derive(Clone)]
pub enum ComposeParamKind {
    Plain(Type),
    ModelRead(Type),
    ModelMut(Type),
    ModelOptional(Type),
    ResourceRead(Type),
    ResourceMut(Type),
    ResourceOptional(Type),
    Prop(Type),
}

#[derive(Clone)]
pub struct ComposeParamIr {
    pub name: Ident,
    pub kind: ComposeParamKind,
}

#[derive(Clone)]
pub struct ComposeFnIr {
    pub name: Ident,
    pub exported: bool,
    pub params: Vec<ComposeParamIr>,
    pub return_ty: ReturnType,
    pub body: Block,
}

fn parse_role_type(ty: &Type) -> syn::Result<ComposeParamKind> {
    let Type::Macro(mac) = ty else {
        return Ok(ComposeParamKind::Plain(ty.clone()));
    };
    let Some(ident) = mac.mac.path.get_ident() else {
        return Ok(ComposeParamKind::Plain(ty.clone()));
    };
    let name = ident.to_string();
    let tokens = mac.mac.tokens.clone();
    match name.as_str() {
        "model" => {
            let mut iter = tokens.into_iter().peekable();
            let mode = iter.peek().map(ToString::to_string);
            match mode.as_deref() {
                Some("mut") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ModelMut(inner))
                }
                Some("optional") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ModelOptional(inner))
                }
                _ => {
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ModelRead(inner))
                }
            }
        }
        "res" => {
            let mut iter = tokens.into_iter().peekable();
            let mode = iter.peek().map(ToString::to_string);
            match mode.as_deref() {
                Some("mut") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ResourceMut(inner))
                }
                Some("optional") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ResourceOptional(inner))
                }
                _ => {
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ResourceRead(inner))
                }
            }
        }
        "prop" => {
            let inner: Type = syn::parse2(tokens)?;
            Ok(ComposeParamKind::Prop(inner))
        }
        _ => Ok(ComposeParamKind::Plain(ty.clone())),
    }
}

pub fn parse_compose_fn(item: &ItemFn, exported: bool) -> syn::Result<ComposeFnIr> {
    let mut params = Vec::with_capacity(item.sig.inputs.len());
    for arg in &item.sig.inputs {
        let FnArg::Typed(pat_ty) = arg else {
            return Err(syn::Error::new_spanned(
                arg,
                "`#[compose]` functions cannot take `self`",
            ));
        };
        let Pat::Ident(pat_ident) = pat_ty.pat.as_ref() else {
            return Err(syn::Error::new_spanned(
                &pat_ty.pat,
                "`#[compose]` parameters must be simple identifiers",
            ));
        };
        params.push(ComposeParamIr {
            name: pat_ident.ident.clone(),
            kind: parse_role_type(&pat_ty.ty)?,
        });
    }
    Ok(ComposeFnIr {
        name: item.sig.ident.clone(),
        exported,
        params,
        return_ty: item.sig.output.clone(),
        body: (*item.block).clone(),
    })
}
