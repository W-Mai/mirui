//! Opt-in compilation through the typed front end (`miril::infer`) and the
//! slot-model code generator ([`crate::codegen`]).
//!
//! Internal scaffolding while the new pipeline replaces `lower`; selected with
//! [`Compiler::with_new_pipeline`](crate::Compiler::with_new_pipeline) or
//! `mircc --new-pipeline`.

use std::collections::BTreeMap;
use std::path::Path;

use miril::hir::{FsLoader, SourceLoader, VirtualLoader};
use miril::infer::{FrontendOutput, check_source};
use miril::thir::Program;
use mirui::api::{ApiDescription, NativeApi, SliceCatalog};
use mirvm::format::{ModuleBuilder, VerifyLimits, verify_module};

use crate::CompileError;
use crate::codegen::{CodegenModule, generate_with_catalog};

/// Result of the new pipeline for one module.
#[derive(Debug)]
pub struct NewPipelineOutput {
    /// Verified `MRVM` module holding the generated functions.
    pub mrvm_bytes: Vec<u8>,
    /// Generated function names in function-index order.
    pub functions: Vec<String>,
}

/// Where the module source comes from.
pub enum Input<'a> {
    File(&'a Path),
    Virtual {
        root: &'a str,
        submodules: &'a BTreeMap<String, String>,
    },
}

/// Catalog used by the new pipeline: the mirui API plus registered descriptions.
pub fn catalog_apis(extra: &[&'static ApiDescription]) -> Vec<&'static ApiDescription> {
    let mut apis = vec![mirui::api::Mirui::description()];
    for &d in extra {
        if !apis.iter().any(|a| a.namespace == d.namespace) {
            apis.push(d);
        }
    }
    apis
}

/// Run the front end only. Diagnostics are rendered with file:line:col.
pub fn check(
    input: &Input<'_>,
    apis: &[&'static ApiDescription],
) -> Result<FrontendOutput, CompileError> {
    let catalog = SliceCatalog(apis);
    Ok(match input {
        Input::File(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| CompileError::Io {
                path: path.display().to_string(),
                message: e.to_string(),
            })?;
            let mut loader = FsLoader;
            check_source(
                &path.display().to_string(),
                &text,
                &mut loader as &mut dyn SourceLoader,
                &catalog,
            )
        }
        Input::Virtual { root, submodules } => {
            let mut loader = VirtualLoader(submodules);
            check_source("lib.rs", root, &mut loader, &catalog)
        }
    })
}

fn diagnostics_error(out: &FrontendOutput) -> CompileError {
    CompileError::Diagnostics {
        count: out.diagnostics.error_count(),
        rendered: out.diagnostics.render(&out.sources),
    }
}

/// Typed program of a module that checked without errors.
pub fn program(
    input: &Input<'_>,
    apis: &[&'static ApiDescription],
) -> Result<Program, CompileError> {
    let out = check(input, apis)?;
    match out.program {
        Some(p) if !out.diagnostics.has_errors() => Ok(p),
        _ => Err(diagnostics_error(&out)),
    }
}

/// Generate code for a checked program.
pub fn codegen(
    program: &Program,
    apis: &[&'static ApiDescription],
) -> Result<CodegenModule, CompileError> {
    generate_with_catalog(program, &SliceCatalog(apis)).map_err(|errs| CompileError::Unsupported {
        detail: errs.join("; "),
    })
}

/// Front end, code generation, encoding and verification.
pub fn compile(
    input: &Input<'_>,
    module_name: &str,
    apis: &[&'static ApiDescription],
) -> Result<NewPipelineOutput, CompileError> {
    let program = program(input, apis)?;
    let module = codegen(&program, apis)?;
    let mut builder = ModuleBuilder::new().with_module_name(module_name);
    module
        .emit_into(&mut builder, 0)
        .map_err(|detail| CompileError::Unsupported { detail })?;
    let mrvm_bytes = builder.encode();
    verify_module(&mrvm_bytes, &VerifyLimits::default()).map_err(CompileError::Verify)?;
    Ok(NewPipelineOutput {
        mrvm_bytes,
        functions: module.functions.iter().map(|f| f.name.clone()).collect(),
    })
}
