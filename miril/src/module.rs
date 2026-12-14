//! Structural module metadata extracted from already-parsed Rust items for `mircc`.

use mirui_schema::system::SystemSlot;
use syn::parse::Parse;
use syn::{Attribute, Block, Ident, Item, ItemEnum, ItemFn, ItemStruct, Meta};

use crate::animate::{AnimateArgs, reject_motion_component_alias};
use crate::binding::BindingSpec;
use crate::component::reject_component_arguments;
use crate::compose::{ComposeFnIr, ComposeParamIr, parse_compose_fn};
use crate::compose_decl::{parse_compose_export, validate_compose_declaration};
use crate::diag::{Diagnostics, FileId, Span, codes};
use crate::event::{parse_event_parameters, reject_event_arguments, validate_event_signature};
use crate::install::{parse_install_export, validate_install_captures, validate_install_signature};
use crate::model::{ModelImplIr, ModelStructIr, parse_model_impl, parse_model_struct};
use crate::model_decl::{
    model_impl_target, parse_model_method, parse_model_options, reject_model_impl_options,
    validate_model_fields,
};
use crate::niche::parse_declaration;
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

/// One `#[preview(...)]` variant attached to a preview function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewVariantIr {
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub theme: Option<String>,
    pub locale: Option<String>,
    pub install: Option<String>,
}

/// Preview function with one or more stacked `#[preview(...)]` variants.
#[derive(Clone)]
pub struct PreviewFnIr {
    pub name: Ident,
    pub params: Vec<ComposeParamIr>,
    pub variants: Vec<PreviewVariantIr>,
}

/// Structural module metadata collected during the single HIR parse pass
/// for bytecode lowering (`mircc::lower`).
#[derive(Clone, Default)]
pub struct ProgramMeta {
    pub enums: Vec<(String, ItemEnum)>,
    /// Component declarations and their source module paths.
    pub components: Vec<(String, ComponentStructIr)>,
    /// Non-model, non-component structs (used to resolve `#[event]` / `impl Event` declarations).
    pub plain_structs: Vec<(String, ItemStruct)>,
    /// Types with a module-event `impl Event`, with their module paths.
    pub event_impls: Vec<(String, String)>,
    pub models: Vec<ModelStructIr>,
    pub model_impls: Vec<ModelImplIr>,
    pub composes: Vec<(String, ComposeFnIr)>,
    pub previews: Vec<(String, PreviewFnIr)>,
    pub animates: Vec<(String, AnimateFnIr)>,
    pub systems: Vec<(String, SystemFnIr)>,
    pub timers: Vec<(String, TimerFnIr)>,
    pub installs: Vec<(String, InstallFnIr)>,
}

impl ProgramMeta {
    /// Extract structural metadata from `items` of one module at `prefix`,
    /// recording any declaration syntax errors in `diags`.
    pub fn absorb_items(
        &mut self,
        prefix: &str,
        items: &[Item],
        file: FileId,
        diags: &mut Diagnostics,
    ) {
        for item in items {
            if let Err(err) = self.absorb_item(prefix, item) {
                diags.error(codes::PARSE, Span::of(file, err.span()), err.to_string());
            }
        }
    }

