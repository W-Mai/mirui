use super::{cfg_attrs, expand, is_canonical_result, may_be_cfg_removed};
use quote::quote;
use syn::parse_quote;

#[test]
fn cfg_attr_without_cfg_keeps_observed_bounds() {
    assert!(!may_be_cfg_removed(&[parse_quote!(
        #[cfg_attr(feature = "extra", doc = "note")]
    )]));
    assert!(may_be_cfg_removed(&[parse_quote!(
        #[cfg_attr(feature = "extra", cfg(feature = "other"))]
    )]));
}

#[test]
fn generated_presence_attrs_drop_expression_docs() {
    let attrs = cfg_attrs(&[parse_quote!(
        #[cfg_attr(feature = "x", cfg(feature = "y"), doc = "note")]
    )]);
    let generated = quote!(#(#attrs)*).to_string();
    assert!(generated.contains("cfg_attr"));
    assert!(generated.contains("feature = \"y\""));
    assert!(!generated.contains("doc"));
}

#[test]
fn observed_fields_generate_independent_sources() {
    let expanded = expand(
        quote!(),
        quote! {
            struct Counter {
                #[observe]
                count: u32,
                #[observe]
                active: bool,
                scratch: u32,
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("ModelSource ; 2"));
    assert!(expanded.contains("fn count"));
    assert!(expanded.contains("fn active"));
    assert!(!expanded.contains("fn scratch"));
}

#[test]
fn rejects_duplicate_observe_markers() {
    let error = expand(
        quote!(),
        quote!(
            struct Counter {
                #[observe]
                #[observe]
                value: u32,
            }
        ),
    )
    .unwrap_err();
    assert!(error.to_string().contains("duplicate"));
}

#[test]
fn rejects_observe_arguments() {
    let error = expand(
        quote!(),
        quote!(
            struct Counter {
                #[observe(change)]
                value: u32,
            }
        ),
    )
    .unwrap_err();
    assert!(error.to_string().contains("does not take arguments"));
}

#[test]
fn derived_observation_generates_a_separate_source() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Counter {
                #[observe]
                fn doubled(&self) -> u32 { self.count * 2 }
                fn increment(&mut self) { self.count += 1; }
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("DerivedSources"));
    assert!(expanded.contains("read_derived"));
    assert!(expanded.contains("fn increment"));
}

#[test]
fn owned_and_registered_facades_keep_raw_types_and_method_roles() {
    let expanded = expand(
        quote!(),
        quote! {
            impl<T: Copy + Eq + 'static> super::Counter<T>
            where Self: Copy + Eq + 'static {
                fn new(value: T) -> Self { Self { value } }

                #[model(local)]
                fn value_ref(&self) -> &T { &self.value }

                fn replace(&mut self, other: Self) { self.value = other.value; }

                fn map<U>(&self, map: impl FnOnce(Self) -> U) -> U { map(*self) }

                #[observe]
                fn duplicate(&self) -> Self { *self }

                #[effects]
                fn take(&mut self) -> [Option<Self>; 1] { [Some(*self)] }
            }
        },
    )
    .unwrap();
    let file: syn::File = syn::parse2(expanded.clone()).unwrap();
    for (name, protocol) in [
        ("CounterHandle", "ModelHandle"),
        ("CounterOwned", "OwnedModel"),
    ] {
        let facade = file
            .items
            .iter()
            .find_map(|item| {
                let syn::Item::Impl(item) = item else {
                    return None;
                };
                let syn::Type::Path(path) = &*item.self_ty else {
                    return None;
                };
                (item.trait_.is_none() && path.path.segments.last().unwrap().ident == name)
                    .then_some(item)
            })
            .unwrap();
        let target = &facade.self_ty;
        assert_eq!(
            quote!(#target).to_string(),
            format!("super :: {name} < T >")
        );
        let where_clause = &facade.generics.where_clause;
        assert!(
            quote!(#where_clause)
                .to_string()
                .contains("super :: Counter < T > : Copy")
        );
        let text = quote!(#facade).to_string();
        assert!(text.contains("other : super :: Counter < T >"));
        assert!(text.contains("FnOnce (super :: Counter < T >) -> U"));
        assert!(text.contains("data . map :: < U > (map)"));
        assert!(text.contains(&format!("{protocol} :: update")));
        assert!(!text.contains("fn new"));
        assert!(!text.contains("fn value_ref"));
        assert!(!text.contains("fn take"));
        if name == "CounterOwned" {
            assert!(text.contains("fn replace (& mut self"));
            assert!(text.contains("OwnedModel :: read"));
            assert!(!text.contains("read_derived"));
        } else {
            assert!(text.contains("fn replace (& self"));
            assert!(text.contains("read_derived"));
        }
    }
    let text = expanded.to_string();
    assert_eq!(text.matches("fn new").count(), 1);
    assert_eq!(text.matches("fn value_ref").count(), 1);
    assert_eq!(text.matches("fn take (").count(), 1);
}

#[test]
fn generated_derived_and_effect_storage_preserves_raw_self_and_cfg() {
    let expanded = expand(
        quote!(),
        quote! {
            impl<T: Copy + Eq + 'static> super::Counter<T>
            where Self: Copy + Eq + 'static {
                #[cfg(feature = "extra")]
                #[observe]
                fn duplicate(&self) -> Option<Self> { Some(*self) }

                #[cfg(feature = "extra")]
                #[effects]
                fn take(&mut self) -> [Option<Self>; 1] { [Some(*self)] }
            }
        },
    )
    .unwrap();
    let file: syn::File = syn::parse2(expanded.clone()).unwrap();
    let mut storage_count = 0;
    for item in &file.items {
        let syn::Item::Struct(storage) = item else {
            continue;
        };
        storage_count += 1;
        let text = quote!(#storage).to_string();
        assert!(!text.contains("Self"));
        assert!(text.contains("super :: Counter < T >"));
        assert!(text.contains("feature = \"extra\""));
    }
    assert_eq!(storage_count, 4);
    assert!(
        expanded
            .to_string()
            .contains("Produces < super :: Counter < T > >")
    );
    assert!(
        expanded
            .to_string()
            .contains("ItemEffectSource < super :: Counter < T > >")
    );
}

#[test]
fn fallible_mutation_uses_try_update() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Counter {
                fn increment(&mut self) -> Result<Change, Error> { todo!() }
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("ModelHandle :: try_update"));
    assert!(expanded.contains("-> Result < Change , Error >"));
}

#[test]
fn fallible_read_stays_on_read() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Counter {
                fn inspect(&self) -> core::result::Result<Value, Error> { todo!() }
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("ModelHandle :: read"));
    assert!(!expanded.contains("ModelHandle :: try_update"));
}

#[test]
fn infallible_mutation_stays_on_update() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Counter {
                fn increment(&mut self) -> Change { todo!() }
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("ModelHandle :: update"));
    assert!(!expanded.contains("ModelHandle :: try_update"));
}

#[test]
fn local_methods_keep_ordinary_rust_signatures_without_handle_forwarding() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Counter {
                #[model(local)]
                const fn value_ref(&self) -> &u32 { &self.count }

                #[model(local)]
                fn wrap<T>(value: T) -> Result<T, ()> { Ok(value) }

                fn increment(&mut self) -> Change { todo!() }
            }
        },
    )
    .unwrap()
    .to_string();
    assert_eq!(expanded.matches("fn value_ref").count(), 1);
    assert!(expanded.contains("const fn value_ref"));
    assert!(expanded.contains("-> & u32"));
    assert!(!expanded.contains("data . value_ref"));
    assert_eq!(expanded.matches("fn wrap").count(), 1);
    assert!(!expanded.contains("data . wrap"));
    assert!(expanded.contains("data . increment"));
}

