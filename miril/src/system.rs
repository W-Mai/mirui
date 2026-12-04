//! `#[system]` arguments and signature shared by `mirui-macros` and `mircc`.

use mirui_schema::system::SystemSlot;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Ident, ItemFn, LitStr, ReturnType, Token, Type, bracketed};

/// Arguments of `#[system]`.
pub struct SystemArgs {
    pub name: Option<LitStr>,
    pub order: Ident,
    pub expect: Vec<Type>,
    pub export: bool,
}

impl Parse for SystemArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut name = None;
        let mut order = None;
        let mut expect = None;
        let mut exported = false;
        while !input.is_empty() {
            let key = input.parse::<Ident>()?;
            if key == "export" {
                if core::mem::replace(&mut exported, true) {
                    return Err(syn::Error::new(key.span(), "duplicate `export`"));
                }
                if !input.is_empty() {
                    input.parse::<Token![,]>()?;
                }
                continue;
            }
            input.parse::<Token![=]>()?;
            match key.to_string().as_str() {
                "name" => {
                    if name.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `name`"));
                    }
                }
                "order" => {
                    let slot = input.parse::<Ident>().map_err(|_| {
                        syn::Error::new(
                            input.span(),
                            "`order` expects a SystemSlot name such as `Animation`",
                        )
                    })?;
                    if input.peek(Token![::]) {
                        return Err(syn::Error::new(
                            input.span(),
                            "`order` expects a bare SystemSlot name such as `Animation`",
                        ));
                    }
                    validate_slot(&slot)?;
                    if order.replace(slot).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `order`"));
                    }
                }
                "expect" => {
                    if expect.is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `expect`"));
                    }
                    let types = if input.peek(syn::token::Bracket) {
                        let content;
                        bracketed!(content in input);
                        content
                            .parse_terminated(Type::parse, Token![,])?
                            .into_iter()
                            .collect()
                    } else {
                        vec![input.parse()?]
                    };
                    if types.is_empty() {
                        return Err(syn::Error::new(key.span(), "`expect` cannot be empty"));
                    }
                    expect = Some(types);
                }
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "unknown `#[system]` argument; expected `name`, `order`, or `expect`",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(Self {
            name,
            order: order.unwrap_or_else(|| Ident::new("Normal", input.span())),
            expect: expect.unwrap_or_default(),
            export: exported,
        })
    }
}

fn validate_slot(slot: &Ident) -> syn::Result<()> {
    if SystemSlot::from_name(&slot.to_string()).is_some() {
        return Ok(());
    }
    let names: Vec<_> = SystemSlot::ALL.iter().map(|slot| slot.name()).collect();
    let (last, rest) = names.split_last().expect("scheduling slots");
    Err(syn::Error::new(
        slot.span(),
        format!(
            "unknown SystemSlot; expected {}, or {last}",
            rest.join(", ")
        ),
    ))
}

/// Signature shape a `#[system]` function must have.
pub fn validate_system_signature(function: &ItemFn) -> syn::Result<()> {
    let signature = &function.sig;
    if let Some(token) = signature.constness {
        return Err(syn::Error::new(token.span(), "systems cannot be `const`"));
    }
    if let Some(token) = signature.asyncness {
        return Err(syn::Error::new(token.span(), "systems cannot be async"));
    }
    if let Some(token) = signature.unsafety {
        return Err(syn::Error::new(token.span(), "systems cannot be unsafe"));
    }
    if let Some(abi) = &signature.abi {
        return Err(syn::Error::new_spanned(
            abi,
            "systems cannot declare an ABI",
        ));
    }
    if !signature.generics.params.is_empty() || signature.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &signature.generics,
            "systems cannot be generic",
        ));
    }
    if let Some(variadic) = &signature.variadic {
        return Err(syn::Error::new_spanned(
            variadic,
            "systems cannot be variadic",
        ));
    }
    if !matches!(signature.output, ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            &signature.output,
            "systems return `()` implicitly",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_bare_export_in_either_position() {
        assert!(syn::parse_str::<SystemArgs>("export, order = Animation").is_ok());
        assert!(syn::parse_str::<SystemArgs>("order = Animation, export").is_ok());
        assert!(syn::parse_str::<SystemArgs>("order = Animation, export, export").is_err());
    }
}
