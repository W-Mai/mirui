//! Shared `style!(...)` parser and normalizer built on `mirui-schema` + `xrune`.

use std::collections::BTreeSet;

use mirui_schema::style::{StyleFieldSpec, StyleTarget, fields_by_name};
use proc_macro2::{Span, TokenStream};
use syn::Expr;
use syn::spanned::Spanned;
use xrune::ds_node::ds_attr::DsAttrs;

#[derive(Clone)]
pub enum StyleEntryIr {
    Field {
        spec: &'static StyleFieldSpec,
        attr_name: String,
        value: Expr,
    },
    FrameSingle {
        value: Expr,
    },
    FramePair {
        width: Expr,
        height: Expr,
    },
    InsetSingle {
        value: Expr,
    },
    InsetPair {
        horizontal: Expr,
        vertical: Expr,
    },
    Border {
        color: Expr,
        width: Expr,
    },
    Gap {
        value: Expr,
    },
}

#[derive(Clone, Default)]
pub struct ParagraphOverridesIr {
    pub base: Option<Expr>,
    pub text_align: Option<Expr>,
    pub text_wrap: Option<Expr>,
    pub overflow: Option<Expr>,
    pub max_lines: Option<Expr>,
    pub line_height: Option<Expr>,
    pub span: Option<Span>,
}

impl ParagraphOverridesIr {
    pub fn is_present(&self) -> bool {
        self.base.is_some()
            || self.text_align.is_some()
            || self.text_wrap.is_some()
            || self.overflow.is_some()
            || self.max_lines.is_some()
            || self.line_height.is_some()
    }
}

