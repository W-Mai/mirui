//! Argument grammars of the macros accepted in expression position.

use syn::parse::{Parse, ParseStream};
use syn::{Expr, Token, Type};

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