#[test]
fn rejects_duplicate_local_markers() {
    let error = expand(
        quote!(),
        quote! {
            impl Counter {
                #[model(local)]
                #[model(local)]
                fn helper(&self) {}
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("duplicate #[model(local)]"));
}

#[test]
fn rejects_non_local_model_method_markers() {
    for marker in [
        quote!(#[model]),
        quote!(#[model(remote)]),
        quote!(#[model(local, remote)]),
    ] {
        let error = expand(
            quote!(),
            quote! {
                impl Counter {
                    #marker
                    fn helper(&self) {}
                }
            },
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("must be written as #[model(local)]")
        );
    }
}

#[test]
fn rejects_local_observer_and_effect_combinations() {
    for marker in [quote!(#[observe]), quote!(#[effects])] {
        let error = expand(
            quote!(),
            quote! {
                impl Counter {
                    #[model(local)]
                    #marker
                    fn helper(&mut self) {}
                }
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("cannot be combined"));
    }
}

#[test]
fn canonical_result_detection_peels_groups_and_parentheses() {
    assert!(is_canonical_result(&parse_quote!((Result<Change, Error>))));
    assert!(is_canonical_result(
        &parse_quote!(::std::result::Result<Change, Error>)
    ));
    assert!(is_canonical_result(
        &parse_quote!(core::result::Result<Change, Error>)
    ));
    assert!(!is_canonical_result(
        &parse_quote!(other::Result<Change, Error>)
    ));
    assert!(!is_canonical_result(&parse_quote!(Result<Change>)));
}

#[test]
fn rejects_derived_observation_with_arguments() {
    let error = expand(
        quote!(),
        quote! {
            impl Counter {
                #[observe]
                fn plus(&self, extra: u32) -> u32 { self.count + extra }
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("no arguments"));
}

#[test]
fn change_masks_generate_named_revision_getters() {
    let expanded = expand(
        quote!(change = ChangeSet, watch(visual = ChangeSet::VISUAL)),
        quote!(
            struct Board {
                pixels: u32,
            }
        ),
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("type Change = ChangeSet"));
    assert!(expanded.contains("fn visual_revision"));
    assert!(expanded.contains("change . contains"));
}

#[test]
fn rejects_watch_without_change_type() {
    let error = expand(
        quote!(watch(visual = ChangeSet::VISUAL)),
        quote!(
            struct Board {
                pixels: u32,
            }
        ),
    )
    .unwrap_err();
    assert!(error.to_string().contains("requires change"));
}

#[test]
fn rejects_revision_getter_collision_with_observed_field() {
    let error = expand(
        quote!(change = ChangeSet, watch(visual = ChangeSet::VISUAL)),
        quote!(
            struct Board {
                #[observe]
                visual_revision: u64,
            }
        ),
    )
    .unwrap_err();
    assert!(error.to_string().contains("conflicts"));
}

#[test]
fn effects_generate_typed_routes_without_forwarding_extractors() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Player {
                fn play(&mut self) {}
                #[effects]
                fn take_notes(&mut self) -> [Option<Note>; 4] { [None; 4] }
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("Produces < Note >"));
    assert!(expanded.contains("fn play"));
    assert!(!expanded.contains("fn take_notes (& self"));
}

#[test]
fn optional_effect_uses_one_slot_and_the_same_borrowed_delivery() {
    let expanded = expand(
        quote!(),
        quote! {
            impl Player {
                #[effects]
                fn take_note(&mut self) -> core::option::Option<Note> { None }
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(expanded.contains("take_note : [:: core :: option :: Option < Note > ; 1]"));
    assert!(expanded.contains("take_note : [self . take_note ()]"));
    assert!(expanded.contains("deliver (& event)"));
    assert!(!expanded.contains("fn take_note (& self"));
}

#[test]
fn rejects_duplicate_effect_types() {
    let error = expand(
        quote!(),
        quote! {
            impl Player {
                #[effects]
                fn first(&mut self) -> Option<Note> { None }
                #[effects]
                fn second(&mut self) -> [Option<Note>; 4] { [None; 4] }
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("duplicate effect type"));
}

#[test]
fn rejects_unbounded_effect_result() {
    let error = expand(
        quote!(),
        quote! {
            impl Player {
                #[effects]
                fn take_notes(&mut self) -> Vec<Note> { Vec::new() }
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("[Option<Event>; N]"));
}

#[test]
fn rejects_duplicate_effect_types_under_the_same_cfg() {
    let error = expand(
        quote!(),
        quote! {
            impl Player {
                #[cfg(feature = "sound")]
                #[effects]
                fn first(&mut self) -> [Option<Note>; 1] { [None] }
                #[cfg(feature = "sound")]
                #[effects]
                fn second(&mut self) -> [Option<Note>; 1] { [None] }
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("duplicate effect type"));
}

#[test]
fn allows_effect_types_under_distinct_cfgs() {
    expand(
        quote!(),
        quote! {
            impl Player {
                #[cfg(feature = "sound")]
                #[effects]
                fn first(&mut self) -> [Option<Note>; 1] { [None] }
                #[cfg(not(feature = "sound"))]
                #[effects]
                fn second(&mut self) -> [Option<Note>; 1] { [None] }
            }
        },
    )
    .unwrap();
}

#[test]
fn rejects_nested_reference_returns() {
    let error = expand(
        quote!(),
        quote! {
            impl Player {
                fn borrowed(&self) -> Option<&u8> { None }
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("cannot return references"));
}
