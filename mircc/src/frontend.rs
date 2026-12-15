//! Compilation through the typed front end (`miril::infer`) and the
//! slot-model code generator ([`crate::codegen`]).

use std::collections::BTreeMap;
use std::path::Path;

use miril::hir::{FsLoader, SourceLoader, VirtualLoader};
use miril::infer::{FrontendOutput, check_source_with_options};
use miril::thir::Program;
use mirui::api::{ApiDescription, NativeApi};

use crate::CompileError;
use crate::codegen::{CodegenModule, Models, generate_with_catalog, generate_with_models};

/// Where the module source comes from.
pub enum Input<'a> {
    File(&'a Path),
    /// A root file whose text is given; `mod sub;` files load from disk next
    /// to `path`.
    Text {
        path: &'a Path,
        text: &'a str,
    },
    Virtual {
        root: &'a str,
        submodules: &'a BTreeMap<String, String>,
    },
}

/// Catalog used by the typed compiler front end: the mirui API, its feature
/// namespaces this build links, and registered descriptions.
pub fn catalog_apis(extra: &[&'static ApiDescription]) -> Vec<&'static ApiDescription> {
    static BASE: std::sync::OnceLock<Vec<&'static ApiDescription>> = std::sync::OnceLock::new();
    let base = BASE.get_or_init(|| {
        let mut apis = vec![mirui::api::Mirui::description()];
        struct Push<'a>(&'a mut Vec<&'static ApiDescription>);
        impl mirui::api::FeatureApiVisitor for Push<'_> {
            fn visit<N: NativeApi>(&mut self) {
                self.0.push(N::description());
            }
        }
        mirui::api::visit_feature_apis(&mut Push(&mut apis));
        apis
    });
    let mut apis = base.clone();
    for &d in extra {
        if !apis.iter().any(|a| a.namespace == d.namespace) {
            apis.push(d);
        }
    }
    apis
}

fn checked_catalog<'a>(
    apis: &'a [&'static ApiDescription],
) -> Result<crate::const_native::ConstCatalog<'a>, CompileError> {
    for api in apis {
        if let Some(name) = api.duplicate_widget() {
            return Err(CompileError::Unsupported {
                detail: format!("duplicate widget `{}::{name}`", api.namespace),
            });
        }
    }
    Ok(crate::const_native::ConstCatalog::new(apis))
}

/// Run the front end only. Diagnostics are rendered with file:line:col.
pub fn check(
    input: &Input<'_>,
    apis: &[&'static ApiDescription],
) -> Result<FrontendOutput, CompileError> {
    check_with_file_check(input, apis, |_, _| Ok(()))
}

/// Run the front end once per source file, invoking `check_file` after
/// `#[cfg(test)]` stripping and before HIR lowering.
pub(crate) fn check_with_file_check(
    input: &Input<'_>,
    apis: &[&'static ApiDescription],
    check_file: impl FnMut(&str, &syn::File) -> Result<(), CompileError>,
) -> Result<FrontendOutput, CompileError> {
    check_with_options(input, apis, false, check_file)
}

pub(crate) fn check_with_options(
    input: &Input<'_>,
    apis: &[&'static ApiDescription],
    strip_previews: bool,
    check_file: impl FnMut(&str, &syn::File) -> Result<(), CompileError>,
) -> Result<FrontendOutput, CompileError> {
    let catalog = checked_catalog(apis)?;
    match input {
        Input::File(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| CompileError::Io {
                path: path.display().to_string(),
                message: e.to_string(),
            })?;
            let mut loader = FsLoader;
            check_source_with_options(
                &path.display().to_string(),
                &text,
                &mut loader as &mut dyn SourceLoader,
                &catalog,
                strip_previews,
                check_file,
            )
        }
        Input::Text { path, text } => {
            let mut loader = FsLoader;
            check_source_with_options(
                &path.display().to_string(),
                text,
                &mut loader as &mut dyn SourceLoader,
                &catalog,
                strip_previews,
                check_file,
            )
        }
        Input::Virtual { root, submodules } => {
            let mut loader = VirtualLoader(submodules);
            check_source_with_options(
                "lib.rs",
                root,
                &mut loader,
                &catalog,
                strip_previews,
                check_file,
            )
        }
    }
}

pub(crate) fn diagnostics_error(out: &FrontendOutput) -> CompileError {
    let items = out
        .diagnostics
        .iter()
        .map(|d| crate::error::StructuredDiagnostic {
            file: out.sources.path(d.span.file).to_string(),
            line: d.span.line.max(1),
            col: d.span.col.max(1),
            severity: match d.severity {
                miril::diag::Severity::Error => "error",
                miril::diag::Severity::Warning => "warning",
            },
            code: d.code.as_str().to_string(),
            message: d.message.clone(),
            notes: d.notes.clone(),
            help: d.help.clone(),
        })
        .collect();
    CompileError::Diagnostics {
        count: out.diagnostics.error_count(),
        rendered: out.diagnostics.render(&out.sources),
        items,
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
    let catalog = checked_catalog(apis)?;
    generate_with_catalog(program, &catalog).map_err(|errs| CompileError::Unsupported {
        detail: errs.join("; "),
    })
}

/// [`codegen`] with the module schema's model, enum, component, and event layouts.
pub fn codegen_with_models(
    program: &Program,
    apis: &[&'static ApiDescription],
    models: &Models,
) -> Result<CodegenModule, CompileError> {
    let catalog = checked_catalog(apis)?;
    generate_with_models(program, &catalog, models).map_err(|errs| CompileError::Unsupported {
        detail: errs.join("; "),
    })
}
