//! Module-level IR parsed from Rust source files or `#[mirui::module]` blocks for `mircc`.

use mirui_schema::system::SystemSlot;
use syn::parse::{Parse, ParseStream};
use syn::{
    Attribute, Block, Expr, File, Ident, Item, ItemConst, ItemEnum, ItemFn, ItemStruct, ItemUse,
    LitStr, Meta, Token,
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
    pub exported: bool,
    pub name: Ident,
    pub schedule: TimerScheduleIr,
    pub params: Vec<ComposeParamIr>,
    pub body: Block,
}

#[derive(Clone)]
pub struct SystemFnIr {
    pub name: Ident,
    pub slot: SystemSlot,
    pub exported: bool,
    pub params: Vec<ComposeParamIr>,
    pub body: Block,
}

#[derive(Clone)]
pub struct AnimateFnIr {
    pub component_name: Ident,
    pub fn_name: Ident,
    pub exported: bool,
    pub params: Vec<ComposeParamIr>,
    pub body: Block,
}

fn parse_animate_fn(attr: &Attribute, item: &ItemFn) -> syn::Result<AnimateFnIr> {
    let (component_name, exported) = attr.parse_args_with(|input: ParseStream| {
        let mut component = None;
        let mut exported = false;
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if key == "export" {
                parse_export(&key, &mut exported)?;
            } else if key == "component" && component.is_none() {
                input.parse::<Token![=]>()?;
                component = Some(input.parse::<Ident>()?);
            } else {
                return Err(syn::Error::new(
                    key.span(),
                    "unexpected or duplicate animate argument",
                ));
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok((
            component.ok_or_else(|| input.error("expected component = Name"))?,
            exported,
        ))
    })?;
    let function = parse_compose_fn(item, exported)?;
    if !matches!(function.return_ty, syn::ReturnType::Default) {
        return Err(syn::Error::new_spanned(
            function.return_ty,
            "animations return () implicitly",
        ));
    }
    Ok(AnimateFnIr {
        component_name,
        fn_name: function.name,
        exported,
        params: function.params,
        body: function.body,
    })
}

#[derive(Clone)]
pub struct EventFnIr {
    pub name: Ident,
    pub params: Vec<ComposeParamIr>,
    pub body: Block,
}

#[derive(Clone)]
pub struct InstallFnIr {
    pub name: Ident,
    pub exported: bool,
    pub setup: Ident,
    pub params: Vec<ComposeParamIr>,
    pub body: Block,
}

#[derive(Default)]
struct SystemArgs {
    slot: Option<SystemSlot>,
    exported: bool,
}

impl Parse for SystemArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut args = Self::default();
        let (mut named, mut expected) = (false, false);
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if key == "export" {
                parse_export(&key, &mut args.exported)?;
            } else if key == "order" && args.slot.is_none() {
                input.parse::<Token![=]>()?;
                let slot: Ident = input.parse()?;
                args.slot = Some(
                    SystemSlot::from_name(&slot.to_string())
                        .ok_or_else(|| syn::Error::new(slot.span(), "unknown SystemSlot"))?,
                );
            } else if key == "name" && !named {
                // Diagnostic label of the native registration; VM exports keep
                // the function name.
                named = true;
                input.parse::<Token![=]>()?;
                input.parse::<LitStr>()?;
            } else if key == "expect" && !expected {
                // Component storage the native scheduler prepares; the VM
                // prepares storage from the query roles.
                expected = true;
                input.parse::<Token![=]>()?;
                if input.peek(syn::token::Bracket) {
                    let content;
                    syn::bracketed!(content in input);
                    let types = content.parse_terminated(syn::Type::parse, Token![,])?;
                    if types.is_empty() {
                        return Err(syn::Error::new(key.span(), "`expect` cannot be empty"));
                    }
                } else {
                    input.parse::<syn::Type>()?;
                }
            } else {
                return Err(syn::Error::new(
                    key.span(),
                    "unexpected or duplicate system argument",
                ));
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(args)
    }
}

fn parse_export(key: &Ident, exported: &mut bool) -> syn::Result<()> {
    if core::mem::replace(exported, true) {
        return Err(syn::Error::new(key.span(), "duplicate `export`"));
    }
    Ok(())
}

