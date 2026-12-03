//! Host-side source checks shared by xtask and the compiler's parity test.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use mirui_schema::{
    enchant::BUILTIN_ENCHANTS,
    event::BUILTIN_EVENTS,
    prop::BUILTIN_PROPS,
    widget::{BUILTIN_WIDGETS, WidgetKind},
};
use syn::parse::{ParseStream, Parser};
use syn::{Attribute, Fields, Ident, Item, Token, Type, Visibility, parenthesized};

type AuditResult<T> = Result<T, Box<dyn std::error::Error>>;

#[path = "catalog.rs"]
mod catalog;

use catalog::*;

fn parse(path: &Path) -> AuditResult<syn::File> {
    let source = fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    syn::parse_file(&source).map_err(|err| format!("{}: {err}", path.display()).into())
}

fn public(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

fn last(path: &syn::Path) -> &Ident {
    &path.segments.last().expect("nonempty Rust path").ident
}

fn enum_variants(path: &Path, name: &str, skip: Option<&str>) -> AuditResult<Vec<String>> {
    let file = parse(path)?;
    let item = file.items.into_iter().find_map(|item| match item {
        Item::Enum(item) if item.ident == name && public(&item.vis) => Some(item),
        _ => None,
    });
    let item = item.ok_or_else(|| format!("{}: missing public enum {name}", path.display()))?;
    item.variants
        .into_iter()
        .filter(|variant| !skip.is_some_and(|skip| variant.ident == skip))
        .map(|variant| {
            if !matches!(variant.fields, Fields::Unit) {
                return Err(format!(
                    "{name}::{} needs a unit variant for the schema",
                    variant.ident
                )
                .into());
            }
            Ok(variant.ident.to_string())
        })
        .collect()
}

// These prefixes preserve existing wire order when the source uses a different
// declaration order. New source entries append in declaration order.
const COLOR_WIRE_PREFIX: &[&str] = &[
    "Surface",
    "SurfaceVariant",
    "OnSurface",
    "OnSurfaceVariant",
    "Primary",
    "OnPrimary",
    "Secondary",
    "OnSecondary",
    "Tertiary",
    "OnTertiary",
    "Success",
    "Error",
    "Outline",
    "Shadow",
];
const EASE_WIRE_PREFIX: &[&str] = &[
    "LINEAR",
    "IN",
    "OUT",
    "IN_OUT",
    "IN_QUAD",
    "OUT_QUAD",
    "IN_OUT_QUAD",
    "IN_CUBIC",
    "OUT_CUBIC",
    "IN_OUT_CUBIC",
    "OUT_BACK",
    "OUT_BOUNCE",
];

fn wire_order(source: Vec<String>, prefix: &[&str], table: &str) -> AuditResult<Vec<String>> {
    let mut ordered = Vec::with_capacity(source.len());
    for name in prefix {
        if !source.iter().any(|entry| entry == name) {
            return Err(
                format!("{table}: core source is missing existing wire entry {name}").into(),
            );
        }
        ordered.push((*name).to_owned());
    }
    ordered.extend(
        source
            .into_iter()
            .filter(|name| !prefix.contains(&name.as_str())),
    );
    Ok(ordered)
}

fn ease_variant(name: &str) -> String {
    if name == "linear" {
        return "Linear".into();
    }
    let mut variant = String::from("Ease");
    for word in name.split('_').filter(|word| !word.is_empty()) {
        let mut letters = word.chars();
        variant.push(letters.next().unwrap().to_ascii_uppercase());
        variant.extend(letters);
    }
    variant
}

pub fn mirrors(root: &Path) -> AuditResult<[(&'static str, String); 3]> {
    let colors = enum_variants(&root.join("src/ui/theme.rs"), "ColorToken", Some("Custom"))?;
    let eases = parse(&root.join("src/anim/ease.rs"))?
        .items
        .into_iter()
        .filter_map(|item| match item {
            Item::Static(item)
                if public(&item.vis)
                    && matches!(item.ty.as_ref(), Type::Path(ty) if last(&ty.path) == "Easing") =>
            {
                Some(item.ident.to_string())
            }
            _ => None,
        })
        .collect();
    let roles = enum_variants(
        &root.join("src/core/reactive/callback_binding.rs"),
        "BindingRole",
        None,
    )?;
    Ok([
        (
            "color.rs",
            render(
                "Built-in theme colour token identifiers.",
                "ColorTokenId",
                "BUILTIN_COLOR_TOKENS",
                wire_order(colors, COLOR_WIRE_PREFIX, "ColorToken")?
                    .into_iter()
                    .map(|name| (name.clone(), name)),
                "u16",
                Some("color_token"),
            ),
        ),
        (
            "ease.rs",
            render(
                "Built-in animation easing curve identifiers.",
                "EaseId",
                "BUILTIN_EASES",
                wire_order(eases, EASE_WIRE_PREFIX, "Easing")?
                    .into_iter()
                    .map(|name| {
                        let name = name.to_ascii_lowercase();
                        let variant = ease_variant(&name);
                        let name = if name == "linear" {
                            name
                        } else {
                            format!("ease_{name}")
                        };
                        (variant, name)
                    }),
                "u8",
                Some("ease"),
            ),
        ),
        (
            "binding.rs",
            render(
                "Function/callback parameter binding roles shared across macros, IR, compiler, and VM.",
                "BindingRole",
                "BUILTIN_BINDING_ROLES",
                roles.into_iter().map(|name| (name.clone(), name)),
                "u8",
                None,
            ),
        ),
    ])
}

fn render(
    docs: &str,
    id: &str,
    table: &str,
    entries: impl Iterator<Item = (String, String)>,
    raw: &str,
    lookup: Option<&str>,
) -> String {
    let entries: Vec<_> = entries.collect();
    // Color IDs already use repr(u8). Keep the representation while offering from_u16.
    let mut output = format!(
        "// @generated by cargo xtask schema sync — do not edit by hand.\n//! {docs}\n\n\
         #[repr(u8)]\n#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\npub enum {id} {{\n"
    );
    for (variant, _) in &entries {
        writeln!(output, "    {variant},").unwrap();
    }
    writeln!(output, "}}\n\npub const {table}: &[({id}, &str)] = &[").unwrap();
    for (variant, name) in &entries {
        writeln!(output, "    ({id}::{variant}, {name:?}),").unwrap();
    }
    write!(output, "];\n\nimpl {id} {{\n").unwrap();
    writeln!(output, "    pub const COUNT: usize = {table}.len();\n").unwrap();
    writeln!(
        output,
        "    pub const fn from_{raw}(raw: {raw}) -> Option<Self> {{"
    )
    .unwrap();
    writeln!(output, "        if (raw as usize) < Self::COUNT {{").unwrap();
    writeln!(output, "            Some({table}[raw as usize].0)").unwrap();
    output.push_str("        } else {\n            None\n        }\n    }\n}\n");
    if let Some(lookup) = lookup {
        write!(
            output,
            r#"
pub fn {lookup}_by_name(name: &str) -> Option<{id}> {{
    {table}
        .iter()
        .find_map(|(id, n)| (*n == name).then_some(*id))
}}

pub fn {lookup}_by_id(id: {id}) -> Option<&'static str> {{
    Some({table}[id as usize].1)
}}
"#
        )
        .unwrap();
    }
    output
}

