//! Auto `.mrapi` extension discovery/caching, Rust `.d.rs` IDE stub rendering,
//! and in-process `.mirx` / `.rs` / `mirvm.toml` build pipeline for `mirui-live`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mirui_live::manifest::DeviceManifest;
use mirui_live::wire::Caps;
use mirui_schema::api::{
    ApiDescription, FieldDesc, Receiver, Shape, TyRef, TypeKind, TypeParamDesc, wire,
};
use mirvm::ModulePackage;

use crate::Compiler;
use crate::pack::{PackOptions, pack_manifest_in_memory};

use super::session::LiveSession;

/// Default local cache directory relative to the current working directory.
pub fn default_cache_root() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".mirui-cache")
}

/// Sanitize a namespace identifier into a safe filename component.
pub(crate) fn safe_filename(ns: &str) -> String {
    let clean: String = ns
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        String::from("extension")
    } else {
        clean
    }
}

/// A single `.mrapi` extension description synced from a connected device.
pub struct PulledMrapi {
    pub namespace: String,
    pub fingerprint: u64,
    pub cache_path: PathBuf,
    pub bytes: Vec<u8>,
}

/// Pull all downloadable extension `.mrapi` descriptions from `session` into
/// `<cache_root>/mrapi/<ns>-<fp:016x>.mrapi` and return their on-disk paths.
///
/// Built-in `"lang"` and `"mirui"` namespaces are skipped because `mircc` already
/// compiles against the core SDK descriptions.
pub fn sync_device_mrapi(
    session: &mut dyn LiveSession,
    cache_root: &Path,
    filter_namespace: Option<&str>,
    timeout: Duration,
) -> Result<Vec<PulledMrapi>, String> {
    if !session.device_info().caps.contains(Caps::NATIVE_MANIFEST) {
        return Ok(Vec::new());
    }
    let manifest_bytes = session.query_caps(timeout)?;
    let manifest = DeviceManifest::decode(&manifest_bytes)
        .ok_or_else(|| "device returned malformed native capability manifest".to_string())?;

    let mrapi_dir = cache_root.join("mrapi");
    let mut pulled = Vec::new();
    for api in &manifest.apis {
        if let Some(wanted) = filter_namespace {
            if api.namespace != wanted {
                continue;
            }
        } else if api.namespace == "lang" || api.namespace == "mirui" {
            continue;
        }
        if !api.has_desc() {
            if filter_namespace.is_some() {
                return Err(format!(
                    "device namespace `{}` does not export a downloadable .mrapi description",
                    api.namespace
                ));
            }
            continue;
        }
        let cache_file = mrapi_dir.join(format!(
            "{}-{:016x}.mrapi",
            safe_filename(api.namespace),
            api.fingerprint
        ));
        let bytes = match std::fs::read(&cache_file) {
            Ok(cached)
                if wire::decode(&cached).is_ok_and(|d| {
                    d.namespace == api.namespace && d.fingerprint == api.fingerprint
                }) =>
            {
                cached
            }
            _ => {
                let fresh = session.query_api_desc(api.namespace, timeout)?;
                let decoded = wire::decode(&fresh).map_err(|err| {
                    format!(
                        "device returned invalid .mrapi for `{}` ({err:?})",
                        api.namespace
                    )
                })?;
                if decoded.namespace != api.namespace {
                    return Err(format!(
                        "device .mrapi namespace mismatch: expected `{}`, got `{}`",
                        api.namespace, decoded.namespace
                    ));
                }
                if std::fs::create_dir_all(&mrapi_dir).is_ok() {
                    let tmp = mrapi_dir.join(format!(
                        ".{}-{}.tmp",
                        safe_filename(api.namespace),
                        std::process::id()
                    ));
                    if std::fs::write(&tmp, &fresh).is_ok() {
                        let _ = std::fs::rename(&tmp, &cache_file);
                    } else {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
                fresh
            }
        };
        pulled.push(PulledMrapi {
            namespace: api.namespace.to_string(),
            fingerprint: api.fingerprint,
            cache_path: cache_file,
            bytes,
        });
    }
    if let Some(wanted) = filter_namespace
        && pulled.is_empty()
    {
        return Err(format!(
            "namespace `{wanted}` not found in device capability manifest"
        ));
    }
    Ok(pulled)
}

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

/// Output of preparing a `.mirx` bundle from a `.mirx`, `.rs`, `mirvm.toml`, or directory input.
pub struct PreparedBundle {
    pub mirx_bytes: Vec<u8>,
    pub watched_paths: Vec<PathBuf>,
    pub token: String,
    pub summary: String,
}

/// Options controlling in-process module compilation for `upload` / `watch` / `pin`.
#[derive(Clone, Debug, Default)]
pub struct PrepareOptions {
    pub extra_apis: Vec<PathBuf>,
    pub icu_bin: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub offline: bool,
    pub target_color_format: Option<String>,
}

fn has_ext_ci(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(expected))
}

fn collect_sibling_rs(entry_rs: &Path) -> Vec<PathBuf> {
    let Some(parent) = entry_rs.parent() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && has_ext_ci(&path, "rs") {
                out.push(path);
            }
        }
    }
    out
}

