//! Inspect a native API file and label the same local IDs in a firmware profile.

mod callable;

use callable::{qualified, signature, type_name};
use mirui::api::{
    API_FORMAT_VERSION, ApiDescription, CallableRef, FieldDesc, Shape, TypeKind, TypeParamDesc,
    wire,
};
use std::fmt::Write;

#[derive(Clone, Copy)]
pub(crate) enum Listing {
    Profile,
    Description,
}

impl Listing {
    pub(crate) fn describe_call(
        self,
        namespace: &str,
        call: CallableRef,
    ) -> (&'static str, String) {
        callable::describe(namespace, call, self)
    }

    pub(crate) fn write_call(self, out: &mut String, namespace: &str, id: u16, call: CallableRef) {
        let (kind, label) = self.describe_call(namespace, call);
        writeln!(
            out,
            "  {}#{id:<5}  {kind:<18}  {}",
            namespace.escape_debug(),
            label.escape_debug()
        )
        .unwrap();
    }
}

pub(crate) fn count_label(n: usize) -> String {
    format!("{n} {}", if n == 1 { "call" } else { "calls" })
}

fn fields(namespace: &str, params: &[TypeParamDesc], shape: Shape, fields: &[FieldDesc]) -> String {
    let items = fields
        .iter()
        .map(|f| {
            let ty = type_name(namespace, &f.ty, &[], params);
            if shape == Shape::Named {
                format!("{}: {ty}", f.name)
            } else {
                ty
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    match shape {
        Shape::Named if fields.is_empty() => " {}".into(),
        Shape::Named => format!(" {{ {items} }}"),
        Shape::Tuple => format!("({items})"),
        Shape::Unit => String::new(),
    }
}

fn generics<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names = names.collect::<Vec<_>>();
    if names.is_empty() {
        String::new()
    } else {
        format!("<{}>", names.join(", "))
    }
}

// These declarations have no local ID of their own. A type-only extension
// can have a useful description even when the call table is empty.
fn declarations(out: &mut String, api: &ApiDescription) {
    let ns = api.namespace;
    let mut line = |item: String| writeln!(out, "  {}", item.escape_debug()).unwrap();
    for t in api.types {
        let name = format!("{}{}", t.name, generics(t.generics.iter().map(|p| p.name)));
        let fields = |shape, f| fields(ns, t.generics, shape, f);
        match t.kind {
            TypeKind::Struct { shape, fields: f } => {
                line(format!("struct {name}{}", fields(shape, f)))
            }
            TypeKind::Enum { variants } => {
                line(format!("enum {name}"));
                for v in variants {
                    line(format!(
                        "  {}{} = {}",
                        v.name,
                        fields(v.shape, v.fields),
                        v.discriminant
                    ));
                }
            }
            TypeKind::Opaque { slots } => line(format!("opaque {name} (slots={slots})")),
            TypeKind::Packed { slots, fields: f } => line(format!(
                "packed {name}{} (slots={slots})",
                fields(Shape::Named, f)
            )),
        }
    }
    for alias in api.aliases {
        let target = qualified(alias.namespace.unwrap_or(ns), alias.target);
        line(format!("use {target} as {}", alias.path));
    }
    for a in api.type_aliases {
        let name = qualified(a.module, a.name);
        line(format!(
            "type {name}{} = {}",
            generics(a.params.iter().copied()),
            type_name(ns, &a.target, a.params, &[])
        ));
    }
    for t in api.traits {
        line(format!("trait {}", t.name));
        for a in t.assoc_types {
            line(format!("  type {a}"));
        }
        for method in t.methods {
            line(format!("  {}", signature(ns, method, t.assoc_types)));
        }
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Result<String, String> {
    let api = wire::decode(bytes).map_err(|err| format!("invalid API description ({err:?})"))?;
    let count = api.callable_count();
    if count > usize::from(u16::MAX) + 1 {
        return Err(format!(
            "too many native calls for a 16-bit local ID ({count})"
        ));
    }
    let mut out = format!(
        "Native API  {:?} v{}  0x{:016x}\nFormat      MIRUIAPI v{API_FORMAT_VERSION}  {} bytes\n",
        api.namespace,
        api.version,
        api.fingerprint,
        bytes.len()
    );
    if !api.mount.is_empty() {
        writeln!(out, "Mount       {}", api.mount.escape_debug()).unwrap();
    }
    writeln!(
        out,
        "Tables      types={} widgets={} components={} models={} resources={} events={} composes={}",
        api.types.len(), api.widgets.len(), api.components.len(), api.models.len(),
        api.resources.len(), api.events.len(), api.composes.len()
    ).unwrap();
    if !api.types.is_empty()
        || !api.aliases.is_empty()
        || !api.type_aliases.is_empty()
        || !api.traits.is_empty()
    {
        out.push_str("\nDeclarations\n");
        declarations(&mut out, api);
    }
    writeln!(out, "\n{}", count_label(count)).unwrap();
    for (id, call) in api.callables() {
        Listing::Description.write_call(&mut out, api.namespace, id, call);
    }
    Ok(out)
}

pub(super) fn inspect_json(bytes: &[u8]) -> Result<serde_json::Value, String> {
    let api = wire::decode(bytes).map_err(|err| format!("invalid API description ({err:?})"))?;
    let count = api.callable_count();
    if count > usize::from(u16::MAX) + 1 {
        return Err(format!(
            "too many native calls for a 16-bit local ID ({count})"
        ));
    }
    let calls: Vec<serde_json::Value> = api
        .callables()
        .map(|(id, call)| {
            let (kind, label) = Listing::Description.describe_call(api.namespace, call);
            serde_json::json!({
                "id": id,
                "kind": kind,
                "label": label,
            })
        })
        .collect();
    Ok(serde_json::json!({
        "kind": "api",
        "namespace": api.namespace,
        "version": api.version,
        "fingerprint": format!("0x{:016x}", api.fingerprint),
        "format_version": API_FORMAT_VERSION,
        "bytes": bytes.len(),
        "mount": (!api.mount.is_empty()).then_some(api.mount),
        "tables": {
            "types": api.types.len(),
            "widgets": api.widgets.len(),
            "components": api.components.len(),
            "models": api.models.len(),
            "resources": api.resources.len(),
            "events": api.events.len(),
            "composes": api.composes.len(),
        },
        "calls": calls,
    }))
}
