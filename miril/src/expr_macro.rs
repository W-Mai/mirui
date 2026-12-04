//! Argument grammars of the macros accepted in expression position.

use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Macro, Token, Type};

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
