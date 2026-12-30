//! `#[preview]` declaration rules shared by `mirui-macros`, `miril`, and `mircc`.

use proc_macro2::TokenStream;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Attribute, Expr, ExprLit, ExprPath, ExprTuple, Ident, ItemFn, Lit, Path, Token};

/// Default preview viewport width when `size = (w, h)` is omitted.
pub const DEFAULT_PREVIEW_WIDTH: u16 = 320;
/// Default preview viewport height when `size = (w, h)` is omitted.
pub const DEFAULT_PREVIEW_HEIGHT: u16 = 240;

/// Pixel format specified in `#[preview(format = "...")]`, aligned with `mirui::render::texture::ColorFormat`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewFormat {
    Rgba8888 = 0,
    Bgra8888 = 1,
    Rgb888 = 2,
    Rgb565 = 3,
    Rgb565Swapped = 4,
}

impl PreviewFormat {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rgba8888" | "rgba" => Some(Self::Rgba8888),
            "bgra8888" | "bgra" => Some(Self::Bgra8888),
            "rgb888" | "rgb24" => Some(Self::Rgb888),
            "rgb565" | "565" => Some(Self::Rgb565),
            "rgb565-swapped" | "rgb565_swapped" | "rgb565-be" | "rgb565be" | "565be" => {
                Some(Self::Rgb565Swapped)
            }
            _ => None,
        }
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Rgba8888),
            1 => Some(Self::Bgra8888),
            2 => Some(Self::Rgb888),
            3 => Some(Self::Rgb565),
            4 => Some(Self::Rgb565Swapped),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba8888 => "rgba8888",
            Self::Bgra8888 => "bgra8888",
            Self::Rgb888 => "rgb888",
            Self::Rgb565 => "rgb565",
            Self::Rgb565Swapped => "rgb565-swapped",
        }
    }
}

/// Minimum allowed `dpr` Q8.8 value (`0.25x`).
pub const MIN_PREVIEW_SCALE_Q8: u16 = 64;
/// Maximum allowed `dpr` Q8.8 value (`8.0x`).
pub const MAX_PREVIEW_SCALE_Q8: u16 = 2048;

/// Parsed metadata for one `#[preview(...)]` attribute.
#[derive(Clone)]
pub struct PreviewAttrSpec {
    pub name: Option<String>,
    pub width: u16,
    pub height: u16,
    pub theme: Option<String>,
    pub locale: Option<String>,
    pub install: Option<Path>,
    /// Optional HiDPI scale in Q8.8 fixed point (`0` = unspecified / `1.0x`, `512` = `2.0x`).
    pub scale_q8: u16,
    /// Optional physical glass corner radius in logical pixels (`0` = sharp rectangle).
    pub screen_radius: u16,
    /// Optional straight-edge cover-glass occlusion insets `[top, right, bottom, left]`.
    pub screen_insets: [u16; 4],
    /// Optional explicit safe-area insets override (`None` = auto-derive via `DisplayContour`).
    pub safe_insets: Option<[u16; 4]>,
    /// Optional simulated target framebuffer pixel format.
    pub format: Option<PreviewFormat>,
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
            scale_q8: 0,
            screen_radius: 0,
            screen_insets: [0; 4],
            safe_insets: None,
            format: None,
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
        let mut seen_dpr = false;
        let mut seen_radius = false;
        let mut seen_screen_insets = false;
        let mut seen_safe_insets = false;
        let mut seen_format = false;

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
                "dpr" => {
                    if seen_dpr {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `dpr` in `#[preview]`",
                        ));
                    }
                    seen_dpr = true;
                    let expr: Expr = input.parse()?;
                    spec.scale_q8 = parse_dpr_q8(&expr)?;
                }
                "radius" => {
                    if seen_radius {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `radius` in `#[preview]`",
                        ));
                    }
                    seen_radius = true;
                    let expr: Expr = input.parse()?;
                    spec.screen_radius = parse_nonneg_u16(&expr, "radius")?;
                }
                "screen_insets" => {
                    if seen_screen_insets {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `screen_insets` in `#[preview]`",
                        ));
                    }
                    seen_screen_insets = true;
                    let expr: Expr = input.parse()?;
                    spec.screen_insets = parse_insets_u16(&expr, "screen_insets")?;
                }
                "safe_insets" => {
                    if seen_safe_insets {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `safe_insets` in `#[preview]`",
                        ));
                    }
                    seen_safe_insets = true;
                    let expr: Expr = input.parse()?;
                    spec.safe_insets = Some(parse_insets_u16(&expr, "safe_insets")?);
                }
                "format" => {
                    if seen_format {
                        return Err(syn::Error::new(
                            key.span(),
                            "duplicate `format` in `#[preview]`",
                        ));
                    }
                    seen_format = true;
                    let value: syn::LitStr = input.parse()?;
                    let raw = value.value();
                    spec.format = Some(PreviewFormat::parse(&raw).ok_or_else(|| {
                        syn::Error::new(
                            value.span(),
                            format!(
                                "invalid `format` `{raw}` in `#[preview]`; expected `rgba8888`, `bgra8888`, `rgb888`, `rgb565`, or `rgb565-swapped`"
                            ),
                        )
                    })?);
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown `#[preview]` option `{other}`; expected `name`, `size`, `dpr`, `radius`, `screen_insets`, `safe_insets`, `format`, `theme`, `locale`, or `install`"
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

fn parse_nonneg_u16(expr: &Expr, label: &str) -> syn::Result<u16> {
    let Expr::Lit(ExprLit {
        lit: Lit::Int(lit), ..
    }) = expr
    else {
        return Err(syn::Error::new(
            expr.span(),
            format!("`#[preview]` {label} must be a non-negative integer literal"),
        ));
    };
    lit.base10_parse()
}

fn parse_dpr_q8(expr: &Expr) -> syn::Result<u16> {
    let value: f64 = match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Float(lit),
            ..
        }) => lit.base10_parse()?,
        Expr::Lit(ExprLit {
            lit: Lit::Int(lit), ..
        }) => f64::from(lit.base10_parse::<u16>()?),
        _ => {
            return Err(syn::Error::new(
                expr.span(),
                "`#[preview]` dpr must be a positive number literal (e.g. `2.0` or `2`)",
            ));
        }
    };
    if !value.is_finite() || !(0.25..=8.0).contains(&value) {
        return Err(syn::Error::new(
            expr.span(),
            "`#[preview]` dpr must be in `0.25..=8.0`",
        ));
    }
    let q8 = (value * 256.0).round() as u16;
    Ok(q8.clamp(MIN_PREVIEW_SCALE_Q8, MAX_PREVIEW_SCALE_Q8))
}

