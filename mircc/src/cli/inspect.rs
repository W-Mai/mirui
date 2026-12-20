use std::io::{self, Write};
use std::path::{Path, PathBuf};

use mirvm::{CapabilityMask, inspect_mirx, inspect_mrvm};

use super::has_extension_ci;
use crate::{api_report, native_profile};

fn capability_names(mask: CapabilityMask) -> Vec<&'static str> {
    let mut names = Vec::new();
    if mask.allows(CapabilityMask::UI_TREE) {
        names.push("UI_TREE");
    }
    if mask.allows(CapabilityMask::MODELS) {
        names.push("MODELS");
    }
    if mask.allows(CapabilityMask::HOST_READ) {
        names.push("HOST_READ");
    }
    if mask.allows(CapabilityMask::HOST_WRITE) {
        names.push("HOST_WRITE");
    }
    if mask.allows(CapabilityMask::BUNDLE_ASSETS) {
        names.push("BUNDLE_ASSETS");
    }
    names
}

fn format_capabilities(mask: CapabilityMask) -> String {
    let names = capability_names(mask);
    if names.is_empty() {
        format!("0x{:08x} (NONE)", mask.0)
    } else {
        format!("0x{:08x} ({})", mask.0, names.join(" | "))
    }
}

pub(super) fn write_report(report: &str) -> Result<(), String> {
    match io::stdout().write_all(report.as_bytes()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(format!("failed to write report ({err})")),
    }
}

