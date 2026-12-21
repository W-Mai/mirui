use super::{expand, may_remove_field};
use quote::quote;
use syn::parse_quote;

#[test]
fn rejects_unknown_component_options() {
    let error = expand(
        quote!(unexpected),
        quote!(
            struct Board {
                model: model!(Model),
            }
        ),
    )
    .unwrap_err();
    assert!(error.to_string().contains("unknown component option"));
}

#[test]
fn rejects_unsupported_component_shapes() {
    assert!(expand(quote!(), quote!(union Bits { value: u8 })).is_err());
    assert!(
        expand(
            quote!(),
            quote!(
                struct PlainTuple(u8);
            )
        )
        .is_ok()
    );
    assert!(
        expand(
            quote!(),
            quote!(
                enum PlainEnum {
                    Value(u8),
                }
            )
        )
        .is_ok()
    );

    let tuple = expand(
        quote!(),
        quote!(
            struct Board(model!(Model));
        ),
    )
    .unwrap_err();
    assert!(tuple.to_string().contains("named fields"));
    let enumeration = expand(
        quote!(),
        quote!(
            enum Board {
                Value { model: model!(Model) },
            }
        ),
    )
    .unwrap_err();
    assert!(enumeration.to_string().contains("component enums"));
}

#[test]
fn lowers_required_and_optional_model_fields() {
    let output = expand(
        quote!(),
        quote! {
            struct Board<T> {
                game: model!(T),
                selection: model!(optional Selection),
                label: u8,
            }
        },
    )
    .unwrap()
    .to_string();

    assert!(output.contains("game : < T as :: mirui :: core :: model :: BindType > :: Shared"));
    assert!(output.contains(
        "selection : :: core :: option :: Option < < Selection as :: mirui :: core :: model :: BindType > :: Shared >"
    ));
    assert!(output.contains("label : u8"));
    assert!(output.contains("T : :: mirui :: core :: model :: BindType"));
    assert!(output.contains("Selection : :: mirui :: core :: model :: BindType"));
}

#[test]
fn rejects_projection_and_malformed_model_roles() {
    let projection = expand(
        quote!(),
        quote!(
            struct Board {
                game: model!(component.game),
            }
        ),
    )
    .unwrap_err();
    assert!(projection.to_string().contains("must use `model!(T)`"));

    let empty = expand(
        quote!(),
        quote!(
            struct Board {
                game: model!(),
            }
        ),
    )
    .unwrap_err();
    assert!(empty.to_string().contains("expects a model type"));
}

