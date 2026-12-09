//! `#[preview]` declaration rules shared by `mirui-macros`, `miril`, and `mircc`.

use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Attribute, Expr, ExprLit, ExprPath, ExprTuple, Ident, ItemFn, Lit, Path, Token};

/// Default preview viewport width when `size = (w, h)` is omitted.
pub const DEFAULT_PREVIEW_WIDTH: u16 = 320;
/// Default preview viewport height when `size = (w, h)` is omitted.
pub const DEFAULT_PREVIEW_HEIGHT: u16 = 240;

/// Parsed metadata for one `#[preview(...)]` attribute.
#[derive(Clone)]
pub struct PreviewAttrSpec {
    pub name: Option<String>,
    pub width: u16,
    pub height: u16,
    pub theme: Option<String>,
    pub locale: Option<String>,
    pub install: Option<Path>,
}

impl Default for PreviewAttrSpec {
    fn default() -> Self {
        Self {
            name: None,
            width: DEFAULT_PREVIEW_WIDTH,
            height: DEFAULT_PREVIEW_HEIGHT,
            theme: None,
            locale: None,
            install: None,
        }
    }
}

struct PreviewArgs(PreviewAttrSpec);

impl Parse for PreviewArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut spec = PreviewAttrSpec::default();
        let mut seen_name = false;
        let mut seen_size = false;
        let mut seen_theme = false;
        let mut seen_locale = false;
        let mut seen_install = false;

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            match key.to_string().as_str() {
                "name" => {
                    if seen_name {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `name` in `#[preview]`",
                        ));
                    }
                    seen_name = true;
                    let value: syn::LitStr = input.parse()?;
                    spec.name = Some(value.value());
                }
                "size" => {
                    if seen_size {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `size` in `#[preview]`",
                        ));
                    }
                    seen_size = true;
                    let tuple: ExprTuple = input.parse()?;
                    if tuple.elems.len() != 2 {
                        return Err(syn::Error::new(
                            tuple.span(),
                            "`size` in `#[preview]` expects a `(width, height)` tuple",
                        ));
                    }
                    let w = parse_positive_u16(&tuple.elems[0], "width")?;
                    let h = parse_positive_u16(&tuple.elems[1], "height")?;
                    spec.width = w;
                    spec.height = h;
                }
                "theme" => {
                    if seen_theme {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `theme` in `#[preview]`",
                        ));
                    }
                    seen_theme = true;
                    let value: syn::LitStr = input.parse()?;
                    spec.theme = Some(value.value());
                }
                "locale" => {
                    if seen_locale {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `locale` in `#[preview]`",
                        ));
                    }
                    seen_locale = true;
                    let value: syn::LitStr = input.parse()?;
                    spec.locale = Some(value.value());
                }
                "install" => {
                    if seen_install {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `install` in `#[preview]`",
                        ));
                    }
                    seen_install = true;
                    let expr: Expr = input.parse()?;
                    let Expr::Path(ExprPath {
                        attrs,
                        qself: None,
                        path,
                    }) = expr
                    else {
                        return Err(syn::Error::new(
                            expr.span(),
                            "`install` in `#[preview]` expects a function path such as `setup`",
                        ));
                    };
                    if !attrs.is_empty() {
                        return Err(syn::Error::new(
                            attrs[0].span(),
                            "`install` path cannot carry attributes",
                        ));
                    }
                    spec.install = Some(path);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown `#[preview]` option `{other}`; expected `name`, `size`, `theme`, `locale`, or `install`"
                        ),
                    ));
                }
            }
            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,` between `#[preview]` options"));
            }
        }

        Ok(Self(spec))
    }
}

fn parse_positive_u16(expr: &Expr, label: &str) -> syn::Result<u16> {
    let Expr::Lit(ExprLit {
        lit: Lit::Int(lit), ..
    }) = expr
    else {
        return Err(syn::Error::new(
            expr.span(),
            format!("`#[preview]` {label} must be a positive integer literal"),
        ));
    };
    let value: u16 = lit.base10_parse()?;
    if value == 0 {
        return Err(syn::Error::new(
            lit.span(),
            format!("`#[preview]` {label} must be greater than zero"),
        ));
    }
    Ok(value)
}

/// Parse the token stream inside a single `#[preview(...)]` attribute.
pub fn parse_preview_attr(arguments: &TokenStream) -> syn::Result<PreviewAttrSpec> {
    if arguments.is_empty() {
        return Ok(PreviewAttrSpec::default());
    }
    syn::parse2::<PreviewArgs>(arguments.clone()).map(|parsed| parsed.0)
}

