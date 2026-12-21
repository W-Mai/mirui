pub(crate) use miril::layout::{Axis, Dependency, LayoutValue, Source, preprocess};
use proc_macro2::{Ident, TokenStream};
use quote::quote;

pub(crate) trait LayoutValueCodegen {
    fn emit_apply(&mut self, property: &Ident, merged: &[Dependency]) -> syn::Result<TokenStream>;
}

impl LayoutValueCodegen for LayoutValue {
    fn emit_apply(&mut self, property: &Ident, merged: &[Dependency]) -> syn::Result<TokenStream> {
        let mut replacements = Vec::with_capacity(self.dependencies.len());
        let values = self
            .dependencies
            .iter()
            .map(|dependency| {
                let index = merged
                    .iter()
                    .position(|candidate| candidate.same_source(dependency))
                    .expect("merged dependency list contains every local dependency");
                let local = Ident::new(&format!("__layout_value_{index}"), dependency.span);
                replacements.push((dependency.binding_key(), local.clone()));
                quote! { let #local = __layout_values.get(#index); }
            })
            .collect::<Vec<_>>();

        self.rewrite_body(&replacements)?;

        let body = &self.body;
        Ok(quote! {
            #(#values)*
            #[allow(unused_braces)]
            let __layout_computed = #body;
            __layout_changed |= ::mirui::ui::property::apply_to_world::<::mirui::ui::property::prop::#property>(
                __layout_world,
                __layout_target,
                ::core::convert::Into::into(__layout_computed),
            ).changed();
        })
    }
}

pub(crate) trait DependencyCodegen {
    fn emit(&self) -> TokenStream;
}

impl DependencyCodegen for Dependency {
    fn emit(&self) -> TokenStream {
        let axis = match self.axis {
            Axis::Width => quote! { ::mirui::ui::LayoutAxis::Width },
            Axis::Height => quote! { ::mirui::ui::LayoutAxis::Height },
        };
        match &self.source {
            Source::Nearest => quote! { ::mirui::ui::LayoutDependency::container(#axis) },
            Source::Named(name) => quote! { ::mirui::ui::LayoutDependency::named(#name, #axis) },
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/layout_reactive.rs"]
mod tests;
