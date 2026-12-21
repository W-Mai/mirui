use super::{Facade, lower_generics, lower_type, method};
use quote::quote;
use syn::{FnArg, Generics, ImplItemFn, Pat, Type, TypePath, parse_quote};

fn signature(method: &ImplItemFn) -> String {
    let signature = &method.sig;
    quote!(#signature).to_string()
}

#[test]
fn forwards_original_self_types_and_type_generics_through_both_facades() {
    let raw: TypePath = parse_quote!(super::Value<T>);
    let authored: ImplItemFn = parse_quote! {
        pub(super) fn map_copy<U>(&self, map: impl FnOnce(Self) -> U) -> U
        where
            Self: Clone,
            U: From<Option<Self>>,
        {
            map(self.duplicate())
        }
    };
    let expected: ImplItemFn = parse_quote! {
        fn map_copy<U>(&self, map: impl FnOnce(super::Value<T>) -> U) -> U
        where
            super::Value<T>: Clone,
            U: From<Option<super::Value<T>>>,
        {}
    };
    for facade in [Facade::Registered, Facade::Owned] {
        let forwarded: ImplItemFn = syn::parse2(method(&authored, &raw, facade).unwrap()).unwrap();
        assert_eq!(signature(&forwarded), signature(&expected));
        assert_eq!(
            quote!(#forwarded)
                .to_string()
                .matches("map_copy :: < U >")
                .count(),
            1
        );
    }
    assert_eq!(signature(&authored).matches("Self").count(), 3);
}

#[test]
fn owned_mutation_keeps_a_mutable_receiver_and_normalizes_argument_bindings() {
    let raw: TypePath = parse_quote!(Value<T>);
    let authored: ImplItemFn = parse_quote! {
        #[cfg(all())]
        pub fn replace(&mut self, mut other: Self, ref spare: Option<Self>) {
            self.value = other.value;
        }
    };
    for facade in [Facade::Registered, Facade::Owned] {
        let forwarded: ImplItemFn = syn::parse2(method(&authored, &raw, facade).unwrap()).unwrap();
        let FnArg::Receiver(receiver) = &forwarded.sig.inputs[0] else {
            panic!("receiver")
        };
        assert_eq!(
            receiver.mutability.is_some(),
            matches!(facade, Facade::Owned)
        );
        for argument in forwarded.sig.inputs.iter().skip(1) {
            let FnArg::Typed(argument) = argument else {
                panic!("typed argument")
            };
            let Pat::Ident(binding) = &*argument.pat else {
                panic!("named binding")
            };
            assert!(binding.by_ref.is_none());
            assert!(binding.mutability.is_none());
            assert!(binding.subpat.is_none());
        }
        let text = quote!(#forwarded).to_string();
        assert!(text.contains(":: update"));
        assert!(text.contains("Value < T >"));
        assert_eq!(forwarded.attrs.len(), 1);
    }
}

#[test]
fn fallible_mutation_uses_the_common_result_classifier() {
    let raw: TypePath = parse_quote!(Value);
    let authored: ImplItemFn = parse_quote! {
        fn attempt(&mut self) -> (::core::result::Result<(), Error>) {
            Ok(())
        }
    };
    for facade in [Facade::Registered, Facade::Owned] {
        let text = method(&authored, &raw, facade).unwrap().to_string();
        assert!(text.contains(":: try_update"));
    }
}

#[test]
fn explicitly_forwards_type_and_const_generics_but_not_lifetimes() {
    let raw: TypePath = parse_quote!(Value);
    let authored: ImplItemFn = parse_quote! {
        fn map<'a, T, const N: usize>(&self, input: &'a T) -> [u8; N] {
            [0; N]
        }
    };
    for facade in [Facade::Registered, Facade::Owned] {
        let text = method(&authored, &raw, facade).unwrap().to_string();
        assert!(text.contains("data . map :: < T , N > (input)"));
        assert!(!text.contains("map :: < 'a"));
    }
}

#[test]
fn recursively_lowers_qualified_paths_functions_tuples_and_const_expressions() {
    let raw: TypePath = parse_quote!(super::Value<T>);
    let input: Type = parse_quote! {
        (
            Option<Self>,
            <Self as Trait<Self>>::Item,
            Self::Item,
            fn(Self) -> Option<Self>,
            [u8; Self::N],
        )
    };
    let expected: Type = parse_quote! {
        (
            Option<super::Value<T>>,
            <super::Value<T> as Trait<super::Value<T>>>::Item,
            <super::Value<T>>::Item,
            fn(super::Value<T>) -> Option<super::Value<T>>,
            [u8; <super::Value<T>>::N],
        )
    };
    let actual = lower_type(&input, &raw);
    assert_eq!(quote!(#actual).to_string(), quote!(#expected).to_string());
}

#[test]
fn outer_generics_keep_defaults_and_lower_all_raw_self_constraints() {
    let raw: TypePath = parse_quote!(Value<T>);
    let input: syn::ItemStruct = parse_quote! {
        struct Parameters<T = Self, const N: usize = { Self::N }>
        where Self: Clone, T: Into<Self> {
            item: T,
        }
    };
    let expected: syn::ItemStruct = parse_quote! {
        struct Parameters<T = Value<T>, const N: usize = { <Value<T>>::N }>
        where Value<T>: Clone, T: Into<Value<T>> {
            item: T,
        }
    };
    let actual = lower_generics(&input.generics, &raw);
    fn render(generics: &Generics) -> String {
        let where_clause = &generics.where_clause;
        quote!(#generics #where_clause).to_string()
    }
    assert_eq!(render(&actual), render(&expected.generics));
    let (implementation, _, _) = actual.split_for_impl();
    let implementation = quote!(#implementation).to_string();
    assert!(!implementation.contains('='));
}
