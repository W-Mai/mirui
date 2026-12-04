//! Host-side source checks shared by xtask and the compiler's parity test.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use mirui_schema::{
    anim::{ANIM_SLOTS, PlayMode},
    color::BUILTIN_COLOR_TOKENS,
    ecs::{BUILTIN_ECS_COMPS, BUILTIN_ECS_RESOURCES, EcsFieldKind},
    enchant::BUILTIN_ENCHANTS,
    event::BUILTIN_EVENTS,
    font::BuiltinFontToken,
    icon::IconId,
    input::{PointerFocus, ScrollAxis, TouchAction},
    layout::{AlignItems, FlexDirection, FlexWrap, JustifyContent, Position},
    prop::BUILTIN_PROPS,
    render::CompositeMode,
    state::{InteractionState, MotionPolicy, PressCancelReason, ScrollEndReason, UserState},
    style::{STYLE_FIELDS, StyleTarget},
    system::SystemSlot,
    text::{PageDirection, TextAlign, TextDirection, TextOverflow, TextVerticalAlign, TextWrap},
    widget::{BUILTIN_WIDGETS, RESERVED_LAYOUT_NAMES, WidgetKind},
};
use syn::parse::{ParseStream, Parser};
use syn::{Attribute, Fields, Ident, Item, Token, Type, Visibility, parenthesized};

type AuditResult<T> = Result<T, Box<dyn std::error::Error>>;

#[path = "backends.rs"]
mod backends;
#[path = "catalog.rs"]
mod catalog;
#[path = "copies.rs"]
mod copies;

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

// This prefix preserves existing wire order when the source uses a different
// declaration order. New source entries append in declaration order.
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

pub fn mirrors(root: &Path) -> AuditResult<[(&'static str, String); 2]> {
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
    structs: BTreeMap<String, Fields>,
    enums: BTreeSet<String>,
    resources: BTreeSet<String>,
    greedy_viewports: BTreeSet<String>,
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
                "widget_events" => {
                    // `Kind as "ApiName"`: the API name is the native description's.
                    input.parse::<Token![as]>()?;
                    input.parse::<syn::LitStr>()?;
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
            match item {
                Item::Struct(item) => {
                    let keep_existing = matches!(item.fields, Fields::Unit)
                        && core
                            .structs
                            .get(&name)
                            .is_some_and(|existing| !matches!(existing, Fields::Unit));
                    if !keep_existing {
                        core.structs.insert(name.clone(), item.fields.clone());
                    }
                }
                Item::Enum(_) => {
                    core.enums.insert(name.clone());
                }
                _ => {}
            }
            if attrs
                .iter()
                .any(|attr| last(attr.path()) == "greedy_viewport")
            {
                core.greedy_viewports.insert(name.clone());
            }
            if attrs.iter().any(|attr| last(attr.path()) == "resource") {
                core.resources.insert(name.clone());
            }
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
    for (trait_name, name) in std::mem::take(&mut core.external_impls) {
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
    audit_ecs(&core, &mut findings);
    audit_styles(&core, &mut findings);
    audit_layouts(&mut findings);
    audit_viewports(&core, &mut findings);
    audit_anim_slots(root, &mut findings)?;
    audit_wire_enums(root, &mut findings)?;
    audit_named_sets(root, &mut findings)?;
    copies::audit(root, &mut findings)?;
    backends::audit(root, &mut findings)?;
    for desc in BUILTIN_PROPS {
        if (desc.supports_reactive || desc.supports_responsive)
            && !core.props.contains(desc.rust_name)
            && !TYPED_FIELD_PROPS.contains(&desc.rust_name)
        {
            findings.push(format!(
                "Schema property `{}` supports binding but `ui::property::prop` does not declare it.",
                desc.rust_name
            ));
        }
    }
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

fn named_field<'a>(fields: &'a Fields, name: &str) -> Option<&'a syn::Field> {
    fields
        .iter()
        .find(|field| field.ident.as_ref().is_some_and(|ident| ident == name))
}

fn field_path<'a>(core: &'a CoreItems, ty: &str, path: &str) -> Option<&'a syn::Field> {
    let mut fields = core.structs.get(ty)?;
    let mut segments = path.split('.').peekable();
    while let Some(segment) = segments.next() {
        let field = match fields {
            Fields::Unnamed(fields) => fields.unnamed.iter().nth(segment.parse::<usize>().ok()?),
            _ => named_field(fields, segment),
        }?;
        if segments.peek().is_none() {
            return Some(field);
        }
        let Type::Path(path) = &field.ty else {
            return None;
        };
        // Match the terminal type name, as for component impls above.
        fields = core.structs.get(&last(&path.path).to_string())?;
    }
    None
}

