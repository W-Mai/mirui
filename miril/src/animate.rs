//! `#[animate]` arguments and bindings shared by `mirui-macros` and `mircc`.

use quote::ToTokens;
use syn::parse::{Parse, ParseStream};
use syn::{Ident, Token};

use crate::binding::{BindingSource, BindingSpec};

/// Arguments of `#[animate]`.
pub struct AnimateArgs {
    pub component: Ident,
    pub export: bool,
}

impl Parse for AnimateArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut component = None;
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
                "component" => {
                    if component.replace(input.parse()?).is_some() {
                        return Err(syn::Error::new(key.span(), "duplicate `component`"));
                    }
                }
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "unknown `#[animate]` argument; expected `component`",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        let component = component.ok_or_else(|| {
            input.error("`#[animate]` requires `component = MotionComponentName`")
        })?;
        Ok(Self {
            component,
            export: exported,
        })
    }
}

/// The motion component an animation generates is not available as a binding.
pub fn reject_motion_component_alias(
    motion_component: &Ident,
    bindings: &[BindingSpec],
) -> syn::Result<()> {
    for binding in bindings {
        let BindingSource::Component(component) = &binding.source else {
            continue;
        };
        if motion_component.to_token_stream().to_string()
            == component.ty.to_token_stream().to_string()
        {
            return Err(syn::Error::new(
                binding.syntax.span(),
                "the generated motion component cannot also be requested through `component!(...)`",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_bare_export_in_either_position() {
        assert!(syn::parse_str::<AnimateArgs>("export, component = Comp").is_ok());
        assert!(syn::parse_str::<AnimateArgs>("component = Comp, export").is_ok());
        assert!(syn::parse_str::<AnimateArgs>("component = Comp, export, export").is_err());
    }
}
