//! Normalized IR for `#[compose]` / `#[compose(export)]` functions and role parameters.

use proc_macro2::Span;
use quote::ToTokens;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Block, FnArg, Ident, ItemFn, Pat, ReturnType, Token, Type};

mod keyword {
    syn::custom_keyword!(optional);
    syn::custom_keyword!(with);
    syn::custom_keyword!(without);
}

pub const MAX_QUERY_ARITY: usize = 8;

#[derive(Clone)]
pub enum QueryItemIr {
    Entity(Ident),
    Component {
        ty: Box<Type>,
        mutable: bool,
        optional: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryFilterKind {
    With,
    Without,
}

#[derive(Clone)]
pub struct QueryFilterIr {
    pub kind: QueryFilterKind,
    pub ty: Type,
}

/// Index into the matching query item or filter vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryDriver {
    Item(usize),
    WithFilter(usize),
}

#[derive(Clone)]
pub struct QueryIr {
    pub items: Vec<QueryItemIr>,
    pub filters: Vec<QueryFilterIr>,
    /// The first required component item, otherwise the first `with` filter.
    pub driver: QueryDriver,
}

impl QueryIr {
    pub fn with_types(&self) -> impl Iterator<Item = &Type> {
        self.filters
            .iter()
            .filter(|f| f.kind == QueryFilterKind::With)
            .map(|f| &f.ty)
    }

    pub fn without_types(&self) -> impl Iterator<Item = &Type> {
        self.filters
            .iter()
            .filter(|f| f.kind == QueryFilterKind::Without)
            .map(|f| &f.ty)
    }
}

impl Parse for QueryIr {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut items = Vec::new();
        let mut entity_seen = false;
        while !input.is_empty() && !input.peek(Token![;]) {
            let item = parse_query_item(input)?;
            if items.len() == MAX_QUERY_ARITY {
                return Err(syn::Error::new(
                    query_item_span(&item),
                    format!("`query!` supports at most {MAX_QUERY_ARITY} returned items"),
                ));
            }
            if let QueryItemIr::Entity(entity) = &item {
                if entity_seen {
                    return Err(syn::Error::new(
                        entity.span(),
                        "`Entity` may appear at most once in a query",
                    ));
                }
                entity_seen = true;
            }
            items.push(item);

            if input.is_empty() || input.peek(Token![;]) {
                break;
            }
            input.parse::<Token![,]>()?;
        }

        if items.is_empty() {
            return Err(input.error("`query!` requires at least one returned item"));
        }

        let mut filters = Vec::new();
        if input.peek(Token![;]) {
            input.parse::<Token![;]>()?;
        }
        while !input.is_empty() {
            let (kind, keyword_span) = if input.peek(keyword::with) {
                let keyword = input.parse::<keyword::with>()?;
                (QueryFilterKind::With, keyword.span)
            } else if input.peek(keyword::without) {
                let keyword = input.parse::<keyword::without>()?;
                (QueryFilterKind::Without, keyword.span)
            } else {
                return Err(syn::Error::new(
                    input.span(),
                    "unknown query filter; expected `with T;` or `without T;`",
                ));
            };
            let ty = input.parse::<Type>().map_err(|error| {
                syn::Error::new(
                    error.span(),
                    "query filters require a component type after `with` or `without`",
                )
            })?;
            if filters.len() == MAX_QUERY_ARITY {
                return Err(syn::Error::new(
                    keyword_span,
                    format!("`query!` supports at most {MAX_QUERY_ARITY} filters"),
                ));
            }
            reject_duplicate_filter(&filters, kind, &ty)?;
            filters.push(QueryFilterIr { kind, ty });
            if !input.peek(Token![;]) {
                return Err(input.error("query filters must end with `;`"));
            }
            input.parse::<Token![;]>()?;
        }

