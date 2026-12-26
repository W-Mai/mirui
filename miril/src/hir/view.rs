//! `#[view(component = C, ...)]` parsing and validation for the typed front end.
//!
//! Mirrors the native `mirui-macros` `#[view]` grammar (`component`, `name`,
//! `priority`, `invalidation`) and parameter roles (`paint!()`, `entity!()`,
//! `component!()`, read-only `res!`, read-only `query!`, and `model!` field or
//! module watches), rejecting native-only hooks (`attach`, `input`, `systems`)
//! with actionable diagnostics.

use std::collections::BTreeSet;

use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, FnArg, Ident, ItemFn, LitStr, Member, Pat, ReturnType, Token, Type, bracketed};

use crate::binding::{
    BindingAccess, BindingCardinality, BindingInvalidation, ModelRole, RoleKind, VIEW_ROLES,
    is_projection, parse_model_projection, parse_query_role, parse_resource_role,
};
use crate::compose::QueryIr;
use crate::diag::{Diagnostic, Diagnostics, FileId, Span, codes};

/// A validated `#[view]` item ready for typechecking and Section 20 lowering.
#[derive(Clone)]
pub struct ParsedView {
    pub component: Type,
    pub name: String,
    pub priority: Expr,
    pub layout_invalidation: bool,
    pub params: Vec<ViewParam>,
}

/// One validated parameter of a `#[view]` function.
#[derive(Clone)]
pub struct ViewParam {
    pub name: Ident,
    pub span: proc_macro2::Span,
    pub kind: ViewParamKind,
}

#[derive(Clone)]
pub enum ViewParamKind {
    Paint,
    Entity,
    Component,
    Resource {
        ty: Type,
        optional: bool,
    },
    Query(QueryIr),
    ModelField {
        field: Member,
        optional: bool,
        watches: Vec<Ident>,
    },
    ModuleModel {
        ty: Type,
        watches: Vec<Ident>,
    },
}

struct ViewArgs {
    component: Option<Type>,
    name: Option<LitStr>,
    priority: Option<Expr>,
    invalidation: Option<BindingInvalidation>,
    native_only: Vec<(Ident, &'static str)>,
}

impl Parse for ViewArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut component = None;
        let mut name = None;
        let mut priority = None;
        let mut invalidation = None;
        let mut native_only = Vec::new();