fn parse_insets_u16(expr: &Expr, label: &str) -> syn::Result<[u16; 4]> {
    match expr {
        Expr::Lit(_) => {
            let v = parse_nonneg_u16(expr, label)?;
            Ok([v, v, v, v])
        }
        Expr::Tuple(tuple) => match tuple.elems.len() {
            2 => {
                let v = parse_nonneg_u16(&tuple.elems[0], label)?;
                let h = parse_nonneg_u16(&tuple.elems[1], label)?;
                Ok([v, h, v, h])
            }
            4 => Ok([
                parse_nonneg_u16(&tuple.elems[0], label)?,
                parse_nonneg_u16(&tuple.elems[1], label)?,
                parse_nonneg_u16(&tuple.elems[2], label)?,
                parse_nonneg_u16(&tuple.elems[3], label)?,
            ]),
            _ => Err(syn::Error::new(
                tuple.span(),
                format!(
                    "`{label}` in `#[preview]` expects `n`, `(v, h)`, or `(top, right, bottom, left)`"
                ),
            )),
        },
        _ => Err(syn::Error::new(
            expr.span(),
            format!(
                "`{label}` in `#[preview]` expects `n`, `(v, h)`, or `(top, right, bottom, left)`"
            ),
        )),
    }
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

/// Lightweight preview metadata discovered directly from source text (for IDE CodeLens / CLI).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredPreview {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub fn_name: String,
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub theme: Option<String>,
    pub locale: Option<String>,
    pub install: Option<String>,
    pub scale_q8: u16,
    pub screen_radius: u16,
    pub screen_insets: [u16; 4],
    pub safe_insets: Option<[u16; 4]>,
    pub format: Option<PreviewFormat>,
}

/// Discover all `#[preview(...)]` declarations in `source` without running full type inference.
///
/// Uses `syn::parse_file` when the file is syntactically valid and falls back to a fast
/// fault-tolerant attribute scanner when the user is mid-edit so IDE CodeLens does not disappear.
pub fn discover_previews_in_str(file: &str, source: &str) -> Vec<DiscoveredPreview> {
    if let Ok(parsed) = syn::parse_file(source) {
        let mut out = Vec::new();
        collect_previews_from_items(file, &parsed.items, &mut out);
        return out;
    }
    discover_previews_tolerant(file, source)
}

