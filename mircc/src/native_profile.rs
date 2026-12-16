//! Build a firmware profile from the verified import tables of one or more modules.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::Path;

use mirui::api::{ApiDescription, Mirui, Mirx, NativeApi};
use mirvm::{Module, lang};

use super::{take_flag_value, write_output_file};

mod inspect;

pub(super) use inspect::inspect;

struct Namespace {
    version: u32,
    fingerprint: u64,
    ids: BTreeSet<u16>,
}

type Imports = BTreeMap<String, Namespace>;

fn builtin(name: &str) -> Option<(&'static str, &'static ApiDescription)> {
    match name {
        "mirui" => Some(("::mirui::api::Mirui", Mirui::description())),
        "mirx" => Some(("::mirui::api::Mirx", Mirx::description())),
        #[cfg(feature = "audio")]
        "mirui_audio" => Some((
            "::mirui::api::MiruiAudio",
            mirui::api::MiruiAudio::description(),
        )),
        _ => None,
    }
}

fn collect(imports: &mut Imports, bytes: Vec<u8>) -> Result<(), String> {
    let module = if bytes.starts_with(b"MRVM") {
        Module::from_mrvm(bytes)
    } else {
        Module::from_mirx(bytes)
    }
    .map_err(|err| format!("invalid module ({err})"))?;
    let view = module.view().ok_or("missing bytecode")?;
    let mut deps = Vec::with_capacity(usize::from(view.native_dep_count()));
    for i in 0..view.native_dep_count() {
        let dep = view.get_native_dep(i).ok_or("invalid native dependency")?;
        let name = view
            .get_str(dep.namespace_str_idx)
            .ok_or("invalid namespace")?;
        let identity = (dep.version, dep.fingerprint);
        let limit = if name == lang::NAMESPACE {
            if identity != (0, 0) {
                return Err("invalid lang dependency".into());
            }
            lang::INTRINSICS.len()
        } else {
            let limit = if let Some((_, api)) = builtin(name) {
                if identity != (api.version, api.fingerprint) {
                    return Err(format!("incompatible {name} version or fingerprint"));
                }
                api.callable_count()
            } else {
                // The firmware build checks the extension against its Rust manifest.
                usize::from(u16::MAX) + 1
            };
            let table = imports.entry(name.to_owned()).or_insert_with(|| Namespace {
                version: dep.version,
                fingerprint: dep.fingerprint,
                ids: BTreeSet::new(),
            });
            if (table.version, table.fingerprint) != identity {
                return Err(format!("conflicting versions or fingerprints for {name:?}"));
            }
            limit
        };
        deps.push((name, limit));
    }
    for i in 0..view.native_import_count() {
        let call = view.get_native_import(i).ok_or("invalid native import")?;
        let &(name, limit) = deps
            .get(usize::from(call.dependency))
            .ok_or("unknown dependency")?;
        if usize::from(call.local_id) >= limit {
            return Err(format!("unknown native call {name}#{}", call.local_id));
        }
        if name != lang::NAMESPACE {
            imports.get_mut(name).unwrap().ids.insert(call.local_id);
        }
    }
    Ok(())
}

// Only the command line can supply a Rust type. Emit parsed identifiers so
// neither a module string nor trailing tokens become executable Rust.
fn api_path(text: &str) -> Result<String, String> {
    use syn::parse::Parser;
    syn::Path::parse_mod_style
        .parse_str(text)
        .map(|path| path_name(&path))
        .map_err(|_| format!("expected a Rust manifest path, got {text:?}"))
}

fn path_name(path: &syn::Path) -> String {
    let mut result = String::new();
    for (i, segment) in path.segments.iter().enumerate() {
        if i != 0 || path.leading_colon.is_some() {
            result.push_str("::");
        }
        result.push_str(&segment.ident.to_string());
    }
    result
}