fn parse_system_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<SystemFnIr> {
    let args = match &attr.meta {
        Meta::Path(_) => SystemArgs::default(),
        _ => attr.parse_args()?,
    };
    let function = parse_compose_fn(item_fn, args.exported)?;
    Ok(SystemFnIr {
        name: function.name,
        slot: args.slot.unwrap_or(SystemSlot::Normal),
        exported: args.exported,
        params: function.params,
        body: function.body,
    })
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
    pub systems: Vec<SystemFnIr>,
    pub animates: Vec<AnimateFnIr>,
    pub timers: Vec<TimerFnIr>,
    pub events: Vec<EventFnIr>,
    pub installs: Vec<InstallFnIr>,
    pub helper_fns: Vec<ItemFn>,
    pub submodules: Vec<syn::Ident>,
}

struct ParsedTimerArgs {
    schedule: TimerScheduleIr,
    exported: bool,
}

impl Parse for ParsedTimerArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut schedule = None;
        let mut exported = false;
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            if key == "export" {
                parse_export(&key, &mut exported)?;
            } else {
                if schedule.is_some() {
                    return Err(syn::Error::new(
                        key.span(),
                        "timer schedules are mutually exclusive",
                    ));
                }
                input.parse::<Token![=]>()?;
                schedule = Some(match key.to_string().as_str() {
                    "after" => TimerScheduleIr::After(input.parse()?),
                    "every" => TimerScheduleIr::Every(input.parse()?),
                    "repeat" | "until" => {
                        let content;
                        syn::parenthesized!(content in input);
                        let first: Expr = content.parse()?;
                        content.parse::<Token![,]>()?;
                        let period: Expr = content.parse()?;
                        if !content.is_empty() {
                            content.parse::<Token![,]>()?;
                        }
                        if !content.is_empty() {
                            return Err(content.error("expected two timer schedule arguments"));
                        }
                        if key == "repeat" {
                            TimerScheduleIr::Repeat {
                                count: first,
                                period,
                            }
                        } else {
                            TimerScheduleIr::Until {
                                deadline: first,
                                period,
                            }
                        }
                    }
                    _ => return Err(syn::Error::new(key.span(), "unknown timer schedule")),
                });
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(Self {
            schedule: schedule.ok_or_else(|| input.error("expected a timer schedule"))?,
            exported,
        })
    }
}

fn parse_timer_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<TimerFnIr> {
    let ParsedTimerArgs { schedule, exported } = attr.parse_args()?;
    let function = parse_compose_fn(item_fn, exported)?;
    Ok(TimerFnIr {
        name: function.name,
        schedule,
        exported,
        params: function.params,
        body: function.body,
    })
}

fn attr_is(attr: &Attribute, expected: &str) -> bool {
    attr.path()
        .segments
        .last()
        .is_some_and(|seg| seg.ident == expected)
}

