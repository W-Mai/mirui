//! `#[component]` declaration rules shared by `mirui-macros` and `mircc`.

use proc_macro2::TokenStream;

pub fn reject_component_arguments(arguments: &TokenStream) -> syn::Result<()> {
    if arguments.is_empty() {
        return Ok(());
    }
    Err(syn::Error::new_spanned(
        arguments,
        "`#[component]` does not accept arguments; declare Model fields with `model!(T)`",
    ))
}