        let driver = items
            .iter()
            .enumerate()
            .find_map(|(index, item)| match item {
                QueryItemIr::Component {
                    optional: false, ..
                } => Some(QueryDriver::Item(index)),
                _ => None,
            })
            .or_else(|| {
                filters
                    .iter()
                    .enumerate()
                    .find_map(|(index, filter)| {
                        (filter.kind == QueryFilterKind::With)
                            .then_some(QueryDriver::WithFilter(index))
                    })
            })
            .ok_or_else(|| {
                syn::Error::new(
                    query_items_span(&items),
                    "`query!` needs a required component item or `with` filter to drive iteration; `Entity`, optional items, and `without` filters cannot drive a query",
                )
            })?;
        Ok(Self {
            items,
            filters,
            driver,
        })
    }
}

fn parse_query_item(input: ParseStream<'_>) -> syn::Result<QueryItemIr> {
    let (mutable, optional) = if input.peek(keyword::optional) {
        input.parse::<keyword::optional>()?;
        if input.peek(Token![mut]) {
            let mutable = input.parse::<Token![mut]>()?;
            return Err(syn::Error::new(
                mutable.span,
                "optional mutable query items are not supported; use `optional T` or `mut T`",
            ));
        }
        (false, true)
    } else if input.peek(Token![mut]) {
        let mutable = input.parse::<Token![mut]>()?;
        if input.peek(keyword::optional) {
            return Err(syn::Error::new(
                mutable.span,
                "optional mutable query items are not supported; use `optional T` or `mut T`",
            ));
        }
        (true, false)
    } else {
        (false, false)
    };
    let ty = input.parse::<Type>()?;
    if let Some(entity) = entity_ident(&ty) {
        if mutable || optional {
            return Err(syn::Error::new_spanned(
                ty,
                "`Entity` cannot be `mut` or `optional` in a query",
            ));
        }
        Ok(QueryItemIr::Entity(entity.clone()))
    } else {
        Ok(QueryItemIr::Component {
            ty: Box::new(ty),
            mutable,
            optional,
        })
    }
}

fn entity_ident(ty: &Type) -> Option<&Ident> {
    let Type::Path(path) = ty else {
        return None;
    };
    if path.qself.is_some() || path.path.leading_colon.is_some() || path.path.segments.len() != 1 {
        return None;
    }
    let segment = path.path.segments.first()?;
    matches!(segment.arguments, syn::PathArguments::None)
        .then_some(&segment.ident)
        .filter(|ident| *ident == "Entity")
}

fn reject_duplicate_filter(
    filters: &[QueryFilterIr],
    kind: QueryFilterKind,
    ty: &Type,
) -> syn::Result<()> {
    let key = ty.to_token_stream().to_string();
    let Some(previous) = filters
        .iter()
        .find(|filter| filter.ty.to_token_stream().to_string() == key)
    else {
        return Ok(());
    };

    let message = if previous.kind == kind {
        let keyword = match kind {
            QueryFilterKind::With => "with",
            QueryFilterKind::Without => "without",
        };
        format!("duplicate `{keyword}` filter for `{key}`")
    } else {
        format!("query component `{key}` cannot appear in both `with` and `without` filters")
    };
    Err(syn::Error::new_spanned(ty, message))
}

fn query_item_span(item: &QueryItemIr) -> Span {
    match item {
        QueryItemIr::Entity(entity) => entity.span(),
        QueryItemIr::Component { ty, .. } => ty.span(),
    }
}

fn query_items_span(items: &[QueryItemIr]) -> Span {
    items
        .first()
        .map(query_item_span)
        .unwrap_or_else(Span::call_site)
}

#[derive(Clone)]
pub enum ComposeParamKind {
    Plain(Type),
    ModelRead(Type),
    ModelMut(Type),
    ModelOptional(Type),
    ResourceRead(Type),
    ResourceMut(Type),
    ResourceOptional(Type),
    Prop(Type),
    Query(QueryIr),
    Commands,
    Motion,
    Component { ty: Type, mutable: bool },
    Entity,
    Event(Type),
}

