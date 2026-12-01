//! `mirc`: dual-mode Rust subset compiler and typed `.bind.rs` generator for mirui.
//!
//! Consumes `mirui-ir` + `mirui-schema`, enforces the V1 subset denylist,
//! compiles single-file or multi-file (`rs <-> rs`) Rust modules into verified
//! `MRVM` bytecode, and emits typed `<name>.bind.rs` Rust bindings.
//!
//! Packaging `MRVM` bytecode (alone or with co-packaged `mirx` assets) into a
//! `.mirx` container is handled separately by [`mirvm::ModulePackage`].

pub mod bindgen;
pub mod error;
pub mod graph;
pub mod lower;
pub mod subset;

use std::collections::BTreeMap;
use std::path::Path;

use mirui_schema::extension::ExtensionSchema;

pub use error::CompileError;
pub use lower::CompiledSummary;

/// Options controlling Rust-subset compilation to `MRVM` bytecode.
#[derive(Clone, Debug, Default)]
pub struct CompileOptions {
    /// Override the module namespace written into the `MRVM` header.
    pub module_name: Option<String>,
    /// Optional host plugin extension schemas enabling custom widget, prop, and event lowering.
    pub extensions: Vec<&'static ExtensionSchema>,
}

/// Output of compiling a Rust module with `mirc`.
#[derive(Debug)]
pub struct CompileOutput {
    /// Verified `MRVM` bytecode ready to load directly or package via [`mirvm::ModulePackage`].
    pub mrvm_bytes: Vec<u8>,
    /// Generated typed `<name>.bind.rs` Rust binding source.
    pub bind_rs: String,
    /// Structural summary of compiled models, composes, functions, and blueprints.
    pub summary: CompiledSummary,
}

/// Compile a single in-memory Rust module string into verified `MRVM` bytecode + `.bind.rs`.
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
    let mut program = graph::load_program_virtual(root_name, root_source, submodules)?;
    if let Some(name) = &opts.module_name {
        program.root_name = name.clone();
    }
    finish_compile(&program, opts)
}

/// Compile a root `.rs` file (resolving `mod sub;` files on disk) into `MRVM` + `.bind.rs`.
pub fn compile_file(path: &Path, opts: &CompileOptions) -> Result<CompileOutput, CompileError> {
    let mut program = graph::load_program_file(path)?;
    if let Some(name) = &opts.module_name {
        program.root_name = name.clone();
    }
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

fn finish_compile(
    program: &graph::ProgramIr,
    opts: &CompileOptions,
) -> Result<CompileOutput, CompileError> {
    let lowered = lower::lower_program_with_extensions(program, &opts.extensions)?;
    let bind_rs = bindgen::generate_bind_rs(&lowered.summary);

    Ok(CompileOutput {
        mrvm_bytes: lowered.mrvm_bytes,
        bind_rs,
        summary: lowered.summary,
    })
}