#[derive(Clone)]
pub enum TransformStyleEntry {
    Field(&'static str, Expr),
    UniformScale(Expr),
}

#[derive(Clone)]
pub enum OutlineStyleEntry {
    Color(Expr),
    Width(Expr),
}

#[derive(Clone)]
pub struct StyleIr {
    pub common: Vec<StyleEntryIr>,
    pub enter: Option<Expr>,
    pub exit: Option<Expr>,
    pub transitions: Vec<crate::anim::TransitionIr>,
    pub transforms: Vec<TransformStyleEntry>,
    pub outlines: Vec<OutlineStyleEntry>,
    pub aspect_ratio: Option<Expr>,
    pub button: Vec<(&'static StyleFieldSpec, String, Expr)>,
    pub paragraph: ParagraphOverridesIr,
    pub implies_absolute_position: bool,
}

pub fn parse_style(input: TokenStream) -> syn::Result<StyleIr> {
    let input = crate::layout::preprocess(quote::quote! { (#input) })?;
    let attrs: DsAttrs = syn::parse2(input)?;
    let (enter, exit) = crate::anim::parse_presence(&attrs.attrs)?;
    let mut common = Vec::new();
    let mut transitions = Vec::new();
    let mut transforms = Vec::new();
    let mut outlines = Vec::new();
    let mut aspect_ratio = None;
    let mut button = Vec::new();
    let mut paragraph = ParagraphOverridesIr::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for attr in attrs.attrs {
        let value = attr.value;
        let name = attr
            .name
            .ok_or_else(|| syn::Error::new(value.span(), "expected a named style field"))?;
        if attr.reactive || crate::layout::is_layout_placeholder(&value) {
            return Err(syn::Error::new(
                name.span(),
                "use a Rust expression for the style field",
            ));
        }
        let key = name.to_string();
        if matches!(key.as_str(), "enter" | "exit") {
            continue;
        }
        if key == "animate" {
            if !seen.insert(key) {
                return Err(syn::Error::new(
                    name.span(),
                    "duplicate `animate` attribute",
                ));
            }
            transitions = crate::anim::parse_transitions(&value, false)?;
            continue;
        }
        let fields = crate::anim::transform_fields(&key);
        if !fields.is_empty() {
            if fields.iter().any(|field| !seen.insert((*field).to_owned())) {
                return Err(syn::Error::new(
                    name.span(),
                    "duplicate transform style field",
                ));
            }
            match (&value, fields) {
                (Expr::Tuple(pair), [x, y]) if pair.elems.len() == 2 => {
                    transforms.push(TransformStyleEntry::Field(x, pair.elems[0].clone()));
                    transforms.push(TransformStyleEntry::Field(y, pair.elems[1].clone()));
                }
                (_, [field]) => transforms.push(TransformStyleEntry::Field(field, value)),
                (_, [_, _]) if key == "scale" && !matches!(value, Expr::Tuple(_)) => {
                    transforms.push(TransformStyleEntry::UniformScale(value));
                }
                _ => {
                    return Err(syn::Error::new(
                        value.span(),
                        format!("`{key}` expects a two-element tuple"),
                    ));
                }
            }
            continue;
        }
        if key == "frame" {
            if !seen.insert("width".to_string()) || !seen.insert("height".to_string()) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match value {
                Expr::Tuple(tuple) => {
                    if tuple.elems.len() != 2 {
                        return Err(syn::Error::new(
                            tuple.span(),
                            "`frame` tuple must have exactly two elements: (width, height)",
                        ));
                    }
                    let mut elems = tuple.elems.into_iter();
                    common.push(StyleEntryIr::FramePair {
                        width: elems.next().unwrap(),
                        height: elems.next().unwrap(),
                    });
                }
                other => {
                    common.push(StyleEntryIr::FrameSingle { value: other });
                }
            }
            continue;
        }
        if key == "inset" {
            if !seen.insert("left".to_string())
                || !seen.insert("right".to_string())
                || !seen.insert("top".to_string())
                || !seen.insert("bottom".to_string())
            {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match value {
                Expr::Tuple(tuple) => {
                    if tuple.elems.len() != 2 {
                        return Err(syn::Error::new(
                            tuple.span(),
                            "`inset` tuple must have exactly two elements: (horizontal, vertical)",
                        ));
                    }
                    let mut elems = tuple.elems.into_iter();
                    common.push(StyleEntryIr::InsetPair {
                        horizontal: elems.next().unwrap(),
                        vertical: elems.next().unwrap(),
                    });
                }
                other => {
                    common.push(StyleEntryIr::InsetSingle { value: other });
                }
            }
            continue;
        }
        if key == "aspect_ratio" {
            if !seen.insert(key) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            aspect_ratio = Some(value);
            continue;
        }
        if key == "border" {
            if !seen.insert("border_color".to_string()) || !seen.insert("border_width".to_string())
            {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match value {
                Expr::Tuple(tuple) if tuple.elems.len() == 2 => {
                    let mut elems = tuple.elems.into_iter();
                    common.push(StyleEntryIr::Border {
                        color: elems.next().unwrap(),
                        width: elems.next().unwrap(),
                    });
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
        if key == "outline" {
            if !seen.insert("outline_color".to_string())
                || !seen.insert("outline_width".to_string())
            {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match value {
                Expr::Tuple(tuple) if tuple.elems.len() == 2 => {
                    let mut elems = tuple.elems.into_iter();
                    outlines.push(OutlineStyleEntry::Color(elems.next().unwrap()));
                    outlines.push(OutlineStyleEntry::Width(elems.next().unwrap()));
                }
                other => {
                    return Err(syn::Error::new(
                        other.span(),
                        "`outline` must be a two-element tuple: (color, width)",
                    ));
                }
            }
            continue;
        }
        if key == "outline_color" {
            if !seen.insert(key) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            outlines.push(OutlineStyleEntry::Color(value));
            continue;
        }
        if key == "outline_width" {
            if !seen.insert(key) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            outlines.push(OutlineStyleEntry::Width(value));
            continue;
        }
        if key == "gap" {
            if !seen.insert("row_gap".to_string()) || !seen.insert("column_gap".to_string()) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            common.push(StyleEntryIr::Gap { value });
            continue;
        }
        let mut resolved = fields_by_name(&key).peekable();
        if resolved.peek().is_none() {
            return Err(syn::Error::new(name.span(), "unknown style field"));
        }
        for spec in resolved {
            let key_for_duplicates = if matches!(
                key.as_str(),
                "line_height" | "text_align" | "text_wrap" | "overflow" | "max_lines"
            ) {
                key.clone()
            } else {
                spec.key.to_string()
            };
            if !seen.insert(key_for_duplicates) {
                return Err(syn::Error::new(name.span(), "duplicate style field"));
            }
            match spec.target {
                StyleTarget::Text => {
                    paragraph.span.get_or_insert(name.span());
                    match key.as_str() {
                        "text_align" => paragraph.text_align = Some(value.clone()),
                        "text_wrap" => paragraph.text_wrap = Some(value.clone()),
                        "overflow" => paragraph.overflow = Some(value.clone()),
                        "max_lines" => paragraph.max_lines = Some(value.clone()),
                        "line_height" => paragraph.line_height = Some(value.clone()),
                        _ => paragraph.base = Some(value.clone()),
                    }
                }
                StyleTarget::Button => button.push((spec, key.clone(), value.clone())),
                StyleTarget::Common | StyleTarget::Layout => {
                    common.push(StyleEntryIr::Field {
                        spec,
                        attr_name: key.clone(),
                        value: value.clone(),
                    });
                }
            }
        }
    }

    if paragraph.is_present() && !button.is_empty() {
        return Err(syn::Error::new(
            paragraph.span.unwrap_or_else(Span::call_site),
            "a preset's widget-specific fields must belong to the same widget type",
        ));
    }

    let implies_absolute_position =
        crate::resolve::implies_absolute_position(|name| seen.contains(name));

    Ok(StyleIr {
        common,
        enter,
        exit,
        transitions,
        transforms,
        outlines,
        aspect_ratio,
        button,
        paragraph,
        implies_absolute_position,
    })
}

#[cfg(test)]
#[path = "../tests/unit/style.rs"]
mod tests;