    /// Validate and record one module item.
    pub fn absorb_item(&mut self, prefix: &str, item: &Item) -> syn::Result<()> {
        check_declaration_target(item)?;
        match item {
            Item::Enum(item_enum) => {
                self.enums.push((prefix.to_string(), item_enum.clone()));
            }
            Item::Struct(item_struct) => {
                if let Some(model_attr) = item_struct.attrs.iter().find(|a| attr_is(a, "model")) {
                    let options = parse_model_options(attribute_arguments(model_attr))?;
                    validate_model_fields(item_struct, &options)?;
                    self.models.push(parse_model_struct(item_struct, &options)?);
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
                    }
                    self.components.push((
                        prefix.to_string(),
                        ComponentStructIr {
                            name: item_struct.ident.clone(),
                            fields: item_struct.fields.clone(),
                        },
                    ));
                } else {
                    self.plain_structs
                        .push((prefix.to_string(), item_struct.clone()));
                }
            }
            Item::Impl(item_impl) => {
                if let Some(attr) = item_impl.attrs.iter().find(|a| attr_is(a, "model")) {
                    reject_model_impl_options(&attribute_arguments(attr))?;
                    validate_model_methods(item_impl)?;
                    self.model_impls.push(parse_model_impl(item_impl)?);
                } else if let Ok(Some(name)) = event_impl_target(item_impl) {
                    // Malformed `impl Event` errors are emitted by HIR collection with
                    // `codes::UNSUPPORTED_ITEM` to avoid duplicate diagnostics.
                    self.event_impls.push((prefix.to_string(), name));
                }
            }
            Item::Fn(item_fn) => {
                if let Some(compose_attr) = item_fn.attrs.iter().find(|a| attr_is(a, "compose")) {
                    let exported = parse_compose_export(&attribute_arguments(compose_attr))?;
                    validate_compose_declaration(item_fn)?;
                    self.composes
                        .push((prefix.to_string(), parse_compose_fn(item_fn, exported)?));
                } else if item_fn
                    .attrs
                    .iter()
                    .any(crate::preview_decl::is_preview_attr)
                {
                    crate::preview_decl::validate_preview_signature(item_fn)?;
                    let fn_name_str = item_fn.sig.ident.to_string();
                    let mut variants = Vec::new();
                    for attr in item_fn
                        .attrs
                        .iter()
                        .filter(|a| crate::preview_decl::is_preview_attr(a))
                    {
                        let spec =
                            crate::preview_decl::parse_preview_attr(&attribute_arguments(attr))?;
                        variants.push(PreviewVariantIr {
                            name: spec.name.unwrap_or_else(|| fn_name_str.clone()),
                            width: spec.width,
                            height: spec.height,
                            theme: spec.theme,
                            locale: spec.locale,
                            install: spec.install.map(|p| {
                                p.segments
                                    .iter()
                                    .map(|s| s.ident.to_string())
                                    .collect::<Vec<_>>()
                                    .join("::")
                            }),
                        });
                    }
                    let parsed = parse_compose_fn(item_fn, true)?;
                    self.previews.push((
                        prefix.to_string(),
                        PreviewFnIr {
                            name: parsed.name,
                            params: parsed.params,
                            variants,
                        },
                    ));
                } else if let Some(timer_attr) = item_fn.attrs.iter().find(|a| attr_is(a, "timer"))
                {
                    self.timers
                        .push((prefix.to_string(), parse_timer_fn(timer_attr, item_fn)?));
                } else if let Some(system_attr) =
                    item_fn.attrs.iter().find(|a| attr_is(a, "system"))
                {
                    self.systems
                        .push((prefix.to_string(), parse_system_fn(system_attr, item_fn)?));
                } else if let Some(attr) = item_fn.attrs.iter().find(|a| attr_is(a, "animate")) {
                    self.animates
                        .push((prefix.to_string(), parse_animate_fn(attr, item_fn)?));
                } else if let Some(attr) = item_fn.attrs.iter().find(|a| attr_is(a, "event")) {
                    validate_event_fn(attr, item_fn)?;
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
                    let valid = matches!(
                        &first.kind,
                        crate::compose::ComposeParamKind::Plain(syn::Type::Reference(reference))
                            if reference.mutability.is_some()
                                && matches!(
                                    reference.elem.as_ref(),
                                    syn::Type::Path(path)
                                        if path
                                            .path
                                            .segments
                                            .last()
                                            .is_some_and(|segment| segment.ident == "Setup")
                                )
                    );
                    if !valid {
                        return Err(syn::Error::new_spanned(
                            &item_fn.sig,
                            "first installer parameter must be `&mut Setup<'_>`",
                        ));
                    }
                    let setup = function.params.remove(0).name;
                    self.installs.push((
                        prefix.to_string(),
                        InstallFnIr {
                            name: function.name,
                            exported,
                            setup,
                            params: function.params,
                            body: function.body,
                        },
                    ));
                }
            }
            Item::Macro(item) if item.mac.path.is_ident("ui") => {
                let _ = parse_declaration(item)?;
            }
            _ => {}
        }
        Ok(())
    }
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

