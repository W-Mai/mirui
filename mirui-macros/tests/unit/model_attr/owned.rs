use super::lower_fields;
use quote::quote;
use syn::{ItemStruct, parse_quote};

#[test]
fn owned_fields_require_named_slots_and_observe_their_own_values() {
    for mut item in [
        parse_quote!(
            struct Tuple(model!(owned Child));
        ),
        parse_quote!(
            struct Parent {
                #[observe]
                child: model!(owned Child),
            }
        ),
    ] {
        assert!(lower_fields(&mut item).is_err());
    }
}

#[test]
fn owned_fields_preserve_authored_bounds_without_exposing_child_types() {
    let mut item: ItemStruct = parse_quote! {
        struct Parent<T> where T: Model {
            child: model!(owned T),
            #[cfg(any())]
            missing: model!(owned NotDefined),
        }
    };
    let fields = lower_fields(&mut item).unwrap();
    assert_eq!(fields.len(), 2);
    let predicates = &item.generics.where_clause.unwrap().predicates;
    assert_eq!(predicates.len(), 1);
    assert!(!quote!(#predicates).to_string().contains("NotDefined"));
    assert!(fields[0].cfg_attrs.is_empty());
    assert_eq!(fields[1].cfg_attrs.len(), 1);
}
