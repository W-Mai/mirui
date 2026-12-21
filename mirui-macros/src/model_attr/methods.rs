use super::returns_canonical_result;
use proc_macro2::TokenStream;
use quote::quote;
use syn::visit_mut::{self, VisitMut};
use syn::{FnArg, GenericParam, Generics, ImplItemFn, Pat, Path, Type, TypePath, parse_quote};

#[derive(Clone, Copy)]
pub(super) enum Facade {
    Registered,
    Owned,
}

pub(super) fn method(
    method: &ImplItemFn,
    raw: &TypePath,
    facade: Facade,
) -> syn::Result<TokenStream> {
    let mut signature = method.sig.clone();
    let Some(FnArg::Receiver(receiver)) = signature.inputs.first() else {
        return Err(syn::Error::new_spanned(
            &signature,
            "model forwarding requires a receiver",
        ));
    };
    let mutable = receiver.mutability.is_some();
    let mut argument_names = Vec::new();
    let mut lowering = LowerSelf { raw };
    for argument in signature.inputs.iter_mut().skip(1) {
        let FnArg::Typed(argument) = argument else {
            return Err(syn::Error::new_spanned(argument, "unexpected receiver"));
        };
        let Pat::Ident(binding) = &*argument.pat else {
            return Err(syn::Error::new_spanned(
                &argument.pat,
                "model method arguments must use names",
            ));
        };
        let name = binding.ident.clone();
        *argument.pat = parse_quote!(#name);
        argument_names.push(name);
        lowering.visit_type_mut(&mut argument.ty);
    }
    lowering.visit_generics_mut(&mut signature.generics);
    lowering.visit_return_type_mut(&mut signature.output);
    if matches!(facade, Facade::Registered) {
        signature.inputs[0] = parse_quote!(&self);
    }

    let generics = signature
        .generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) => Some(&parameter.ident),
            GenericParam::Const(parameter) => Some(&parameter.ident),
            GenericParam::Lifetime(_) => None,
        });
    let generic_arguments: Vec<_> = generics.collect();
    let turbofish = if generic_arguments.is_empty() {
        quote!()
    } else {
        quote!(::<#(#generic_arguments),*>)
    };
    let name = &signature.ident;
    let call = quote!(data.#name #turbofish (#(#argument_names),*));
    let protocol = match facade {
        Facade::Registered => quote!(::mirui::core::model::ModelHandle),
        Facade::Owned => quote!(::mirui::core::model::OwnedModel),
    };
    let invoke = if mutable && returns_canonical_result(&signature.output) {
        quote!(#protocol::try_update(self, |data| #call))
    } else if mutable {
        quote!(#protocol::update(self, |data| #call))
    } else {
        quote!(#protocol::read(self, |data| #call))
    };
    let attributes = &method.attrs;
    let visibility = &method.vis;
    Ok(quote! {
        #(#attributes)*
        #visibility #signature {
            #invoke
        }
    })
}

pub(super) fn lower_type(ty: &Type, raw: &TypePath) -> Type {
    let mut ty = ty.clone();
    LowerSelf { raw }.visit_type_mut(&mut ty);
    ty
}

pub(super) fn lower_generics(generics: &Generics, raw: &TypePath) -> Generics {
    let mut generics = generics.clone();
    LowerSelf { raw }.visit_generics_mut(&mut generics);
    generics
}

struct LowerSelf<'a> {
    raw: &'a TypePath,
}

impl VisitMut for LowerSelf<'_> {
    fn visit_type_path_mut(&mut self, ty: &mut TypePath) {
        visit_mut::visit_type_path_mut(self, ty);
        if ty.qself.is_some() || !starts_with_self(&ty.path) {
            return;
        }
        let raw = self.raw;
        if ty.path.segments.len() == 1 {
            *ty = raw.clone();
        } else {
            let suffix = suffix(&ty.path);
            *ty = parse_quote!(<#raw>::#suffix);
        }
    }

    fn visit_expr_path_mut(&mut self, expression: &mut syn::ExprPath) {
        visit_mut::visit_expr_path_mut(self, expression);
        if expression.qself.is_some() || !starts_with_self(&expression.path) {
            return;
        }
        let raw = self.raw;
        if expression.path.segments.len() == 1 {
            expression.path = raw.path.clone();
            for segment in &mut expression.path.segments {
                if let syn::PathArguments::AngleBracketed(arguments) = &mut segment.arguments {
                    arguments.colon2_token = Some(Default::default());
                }
            }
        } else {
            let suffix = suffix(&expression.path);
            let mut lowered: syn::ExprPath = parse_quote!(<#raw>::#suffix);
            lowered.attrs = core::mem::take(&mut expression.attrs);
            *expression = lowered;
        }
    }
}

fn starts_with_self(path: &Path) -> bool {
    path.leading_colon.is_none()
        && path
            .segments
            .first()
            .is_some_and(|segment| segment.ident == "Self")
}

fn suffix(path: &Path) -> Path {
    Path {
        leading_colon: None,
        segments: path.segments.iter().skip(1).cloned().collect(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model_attr/methods.rs"]
mod tests;
