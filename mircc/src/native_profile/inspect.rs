//! Read the literal expression written by native-profile without evaluating Rust.

use super::{Namespace, path_name};
use mirui::api::{ApiCatalog, ApiDescription, SliceCatalog};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use syn::{LitInt, LitStr, Token, bracketed, parenthesized, parse::ParseStream};

type Profile = BTreeMap<String, (String, Namespace)>;

fn integer(input: ParseStream<'_>, suffix: &str) -> syn::Result<LitInt> {
    let lit: LitInt = input.parse()?;
    if !lit.suffix().is_empty() && lit.suffix() != suffix {
        return Err(syn::Error::new(lit.span(), format!("expected {suffix}")));
    }
    Ok(lit)
}

fn entries(input: ParseStream<'_>) -> syn::Result<Profile> {
    let mut profile = Profile::new();
    while !input.is_empty() {
        let manifest = path_name(&input.call(syn::Path::parse_mod_style)?);
        input.parse::<Token![=>]>()?;
        let fields;
        parenthesized!(fields in input);
        let literal: LitStr = fields.parse()?;
        let name = literal.value();
        if name == mirvm::lang::NAMESPACE || profile.contains_key(&name) {
            return Err(syn::Error::new(
                literal.span(),
                format!("reserved or duplicate namespace {name:?}"),
            ));
        }
        fields.parse::<Token![,]>()?;
        let version = integer(&fields, "u32")?.base10_parse()?;
        fields.parse::<Token![,]>()?;
        let fingerprint = integer(&fields, "u64")?.base10_parse()?;
        fields.parse::<Token![,]>()?;
        let calls;
        bracketed!(calls in fields);
        let mut ids = BTreeSet::new();
        while !calls.is_empty() {
            let lit = integer(&calls, "u16")?;
            let id = lit.base10_parse()?;
            if ids.last().is_some_and(|&last| last >= id) {
                return Err(syn::Error::new(
                    lit.span(),
                    format!("IDs for {name:?} must be strictly increasing"),
                ));
            }
            ids.insert(id);
            if !calls.is_empty() {
                calls.parse::<Token![,]>()?;
            }
        }
        if !fields.is_empty() {
            return Err(fields.error("unexpected field after the native IDs"));
        }
        let table = Namespace {
            version,
            fingerprint,
            ids,
        };
        profile.insert(name, (manifest, table));
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(profile)
}

fn parse(source: &str) -> syn::Result<Profile> {
    let expr = syn::parse_str::<syn::Macro>(source)?;
    if !matches!(
        path_name(&expr.path).as_str(),
        "::mirvm::native_profile" | "mirvm::native_profile" | "native_profile"
    ) {
        return Err(syn::Error::new_spanned(
            expr.path,
            "expected mirvm::native_profile!",
        ));
    }
    expr.parse_body_with(entries)
}

fn describe(
    report: &mut String,
    name: &str,
    table: &Namespace,
    api: &ApiDescription,
) -> Result<(), String> {
    if (table.version, table.fingerprint) != (api.version, api.fingerprint) {
        return Err(format!(
            "incompatible {name} version or fingerprint (profile v{} 0x{:016x}, catalog v{} 0x{:016x})",
            table.version, table.fingerprint, api.version, api.fingerprint
        ));
    }
    let total = api.callable_count();
    writeln!(report, "  {}/{}", table.ids.len(), count_label(total)).unwrap();
    // Both lists are sorted by the original local ID. Walk the catalog once.
    let mut calls = api.callables();
    for &id in &table.ids {
        let (_, call) = calls
            .find(|&(n, _)| n == id)
            .ok_or_else(|| format!("unknown native call {name}#{id} ({total} calls in catalog)"))?;
        let (kind, label) = super::callable::describe(name, call);
        writeln!(
            report,
            "  {}#{id:<5}  {kind:<18}  {}",
            name.escape_debug(),
            label.escape_debug()
        )
        .unwrap();
    }
    Ok(())
}

fn count_label(n: usize) -> String {
    format!("{n} {}", if n == 1 { "call" } else { "calls" })
}

pub(crate) fn inspect(bytes: &[u8], extensions: &[&str]) -> Result<String, String> {
    let source = std::str::from_utf8(bytes).map_err(|_| "expected a UTF-8 native profile")?;
    let profile = parse(source).map_err(|err| {
        let start = err.span().start();
        format!(
            "{}:{}: invalid native profile ({err})",
            start.line,
            start.column + 1
        )
    })?;
    let mut compiler = mircc::Compiler::new();
    for file in extensions {
        compiler = compiler.with_api_file(file)?;
    }
    let extras = compiler.api_catalog();
    let apis = mircc::frontend::catalog_apis(extras.descriptions());
    let catalog = SliceCatalog(&apis);
    // The compiler picks the first description for a namespace. Refuse to
    // attribute IDs to it if a supplied file describes a different ABI.
    for api in extras.descriptions() {
        if catalog
            .description(api.namespace)
            .is_some_and(|old| (old.version, old.fingerprint) != (api.version, api.fingerprint))
        {
            return Err(format!(
                "conflicting API descriptions for {:?}",
                api.namespace
            ));
        }
    }
    let count: usize = profile.values().map(|(_, ns)| ns.ids.len()).sum();
    let mut report = format!("Native profile  {}\n", count_label(count));
    for (name, (manifest, table)) in profile {
        write!(
            report,
            "\n{manifest}  {name:?} v{}  0x{:016x}",
            table.version, table.fingerprint
        )
        .unwrap();
        if let Some(api) = catalog.description(&name) {
            describe(&mut report, &name, &table, api)?;
        } else {
            writeln!(
                report,
                "  {} (unresolved, supply --extension <api.mrapi>)",
                count_label(table.ids.len())
            )
            .unwrap();
            for id in table.ids {
                writeln!(report, "  {}#{id}", name.escape_debug()).unwrap();
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirui::api::{Mirui, NativeApi};

    #[test]
    fn accepts_empty_profiles_and_namespaces_with_no_calls() {
        assert_eq!(
            inspect(b"::mirvm::native_profile! {}", &[]).unwrap(),
            "Native profile  0 calls\n"
        );
        let api = Mirui::description();
        let source = format!(
            "mirvm::native_profile! {{\n // Assets only\n Mirui => (\"mirui\", {}, 0x{:016x}, []),\n}}",
            api.version, api.fingerprint
        );
        let output = inspect(source.as_bytes(), &[]).unwrap();
        assert!(output.contains(&format!("0/{} calls", api.callable_count())));
        assert!(!output.contains("mirui#"));
    }

    #[test]
    fn rejects_stale_manifests_and_out_of_range_ids() {
        let api = Mirui::description();
        for (version, fingerprint, id, expected) in [
            (api.version + 1, api.fingerprint, 0, "version"),
            (api.version, api.fingerprint ^ 1, 0, "fingerprint"),
            (api.version, api.fingerprint, api.callable_count(), "mirui#"),
        ] {
            let expr = format!(
                "native_profile! {{ Mirui => (\"mirui\", {version}, {fingerprint}, [{id}]) }}"
            );
            let message = inspect(expr.as_bytes(), &[]).unwrap_err();
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn accepts_only_literal_profiles_with_well_ordered_ids() {
        for invalid in [
            "include!(\"other.rs\")",
            "native_profile! {} fn extra() {}",
            "native_profile! { Api => (\"foo\", 1, 0, [a()]) }",
            "native_profile! { Api => (\"foo\", 1, 0, [1, 1]) }",
            "native_profile! { Api => (\"foo\", 1, 0, [2, 1]) }",
            "native_profile! { Api => (\"foo\", 1, 0, [65536]) }",
            "native_profile! { Api => (\"foo\", 1, 0, [1u32]) }",
            "native_profile! { Api => (\"foo\", 1, 0, [], 3) }",
            "native_profile! { Api => (\"lang\", 0, 0, []) }",
            "native_profile! { A => (\"foo\", 1, 2, []), B => (\"foo\", 1, 2, []) }",
        ] {
            assert!(
                inspect(invalid.as_bytes(), &[])
                    .unwrap_err()
                    .contains("invalid native profile"),
                "{invalid}"
            );
        }
    }
}