#[test]
fn custom_clone_accepts_qualified_derive_and_preserves_conditional_fields() {
    let output = expand(
        quote!(),
        quote! {
            #[derive(::core::clone::Clone)]
            struct Board {
                #[cfg(any())]
                model: model!(Model),
                label: u8,
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(!output.contains("derive"));
    assert_eq!(output.matches("cfg (any ())").count(), 2);
    assert!(!output.contains("Model : :: mirui :: core :: model :: BindType"));
    assert!(output.contains("impl :: core :: clone :: Clone for Board"));
}

#[test]
fn conditional_cfg_attr_controls_clone_fields_and_bounds() {
    let nested: syn::Attribute = parse_quote!(
        #[cfg_attr(feature = "extra", cfg_attr(feature = "nested", cfg(feature = "other")))]
    );
    let documentation_only: syn::Attribute =
        parse_quote!(#[cfg_attr(feature = "extra", doc = "note")]);
    assert!(may_remove_field(&nested.meta));
    assert!(!may_remove_field(&documentation_only.meta));

    let output = expand(
        quote!(),
        quote! {
            #[derive(Clone)]
            struct Board {
                #[cfg_attr(feature = "extra", cfg(feature = "other"))]
                model: model!(ConditionalModel),
                #[cfg_attr(feature = "extra", doc = "note")]
                stable: model!(StableModel),
            }
        },
    )
    .unwrap()
    .to_string();
    assert_eq!(
        output
            .matches("cfg_attr (feature = \"extra\" , cfg")
            .count(),
        2
    );
    assert_eq!(
        output
            .matches("cfg_attr (feature = \"extra\" , doc")
            .count(),
        1
    );
    assert!(!output.contains("ConditionalModel : :: mirui :: core :: model :: BindType"));
    assert!(output.contains("StableModel : :: mirui :: core :: model :: BindType"));
    assert!(output.contains("StableModel as :: mirui :: core :: model :: BindType"));
}

#[test]
fn conditional_generic_fields_receive_safe_unconditional_bounds() {
    let output = expand(
        quote!(),
        quote! {
            #[derive(Clone)]
            struct Board<T, U> {
                stable: model!(StableModel),
                #[cfg(any())]
                model: model!(T),
                #[cfg_attr(feature = "extra", cfg(feature = "model"))]
                value: U,
                #[cfg(any())]
                unavailable: UnavailableType,
            }
        },
    )
    .unwrap()
    .to_string();

    assert!(output.contains("T : :: mirui :: core :: model :: BindType"));
    assert!(output.contains("U : :: core :: clone :: Clone"));
    assert!(!output.contains("UnavailableType : :: core :: clone :: Clone"));
}

#[test]
fn rejects_binding_roles_outside_the_component_model_field_grammar() {
    for role in [
        quote!(res!(Theme)),
        quote!(query!(Style)),
        quote!(commands!()),
        quote!(component!(Board)),
        quote!(entity!()),
        quote!(paint!()),
        quote!(motion!()),
    ] {
        let error = expand(
            quote!(),
            quote! {
                struct Board {
                    value: #role,
                }
            },
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("is not available in `#[component]`")
        );
    }
}

#[test]
fn rejects_properties_outside_named_struct_fields() {
    for item in [
        quote!(
            struct Tuple(#[property] u8);
        ),
        quote!(
            enum Variant {
                Named {
                    #[cfg_attr(all(), property)]
                    value: u8,
                },
            }
        ),
        quote!(
            enum Variant {
                #[property]
                Unit,
            }
        ),
    ] {
        let error = expand(quote!(), item).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("requires a component struct with named fields")
        );
    }
}

#[test]
fn output_declarations_are_static_typed_projections() {
    let output = expand(
        quote!(),
        quote! {
            #[depends_on(Geometry, Pixels)]
            #[retain_previous(Pixels)]
            struct Consumer<T: Output, S: OutputSource> {
                #[depends_on(T, Pixels)]
                source: S,
                unrelated: Entity,
            }
        },
    )
    .unwrap();
    syn::parse2::<syn::File>(output.clone()).unwrap();
    let output = output.to_string();
    assert_eq!(output.matches("OutputDependency :: current").count(), 4);
    assert_eq!(output.matches("OutputDependency :: previous").count(), 1);
    assert_eq!(output.matches("world . get :: < Self >").count(), 2);
    assert!(output.contains("OutputSource :: output_source (& component . source)"));
    assert!(!output.contains("component . unrelated"));
    assert!(!output.contains("depends_on"));
    assert!(!output.contains("retain_previous"));
    assert!(!output.contains("S : :: mirui"));
}

#[test]
fn output_declarations_preserve_presence_and_nested_helper_conditions() {
    let output = expand(
        quote!(),
        quote! {
            #[cfg(all())]
            #[cfg_attr(all(), retain_previous(Pixels), doc = "consumer")]
            struct Consumer {
                #[cfg(any())]
                #[depends_on(Unavailable)]
                removed: UnavailableEntity,
                #[cfg_attr(all(), cfg_attr(all(), depends_on(Pixels)), doc = "source")]
                source: Entity,
                #[cfg_attr(all(), cfg(any()), depends_on(Unavailable))]
                alternate: UnavailableEntity,
            }
        },
    )
    .unwrap();
    let parsed = syn::parse2::<syn::File>(output.clone()).unwrap();
    let syn::Item::Struct(component) = &parsed.items[0] else {
        panic!("component declaration");
    };
    let syn::Item::Impl(component_impl) = &parsed.items[1] else {
        panic!("component implementation");
    };
    assert_eq!(component_impl.attrs.len(), 1);
    assert!(
        component
            .attrs
            .iter()
            .any(|attr| attr.path().is_ident("cfg_attr"))
    );
    let output = output.to_string();
    assert!(!output.contains("depends_on"));
    assert!(!output.contains("retain_previous"));
    assert!(output.contains("cfg (all (all () , all ()))"));
    assert_eq!(output.matches("doc = \"source\"").count(), 1);
    assert_eq!(
        output.matches("cfg_attr (all () , cfg (any ()))").count(),
        2
    );
    assert!(!output.contains("Unavailable :"));
}

#[test]
fn output_fields_cover_tuple_and_enum_components_without_type_spelling_checks() {
    for item in [
        quote!(
            struct Consumer(#[depends_on(Pixels)] EntityAlias);
        ),
        quote! {
            enum Consumer {
                Named { #[depends_on(Pixels)] source: MaybeEntity },
                Tuple(#[depends_on(Pixels)] EntityAlias, u8),
                Empty,
            }
        },
    ] {
        let output = expand(quote!(), item).unwrap();
        syn::parse2::<syn::File>(output.clone()).unwrap();
        assert!(output.to_string().contains("OutputSource :: output_source"));
    }
}

#[test]
fn rejects_output_attributes_with_invalid_placement_or_empty_types() {
    for item in [
        quote!(
            #[depends_on()]
            struct Consumer;
        ),
        quote!(
            #[retain_previous()]
            struct Consumer;
        ),
        quote!(
            struct Consumer {
                #[retain_previous(Pixels)]
                source: Entity,
            }
        ),
        quote! {
            struct Consumer {
                #[cfg_attr(all(), retain_previous(Pixels))]
                source: Entity,
            }
        },
    ] {
        assert!(expand(quote!(), item).is_err());
    }
}

#[test]
fn rejects_only_tuple_projections_whose_index_depends_on_conditional_fields() {
    let error = expand(
        quote!(),
        quote! {
            struct Consumer(
                #[cfg_attr(all(), cfg(any()))] u8,
                #[depends_on(Pixels)] Entity,
            );
        },
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("cannot follow a field with `cfg`")
    );

    let output = expand(
        quote!(),
        quote! {
            struct Consumer(
                #[cfg(all())] #[depends_on(Pixels)] Entity,
                #[cfg(any())] Unavailable,
            );
        },
    )
    .unwrap();
    syn::parse2::<syn::File>(output).unwrap();
}