fn audit_ecs(core: &CoreItems, findings: &mut Vec<String>) {
    for desc in BUILTIN_ECS_COMPS {
        if !core.components.contains(desc.name) {
            findings.push(format!(
                "Stale ECS component `{}`: core Component not found.",
                desc.name
            ));
        }
        for field in desc.fields {
            let exists = match (desc.name, field.name) {
                // Both DSL spellings expose Text's private content through its accessor.
                ("Text", "0" | "content") => field_path(core, "Text", "content").is_some(),
                ("DropShadow", "offset.0" | "offset.1") => {
                    field_path(core, "DropShadow", "offset").is_some()
                }
                ("InteractionState" | "UserState", "") => {
                    field.kind == EcsFieldKind::Enum && core.enums.contains(desc.name)
                }
                (ty, path) => field_path(core, ty, path).is_some(),
            };
            if !exists {
                findings.push(format!(
                    "Stale ECS field `{}::{}`: core field not found.",
                    desc.name, field.name
                ));
            }
        }
    }
    for &(_, name) in BUILTIN_ECS_RESOURCES {
        if !core.structs.contains_key(name) && !core.enums.contains(name) {
            findings.push(format!(
                "Stale ECS resource `{name}`: public core struct or enum not found."
            ));
        }
    }
    for name in &core.resources {
        if !BUILTIN_ECS_RESOURCES
            .iter()
            .any(|&(_, resource)| resource == name)
        {
            findings.push(format!(
                "Unclassified public ECS resource `{name}`. Add an ecs_res_table! entry."
            ));
        }
    }
}

fn audit_styles(core: &CoreItems, findings: &mut Vec<String>) {
    let mut covered = BTreeSet::new();
    for desc in STYLE_FIELDS {
        let ty = match desc.target {
            StyleTarget::Common => "Style",
            StyleTarget::Layout => "LayoutStyle",
            StyleTarget::Button => "Button",
            StyleTarget::Text => "Text",
        };
        let source = field_path(core, ty, desc.key);
        if source.is_none_or(|field| ty != "Text" && !public(&field.vis)) {
            findings.push(format!(
                "Stale style descriptor `{ty}::{}`: core field not found.",
                desc.key
            ));
        }
        covered.insert((ty, desc.key));

        if matches!(desc.id, mirui_schema::style::StyleFieldId::Paragraph) {
            if !source.is_some_and(|field| {
                matches!(&field.ty, Type::Path(path) if last(&path.path) == "ParagraphStyle")
            }) {
                findings.push("The paragraph style descriptor requires Text::paragraph to hold ParagraphStyle.".into());
            }
            for &alias in desc.aliases {
                match PARAGRAPH_STYLE_ALIASES
                    .iter()
                    .find(|&&(name, _)| name == alias)
                {
                    Some(&(_, field)) => {
                        covered.insert(("ParagraphStyle", field));
                        if field_path(core, "ParagraphStyle", field)
                            .is_none_or(|field| !public(&field.vis))
                        {
                            findings.push(format!("Stale paragraph alias `{alias}`: public `ParagraphStyle::{field}` not found."));
                        }
                    }
                    None => findings.push(format!("Unclassified paragraph alias `{alias}`.")),
                }
            }
        }
    }
    for &(ty, field, _) in NON_SCHEMA_STYLE_FIELDS {
        if field_path(core, ty, field).is_none_or(|field| !public(&field.vis)) {
            findings.push(format!("Stale style exclusion `{ty}::{field}`."));
        }
        if !covered.insert((ty, field)) {
            findings.push(format!(
                "Style field `{ty}::{field}` has both a descriptor and an exclusion."
            ));
        }
    }
    for ty in ["Style", "LayoutStyle", "Button", "ParagraphStyle"] {
        let Some(fields) = core.structs.get(ty) else {
            findings.push(format!("Core style struct `{ty}` not found."));
            continue;
        };
        for (index, field) in fields
            .iter()
            .enumerate()
            .filter(|(_, field)| public(&field.vis))
        {
            let name = field
                .ident
                .as_ref()
                .map_or_else(|| index.to_string(), ToString::to_string);
            if !covered.contains(&(ty, name.as_str())) {
                findings.push(format!("Unclassified public style field `{ty}::{name}`. Add a descriptor or document an exclusion."));
            }
        }
    }
}

