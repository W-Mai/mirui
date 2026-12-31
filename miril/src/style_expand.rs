//! `style!` expansion: parsed style fields to the Rust tokens that build a
//! `StylePreset`. `mirui-macros` emits these tokens for native builds; the
//! dynamic front end expands `style!` with the same code.

use crate::style::{OutlineStyleEntry, StyleEntryIr, TransformStyleEntry, parse_style};
use mirui_schema::style::{StyleConvert as Convert, StyleFieldSpec};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Expr, ExprLit, Lit};

pub trait StyleFieldCodegen {
    fn layout_value(&self, value: &Expr, constant: bool) -> TokenStream;
    fn preset_value(&self, name: &str, value: &Expr) -> TokenStream;
}

impl StyleFieldCodegen for StyleFieldSpec {
    fn layout_value(&self, value: &Expr, constant: bool) -> TokenStream {
        match self.convert {
            Convert::Dimension if constant => dimension(value),
            Convert::Dimension => dimension_runtime(value),
            Convert::FlexFactor => fixed(value),
            Convert::OptionalAlign => optional_align(value, constant),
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

pub fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    expand_with(input, false)
}

/// [`expand`] for dynamic modules: the preset is built with the described
/// constructors (`from_common`, `from_text`, `from_button`) and one
/// `with_transition` per animated slot (the slot as its `AnimSlot`), then
/// `with_enter` / `with_exit`, which native code checks to build the same
/// preset as the `'static` lists of [`expand`].
pub fn expand_dynamic(input: TokenStream) -> syn::Result<TokenStream> {
    expand_with(input, true)
}

fn expand_with(input: TokenStream, dynamic: bool) -> syn::Result<TokenStream> {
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
            StyleEntryIr::InsetPair {
                horizontal,
                vertical,
            } => {
                let h_local =
                    syn::Ident::new("__mirui_style_inset_h", proc_macro2::Span::mixed_site());
                let v_local =
                    syn::Ident::new("__mirui_style_inset_v", proc_macro2::Span::mixed_site());
                locals.push((h_local.clone(), dimension(&horizontal)));
                locals.push((v_local.clone(), dimension(&vertical)));
                common.push(quote! { left: Some(#h_local) });
                common.push(quote! { right: Some(#h_local) });
                common.push(quote! { top: Some(#v_local) });
                common.push(quote! { bottom: Some(#v_local) });
            }
            StyleEntryIr::InsetSingle { value } => {
                let local = syn::Ident::new("__mirui_style_inset", proc_macro2::Span::mixed_site());
                locals.push((local.clone(), dimension(&value)));
                common.push(quote! { left: Some(#local) });
                common.push(quote! { right: Some(#local) });
                common.push(quote! { top: Some(#local) });
                common.push(quote! { bottom: Some(#local) });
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
    let outline = (!ir.outlines.is_empty()).then(|| {
        let fields = ir.outlines.iter().map(|entry| match entry {
            OutlineStyleEntry::Color(value) => {
                let value = optional_color(value);
                (format_ident!("outline_color"), quote!(Some(#value)))
            }
            OutlineStyleEntry::Width(value) => {
                let value = fixed(value);
                (format_ident!("outline_width"), quote!(Some(#value)))
            }
        });
        let outline = assign_fields(quote!(::mirui::ui::style::OutlineStyleFields), fields);
        quote! { outline: #outline, }
    });
    let aspect_ratio = ir.aspect_ratio.as_ref().map(|value| {
        let ratio = aspect_ratio_fixed(value);
        quote! { aspect_ratio: Some(#ratio), }
    });
    let common = quote! {
        ::mirui::ui::style::StyleFields {
            transform: #transform,
            #outline
            #aspect_ratio
            #(#common,)*
            ..::mirui::ui::style::StyleFields::EMPTY
        }
    };
    if dynamic {
        let preset = match (paragraph, button.is_empty()) {
            (None, true) => quote! { ::mirui::ui::StylePreset::from_common(#common) },
            (Some(paragraph), true) => {
                quote! { ::mirui::ui::StylePreset::from_text(#common, #paragraph) }
            }
            (None, false) => {
                let button = assign_fields(quote!(::mirui::ui::style::ButtonStyleFields), button);
                quote! { ::mirui::ui::StylePreset::from_button(#common, #button) }
            }
            (Some(_), false) => unreachable!("miril already rejects mixed text/button fields"),
        };
        let mut calls = Vec::new();
        for (index, entry) in ir.transitions.iter().enumerate() {
            if entry.slots.is_empty() {
                return Err(syn::Error::new(entry.key.span(), "unknown animation key"));
            }
            let name = syn::Ident::new(
                &format!("__mirui_transition_{index}"),
                proc_macro2::Span::mixed_site(),
            );
            let value = &entry.value;
            locals.push((name.clone(), quote!(#value)));
            for &slot in &entry.slots {
                let variant = format_ident!("{slot:?}");
                calls.push(quote!(.with_transition(::mirui::anim::AnimSlot::#variant, #name)));
            }
        }
        if let Some(enter) = &ir.enter {
            calls.push(quote!(.with_enter(#enter)));
        }
        if let Some(exit) = &ir.exit {
            calls.push(quote!(.with_exit(#exit)));
        }
        let bindings = locals
            .into_iter()
            .map(|(ident, expr)| quote! { let #ident = #expr; });
        return Ok(quote! {{ #(#bindings)* #preset #(#calls)* }});
    }
    let presence = presence_array(ir.enter.as_ref(), ir.exit.as_ref());
    let presence = presence.map_or_else(|| quote!(&[]), |entries| quote!(const { &#entries }));
    let transitions = if ir.transitions.is_empty() {
        quote!(&[])
    } else {
        let values = transition_array(&ir.transitions)?;
        quote!(const { &#values })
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

pub fn presence_array(enter: Option<&syn::Expr>, exit: Option<&syn::Expr>) -> Option<TokenStream> {
    if enter.is_none() && exit.is_none() {
        return None;
    }
    let enter = enter.map(|value| quote!((::mirui::anim::PresencePhase::Enter, #value),));
    let exit = exit.map(|value| quote!((::mirui::anim::PresencePhase::Exit, #value),));
    Some(quote!([#enter #exit]))
}

pub fn transition_array(entries: &[crate::anim::TransitionIr]) -> syn::Result<TokenStream> {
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

pub fn padding(value: &Expr) -> syn::Result<TokenStream> {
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
        other if dimension_ext_const(other).is_some() => {
            let dim = dimension_ext_const(other).expect("checked");
            Ok(quote! { ::mirui::ui::layout::Padding::from_dim(#dim) })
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

fn optional_align(value: &Expr, constant: bool) -> TokenStream {
    if matches!(value, Expr::Path(path) if path.path.is_ident("None")) {
        quote! { None }
    } else if matches!(
        value,
        Expr::Call(call) if matches!(&*call.func, Expr::Path(path) if path.path.is_ident("Some"))
    ) {
        quote! { #value }
    } else if constant || matches!(type_prefix(value).as_deref(), Some("AlignItems")) {
        quote! { Some(#value) }
    } else {
        quote! { ::core::convert::Into::into(#value) }
    }
}

fn aspect_ratio_fixed(value: &Expr) -> TokenStream {
    if matches!(type_prefix(value).as_deref(), Some("AspectRatio")) {
        quote! { (#value).value() }
    } else {
        fixed(value)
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

pub fn dimension_runtime(value: &Expr) -> TokenStream {
    dimension_ext_const(value).unwrap_or_else(|| quote! { ::mirui::types::Dimension::from(#value) })
}

fn dimension(value: &Expr) -> TokenStream {
    if let Some(folded) = dimension_ext_const(value) {
        return folded;
    }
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

/// Fold literal `DimensionExt` calls (`100.pct()`, `24.px()`, `1.em()`, `0.5.em()`, `(-8).px()`)
/// into `const`-evaluable `Dimension` expressions so `const style! { ... }` accepts them.
fn dimension_ext_const(value: &Expr) -> Option<TokenStream> {
    let Expr::MethodCall(call) = value else {
        return None;
    };
    if !call.args.is_empty() || call.turbofish.is_some() {
        return None;
    }
    let unit = call.method.to_string();
    if !matches!(unit.as_str(), "px" | "pct" | "em") {
        return None;
    }
    let mut recv = call.receiver.as_ref();
    while let Expr::Paren(p) = recv {
        recv = p.expr.as_ref();
    }
    let (neg, lit_expr) = match recv {
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => (true, u.expr.as_ref()),
        other => (false, other),
    };
    let Expr::Lit(ExprLit { lit, .. }) = lit_expr else {
        return None;
    };
    match lit {
        Lit::Int(number) if matches!(number.suffix(), "" | "i32" | "u16") => {
            let n = if neg {
                let inner = as_i32(number);
                quote! { -(#inner) }
            } else {
                as_i32(number)
            };
            Some(match unit.as_str() {
                "px" => quote! { ::mirui::types::Dimension::px(#n) },
                "pct" => quote! { ::mirui::types::Dimension::percent(#n) },
                "em" => quote! { ::mirui::types::Dimension::em(#n) },
                _ => unreachable!(),
            })
        }
        Lit::Float(number) if matches!(number.suffix(), "" | "f32") => {
            let f = if neg {
                quote! { -(#number) }
            } else {
                quote! { #number }
            };
            Some(match unit.as_str() {
                "px" => {
                    quote! { ::mirui::types::Dimension::Px(::mirui::types::Fixed::from_f32(#f)) }
                }
                "pct" => {
                    quote! { ::mirui::types::Dimension::Percent(::mirui::types::Fixed::from_f32(#f)) }
                }
                "em" => {
                    quote! { ::mirui::types::Dimension::Em(::mirui::types::Fixed::from_f32(#f)) }
                }
                _ => unreachable!(),
            })
        }
        _ => None,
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
