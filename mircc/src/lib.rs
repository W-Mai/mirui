//! `mircc`: dual-mode Rust subset compiler and typed `.bind.rs` generator for mirui.
//!
//! Consumes `miril` + `mirui-schema`, enforces the V1 subset denylist,
//! compiles single-file or multi-file (`rs <-> rs`) Rust modules into verified
//! `MRVM` bytecode, and emits typed `<name>.bind.rs` Rust bindings.
//!
//! Reuse a [`Compiler`] across modules. Use [`Compiler::with_api`] to register
//! an extension once for all subsequent checks and compilations.
//!
//! ```
//! # fn main() -> Result<(), mircc::CompileError> {
//! let cc = mircc::Compiler::new();
//! let panel = cc.check_str(r#"
//!     use mirui::prelude::*;
//!     #[compose(export)]
//!     pub fn panel() -> Entity { ui! { Column() } }
//! "#)?;
//! let badge = cc.compile_str(r#"
//!     use mirui::prelude::*;
//!     #[compose(export)]
//!     pub fn badge() -> Entity { ui! { Text("Ready") } }
//! "#)?;
//! assert_eq!(panel.composes[0].name, "panel");
//! assert_eq!(badge.summary.composes[0].name, "badge");
//! assert!(!badge.mrvm_bytes.is_empty());
//! # Ok(())
//! # }
//! ```
//!
//! Packaging `MRVM` bytecode (alone or with co-packaged `mirx` assets) into a
//! `.mirx` container is handled separately by [`mirvm::ModulePackage`].

pub mod bindgen;
pub mod codegen;
#[doc(hidden)]
mod const_native;
pub mod error;
pub mod frontend;
pub mod layout;
#[cfg(feature = "live")]
pub mod live;
pub mod lower;
#[cfg(feature = "pack")]
pub mod pack;
#[cfg(feature = "preview")]
pub mod preview;
pub mod stub;
pub mod subset;

use std::collections::BTreeMap;
use std::path::Path;

pub use error::{CompileError, StructuredDiagnostic};
pub use lower::{CompiledPreviewInfo, CompiledSummary};
pub use miril::preview_decl::{DiscoveredPreview, discover_previews_in_str};
pub use xrune_fmt::format_ui_macros;

/// A source range that uses one import of the final, verified module.
/// Lines and Unicode scalar columns start at one. The end is exclusive.
/// These records are available to editors and stay out of the bytecode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeUse {
    pub import: u16,
    pub namespace: String,
    pub local_id: u16,
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub end_line: u32,
    pub end_column: u32,
}

/// Output of compiling a Rust module with [`Compiler`].
#[derive(Debug)]
pub struct CompileOutput {
    /// Verified `MRVM` bytecode ready to load directly or package via [`mirvm::ModulePackage`].
    pub mrvm_bytes: Vec<u8>,
    /// Generated typed `<name>.bind.rs` Rust binding source.
    pub bind_rs: String,
    /// Structural summary of compiled models, composes, functions, and blueprints.
    pub summary: CompiledSummary,
    /// One entry per distinct, attributable import use when enabled with
    /// [`Compiler::with_native_uses`]. Synthetic imports may have no site.
    pub native_uses: Vec<NativeUse>,
}

/// Reusable, chainable compiler configuration for mirui dynamic Rust modules.
#[derive(Clone, Debug, Default)]
pub struct Compiler {
    module_name: Option<String>,
    native_apis: Vec<&'static mirui_schema::api::ApiDescription>,
    strip_previews: bool,
    strip_reflection: bool,
    native_uses: bool,
}

impl Compiler {
    /// Create a compiler with default settings (no explicit module name override or extra APIs).
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the module namespace written into the compiled `MRVM` header.
    pub fn with_module_name(mut self, name: impl Into<String>) -> Self {
        self.module_name = Some(name.into());
        self
    }

    /// Strip all `#[preview]` functions and metadata from compiled bytecode (for production MCU builds).
    pub fn with_strip_previews(mut self, strip: bool) -> Self {
        self.strip_previews = strip;
        self
    }

    /// Strip optional `SectionKind::ModelTypes` reflection metadata from compiled bytecode.
    pub fn with_strip_reflection(mut self, strip: bool) -> Self {
        self.strip_reflection = strip;
        self
    }

    /// Record source locations for the native imports the module actually emits.
    /// Disabled by default. This does not affect the module or Rust bindings.
    pub fn with_native_uses(mut self, enabled: bool) -> Self {
        self.native_uses = enabled;
        self
    }