fn validate_event_fn(attr: &Attribute, item_fn: &ItemFn) -> syn::Result<()> {
    reject_event_arguments(&attribute_arguments(attr))?;
    validate_event_signature(item_fn)?;
    parse_event_parameters(&item_fn.sig.inputs)?;
    let _ = parse_compose_fn(item_fn, false)?;
    Ok(())
}

/// Tokens a native attribute macro receives as its argument list.
fn attribute_arguments(attr: &Attribute) -> proc_macro2::TokenStream {
    match &attr.meta {
        Meta::Path(_) => Default::default(),
        Meta::List(list) => list.tokens.clone(),
        Meta::NameValue(value) => quote::ToTokens::to_token_stream(&value.value),
    }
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
            "compose" | "preview" | "system" | "timer" | "install" | "animate" => {
                (!matches!(item, Item::Fn(_))).then_some("a function")
            }
            // `#[event] struct` declares the module's own event type.
            "event" => {
                (!matches!(item, Item::Fn(_) | Item::Struct(_))).then_some("a function or a struct")
            }
            "model" => (!matches!(item, Item::Struct(_) | Item::Impl(_)))
                .then_some("a struct or an impl block"),
            "component" => (!matches!(item, Item::Struct(_))).then_some("a struct"),
            "requires" => {
                if !attr.path().is_ident("requires")
                    || !matches!(item, Item::Struct(_))
                    || !attrs
                        .iter()
                        .take_while(|a| !a.path().is_ident("requires"))
                        .any(|a| attr_is(a, "component"))
                {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "`#[requires(...)]` is only valid after `#[component]` on a struct",
                    ));
                }
                None
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_meta(source: &str) -> syn::Result<ProgramMeta> {
        let file: syn::File = syn::parse_str(source)?;
        let mut meta = ProgramMeta::default();
        for item in &file.items {
            meta.absorb_item("", item)?;
        }
        Ok(meta)
    }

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
        let meta = parse_meta(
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
        assert_eq!(meta.models.len(), 1);
        assert!(meta.models[0].exported);
        assert!(meta.models[0].fields[0].observed);
        assert!(meta.models[0].fields[1].export_skipped);
        assert_eq!(meta.model_impls.len(), 1);
        assert_eq!(meta.composes.len(), 1);
        assert!(meta.composes[0].1.exported);
        assert_eq!(meta.composes[0].1.params.len(), 2);
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;

    fn parse_meta(source: &str) -> syn::Result<ProgramMeta> {
        let file: syn::File = syn::parse_str(source)?;
        let mut meta = ProgramMeta::default();
        for item in &file.items {
            meta.absorb_item("", item)?;
        }
        Ok(meta)
    }

    #[test]
    fn parses_unit_tuple_and_named_components() {
        let meta = parse_meta("#[component] struct Tag; #[mirui::component] struct Speed(Fixed); #[component] struct Spin { speed: Fixed, active: Option<bool> }").unwrap();
        assert!(matches!(meta.components[0].1.fields, syn::Fields::Unit));
        assert!(matches!(
            meta.components[1].1.fields,
            syn::Fields::Unnamed(_)
        ));
        assert!(matches!(meta.components[2].1.fields, syn::Fields::Named(_)));
        assert!(meta.plain_structs.is_empty());
    }

    #[test]
    fn parses_typed_component_fields_and_rejects_bad_attrs() {
        for field in [
            "data: Vec<i32>",
            "data: Option<Option<bool>>",
            "data: f32",
            "theme: ThemeId",
        ] {
            let source = format!("#[component] struct OkComp {{ {field} }}");
            let meta = parse_meta(&source).expect("typed component field parses");
            assert_eq!(meta.components.len(), 1);
        }
        let bad = "#[component] struct Bad { #[animate(Speed)] data: i32 }";
        let error = parse_meta(bad).err().expect("rejected attr");
        assert!(
            error
                .to_string()
                .contains("not a component field attribute"),
            "{error}"
        );
    }
}
