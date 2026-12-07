//! Module-level IR parsed from Rust source files or `#[mirui::module]` blocks for `mircc`.

use mirui_schema::system::SystemSlot;
use syn::parse::Parse;
use syn::{
    Attribute, Block, File, Ident, Item, ItemConst, ItemEnum, ItemFn, ItemStruct, ItemUse, Meta,
};

use crate::animate::{AnimateArgs, reject_motion_component_alias};
use crate::binding::BindingSpec;
use crate::component::reject_component_arguments;
use crate::compose::{ComposeFnIr, ComposeParamIr, parse_compose_fn};
use crate::compose_decl::{parse_compose_export, validate_compose_declaration};
use crate::event::{parse_event_parameters, reject_event_arguments, validate_event_signature};
use crate::install::{parse_install_export, validate_install_captures, validate_install_signature};
use crate::model::{ModelImplIr, ModelStructIr, parse_model_impl, parse_model_struct};
use crate::model_decl::{
    model_impl_target, parse_model_method, parse_model_options, reject_model_impl_options,
    validate_model_fields,
};
use crate::niche::{NicheDeclIr, parse_declaration};
use crate::signature::validate_role_signature;
use crate::system::SystemArgs;
use crate::timer::TimerArgs;
pub use crate::timer::TimerScheduleIr;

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
    let AnimateArgs { component, export } = parse_attribute_args(attr)?;
    validate_role_signature(item, "animations")?;
    let bindings = BindingSpec::parse_animate_parameters(&item.sig.inputs)?;
    reject_motion_component_alias(&component, &bindings)?;
    let function = parse_compose_fn(item, export)?;
    Ok(AnimateFnIr {
        component_name: component,
        fn_name: function.name,
        exported: export,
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

fn parse_system_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<SystemFnIr> {
    let args: SystemArgs = parse_attribute_args(attr)?;
    validate_role_signature(item_fn, "systems")?;
    BindingSpec::parse_system_parameters(&item_fn.sig.inputs)?;
    let function = parse_compose_fn(item_fn, args.export)?;
    Ok(SystemFnIr {
        name: function.name,
        slot: SystemSlot::from_name(&args.order.to_string())
            .ok_or_else(|| syn::Error::new(args.order.span(), "unknown SystemSlot"))?,
        exported: args.export,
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
    // A handle to a module model (`model!(Name)`), held as one slot.
    if let Type::Macro(m) = ty
        && m.mac.path.is_ident("model")
        && !matches!(
            m.mac.tokens.clone().into_iter().next(),
            Some(proc_macro2::TokenTree::Ident(i)) if i == "owned"
        )
    {
        return Ok(());
    }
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
    /// Types with an `impl Event` (see [`event_impl_target`]).
    pub event_impls: Vec<String>,
    /// `impl` blocks of plain structs and enums (inherent and trait
    /// impls); only the typed pipeline compiles them.
    pub plain_impls: Vec<syn::ItemImpl>,
    /// Trait definitions; only the typed pipeline compiles them.
    pub traits: Vec<syn::ItemTrait>,
    pub models: Vec<ModelStructIr>,
    pub model_impls: Vec<ModelImplIr>,
    pub composes: Vec<ComposeFnIr>,
    /// `ui!(compose Name { .. })` declarations.
    pub niches: Vec<NicheDeclIr>,
    pub systems: Vec<SystemFnIr>,
    pub animates: Vec<AnimateFnIr>,
    pub timers: Vec<TimerFnIr>,
    pub events: Vec<EventFnIr>,
    pub installs: Vec<InstallFnIr>,
    pub helper_fns: Vec<ItemFn>,
    pub submodules: Vec<syn::Ident>,
}

/// Parse attribute arguments as the native macro receives them: a bare
/// attribute is an empty argument list.
fn parse_attribute_args<T: Parse>(attr: &Attribute) -> syn::Result<T> {
    match &attr.meta {
        Meta::Path(_) => syn::parse2(Default::default())
            .map_err(|error: syn::Error| syn::Error::new_spanned(attr, error)),
        _ => attr.parse_args(),
    }
}

fn parse_timer_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<TimerFnIr> {
    let TimerArgs { schedule, export } = parse_attribute_args(attr)?;
    validate_role_signature(item_fn, "timers")?;
    BindingSpec::parse_timer_parameters(&item_fn.sig.inputs)?;
    let function = parse_compose_fn(item_fn, export)?;
    Ok(TimerFnIr {
        name: function.name,
        schedule,
        exported: export,
        params: function.params,
        body: function.body,
    })
}

fn parse_event_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<EventFnIr> {
    reject_event_arguments(&attribute_arguments(attr))?;
    validate_event_signature(item_fn)?;
    parse_event_parameters(&item_fn.sig.inputs)?;
    let function = parse_compose_fn(item_fn, false)?;
    Ok(EventFnIr {
        name: function.name,
        params: function.params,
        body: function.body,
    })
}

/// Tokens a native attribute macro receives as its argument list.
fn attribute_arguments(attr: &Attribute) -> proc_macro2::TokenStream {
    match &attr.meta {
        Meta::Path(_) => Default::default(),
        Meta::List(list) => list.tokens.clone(),
        Meta::NameValue(value) => quote::ToTokens::to_token_stream(&value.value),
    }
}

/// `impl Default for T { fn default() -> Self { Self::new() } }`, which the
/// module runtime already provides by calling `new()`.
fn is_default_via_new(item: &syn::ItemImpl) -> bool {
    let Some((_, path, _)) = &item.trait_ else {
        return false;
    };
    if !path.is_ident("Default") || item.items.len() != 1 {
        return false;
    }
    let syn::ImplItem::Fn(function) = &item.items[0] else {
        return false;
    };
    if function.sig.ident != "default" || !function.sig.inputs.is_empty() {
        return false;
    }
    let [syn::Stmt::Expr(syn::Expr::Call(call), None)] = function.block.stmts.as_slice() else {
        return false;
    };
    let syn::Expr::Path(callee) = call.func.as_ref() else {
        return false;
    };
    let segments: Vec<String> = callee
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    let self_name = match item.self_ty.as_ref() {
        syn::Type::Path(path) => path.path.segments.last().map(|s| s.ident.to_string()),
        _ => None,
    };
    call.args.is_empty()
        && segments.len() == 2
        && segments[1] == "new"
        && (segments[0] == "Self" || Some(&segments[0]) == self_name.as_ref())
}

/// The event type an `impl Event for Name { .. }` declares, as native code
/// writes it: `None` for other impls. A module event is an entity
/// notification without options, the only user event native code can emit
/// and install; any other form is an error.
pub fn event_impl_target(item: &syn::ItemImpl) -> syn::Result<Option<String>> {
    let Some((_, path, _)) = &item.trait_ else {
        return Ok(None);
    };
    if path.segments.last().is_none_or(|s| s.ident != "Event") {
        return Ok(None);
    }
    let invalid = || {
        syn::Error::new_spanned(
            path,
            "a module event is `impl Event for Name { type Route = EntityNotification; \
             type Source = EntitySource; type Options = (); }`, the only user event native \
             code can emit and install; help: or write `#[event] struct Name { .. }`",
        )
    };
    let syn::Type::Path(self_ty) = item.self_ty.as_ref() else {
        return Err(invalid());
    };
    let name = self_ty.path.get_ident().ok_or_else(invalid)?.to_string();
    if !item.generics.params.is_empty() || item.items.len() != 3 {
        return Err(invalid());
    }
    let mut seen = [false; 3];
    for member in &item.items {
        let syn::ImplItem::Type(assoc) = member else {
            return Err(invalid());
        };
        let value = quote::ToTokens::to_token_stream(&assoc.ty).to_string();
        let index = match (assoc.ident.to_string().as_str(), value.as_str()) {
            ("Route", "EntityNotification") => 0,
            ("Source", "EntitySource") => 1,
            ("Options", "()") => 2,
            _ => return Err(invalid()),
        };
        seen[index] = true;
    }
    if seen != [true; 3] {
        return Err(invalid());
    }
    Ok(Some(name))
}

/// The role lowering compiles methods only from `#[model] impl` blocks; any
/// other `impl` would be dropped, so it is rejected with a working rewrite.
/// The typed pipeline compiles inherent impls.
pub fn unsupported_impl(item: &syn::ItemImpl) -> syn::Error {
    let span_source = item.self_ty.as_ref();
    let message = if item.trait_.is_some() {
        "trait implementations are not supported in dynamic modules; \
         help: write the behaviour as a free function, e.g. `fn label(kind: Kind) -> &'static str`, \
         and call it directly"
    } else {
        "`impl` blocks are supported only on `#[model]` structs in dynamic modules; \
         help: move each method to a free function that takes the value as a parameter, \
         e.g. `fn flip(dir: Dir) -> Dir`, and each associated const to a module-level `const`"
    };
    syn::Error::new_spanned(span_source, message)
}

fn attr_is(attr: &Attribute, expected: &str) -> bool {
    attr.path()
        .segments
        .last()
        .is_some_and(|seg| seg.ident == expected)
}

/// Reject a declaration attribute on an item kind its native macro does not
/// accept, instead of dropping the item.
fn check_declaration_target(item: &Item) -> syn::Result<()> {
    let attrs = match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => return Ok(()),
    };
    for attr in attrs {
        let Some(name) = attr.path().segments.last().map(|seg| seg.ident.to_string()) else {
            continue;
        };
        let target = match name.as_str() {
            "compose" | "system" | "timer" | "install" | "animate" => {
                (!matches!(item, Item::Fn(_))).then_some("a function")
            }
            // `#[event] struct` declares the module's own event type.
            "event" => {
                (!matches!(item, Item::Fn(_) | Item::Struct(_))).then_some("a function or a struct")
            }
            "model" => (!matches!(item, Item::Struct(_) | Item::Impl(_)))
                .then_some("a struct or an impl block"),
            "component" => (!matches!(item, Item::Struct(_))).then_some("a struct"),
            _ => None,
        };
        if let Some(target) = target {
            return Err(syn::Error::new_spanned(
                attr,
                format!("`#[{name}]` applies to {target}"),
            ));
        }
    }
    Ok(())
}

fn validate_model_methods(item: &syn::ItemImpl) -> syn::Result<()> {
    model_impl_target(item)?;
    for member in &item.items {
        if let syn::ImplItem::Fn(method) = member {
            parse_model_method(method)?;
        }
    }
    Ok(())
}

pub fn parse_module_str(source: &str) -> syn::Result<ModuleIr> {
    let file: File = syn::parse_str(source)?;
    parse_module_items(&file.items)
}

pub fn parse_module_items(items: &[Item]) -> syn::Result<ModuleIr> {
    let mut module = ModuleIr::default();
    for item in items {
        check_declaration_target(item)?;
        match item {
            Item::Use(item_use) => module.uses.push(item_use.clone()),
            Item::Const(item_const) => module.consts.push(item_const.clone()),
            Item::Enum(item_enum) => module.enums.push(item_enum.clone()),
            Item::Mod(item_mod) => {
                module.submodules.push(item_mod.ident.clone());
            }
            Item::Struct(item_struct) => {
                if let Some(model_attr) = item_struct.attrs.iter().find(|a| attr_is(a, "model")) {
                    let options = parse_model_options(attribute_arguments(model_attr))?;
                    validate_model_fields(item_struct, &options)?;
                    module
                        .models
                        .push(parse_model_struct(item_struct, &options)?);
                } else if let Some(attr) = item_struct.attrs.iter().find(|attr| {
                    attr.path().is_ident("component")
                        || attr.path().segments.len() == 2
                            && attr.path().segments[0].ident == "mirui"
                            && attr_is(attr, "component")
                }) {
                    reject_component_arguments(&attribute_arguments(attr))?;
                    if !item_struct.generics.params.is_empty()
                        || item_struct.generics.where_clause.is_some()
                    {
                        return Err(syn::Error::new_spanned(
                            item_struct,
                            "module-local components cannot be generic",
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
                if let Some(attr) = item_impl.attrs.iter().find(|a| attr_is(a, "model")) {
                    reject_model_impl_options(&attribute_arguments(attr))?;
                    validate_model_methods(item_impl)?;
                    module.model_impls.push(parse_model_impl(item_impl)?);
                } else if let Some(name) = event_impl_target(item_impl)? {
                    module.event_impls.push(name);
                } else if !is_default_via_new(item_impl) {
                    module.plain_impls.push(item_impl.clone());
                }
            }
            Item::Trait(item_trait) => module.traits.push(item_trait.clone()),
            Item::Fn(item_fn) => {
                if let Some(compose_attr) = item_fn.attrs.iter().find(|a| attr_is(a, "compose")) {
                    let exported = parse_compose_export(&attribute_arguments(compose_attr))?;
                    validate_compose_declaration(item_fn)?;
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
                } else if let Some(attr) = item_fn.attrs.iter().find(|a| attr_is(a, "event")) {
                    module.events.push(parse_event_fn(attr, item_fn)?);
                } else if let Some(attr) =
                    item_fn.attrs.iter().find(|attr| attr_is(attr, "install"))
                {
                    let exported = parse_install_export(&attribute_arguments(attr))?;
                    validate_install_signature(item_fn)?;
                    validate_install_captures(item_fn)?;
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
                } else if item_fn.attrs.iter().any(|attr| attr_is(attr, "view")) {
                    // Compiled through the typed pipeline into Section 20 `ViewSchema`.
                } else {
                    module.helper_fns.push(item_fn.clone());
                }
            }
            Item::Macro(item) if item.mac.path.is_ident("ui") => {
                module.niches.push(parse_declaration(item)?);
            }
            _ => {}
        }
    }
    Ok(module)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roles(source: &str) -> syn::Result<crate::compose::ComposeFnIr> {
        crate::compose::parse_compose_fn(&syn::parse_str(source)?, false)
    }

    #[test]
    fn parses_ecs_roles_and_canonical_query_filters() {
        use crate::compose::{ComposeParamKind, QueryItemIr};

        let source = r#"
            fn sample(
                rows: query!(Entity, Spin, mut TransformState, optional UserState;
                    with HitTarget; with Focusable; without Hidden;),
                commands: commands!(), entity: entity!(), event: event!(Tap),
                dt: res!(DeltaTimeMs), root: res!(optional WidgetRoot),
                resource: res!(mut Cache), model: model!(Model), prop: prop!(i32),
                canonical: query!(optional Text, mut Style; with Active; without Hidden;),
            ) {}
        "#;
        let params = &roles(source).unwrap().params;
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
            let src = format!("fn invalid({params}) {{}}");
            assert!(roles(&src).is_err(), "{src}");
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
