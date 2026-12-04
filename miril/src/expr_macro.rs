//! Argument grammars of the macros accepted in expression position.

use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Macro, Pat, Token, Type};

/// `com!(entity, Component)`.
pub struct ComponentRead {
    pub entity: Expr,
    pub component: Type,
}

impl Parse for ComponentRead {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let entity = input.parse()?;
        input.parse::<Token![,]>()?;
        let component = input.parse()?;
        Ok(Self { entity, component })
    }
}

/// `animated!(transition, expr)`.
pub struct Animated {
    pub transition: Expr,
    pub value: Expr,
}

pub fn parse_animated(call: &Macro) -> syn::Result<Animated> {
    let args = call.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)?;
    let mut args = args.into_iter();
    match (args.next(), args.next(), args.next()) {
        (Some(transition), Some(value), None) => Ok(Animated { transition, value }),
        _ => Err(syn::Error::new_spanned(
            call,
            "expected `animated!(transition, expr)`",
        )),
    }
}

/// `matches!(value, pattern if guard)`.
pub struct Matches {
    pub value: Expr,
    pub pattern: Pat,
    pub guard: Option<Expr>,
}

impl Parse for Matches {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let value = input.parse()?;
        input.parse::<Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        let guard = if input.peek(Token![if]) {
            input.parse::<Token![if]>()?;
            Some(input.parse()?)
        } else {
            None
        };
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
        Ok(Self {
            value,
            pattern,
            guard,
        })
    }
}
