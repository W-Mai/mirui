//! `#[timer]` arguments and signature shared by `mirui-macros` and `mircc`.

use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{Expr, Ident, ItemFn, ReturnType, Token};

/// Schedule declared by `#[timer]`.
#[derive(Clone)]
pub enum TimerScheduleIr {
    After(Expr),
    Every(Expr),
    Repeat { count: Expr, period: Expr },
    Until { deadline: Expr, period: Expr },
}

/// Arguments of `#[timer]`.
pub struct TimerArgs {
    pub schedule: TimerScheduleIr,
    pub export: bool,
}

impl Parse for TimerArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut schedule = None;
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
            if schedule.is_some() {
                return Err(syn::Error::new(
                    key.span(),
                    "timer schedule forms are mutually exclusive; choose exactly one of `after`, `every`, `repeat`, or `until`",
                ));
            }
            schedule = Some(match key.to_string().as_str() {
                "after" => TimerScheduleIr::After(input.parse()?),
                "every" => TimerScheduleIr::Every(input.parse()?),
                "repeat" => {
                    let (count, period) = parse_pair(input, "repeat", "count, period")?;
                    TimerScheduleIr::Repeat { count, period }
                }
                "until" => {
                    let (deadline, period) = parse_pair(input, "until", "deadline, period")?;
                    TimerScheduleIr::Until { deadline, period }
                }
                _ => {
                    return Err(syn::Error::new(
                        key.span(),
                        "unknown timer schedule; expected `after`, `every`, `repeat`, or `until`",
                    ));
                }
            });
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        let schedule = schedule.ok_or_else(|| {
            input.error(
                "`#[timer]` requires exactly one schedule: `after = ms`, `every = ms`, `repeat = (count, ms)`, or `until = (deadline, ms)`",
            )
        })?;
        Ok(Self {
            schedule,
            export: exported,
        })
    }
}

fn parse_pair(input: ParseStream<'_>, schedule: &str, expected: &str) -> syn::Result<(Expr, Expr)> {
    let content;
    syn::parenthesized!(content in input);
    let first = content.parse::<Expr>()?;
    content.parse::<Token![,]>().map_err(|_| {
        syn::Error::new(
            content.span(),
            format!("`{schedule}` expects `({expected})`"),
        )
    })?;
    let second = content.parse::<Expr>()?;
    if content.peek(Token![,]) {
        content.parse::<Token![,]>()?;
    }
    if !content.is_empty() {
        return Err(content.error(format!("`{schedule}` expects exactly `({expected})`")));
    }
    Ok((first, second))
}

/// Signature shape a `#[timer]` function must have.
pub fn validate_timer_signature(function: &ItemFn) -> syn::Result<()> {
    let signature = &function.sig;
    if let Some(token) = signature.constness {
        return Err(syn::Error::new(token.span(), "timers cannot be `const`"));
    }
    if let Some(token) = signature.asyncness {
        return Err(syn::Error::new(token.span(), "timers cannot be async"));
    }
    if let Some(token) = signature.unsafety {
        return Err(syn::Error::new(token.span(), "timers cannot be unsafe"));
    }
    if let Some(abi) = &signature.abi {
        return Err(syn::Error::new_spanned(abi, "timers cannot declare an ABI"));
    }
    if !signature.generics.params.is_empty() || signature.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &signature.generics,
            "timers cannot be generic",
        ));
    }
    if let Some(variadic) = &signature.variadic {
        return Err(syn::Error::new_spanned(
            variadic,
            "timers cannot be variadic",
        ));
    }
    if !matches!(signature.output, ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            &signature.output,
            "timers return `()` implicitly",
        ));
    }
    Ok(())
}