/// Return `true` when an attribute path refers to `mirui::preview`.
pub fn is_preview_attr(attr: &Attribute) -> bool {
    let path = attr.path();
    let segments: Vec<String> = path
        .segments
        .iter()
        .map(|seg| seg.ident.to_string())
        .collect();
    matches!(
        segments
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
        ["preview"] | ["mirui", "preview"] | ["mirui", "prelude", "preview"]
    )
}

/// Parse the primary `#[preview(...)]` attribute and consume any stacked sibling
/// `#[preview(...)]` attributes remaining on `attrs`, preserving source order.
pub fn extract_preview_attrs(
    first_attr: &TokenStream,
    attrs: &mut Vec<Attribute>,
) -> syn::Result<Vec<PreviewAttrSpec>> {
    let mut specs = Vec::with_capacity(1);
    specs.push(parse_preview_attr(first_attr)?);

    let mut remaining = Vec::with_capacity(attrs.len());
    for attr in attrs.drain(..) {
        if is_preview_attr(&attr) {
            let tokens = match &attr.meta {
                syn::Meta::Path(_) => TokenStream::new(),
                syn::Meta::List(list) => list.tokens.clone(),
                syn::Meta::NameValue(nv) => {
                    return Err(syn::Error::new(
                        nv.span(),
                        "`#[preview]` expects `#[preview]` or `#[preview(name = ..., size = (w, h), ...)]`",
                    ));
                }
            };
            specs.push(parse_preview_attr(&tokens)?);
        } else {
            remaining.push(attr);
        }
    }
    *attrs = remaining;
    Ok(specs)
}

/// Validate that a `#[preview]` function has a supported signature.
pub fn validate_preview_signature(function: &ItemFn) -> syn::Result<()> {
    if function.sig.asyncness.is_some() {
        return Err(syn::Error::new(
            function.sig.asyncness.span(),
            "`#[preview]` does not support async functions",
        ));
    }
    if !function.sig.generics.params.is_empty() {
        return Err(syn::Error::new(
            function.sig.generics.span(),
            "`#[preview]` functions cannot be generic",
        ));
    }
    for input in &function.sig.inputs {
        match crate::compose_decl::parse_compose_input(input)? {
            crate::compose_decl::ComposeInput::Model {
                optional: false, ..
            } => {}
            crate::compose_decl::ComposeInput::Model { optional: true, .. } => {
                return Err(syn::Error::new(
                    input.span(),
                    "`#[preview]` model parameters cannot be optional",
                ));
            }
            crate::compose_decl::ComposeInput::Plain
            | crate::compose_decl::ComposeInput::Prop { .. } => {
                return Err(syn::Error::new(
                    input.span(),
                    "`#[preview]` functions only accept `model!(T)` parameters or no parameters",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use quote::quote;

    #[test]
    fn parses_bare_and_full_preview_attrs() {
        let bare = parse_preview_attr(&TokenStream::new()).unwrap();
        assert_eq!(bare.width, DEFAULT_PREVIEW_WIDTH);
        assert_eq!(bare.height, DEFAULT_PREVIEW_HEIGHT);
        assert!(bare.name.is_none());

        let full = parse_preview_attr(&quote! {
            name = "Counter · Dark",
            size = (240, 160),
            theme = "dark",
            locale = "zh-CN",
            install = setup_preview,
        })
        .unwrap();
        assert_eq!(full.name.as_deref(), Some("Counter · Dark"));
        assert_eq!((full.width, full.height), (240, 160));
        assert_eq!(full.theme.as_deref(), Some("dark"));
        assert_eq!(full.locale.as_deref(), Some("zh-CN"));
        assert!(full.install.is_some());
    }

    #[test]
    fn extracts_stacked_preview_attributes() {
        let mut func: ItemFn = syn::parse_quote! {
            #[preview(name = "Dark", size = (400, 200), theme = "dark")]
            #[allow(dead_code)]
            fn card() -> Entity { todo!() }
        };
        let specs = extract_preview_attrs(
            &quote!(name = "Light", size = (240, 160), theme = "light"),
            &mut func.attrs,
        )
        .unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].name.as_deref(), Some("Light"));
        assert_eq!(specs[1].name.as_deref(), Some("Dark"));
        assert_eq!(func.attrs.len(), 1);
    }

    #[test]
    fn rejects_zero_size_and_unknown_option() {
        assert!(parse_preview_attr(&quote!(size = (0, 100))).is_err());
        assert!(parse_preview_attr(&quote!(bogus = 1)).is_err());
    }
}
