use miril::style::{StyleEntryIr, TransformStyleEntry, parse_style};
use mirui_schema::style::{
    STYLE_FIELDS as FIELDS, StyleBinding as Binding, StyleChange as Change,
    StyleConvert as Convert, StyleFieldSpec,
};
pub(crate) use mirui_schema::style::{
    StyleTarget as Target, common_field_names as common_names, fields_by_name as fields,
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit};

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

pub(crate) trait StyleFieldCodegen {
    fn layout_value(&self, value: &Expr, constant: bool) -> TokenStream;
    fn preset_value(&self, name: &str, value: &Expr) -> TokenStream;
}

impl StyleFieldCodegen for StyleFieldSpec {
    fn layout_value(&self, value: &Expr, constant: bool) -> TokenStream {
        match self.convert {
            Convert::Dimension if constant => dimension(value),
            Convert::Dimension => quote! { ::mirui::types::Dimension::from(#value) },
            Convert::FlexFactor => fixed(value),
            _ => quote! { #value },
        }
    }

    fn preset_value(&self, name: &str, value: &Expr) -> TokenStream {
        match self.convert {
            Convert::Color => color(value),
            Convert::FontStack if name == "font" => quote! {
                Some(::mirui::render::font::FontStack::new(::core::convert::Into::into(#value)))
            },
            Convert::FontStack => quote! { Some(::core::convert::Into::into(#value)) },
            Convert::OptionalColor => optional_color(value),
            Convert::FontSize
                if matches!(
                    value,
                    Expr::Lit(ExprLit {
                        lit: Lit::Int(_),
                        ..
                    })
                ) =>
            {
                quote! { ::mirui::ui::FontSize::pixels(#value) }
            }
            Convert::FontSize if matches!(type_prefix(value).as_deref(), Some("FontSize")) => {
                quote! { #value }
            }
            Convert::FontSize => quote! { ::core::convert::Into::into(#value) },
            Convert::Fixed => fixed(value),
            _ => self.layout_value(value, true),
        }
    }
}

/// Sets declared fields on `EMPTY`. A struct literal with a `..EMPTY` base is
/// rejected by `clippy::needless_update` once every field is declared.
fn assign_fields(
    ty: TokenStream,
    fields: impl IntoIterator<Item = (syn::Ident, TokenStream)>,
) -> TokenStream {
    let local = syn::Ident::new("__mirui_style_fields", proc_macro2::Span::mixed_site());
    let assignments: Vec<_> = fields
        .into_iter()
        .map(|(field, value)| quote! { #local.#field = #value; })
        .collect();
    if assignments.is_empty() {
        return quote!(#ty::EMPTY);
    }
    quote! {{
        let mut #local = #ty::EMPTY;
        #(#assignments)*
        #local
    }}
}

pub(crate) fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let ir = parse_style(input)?;
    let mut common = Vec::new();
    let mut button = Vec::new();
    let mut locals: Vec<(syn::Ident, TokenStream)> = Vec::new();

    for entry in ir.common {
        match entry {
            StyleEntryIr::FramePair { width, height } => {
                let width = dimension(&width);
                let height = dimension(&height);
                common.push(quote! { width: Some(#width) });
                common.push(quote! { height: Some(#height) });
            }
            StyleEntryIr::FrameSingle { value } => {
                let local = syn::Ident::new("__mirui_style_frame", proc_macro2::Span::mixed_site());
                locals.push((local.clone(), dimension(&value)));
                common.push(quote! { width: Some(#local) });
                common.push(quote! { height: Some(#local) });
            }
            StyleEntryIr::Border { color, width } => {
                let color = optional_color(&color);
                let width = fixed(&width);
                common.push(quote! { border_color: Some(#color) });
                common.push(quote! { border_width: Some(#width) });
            }
            StyleEntryIr::Gap { value } => {
                let local = syn::Ident::new("__mirui_style_gap", proc_macro2::Span::mixed_site());
                locals.push((local.clone(), dimension(&value)));
                common.push(quote! { row_gap: Some(#local) });
                common.push(quote! { column_gap: Some(#local) });
            }
            StyleEntryIr::Field {
                spec,
                attr_name,
                value,
            } => {
                let field_name = format_ident!("{}", spec.key);
                let converted = if attr_name == "padding" {
                    padding(&value)?
                } else {
                    spec.preset_value(&attr_name, &value)
                };
                common.push(quote! { #field_name: Some(#converted) });
            }
        }
    }
    if ir.implies_absolute_position {
        common.push(quote! { position: Some(::mirui::ui::layout::Position::Absolute) });
    }

    for (spec, attr_name, value) in ir.button {
        let field_name = format_ident!("{}", spec.key);
        let converted = spec.preset_value(&attr_name, &value);
        button.push((field_name, quote!(Some(#converted))));
    }

    let paragraph = if ir.paragraph.is_present() {
        let mut paragraph_value = ir
            .paragraph
            .base
            .map(|base| quote! { #base })
            .unwrap_or_else(|| quote! { ::mirui::ui::widgets::ParagraphStyle::new() });
        if let Some(align) = ir.paragraph.text_align {
            paragraph_value = quote! { (#paragraph_value).with_align(#align) };
        }
        if let Some(wrap) = ir.paragraph.text_wrap {
            paragraph_value = quote! { (#paragraph_value).with_wrap(#wrap) };
        }
        if let Some(overflow) = ir.paragraph.overflow {
            paragraph_value = quote! { (#paragraph_value).with_overflow(#overflow) };
        }
        if let Some(max_lines) = ir.paragraph.max_lines {
            paragraph_value = quote! { (#paragraph_value).with_max_lines(#max_lines) };
        }
        if let Some(line_height) = ir.paragraph.line_height {
            paragraph_value = quote! { (#paragraph_value).with_line_height(#line_height) };
        }
        Some(paragraph_value)
    } else {
        None
    };

    let transforms: Vec<Vec<_>> = ir
        .transforms
        .iter()
        .map(|entry| match entry {
            TransformStyleEntry::Field(key, value) => {
                let field = format_ident!("{key}");
                let converted = match *key {
                    "origin" | "opacity" => quote!(#value),
                    _ => fixed(value),
                };
                vec![(field, quote!(Some(#converted)))]
            }
            TransformStyleEntry::UniformScale(value) => {
                let local = syn::Ident::new("__mirui_style_scale", proc_macro2::Span::mixed_site());
                locals.push((local.clone(), fixed(value)));
                ["scale_x", "scale_y"]
                    .into_iter()
                    .map(|key| (format_ident!("{key}"), quote!(Some(#local))))
                    .collect()
            }
        })
        .collect();
    let transform = assign_fields(
        quote!(::mirui::ui::style::TransformStyleFields),
        transforms.into_iter().flatten(),
    );
    let presence = presence_array(ir.enter.as_ref(), ir.exit.as_ref());
    let presence = presence.map_or_else(|| quote!(&[]), |entries| quote!(const { &#entries }));
    let transitions = if ir.transitions.is_empty() {
        quote!(&[])
    } else {
        let values = transition_array(&ir.transitions)?;
        quote!(const { &#values })
    };
    let common = quote! {
        ::mirui::ui::style::StyleFields {
            transform: #transform,
            #(#common,)*
            ..::mirui::ui::style::StyleFields::EMPTY
        }
    };
    let preset = match (paragraph, button.is_empty()) {
        (None, true) => {
            quote! { ::mirui::ui::StylePreset::from_common_parts(#common, #transitions, #presence) }
        }
        (Some(paragraph), true) => {
            quote! { ::mirui::ui::StylePreset::from_text_parts(#common, #paragraph, #transitions, #presence) }
        }
        (None, false) => {
            let button = assign_fields(quote!(::mirui::ui::style::ButtonStyleFields), button);
            quote! { ::mirui::ui::StylePreset::from_button_parts(#common, #button, #transitions, #presence) }
        }
        (Some(_), false) => unreachable!("miril already rejects mixed text/button fields"),
    };
    Ok(if locals.is_empty() {
        preset
    } else {
        let bindings = locals
            .into_iter()
            .map(|(ident, expr)| quote! { let #ident = #expr; });
        quote! {{ #(#bindings)* #preset }}
    })
}

pub(crate) fn presence_array(
    enter: Option<&syn::Expr>,
    exit: Option<&syn::Expr>,
) -> Option<TokenStream> {
    if enter.is_none() && exit.is_none() {
        return None;
    }
    let enter = enter.map(|value| quote!((::mirui::anim::PresencePhase::Enter, #value),));
    let exit = exit.map(|value| quote!((::mirui::anim::PresencePhase::Exit, #value),));
    Some(quote!([#enter #exit]))
}

pub(crate) fn transition_array(entries: &[miril::anim::TransitionIr]) -> syn::Result<TokenStream> {
    let mut locals = Vec::new();
    let mut pairs = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.slots.is_empty() {
            return Err(syn::Error::new(entry.key.span(), "unknown animation key"));
        }
        let name = syn::Ident::new(
            &format!("__mirui_transition_{index}"),
            proc_macro2::Span::mixed_site(),
        );
        let value = &entry.value;
        locals.push(quote!(let #name: ::mirui::anim::Transition = #value;));
        for &slot in &entry.slots {
            let variant = format_ident!("{slot:?}");
            pairs.push((slot, quote!((::mirui::anim::AnimSlot::#variant, #name))));
        }
    }
    pairs.sort_by_key(|(slot, _)| *slot);
    let pairs = pairs.into_iter().map(|(_, pair)| pair);
    Ok(quote!({ #(#locals)* [#(#pairs),*] }))
}

pub(crate) fn padding(value: &Expr) -> syn::Result<TokenStream> {
    match value {
        Expr::Tuple(tuple) => {
            if tuple.elems.len() != 2 {
                return Err(syn::Error::new(
                    tuple.span(),
                    "`padding` tuple must have exactly two elements: (horizontal, vertical)",
                ));
            }
            let horizontal = dimension(&tuple.elems[0]);
            let vertical = dimension(&tuple.elems[1]);
            Ok(quote! { ::mirui::ui::layout::Padding::hv_dim(#horizontal, #vertical) })
        }
        Expr::Lit(ExprLit {
            lit: Lit::Int(number),
            ..
        }) if matches!(number.suffix(), "" | "i32" | "u16") => {
            let number = as_i32(number);
            Ok(quote! { ::mirui::ui::layout::Padding::px(#number) })
        }
        other if matches!(type_prefix(other).as_deref(), Some("Dimension")) => {
            Ok(quote! { ::mirui::ui::layout::Padding::from_dim(#other) })
        }
        other => Ok(quote! { #other }),
    }
}

fn color(value: &Expr) -> TokenStream {
    match type_prefix(value).as_deref() {
        Some("ColorToken") => quote! { ::mirui::ui::theme::ThemedColor::Token(#value) },
        Some("Color") => quote! { ::mirui::ui::theme::ThemedColor::Raw(#value) },
        Some("ThemedColor") => quote! { #value },
        _ => quote! { ::core::convert::Into::into(#value) },
    }
}

fn optional_color(value: &Expr) -> TokenStream {
    if matches!(value, Expr::Path(path) if path.path.is_ident("None")) {
        quote! { None }
    } else {
        let color = color(value);
        quote! { Some(#color) }
    }
}

fn dimension(value: &Expr) -> TokenStream {
    if let Expr::Lit(ExprLit {
        lit: Lit::Int(number),
        ..
    }) = value
        && matches!(number.suffix(), "" | "i32" | "u16")
    {
        let number = as_i32(number);
        quote! { ::mirui::types::Dimension::px(#number) }
    } else if matches!(type_prefix(value).as_deref(), Some("Dimension")) {
        quote! { #value }
    } else {
        quote! { ::mirui::types::Dimension::from(#value) }
    }
}

fn fixed(value: &Expr) -> TokenStream {
    match value {
        Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => match unary.expr.as_ref() {
            Expr::Lit(ExprLit {
                lit: Lit::Int(number),
                ..
            }) if matches!(number.suffix(), "" | "i32") => {
                quote!(::mirui::types::Fixed::from_int(-#number))
            }
            Expr::Lit(ExprLit {
                lit: Lit::Float(number),
                ..
            }) if matches!(number.suffix(), "" | "f32") => {
                quote!(::mirui::types::Fixed::from_f32(-#number))
            }
            _ => quote!(::mirui::types::Fixed::from(#value)),
        },
        Expr::Lit(ExprLit {
            lit: Lit::Int(number),
            ..
        }) if matches!(number.suffix(), "" | "i32" | "u16") => {
            let number = as_i32(number);
            quote! { ::mirui::types::Fixed::from_int(#number) }
        }
        Expr::Lit(ExprLit {
            lit: Lit::Float(number),
            ..
        }) if matches!(number.suffix(), "" | "f32") => {
            quote! { ::mirui::types::Fixed::from_f32(#number) }
        }
        other if matches!(type_prefix(other).as_deref(), Some("Fixed")) => {
            quote! { #other }
        }
        _ => quote! { ::mirui::types::Fixed::from(#value) },
    }
}

fn type_prefix(expr: &Expr) -> Option<String> {
    let path = match expr {
        Expr::Path(path) => &path.path,
        Expr::Call(call) => match call.func.as_ref() {
            Expr::Path(path) => &path.path,
            _ => return None,
        },
        _ => return None,
    };
    let len = path.segments.len();
    if len < 2 {
        return None;
    }
    Some(path.segments[len - 2].ident.to_string())
}

fn as_i32(number: &syn::LitInt) -> TokenStream {
    if number.suffix() == "u16" {
        quote! { #number as i32 }
    } else {
        quote! { #number }
    }
}