/// Parse an attribute that accepts nothing but an optional bare `export`.
fn parse_bare_export(attr: &Attribute) -> syn::Result<bool> {
    match &attr.meta {
        Meta::Path(_) => Ok(false),
        Meta::List(list) if list.tokens.is_empty() => Ok(false),
        _ if attr.parse_args::<Ident>().is_ok_and(|arg| arg == "export") => Ok(true),
        _ => Err(syn::Error::new_spanned(attr, "expected bare `export`")),
    }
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
                    let exported = parse_bare_export(compose_attr)?;
                    module.composes.push(parse_compose_fn(item_fn, exported)?);
                } else if let Some(timer_attr) = item_fn.attrs.iter().find(|a| attr_is(a, "timer"))
                {
                    module.timers.push(parse_timer_fn(timer_attr, item_fn)?);
                } else if let Some(system_attr) =
                    item_fn.attrs.iter().find(|a| attr_is(a, "system"))
                {
                    module.systems.push(parse_system_fn(system_attr, item_fn)?);
                } else if let Some(attr) = item_fn.attrs.iter().find(|a| attr_is(a, "animate")) {
                    module.animates.push(parse_animate_fn(attr, item_fn)?);
                } else if item_fn.attrs.iter().any(|attr| attr_is(attr, "event")) {
                    let function = parse_compose_fn(item_fn, false)?;
                    module.events.push(EventFnIr {
                        name: function.name,
                        params: function.params,
                        body: function.body,
                    });
                } else if let Some(attr) =
                    item_fn.attrs.iter().find(|attr| attr_is(attr, "install"))
                {
                    let exported = parse_bare_export(attr)?;
                    let mut function = parse_compose_fn(item_fn, exported)?;
                    let Some(first) = function.params.first() else {
                        return Err(syn::Error::new_spanned(
                            &item_fn.sig,
                            "expected a Setup parameter",
                        ));
                    };
                    let valid = matches!(&first.kind, crate::compose::ComposeParamKind::Plain(syn::Type::Reference(reference))
                        if reference.mutability.is_some() && matches!(reference.elem.as_ref(), syn::Type::Path(path)
                            if path.path.segments.last().is_some_and(|segment| segment.ident == "Setup")));
                    if !valid {
                        return Err(syn::Error::new_spanned(
                            &item_fn.sig,
                            "first installer parameter must be `&mut Setup<'_>`",
                        ));
                    }
                    let setup = function.params.remove(0).name;
                    module.installs.push(InstallFnIr {
                        name: function.name,
                        exported,
                        setup,
                        params: function.params,
                        body: function.body,
                    });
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
    fn parses_ecs_roles_and_canonical_query_filters() {
        use crate::compose::{ComposeParamKind, QueryItemIr};

        let source = r#"
            #[compose]
            fn sample(
                rows: query!(Entity, Spin, mut TransformState, optional UserState;
                    with HitTarget; with Focusable; without Hidden;),
                commands: commands!(), entity: entity!(), event: event!(Tap),
                dt: res!(DeltaTimeMs), root: res!(optional WidgetRoot),
                resource: res!(mut Cache), model: model!(Model), prop: prop!(i32),
                canonical: query!(optional Text, mut Style; with Active; without Hidden;),
            ) {}
        "#;
        let module = parse_module_str(source).unwrap();
        let params = &module.composes[0].params;
        let ComposeParamKind::Query(query) = &params[0].kind else {
            panic!("missing query")
        };
        assert_eq!(
            (
                query.items.len(),
                query.with_types().count(),
                query.without_types().count(),
            ),
            (4, 2, 1)
        );
        assert!(matches!(query.items[0], QueryItemIr::Entity(_)));
        assert!(matches!(
            query.items[1],
            QueryItemIr::Component {
                mutable: false,
                optional: false,
                ..
            }
        ));
        assert!(matches!(
            query.items[2],
            QueryItemIr::Component {
                mutable: true,
                optional: false,
                ..
            }
        ));
        assert!(matches!(
            query.items[3],
            QueryItemIr::Component {
                mutable: false,
                optional: true,
                ..
            }
        ));
        assert!(matches!(params[1].kind, ComposeParamKind::Commands));
        assert!(matches!(params[2].kind, ComposeParamKind::Entity));
        assert!(
            matches!(&params[3].kind, ComposeParamKind::Event(ty) if quote::quote!(#ty).to_string() == "Tap")
        );
        assert!(
            matches!(&params[4].kind, ComposeParamKind::ResourceRead(ty) if quote::quote!(#ty).to_string() == "DeltaTimeMs")
        );
        assert!(matches!(
            params[5].kind,
            ComposeParamKind::ResourceOptional(_)
        ));
        assert!(matches!(params[6].kind, ComposeParamKind::ResourceMut(_)));
        assert!(matches!(params[7].kind, ComposeParamKind::ModelRead(_)));
        assert!(matches!(params[8].kind, ComposeParamKind::Prop(_)));
        assert!(
            matches!(&params[9].kind, ComposeParamKind::Query(query) if query.with_types().count() == 1 && query.without_types().count() == 1)
        );
    }

    #[test]
    fn rejects_queries_without_drivers_conflicting_filters_and_non_canonical_dialects() {
        for params in [
            "q: query!(Entity, optional Text)",
            "q: query!(Style; with Active; without Active;)",
            "q: query!(Entity, Entity, Style)",
            "q: query!(Style, with = Active)",
            "q: query!(Entity, optional mut Text; with Active;)",
            "c: commands!(Text)",
            "e: entity!(Entity)",
        ] {
            let src = format!("#[compose] fn invalid({params}) {{}}");
            assert!(parse_module_str(&src).is_err(), "{src}");
        }
    }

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
