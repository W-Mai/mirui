pub(crate) use miril::style_expand::{
    StyleFieldCodegen, expand, padding, presence_array, transition_array,
};
use mirui_schema::style::{STYLE_FIELDS as FIELDS, StyleBinding as Binding, StyleChange as Change};
pub(crate) use mirui_schema::style::{StyleTarget as Target, fields_by_name as fields};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(crate) fn emit_schema() -> TokenStream {
    let mut common = Vec::new();
    let mut text = Vec::new();
    let mut button = Vec::new();
    let mut properties = Vec::new();
    for field in FIELDS {
        let key = format_ident!("{}", field.key);
        let ty = field.ty.parse::<TokenStream>().expect("style field type");
        match field.binding {
            Binding::Reactive(name) | Binding::Responsive(name) | Binding::Both(name) => {
                let property = format_ident!("{name}");
                properties.push(quote! { #property => #key });
            }
            Binding::None => {}
        }
        let change = match field.change {
            Change::Visual => quote!(ComponentChangeKind::Visual),
            Change::Layout => quote!(ComponentChangeKind::Layout),
            Change::FontStack => quote!(ComponentChangeKind::InheritedStyle(FONT_STACK)),
            Change::FontSize => quote!(ComponentChangeKind::InheritedStyle(FONT_SIZE)),
            Change::TextColor => quote!(ComponentChangeKind::InheritedStyle(TEXT_COLOR)),
        };
        match field.target {
            Target::Common => common.push(quote! { #key: #ty => #key [#change] }),
            Target::Layout => common.push(quote! { #key: #ty => layout.#key [#change] }),
            Target::Text => text.push(quote! { #key: #ty }),
            Target::Button => button.push(quote! { #key: #ty }),
        }
    }
    quote! {
        declare_styles! {
            common { #(#common,)* }
            text { #(#text,)* }
            button { #(#button,)* }
            properties { #(#properties,)* }
        }
    }
}
