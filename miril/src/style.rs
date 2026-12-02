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
pub struct StyleIr {
    pub common: Vec<StyleEntryIr>,
    pub enter: Option<Expr>,
    pub exit: Option<Expr>,
    pub transitions: Vec<crate::anim::TransitionIr>,
    pub transforms: Vec<TransformStyleEntry>,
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
        (seen.contains("left") || seen.contains("top")) && !seen.contains("position");

    Ok(StyleIr {
        common,
        enter,
        exit,
        transitions,
        transforms,
        button,
        paragraph,
        implies_absolute_position,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::{ToTokens, quote};

    #[test]
    fn parses_static_presence_and_rejects_duplicate_and_bound_values() {
        let style =
            parse_style(quote!(enter: SNAPPY.slide_px(0, 12), exit: SNAPPY.fade())).unwrap();
        assert_eq!(
            style.enter.unwrap().into_token_stream().to_string(),
            quote!(SNAPPY.slide_px(0, 12)).to_string()
        );
        assert_eq!(
            style.exit.unwrap().into_token_stream().to_string(),
            quote!(SNAPPY.fade()).to_string()
        );
        for (input, diagnostic) in [
            (quote!(enter: a, enter: b), "duplicate `enter`"),
            (quote!(exit: a, exit: b), "duplicate `exit`"),
            (
                quote!(enter: ${ a }),
                "`enter` requires a static Rust expression",
            ),
            (
                quote!(exit: @height { height }),
                "`exit` requires a static Rust expression",
            ),
        ] {
            let error = parse_style(input).err().unwrap().to_string();
            assert!(error.contains(diagnostic), "{error}");
        }
    }

    #[test]
    fn parses_shorthands_and_absolute_position_inference() {
        let ir =
            parse_style(quote!(frame: (120, 40), gap: 8, left: 10, bg_color: ColorToken::Surface))
                .unwrap();
        assert_eq!(ir.common.len(), 4);
        assert!(ir.implies_absolute_position);
        assert!(!ir.paragraph.is_present());
        assert!(ir.button.is_empty());
    }

    #[test]
    fn rejects_mixed_text_and_button_fields() {
        let err = parse_style(quote!(line_height: 14, normal_color: ColorToken::Primary))
            .err()
            .unwrap();
        assert!(err.to_string().contains("same widget type"));
    }
}