pub(super) fn run_inspect(
    input: &Path,
    extensions: &[PathBuf],
    as_json: bool,
) -> Result<(), String> {
    let bytes = std::fs::read(input)
        .map_err(|err| format!("failed to read `{}`: {err}", input.display()))?;
    let module = bytes.starts_with(b"MRVM") || bytes.starts_with(b"MIRX");
    let api = bytes.starts_with(b"MIRUIAPI") || (!module && has_extension_ci(input, "mrapi"));
    let profile = !module
        && !api
        && (has_extension_ci(input, "rs") || bytes.starts_with(b"::mirvm::native_profile!"));
    if !profile && !extensions.is_empty() {
        return Err("--extension is only supported for a native profile".into());
    }
    if api || profile {
        if as_json {
            let value = if api {
                api_report::inspect_json(&bytes)
            } else {
                native_profile::inspect_json(&bytes, extensions)
            }
            .map_err(|err| format!("{}: {err}", input.display()))?;
            let rendered = serde_json::to_string_pretty(&value)
                .map_err(|err| format!("failed to format JSON: {err}"))?;
            return write_report(&format!("{rendered}\n"));
        }
        let report = if api {
            api_report::inspect(&bytes)
        } else {
            native_profile::inspect(&bytes, extensions)
        }
        .map_err(|err| format!("{}: {err}", input.display()))?;
        return write_report(&report);
    }

    let is_mrvm = bytes.starts_with(b"MRVM");
    if !is_mrvm && bytes.starts_with(b"MIRX") {
        let reader = mircc::preview::assets::open_host_mirx(&bytes)?;
        let has_module = reader
            .chunks()
            .any(|chunk| chunk.chunk_type() == mirx::ChunkType::MODULE);
        if !has_module {
            return inspect_pure_mirx_container(&bytes, as_json);
        }
    }
    let report = if is_mrvm {
        inspect_mrvm(&bytes)
    } else {
        inspect_mirx(&bytes)
    }
    .map_err(|err| err.to_string())?;

    if as_json {
        let sections: serde_json::Map<String, serde_json::Value> = report
            .section_bytes
            .iter()
            .map(|(kind, len)| (format!("{kind:?}"), serde_json::Value::from(*len)))
            .collect();
        let value = serde_json::json!({
            "kind": "module",
            "container": if is_mrvm { "mrvm" } else { "mirx" },
            "module_name": report.module_name,
            "format_major": report.format_major,
            "format_minor": report.format_minor,
            "file_bytes": bytes.len(),
            "module_bytes": report.module_bytes,
            "instruction_count": report.instruction_count,
            "section_bytes": sections,
            "abi_fingerprint": format!("0x{:016x}", report.abi_fingerprint),
            "capabilities": {
                "mask": format!("0x{:08x}", report.capabilities.0),
                "flags": capability_names(report.capabilities),
            },
            "tables": {
                "strings": report.string_count,
                "consts": report.const_count,
                "fns": report.function_count,
                "models": report.model_count,
                "reflect_types": report.reflection_type_count,
                "blueprints": report.blueprint_count,
                "assets": report.bundle_asset_count,
            },
            "export_count": report.export_count,
            "exports": report.exports,
        });
        let rendered = serde_json::to_string_pretty(&value)
            .map_err(|err| format!("failed to format JSON: {err}"))?;
        return write_report(&format!("{rendered}\n"));
    }

    if let Some(name) = &report.module_name {
        println!("Module          : {name}");
    }
    println!("MRVM v{}.{}", report.format_major, report.format_minor);
    println!(
        "Size            : {} B file, {} B MRVM, {} instructions",
        bytes.len(),
        report.module_bytes,
        report.instruction_count
    );
    println!(
        "Sections (B)    : {}",
        report
            .section_bytes
            .iter()
            .map(|(kind, len)| format!("{kind:?}={len}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("ABI fingerprint : 0x{:016x}", report.abi_fingerprint);
    println!(
        "Capabilities    : {}",
        format_capabilities(report.capabilities)
    );
    println!(
        "Tables          : {} strings, {} consts, {} fns, {} models ({} reflect types), {} blueprints, {} assets",
        report.string_count,
        report.const_count,
        report.function_count,
        report.model_count,
        report.reflection_type_count,
        report.blueprint_count,
        report.bundle_asset_count
    );
    println!(
        "Exports ({})    : {}",
        report.export_count,
        report.exports.join(", ")
    );
    Ok(())
}

fn inspect_pure_mirx_container(bytes: &[u8], as_json: bool) -> Result<(), String> {
    let reader = mircc::preview::assets::open_host_mirx(bytes)?;
    let chunks = mircc::preview::assets::inspect_mirx_chunks(bytes)?;
    let assets = mircc::preview::assets::list_mirx_assets(bytes)?;
    let layout = if reader.flat_image().is_some() {
        "flat"
    } else {
        "chunked"
    };
    let chunk_count = chunks.len();

    if as_json {
        let chunk_items: Vec<serde_json::Value> = chunks
            .iter()
            .map(|c| {
                let meta: serde_json::Map<String, serde_json::Value> = c
                    .meta_entries
                    .iter()
                    .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
                    .collect();
                let ext = c.extension.as_ref().map(|e| {
                    let fields: serde_json::Map<String, serde_json::Value> = e
                        .fields
                        .iter()
                        .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
                        .collect();
                    serde_json::json!({
                        "name": e.name,
                        "badge": e.badge,
                        "summary": e.summary,
                        "fields": fields,
                    })
                });
                serde_json::json!({
                    "index": c.index,
                    "type": c.type_label,
                    "type_raw": format!("0x{:04x}", c.chunk_type.raw()),
                    "critical": c.critical,
                    "primary": c.primary,
                    "bytes": c.byte_len,
                    "detail": c.detail,
                    "meta": meta,
                    "extension": ext,
                })
            })
            .collect();
        let items: Vec<serde_json::Value> = assets
            .iter()
            .enumerate()
            .map(|(i, a)| {
                serde_json::json!({
                    "index": i,
                    "chunk_index": a.index,
                    "kind": a.kind.label(),
                    "type": a.type_label,
                    "critical": a.critical,
                    "name": a.name,
                    "detail": a.detail,
                    "width": a.width,
                    "height": a.height,
                    "frame_count": a.frame_count,
                    "bytes": a.byte_len,
                })
            })
            .collect();
        let value = serde_json::json!({
            "kind": "mirx_assets",
            "layout": layout,
            "file_bytes": bytes.len(),
            "chunk_count": chunk_count,
            "chunks": chunk_items,
            "asset_count": assets.len(),
            "assets": items,
        });
        let rendered = serde_json::to_string_pretty(&value)
            .map_err(|err| format!("failed to format JSON: {err}"))?;
        return write_report(&format!("{rendered}\n"));
    }

    let mut out = String::new();
    use std::fmt::Write;
    let _ = writeln!(out, "Container       : MIRX ({layout})");
    let _ = writeln!(
        out,
        "Size            : {} B file, {} chunk(s), {} inspectable item(s)",
        bytes.len(),
        chunk_count,
        assets.len()
    );
    for c in &chunks {
        let crit = if c.critical { " [CRITICAL]" } else { "" };
        let prim = if c.primary { " *" } else { "" };
        let _ = writeln!(
            out,
            "  [{:>2}] {:<8} (0x{:04X}){}{}  {:<28} {} B",
            c.index,
            c.type_label,
            c.chunk_type.raw(),
            prim,
            crit,
            c.detail,
            c.byte_len
        );
        for (k, v) in &c.meta_entries {
            let _ = writeln!(out, "       meta {k} = {v}");
        }
        if let Some(ext) = &c.extension {
            for (k, v) in &ext.fields {
                let _ = writeln!(out, "       {}: {k} = {v}", ext.badge);
            }
        }
    }
    write_report(&out)
}
