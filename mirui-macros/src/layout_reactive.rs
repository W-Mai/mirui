pub(crate) use miril::layout::{Axis, Dependency, LayoutValue, Source, preprocess};
use proc_macro2::{Ident, TokenStream};
use quote::quote;

pub(crate) trait LayoutValueCodegen {
    fn emit_apply(&mut self, property: &Ident, merged: &[Dependency]) -> syn::Result<TokenStream>;
    fn emit_apply_style(
        &mut self,
        widget: &TokenStream,
        explicit: &TokenStream,
        merged: &[Dependency],
    ) -> syn::Result<TokenStream>;
    fn emit_apply_class(&mut self, merged: &[Dependency]) -> syn::Result<TokenStream>;
}

fn prepare_layout_body<'a>(
    layout: &'a mut LayoutValue,
    merged: &[Dependency],
) -> syn::Result<(Vec<TokenStream>, &'a syn::Block)> {
    let mut replacements = Vec::with_capacity(layout.dependencies.len());
    let values = layout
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

    layout.rewrite_body(&replacements)?;
    Ok((values, &layout.body))
}

impl LayoutValueCodegen for LayoutValue {
    fn emit_apply(&mut self, property: &Ident, merged: &[Dependency]) -> syn::Result<TokenStream> {
        let (values, body) = prepare_layout_body(self, merged)?;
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

    fn emit_apply_style(
        &mut self,
        widget: &TokenStream,
        explicit: &TokenStream,
        merged: &[Dependency],
    ) -> syn::Result<TokenStream> {
        let (values, body) = prepare_layout_body(self, merged)?;
        Ok(quote! {
            #(#values)*
            #[allow(unused_braces)]
            let __layout_computed = #body;
            __layout_changed |= ::mirui::ui::style::apply_responsive_style::<#widget, _>(
                __layout_world,
                __layout_target,
                __layout_computed,
                #explicit,
            );
        })
    }

    fn emit_apply_class(&mut self, merged: &[Dependency]) -> syn::Result<TokenStream> {
        let (values, body) = prepare_layout_body(self, merged)?;
        Ok(quote! {
            #(#values)*
            #[allow(unused_braces)]
            let __layout_computed = #body;
            __layout_changed |= ::mirui::ui::style::ClassValue::replace_in_changed(
                __layout_computed,
                __layout_world,
                __layout_target,
            );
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
            Source::SelfNode => quote! { ::mirui::ui::LayoutDependency::self_node(#axis) },
            Source::Parent => quote! { ::mirui::ui::LayoutDependency::parent(#axis) },
            Source::Named(name) => quote! { ::mirui::ui::LayoutDependency::named(#name, #axis) },
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/layout_reactive.rs"]
mod tests;
