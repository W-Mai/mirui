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
use xrune::ds_node::ds_attr::DsAttrs;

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

pub(crate) fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let attrs = syn::parse2::<DsAttrs>(quote! { (#input) })?;
    let mut common = Vec::new();
    let mut button = Vec::new();
    let mut paragraph = None;
    let mut text_align = None;
    let mut text_wrap = None;
    let mut overflow = None;
    let mut max_lines = None;
    let mut line_height = None;
    let mut locals: Vec<(syn::Ident, TokenStream)> = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for attr in attrs.attrs {
        let value = attr.value;
        let name = attr
            .name
            .ok_or_else(|| syn::Error::new(value.span(), "expected a named style field"))?;
        if attr.reactive {
            return Err(syn::Error::new(
                name.span(),
                "use a Rust expression for the style field",
            ));
        }
        let key = name.to_string();
        if key == "frame" {
            if !seen.insert("width".to_string()) || !seen.insert("height".to_string()) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match &value {
                Expr::Tuple(tuple) => {
                    if tuple.elems.len() != 2 {
                        return Err(syn::Error::new(
                            tuple.span(),
                            "`frame` tuple must have exactly two elements: (width, height)",
                        ));
                    }
                    let width = dimension(&tuple.elems[0]);
                    let height = dimension(&tuple.elems[1]);
                    common.push(quote! { width: Some(#width) });
                    common.push(quote! { height: Some(#height) });
                }
                other => {
                    let local =
                        syn::Ident::new("__mirui_style_frame", proc_macro2::Span::mixed_site());
                    locals.push((local.clone(), dimension(other)));
                    common.push(quote! { width: Some(#local) });
                    common.push(quote! { height: Some(#local) });
                }
            }
            continue;
        }
        if key == "border" {
            if !seen.insert("border_color".to_string()) || !seen.insert("border_width".to_string())
            {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match &value {
                Expr::Tuple(tuple) if tuple.elems.len() == 2 => {
                    let color = optional_color(&tuple.elems[0]);
                    let width = fixed(&tuple.elems[1]);
                    common.push(quote! { border_color: Some(#color) });
                    common.push(quote! { border_width: Some(#width) });
                }
                other => {
                    return Err(syn::Error::new(
                        other.span(),
                        "`border` must be a two-element tuple: (color, width)",
                    ));
                }
            }
            continue;
        }
        let mut resolved = fields(&key).peekable();
        if resolved.peek().is_none() {
            return Err(syn::Error::new(name.span(), "unknown style field"));
        }
        for field in resolved {
            let key_for_duplicates = if matches!(
                key.as_str(),
                "line_height" | "text_align" | "text_wrap" | "overflow" | "max_lines"
            ) {
                key.clone()
            } else {
                field.key.to_string()
            };
            if !seen.insert(key_for_duplicates) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            let field_name = format_ident!("{}", field.key);
            let converted = if key == "padding" {
                padding(&value)?
            } else {
                field.preset_value(&key, &value)
            };
            match field.target {
                Target::Text if key == "text_align" => text_align = Some(value.clone()),
                Target::Text if key == "text_wrap" => text_wrap = Some(value.clone()),
                Target::Text if key == "overflow" => overflow = Some(value.clone()),
                Target::Text if key == "max_lines" => max_lines = Some(value.clone()),
                Target::Text if key == "line_height" => line_height = Some(value.clone()),
                Target::Text => paragraph = Some(converted),
                Target::Button => button.push(quote! { #field_name: Some(#converted) }),
                Target::Layout if key == "gap" => {
                    let local = if let Some((existing, _)) = locals
                        .iter()
                        .find(|(ident, _)| ident == "__mirui_style_gap")
                    {
                        existing.clone()
                    } else {
                        let local =
                            syn::Ident::new("__mirui_style_gap", proc_macro2::Span::mixed_site());
                        locals.push((local.clone(), converted.clone()));
                        local
                    };
                    common.push(quote! { #field_name: Some(#local) });
                }
                _ => common.push(quote! { #field_name: Some(#converted) }),
            }
        }
    }
    if (seen.contains("left") || seen.contains("top")) && !seen.contains("position") {
        common.push(quote! { position: Some(::mirui::ui::layout::Position::Absolute) });
    }
    if text_align.is_some()
        || text_wrap.is_some()
        || overflow.is_some()
        || max_lines.is_some()
        || line_height.is_some()
    {
        let mut paragraph_value =
            paragraph.unwrap_or_else(|| quote! { ::mirui::ui::widgets::ParagraphStyle::new() });
        if let Some(align) = text_align {
            paragraph_value = quote! { (#paragraph_value).with_align(#align) };
        }
        if let Some(wrap) = text_wrap {
            paragraph_value = quote! { (#paragraph_value).with_wrap(#wrap) };
        }
        if let Some(overflow) = overflow {
            paragraph_value = quote! { (#paragraph_value).with_overflow(#overflow) };
        }
        if let Some(max_lines) = max_lines {
            paragraph_value = quote! { (#paragraph_value).with_max_lines(#max_lines) };
        }
        if let Some(line_height) = line_height {
            paragraph_value = quote! { (#paragraph_value).with_line_height(#line_height) };
        }
        paragraph = Some(paragraph_value);
    }

    let common = quote! {
        ::mirui::ui::style::StyleFields { #(#common,)* ..::mirui::ui::style::StyleFields::EMPTY }
    };
    let preset = match (paragraph, button.is_empty()) {
        (None, true) => quote! { ::mirui::ui::StylePreset::from_common(#common) },
        (Some(paragraph), true) => {
            quote! { ::mirui::ui::StylePreset::from_text(#common, #paragraph) }
        }
        (None, false) => quote! {
            ::mirui::ui::StylePreset::from_button(#common, ::mirui::ui::style::ButtonStyleFields {
                #(#button,)* ..::mirui::ui::style::ButtonStyleFields::EMPTY
            })
        },
        (Some(paragraph), false) => {
            return Err(syn::Error::new(
                paragraph.span(),
                "a preset's widget-specific fields must belong to the same widget type",
            ));
        }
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