    /// Make a native API description (`mirui`, an extension, or a host
    /// crate) visible to name resolution and type inference.
    pub fn with_api(mut self, api: &'static mirui_schema::api::ApiDescription) -> Self {
        self.native_apis.push(api);
        self
    }

    /// Load a description file written from the same `'static` description
    /// (`mircc --extension <file>`).
    pub fn with_api_file(self, path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        let api = mirui_schema::api::wire::decode(&bytes)
            .map_err(|err| format!("invalid API description {}: {err:?}", path.display()))?;
        Ok(self.with_api(api))
    }

    /// The native API descriptions registered on this compiler.
    pub fn api_catalog(&self) -> mirui_schema::api::SliceCatalog<'_> {
        mirui_schema::api::SliceCatalog(&self.native_apis)
    }

    /// Compile a single in-memory Rust module string into verified `MRVM` bytecode + `.bind.rs`.
    pub fn compile_str(&self, source: &str) -> Result<CompileOutput, CompileError> {
        let name = self.module_name.as_deref().unwrap_or("module");
        let empty = BTreeMap::new();
        self.finish_compile(
            name,
            frontend::Input::Virtual {
                root: source,
                submodules: &empty,
            },
        )
    }

    /// Compile a root `.rs` file (resolving `mod sub;` files on disk) into `MRVM` + `.bind.rs`.
    pub fn compile_file(&self, path: impl AsRef<Path>) -> Result<CompileOutput, CompileError> {
        let path = path.as_ref();
        let name = self.module_name.clone().unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("module")
                .to_string()
        });
        self.finish_compile(&name, frontend::Input::File(path))
    }

    /// Compile an in-memory multi-file module graph (`rs <-> rs`) into `MRVM` + `.bind.rs`.
    pub fn compile_sources(
        &self,
        root_source: &str,
        submodules: &BTreeMap<String, String>,
    ) -> Result<CompileOutput, CompileError> {
        let name = self.module_name.as_deref().unwrap_or("module");
        self.finish_compile(
            name,
            frontend::Input::Virtual {
                root: root_source,
                submodules,
            },
        )
    }

    /// Parse, verify subset compliance, and check a source string without writing files.
    pub fn check_str(&self, source: &str) -> Result<CompiledSummary, CompileError> {
        let out = self.compile_str(source)?;
        Ok(out.summary)
    }

    /// Parse, verify subset compliance, and check a root `.rs` file (and its submodules).
    pub fn check_file(&self, path: impl AsRef<Path>) -> Result<CompiledSummary, CompileError> {
        let out = self.compile_file(path)?;
        Ok(out.summary)
    }

    /// Check a root whose text is given (for example a crate root reduced to
    /// its `mod` declarations); `mod sub;` files load from disk next to `path`.
    #[doc(hidden)]
    pub fn check_root_text(
        &self,
        path: impl AsRef<Path>,
        text: &str,
    ) -> Result<CompiledSummary, CompileError> {
        let path = path.as_ref();
        let name = self.module_name.clone().unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("module")
                .to_string()
        });
        let out = self.finish_compile(&name, frontend::Input::Text { path, text })?;
        Ok(out.summary)
    }

    fn finish_compile(
        &self,
        root_name: &str,
        input: frontend::Input<'_>,
    ) -> Result<CompileOutput, CompileError> {
        let apis = frontend::catalog_apis(&self.native_apis);
        let out = frontend::check_with_options(
            &input,
            &apis,
            self.strip_previews,
            subset::check_file_subset,
        )?;
        let Some(typed) = out
            .program
            .as_ref()
            .filter(|_| !out.diagnostics.has_errors())
        else {
            return Err(frontend::diagnostics_error(&out));
        };
        let source_files: Vec<String> = out
            .sources
            .files()
            .iter()
            .filter(|f| f.as_str() != "<prelude>" && f.as_str() != "<extern_traits>")
            .cloned()
            .collect();
        let lowered = lower::lower_program_typed(
            root_name,
            &source_files,
            &out.meta,
            lower::Typed {
                program: typed,
                apis: &apis,
                native_sources: self.native_uses.then_some(&out.sources),
                strip_reflection: self.strip_reflection,
            },
        )?;
        let bind_rs = bindgen::generate_bind_rs(&lowered.summary);
        Ok(CompileOutput {
            mrvm_bytes: lowered.mrvm_bytes,
            bind_rs,
            summary: lowered.summary,
            native_uses: lowered.native_uses,
        })
    }
}
