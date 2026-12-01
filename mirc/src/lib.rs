//! `mirc`: dual-mode Rust subset compiler and typed `.bind.rs` generator for MirUI.
//!
//! Consumes `mirui-ir` + `mirui-schema`, enforces the V1 subset denylist,
//! compiles single-file or multi-file (`rs <-> rs`) Rust modules into verified
//! `MRVM` bytecode packaged in `mirx::ChunkType::MODULE`, and emits typed
//! `<name>.bind.rs` Rust bindings.

pub mod bindgen;
pub mod error;
pub mod graph;
pub mod lower;
pub mod subset;

use std::collections::BTreeMap;
use std::path::Path;

use mirvm::format::{BundleAssetKind, CapabilityMask, VerifyLimits, verify_module};
use mirx::document::EncodeOptions;
use mirx::meta::{Meta, MetaEntry};

pub use error::CompileError;
pub use lower::CompiledSummary;

#[derive(Clone, Debug, Default)]
pub struct CompileOptions {
    pub module_name: Option<String>,
    /// Optional co-packaged i18n overlay entries: `(locale_tag, key, value)`.
    pub i18n_overlay: Vec<(String, String, String)>,
}

#[derive(Debug)]
pub struct CompileOutput {
    pub mrvm_bytes: Vec<u8>,
    pub mirx_bytes: Vec<u8>,
    pub bind_rs: String,
    pub summary: CompiledSummary,
}

#[derive(Debug)]
pub struct InspectReport {
    pub format_major: u16,
    pub format_minor: u16,
    pub abi_fingerprint: u64,
    pub capabilities: CapabilityMask,
    pub string_count: u16,
    pub const_count: u16,
    pub function_count: u16,
    pub model_count: u16,
    pub import_count: u16,
    pub export_count: u16,
    pub blueprint_count: u16,
    pub bundle_asset_count: u16,
    pub exports: Vec<String>,
}

/// Compile a single in-memory Rust module string into `.mirx` + `.bind.rs`.
pub fn compile_str(source: &str, opts: &CompileOptions) -> Result<CompileOutput, CompileError> {
    let name = opts.module_name.as_deref().unwrap_or("module");
    let program = graph::load_program_str(name, source)?;
    finish_compile(&program, opts)
}

/// Compile a virtual multi-file module graph (`rs <-> rs`) in memory.
pub fn compile_virtual(
    root_name: &str,
    root_source: &str,
    submodules: &BTreeMap<String, String>,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let program = graph::load_program_virtual(root_name, root_source, submodules)?;
    finish_compile(&program, opts)
}

/// Compile a root `.rs` file (resolving `mod sub;` files on disk) into `.mirx` + `.bind.rs`.
pub fn compile_file(path: &Path, opts: &CompileOptions) -> Result<CompileOutput, CompileError> {
    let program = graph::load_program_file(path)?;
    finish_compile(&program, opts)
}

/// Parse and check a source string against the V1 subset allowlist/denylist without writing files.
pub fn check_str(source: &str) -> Result<CompiledSummary, CompileError> {
    let out = compile_str(source, &CompileOptions::default())?;
    Ok(out.summary)
}

/// Parse and check a root `.rs` file (and its submodules) against the V1 subset.
pub fn check_file(path: &Path) -> Result<CompiledSummary, CompileError> {
    let out = compile_file(path, &CompileOptions::default())?;
    Ok(out.summary)
}

/// Verify and inspect a compiled `.mirx` package containing `ChunkType::MODULE`.
pub fn inspect_mirx(mirx_bytes: &[u8]) -> Result<InspectReport, CompileError> {
    let reader = mirx::Reader::open(mirx_bytes)
        .map_err(|e| CompileError::Encode(format!("invalid mirx container: {e:?}")))?;
    let mut mrvm_slice = None;
    for chunk in reader.chunks() {
        if chunk.chunk_type() == mirx::ChunkType::MODULE
            && let Some(m) = chunk
                .module()
                .map_err(|e| CompileError::Encode(format!("invalid MODULE chunk: {e:?}")))?
        {
            mrvm_slice = Some(m.bytes());
            break;
        }
    }
    let mrvm = mrvm_slice.ok_or_else(|| {
        CompileError::Encode("MIRX file does not contain a ChunkType::MODULE chunk".into())
    })?;
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(mrvm, &limits)?;
    let mut exports = Vec::new();
    for i in 0..view.export_count() {
        if let Some(exp) = view.get_export(i)
            && let Some(name) = view.get_str(exp.name_str_idx)
        {
            exports.push(name.to_string());
        }
    }
    Ok(InspectReport {
        format_major: mirx::module::MODULE_FORMAT_MAJOR,
        format_minor: mirvm::format::MRVM_FORMAT_MINOR,
        abi_fingerprint: view.abi_fingerprint,
        capabilities: view.capabilities,
        string_count: view.string_count(),
        const_count: view.const_count(),
        function_count: view.function_count(),
        model_count: view.model_count(),
        import_count: view.import_count(),
        export_count: view.export_count(),
        blueprint_count: view.blueprint_count(),
        bundle_asset_count: view.bundle_asset_count(),
        exports,
    })
}

fn finish_compile(
    program: &graph::ProgramIr,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let mut lowered = lower::lower_program(program)?;
    let bind_rs = bindgen::generate_bind_rs(&lowered.summary);

    let mirx_bytes = if opts.i18n_overlay.is_empty() {
        let mut doc = mirx::Document::new();
        doc.push_module(lowered.mrvm_bytes.clone())
            .map_err(|e| CompileError::Encode(format!("{e:?}")))?;
        doc.encode(&EncodeOptions::default())
            .map_err(|e| CompileError::Encode(format!("{e:?}")))?
    } else {
        let caps = lowered
            .builder
            .capabilities()
            .union(CapabilityMask::BUNDLE_ASSETS);
        lowered.builder.set_capabilities(caps);
        lowered
            .builder
            .add_bundle_asset(BundleAssetKind::I18n, "i18n_overlay", 1, 0);
        lowered.mrvm_bytes = lowered.builder.encode();
        let limits = VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        };
        verify_module(&lowered.mrvm_bytes, &limits)?;

        let mut doc = mirx::Document::new();
        doc.push_module(lowered.mrvm_bytes.clone())
            .map_err(|e| CompileError::Encode(format!("{e:?}")))?;
        let entries = opts
            .i18n_overlay
            .iter()
            .map(|(loc, k, v)| MetaEntry::text(format!("{loc}:{k}"), v.clone()))
            .collect();
        doc.push_meta(&Meta::from_entries(entries))
            .map_err(|e| CompileError::Encode(format!("{e:?}")))?;
        doc.encode(&EncodeOptions::default())
            .map_err(|e| CompileError::Encode(format!("{e:?}")))?
    };

    Ok(CompileOutput {
        mrvm_bytes: lowered.mrvm_bytes,
        mirx_bytes,
        bind_rs,
        summary: lowered.summary,
    })
}
