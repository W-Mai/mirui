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

/// Module-local component declaration with its original Rust field shape.
#[derive(Clone)]
pub struct ComponentStructIr {
    /// Declared struct name.
    pub name: Ident,
    /// Fields in declaration order.
    pub fields: syn::Fields,
}

fn check_component_type(ty: &syn::Type, allow_option: bool) -> syn::Result<()> {
    use syn::{GenericArgument, PathArguments, Type};

    let invalid = || {
        syn::Error::new_spanned(
            ty,
            "module-local component fields require a scalar (bool, i32, u32, Fixed, Color, ColorToken, Dimension, enum, Entity, Transition, Str) or Option of a scalar",
        )
    };
    let Type::Path(path) = ty else {
        return Err(invalid());
    };
    let segment = path.path.segments.last().ok_or_else(invalid)?;
    if path.qself.is_some() {
        return Err(invalid());
    }
    if segment.ident == "Option"
        && allow_option
        && let PathArguments::AngleBracketed(args) = &segment.arguments
        && args.args.len() == 1
        && let Some(GenericArgument::Type(inner)) = args.args.first()
    {
        return check_component_type(inner, false);
    }
    // A plain path can name an enum declared in another file of the module graph.
    if segment.ident == "Option"
        || path
            .path
            .segments
            .iter()
            .any(|part| !part.arguments.is_empty())
        || matches!(
            segment.ident.to_string().as_str(),
            "f32"
                | "f64"
                | "i8"
                | "i16"
                | "i64"
                | "i128"
                | "u8"
                | "u16"
                | "u64"
                | "u128"
                | "usize"
                | "isize"
                | "char"
        )
    {
        return Err(invalid());
    }
    Ok(())
}

#[derive(Clone, Default)]
pub struct ModuleIr {
    pub uses: Vec<ItemUse>,
    pub consts: Vec<ItemConst>,
    pub enums: Vec<ItemEnum>,
    /// Component declarations in this source module.
    pub components: Vec<ComponentStructIr>,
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
                } else if let Some(attr) = item_struct.attrs.iter().find(|attr| {
                    attr.path().is_ident("component")
                        || attr.path().segments.len() == 2
                            && attr.path().segments[0].ident == "mirui"
                            && attr_is(attr, "component")
                }) {
                    if !matches!(attr.meta, Meta::Path(_))
                        || !item_struct.generics.params.is_empty()
                        || item_struct.generics.where_clause.is_some()
                    {
                        return Err(syn::Error::new_spanned(
                            item_struct,
                            "expected a non-generic struct with bare #[component]",
                        ));
                    }
                    for field in &item_struct.fields {
                        if let Some(attr) = field.attrs.iter().find(|attr| attr_is(attr, "animate"))
                        {
                            return Err(syn::Error::new_spanned(
                                attr,
                                "#[animate] is not a component field attribute",
                            ));
                        }
                        check_component_type(&field.ty, true)?;
                    }
                    module.components.push(ComponentStructIr {
                        name: item_struct.ident.clone(),
                        fields: item_struct.fields.clone(),
                    });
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
                ui! {
                    Column () {
                        Text ("hi")
                    }
                }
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

#[cfg(test)]
mod component_tests {
    use super::*;

    #[test]
    fn parses_unit_tuple_and_named_components() {
        let ir = parse_module_str("#[component] struct Tag; #[mirui::component] struct Speed(Fixed); #[component] struct Spin { speed: Fixed, active: Option<bool> }").unwrap();
        assert!(matches!(ir.components[0].fields, syn::Fields::Unit));
        assert!(matches!(ir.components[1].fields, syn::Fields::Unnamed(_)));
        assert!(matches!(ir.components[2].fields, syn::Fields::Named(_)));
        assert!(ir.plain_structs.is_empty());
    }

    #[test]
    fn rejects_unsupported_component_fields() {
        for (field, expected) in [
            ("data: Vec<i32>", "scalar"),
            ("data: Option<Option<bool>>", "scalar"),
            ("data: f32", "scalar"),
            (
                "#[animate(Speed)] data: i32",
                "not a component field attribute",
            ),
        ] {
            let source = format!("#[component] struct Bad {{ {field} }}");
            let error = parse_module_str(&source).err().expect("rejected field");
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}
