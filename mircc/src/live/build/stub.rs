//! Rust `.d.rs` IDE reference stub renderer for `.mrapi` extension descriptions.

use std::fmt::Write as _;

use mirui_schema::api::{
    ApiDescription, FieldDesc, Receiver, Shape, TyRef, TypeKind, TypeParamDesc, wire,
};

fn render_ty_ref(ns: &str, ty: &TyRef, params: &[TypeParamDesc]) -> String {
    let fmt_list = |items: &[TyRef]| -> String {
        items
            .iter()
            .map(|t| render_ty_ref(ns, t, params))
            .collect::<Vec<_>>()
            .join(", ")
    };
    match ty {
        TyRef::Unit => "()".into(),
        TyRef::Bool => "bool".into(),
        TyRef::Char => "char".into(),
        TyRef::I8 => "i8".into(),
        TyRef::I16 => "i16".into(),
        TyRef::I32 => "i32".into(),
        TyRef::I64 => "i64".into(),
        TyRef::Isize => "isize".into(),
        TyRef::U8 => "u8".into(),
        TyRef::U16 => "u16".into(),
        TyRef::U32 => "u32".into(),
        TyRef::U64 => "u64".into(),
        TyRef::Usize => "usize".into(),
        TyRef::F32 => "f32".into(),
        TyRef::F64 => "f64".into(),
        TyRef::Str => "&str".into(),
        TyRef::String => "String".into(),
        TyRef::Named(p) => {
            let mut base = if p.namespace.is_empty() || p.namespace == ns {
                p.name.to_string()
            } else {
                format!("{}::{}", p.namespace, p.name)
            };
            if !p.args.is_empty() {
                base = format!("{base}<{}>", fmt_list(p.args));
            }
            base
        }
        TyRef::Option(inner) => format!("Option<{}>", render_ty_ref(ns, inner, params)),
        TyRef::Result(ok, err) => format!(
            "Result<{}, {}>",
            render_ty_ref(ns, ok, params),
            render_ty_ref(ns, err, params)
        ),
        TyRef::Tuple([single]) => format!("({},)", render_ty_ref(ns, single, params)),
        TyRef::Tuple(items) => format!("({})", fmt_list(items)),
        TyRef::Array(elem, len) => format!("[{}; {len}]", render_ty_ref(ns, elem, params)),
        TyRef::Slice(elem) => format!("[{}]", render_ty_ref(ns, elem, params)),
        TyRef::Ref(inner) => format!("&{}", render_ty_ref(ns, inner, params)),
        TyRef::RefMut(inner) => format!("&mut {}", render_ty_ref(ns, inner, params)),
        TyRef::Vec(inner) => format!("Vec<{}>", render_ty_ref(ns, inner, params)),
        TyRef::BoundedVec(inner, cap) => {
            format!("BoundedVec<{}, {cap}>", render_ty_ref(ns, inner, params))
        }
        TyRef::FnPtr(args, ret) => {
            format!(
                "fn({}) -> {}",
                fmt_list(args),
                render_ty_ref(ns, ret, params)
            )
        }
        TyRef::Closure(args, ret) => format!(
            "impl FnMut({}) -> {}",
            fmt_list(args),
            render_ty_ref(ns, ret, params)
        ),
        TyRef::Generic(idx) => format!("T{idx}"),
        TyRef::Param(idx) => params
            .get(usize::from(*idx))
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| format!("P{idx}")),
        TyRef::Into(inner) => format!("impl Into<{}>", render_ty_ref(ns, inner, params)),
        TyRef::IntoIter(inner) => {
            format!(
                "impl IntoIterator<Item = {}>",
                render_ty_ref(ns, inner, params)
            )
        }
        TyRef::Cow(inner) => format!("Cow<'static, [{}]>", render_ty_ref(ns, inner, params)),
    }
}

fn render_fn_sig(ns: &str, f: &mirui_schema::api::FnDesc, indent: &str) -> String {
    let self_param = match f.receiver {
        Receiver::None => None,
        Receiver::Value => Some("self".to_string()),
        Receiver::Ref => Some("&self".to_string()),
        Receiver::RefMut => Some("&mut self".to_string()),
    };
    let params: Vec<String> = self_param
        .into_iter()
        .chain(
            f.params
                .iter()
                .map(|p| format!("{}: {}", p.name, render_ty_ref(ns, &p.ty, f.erased))),
        )
        .collect();
    let ret = render_ty_ref(ns, &f.ret, f.erased);
    if ret == "()" {
        format!(
            "{indent}pub fn {}({}) {{ todo!() }}",
            f.name,
            params.join(", ")
        )
    } else {
        format!(
            "{indent}pub fn {}({}) -> {ret} {{ todo!() }}",
            f.name,
            params.join(", ")
        )
    }
}

fn render_fields(ns: &str, params: &[TypeParamDesc], shape: Shape, fields: &[FieldDesc]) -> String {
    match shape {
        Shape::Unit => ";".into(),
        Shape::Tuple => {
            let items: Vec<String> = fields
                .iter()
                .map(|f| format!("pub {}", render_ty_ref(ns, &f.ty, params)))
                .collect();
            format!("({});", items.join(", "))
        }
        Shape::Named => {
            let mut out = String::from(" {\n");
            for f in fields {
                let _ = writeln!(
                    out,
                    "    pub {}: {},",
                    f.name,
                    render_ty_ref(ns, &f.ty, params)
                );
            }
            out.push('}');
            out
        }
    }
}