/// Compile or load `<input>` into a ready-to-upload `.mirx` package plus watched file paths.
pub fn prepare_bundle(input: &Path, opts: &PrepareOptions) -> Result<PreparedBundle, String> {
    if !input.exists() {
        return Err(format!("input `{}` does not exist", input.display()));
    }

    if input.is_dir() {
        let manifest = input.join("mirvm.toml");
        if !manifest.is_file() {
            return Err(format!("no `mirvm.toml` found in `{}`", input.display()));
        }
        return prepare_manifest(&manifest, opts);
    }

    if has_ext_ci(input, "mirx") {
        let mirx_bytes = std::fs::read(input)
            .map_err(|err| format!("failed to read `{}`: {err}", input.display()))?;
        let token = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("playground")
            .to_string();
        return Ok(PreparedBundle {
            summary: format!(
                "{} ({} B prebuilt .mirx)",
                input.display(),
                mirx_bytes.len()
            ),
            mirx_bytes,
            watched_paths: vec![input.to_path_buf()],
            token,
        });
    }

    if has_ext_ci(input, "toml") {
        return prepare_manifest(input, opts);
    }

    if has_ext_ci(input, "rs") {
        let mut compiler = Compiler::new();
        for api_path in &opts.extra_apis {
            compiler = compiler.with_api_file(api_path)?;
        }
        let compiled = compiler
            .compile_file(input)
            .map_err(|err| format!("compile failed: {err}"))?;
        let mirx_bytes = ModulePackage::new(compiled.mrvm_bytes)
            .encode_mirx()
            .map_err(|err| format!("MIRX packaging failed: {err}"))?;
        let mut watched = vec![input.to_path_buf()];
        watched.extend(collect_sibling_rs(input));
        watched.extend(opts.extra_apis.iter().cloned());
        watched.sort();
        watched.dedup();
        let token = compiled.summary.module_name.clone();
        return Ok(PreparedBundle {
            summary: format!(
                "{} ({} B .mirx, {} composes)",
                token,
                mirx_bytes.len(),
                compiled.summary.composes.len()
            ),
            mirx_bytes,
            watched_paths: watched,
            token,
        });
    }

    Err(format!(
        "unsupported input `{}` (expected `.mirx`, `.rs`, `mirvm.toml`, or project directory)",
        input.display()
    ))
}

fn prepare_manifest(manifest_path: &Path, opts: &PrepareOptions) -> Result<PreparedBundle, String> {
    let pack_opts = PackOptions {
        icu_bin: opts.icu_bin.clone(),
        cache_dir: opts.cache_dir.clone(),
        offline: opts.offline,
        extensions: opts.extra_apis.clone(),
        default_image_format: opts.target_color_format.clone(),
        ..PackOptions::default()
    };
    let packed = pack_manifest_in_memory(manifest_path, &pack_opts)
        .map_err(|err| format!("pack failed: {err}"))?;
    let mut watched = packed.watched_paths;
    if let Some(entry_rs) = watched.get(1).cloned() {
        watched.extend(collect_sibling_rs(&entry_rs));
    }
    watched.sort();
    watched.dedup();
    Ok(PreparedBundle {
        summary: format!(
            "{} ({} B .mirx, {} assets)",
            packed.summary.module_name,
            packed.mirx_bytes.len(),
            packed.asset_count
        ),
        mirx_bytes: packed.mirx_bytes,
        watched_paths: watched,
        token: packed.summary.module_name,
    })
}