#[derive(Default)]
struct CoreItems {
    declarations: BTreeSet<String>,
    external_impls: Vec<(String, String)>,
    components: BTreeSet<String>,
    events: BTreeSet<String>,
    props: BTreeSet<String>,
}

fn test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<Ident>()
                .is_ok_and(|ident| ident == "test")
    })
}

fn module_file(item: &syn::ItemMod, dir: &Path, file: &Path) -> AuditResult<PathBuf> {
    for attr in &item.attrs {
        if attr.path().is_ident("path")
            && let syn::Meta::NameValue(meta) = &attr.meta
            && let syn::Expr::Lit(expr) = &meta.value
            && let syn::Lit::Str(path) = &expr.lit
        {
            return Ok(file.with_file_name(path.value()));
        }
    }
    let name = item.ident.to_string();
    let flat = dir.join(format!("{name}.rs"));
    Ok(if flat.exists() {
        flat
    } else {
        dir.join(name).join("mod.rs")
    })
}

fn implemented_trait(item: &syn::ItemImpl) -> Option<(&Ident, &Ident)> {
    let (negation, trait_path, _) = item.trait_.as_ref()?;
    if negation.is_some() {
        return None;
    }
    let Type::Path(ty) = item.self_ty.as_ref() else {
        return None;
    };
    Some((last(trait_path), last(&ty.path)))
}