/// Render a clean, valid Rust `.d.rs` IDE reference stub from raw `.mrapi` wire bytes.
pub fn render_mrapi_stub(bytes: &[u8]) -> Result<String, String> {
    let api: &'static ApiDescription =
        wire::decode(bytes).map_err(|err| format!("invalid .mrapi description ({err:?})"))?;
    let ns = api.namespace;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// Generated by mirui-live from `{ns}` v{} (fingerprint 0x{:016x}).",
        api.version, api.fingerprint
    );
    let _ = writeln!(
        out,
        "// Reference stub for IDE completion and API inspection."
    );
    if !api.mount.is_empty() {
        let _ = writeln!(out, "// Mount path: {}", api.mount);
    }
    out.push('\n');

    for t in api.types {
        let generics = if t.generics.is_empty() {
            String::new()
        } else {
            let names: Vec<&str> = t.generics.iter().map(|p| p.name).collect();
            format!("<{}>", names.join(", "))
        };
        match t.kind {
            TypeKind::Struct { shape, fields } => {
                let _ = writeln!(
                    out,
                    "pub struct {}{}{}\n",
                    t.name,
                    generics,
                    render_fields(ns, t.generics, shape, fields)
                );
            }
            TypeKind::Enum { variants } => {
                let _ = writeln!(out, "pub enum {}{} {{", t.name, generics);
                for v in variants {
                    match v.shape {
                        Shape::Unit => {
                            let _ = writeln!(out, "    {} = {},", v.name, v.discriminant);
                        }
                        Shape::Tuple => {
                            let items: Vec<String> = v
                                .fields
                                .iter()
                                .map(|f| render_ty_ref(ns, &f.ty, t.generics))
                                .collect();
                            let _ = writeln!(out, "    {}({}),", v.name, items.join(", "));
                        }
                        Shape::Named => {
                            let items: Vec<String> = v
                                .fields
                                .iter()
                                .map(|f| {
                                    format!("{}: {}", f.name, render_ty_ref(ns, &f.ty, t.generics))
                                })
                                .collect();
                            let _ = writeln!(out, "    {} {{ {} }},", v.name, items.join(", "));
                        }
                    }
                }
                out.push_str("}\n\n");
            }
            TypeKind::Opaque { slots } => {
                let _ = writeln!(out, "// Opaque handle ({slots} VM slots)");
                let _ = writeln!(out, "pub struct {}{generics};\n", t.name);
            }
            TypeKind::Packed { slots, fields } => {
                let _ = writeln!(out, "// Packed value ({slots} VM slots)");
                let _ = writeln!(
                    out,
                    "pub struct {}{}{}\n",
                    t.name,
                    generics,
                    render_fields(ns, t.generics, Shape::Named, fields)
                );
            }
        }
    }

    for model in api.models {
        if model.is_host_singleton() {
            let _ = writeln!(out, "// Host singleton model");
        }
        let _ = writeln!(out, "pub struct {} {{", model.name);
        for f in model.fields {
            let _ = writeln!(
                out,
                "    pub {}: {},",
                f.name,
                render_ty_ref(ns, &f.ty, &[])
            );
        }
        out.push_str("}\n");
        if !model.methods.is_empty() || !model.constructors.is_empty() {
            let _ = writeln!(out, "impl {} {{", model.name);
            for c in model.constructors {
                let _ = writeln!(out, "{}", render_fn_sig(ns, c, "    "));
            }
            for m in model.methods {
                let _ = writeln!(out, "{}", render_fn_sig(ns, m, "    "));
            }
            out.push_str("}\n");
        }
        out.push('\n');
    }

    for module in api.modules {
        if module.consts.is_empty() && module.fns.is_empty() {
            continue;
        }
        if !module.path.is_empty() {
            let _ = writeln!(out, "// Module: {}", module.path);
        }
        for c in module.consts {
            let _ = writeln!(
                out,
                "pub const {}: {} = todo!();",
                c.name,
                render_ty_ref(ns, &c.ty, &[])
            );
        }
        for f in module.fns {
            let _ = writeln!(out, "{}", render_fn_sig(ns, f, ""));
        }
        out.push('\n');
    }

    for comp in api.components {
        let _ = writeln!(out, "// Component: {}", comp.name);
        let _ = writeln!(out, "pub struct {} {{", comp.name);
        for f in comp.fields {
            let _ = writeln!(
                out,
                "    pub {}: {},",
                f.name,
                render_ty_ref(ns, &f.ty, &[])
            );
        }
        out.push_str("}\n");
        if !comp.builders.is_empty() {
            let _ = writeln!(out, "impl {} {{", comp.name);
            for b in comp.builders {
                let _ = writeln!(out, "{}", render_fn_sig(ns, b, "    "));
            }
            out.push_str("}\n");
        }
        out.push('\n');
    }

    for widget in api.widgets {
        let _ = writeln!(out, "// Widget: {}", widget.name);
        let _ = writeln!(out, "pub struct {};\n", widget.name);
    }

    Ok(out)
}

#[cfg(test)]
#[path = "../../../tests/unit/live/build/stub.rs"]
mod tests;
