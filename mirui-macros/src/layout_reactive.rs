pub(crate) use mirui_ir::layout::{
    Axis, Dependency, LayoutValue, Source, is_layout_placeholder, preprocess,
};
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
mod tests {
    use super::*;
    use proc_macro2::Span;
    use syn::Expr;

    fn parse(source: TokenStream) -> LayoutValue {
        let rewritten = preprocess(source).unwrap();
        let root: xrune::ds_node::DsRoot = syn::parse2(rewritten).unwrap();
        let mut found = None;
        struct Capture<'a>(&'a mut Option<LayoutValue>);
        impl xrune::ds_rune::DsRune for Capture<'_> {
            fn inscribe_root(&mut self, _: &Expr) {}
            fn inscribe_widget(
                &mut self,
                _: &Ident,
                attrs: &[xrune::ds_node::ds_attr::DsAttr],
                _: &[Expr],
                _: &[xrune::ds_node::ds_on::DsOn],
                _: &[xrune::ds_node::DsTreeRef],
            ) {
                *self.0 = LayoutValue::parse_expr(&attrs[0].value).unwrap();
            }
            fn inscribe_if(
                &mut self,
                _: &Expr,
                _: bool,
                _: &[xrune::ds_node::DsTreeRef],
                _: Option<&xrune::ds_node::DsTreeRef>,
            ) {
            }
            fn inscribe_iter(
                &mut self,
                _: &Expr,
                _: &Ident,
                _: bool,
                _: Option<&Expr>,
                _: &[xrune::ds_node::DsTreeRef],
            ) {
            }
            fn inscribe_niche(&mut self, _: &Ident, _: bool, _: &[xrune::ds_node::DsTreeRef]) {}
            fn inscribe_code_block(&mut self, _: &TokenStream) {}
            fn inscribe_match(
                &mut self,
                _: &Expr,
                _: bool,
                _: &[xrune::ds_node::ds_match::DsMatchArm],
            ) {
            }
            fn seal(self) -> TokenStream {
                TokenStream::new()
            }
        }
        xrune::ds_rune::decipher::decipher(&root.get_content(), &mut Capture(&mut found));
        found.unwrap()
    }

    #[test]
    fn preprocesses_single_nearest_dependency() {
        let value = parse(quote! { View (padding: @width { width / 24 }) });
        assert_eq!(value.dependencies.len(), 1);
        assert_eq!(value.dependencies[0].source, Source::Nearest);
        assert_eq!(value.dependencies[0].axis, Axis::Width);
    }

    #[test]
    fn parses_named_multi_source_dependencies_and_aliases() {
        let value = parse(quote! {
            View (padding: @(id(stage).width, height, id("other-stage").height as other_height) {
                stage.width + height + other_height
            })
        });
        assert_eq!(value.dependencies.len(), 3);
        assert_eq!(value.dependencies[0].source, Source::Named("stage".into()));
        assert_eq!(
            value.dependencies[2].alias.as_ref().unwrap(),
            "other_height"
        );
    }

    #[test]
    fn parses_alias_on_single_dependency() {
        let value = parse(quote! {
            View (width: @id(stage).width as stage_width { stage_width })
        });
        assert_eq!(value.dependencies[0].alias.as_ref().unwrap(), "stage_width");
    }

    #[test]
    fn parses_alias_on_single_nearest_dependency() {
        let value = parse(quote! { View (width: @width as available { available }) });
        assert_eq!(value.dependencies[0].alias.as_ref().unwrap(), "available");
    }

    #[test]
    fn string_id_requires_alias() {
        let rewritten = preprocess(quote! {
            View (width: @id("curve-stage").width { 12 })
        })
        .unwrap();
        let root: xrune::ds_node::DsRoot = syn::parse2(rewritten).unwrap();
        let attr = match root.get_content().borrow().get_node() {
            xrune::ds_node::node_enum::DsNode::Widget(widget) => {
                widget.get_attrs().attrs[0].value.clone()
            }
            _ => panic!("expected widget"),
        };
        let error = match LayoutValue::parse_expr(&attr) {
            Err(error) => error,
            Ok(_) => panic!("expected invalid string id dependency"),
        };
        assert!(error.to_string().contains("require an `as alias`"));
    }

    #[test]
    fn rejects_undeclared_layout_value_in_body() {
        let mut value = parse(quote! { View (padding: @width { width.min(height) }) });
        let merged = value.dependencies.clone();
        let error = value
            .emit_apply(&Ident::new("Padding", Span::call_site()), &merged)
            .unwrap_err();
        assert!(error.to_string().contains("`height` is not declared"));
    }

    #[test]
    fn does_not_rewrite_niche_syntax() {
        let source = quote! { Card () { @header { Text("Title") } } };
        let rewritten = preprocess(source.clone()).unwrap();
        assert_eq!(rewritten.to_string(), source.to_string());
    }
}
