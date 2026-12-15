//! Parse a complete function call. The explicit occurrence of the target
//! denotes the unmodified request and is not an edge back to the output.
use syn::{
    Ident, Meta, Path, Token, Type,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

pub struct Call {
    pub function: Path,
    pub arguments: Vec<Ident>,
}

#[derive(Default)]
pub struct Property {
    pub kind: Option<Type>,
    pub constraint: Option<Call>,
}

impl Property {
    pub fn parse_meta(meta: &Meta) -> syn::Result<Self> {
        match meta {
            Meta::Path(_) => Ok(Self::default()),
            Meta::List(list) => list.parse_args(),
            _ => Err(syn::Error::new_spanned(
                meta,
                "expected #[property] or #[property(...)]",
            )),
        }
    }

    pub fn change(&self) -> Option<&'static str> {
        match &self.kind {
            None => Some("Visual"),
            Some(Type::Path(ty)) if ty.qself.is_none() => {
                let name = ty.path.get_ident()?;
                if name == "layout" {
                    Some("Layout")
                } else if name == "transform" {
                    Some("Transform")
                } else if name == "visual" {
                    Some("Visual")
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

impl Parse for Property {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut prop = Self::default();
        if input.is_empty() {
            return Err(input.error("expected a property type or constraint"));
        }
        while !input.is_empty() {
            if input.peek(syn::Ident) && input.peek2(Token![=]) {
                let key: Ident = input.parse()?;
                if key != "constrain" {
                    return Err(syn::Error::new(key.span(), "unknown property option"));
                }
                if prop.constraint.is_some() {
                    return Err(syn::Error::new(key.span(), "duplicate property constraint"));
                }
                input.parse::<Token![=]>()?;
                let function = input.parse()?;
                let args;
                syn::parenthesized!(args in input);
                let arguments = Punctuated::<Ident, Token![,]>::parse_terminated(&args)?;
                prop.constraint = Some(Call {
                    function,
                    arguments: arguments.into_iter().collect(),
                });
            } else if prop.kind.is_none() {
                prop.kind = Some(input.parse()?);
            } else {
                return Err(input.error("expected constrain = function(field, ...)"));
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(prop)
    }
}

pub struct Member {
    pub name: Ident,
    pub ty: Type,
    pub change: &'static str,
    pub constraint: Option<Call>,
}

/// Return participating fields once, in declaration order, even for
/// several outputs sharing the same bounds.
pub fn members(fields: &syn::FieldsNamed) -> syn::Result<Vec<Member>> {
    let mut direct = Vec::new();
    let mut used = std::collections::BTreeSet::new();
    for field in &fields.named {
        let Some(attr) = field.attrs.iter().find(|a| a.path().is_ident("property")) else {
            continue;
        };
        let prop = Property::parse_meta(&attr.meta)?;
        let Some(change) = prop.change() else {
            if prop.constraint.is_some() {
                return Err(syn::Error::new_spanned(
                    attr,
                    "a custom Property controls its own writes",
                ));
            }
            continue;
        };
        let name = field.ident.as_ref().expect("named field");
        if let Some(call) = &prop.constraint {
            let mut names = std::collections::BTreeSet::new();
            for arg in &call.arguments {
                if !names.insert(arg.to_string()) {
                    return Err(syn::Error::new(arg.span(), "duplicate constraint argument"));
                }
            }
            if !names.contains(&name.to_string()) {
                return Err(syn::Error::new_spanned(
                    &call.function,
                    format!("pass the requested value `{name}` explicitly"),
                ));
            }
            used.extend(names);
        }
        direct.push(Member {
            name: name.clone(),
            ty: field.ty.clone(),
            change,
            constraint: prop.constraint,
        });
    }
    direct.retain(|m| used.contains(&m.name.to_string()));
    for m in &direct {
        if let Some(call) = &m.constraint {
            for arg in &call.arguments {
                if *arg == m.name {
                    continue;
                }
                let Some(other) = direct.iter().find(|x| x.name == *arg) else {
                    return Err(syn::Error::new(
                        arg.span(),
                        format!(
                            "expected a direct #[property] field named `{arg}` on this component"
                        ),
                    ));
                };
                if other.constraint.is_some() {
                    return Err(syn::Error::new(
                        arg.span(),
                        "a constraint cannot read another constrained output",
                    ));
                }
            }
        }
    }
    Ok(direct)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(fields: &str) -> syn::Result<Vec<Member>> {
        members(&syn::parse_str(fields)?)
    }

    #[test]
    fn extracts_members_without_reordering_function_arguments() {
        let fields = parse(
            "{
            #[property] max: i32,
            #[property(layout, constrain = Self::limit(min, value, max))] value: i32,
            #[property] min: i32,
            #[property(Custom)] other: u32
        }",
        )
        .unwrap();
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[1].change, "Layout");
        let call = fields[1].constraint.as_ref().unwrap();
        assert_eq!(
            call.arguments
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["min", "value", "max"]
        );
    }

    #[test]
    fn rejects_ambiguous_targets_non_fields_and_expressions() {
        for attr in [
            "constrain = Self::limit(max)",
            "constrain = Self::limit(value, max, max)",
            "constrain = Self::limit(value, other)",
            "constrain = Self::limit(value, missing)",
            "constrain = Self::limit(value + 1, max)",
            "constrain = Self::limit(value, Self::max())",
            "Custom, constrain = Self::limit(value, max)",
            "constrain = f(value), constrain = g(value)",
        ] {
            let fields =
                format!("{{ #[property({attr})] value: i32, #[property] max: i32, other: i32 }}");
            assert!(parse(&fields).is_err(), "{attr}");
        }
        assert!(
            parse(
                "{
            #[property(constrain = f(a, b))] a: i32,
            #[property(constrain = g(b, a))] b: i32
        }"
            )
            .is_err()
        );
    }
}