fn audit_layouts(findings: &mut Vec<String>) {
    use miril::ui::{UiNodeIr, UiWidgetKind, parse_ui};

    let layouts: BTreeSet<_> = BUILTIN_WIDGETS
        .iter()
        .filter(|desc| desc.kind == WidgetKind::Layout)
        .map(|desc| desc.name)
        .collect();
    let reserved: BTreeSet<_> = RESERVED_LAYOUT_NAMES.iter().copied().collect();
    if layouts != reserved || reserved.len() != RESERVED_LAYOUT_NAMES.len() {
        findings.push(format!("Widget layout descriptors and reserved layout names differ. Descriptors {layouts:?}, reserved names {reserved:?}."));
    }
    for desc in BUILTIN_WIDGETS {
        let expected = match desc.kind {
            WidgetKind::Layout => UiWidgetKind::Layout,
            WidgetKind::Component => UiWidgetKind::Component,
        };
        let parsed = format!("{}()", desc.name)
            .parse()
            .ok()
            .and_then(|tokens| parse_ui(tokens).ok());
        if !parsed.is_some_and(|tree| matches!(&tree.nodes[..], [UiNodeIr::Widget(node)] if node.kind == expected && node.widget_id == Some(desc.id))) {
            findings.push(format!("miril parses widget `{}` differently from its descriptor.", desc.name));
        }
    }
}

// Native builds read a component's viewport behaviour from its type, dynamic
// modules from its descriptor.
fn audit_viewports(core: &CoreItems, findings: &mut Vec<String>) {
    for desc in BUILTIN_WIDGETS {
        if desc.kind == WidgetKind::Component
            && desc.greedy_viewport != core.greedy_viewports.contains(desc.name)
        {
            findings.push(format!(
                "`{}` disagrees with its descriptor about `#[greedy_viewport]`.",
                desc.name
            ));
        }
    }
}

// Native enums whose declaration order is the wire code.
fn audit_wire_enums(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    macro_rules! check {
        ($($file:literal => $name:ident),+ $(,)?) => {$({
            let core = enum_variants(&root.join($file), stringify!($name), None)?;
            let schema: Vec<_> = $name::ALL.iter().map(|value| value.name()).collect();
            if core != schema {
                findings.push(format!(
                    "`{}` differs from its schema wire table. Core {core:?}, schema {schema:?}.",
                    stringify!($name)
                ));
            }
        })+};
    }
    check!(
        "src/anim/mod.rs" => PlayMode,
        "src/anim/property.rs" => MotionPolicy,
        "src/ecs/system.rs" => SystemSlot,
        "src/input/event/focus.rs" => PointerFocus,
        "src/input/event/press.rs" => PressCancelReason,
        "src/input/event/scroll/components.rs" => ScrollAxis,
        "src/input/event/scroll/components.rs" => TouchAction,
        "src/input/event/scroll/notification.rs" => ScrollEndReason,
        "src/render/command.rs" => CompositeMode,
        "src/ui/layout/node.rs" => AlignItems,
        "src/ui/layout/node.rs" => FlexDirection,
        "src/ui/layout/node.rs" => FlexWrap,
        "src/ui/layout/node.rs" => JustifyContent,
        "src/ui/layout/node.rs" => Position,
        "src/ui/state.rs" => InteractionState,
        "src/ui/state.rs" => UserState,
        "src/ui/widgets/navigation/transition.rs" => PageDirection,
        "src/ui/widgets/text.rs" => TextAlign,
        "src/ui/widgets/text.rs" => TextDirection,
        "src/ui/widgets/text.rs" => TextOverflow,
        "src/ui/widgets/text.rs" => TextVerticalAlign,
        "src/ui/widgets/text.rs" => TextWrap,
    );
    Ok(())
}

// Named sets whose wire codes come only from the schema; `Custom` carries user names.
fn audit_named_sets(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    let mut compare = |table: &str, core: Vec<String>, schema: Vec<&str>| {
        let core: BTreeSet<_> = core.iter().map(String::as_str).collect();
        let schema: BTreeSet<_> = schema.into_iter().collect();
        if core != schema {
            findings.push(format!(
                "{table} differs from the schema. Core {core:?}, schema {schema:?}."
            ));
        }
    };
    compare(
        "ColorToken",
        enum_variants(&root.join("src/ui/theme.rs"), "ColorToken", Some("Custom"))?,
        BUILTIN_COLOR_TOKENS.iter().map(|&(_, name)| name).collect(),
    );
    compare(
        "FontToken",
        enum_variants(
            &root.join("src/render/font/mod.rs"),
            "FontToken",
            Some("Custom"),
        )?,
        BuiltinFontToken::ALL
            .iter()
            .map(|font| font.name())
            .collect(),
    );
    let icons = parse(&root.join("src/ui/icons/mod.rs"))?
        .items
        .into_iter()
        .filter_map(|item| match item {
            Item::Const(item)
                if public(&item.vis)
                    && matches!(item.ty.as_ref(), Type::Path(ty) if last(&ty.path) == "IconAsset") =>
            {
                Some(item.ident.to_string())
            }
            _ => None,
        })
        .collect();
    compare(
        "Icon set",
        icons,
        IconId::ALL.iter().map(|icon| icon.const_name()).collect(),
    );
    Ok(())
}