#[derive(Clone)]
pub struct ComposeParamIr {
    pub name: Ident,
    pub kind: ComposeParamKind,
}

#[derive(Clone)]
pub struct ComposeFnIr {
    pub name: Ident,
    pub exported: bool,
    pub params: Vec<ComposeParamIr>,
    pub return_ty: ReturnType,
    pub body: Block,
}

pub fn parse_role_type(ty: &Type) -> syn::Result<ComposeParamKind> {
    let Type::Macro(mac) = ty else {
        return Ok(ComposeParamKind::Plain(ty.clone()));
    };
    let Some(ident) = mac.mac.path.get_ident() else {
        return Ok(ComposeParamKind::Plain(ty.clone()));
    };
    let name = ident.to_string();
    let tokens = mac.mac.tokens.clone();
    if matches!(
        name.as_str(),
        "query" | "commands" | "entity" | "event" | "res" | "motion" | "component"
    ) && !matches!(mac.mac.delimiter, syn::MacroDelimiter::Paren(_))
    {
        return Err(syn::Error::new_spanned(
            mac,
            "binding roles use parentheses",
        ));
    }
    match name.as_str() {
        "query" => syn::parse2(tokens).map(ComposeParamKind::Query),
        "commands" if tokens.is_empty() => Ok(ComposeParamKind::Commands),
        "entity" if tokens.is_empty() => Ok(ComposeParamKind::Entity),
        "motion" if tokens.is_empty() => Ok(ComposeParamKind::Motion),
        "component" => syn::parse::Parser::parse2(
            |input: syn::parse::ParseStream| {
                let mutable = input.parse::<Option<syn::Token![mut]>>()?.is_some();
                Ok(ComposeParamKind::Component {
                    ty: input.parse()?,
                    mutable,
                })
            },
            tokens,
        ),
        "commands" | "entity" | "motion" => {
            Err(syn::Error::new_spanned(mac, "role takes no arguments"))
        }
        "event" => syn::parse2(tokens).map(ComposeParamKind::Event),
        "model" => {
            let mut iter = tokens.into_iter().peekable();
            let mode = iter.peek().map(ToString::to_string);
            match mode.as_deref() {
                Some("mut") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ModelMut(inner))
                }
                Some("optional") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ModelOptional(inner))
                }
                _ => {
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ModelRead(inner))
                }
            }
        }
        "res" => {
            let mut iter = tokens.into_iter().peekable();
            let mode = iter.peek().map(ToString::to_string);
            match mode.as_deref() {
                Some("mut") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ResourceMut(inner))
                }
                Some("optional") => {
                    iter.next();
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ResourceOptional(inner))
                }
                _ => {
                    let inner: Type = syn::parse2(iter.collect())?;
                    Ok(ComposeParamKind::ResourceRead(inner))
                }
            }
        }
        "prop" => {
            let inner: Type = syn::parse2(tokens)?;
            Ok(ComposeParamKind::Prop(inner))
        }
        _ => Ok(ComposeParamKind::Plain(ty.clone())),
    }
}

pub fn parse_compose_fn(item: &ItemFn, exported: bool) -> syn::Result<ComposeFnIr> {
    let mut params = Vec::with_capacity(item.sig.inputs.len());
    for arg in &item.sig.inputs {
        let FnArg::Typed(pat_ty) = arg else {
            return Err(syn::Error::new_spanned(
                arg,
                "`#[compose]` functions cannot take `self`",
            ));
        };
        let Pat::Ident(pat_ident) = pat_ty.pat.as_ref() else {
            return Err(syn::Error::new_spanned(
                &pat_ty.pat,
                "`#[compose]` parameters must be simple identifiers",
            ));
        };
        params.push(ComposeParamIr {
            name: pat_ident.ident.clone(),
            kind: parse_role_type(&pat_ty.ty)?,
        });
    }
    Ok(ComposeFnIr {
        name: item.sig.ident.clone(),
        exported,
        params,
        return_ty: item.sig.output.clone(),
        body: (*item.block).clone(),
    })
}
