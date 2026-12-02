//! Module-level IR parsed from Rust source files or `#[mirui::module]` blocks for `mircc`.

use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Block, Expr, File, Ident, Item, ItemConst, ItemEnum, ItemFn, ItemStruct, ItemUse,
    Meta, Token,
};

use crate::compose::{ComposeFnIr, ComposeParamIr, parse_compose_fn};
use crate::model::{ModelImplIr, ModelStructIr, parse_model_impl, parse_model_struct};

#[derive(Clone)]
pub enum TimerScheduleIr {
    After(Expr),
    Every(Expr),
    Repeat { count: Expr, period: Expr },
    Until { deadline: Expr, period: Expr },
}

#[derive(Clone)]
pub struct TimerFnIr {
    pub name: Ident,
    pub schedule: TimerScheduleIr,
    pub params: Vec<ComposeParamIr>,
    pub body: Block,
}

#[derive(Clone, Default)]
pub struct ModuleIr {
    pub uses: Vec<ItemUse>,
    pub consts: Vec<ItemConst>,
    pub enums: Vec<ItemEnum>,
    pub plain_structs: Vec<ItemStruct>,
    pub models: Vec<ModelStructIr>,
    pub model_impls: Vec<ModelImplIr>,
    pub composes: Vec<ComposeFnIr>,
    pub timers: Vec<TimerFnIr>,
    pub helper_fns: Vec<ItemFn>,
    pub submodules: Vec<syn::Ident>,
}

struct ParsedTimerArgs(TimerScheduleIr);

impl Parse for ParsedTimerArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let key: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        let schedule = match key.to_string().as_str() {
            "after" => TimerScheduleIr::After(input.parse()?),
            "every" => TimerScheduleIr::Every(input.parse()?),
            "repeat" => {
                let content;
                syn::parenthesized!(content in input);
                let count: Expr = content.parse()?;
                content.parse::<Token![,]>()?;
                let period: Expr = content.parse()?;
                if !content.is_empty() {
                    let _ = content.parse::<Token![,]>();
                }
                TimerScheduleIr::Repeat { count, period }
            }
            "until" => {
                let content;
                syn::parenthesized!(content in input);
                let deadline: Expr = content.parse()?;
                content.parse::<Token![,]>()?;
                let period: Expr = content.parse()?;
                if !content.is_empty() {
                    let _ = content.parse::<Token![,]>();
                }
                TimerScheduleIr::Until { deadline, period }
            }
            _ => {
                return Err(syn::Error::new(
                    key.span(),
                    "unknown `#[timer]` schedule; expected `after`, `every`, `repeat`, or `until`",
                ));
            }
        };
        if !input.is_empty() {
            let _ = input.parse::<Token![,]>();
        }
        Ok(Self(schedule))
    }
}

fn parse_timer_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<TimerFnIr> {
    let ParsedTimerArgs(schedule) = attr.parse_args()?;
    let compose_like = parse_compose_fn(item_fn, false)?;
    Ok(TimerFnIr {
        name: compose_like.name,
        schedule,
        params: compose_like.params,
        body: compose_like.body,
    })
}

fn attr_is(attr: &Attribute, expected: &str) -> bool {
    attr.path()
        .segments
        .last()
        .is_some_and(|seg| seg.ident == expected)
}

fn attr_has_export(attr: &Attribute) -> bool {
    let Meta::List(list) = &attr.meta else {
        return false;
    };
    list.tokens
        .to_string()
        .split(',')
        .any(|part| part.trim() == "export")
}

pub fn parse_module_str(source: &str) -> syn::Result<ModuleIr> {
    let file: File = syn::parse_str(source)?;
    parse_module_items(&file.items)
}

pub fn parse_module_items(items: &[Item]) -> syn::Result<ModuleIr> {
    let mut module = ModuleIr::default();
    for item in items {
        match item {
            Item::Use(item_use) => module.uses.push(item_use.clone()),
            Item::Const(item_const) => module.consts.push(item_const.clone()),
            Item::Enum(item_enum) => module.enums.push(item_enum.clone()),
            Item::Mod(item_mod) => {
                module.submodules.push(item_mod.ident.clone());
            }
            Item::Struct(item_struct) => {
                if let Some(model_attr) = item_struct.attrs.iter().find(|a| attr_is(a, "model")) {
                    let exported = attr_has_export(model_attr);
                    module
                        .models
                        .push(parse_model_struct(item_struct, exported, None)?);
                } else {
                    module.plain_structs.push(item_struct.clone());
                }
            }
            Item::Impl(item_impl) => {
                if item_impl.attrs.iter().any(|a| attr_is(a, "model")) {
                    module.model_impls.push(parse_model_impl(item_impl)?);
                }
            }
            Item::Fn(item_fn) => {
                if let Some(compose_attr) = item_fn.attrs.iter().find(|a| attr_is(a, "compose")) {
                    let exported = attr_has_export(compose_attr);
                    module.composes.push(parse_compose_fn(item_fn, exported)?);
                } else if let Some(timer_attr) = item_fn.attrs.iter().find(|a| attr_is(a, "timer"))
                {
                    module.timers.push(parse_timer_fn(timer_attr, item_fn)?);
                } else {
                    module.helper_fns.push(item_fn.clone());
                }
            }
            _ => {}
        }
    }
    Ok(module)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dual_mode_module_file_with_exports() {
        let ir = parse_module_str(
            r#"
            #[model(export)]
            pub struct Counter {
                #[observe]
                pub count: i32,
                #[export(skip)]
                internal: u8,
            }

            #[model]
            impl Counter {
                pub fn inc(&mut self) { self.count += 1; }
            }

            #[compose(export)]
            pub fn panel(state: model!(Counter), title: prop!(String)) {
                ui! { Column { Text ("hi") } }
            }
            "#,
        )
        .unwrap();
        assert_eq!(ir.models.len(), 1);
        assert!(ir.models[0].exported);
        assert!(ir.models[0].fields[0].observed);
        assert!(ir.models[0].fields[1].export_skipped);
        assert_eq!(ir.model_impls.len(), 1);
        assert_eq!(ir.composes.len(), 1);
        assert!(ir.composes[0].exported);
        assert_eq!(ir.composes[0].params.len(), 2);
    }
}