        while !input.is_empty() {
            let key = input.parse::<Ident>()?;
            match key.to_string().as_str() {
                "component" => {
                    input.parse::<Token![=]>()?;
                    if component.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `component`"));
                    }
                }
                "name" => {
                    input.parse::<Token![=]>()?;
                    if name.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `name`"));
                    }
                }
                "priority" => {
                    input.parse::<Token![=]>()?;
                    if priority.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `priority`"));
                    }
                }
                "invalidation" => {
                    input.parse::<Token![=]>()?;
                    let policy = input.parse::<Ident>().map_err(|_| {
                        syn::Error::new(input.span(), "`invalidation` expects `Visual` or `Layout`")
                    })?;
                    if input.peek(Token![::]) {
                        return Err(syn::Error::new(
                            input.span(),
                            "`invalidation` expects the bare name `Visual` or `Layout`",
                        ));
                    }
                    let policy = match policy.to_string().as_str() {
                        "Visual" => BindingInvalidation::Visual,
                        "Layout" => BindingInvalidation::Layout,
                        _ => {
                            return Err(syn::Error::new(
                                policy.span(),
                                "unknown View invalidation; expected `Visual` or `Layout`",
                            ));
                        }
                    };
                    if invalidation.replace(policy).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `invalidation`"));
                    }
                }
                "attach" => {
                    input.parse::<Token![=]>()?;
                    let _: Expr = input.parse()?;
                    native_only.push((
                        key,
                        "initialize module components in `#[compose]` or a `#[system]`, or keep the view in native Rust",
                    ));
                }
                "input" => {
                    input.parse::<Token![=]>()?;
                    let _: Expr = input.parse()?;
                    native_only.push((
                        key,
                        "attach `on Tap` / `on Drag` handlers in `#[compose]`, or keep custom input views in native Rust",
                    ));
                }
                "systems" => {
                    input.parse::<Token![=]>()?;
                    let content;
                    bracketed!(content in input);
                    let _: syn::punctuated::Punctuated<Expr, Token![,]> =
                        content.parse_terminated(Expr::parse, Token![,])?;
                    native_only.push((
                        key,
                        "register module `#[system]` functions in `#[install]` instead of `#[view(systems = [...])]`",
                    ));
                }
                "phase" => {
                    input.parse::<Token![=]>()?;
                    let phase = input.parse::<Ident>().map_err(|_| {
                        syn::Error::new(
                            input.span(),
                            "`phase` expects `BeforeChildren` or `AfterChildren`",
                        )
                    })?;
                    if input.peek(Token![::]) {
                        return Err(syn::Error::new(
                            input.span(),
                            "`phase` expects the bare name `BeforeChildren` or `AfterChildren`",
                        ));
                    }
                    match phase.to_string().as_str() {
                        "BeforeChildren" => {}
                        "AfterChildren" => {
                            native_only.push((
                                key,
                                "`phase = AfterChildren` is native-only; keep post-children overlay views in native Rust",
                            ));
                        }
                        _ => {
                            return Err(syn::Error::new(
                                phase.span(),
                                "unknown View paint phase; expected `BeforeChildren` or `AfterChildren`",
                            ));
                        }
                    }
                }
                "retire" => {
                    input.parse::<Token![=]>()?;
                    let _: Expr = input.parse()?;
                    native_only.push((
                        key,
                        "`retire` hooks are native-only; clean up module state in a `#[system]` or keep the view in native Rust",
                    ));
                }
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "unknown `#[view]` argument; expected `component`, `name`, `priority`, `invalidation`, `phase`, `attach`, `input`, or `systems`",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(Self {
            component,
            name,
            priority,
            invalidation,
            native_only,
        })
    }
}

struct EmptyRole;

impl Parse for EmptyRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            Ok(Self)
        } else {
            Err(input.error("capability roles do not accept arguments"))
        }
    }
}

/// Parse `model!(...)` in a `#[view]` parameter: component field projections
/// (`component.field[, watch(..)]`, `optional component.field[, watch(..)]`)
/// and module model watches (`M[, watch(..)]`).
enum ViewModelRole {
    Field {
        field: Member,
        optional: bool,
        watches: Vec<Ident>,
    },
    Module {
        ty: Box<Type>,
        optional: bool,
        watches: Vec<Ident>,
    },
}

mod keyword {
    syn::custom_keyword!(optional);
}

impl Parse for ViewModelRole {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.is_empty() {
            return Err(input.error("`model!` expects a model type or component field projection"));
        }
        let optional = if input.peek(keyword::optional) {
            input.parse::<keyword::optional>()?;
            if input.peek(Token![mut]) {
                let mutable = input.parse::<Token![mut]>()?;
                return Err(syn::Error::new(
                    mutable.span,
                    "optional mutable model bindings are not supported",
                ));
            }
            true
        } else {
            false
        };
        if is_projection(input) {
            let cardinality = if optional {
                BindingCardinality::Optional
            } else {
                BindingCardinality::Required
            };
            let ModelRole::ViewComponentField {
                field,
                watch_selectors,
                ..
            } = parse_model_projection(input, cardinality)?
            else {
                unreachable!("parse_model_projection returns ViewComponentField")
            };
            return Ok(Self::Field {
                field,
                optional,
                watches: watch_selectors,
            });
        }
        let ty = input.parse::<Type>()?;
        let mut watches = Vec::new();
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
            let watch = input.parse::<Ident>()?;
            if watch != "watch" {
                return Err(syn::Error::new(
                    watch.span(),
                    "model bindings in `#[view]` only accept `watch(...)` after the model type",
                ));
            }
            let content;
            syn::parenthesized!(content in input);
            let selectors = content.parse_terminated(Ident::parse, Token![,])?;
            if selectors.is_empty() {
                return Err(content.error("`watch(...)` requires at least one getter"));
            }
            for selector in selectors {
                if watches.iter().any(|current| current == &selector) {
                    return Err(syn::Error::new(selector.span(), "duplicate watch selector"));
                }
                watches.push(selector);
            }
        }
        if !input.is_empty() {
            return Err(input.error("unexpected tokens after `model!` binding"));
        }
        Ok(Self::Module {
            ty: Box::new(ty),
            optional,
            watches,
        })
    }
}