fn collect_previews_from_items(file: &str, items: &[syn::Item], out: &mut Vec<DiscoveredPreview>) {
    for item in items {
        match item {
            syn::Item::Fn(item_fn) => {
                let fn_name = item_fn.sig.ident.to_string();
                for attr in &item_fn.attrs {
                    if !is_preview_attr(attr) {
                        continue;
                    }
                    let tokens = match &attr.meta {
                        syn::Meta::Path(_) => TokenStream::new(),
                        syn::Meta::List(list) => list.tokens.clone(),
                        syn::Meta::NameValue(_) => continue,
                    };
                    let Ok(spec) = parse_preview_attr(&tokens) else {
                        continue;
                    };
                    let start = attr.span().start();
                    out.push(DiscoveredPreview {
                        file: file.to_string(),
                        line: start.line as u32,
                        col: start.column as u32 + 1,
                        fn_name: fn_name.clone(),
                        name: spec.name.unwrap_or_else(|| fn_name.clone()),
                        width: spec.width,
                        height: spec.height,
                        theme: spec.theme,
                        locale: spec.locale,
                        install: spec.install.map(|p| {
                            p.segments
                                .iter()
                                .map(|s| s.ident.to_string())
                                .collect::<Vec<_>>()
                                .join("::")
                        }),
                        scale_q8: spec.scale_q8,
                        screen_radius: spec.screen_radius,
                        screen_insets: spec.screen_insets,
                        safe_insets: spec.safe_insets,
                        format: spec.format,
                    });
                }
            }
            syn::Item::Mod(item_mod) => {
                if let Some((_, sub_items)) = &item_mod.content {
                    collect_previews_from_items(file, sub_items, out);
                }
            }
            _ => {}
        }
    }
}

/// Fault-tolerant fallback scanner for files currently containing syntax errors mid-edit.
fn discover_previews_tolerant(file: &str, source: &str) -> Vec<DiscoveredPreview> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    let mut pending: Vec<(u32, u32, PreviewAttrSpec)> = Vec::new();

    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim_start();
        let col = (raw.len() - trimmed.len()) as u32 + 1;
        let line_no = idx as u32 + 1;

        if let Some(after_hash) = trimmed.strip_prefix("#[") {
            if let Some(rest) = after_hash
                .strip_prefix("preview")
                .or_else(|| after_hash.strip_prefix("mirui::preview"))
                .or_else(|| after_hash.strip_prefix("mirui::prelude::preview"))
            {
                let rest = rest.trim_start();
                if rest.starts_with(']') {
                    pending.push((line_no, col, PreviewAttrSpec::default()));
                    continue;
                }
                if let Some(inner_start) = rest.strip_prefix('(')
                    && let Some(end) = inner_start.rfind(")]")
                {
                    let inner = &inner_start[..end];
                    let spec = inner
                        .parse::<TokenStream>()
                        .ok()
                        .and_then(|ts| parse_preview_attr(&ts).ok())
                        .unwrap_or_default();
                    pending.push((line_no, col, spec));
                    continue;
                }
            }
            continue;
        }

        if pending.is_empty() || trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }

        if let Some(fn_name) = extract_fn_ident_from_line(trimmed) {
            for (attr_line, attr_col, spec) in pending.drain(..) {
                out.push(DiscoveredPreview {
                    file: file.to_string(),
                    line: attr_line,
                    col: attr_col,
                    fn_name: fn_name.clone(),
                    name: spec.name.unwrap_or_else(|| fn_name.clone()),
                    width: spec.width,
                    height: spec.height,
                    theme: spec.theme,
                    locale: spec.locale,
                    install: spec.install.map(|p| {
                        p.segments
                            .iter()
                            .map(|s| s.ident.to_string())
                            .collect::<Vec<_>>()
                            .join("::")
                    }),
                    scale_q8: spec.scale_q8,
                    screen_radius: spec.screen_radius,
                    screen_insets: spec.screen_insets,
                    safe_insets: spec.safe_insets,
                    format: spec.format,
                });
            }
        } else {
            pending.clear();
        }
    }

    out
}

fn extract_fn_ident_from_line(trimmed: &str) -> Option<String> {
    let mut rest = trimmed;
    loop {
        if let Some(r) = rest.strip_prefix("pub") {
            let r = r.trim_start();
            if let Some(after_vis) = r.strip_prefix('(')
                && let Some(close) = after_vis.find(')')
            {
                rest = after_vis[close + 1..].trim_start();
                continue;
            }
            rest = r;
            continue;
        }
        if let Some(r) = rest.strip_prefix("fn ") {
            let ident: String = r
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            return (!ident.is_empty()).then_some(ident);
        }
        return None;
    }
}

#[cfg(test)]
#[path = "../tests/unit/preview_decl.rs"]
mod tests;