fn render(imports: Imports, mut paths: BTreeMap<String, String>) -> Result<String, String> {
    let mut output = String::from("::mirvm::native_profile! {\n");
    for (name, table) in imports {
        let path = paths
            .remove(&name)
            .or_else(|| builtin(&name).map(|(path, _)| path.to_owned()))
            .ok_or_else(|| {
                format!("missing manifest for {name:?}, supply --api {name}=crate::Manifest")
            })?;
        write!(
            output,
            "    {path} => ({name:?}, {}, 0x{:016x}, [",
            table.version, table.fingerprint
        )
        .unwrap();
        for (i, id) in table.ids.iter().enumerate() {
            if i != 0 {
                output.push(',');
            }
            if table.ids.len() > 8 && i % 12 == 0 {
                output.push_str("\n        ");
            } else if i != 0 {
                output.push(' ');
            }
            write!(output, "{id}").unwrap();
        }
        if table.ids.len() > 8 {
            output.push_str(",\n    ");
        }
        output.push_str("]),\n");
    }
    if let Some(name) = paths.keys().next() {
        return Err(format!("unused manifest mapping for {name:?}"));
    }
    output.push_str("}\n");
    Ok(output)
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let mut paths = BTreeMap::new();
    let mut inputs = Vec::new();
    let mut out = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" if out.is_none() => {
                out = Some(Path::new(take_flag_value(args, &mut i, "--out")?));
            }
            "--out" => return Err("duplicate --out".into()),
            "--api" => {
                let mapping = take_flag_value(args, &mut i, "--api")?;
                let (name, path) = mapping
                    .split_once('=')
                    .ok_or("expected --api namespace=crate::Manifest")?;
                if name.is_empty() || name == lang::NAMESPACE {
                    return Err(format!("invalid manifest namespace {name:?}"));
                }
                if paths.insert(name.to_owned(), api_path(path)?).is_some() {
                    return Err(format!("duplicate manifest mapping for {name:?}"));
                }
            }
            flag if flag.starts_with('-') => return Err(format!("unknown flag {flag}")),
            input => inputs.push(Path::new(input)),
        }
        i += 1;
    }
    if inputs.is_empty() {
        return Err("provide at least one .mirx or .mrvm module".into());
    }
    let out = out.ok_or("missing --out <file.rs>")?;
    // Canonical paths still differ for two hard links to one module.
    let existing = out
        .try_exists()
        .map_err(|err| format!("failed to check {} ({err})", out.display()))?;
    let mut imports = Imports::new();
    for input in inputs {
        if existing
            && same_file::is_same_file(out, input)
                .map_err(|err| format!("failed to check {} ({err})", input.display()))?
        {
            return Err(format!("output would overwrite input {}", input.display()));
        }
        let bytes = std::fs::read(input)
            .map_err(|err| format!("failed to read {} ({err})", input.display()))?;
        collect(&mut imports, bytes).map_err(|err| format!("{} ({err})", input.display()))?;
    }
    let source = render(imports, paths)?;
    write_output_file(out, source.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirvm::format::ModuleBuilder;

    fn module(name: &str, version: u32, fingerprint: u64, ids: &[u16]) -> Vec<u8> {
        let mut builder = ModuleBuilder::new();
        let dep = builder.add_native_dependency(name, version, fingerprint);
        for &id in ids {
            builder.add_native_import(dep, id, 0, 0);
        }
        builder.encode()
    }

    #[cfg(feature = "audio")]
    #[test]
    fn audio_imports_select_the_builtin_manifest() {
        let api = mirui::api::MiruiAudio::description();
        let mut imports = Imports::new();
        let bytes = module(api.namespace, api.version, api.fingerprint, &[0]);
        collect(&mut imports, bytes).unwrap();
        let output = render(imports, BTreeMap::new()).unwrap();
        assert!(output.contains(r#"::mirui::api::MiruiAudio => ("mirui_audio","#));
    }

    #[test]
    fn validates_versions_fingerprints_and_ids_even_without_call_instructions() {
        for api in [Mirui::description(), Mirx::description()] {
            for (version, fingerprint, ids) in [
                (api.version + 1, api.fingerprint, &[][..]),
                (api.version, api.fingerprint ^ 1, &[][..]),
                (
                    api.version,
                    api.fingerprint,
                    &[api.callable_count() as u16][..],
                ),
            ] {
                let bytes = module(api.namespace, version, fingerprint, ids);
                assert!(
                    collect(&mut Imports::new(), bytes)
                        .unwrap_err()
                        .contains(api.namespace)
                );
            }
        }
        for bytes in [
            module("lang", 1, 0, &[]),
            module("lang", 0, 1, &[]),
            module("lang", 0, 0, &[lang::INTRINSICS.len() as u16]),
        ] {
            assert!(
                collect(&mut Imports::new(), bytes)
                    .unwrap_err()
                    .contains("lang")
            );
        }
    }

    #[test]
    fn extension_mappings_keep_empty_dependencies_and_require_one_consistent_identity() {
        let mut imports = Imports::new();
        collect(&mut imports, module("led", 3, 42, &[])).unwrap();
        assert!(
            collect(&mut imports, module("led", 3, 41, &[0]))
                .unwrap_err()
                .contains("conflicting")
        );
        assert!(collect(&mut imports, module("led", 4, 42, &[])).is_err());
        let paths = BTreeMap::from([("led".to_string(), api_path("::device::Led").unwrap())]);
        let text = render(imports, paths).unwrap();
        assert!(text.contains(r#"::device::Led => ("led", 3, 0x000000000000002a, [])"#));
    }

    #[test]
    fn generated_code_only_interpolates_explicit_manifest_paths() {
        for path in [
            "",
            "a::<u8>",
            "x::A; fn extra() {}",
            "crate::api!()",
            "x => y",
        ] {
            assert!(api_path(path).is_err(), "{path:?}");
        }
        assert_eq!(api_path("crate::api::Led").unwrap(), "crate::api::Led");
        let name = "x\") }\nfn other() {";
        let mut imports = Imports::new();
        collect(&mut imports, module(name, 1, 5, &[1])).unwrap();
        assert!(
            render(imports, BTreeMap::new())
                .unwrap_err()
                .contains("--api")
        );
        let mut imports = Imports::new();
        collect(&mut imports, module(name, 1, 5, &[1])).unwrap();
        let code = render(
            imports,
            BTreeMap::from([(name.to_string(), "crate::Test".to_string())]),
        )
        .unwrap();
        assert!(code.contains(&format!("{name:?}")));
        syn::parse_str::<syn::Expr>(&code).unwrap();
    }
}