/// Parse and validate a `#[view]` function, recording diagnostics on `diags`.
pub fn parse(f: &ItemFn, file: FileId, diags: &mut Diagnostics) -> Option<ParsedView> {
    let view_attr = f.attrs.iter().find(|a| {
        a.path()
            .segments
            .last()
            .is_some_and(|seg| seg.ident == "view")
    })?;
    let attr_span = Span::of_node(file, view_attr);

    if super::ROLE_ATTRS
        .iter()
        .any(|r| *r != "view" && super::has_attr(&f.attrs, r))
    {
        diags.push(
            Diagnostic::error(
                codes::UNSUPPORTED_ITEM,
                attr_span,
                "`#[view]` cannot be combined with another mirui role attribute",
            )
            .help("keep `#[view]` on its own paint function"),
        );
        return None;
    }

    let sig = &f.sig;
    let sig_err = if let Some(t) = sig.constness {
        Some((t.span(), "views cannot be `const`"))
    } else if let Some(t) = sig.asyncness {
        Some((t.span(), "views cannot be async"))
    } else if let Some(t) = sig.unsafety {
        Some((t.span(), "views cannot be unsafe"))
    } else if let Some(abi) = &sig.abi {
        Some((abi.span(), "views cannot declare an ABI"))
    } else if let Some(v) = &sig.variadic {
        Some((v.span(), "views cannot be variadic"))
    } else if !sig.generics.params.is_empty() {
        Some((
            sig.generics.span(),
            "generic `#[view]` functions are not supported in dynamic modules",
        ))
    } else if !matches!(sig.output, ReturnType::Default) {
        Some((sig.output.span(), "views return `()` implicitly"))
    } else {
        None
    };
    if let Some((sp, msg)) = sig_err {
        diags.error(codes::UNSUPPORTED_ITEM, Span::of(file, sp), msg);
        return None;
    }

    let args = match &view_attr.meta {
        syn::Meta::List(list) => match syn::parse2::<ViewArgs>(list.tokens.clone()) {
            Ok(args) => args,
            Err(err) => {
                diags.error(
                    codes::UNSUPPORTED_ITEM,
                    Span::of(file, err.span()),
                    err.to_string(),
                );
                return None;
            }
        },
        _ => {
            diags.push(
                Diagnostic::error(
                    codes::UNSUPPORTED_ITEM,
                    attr_span,
                    "`#[view]` requires `component = T`",
                )
                .help("write `#[view(component = MyComponent)]`"),
            );
            return None;
        }
    };

    let mut had_error = false;
    for (key, help) in &args.native_only {
        diags.push(
            Diagnostic::error(
                codes::UNSUPPORTED_ITEM,
                Span::of(file, key.span()),
                format!("`#[view]` `{key}` is not supported in dynamic modules"),
            )
            .help(*help),
        );
        had_error = true;
    }

    let Some(component) = args.component else {
        diags.push(
            Diagnostic::error(
                codes::UNSUPPORTED_ITEM,
                attr_span,
                "`#[view]` requires `component = T`",
            )
            .help("write `#[view(component = MyComponent)]`"),
        );
        return None;
    };

    let mut params = Vec::with_capacity(sig.inputs.len());
    let mut seen_names = BTreeSet::new();
    let mut seen_component = false;
    let mut seen_paint = false;
    let mut seen_entity = false;
    let mut seen_watches = BTreeSet::new();

    for input in &sig.inputs {
        let FnArg::Typed(pt) = input else {
            diags.error(
                codes::UNSUPPORTED_ITEM,
                Span::of_node(file, input),
                "views cannot have a receiver; use a named binding parameter",
            );
            had_error = true;
            continue;
        };
        if let Some(attr) = pt.attrs.first() {
            diags.error(
                codes::UNSUPPORTED_ITEM,
                Span::of_node(file, attr),
                "View binding parameters do not accept attributes",
            );
            had_error = true;
            continue;
        }
        let Pat::Ident(pi) = pt.pat.as_ref() else {
            diags.error(
                codes::UNSUPPORTED_PATTERN,
                Span::of_node(file, &pt.pat),
                "View binding parameters must use a plain identifier",
            );
            had_error = true;
            continue;
        };
        if pi.by_ref.is_some() || pi.mutability.is_some() || pi.subpat.is_some() {
            diags.error(
                codes::UNSUPPORTED_PATTERN,
                Span::of_node(file, &pt.pat),
                "View binding parameters must use a plain identifier",
            );
            had_error = true;
            continue;
        }
        let name = pi.ident.clone();
        if !seen_names.insert(name.to_string()) {
            diags.error(
                codes::UNSUPPORTED_ITEM,
                Span::of(file, name.span()),
                format!("view binding `{name}` is declared more than once"),
            );
            had_error = true;
            continue;
        }
        let (role, type_role) = match VIEW_ROLES.parse_required(
            &pt.ty,
            "#[view]",
            "View parameters",
        ) {
            Ok(parsed) => parsed,
            Err(err) => {
                diags.push(
                        Diagnostic::error(
                            codes::UNSUPPORTED_ITEM,
                            Span::of(file, err.span()),
                            err.to_string(),
                        )
                        .help("use `paint!()`, `entity!()`, `component!()`, `res!(T)`, `query!(...)`, or `model!(...)`"),
                    );
                had_error = true;
                continue;
            }
        };
        let pspan = type_role.span();
        let kind = match role {
            RoleKind::Paint => {
                if let Err(err) = type_role.mac.parse_body::<EmptyRole>() {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, err.span()),
                        err.to_string(),
                    );
                    had_error = true;
                    continue;
                }
                if seen_paint {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, pspan),
                        "`#[view]` accepts at most one `paint!()` parameter",
                    );
                    had_error = true;
                    continue;
                }
                seen_paint = true;
                ViewParamKind::Paint
            }
            RoleKind::Entity => {
                if let Err(err) = type_role.mac.parse_body::<EmptyRole>() {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, err.span()),
                        err.to_string(),
                    );
                    had_error = true;
                    continue;
                }
                if seen_entity {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, pspan),
                        "`#[view]` accepts at most one `entity!()` parameter",
                    );
                    had_error = true;
                    continue;
                }
                seen_entity = true;
                ViewParamKind::Entity
            }
            RoleKind::Component => {
                if let Err(err) = type_role.mac.parse_body::<EmptyRole>() {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, err.span()),
                        "View `component!()` does not accept a type; declare `component = T` in `#[view(...)]`",
                    );
                    let _ = err;
                    had_error = true;
                    continue;
                }
                if seen_component {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, pspan),
                        "`#[view]` accepts at most one `component!()` parameter",
                    );
                    had_error = true;
                    continue;
                }
                seen_component = true;
                ViewParamKind::Component
            }
            RoleKind::Res => match parse_resource_role(name.clone(), type_role) {
                Ok(binding) => {
                    if binding.access != BindingAccess::Read {
                        diags.push(
                            Diagnostic::error(
                                codes::UNSUPPORTED_ITEM,
                                Span::of(file, pspan),
                                "views cannot mutably borrow a resource",
                            )
                            .help("take the resource read-only with `res!(T)`"),
                        );
                        had_error = true;
                        continue;
                    }
                    let crate::binding::BindingSource::Resource(res) = binding.source else {
                        unreachable!("parse_resource_role yields Resource")
                    };
                    ViewParamKind::Resource {
                        ty: res.ty,
                        optional: binding.cardinality == BindingCardinality::Optional,
                    }
                }
                Err(err) => {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, err.span()),
                        err.to_string(),
                    );
                    had_error = true;
                    continue;
                }
            },
            RoleKind::Query => match parse_query_role(name.clone(), type_role.clone()) {
                Ok(binding) => {
                    if binding.access != BindingAccess::Read {
                        diags.push(
                            Diagnostic::error(
                                codes::UNSUPPORTED_ITEM,
                                Span::of(file, pspan),
                                "views cannot mutably borrow query components",
                            )
                            .help("remove `mut` from the `query!` component"),
                        );
                        had_error = true;
                        continue;
                    }
                    match type_role.mac.parse_body::<QueryIr>() {
                        Ok(q) => ViewParamKind::Query(q),
                        Err(err) => {
                            diags.error(
                                codes::UNSUPPORTED_ITEM,
                                Span::of(file, err.span()),
                                err.to_string(),
                            );
                            had_error = true;
                            continue;
                        }
                    }
                }
                Err(err) => {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, err.span()),
                        err.to_string(),
                    );
                    had_error = true;
                    continue;
                }
            },
            RoleKind::Model => match type_role.mac.parse_body::<ViewModelRole>() {
                Ok(ViewModelRole::Field {
                    field,
                    optional,
                    watches,
                }) => {
                    let field_key = quote::ToTokens::to_token_stream(&field).to_string();
                    for sel in &watches {
                        if !seen_watches.insert((format!("component.{field_key}"), sel.to_string()))
                        {
                            diags.error(
                                codes::UNSUPPORTED_ITEM,
                                Span::of(file, sel.span()),
                                format!(
                                    "View watch `{field_key}.{sel}` is declared more than once"
                                ),
                            );
                            had_error = true;
                        }
                    }
                    ViewParamKind::ModelField {
                        field,
                        optional,
                        watches,
                    }
                }
                Ok(ViewModelRole::Module {
                    ty,
                    optional,
                    watches,
                }) => {
                    if optional {
                        diags.push(
                            Diagnostic::error(
                                codes::UNSUPPORTED_ITEM,
                                Span::of(file, pspan),
                                "module model bindings in `#[view]` cannot be `optional`",
                            )
                            .help("use `model!(M, watch(..))`, or `model!(optional component.field, watch(..))` for an optional component handle"),
                        );
                        had_error = true;
                        continue;
                    }
                    let ty_key = quote::ToTokens::to_token_stream(&ty).to_string();
                    for sel in &watches {
                        if !seen_watches.insert((format!("model:{ty_key}"), sel.to_string())) {
                            diags.error(
                                codes::UNSUPPORTED_ITEM,
                                Span::of(file, sel.span()),
                                format!("View watch `{ty_key}.{sel}` is declared more than once"),
                            );
                            had_error = true;
                        }
                    }
                    ViewParamKind::ModuleModel { ty: *ty, watches }
                }
                Err(err) => {
                    diags.error(
                        codes::UNSUPPORTED_ITEM,
                        Span::of(file, err.span()),
                        err.to_string(),
                    );
                    had_error = true;
                    continue;
                }
            },
            _ => unreachable!("VIEW_ROLES admitted an unsupported role"),
        };
        params.push(ViewParam {
            name,
            span: pspan,
            kind,
        });
    }

    if had_error {
        return None;
    }

    Some(ParsedView {
        component,
        name: args
            .name
            .map_or_else(|| f.sig.ident.to_string(), |lit| lit.value()),
        priority: args.priority.unwrap_or_else(|| syn::parse_quote!(60u8)),
        layout_invalidation: args.invalidation == Some(BindingInvalidation::Layout),
        params,
    })
}