fn audit_anim_slots(root: &Path, findings: &mut Vec<String>) -> AuditResult<()> {
    let file = parse(&root.join("src/anim/property/slots.rs"))?;
    let style_slots = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Macro(item) if item.mac.path.is_ident("style_slots") => Some(&item.mac),
            _ => None,
        })
        .ok_or("Missing style_slots! animation table")?;
    let style_slots = style_slots.parse_body_with(|input: ParseStream<'_>| {
        let mut names = BTreeSet::new();
        while !input.is_empty() {
            let slot = input.parse::<Ident>()?;
            input.parse::<Token![=>]>()?;
            input.parse::<syn::ExprCall>()?;
            input.parse::<Token![,]>()?;
            input.parse::<syn::Expr>()?;
            input.parse::<Token![;]>()?;
            if !names.insert(slot.to_string()) {
                return Err(syn::Error::new(slot.span(), "duplicate animation slot"));
            }
        }
        Ok(names)
    })?;
    let accessors = file
        .items
        .iter()
        .find_map(|item| match item {
            Item::Impl(item)
                if implemented_trait(item)
                    .is_some_and(|(tr, ty)| tr == "SlotAccess" && ty == "AnimSlot") =>
            {
                Some(item)
            }
            _ => None,
        })
        .ok_or("Missing SlotAccess implementation for AnimSlot")?;
    let declared: BTreeSet<_> = ANIM_SLOTS
        .iter()
        .map(|(id, _, _)| format!("{id:?}"))
        .collect();
    for (method, style_handler) in [("read", "read_style"), ("write", "write_style")] {
        let dispatch = accessors
            .items
            .iter()
            .find_map(|item| {
                let syn::ImplItem::Fn(item) = item else {
                    return None;
                };
                if item.sig.ident != method {
                    return None;
                }
                // The read match is wrapped in Some; the write match is the tail expression.
                let syn::Stmt::Expr(expr, None) = item.block.stmts.last()? else {
                    return None;
                };
                let expr = match expr {
                    syn::Expr::Call(call) => call.args.first()?,
                    _ => expr,
                };
                match expr {
                    syn::Expr::Match(dispatch) => Some(dispatch),
                    _ => None,
                }
            })
            .ok_or_else(|| format!("Missing AnimSlot {method} dispatch"))?;
        let mut handled = BTreeSet::new();
        for arm in dispatch.arms.iter().filter(|arm| arm.guard.is_none()) {
            if matches!(arm.pat, syn::Pat::Wild(_)) {
                let body = match arm.body.as_ref() {
                    syn::Expr::Return(expr) => expr.expr.as_deref().unwrap_or(&arm.body),
                    expr => expr,
                };
                if matches!(body, syn::Expr::Call(call)
                    if matches!(call.func.as_ref(), syn::Expr::Path(path) if path.path.is_ident(style_handler)))
                {
                    handled.extend(style_slots.iter().cloned());
                }
            }
            let pattern = match &arm.pat {
                syn::Pat::Tuple(tuple) => tuple.elems.first().unwrap_or(&arm.pat),
                _ => &arm.pat,
            };
            collect_slot_patterns(pattern, &mut handled);
        }
        for name in declared.difference(&handled) {
            findings.push(format!(
                "Animation slot `{name}` has no core {method} handler."
            ));
        }
        for name in handled.difference(&declared) {
            findings.push(format!(
                "Core animation {method} handler `{name}` has no schema slot."
            ));
        }
    }
    Ok(())
}

fn collect_slot_patterns(pat: &syn::Pat, handled: &mut BTreeSet<String>) {
    match pat {
        syn::Pat::Path(path)
            if path
                .path
                .segments
                .first()
                .is_some_and(|segment| segment.ident == "Self" || segment.ident == "AnimSlot") =>
        {
            handled.insert(last(&path.path).to_string());
        }
        syn::Pat::Or(or) => {
            for pat in &or.cases {
                collect_slot_patterns(pat, handled);
            }
        }
        _ => {}
    }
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