fn has_component_attr(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| last(attr.path()) == "component")
}

// Parse the project's event declaration macros where the Rust impl and public
// type are produced by expansion. Payload fields are opaque to classification.
fn macro_events(item: &syn::ItemMacro) -> syn::Result<Vec<String>> {
    let kind = last(&item.mac.path).to_string();
    let parse = |input: ParseStream<'_>| {
        let mut names = Vec::new();
        if kind == "widget_events" {
            input.parse::<Type>()?;
            input.parse::<Token![;]>()?;
        }
        while !input.is_empty() {
            input.call(Attribute::parse_outer)?;
            names.push(input.parse::<Ident>()?.to_string());
            match kind.as_str() {
                "request_event" => {
                    input.parse::<Token![,]>()?;
                    input.parse::<Type>()?;
                }
                "gestures" | "typed_inputs" => {
                    let options;
                    parenthesized!(options in input);
                    options.parse::<Type>()?;
                }
                _ => {}
            }
            if input.peek(syn::token::Brace) {
                let body;
                syn::braced!(body in input);
                body.step(|cursor| {
                    let mut rest = *cursor;
                    while let Some((_, next)) = rest.token_tree() {
                        rest = next;
                    }
                    Ok(((), rest))
                })?;
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(names)
    };
    match kind.as_str() {
        "gestures" | "typed_inputs" | "widget_events" | "notifications" | "press_events"
        | "scroll_events" | "notices" | "request_event" => parse.parse2(item.mac.tokens.clone()),
        _ => Ok(Vec::new()),
    }
}

fn scan_items(
    items: &[Item],
    file: &Path,
    dir: &Path,
    in_props: bool,
    core: &mut CoreItems,
) -> AuditResult<()> {
    let mut local_types = BTreeMap::new();
    for item in items {
        let (ident, vis, attrs) = match item {
            Item::Struct(i) => (&i.ident, &i.vis, &i.attrs),
            Item::Enum(i) => (&i.ident, &i.vis, &i.attrs),
            Item::Union(i) => (&i.ident, &i.vis, &i.attrs),
            _ => continue,
        };
        if test_only(attrs) {
            continue;
        }
        let is_public = public(vis);
        let name = ident.to_string();
        local_types.insert(name.clone(), is_public);
        if is_public {
            core.declarations.insert(name.clone());
            if has_component_attr(attrs) {
                core.components.insert(name.clone());
            }
            if in_props && matches!(item, Item::Struct(_)) {
                core.props.insert(name);
            }
        }
    }
    for item in items {
        match item {
            Item::Impl(item) if !test_only(&item.attrs) => {
                if let Some((trait_name, ty)) = implemented_trait(item)
                    && (trait_name == "Component" || trait_name == "Event")
                    && !item.generics.type_params().any(|param| param.ident == *ty)
                {
                    let name = ty.to_string();
                    match local_types.get(&name) {
                        Some(true) if trait_name == "Component" => {
                            core.components.insert(name);
                        }
                        Some(true) => {
                            core.events.insert(name);
                        }
                        Some(false) => {}
                        None => core.external_impls.push((trait_name.to_string(), name)),
                    }
                }
            }
            Item::Macro(item) if !test_only(&item.attrs) => {
                core.events.extend(macro_events(item).map_err(|err| {
                    format!("{} ({}): {err}", file.display(), last(&item.mac.path))
                })?);
            }
            Item::Mod(item) if !test_only(&item.attrs) => {
                let child_dir = dir.join(item.ident.to_string());
                let in_props =
                    public(&item.vis) && item.ident == "prop" && file.ends_with("ui/property.rs");
                if let Some((_, items)) = &item.content {
                    scan_items(items, file, &child_dir, in_props, core)?;
                } else {
                    let child_file = module_file(item, dir, file)?;
                    let child_dir = if child_file.ends_with("mod.rs") {
                        child_file.parent().unwrap().to_owned()
                    } else {
                        child_file.with_extension("")
                    };
                    scan_items(
                        &parse(&child_file)?.items,
                        &child_file,
                        &child_dir,
                        in_props,
                        core,
                    )?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn classify(root: &Path) -> AuditResult<Vec<String>> {
    let src = root.join("src");
    let lib = src.join("lib.rs");
    let mut core = CoreItems::default();
    scan_items(&parse(&lib)?.items, &lib, &src, false, &mut core)?;

    // Explicit impls can live in a different module from their declaration.
    // This audit pairs unresolved names by their terminal identifier. Rust
    // remains responsible for type and import resolution when compiling.
    for (trait_name, name) in core.external_impls {
        if core.declarations.contains(&name) {
            if trait_name == "Component" {
                core.components.insert(name);
            } else {
                core.events.insert(name);
            }
        }
    }

    let component_names = BUILTIN_WIDGETS
        .iter()
        .filter(|desc| desc.kind == WidgetKind::Component)
        .map(|desc| desc.name)
        .chain(BUILTIN_ENCHANTS.iter().map(|desc| desc.name))
        .collect::<BTreeSet<_>>();
    let event_names = BUILTIN_EVENTS
        .iter()
        .map(|desc| match desc.name {
            "TextChanged" => "Changed",
            "Quitting" => "Quit",
            name => name,
        })
        .collect::<BTreeSet<_>>();
    let prop_names = BUILTIN_PROPS
        .iter()
        .map(|desc| desc.rust_name)
        .collect::<BTreeSet<_>>();

    let mut findings = Vec::new();
    for (kind, actual, schema, excluded, source_less) in [
        (
            "Component",
            core.components,
            component_names,
            INTERNAL_OR_NON_ENCHANT_COMPONENTS,
            &[][..],
        ),
        (
            "Event",
            core.events,
            event_names,
            INTERNAL_OR_NON_VM_EVENTS,
            EVENTS_WITHOUT_OWN_CORE_TYPE,
        ),
        (
            "Prop",
            core.props,
            prop_names,
            NON_VM_PROPS,
            PROPS_OUTSIDE_PROP_MODULE,
        ),
    ] {
        let excluded: BTreeMap<_, _> = excluded.iter().copied().collect();
        let source_less: BTreeMap<_, _> = source_less.iter().copied().collect();
        for name in &actual {
            let name = name.as_str();
            if excluded.contains_key(name) && schema.contains(name) {
                findings.push(format!(
                    "{kind} `{name}` is in both the schema and exclusion list."
                ));
            }
            if source_less.contains_key(name) {
                findings.push(format!(
                    "{kind} `{name}` now has a core declaration. Remove its schema exception."
                ));
            }
            if !schema.contains(name) && !excluded.contains_key(name) {
                findings.push(format!("Unclassified public {kind} `{name}`. Add a descriptor or document an exclusion.\n  {}", scaffold(kind, name)));
            }
        }
        for name in schema {
            if !actual.contains(name) && !source_less.contains_key(name) {
                findings.push(format!(
                    "Stale {kind} schema entry `{name}`: core declaration not found."
                ));
            }
        }
        for name in excluded.keys() {
            if !actual.contains(*name) {
                findings.push(format!(
                    "Stale {kind} exclusion `{name}`: core declaration not found."
                ));
            }
        }
        for name in source_less.keys() {
            let in_schema = match kind {
                "Event" => BUILTIN_EVENTS.iter().any(|desc| desc.name == *name),
                "Prop" => BUILTIN_PROPS.iter().any(|desc| desc.rust_name == *name),
                _ => false,
            };
            if !in_schema {
                findings.push(format!(
                    "Stale {kind} schema exception `{name}`: descriptor not found."
                ));
            }
        }
    }
    Ok(findings)
}

fn scaffold(kind: &str, name: &str) -> String {
    match kind {
        "Component" => format!("{name} => (false, false, &[]), // enchant_table!"),
        "Event" => format!("{name} => Notification, // event_table!"),
        _ => format!(
            "{name} => {{\n        attr_name: \"\",\n        widgets: &[],\n        value_kind: PropValueKind::Opaque,\n        effect_role: PropertyEffectRole::Ordinary,\n        supports_reactive: false,\n        supports_responsive: false,\n    }}, // prop_table!"
        ),
    }
}
