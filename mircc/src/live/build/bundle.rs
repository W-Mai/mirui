//! In-process `.mirx` / `.rs` / `mirvm.toml` bundle preparation for upload and watch.

use std::path::{Path, PathBuf};

use mirvm::ModulePackage;

use crate::Compiler;
use crate::pack::{PackOptions, pack_manifest_in_memory};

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
